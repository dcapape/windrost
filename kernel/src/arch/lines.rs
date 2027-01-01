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
    id: u64,
    /// `None` if the device has none that can be used.
    line: Option<u8>,
    /// It is also called every so often, while its line is not known to work.
    is_polled: bool,
    attend: Attend,
}

struct Lines {
    listeners: Vec<Listener>,
    next: u64,
    /// Interrupts in a row that were nobody's, in each line.
    strange: [u32; COUNT],
}

const COUNT: usize = 16;
/// With so many in a row, someone is calling whom nobody attends, and it would not stop.
const TOO_MANY: u32 = 1000;

static LINES: SpinLock<Lines> = SpinLock::new(Lines {
    listeners: Vec::new(),
    next: 1,
    strange: [0; COUNT],
});

const UNKNOWN: u8 = 0;
const WORKING: u8 = 1;
const BROKEN: u8 = 2;
static STATES: [AtomicU8; COUNT] = [const { AtomicU8::new(UNKNOWN) }; COUNT];

/// From now on, `attend` is called when the device interrupts. Returns its line, or `None` if it has
/// none that can be used.
pub fn listen(device: Device, attend: Attend) -> Option<u8> {
    listen_for_now(device, attend).map(|(line, _)| line)
}

/// The same, for those that may stop: it also returns what `leave` wants.
pub fn listen_for_now(device: Device, attend: Attend) -> Option<(u8, u64)> {
    let line = usable(device)?;
    let id = add(&mut LINES.lock(), device, Some(line), false, attend);
    Some((line, id))
}

/// The same, for those that do not look at the device on their own: while its interrupts are not
/// known to arrive, `attend` is called every so often. Until `leave`, which wants what it returns.
pub fn listen_always(device: Device, attend: Attend) -> u64 {
    let line = usable(device);
    if line.is_some() {
        return add(&mut LINES.lock(), device, line, true, attend);
    }
    let mut lines = LINES.lock();
    let id = lines.next;
    lines.next += 1;
    lines.listeners.push(Listener {
        id,
        line,
        is_polled: true,
        attend,
    });
    id
}

fn usable(device: Device) -> Option<u8> {
    let line = device.line().filter(|&line| pic::is_for_devices(line))?;
    (STATES[line as usize].load(Ordering::Relaxed) != BROKEN).then_some(line)
}

fn add(lines: &mut Lines, device: Device, own: Option<u8>, is_polled: bool, attend: Attend) -> u64 {
    let line = own.unwrap_or_default();
    let is_new = lines.listeners.iter().all(|other| other.line != own);
    if is_new {
        // The rest of those that share it are only looked at.
        let others = pci::devices().filter(|other| other.line() == Some(line));
        others.for_each(Device::silence);
    }
    let id = lines.next;
    lines.next += 1;
    lines.listeners.push(Listener {
        id,
        line: own,
        is_polled,
        attend,
    });
    device.speak();
    if is_new {
        pic::allow(line);
    }
    id
}

/// Stops listening. When it returns, `attend` is not running nor will it. The device has to be
/// quiet already, or nobody would attend it.
pub fn leave(id: u64) {
    let gone = {
        let mut lines = LINES.lock();
        let at = lines.listeners.iter().position(|one| one.id == id);
        let gone = at.map(|at| lines.listeners.swap_remove(at));
        if let Some(line) = gone.as_ref().and_then(|gone| gone.line)
            && lines.listeners.iter().all(|other| other.line != Some(line))
        {
            pic::forbid(line);
        }
        gone
    };
    // It is freed without the lock.
    drop(gone);
}

/// From the interrupt of the clock.
pub fn poll() {
    let lines = LINES.lock();
    for listener in lines.listeners.iter().filter(|one| one.is_polled) {
        if !listener.line.is_some_and(works) {
            (listener.attend)();
        }
    }
}

/// Whether the interrupts of a line are known to arrive.
pub fn works(line: u8) -> bool {
    STATES[line as usize].load(Ordering::Relaxed) == WORKING
}

/// Called by the interrupt.
pub fn serve(line: u8) {
    let index = line as usize;
    let mut lines = LINES.lock();
    let Lines {
        listeners, strange, ..
    } = &mut *lines;
    let mut is_known = false;
    // All of them: more than one may have called.
    for listener in listeners
        .iter()
        .filter(|listener| listener.line == Some(line))
    {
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
