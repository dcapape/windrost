//! Debugging other programs.

use crate::native::*;
use crate::sync::timeout;
use crate::{Bool, FALSE, TRUE, check, error, fail};
use alloc::vec::Vec;
use comun::nt::{ClientId, StateChange, Status, answer, rights};
use comun::user::Lock;

/// `DEBUG_EVENT`.
type Event = [u64; 22];

/// What the program gets without asking for it, and is closed when what it is about ends.
struct Kept {
    process: u32,
    /// Zero if it is that of the process itself.
    thread: u32,
    handle: u64,
    has_ended: bool,
}

static KEPT: Lock<Vec<Kept>> = Lock::new(Vec::new());

fn keep(who: &ClientId, thread: u64, handle: u64) {
    KEPT.lock().push(Kept {
        process: who.process as u32,
        thread: thread as u32,
        handle,
        has_ended: false,
    });
}

/// The same as `WaitForDebugEventEx`: here the texts of `OutputDebugStringW` are always given in
/// the page of the system.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForDebugEvent(event: *mut Event, ms: u32) -> Bool {
    let interval = timeout(ms);
    let limit = interval
        .as_ref()
        .map_or(core::ptr::null(), |i| i as *const i64);
    let mut change = StateChange::default();
    let status = loop {
        // SAFETY: the pointers are valid during the call.
        match unsafe { DbgUiWaitStateChange(&mut change, limit) } {
            Status::USER_APC | Status::ALERTED => {}
            status => break status,
        }
    };
    if status == Status::TIMEOUT {
        return fail(error::SEM_TIMEOUT);
    }
    if check(status) == FALSE {
        return FALSE;
    }
    let who = change.who;
    match change.state {
        StateChange::NEW_PROCESS => {
            keep(&who, 0, change.data[0]);
            keep(&who, who.thread, change.data[1]);
        }
        StateChange::NEW_THREAD => keep(&who, who.thread, change.data[0]),
        StateChange::THREAD_ENDS | StateChange::PROCESS_ENDS => {
            let is_process = change.state == StateChange::PROCESS_ENDS;
            let mut kept = KEPT.lock();
            let ended = kept.iter_mut().filter(|one| {
                one.process == who.process as u32 && (is_process || one.thread == who.thread as u32)
            });
            ended.for_each(|one| one.has_ended = true);
        }
        _ => {}
    }
    check(unsafe { DbgUiConvertStateChangeStructure(&change, event.cast()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForDebugEventEx(event: *mut Event, ms: u32) -> Bool {
    unsafe { WaitForDebugEvent(event, ms) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ContinueDebugEvent(process: u32, thread: u32, status: u32) -> Bool {
    let who = ClientId {
        process: process as u64,
        thread: thread as u64,
    };
    // SAFETY: the pointer is valid during the call.
    if check(unsafe { DbgUiContinue(&who, Status(status)) }) == FALSE {
        return FALSE;
    }
    if Status(status) != answer::LATER {
        let ended: Vec<Kept> = KEPT
            .lock()
            .extract_if(.., |one| one.has_ended && one.process == process)
            .collect();
        for one in ended {
            crate::file::CloseHandle(one.handle);
        }
    }
    TRUE
}

/// What is needed from a process to debug it.
const NEEDED: u32 = rights::process::SUSPEND
    | rights::process::CREATE_THREAD
    | rights::process::MEMORY
    | rights::process::READ_MEMORY
    | rights::process::WRITE_MEMORY
    | rights::process::QUERY;

fn with_process(id: u32, action: impl FnOnce(u64) -> Status) -> Bool {
    let process = crate::processes::OpenProcess(NEEDED, FALSE, id);
    if process == 0 {
        return FALSE;
    }
    let status = action(process);
    crate::file::CloseHandle(process);
    check(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn DebugActiveProcess(id: u32) -> Bool {
    if check(DbgUiConnectToDbg()) == FALSE {
        return FALSE;
    }
    // SAFETY: the handle is valid during the call.
    with_process(id, |process| unsafe { DbgUiDebugActiveProcess(process) })
}

#[unsafe(no_mangle)]
pub extern "system" fn DebugActiveProcessStop(id: u32) -> Bool {
    // SAFETY: likewise.
    let result = with_process(id, |process| unsafe { DbgUiStopDebugging(process) });
    if result != FALSE {
        let own: Vec<Kept> = KEPT
            .lock()
            .extract_if(.., |one| one.process == id)
            .collect();
        for one in own {
            crate::file::CloseHandle(one.handle);
        }
    }
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn DebugSetProcessKillOnExit(ends: Bool) -> Bool {
    let object = DbgUiGetThreadDebugObject();
    if object == 0 {
        return fail(error::INVALID_HANDLE);
    }
    let flags = (ends != FALSE) as u32;
    // SAFETY: the pointer is valid during the call.
    check(unsafe { NtSetInformationDebugObject(object, 1, &flags, 4, core::ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub extern "system" fn DebugBreakProcess(process: u64) -> Bool {
    // SAFETY: if the handle is not valid, it is rejected.
    check(unsafe { DbgUiIssueRemoteBreakin(process) })
}
