//! Controlador PS/2: recoge lo que mandan el teclado y el ratón y lo reparte
//! desde un hilo propio.

use crate::arch::port::{inb, outb};
use crate::keyboard::Keyboard;
use crate::scheduler;
use crate::sync::SpinLock;
use crate::terminal;
use comun::nt::console::InputRecord;
use core::sync::atomic::{AtomicBool, Ordering};

const DATA: u16 = 0x60;
const CONTROL: u16 = 0x64;

const OUTPUT_FULL: u8 = 1 << 0;
const INPUT_FULL: u8 = 1 << 1;
const FROM_MOUSE: u8 = 1 << 5;

/// Por encima de los programas, para que respondan aunque la CPU esté ocupada.
const PRIORITY: u8 = 20;
const QUEUE_SIZE: usize = 512;

/// Bytes recibidos y aún sin atender. Si se llena, se pierden los nuevos.
struct Queue {
    bytes: [(bool, u8); QUEUE_SIZE],
    start: usize,
    length: usize,
}

static QUEUE: SpinLock<Queue> = SpinLock::new(Queue {
    bytes: [(false, 0); QUEUE_SIZE],
    start: 0,
    length: 0,
});

static READY: AtomicBool = AtomicBool::new(false);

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
    let has_mouse = mouse_command(0xF6) && mouse_command(0xF4);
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
            if queue.length < QUEUE_SIZE {
                let end = (queue.start + queue.length) % QUEUE_SIZE;
                queue.bytes[end] = (status & FROM_MOUSE != 0, byte);
                queue.length += 1;
            }
            received = true;
        }
    }
    if received {
        scheduler::wake(key());
    }
}

fn key() -> usize {
    &raw const QUEUE as usize
}

fn serve() {
    let mut keyboard = Keyboard::new();
    loop {
        let next = {
            let mut queue = QUEUE.lock();
            (queue.length > 0).then(|| {
                let next = queue.bytes[queue.start];
                queue.start = (queue.start + 1) % QUEUE_SIZE;
                queue.length -= 1;
                next
            })
        };
        match next {
            Some((true, _)) => {}
            Some((false, byte)) => {
                if let Some(record) = keyboard.feed(byte) {
                    terminal::push(record);
                    if let Some(c) = keyboard.take_left_over() {
                        terminal::push(InputRecord {
                            character: c as u32 as u16,
                            ..record
                        });
                    }
                }
            }
            None => scheduler::block_while(key(), || QUEUE.lock().length == 0),
        }
    }
}
