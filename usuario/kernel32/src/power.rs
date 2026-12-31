//! Power and physical memory: windrost does not suspend or use the battery, and does not take memory
//! away from programs, so almost everything is already as they ask.

use crate::memory::{VirtualAlloc, VirtualProtect};
use crate::sync::{CreateEventW, WaitForSingleObject};
use crate::{Bool, TRUE, error, fail};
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

/// Notifies when memory is short (0) or when there is plenty (1). Here it is never said to be
/// short.
#[unsafe(no_mangle)]
pub extern "system" fn CreateMemoryResourceNotification(kind: u32) -> u64 {
    match kind {
        0 | 1 => event(kind == 1),
        _ => fail(error::INVALID_PARAMETER) as u64,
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

/// It is just advice: pages arrive when they are used.
#[unsafe(no_mangle)]
pub extern "system" fn PrefetchVirtualMemory(
    _process: u64,
    _count: usize,
    _ranges: u64,
    _flags: u32,
) -> Bool {
    TRUE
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
