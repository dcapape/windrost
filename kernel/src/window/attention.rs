//! Ctrl+Alt+Del. Only whoever is at the computer can press it, and only `winlogon.exe` finds out: no
//! program can see it, keep it or pretend it, so what comes up is really of the system.

use super::{DESKTOP, Result};
use crate::layouts;
use crate::process::UserThread;
use comun::nt::Status;
use comun::nt::console::{InputRecord, LEFT_ALT, LEFT_CONTROL, RIGHT_ALT, RIGHT_CONTROL};
use comun::window::message;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Both the one that is alone and that of the numeric keypad, also when it writes a dot.
const DELETE: u16 = 0x53;

/// Del has been pressed with the others, and has not been released.
static IS_HELD: AtomicBool = AtomicBool::new(false);

/// Whether a key of the devices is for the system and nobody else has to see it. Only the input
/// thread calls it.
pub fn takes(record: &InputRecord) -> bool {
    if record.scan != DELETE {
        return false;
    }
    if record.down == 0 {
        return IS_HELD.swap(false, Relaxed);
    }
    if IS_HELD.load(Relaxed) {
        return true; // it repeats
    }
    let is_on = |keys: u32| record.state & keys != 0;
    // AltGr is both.
    let has_control =
        is_on(LEFT_CONTROL | RIGHT_CONTROL) || is_on(RIGHT_ALT) && layouts::has_alt_gr();
    if !is_on(LEFT_ALT | RIGHT_ALT) || !has_control || ask().is_err() {
        return false;
    }
    IS_HELD.store(true, Relaxed);
    true
}

/// Tells whoever attends to it. It fails if there is nobody: then it is a key like the others.
pub fn ask() -> Result {
    let mut desktop = DESKTOP.lock();
    let window = desktop.attention;
    desktop.window(window).map_err(|_| Status::NOT_FOUND)?;
    let message = desktop.message(window, message::ATTENTION, 0, 0);
    desktop.post(window, message)
}

pub fn watch(thread: &UserThread, handle: u32) -> Result {
    let mut desktop = DESKTOP.lock();
    desktop.owned(thread, handle)?;
    desktop.attention = handle;
    Ok(())
}
