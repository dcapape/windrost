//! Power and physical memory: windrost does not suspend or use the battery, and only takes memory away
//! from programs when there is not enough, so almost everything is already as they ask.

use crate::memory::{VirtualAlloc, VirtualProtect};
use crate::native::NtObjectControl;
use crate::processes::{ReadProcessMemory, VirtualQueryEx};
use crate::sync::{CreateEventW, WaitForSingleObject};
use crate::{Bool, TRUE, error, fail};
use comun::nt::{MemoryBasicInformation, control};
use comun::user::Lock;
use core::ptr;

/// `SYSTEM_POWER_STATUS`.
#[repr(C)]
pub struct PowerStatus {
    is_plugged: u8,
    battery: u8,
    percent: u8,
    is_saving: u8,
    /// What is left and how long it lasts when full, in seconds.
    left: u32,
    full: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemPowerStatus(target: *mut PowerStatus) -> Bool {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u32 = u32::MAX;
    unsafe {
        target.write(PowerStatus {
            is_plugged: 1,
            battery: NO_BATTERY,
            percent: u8::MAX,
            is_saving: 0,
            left: UNKNOWN,
            full: UNKNOWN,
        });
    }
    TRUE
}

/// An unnamed event, just so that there is something to close with `CloseHandle`.
fn event(is_set: bool) -> u64 {
    // SAFETY: no pointer is passed to it.
    unsafe { CreateEventW(ptr::null(), TRUE, is_set as Bool, ptr::null()) }
}

/// Asking for the machine not to suspend or the screen not to turn off: they never do.
#[unsafe(no_mangle)]
pub extern "system" fn PowerCreateRequest(_reason: u64) -> u64 {
    event(false)
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerSetRequest(_request: u64, _kind: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerClearRequest(_request: u64, _kind: u32) -> Bool {
    TRUE
}

/// Notifies when memory is short (0) or when there is plenty (1).
#[unsafe(no_mangle)]
pub extern "system" fn CreateMemoryResourceNotification(kind: u32) -> u64 {
    if kind > 1 {
        return fail(error::INVALID_PARAMETER) as u64;
    }
    let mut handle = 0;
    // SAFETY: the kernel writes the handle there.
    let status = unsafe {
        let target = (&raw mut handle) as u64;
        NtObjectControl(control::MEMORY_EVENT, target, kind.into(), 0, 0, 0)
    };
    match crate::check(status) {
        TRUE => handle,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryMemoryResourceNotification(
    notification: u64,
    is_so: *mut Bool,
) -> Bool {
    const FAILED: u32 = u32::MAX;
    let state = WaitForSingleObject(notification, 0);
    unsafe { *is_so = (state == 0) as Bool };
    (state != FAILED) as Bool
}

/// `WIN32_MEMORY_RANGE_ENTRY`.
#[repr(C)]
pub struct Range {
    start: u64,
    size: usize,
}

/// Brings what is going to be used soon. Only what comes from a file: the rest would take up memory
/// before it is needed. It is just advice, so nothing is said about what cannot be read.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PrefetchVirtualMemory(
    process: u64,
    count: usize,
    ranges: *const Range,
    flags: u32,
) -> Bool {
    if count == 0 || ranges.is_null() || flags != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees the list.
    for range in unsafe { core::slice::from_raw_parts(ranges, count) } {
        let end = range.start.saturating_add(range.size as u64);
        unsafe { prefetch(process, range.start, end) };
    }
    TRUE
}

/// Reading it is enough, and the kernel does it: it does not matter if it stops being there meanwhile.
unsafe fn prefetch(process: u64, mut at: u64, end: u64) {
    const COMMITTED: u32 = 0x1000;
    /// Of a file that is mapped, or of a program.
    const OF_A_FILE: [u32; 2] = [0x4_0000, 0x100_0000];
    const FORBIDDEN: u32 = 0x101;
    let mut room = [0_u8; 4096];
    while at < end {
        let mut found = MemoryBasicInformation::default();
        let size = size_of::<MemoryBasicInformation>();
        // SAFETY: both of them have that size.
        if unsafe { VirtualQueryEx(process, at, &mut found, size) } == 0 {
            return;
        }
        let next = (found.base + found.size).max(at + 1).min(end);
        let is_wanted = found.state == COMMITTED
            && OF_A_FILE.contains(&found.kind)
            && found.protection & FORBIDDEN == 0;
        while is_wanted && at < next {
            let part = (next - at).min(room.len() as u64 - at % room.len() as u64);
            let target = room.as_mut_ptr();
            let none = ptr::null_mut();
            // SAFETY: the room has that size.
            unsafe { ReadProcessMemory(process, at, target, part as usize, none) };
            at += part;
        }
        at = next;
    }
}

/// What a program can take up has no limit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessWorkingSetSizeEx(
    _process: u64,
    least: *mut usize,
    most: *mut usize,
    flags: *mut u32,
) -> Bool {
    /// Those that Windows has if they are not changed.
    const LEAST: usize = 200 << 10;
    const MOST: usize = 1380 << 10;
    /// They are approximate.
    const NOT_ENFORCED: u32 = 0b1010;
    unsafe {
        *least = LEAST;
        *most = MOST;
        if !flags.is_null() {
            *flags = NOT_ENFORCED;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWorkingSetSizeEx(
    _process: u64,
    _least: usize,
    _most: usize,
    _flags: u32,
) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn K32EmptyWorkingSet(_process: u64) -> Bool {
    TRUE
}

/// Makes the other processors finish writing whatever they have halfway. Changing the permissions
/// of a page in use forces them to stop, and stopping is enough.
#[unsafe(no_mangle)]
pub extern "system" fn FlushProcessWriteBuffers() {
    const COMMIT: u32 = 0x3000;
    const READ_ONLY: u32 = 2;
    const READ_WRITE: u32 = 4;
    const PAGE: u64 = 4096;
    static PAGE_USED: Lock<u64> = Lock::new(0);
    let mut page = PAGE_USED.lock();
    if *page == 0 {
        *page = VirtualAlloc(0, PAGE, COMMIT, READ_WRITE);
    }
    let mut old = 0;
    // SAFETY: the page is only from here, and is written while it can be.
    unsafe {
        if *page != 0 {
            ptr::write_volatile(*page as *mut u8, 1);
        }
        VirtualProtect(*page, PAGE, READ_ONLY, &mut old);
        VirtualProtect(*page, PAGE, READ_WRITE, &mut old);
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}

/// Makes another thread stop waiting for a pipe or a console. Those of the disk do not wait.
#[unsafe(no_mangle)]
pub extern "system" fn CancelSynchronousIo(thread: u64) -> Bool {
    let mut io = comun::nt::IoStatus::default();
    // SAFETY: if the handle is not valid, the kernel rejects it.
    crate::check(unsafe {
        crate::native::NtCancelSynchronousIoFile(thread, core::ptr::null(), &mut io)
    })
}
