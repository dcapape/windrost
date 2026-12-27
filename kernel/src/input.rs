//! Controlador PS/2: recoge lo que mandan el teclado y el ratón y lo reparte
//! desde un hilo propio.

use crate::arch::port::{inb, outb};
use crate::keyboard::{self, Keyboard};
use crate::scheduler;
use crate::sync::SpinLock;
use crate::window;
use comun::nt::console::InputRecord;
use comun::window::pretended;
use core::sync::atomic::{AtomicBool, Ordering};

const DATA: u16 = 0x60;
const CONTROL: u16 = 0x64;

const OUTPUT_FULL: u8 = 1 << 0;
const INPUT_FULL: u8 = 1 << 1;
const FROM_MOUSE: u8 = 1 << 5;

/// Por encima de los programas, para que respondan aunque la CPU esté ocupada.
const PRIORITY: u8 = 20;
const QUEUE_SIZE: usize = 512;

#[derive(Clone, Copy)]
enum Item {
    Mouse(u8),
    Keyboard(u8),
    /// Una tecla fingida por un hilo: código, si es de las ampliadas y si se pulsa.
    Pretended(u64, u8, bool, bool),
    /// Un carácter sin tecla, y si se pulsa.
    Character(u64, u16, bool),
    /// El ratón fingido, con lo de `mouse_event`: opciones, dónde y rueda.
    PretendedMouse(u64, u32, (i32, i32), i32),
}

/// Lo recibido y aún sin atender. Si se llena, se pierde lo nuevo.
struct Queue {
    items: [Item; QUEUE_SIZE],
    start: usize,
    length: usize,
    /// Cuántos han entrado desde el arranque, y cuántos se han atendido del todo.
    entered: u64,
    served: u64,
}

static QUEUE: SpinLock<Queue> = SpinLock::new(Queue {
    items: [Item::Mouse(0); QUEUE_SIZE],
    start: 0,
    length: 0,
    entered: 0,
    served: 0,
});

impl Queue {
    fn push(&mut self, item: Item) {
        if self.length < QUEUE_SIZE {
            let end = (self.start + self.length) % QUEUE_SIZE;
            self.items[end] = item;
            self.length += 1;
            self.entered += 1;
        }
    }
}

static READY: AtomicBool = AtomicBool::new(false);
/// El ratón manda un cuarto byte con lo que gira la rueda.
static HAS_WHEEL: AtomicBool = AtomicBool::new(false);

/// Un movimiento del ratón a medio recibir.
#[derive(Default)]
struct Mouse {
    bytes: [u8; 4],
    count: usize,
}

impl Mouse {
    fn feed(&mut self, byte: u8) {
        const ALWAYS_SET: u8 = 1 << 3;
        const OVERFLOW: u8 = 0b11 << 6;
        if self.count == 0 && byte & ALWAYS_SET == 0 {
            return; // se ha perdido algo: se busca el siguiente comienzo
        }
        self.bytes[self.count] = byte;
        self.count += 1;
        let size = 3 + HAS_WHEEL.load(Ordering::Relaxed) as usize;
        if self.count < size {
            return;
        }
        self.count = 0;
        let [state, x, y, wheel] = core::mem::take(&mut self.bytes);
        // El noveno bit de cada desplazamiento, el del signo, va en el estado.
        let moved = |value: u8, sign: u8| value as i32 - ((state as i32) << sign & 0x100);
        let (x, y) = match state & OVERFLOW {
            0 => (moved(x, 4), moved(y, 3)),
            _ => (0, 0),
        };
        // En el ratón, arriba y girar hacia uno mismo son positivos.
        let wheel = ((wheel << 4) as i8 >> 4) as i32;
        window::mouse(x, -y, state & 0b111, -wheel);
    }
}

fn status() -> u8 {
    // SAFETY: leer el estado no cambia nada.
    unsafe { inb(CONTROL) }
}

/// Espera, con un límite, a que el controlador llegue a un estado.
fn wait(reached: impl Fn(u8) -> bool) -> bool {
    (0..100_000).any(|_| reached(status()))
}

fn send(port: u16, value: u8) {
    wait(|status| status & INPUT_FULL == 0);
    // SAFETY: solo se mandan órdenes documentadas del controlador.
    unsafe { outb(port, value) };
}

fn receive() -> Option<u8> {
    // SAFETY: hay un byte esperando.
    wait(|status| status & OUTPUT_FULL != 0).then(|| unsafe { inb(DATA) })
}

/// Manda una orden al ratón y espera a que la acepte.
fn mouse_command(command: u8) -> bool {
    send(CONTROL, 0xD4);
    send(DATA, command);
    receive() == Some(0xFA)
}

