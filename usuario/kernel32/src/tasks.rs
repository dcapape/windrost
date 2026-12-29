//! `avrt`: threads that cannot arrive late, such as those of sound. There is no service that
//! reserves processor time for them: they are only given more priority than the others.

use crate::memory::{LocalAlloc, LocalFree};
use crate::text::{pointer, to_wide, wide};
use crate::thread::{GetCurrentThread, GetCurrentThreadId, GetThreadPriority, SetThreadPriority};
use crate::{Bool, TRUE, error, fail};
use alloc::string::String;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const INVALID_TASK_NAME: u32 = 1550;
const INVALID_TASK_INDEX: u32 = 1551;
/// The ones that come with Windows, in its registry.
const TASKS: [&str; 9] = [
    "Audio",
    "Capture",
    "DisplayPostProcessing",
    "Distribution",
    "Games",
    "Low Latency",
    "Playback",
    "Pro Audio",
    "Window Manager",
];
const ABOVE_NORMAL: i32 = 1;
const HIGHEST: i32 = 2;

pub struct Raised {
    thread: u32,
    before: i32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmThreadCharacteristicsW(
    task: *const u16,
    index: *mut u32,
) -> u64 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let task = String::from_utf16_lossy(unsafe { wide(task) });
    if !TASKS.iter().any(|known| known.eq_ignore_ascii_case(&task)) {
        fail(INVALID_TASK_NAME);
        return 0;
    }
    if index.is_null() {
        fail(INVALID_TASK_INDEX);
        return 0;
    }
    let raised = LocalAlloc(0, size_of::<Raised>()) as *mut Raised;
    if raised.is_null() {
        fail(error::NOT_ENOUGH_MEMORY);
        return 0;
    }
    let thread = GetCurrentThread();
    // SAFETY: the block has just been requested, and the caller guarantees the number.
    unsafe {
        raised.write(Raised {
            thread: GetCurrentThreadId(),
            before: GetThreadPriority(thread),
        });
        // The first thread of a group of them brings a zero.
        if *index == 0 {
            *index = NEXT.fetch_add(1, Relaxed);
        }
    }
    SetThreadPriority(thread, HIGHEST);
    raised as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmThreadCharacteristicsA(
    task: *const u8,
    index: *mut u32,
) -> u64 {
    unsafe { AvSetMmThreadCharacteristicsW(pointer(&to_wide(task)), index) }
}

/// Two tasks at once: the first one that exists is enough.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmMaxThreadCharacteristicsW(
    first: *const u16,
    second: *const u16,
    index: *mut u32,
) -> u64 {
    unsafe {
        match AvSetMmThreadCharacteristicsW(first, index) {
            0 => AvSetMmThreadCharacteristicsW(second, index),
            raised => raised,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmMaxThreadCharacteristicsA(
    first: *const u8,
    second: *const u8,
    index: *mut u32,
) -> u64 {
    unsafe {
        let (first, second) = (to_wide(first), to_wide(second));
        AvSetMmMaxThreadCharacteristicsW(pointer(&first), pointer(&second), index)
    }
}

/// Only the thread itself can do it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvRevertMmThreadCharacteristics(raised: *mut Raised) -> Bool {
    // SAFETY: it is one of those that were given.
    unsafe {
        if raised.is_null() || (*raised).thread != GetCurrentThreadId() {
            return fail(error::INVALID_HANDLE);
        }
        SetThreadPriority(GetCurrentThread(), (*raised).before);
        LocalFree(raised.cast());
    }
    TRUE
}

/// `AVRT_PRIORITY`: from -2 to 2.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AvSetMmThreadPriority(raised: *mut Raised, priority: i32) -> Bool {
    // SAFETY: same as above.
    if raised.is_null() || unsafe { (*raised).thread } != GetCurrentThreadId() {
        return fail(error::INVALID_HANDLE);
    }
    let priority = match priority {
        1.. => HIGHEST,
        0 => ABOVE_NORMAL,
        _ => 0,
    };
    SetThreadPriority(GetCurrentThread(), priority)
}

macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::NOT_SUPPORTED)
        }
    )* };
}

// Threads that take turns in order, and how much is reserved for the rest.
unsupported! {
    AvQuerySystemResponsiveness AvRtCreateThreadOrderingGroup AvRtCreateThreadOrderingGroupExA
    AvRtCreateThreadOrderingGroupExW AvRtJoinThreadOrderingGroup AvRtWaitOnThreadOrderingGroup
    AvRtLeaveThreadOrderingGroup AvRtDeleteThreadOrderingGroup
}
