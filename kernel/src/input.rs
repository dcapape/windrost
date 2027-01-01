//! PS/2 driver: collects what the keyboard and the mouse send and dispatches it from a thread of
//! its own, along with what comes from those of USB and Bluetooth.

use crate::arch::port::{inb, outb};
use crate::host;
use crate::inventory;
use crate::keyboard::{self, Keyboard};
use crate::pointer;
use crate::scheduler::{self, WaitFor};
use crate::sync::SpinLock;
use crate::window::{self, Movement};
use ::bluetooth::hid::Input;
use comun::device::kind;
use comun::mouse::NOTCH;
use comun::nt::console::InputRecord;
use comun::window::pretended;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

const DATA: u16 = 0x60;
const CONTROL: u16 = 0x64;

const OUTPUT_FULL: u8 = 1 << 0;
const INPUT_FULL: u8 = 1 << 1;
const FROM_MOUSE: u8 = 1 << 5;

/// Above the programs, so that they respond even if the CPU is busy.
const PRIORITY: u8 = 20;
const QUEUE_SIZE: usize = 512;

#[derive(Clone, Copy)]
enum Item {
    Mouse(u8),
    Keyboard(u8),
    /// What comes from a USB or a Bluetooth device.
    Other(Input),
    /// The touchpad: the movement, the buttons and the wheel.
    Touchpad((i32, i32), u8, i32),
    /// A key simulated by a thread: code, whether it is an extended one and whether it is pressed.
    Pretended(u64, u8, bool, bool),
    /// A character without a key, and whether it is pressed.
    Character(u64, u16, bool),
    /// The simulated mouse, with the data of `mouse_event`: flags, position and wheel.
    PretendedMouse(u64, u32, (i32, i32), i32),
}

