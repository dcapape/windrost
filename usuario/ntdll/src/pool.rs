//! The thread pool, timers and waits, which are those of `kernel32`. Here they say in an `NTSTATUS`
//! whether they could be created, and leave the object where the caller says.

use crate::bridge::as_status;
use comun::nt::Status;

/// Those that give an object or null.
macro_rules! created {
    ($($name:ident = $old:literal($($arg:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(target: *mut u64, $($arg: $kind),*) -> Status {
            if target.is_null() {
                return Status::INVALID_PARAMETER;
            }
            let new = unsafe { kernel32!($old as fn($($kind),*) -> u64)($($arg),*) };
            if new == 0 {
                return Status::NO_MEMORY;
            }
            unsafe { *target = new };
            Status::SUCCESS
        }
    )* };
}

created! {
    TpAllocPool = "CreateThreadpool"(reserved: u64);
    TpAllocCleanupGroup = "CreateThreadpoolCleanupGroup"();
    TpAllocWork = "CreateThreadpoolWork"(callback: u64, context: u64, environment: u64);
    TpAllocTimer = "CreateThreadpoolTimer"(callback: u64, context: u64, environment: u64);
    TpAllocWait = "CreateThreadpoolWait"(callback: u64, context: u64, environment: u64);
    RtlCreateTimerQueue = "CreateTimerQueue"();
}

renamed! {
    TpReleasePool = "CloseThreadpool"(pool: u64) -> ();
    TpSetPoolMaxThreads = "SetThreadpoolThreadMaximum"(pool: u64, count: u32) -> ();
    TpReleaseCleanupGroup = "CloseThreadpoolCleanupGroup"(group: u64) -> ();
    TpReleaseCleanupGroupMembers = "CloseThreadpoolCleanupGroupMembers"(group: u64, cancel: i32,
        context: u64) -> ();
    TpPostWork = "SubmitThreadpoolWork"(work: u64) -> ();
    TpReleaseWork = "CloseThreadpoolWork"(work: u64) -> ();
    TpWaitForWork = "WaitForThreadpoolWorkCallbacks"(work: u64, cancel: i32) -> ();
    TpReleaseTimer = "CloseThreadpoolTimer"(timer: u64) -> ();
    TpSetTimer = "SetThreadpoolTimer"(timer: u64, due: u64, period: u32, window: u32) -> ();
    TpSetTimerEx = "SetThreadpoolTimerEx"(timer: u64, due: u64, period: u32, window: u32) -> i32;
    TpIsTimerSet = "IsThreadpoolTimerSet"(timer: u64) -> i32;
    TpWaitForTimer = "WaitForThreadpoolTimerCallbacks"(timer: u64, cancel: i32) -> ();
    TpReleaseWait = "CloseThreadpoolWait"(wait: u64) -> ();
    TpSetWait = "SetThreadpoolWait"(wait: u64, object: u64, due: u64) -> ();
    TpWaitForWait = "WaitForThreadpoolWaitCallbacks"(wait: u64, cancel: i32) -> ();
    TpDisassociateCallback = "DisassociateCurrentThreadFromCallback"(instance: u64) -> ();
    TpCallbackSetEventOnCompletion = "SetEventWhenCallbackReturns"(instance: u64, event: u64)
        -> ();
    TpCallbackReleaseSemaphoreOnCompletion = "ReleaseSemaphoreWhenCallbackReturns"(instance: u64,
        semaphore: u64, count: u32) -> ();
    TpCallbackReleaseMutexOnCompletion = "ReleaseMutexWhenCallbackReturns"(instance: u64,
        mutex: u64) -> ();
    TpCallbackLeaveCriticalSectionOnCompletion = "LeaveCriticalSectionWhenCallbackReturns"(
        instance: u64, section: u64) -> ();
    TpCallbackUnloadDllOnCompletion = "FreeLibraryWhenCallbackReturns"(instance: u64,
        module: u64) -> ();
}

same! {
    TpSetPoolMinThreads = "SetThreadpoolThreadMinimum"(pool: u64, count: u32);
    TpSimpleTryPost = "TrySubmitThreadpoolCallback"(callback: u64, context: u64,
        environment: u64);
    TpCallbackMayRunLong = "CallbackMayRunLong"(instance: u64);
    RtlQueueWorkItem = "QueueUserWorkItem"(callback: u64, context: u64, flags: u32);
    RtlSetIoCompletionCallback = "BindIoCompletionCallback"(file: u64, callback: u64, flags: u32);
    RtlUpdateTimer = "ChangeTimerQueueTimer"(queue: u64, timer: u64, due: u32, period: u32);
    RtlDeleteTimer = "DeleteTimerQueueTimer"(queue: u64, timer: u64, event: u64);
    RtlDeleteTimerQueueEx = "DeleteTimerQueueEx"(queue: u64, event: u64);
    RtlRegisterWait = "RegisterWaitForSingleObject"(target: u64, object: u64, callback: u64,
        context: u64, ms: u32, flags: u32);
    RtlDeregisterWaitEx = "UnregisterWaitEx"(wait: u64, event: u64);
    RtlDeregisterWait = "UnregisterWait"(wait: u64);
}

/// With the queue before the timer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateTimer(
    queue: u64,
    target: *mut u64,
    callback: u64,
    context: u64,
    due: u32,
    period: u32,
    flags: u32,
) -> Status {
    let create =
        kernel32!("CreateTimerQueueTimer" as fn(*mut u64, u64, u64, u64, u32, u32, u32) -> i32);
    as_status(|| unsafe { create(target, queue, callback, context, due, period, flags) })
}