/// Prepara los dos puertos y empieza a atenderlos.
pub fn init() -> Result<(), crate::memory::OutOfMemory> {
    const INTERRUPTS: u8 = 0b11;
    const DISABLED: u8 = 0b11 << 4;
    const TRANSLATION: u8 = 1 << 6;
    if status() == 0xFF {
        return Ok(()); // no hay controlador
    }
    send(CONTROL, 0xAD);
    send(CONTROL, 0xA7);
    while status() & OUTPUT_FULL != 0 {
        // SAFETY: solo descarta lo que hubiera.
        unsafe { inb(DATA) };
    }
    send(CONTROL, 0x20);
    let configuration = receive().unwrap_or(0);
    send(CONTROL, 0x60);
    send(
        DATA,
        (configuration | TRANSLATION) & !INTERRUPTS & !DISABLED,
    );
    send(CONTROL, 0xAE);
    send(CONTROL, 0xA8);
    let has_mouse = mouse_command(0xF6);
    // Con estas tres velocidades seguidas, un ratón con rueda dice que la tiene.
    let has_wheel = [200, 100, 80]
        .into_iter()
        .all(|rate| mouse_command(0xF3) && mouse_command(rate))
        && mouse_command(0xF2)
        && receive() == Some(3);
    HAS_WHEEL.store(has_wheel, Ordering::Relaxed);
    let has_mouse = has_mouse && mouse_command(0xF4);
    send(DATA, 0xF4); // el teclado empieza a mandar
    receive();
    send(CONTROL, 0x60);
    send(DATA, (configuration | TRANSLATION | INTERRUPTS) & !DISABLED);
    if !has_mouse {
        crate::println!("Ratón: no hay");
    }
    READY.store(true, Ordering::Relaxed);
    scheduler::spawn("entrada", PRIORITY, serve)?;
    Ok(())
}

/// Recoge lo que haya. Lo llaman la interrupción y, por si se perdiera alguna,
/// cada tic.
pub fn poll() {
    if !READY.load(Ordering::Relaxed) {
        return;
    }
    let mut received = false;
    {
        let mut queue = QUEUE.lock();
        for _ in 0..32 {
            let status = status();
            if status & OUTPUT_FULL == 0 {
                break;
            }
            // SAFETY: hay un byte esperando.
            let byte = unsafe { inb(DATA) };
            queue.push(match status & FROM_MOUSE {
                0 => Item::Keyboard(byte),
                _ => Item::Mouse(byte),
            });
            received = true;
        }
    }
    if received {
        scheduler::wake(key());
    }
}

/// Una tecla que pide un programa con `SendInput`. Sigue el mismo camino que las del
/// teclado, detrás de las que ya hubiera.
pub fn pretend_key(by: u64, scan: u8, character: u16, flags: u32) {
    let down = flags & pretended::UP == 0;
    pretend(match flags & pretended::CHARACTER {
        0 => Item::Pretended(by, scan, flags & pretended::EXTENDED != 0, down),
        _ => Item::Character(by, character, down),
    });
}

/// Un movimiento, un botón o una vuelta de la rueda, por el mismo camino.
pub fn pretend_mouse(by: u64, flags: u32, place: (i32, i32), wheel: i32) {
    pretend(Item::PretendedMouse(by, flags, place, wheel));
}

/// Vuelve cuando ya ha tenido efecto: el programa puede preguntar enseguida por el puntero o
/// por una tecla.
fn pretend(item: Item) {
    if !READY.load(Ordering::Relaxed) {
        return; // nadie lo atendería
    }
    let turn = {
        let mut queue = QUEUE.lock();
        queue.push(item);
        queue.entered
    };
    scheduler::wake(key());
    let pending = || QUEUE.lock().served < turn;
    while pending() {
        scheduler::block_while(served_key(), pending);
    }
}

/// Lo que esperan los que fingen algo.
fn served_key() -> usize {
    key() + 1
}

fn key() -> usize {
    &raw const QUEUE as usize
}

/// Da una tecla a la ventana que tenga el foco o, si es de una consola o no hay ninguna, a
/// la consola. `by` es el hilo que la finge, o cero.
fn push(record: InputRecord, by: u64) {
    if let Some(console) = window::key(&record, by) {
        console.push(record);
    }
}

fn serve() {
    let mut keyboard = Keyboard::new();
    let mut mouse = Mouse::default();
    let mut busy = false;
    loop {
        if core::mem::take(&mut busy) {
            QUEUE.lock().served += 1;
            scheduler::wake(served_key());
        }
        let next = {
            let mut queue = QUEUE.lock();
            (queue.length > 0).then(|| {
                let next = queue.items[queue.start];
                queue.start = (queue.start + 1) % QUEUE_SIZE;
                queue.length -= 1;
                next
            })
        };
        busy = next.is_some();
        let by = match next {
            Some(Item::Pretended(by, ..) | Item::Character(by, ..)) => by,
            _ => 0,
        };
        let record = match next {
            Some(Item::Mouse(byte)) => {
                mouse.feed(byte);
                None
            }
            Some(Item::Keyboard(byte)) => keyboard.feed(byte),
            Some(Item::Pretended(_, scan, extended, down)) => keyboard.press(scan, extended, down),
            Some(Item::PretendedMouse(by, flags, place, wheel)) => {
                window::pretend_mouse(by, flags, place, wheel);
                None
            }
            Some(Item::Character(_, character, down)) => Some(keyboard::packet(character, down)),
            None => {
                scheduler::block_while(key(), || QUEUE.lock().length == 0);
                None
            }
        };
        let Some(record) = record else {
            continue;
        };
        push(record, by);
        if let Some(c) = keyboard.take_left_over() {
            let record = InputRecord {
                character: c as u32 as u16,
                ..record
            };
            push(record, by);
        }
    }
}