/// What has been received and not yet handled. If it fills up, new data is lost.
struct Queue {
    items: [Item; QUEUE_SIZE],
    start: usize,
    length: usize,
    /// How many have come in since boot, and how many have been fully handled.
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

/// What has arrived since `forget_seen`: keys and movements of the PS/2 devices and of the others, and
/// Enter and Escape from any of them.
pub const KEYS: u8 = 1 << 0;
pub const MOUSE: u8 = 1 << 1;
pub const OTHER_KEYS: u8 = 1 << 2;
pub const OTHER_MOUSE: u8 = 1 << 3;
pub const ENTER: u8 = 1 << 4;
pub const ESCAPE: u8 = 1 << 5;
static SEEN: AtomicU8 = AtomicU8::new(0);

pub fn seen() -> u8 {
    SEEN.load(Ordering::Relaxed)
}

pub fn forget_seen() {
    SEEN.store(0, Ordering::Relaxed);
}

/// Of a key, its code when it is pressed.
fn see(source: u8, code: Option<u8>) {
    let which = match code {
        Some(0x1C) => ENTER,
        Some(0x01) => ESCAPE,
        _ => 0,
    };
    SEEN.fetch_or(source | which, Ordering::Relaxed);
}

static READY: AtomicBool = AtomicBool::new(false);
/// The mouse sends a fourth byte with how far the wheel turns.
static HAS_WHEEL: AtomicBool = AtomicBool::new(false);
/// The buttons that are pressed in the PS/2 mouse, in the others and in the touchpad.
static BUTTONS: [AtomicU8; 3] = [const { AtomicU8::new(0) }; 3];
/// Those of the keyboards.
static LIGHTS: AtomicU8 = AtomicU8::new(0);
/// How long it takes a key to repeat and then how often it does, in milliseconds.
static REPETITION: [AtomicU32; 2] = [AtomicU32::new(500), AtomicU32::new(33)];

/// A partially received mouse movement.
#[derive(Default)]
struct Mouse {
    bytes: [u8; 4],
    count: usize,
    /// The last place that the host has given.
    place: Option<[u32; 2]>,
}

impl Mouse {
    /// Returns whether a button has just been released.
    fn feed(&mut self, byte: u8) -> bool {
        const ALWAYS_SET: u8 = 1 << 3;
        const OVERFLOW: u8 = 0b11 << 6;
        if self.count == 0 && byte & ALWAYS_SET == 0 {
            return false; // something has been lost: look for the next start
        }
        self.bytes[self.count] = byte;
        self.count += 1;
        let size = 3 + HAS_WHEEL.load(Ordering::Relaxed) as usize;
        if self.count < size {
            return false;
        }
        self.count = 0;
        let [state, x, y, wheel] = core::mem::take(&mut self.bytes);
        // The ninth bit of each displacement, the sign one, is in the status.
        let moved = |value: u8, sign: u8| value as i32 - ((state as i32) << sign & 0x100);
        let (x, y) = match state & OVERFLOW {
            0 => (moved(x, 4), moved(y, 3)),
            _ => (0, 0),
        };
        // On the mouse, up and turning towards oneself are positive.
        let wheel = ((wheel << 4) as i8 >> 4) as i32;
        let buttons = state & 0b111;
        // VirtualBox gives the place apart, and moves the mouse a little so that it is asked for.
        let place = host::pointer();
        let movement = match place {
            // A program may have put the pointer elsewhere, and there it stays until it is moved.
            Some(_) if place == self.place => Movement::By(0, 0),
            Some(place) => Movement::To(place),
            None => by_mouse(x, -y),
        };
        self.place = place;
        move_mouse(0, movement, buttons, -wheel * NOTCH)
    }
}

fn by_mouse(x: i32, y: i32) -> Movement {
    let (x, y) = pointer::scale((x, y), false);
    Movement::By(x, y)
}

/// Moves the pointer, which is the same for all of them. Returns whether a button has just been
/// released.
fn move_mouse(which: usize, movement: Movement, buttons: u8, wheel: i32) -> bool {
    let before = BUTTONS[which].swap(buttons, Ordering::Relaxed);
    let all = BUTTONS.iter().map(|one| one.load(Ordering::Relaxed));
    window::mouse(movement, all.fold(0, |all, one| all | one), wheel);
    before & !buttons != 0
}

fn status() -> u8 {
    // SAFETY: reading the status changes nothing.
    unsafe { inb(CONTROL) }
}

/// Waits, with a limit, for the controller to reach a state.
fn wait(reached: impl Fn(u8) -> bool) -> bool {
    (0..100_000).any(|_| reached(status()))
}

fn send(port: u16, value: u8) {
    wait(|status| status & INPUT_FULL == 0);
    // SAFETY: only documented controller commands are sent.
    unsafe { outb(port, value) };
}

fn receive() -> Option<u8> {
    // SAFETY: there is a byte waiting.
    wait(|status| status & OUTPUT_FULL != 0).then(|| unsafe { inb(DATA) })
}

/// Sends a command to the mouse and waits for it to be accepted.
fn mouse_command(command: u8) -> bool {
    send(CONTROL, 0xD4);
    send(DATA, command);
    receive() == Some(0xFA)
}

/// Prepares both ports and starts serving them.
pub fn init() -> Result<(), crate::memory::OutOfMemory> {
    const INTERRUPTS: u8 = 0b11;
    const DISABLED: u8 = 0b11 << 4;
    const TRANSLATION: u8 = 1 << 6;
    if status() == 0xFF {
        return Ok(()); // there is no controller
    }
    send(CONTROL, 0xAD);
    send(CONTROL, 0xA7);
    while status() & OUTPUT_FULL != 0 {
        // SAFETY: it only discards whatever was there.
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
    // With these three rates in a row, a mouse with a wheel says that it has one.
    let has_wheel = [200, 100, 80]
        .into_iter()
        .all(|rate| mouse_command(0xF3) && mouse_command(rate))
        && mouse_command(0xF2)
        && receive() == Some(3);
    HAS_WHEEL.store(has_wheel, Ordering::Relaxed);
    let has_mouse = has_mouse && mouse_command(0xF4);
    send(DATA, 0xF4); // the keyboard starts sending
    receive();
    send(CONTROL, 0x60);
    send(DATA, (configuration | TRANSLATION | INTERRUPTS) & !DISABLED);
    if !has_mouse {
        crate::println!("Ratón: no hay");
    }
    inventory::add(kind::KEYBOARD, "i8042");
    if has_mouse {
        inventory::add(kind::MOUSE, "i8042");
    }
    READY.store(true, Ordering::Relaxed);
    scheduler::spawn("entrada", PRIORITY, serve)?;
    Ok(())
}

/// Collects whatever there is. It is called by the interrupt and, in case one were lost, on every
/// tick.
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
            // SAFETY: there is a byte waiting.
            let byte = unsafe { inb(DATA) };
            queue.push(match status & FROM_MOUSE {
                0 => {
                    see(KEYS, Some(byte));
                    Item::Keyboard(byte)
                }
                _ => {
                    see(MOUSE, None);
                    Item::Mouse(byte)
                }
            });
            received = true;
        }
    }
    if received {
        scheduler::wake(key());
    }
}

/// What has come from the USB or Bluetooth keyboards and mice.
pub fn deliver(all: &[Input]) {
    if all.is_empty() || !READY.load(Ordering::Relaxed) {
        return;
    }
    {
        let mut queue = QUEUE.lock();
        for &one in all {
            match one {
                Input::Key(code, _, is_down) => see(OTHER_KEYS, is_down.then_some(code)),
                Input::Mouse(..) => see(OTHER_MOUSE, None),
            }
            queue.push(Item::Other(one));
        }
    }
    scheduler::wake(key());
}

/// What has come from the touchpad. The wheel is in parts of a notch.
pub fn deliver_touch(by: (i32, i32), buttons: u8, wheel: i32) {
    if !READY.load(Ordering::Relaxed) {
        return;
    }
    see(OTHER_MOUSE, None);
    QUEUE.lock().push(Item::Touchpad(by, buttons, wheel));
    scheduler::wake(key());
}

