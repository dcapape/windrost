//! What a program tells about itself: the events it emits (ETW) and the system event log. Emitting
//! them works, as in Windows when nobody is listening. The event log does not exist, so it cannot
//! be opened.

use crate::thread::GetCurrentThreadId;
use crate::{Bool, FALSE, error, fail};
use alloc::collections::BTreeMap;
use comun::user::Lock;

/// Any number except zero, which would mean that it was not possible.
const HANDLE: u64 = 1;

// --- Emitir sucesos ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventRegister(
    _provider: *const u8,
    _callback: u64,
    _context: u64,
    handle: *mut u64,
) -> u32 {
    if handle.is_null() {
        return error::INVALID_PARAMETER;
    }
    unsafe { *handle = HANDLE };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn EventUnregister(handle: u64) -> u32 {
    match handle {
        0 => error::INVALID_HANDLE,
        _ => 0,
    }
}

/// Nobody is listening: there is nothing to do.
macro_rules! nobody_listens {
    ($($name:ident($($argument:ident),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($($argument: u64),*) -> u32 {
            0
        }
    )* };
}

nobody_listens! {
    EventEnabled(_handle, _event);
    EventProviderEnabled(_handle, _level, _keyword);
    EventSetInformation(_handle, _class, _information, _size);
    EventWrite(_handle, _event, _count, _data);
    EventWriteEx(_handle, _event, _filter, _flags, _activity, _related, _count, _data);
    EventWriteString(_handle, _level, _keyword, _text);
    EventWriteTransfer(_handle, _event, _activity, _related, _count, _data);
    GetTraceEnableFlags(_handle);
    UnregisterTraceGuids(_handle);
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTraceEnableLevel(_handle: u64) -> u8 {
    0
}

/// The activity each thread is in. Those that are in none are not listed.
static ACTIVITIES: Lock<BTreeMap<u32, u128>> = Lock::new(BTreeMap::new());

fn set_activity(new: u128) -> u128 {
    let thread = GetCurrentThreadId();
    let mut activities = ACTIVITIES.lock();
    let old = match new {
        0 => activities.remove(&thread),
        new => activities.insert(thread, new),
    };
    old.unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventActivityIdControl(what: u32, id: *mut u128) -> u32 {
    const GET: u32 = 1;
    const SET: u32 = 2;
    const CREATE: u32 = 3;
    const EXCHANGE: u32 = 4;
    const CREATE_AND_SET: u32 = 5;
    if id.is_null() {
        return error::INVALID_PARAMETER;
    }
    let create = || {
        let mut bytes = [0; 16];
        comun::random::fill(&mut bytes);
        u128::from_ne_bytes(bytes)
    };
    unsafe {
        let given = id.read_unaligned();
        let answer = match what {
            GET => {
                let activities = ACTIVITIES.lock();
                activities.get(&GetCurrentThreadId()).copied().unwrap_or(0)
            }
            SET => {
                set_activity(given);
                return 0;
            }
            CREATE => create(),
            EXCHANGE => set_activity(given),
            CREATE_AND_SET => set_activity(create()),
            _ => return error::INVALID_PARAMETER,
        };
        id.write_unaligned(answer);
    }
    0
}

/// The old form. The program would be notified that someone is listening, and it never happens.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterTraceGuidsW(
    _request: u64,
    _context: u64,
    _provider: *const u8,
    _count: u32,
    _classes: u64,
    _image: *const u16,
    _resource: *const u16,
    handle: *mut u64,
) -> u32 {
    if handle.is_null() {
        return error::INVALID_PARAMETER;
    }
    unsafe { *handle = HANDLE };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterTraceGuidsA(
    request: u64,
    context: u64,
    provider: *const u8,
    count: u32,
    classes: u64,
    _image: *const u8,
    _resource: *const u8,
    handle: *mut u64,
) -> u32 {
    let none = core::ptr::null();
    unsafe {
        RegisterTraceGuidsW(
            request, context, provider, count, classes, none, none, handle,
        )
    }
}

/// Only the notification that someone is listening gives it.
#[unsafe(no_mangle)]
pub extern "system" fn GetTraceLoggerHandle(_header: u64) -> u64 {
    fail(error::INVALID_PARAMETER);
    u64::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn TraceEvent(_session: u64, _event: u64) -> u32 {
    error::INVALID_HANDLE
}

/// The arguments that follow these are not looked at.
#[unsafe(no_mangle)]
pub extern "system" fn TraceMessage(_session: u64, _flags: u32, _id: u64, _number: u16) -> u32 {
    error::INVALID_HANDLE
}

// --- The event log ---

/// `RPC_S_SERVER_UNAVAILABLE`: what Windows gives with the service stopped.
const NO_SERVER: u32 = 1722;

#[unsafe(no_mangle)]
pub extern "system" fn RegisterEventSourceW(_machine: u64, _source: u64) -> u64 {
    fail(NO_SERVER) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterEventSourceA(machine: u64, source: u64) -> u64 {
    RegisterEventSourceW(machine, source)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeregisterEventSource(_log: u64) -> Bool {
    fail(error::INVALID_HANDLE)
}

macro_rules! no_log {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            _log: u64,
            _kind: u16,
            _category: u16,
            _event: u32,
            _user: u64,
            _texts: u16,
            _size: u32,
            _text: u64,
            _data: u64,
        ) -> Bool {
            fail(error::INVALID_HANDLE);
            FALSE
        }
    )* };
}

no_log! { ReportEventW ReportEventA }
