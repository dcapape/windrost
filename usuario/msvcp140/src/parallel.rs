//! `<ppltasks.h>` and `std::async`: tasks in the threads of the system.

use crate::crt::*;
use core::sync::atomic::{AtomicU32, Ordering};

/// `_Threadpool_chore`.
#[repr(C)]
pub struct Chore {
    work: u64,
    callback: extern "C" fn(*mut u8),
    data: *mut u8,
}

const FROM_ADDRESS: u32 = 4;
const SAME_COUNT: u32 = 2;

fn module_of(address: u64, flags: u32) -> u64 {
    let mut module = 0;
    // SAFETY: it only looks for the module.
    unsafe { GetModuleHandleExW(FROM_ADDRESS | flags, address, &mut module) };
    module
}

unsafe extern "system" fn run(instance: u64, chore: *mut Chore, _work: u64) {
    unsafe {
        let callback = (*chore).callback;
        // Its module was retained when it was scheduled.
        let module = module_of(callback as *const () as u64, SAME_COUNT);
        if module != 0 {
            FreeLibraryWhenCallbackReturns(instance, module);
        }
        callback((*chore).data);
    }
}

//= int Concurrency::details::_Schedule_chore(Concurrency::details::_Threadpool_chore*)
pub unsafe extern "C" fn schedule(chore: *mut Chore) -> i32 {
    unsafe {
        let work = CreateThreadpoolWork(run as *const () as u64, chore.cast(), 0);
        (*chore).work = work;
        if work == 0 {
            return GetLastError() as i32;
        }
        reschedule(chore)
    }
}

//= int Concurrency::details::_Reschedule_chore(const Concurrency::details::_Threadpool_chore*)
pub unsafe extern "C" fn reschedule(chore: *const Chore) -> i32 {
    unsafe {
        module_of((*chore).callback as *const () as u64, 0);
        SubmitThreadpoolWork((*chore).work);
    }
    0
}

//= void Concurrency::details::_Release_chore(Concurrency::details::_Threadpool_chore*)
pub unsafe extern "C" fn release(chore: *mut Chore) {
    unsafe {
        if (*chore).work != 0 {
            CloseThreadpoolWork((*chore).work);
            (*chore).work = 0;
        }
    }
}

//= void Concurrency::details::_ExceptionHolder::ReportUnhandledError()
//= void Concurrency::details::_ContextCallback::_Capture()
//= void Concurrency::details::_ContextCallback::_Reset()
//= void Concurrency::details::_TaskEventLogger::_LogCancelTask()
//= void Concurrency::details::_TaskEventLogger::_LogTaskCompleted()
//= void Concurrency::details::_TaskEventLogger::_LogTaskExecutionCompleted()
//= void Concurrency::details::_TaskEventLogger::_LogWorkItemCompleted()
//= void Concurrency::details::_TaskEventLogger::_LogWorkItemStarted()
pub extern "C" fn nothing(_this: *mut u8) {}

//= void Concurrency::details::_ContextCallback::_Assign(void*)
//= void Concurrency::details::_TaskEventLogger::_LogScheduleTask(bool)
pub extern "C" fn nothing_with(_this: *mut u8, _value: u64) {}

/// A `std::function`: 56 bytes of its own and the address of the object, which is often in them.
#[repr(C)]
pub struct Function {
    space: [u64; 7],
    object: *mut *const u64,
}

//= void Concurrency::details::_ContextCallback::_CallInContext(function<void()>,bool) const
pub unsafe extern "C" fn call_in_context(_this: *const u8, function: *mut Function, _ignore: bool) {
    /// Positions in the table of what a function keeps.
    const CALL: usize = 2;
    const DELETE: usize = 4;
    unsafe {
        let object = (*function).object;
        if object.is_null() {
            crate::throw::_Xbad_function_call();
        }
        let call: extern "C" fn(*mut *const u64) = core::mem::transmute(*(*object).add(CALL));
        let delete: extern "C" fn(*mut *const u64, bool) =
            core::mem::transmute(*(*object).add(DELETE));
        // The argument belongs to whoever receives it.
        crate::seh::finally(
            || call(object),
            || delete(object, !core::ptr::eq(object.cast(), function)),
        );
    }
}

//= static bool Concurrency::details::_ContextCallback::_IsCurrentOriginSTA()
//= static bool Concurrency::details::_Task_impl_base::_IsNonBlockingThread()
pub extern "C" fn no() -> bool {
    false
}

//= void Concurrency::details::_ReportUnobservedException()
pub extern "C" fn report() -> ! {
    // SAFETY: it is the way of Windows of ending on the spot, for a wrong argument.
    unsafe { core::arch::asm!("int 0x29", in("ecx") 5, options(noreturn)) }
}

//= long Concurrency::details::platform::GetCurrentThreadId()
pub extern "C" fn thread_id() -> i32 {
    // SAFETY: it receives nothing.
    unsafe { GetCurrentThreadId() as i32 }
}

//= u64 Concurrency::details::platform::CaptureCallstack(void**,u64,u64)
pub unsafe extern "C" fn call_stack(to: *mut u64, skip: usize, count: usize) -> usize {
    unsafe { RtlCaptureStackBackTrace(skip as u32 + 1, count as u32, to, 0) as usize }
}

//= uint Concurrency::details::platform::GetNextAsyncId()
pub extern "C" fn next_id() -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// `task_continuation_context`, which outside packaged programs only says that there is none.
#[repr(C)]
pub struct Context {
    callback: u64,
    inline: bool,
}

//= Concurrency::task_continuation_context::ctor()
pub unsafe extern "C" fn context(this: *mut Context) -> *mut Context {
    unsafe {
        this.write(Context {
            callback: 0,
            inline: false,
        });
    }
    this
}

/// Whether the program was installed from the store.
//= __crtIsPackagedApp
pub extern "C" fn is_packaged() -> i32 {
    0
}