pub fn lights() -> u8 {
    LIGHTS.load(Ordering::Relaxed)
}

/// How long it takes a key to repeat and then how often it does, in milliseconds. The PS/2
/// keyboards do it on their own.
pub fn repetition() -> (u32, u32) {
    let [delay, every] = &REPETITION;
    (delay.load(Ordering::Relaxed), every.load(Ordering::Relaxed))
}

/// A key requested by a program with `SendInput`. It follows the same path as those of the
/// keyboard, behind any that were already there.
pub fn pretend_key(by: u64, scan: u8, character: u16, flags: u32) {
    let down = flags & pretended::UP == 0;
    pretend(match flags & pretended::CHARACTER {
        0 => Item::Pretended(by, scan, flags & pretended::EXTENDED != 0, down),
        _ => Item::Character(by, character, down),
    });
}

/// A movement, a button or a turn of the wheel, along the same path.
pub fn pretend_mouse(by: u64, flags: u32, place: (i32, i32), wheel: i32) {
    pretend(Item::PretendedMouse(by, flags, place, wheel));
}

/// Returns once it has taken effect: the program may ask right away about the pointer or a key.
fn pretend(item: Item) {
    if !READY.load(Ordering::Relaxed) {
        return; // nobody would handle it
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

/// What those who simulate something wait for.
fn served_key() -> usize {
    key() + 1
}

fn key() -> usize {
    &raw const QUEUE as usize
}

/// Gives a key to the window that has the focus or, if it belongs to a console or there is none, to
/// the console. `by` is the thread that simulates it, or zero.
fn push(record: InputRecord, by: u64) {
    if let Some(console) = window::key(&record, by) {
        console.push(record);
    }
}

/// How a held key repeats. The keyboard takes it upside down: zero is the fastest.
pub fn set_repeat(delay: u32, speed: u32) {
    const SET: u8 = 0xF3;
    const ACCEPTED: u8 = 0xFA;
    // From 2.5 to 30 times per second.
    let every = 1_000_000 / (2500 + speed.min(31) * 27_500 / 31);
    REPETITION[0].store((delay.min(3) + 1) * 250, Ordering::Relaxed);
    REPETITION[1].store(every, Ordering::Relaxed);
    if !READY.load(Ordering::Relaxed) {
        return;
    }
    let value = (delay.min(3) << 5 | (31 - speed.min(31))) as u8;
    let mut received = false;
    {
        // With this held nobody else reads what arrives, and what is not the answer is kept.
        let mut queue = QUEUE.lock();
        for byte in [SET, value] {
            send(DATA, byte);
            for _ in 0..16 {
                if !wait(|status| status & OUTPUT_FULL != 0) {
                    break;
                }
                let is_mouse = status() & FROM_MOUSE != 0;
                // SAFETY: there is a byte waiting.
                match unsafe { inb(DATA) } {
                    byte if is_mouse => queue.push(Item::Mouse(byte)),
                    ACCEPTED => break,
                    byte => queue.push(Item::Keyboard(byte)),
                }
                received = true;
            }
        }
    }
    if received {
        scheduler::wake(key());
    }
}

fn now_ms() -> u64 {
    scheduler::ticks() * 1000 / scheduler::TICKS_PER_SECOND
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
        match next {
            Some(Item::Mouse(byte)) => {
                if mouse.feed(byte) {
                    keyboard.release(false);
                }
            }
            Some(Item::Keyboard(byte)) => keyboard.feed(byte, now_ms()),
            Some(Item::Other(Input::Key(scan, extended, down))) => {
                keyboard.handle((scan, extended), down, now_ms());
            }
            Some(Item::Other(Input::Mouse(x, y, buttons, wheel))) => {
                if move_mouse(1, by_mouse(x, y), buttons, wheel * NOTCH) {
                    keyboard.release(false);
                }
            }
            Some(Item::Touchpad(by, buttons, wheel)) => {
                let (x, y) = pointer::scale(by, true);
                if move_mouse(2, Movement::By(x, y), buttons, pointer::turn(wheel)) {
                    keyboard.release(false);
                }
            }
            Some(Item::Pretended(_, scan, extended, down)) => keyboard.press(scan, extended, down),
            Some(Item::PretendedMouse(by, flags, place, wheel)) => {
                window::pretend_mouse(by, flags, place, wheel);
            }
            Some(Item::Character(_, character, down)) => {
                push(keyboard::packet(character, down), by);
            }
            None => {
                let due = keyboard.due();
                let until = due.map(|due| due * scheduler::TICKS_PER_SECOND / 1000 + 1);
                let is_early = || due.is_none_or(|due| now_ms() < due);
                scheduler::block(WaitFor::Key(key()), until, || {
                    QUEUE.lock().length == 0 && is_early()
                });
                keyboard.check(now_ms());
            }
        }
        while let Some(record) = keyboard.take() {
            push(record, by);
        }
        LIGHTS.store(keyboard.lights(), Ordering::Relaxed);
    }
}
