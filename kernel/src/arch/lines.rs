//! The interrupt lines of the PCI devices, which arrive through the 8259s. Several devices can share
//! one, so each of them is asked whether it was its own.
//!
//! Nobody has to trust that they arrive: until the first one does, and if a line turns out not to be
//! usable, `works` says no, and the device has to be looked at every so often.

use super::pci::{self, Device};
use super::pic;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering};

/// Attends the device and says whether it was the one that interrupted. It is called with
/// interrupts disabled.
pub type Attend = Box<dyn Fn() -> bool + Send>;

struct Listener {
    line: u8,
    attend: Attend,
}

struct Lines {
    listeners: Vec<Listener>,
    /// Interrupts in a row that were nobody's, in each line.
    strange: [u32; COUNT],
}

const COUNT: usize = 16;
/// With so many in a row, someone is calling whom nobody attends, and it would not stop.
const TOO_MANY: u32 = 1000;

static LINES: SpinLock<Lines> = SpinLock::new(Lines {
    listeners: Vec::new(),
    strange: [0; COUNT],
});

const UNKNOWN: u8 = 0;
const WORKING: u8 = 1;
const BROKEN: u8 = 2;
static STATES: [AtomicU8; COUNT] = [const { AtomicU8::new(UNKNOWN) }; COUNT];

/// From now on, `attend` is called when the device interrupts. Returns its line, or `None` if it has
/// none that can be used.
pub fn listen(device: Device, attend: Attend) -> Option<u8> {
    let line = device.line().filter(|&line| pic::is_for_devices(line))?;
    if STATES[line as usize].load(Ordering::Relaxed) == BROKEN {
        return None;
    }
    let mut lines = LINES.lock();
    let is_new = lines.listeners.iter().all(|other| other.line != line);
    if is_new {
        // The rest of those that share it are only looked at.
        let others = pci::devices().filter(|other| other.line() == Some(line));
        others.for_each(Device::silence);
    }
    lines.listeners.push(Listener { line, attend });
    device.speak();
    if is_new {
        pic::allow(line);
    }
    Some(line)
}

/// Whether the interrupts of a line are known to arrive.
pub fn works(line: u8) -> bool {
    STATES[line as usize].load(Ordering::Relaxed) == WORKING
}

/// Called by the interrupt.
pub fn serve(line: u8) {
    let index = line as usize;
    let mut lines = LINES.lock();
    let Lines { listeners, strange } = &mut *lines;
    let mut is_known = false;
    // All of them: more than one may have called.
    for listener in listeners.iter().filter(|listener| listener.line == line) {
        is_known |= (listener.attend)();
    }
    if is_known {
        strange[index] = 0;
        STATES[index].store(WORKING, Ordering::Relaxed);
        return;
    }
    strange[index] += 1;
    if strange[index] >= TOO_MANY {
        pic::forbid(line);
        STATES[index].store(BROKEN, Ordering::Relaxed);
    }
}
