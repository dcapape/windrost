//! What a debugger uses: objects that get what happens in other programs, and the registers of
//! their threads.

use crate::syscalls::{
    NtClose, NtContinue, NtControlThreadAlert, NtCreateExtra, NtGetContextThread, NtObjectControl,
    NtQueryInformationThread, NtResumeThread, NtSetThreadRegisters, NtSuspendThread,
    NtWriteVirtualMemory,
};
use comun::nt::{
    CURRENT_THREAD, ClientId, Context, ObjectAttributes, StateChange, Status,
    ThreadBasicInformation, control, object,
};
use core::ptr;

/// `TEB.DbgSsReserved[1]`.
const DEBUG_OBJECT: usize = 0x16A8;

fn debug_object() -> *mut u64 {
    crate::teb().cast::<u8>().wrapping_add(DEBUG_OBJECT).cast()
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgUiGetThreadDebugObject() -> u64 {
    // SAFETY: the environment block is always valid.
    unsafe { *debug_object() }
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgUiSetThreadDebugObject(object: u64) {
    // SAFETY: only this thread looks at it.
    unsafe { *debug_object() = object };
}

/// The thread ends, and what it was debugging with it.
pub fn leave() {
    let object = DbgUiGetThreadDebugObject();
    if object != 0 {
        DbgUiSetThreadDebugObject(0);
        // SAFETY: it was that of this thread.
        unsafe { NtClose(object) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateDebugObject(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    flags: u32,
) -> Status {
    const ENDS_WITH_IT: u32 = 1;
    if flags & !ENDS_WITH_IT != 0 {
        return Status::INVALID_PARAMETER;
    }
    let flag = flags as u8;
    unsafe { NtCreateExtra(handle, access, attributes, object::DEBUG, &flag, 1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDebugActiveProcess(process: u64, object: u64) -> Status {
    unsafe { NtObjectControl(control::DEBUG_PROCESS, object, process, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRemoveProcessDebug(process: u64, object: u64) -> Status {
    unsafe { NtObjectControl(control::LEAVE_PROCESS, object, process, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWaitForDebugEvent(
    object: u64,
    alertable: u8,
    timeout: *const i64,
    change: *mut StateChange,
) -> Status {
    let (change, alertable) = (change as u64, alertable as u64);
    let timeout = timeout as u64;
    crate::syscalls::deliver(unsafe {
        NtObjectControl(
            control::WAIT_DEBUG_EVENT,
            object,
            change,
            alertable,
            timeout,
            0,
        )
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDebugContinue(
    object: u64,
    who: *const ClientId,
    answer: Status,
) -> Status {
    let (who, answer) = (who as u64, answer.0 as u64);
    unsafe { NtObjectControl(control::ANSWER_DEBUG_EVENT, object, who, answer, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetInformationDebugObject(
    object: u64,
    class: u32,
    data: *const u32,
    size: u32,
    needed: *mut u32,
) -> Status {
    const FLAGS: u32 = 1;
    const ENDS_WITH_IT: u32 = 1;
    if class != FLAGS {
        return Status::INVALID_PARAMETER;
    }
    if !needed.is_null() {
        unsafe { *needed = 4 };
    }
    if size != 4 {
        return Status::INFO_LENGTH_MISMATCH;
    }
    let flags = unsafe { *data };
    if flags & !ENDS_WITH_IT != 0 {
        return Status::INVALID_PARAMETER;
    }
    unsafe { NtObjectControl(control::SET_DEBUG_FLAGS, object, flags as u64, 0, 0, 0) }
}

/// Each thread that debugs has its own object.
#[unsafe(no_mangle)]
pub extern "system" fn DbgUiConnectToDbg() -> Status {
    const EVERYTHING: u32 = 0x1F_000F;
    const ENDS_WITH_IT: u32 = 1;
    match DbgUiGetThreadDebugObject() {
        // SAFETY: only this thread looks at it.
        0 => unsafe { NtCreateDebugObject(debug_object(), EVERYTHING, ptr::null(), ENDS_WITH_IT) },
        _ => Status::SUCCESS,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiWaitStateChange(
    change: *mut StateChange,
    timeout: *const i64,
) -> Status {
    unsafe { NtWaitForDebugEvent(DbgUiGetThreadDebugObject(), 1, timeout, change) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiContinue(who: *const ClientId, answer: Status) -> Status {
    unsafe { NtDebugContinue(DbgUiGetThreadDebugObject(), who, answer) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiStopDebugging(process: u64) -> Status {
    unsafe { NtRemoveProcessDebug(process, DbgUiGetThreadDebugObject()) }
}

/// Starts debugging a program, which stops as soon as it can.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiDebugActiveProcess(process: u64) -> Status {
    unsafe {
        let status = NtDebugActiveProcess(process, DbgUiGetThreadDebugObject());
        if !status.is_success() {
            return status;
        }
        let status = DbgUiIssueRemoteBreakin(process);
        if !status.is_success() {
            DbgUiStopDebugging(process);
        }
        status
    }
}

/// The thread that a debugger creates to stop a program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiRemoteBreakin(_argument: u64) -> ! {
    unsafe {
        if crate::debug::is_being_debugged() {
            stop();
        }
        crate::thread::RtlExitUserThread(0)
    }
}

/// Stops for the debugger. If nobody attends to it, the program goes on.
pub fn stop() {
    unsafe extern "system" fn go_on(pointers: *const comun::unwind::ExceptionPointers) -> i32 {
        unsafe {
            let (record, context) = ((*pointers).record, (*pointers).context);
            match Status((*record).code) {
                Status::BREAKPOINT => {
                    (*context).rip += 1;
                    -1
                }
                _ => 0,
            }
        }
    }
    let watcher = crate::exception::RtlAddVectoredExceptionHandler(1, go_on);
    crate::misc::DbgBreakPoint();
    crate::exception::RtlRemoveVectoredExceptionHandler(watcher);
}

/// This DLL is at the same address in all the programs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiIssueRemoteBreakin(process: u64) -> Status {
    let start = DbgUiRemoteBreakin as *const () as u64;
    let (mut thread, mut who) = (0, ClientId::default());
    unsafe {
        let status = crate::more::RtlCreateUserThread(
            process,
            0,
            0,
            0,
            0,
            0,
            start,
            0,
            &mut thread,
            &mut who,
        );
        if status.is_success() {
            NtClose(thread);
        }
        status
    }
}

unsafe fn information_of(thread: u64) -> ThreadBasicInformation {
    let mut information = ThreadBasicInformation::default();
    let size = size_of::<ThreadBasicInformation>() as u32;
    let place = (&raw mut information).cast();
    unsafe { NtQueryInformationThread(thread, 0, place, size, ptr::null_mut()) };
    information
}

/// Where the environment block of a thread is, or zero.
unsafe fn block_of(thread: u64) -> u64 {
    unsafe { information_of(thread) }.teb
}

/// From `DBGUI_WAIT_STATE_CHANGE` to `DEBUG_EVENT`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiConvertStateChangeStructure(
    change: *const StateChange,
    target: *mut u64,
) -> Status {
    const TEXT: u64 = 0x4001_0006;
    const FAILURE: u64 = 0x4001_0007;
    let change = unsafe { &*change };
    let data = &change.data;
    // Each event takes up at most 0xA0 bytes after its code and who it is about.
    let mut event = [0_u64; 20];
    let low = |value: u64| value & 0xFFFF_FFFF;
    let code = match change.state {
        // Thread, where its block is and its start; before, its subsystem.
        StateChange::NEW_THREAD => {
            event[..3].copy_from_slice(&[data[0], unsafe { block_of(data[0]) }, data[2]]);
            2
        }
        // Process and thread; then subsystem, file, base, debug information and start.
        StateChange::NEW_PROCESS => {
            event[..5].copy_from_slice(&[data[3], data[0], data[1], data[4], data[5]]);
            event[5] = unsafe { block_of(data[1]) };
            event[6] = data[7];
            event[8] = 1;
            3
        }
        StateChange::THREAD_ENDS => {
            event[0] = low(data[0]);
            4
        }
        StateChange::PROCESS_ENDS => {
            event[0] = low(data[0]);
            5
        }
        // The arguments of the exception are the length and the text.
        StateChange::EXCEPTION if low(data[0]) == TEXT => {
            event[0] = data[5];
            event[1] = (data[4] & 0xFFFF) << 16;
            8
        }
        StateChange::EXCEPTION if low(data[0]) == FAILURE => {
            event[0] = low(data[4]) | data[5] << 32;
            9
        }
        // The record of the exception, and whether it is the first time.
        StateChange::EXCEPTION | StateChange::BREAKPOINT | StateChange::STEP => {
            event = *data;
            event[19] = low(event[19]);
            1
        }
        // File, base, debug information and name.
        StateChange::NEW_IMAGE => {
            event[..4].copy_from_slice(&data[..4]);
            event[4] = 1;
            6
        }
        StateChange::IMAGE_LEAVES => {
            event[0] = data[0];
            7
        }
        _ => return Status::UNSUCCESSFUL,
    };
    unsafe {
        *target = code | low(change.who.process) << 32;
        *target.add(1) = low(change.who.thread);
        target
            .add(2)
            .copy_from_nonoverlapping(event.as_ptr(), event.len());
    }
    Status::SUCCESS
}

// --- Threads ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetContextThread(thread: u64, context: *const Context) -> Status {
    unsafe {
        // From then on, it is somewhere else.
        if thread == CURRENT_THREAD || is_current(thread) {
            return NtContinue(context, 0);
        }
        NtSetThreadRegisters(thread, context)
    }
}

unsafe fn is_current(thread: u64) -> bool {
    // SAFETY: the environment block is always valid.
    unsafe { block_of(thread) == crate::teb() as u64 }
}

/// If its wait can be interrupted, it ends.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlertThread(thread: u64) -> Status {
    match thread {
        0 => Status::INVALID_HANDLE,
        thread => unsafe { NtControlThreadAlert(thread) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlertResumeThread(thread: u64, before: *mut u32) -> Status {
    unsafe {
        let status = NtAlertThread(thread);
        match status.is_success() {
            true => NtResumeThread(thread, before),
            false => status,
        }
    }
}

/// Makes a thread go through a function, as if it had been called where it is. With the context,
/// it is its first argument, and the function can go back with it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRemoteCall(
    process: u64,
    thread: u64,
    function: u64,
    count: u32,
    arguments: *const u64,
    passes_context: u8,
    is_suspended: u8,
) -> Status {
    const MOST: usize = 4;
    let count = count as usize;
    let first = (passes_context != 0) as usize;
    if first + count > MOST {
        return Status::INVALID_PARAMETER;
    }
    let call = || unsafe {
        let mut context: Context = core::mem::zeroed();
        context.flags = Context::FULL;
        NtGetContextThread(thread, &mut context).ok()?;
        let before = context;
        let write = |place: u64, data: *const u8, size: usize| {
            NtWriteVirtualMemory(process, place, data, size as u64, ptr::null_mut()).ok()
        };
        // Below what it is using, aligned as a `call` leaves it.
        let mut stack = (before.registers[Context::RSP] - 0x100) & !63;
        // The order of the registers of the arguments: rcx, rdx, r8 and r9.
        const PLACES: [usize; MOST] = [1, 2, 8, 9];
        if first == 1 {
            stack -= (size_of::<Context>() as u64).next_multiple_of(64);
            write(stack, (&raw const before).cast(), size_of::<Context>())?;
            context.registers[PLACES[0]] = stack;
        }
        for at in 0..count {
            context.registers[PLACES[first + at]] = *arguments.add(at);
        }
        stack -= 0x28;
        write(stack, (&raw const before.rip).cast(), 8)?;
        context.registers[Context::RSP] = stack;
        context.rip = function;
        NtSetThreadRegisters(thread, &context).ok()?;
        Ok(())
    };
    if is_suspended == 0 {
        let status = unsafe { NtSuspendThread(thread, ptr::null_mut()) };
        if !status.is_success() {
            return status;
        }
    }
    let result: Result<(), Status> = call();
    if is_suspended == 0 {
        unsafe { NtResumeThread(thread, ptr::null_mut()) };
    }
    match result {
        Ok(()) => Status::SUCCESS,
        Err(status) => status,
    }
}

/// `INITIAL_TEB`: the stack that whoever creates a thread has prepared.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InitialStack {
    old_base: u64,
    old_limit: u64,
    base: u64,
    limit: u64,
    start: u64,
}

/// What a thread that comes with everything already made has at the end of its stack.
#[repr(C)]
struct Prepared {
    context: Context,
    base: u64,
    limit: u64,
}

/// It starts like the others, and then moves on to its own stack and its own registers.
unsafe extern "system" fn start_prepared(prepared: *const Prepared) -> u32 {
    unsafe {
        if (*prepared).base != 0 {
            let teb = crate::teb();
            (*teb).stack_base = (*prepared).base;
            (*teb).stack_limit = (*prepared).limit;
        }
        NtContinue(&(*prepared).context, 0).0
    }
}

/// The one from before `NtCreateThreadEx`: with its registers and its stack already prepared.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateThread(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    process: u64,
    who: *mut ClientId,
    context: *const Context,
    stack: *const InitialStack,
    is_suspended: u8,
) -> Status {
    let context = unsafe { *context };
    let (base, limit) = match unsafe { stack.as_ref() } {
        None => (0, 0),
        Some(stack) if stack.old_base == 0 => (stack.base, stack.limit),
        Some(stack) => (stack.old_base, stack.old_limit),
    };
    let prepared = Prepared {
        context,
        base,
        limit,
    };
    let size = size_of::<Prepared>() as u64;
    let place = context.registers[Context::RSP].wrapping_sub(size + 0x80) & !63;
    let create = crate::syscalls::NtCreateThreadEx;
    unsafe {
        let data = (&raw const prepared).cast();
        let status = NtWriteVirtualMemory(process, place, data, size, ptr::null_mut());
        if !status.is_success() {
            return status;
        }
        let start = start_prepared as *const () as u64;
        let suspended = (is_suspended != 0) as u32;
        let status = create(
            target, access, attributes, process, start, place, suspended, 0, 0, 0, 0,
        );
        if status.is_success()
            && let Some(who) = who.as_mut()
        {
            let information = information_of(*target);
            *who = ClientId {
                process: information.process_id,
                thread: information.thread_id,
            };
        }
        status
    }
}
