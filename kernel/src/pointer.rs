//! What is chosen of the mouse, of the touchpad and of how the pointer looks.

use crate::sync::Mutex;
use crate::window;
use crate::{inventory, kept};
use comun::mouse::{CHOICES, LOOK, MouseOptions, OPTIONS, PointerLook, Scale, Wheel};
use comun::nt::Status;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const NAME: &str = "raton";

static CHOSEN: Mutex<MouseOptions> = Mutex::new(MouseOptions::USUAL);
/// What there is on disk. It is held while writing, so that nobody writes at the same time.
static ON_DISK: Mutex<MouseOptions> = Mutex::new(MouseOptions::USUAL);
static HAS_TOUCHPAD: AtomicBool = AtomicBool::new(false);

pub fn options() -> MouseOptions {
    MouseOptions {
        has_touchpad: HAS_TOUCHPAD.load(Relaxed).into(),
        has_touch_screen: inventory::has_touch_screen().into(),
        ..*CHOSEN.lock()
    }
}

pub fn set_options(new: MouseOptions) -> Result<(), Status> {
    if !new.is_valid() {
        return Err(Status::INVALID_PARAMETER);
    }
    let new = MouseOptions {
        has_touchpad: 0,
        has_touch_screen: 0,
        ..new
    };
    let old = core::mem::replace(&mut *CHOSEN.lock(), new);
    if old != new {
        kept::changed();
    }
    Ok(())
}

pub fn has_touchpad() {
    HAS_TOUCHPAD.store(true, Relaxed);
}

/// What the pointer moves when a mouse or the touchpad says that it has moved.
pub fn scale(by: (i32, i32), is_touchpad: bool) -> (i32, i32) {
    static SCALES: Mutex<[Scale; 2]> = Mutex::new([Scale::NONE; 2]);
    let options = *CHOSEN.lock();
    SCALES.lock()[usize::from(is_touchpad)].apply(by, is_touchpad, &options)
}

/// What the programs are told that the wheel has turned when two fingers scroll.
pub fn turn(by: i32) -> i32 {
    static WHEEL: Mutex<Wheel> = Mutex::new(Wheel::NONE);
    let options = *CHOSEN.lock();
    WHEEL.lock().apply(by, &options)
}

/// The left button is the first bit and the right one the second.
pub fn arrange(buttons: u8) -> u8 {
    match CHOSEN.lock().is_swapped {
        0 => buttons,
        _ => buttons & !0b11 | (buttons & 1) << 1 | buttons >> 1 & 1,
    }
}

/// Puts what there was the last time, if there is anything.
pub fn restore() {
    restore_look();
    // The last ones, which are not chosen, were not there before.
    let saved = kept::read(NAME).filter(|numbers| numbers.len() >= CHOICES);
    let saved = saved.map(|numbers| {
        let mut all = [0; OPTIONS];
        all.iter_mut()
            .zip(numbers)
            .for_each(|(to, from)| *to = from);
        all
    });
    if let Some(saved) = saved.map(MouseOptions::from_numbers)
        && set_options(saved).is_ok()
    {
        *ON_DISK.lock() = saved;
    }
}

/// Writes it, if it is not what is on disk.
pub fn save() {
    save_look();
    let now = *CHOSEN.lock();
    let mut on_disk = ON_DISK.lock();
    if now != *on_disk && kept::write(NAME, &now.numbers()).is_ok() {
        *on_disk = now;
    }
}

const LOOK_NAME: &str = "puntero";

static LOOK_CHOSEN: Mutex<PointerLook> = Mutex::new(PointerLook::USUAL);
static LOOK_ON_DISK: Mutex<PointerLook> = Mutex::new(PointerLook::USUAL);

/// How the pointers of the system are drawn.
pub fn look() -> PointerLook {
    *LOOK_CHOSEN.lock()
}

pub fn set_look(new: PointerLook) -> Result<(), Status> {
    if !new.is_valid() {
        return Err(Status::INVALID_PARAMETER);
    }
    let old = core::mem::replace(&mut *LOOK_CHOSEN.lock(), new);
    if old != new {
        kept::changed();
        window::show_look();
    }
    Ok(())
}

fn restore_look() {
    let saved = kept::read(LOOK_NAME).and_then(|numbers| numbers.first_chunk::<LOOK>().copied());
    if let Some(saved) = saved.map(PointerLook::from_numbers)
        && set_look(saved).is_ok()
    {
        *LOOK_ON_DISK.lock() = saved;
    }
}

fn save_look() {
    let now = look();
    let mut on_disk = LOOK_ON_DISK.lock();
    if now != *on_disk && kept::write(LOOK_NAME, &now.numbers()).is_ok() {
        *on_disk = now;
    }
}
