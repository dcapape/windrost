//! Which threads have initialized COM and how they wait.

use crate::lazy::lazy;
use crate::{ALONE, CO_E_NOTINITIALIZED, E_INVALIDARG, S_OK, state};
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetLastError() -> u32;
    fn GetModuleHandleA(name: *const u8) -> u64;
    fn GetTickCount64() -> u64;
    fn WaitForMultipleObjectsEx(
        count: u32,
        handles: *const u64,
        all: i32,
        ms: u32,
        alertable: i32,
    ) -> u32;
}

lazy! { c"user32.dll":
    fn DispatchMessageW(message: *const [u64; 6]) -> u64;
    fn PeekMessageW(message: *mut [u64; 6], window: u64, first: u32, last: u32, flags: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn TranslateMessage(message: *const [u64; 6]) -> i32;
}

struct Process {
    /// Threads that have initialized COM to share it.
    shared: u32,
    /// The first one that initialized it for itself alone, or zero.
    main: u32,
}

static PROCESS: Lock<Process> = Lock::new(Process { shared: 0, main: 0 });

/// A thread has gone from one state to another (see `state`).
pub fn changed(before: u64, after: u64) {
    let mut process = PROCESS.lock();
    // SAFETY: it has no requirements.
    let thread = unsafe { GetCurrentThreadId() };
    match (before, after) {
        (0, after) if after & ALONE == 0 => process.shared += 1,
        (0, _) if process.main == 0 => process.main = thread,
        (before, 0) if before & ALONE == 0 => process.shared -= 1,
        (_, 0) if process.main == thread => process.main = 0,
        _ => {}
    }
}

/// While some thread shares COM, the ones that have not initialized it are with it.
pub fn is_shared() -> bool {
    PROCESS.lock().shared > 0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetApartmentType(kind: *mut i32, qualifier: *mut i32) -> i32 {
    const CURRENT: i32 = -1;
    const SINGLE: i32 = 0;
    const SHARED: i32 = 1;
    const MAIN: i32 = 3;
    const IMPLICIT: i32 = 1;
    if kind.is_null() || qualifier.is_null() {
        return E_INVALIDARG;
    }
    let process = PROCESS.lock();
    let (found, detail, status) = match state() {
        0 if process.shared > 0 => (SHARED, IMPLICIT, S_OK),
        0 => (CURRENT, 0, CO_E_NOTINITIALIZED),
        state if state & ALONE == 0 => (SHARED, 0, S_OK),
        // SAFETY: it has no requirements.
        _ if process.main == unsafe { GetCurrentThreadId() } => (MAIN, 0, S_OK),
        _ => (SINGLE, 0, S_OK),
    };
    unsafe {
        *kind = found;
        *qualifier = detail;
    }
    status
}

/// Handles the messages that have reached the thread's windows. Without `all`, only those that
/// another thread is waiting for.
unsafe fn attend(all: bool) {
    const REMOVE: u32 = 1;
    const ONLY_SENT: u32 = 0x40 << 16;
    const QUIT: u32 = 0x12;
    let mut message = [0u64; 6];
    unsafe {
        if !all {
            PeekMessageW(&mut message, 0, 0, 0, ONLY_SENT);
            return;
        }
        while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
            if message[1] as u32 == QUIT {
                // It is for the program's loop.
                PostQuitMessage(message[2] as i32);
                return;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Waits without leaving the thread's windows hanging. COM need not have been initialized.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoWaitForMultipleHandles(
    flags: u32,
    ms: u32,
    count: u32,
    handles: *const u64,
    index: *mut u32,
) -> i32 {
    const RPC_E_NO_SYNC: i32 = 0x8001_0120_u32 as i32;
    const RPC_S_CALLPENDING: i32 = 0x8001_0115_u32 as i32;
    const WAIT_ALL: u32 = 1;
    const ALERTABLE: u32 = 2;
    const DISPATCH_WINDOW_MESSAGES: u32 = 0x10;
    const TIMEOUT: u32 = 0x102;
    const FAILED: u32 = u32::MAX;
    /// How often the messages are looked at while waiting.
    const TURN_MS: u64 = 10;
    if index.is_null() || handles.is_null() && count > 0 {
        return E_INVALIDARG;
    }
    unsafe { *index = 0 };
    if count == 0 {
        return RPC_E_NO_SYNC;
    }
    let (all, alertable) = (flags & WAIT_ALL, flags & ALERTABLE);
    let wait =
        |ms| unsafe { WaitForMultipleObjectsEx(count, handles, all as i32, ms, alertable as i32) };
    // SAFETY: the name ends in a null.
    let has_windows =
        state() & ALONE != 0 && unsafe { GetModuleHandleA(c"user32.dll".as_ptr().cast()) } != 0;
    let result = if has_windows {
        // SAFETY: it has no requirements.
        let now = || unsafe { GetTickCount64() };
        let start = now();
        loop {
            unsafe { attend(flags & DISPATCH_WINDOW_MESSAGES != 0) };
            let left = match ms {
                u32::MAX => TURN_MS,
                _ => (ms as u64).saturating_sub(now() - start),
            };
            let result = wait(left.min(TURN_MS) as u32);
            if result != TIMEOUT || left == 0 {
                break result;
            }
        }
    } else {
        wait(ms)
    };
    if result == FAILED {
        // `HRESULT_FROM_WIN32`.
        return (0x8007_0000 | unsafe { GetLastError() } & 0xFFFF) as i32;
    }
    unsafe { *index = result };
    if result == TIMEOUT {
        RPC_S_CALLPENDING
    } else {
        S_OK
    }
}

/// No library has been loaded to create objects: there is none to release.
#[unsafe(no_mangle)]
pub extern "system" fn CoFreeUnusedLibraries() {}

/// It is only useful with objects of another process, and here all of them are the program's own.
#[unsafe(no_mangle)]
pub extern "system" fn CoAllowSetForegroundWindow(object: u64, _reserved: u64) -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    if object == 0 {
        E_INVALIDARG
    } else {
        E_NOINTERFACE
    }
}
