//! Reading and writing, including operations left pending (`OVERLAPPED`).

use crate::native::*;
use crate::sync::WaitForSingleObject;
use crate::{Bool, FALSE, SetLastError, TRUE, check, error, fail};
use comun::nt::{IoStatus, Status};
use core::ptr;

const INFINITE: u32 = u32::MAX;

/// The first two fields are the `IO_STATUS_BLOCK` of the operation.
#[repr(C)]
pub struct Overlapped {
    internal: u64,
    transferred: u64,
    offset: i64,
    event: u64,
}

impl Overlapped {
    pub fn at(offset: i64) -> Self {
        Self {
            internal: 0,
            transferred: 0,
            offset,
            event: 0,
        }
    }

    pub fn with_event(event: u64) -> Self {
        Self {
            event,
            ..Self::at(0)
        }
    }
}

/// How an operation is requested from the kernel.
pub struct Request {
    pub io: *mut IoStatus,
    pub event: u64,
    pub routine: u64,
    pub context: u64,
    offset: *const i64,
}

/// Performs an operation with the arguments of `ReadFile` and `WriteFile`. Without `OVERLAPPED` it
/// waits for it to finish, and `handle` is what it waits on.
pub unsafe fn transfer(
    handle: u64,
    count: *mut u32,
    overlapped: *mut Overlapped,
    operation: impl FnOnce(&Request) -> Status,
) -> Status {
    let mut own = IoStatus::default();
    let mut request = Request {
        io: &mut own,
        event: 0,
        routine: 0,
        context: 0,
        offset: ptr::null(),
    };
    if !overlapped.is_null() {
        request.io = overlapped.cast();
        let event = unsafe { (*overlapped).event };
        // If there is nothing but that bit, the kernel will say that it is not valid.
        request.event = if event == 1 { event } else { event & !1 };
        // With that bit no notification is wanted on the port of the file.
        if event & 1 == 0 {
            request.context = overlapped as u64;
        }
        request.offset = unsafe { &raw const (*overlapped).offset };
    }
    unsafe {
        if !count.is_null() {
            *count = 0;
        }
        let io = request.io;
        let mut status = operation(&request);
        if status == Status::PENDING && overlapped.is_null() {
            status = wait_for(handle, io, INFINITE, FALSE);
        }
        if status != Status::PENDING && !status.is_failure() && !count.is_null() {
            *count = (*io).information as u32;
        }
        status
    }
}

/// Waits on the file itself for an operation to finish, and says how it has finished. If the wait
/// ends for another reason, it returns which.
unsafe fn wait_for(handle: u64, io: *const IoStatus, ms: u32, alertable: Bool) -> Status {
    // The kernel changes it from outside this thread.
    let status = || Status(unsafe { (&raw const (*io).status).read_volatile() } as u32);
    let start = crate::time::GetTickCount64();
    while status() == Status::PENDING {
        let waited = crate::time::GetTickCount64() - start;
        let left = match ms {
            INFINITE => INFINITE,
            _ if waited >= ms as u64 => return Status::TIMEOUT,
            _ => ms - waited as u32,
        };
        let result = crate::sync::WaitForSingleObjectEx(handle, left, alertable);
        if result == Status::USER_APC.0 {
            return Status::USER_APC;
        }
        // What has finished may be another operation, or perhaps this cannot be waited on: then it
        // is checked from time to time.
        if status() == Status::PENDING && result != Status::TIMEOUT.0 {
            crate::thread::SleepEx(1, FALSE);
        }
    }
    status()
}

/// A pending operation has not failed, but it is reported as an error.
pub fn finish(status: Status) -> Bool {
    match status {
        Status::PENDING => fail(error::IO_PENDING),
        _ => check(status),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFile(
    handle: u64,
    buffer: *const u8,
    length: u32,
    written: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let status = unsafe {
        transfer(handle, written, overlapped, |r| {
            let key = ptr::null();
            NtWriteFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    };
    finish(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFile(
    handle: u64,
    buffer: *mut u8,
    length: u32,
    read: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let status = unsafe {
        transfer(handle, read, overlapped, |r| {
            let key = ptr::null();
            NtReadFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    };
    // The end of the file is not an error: zero bytes are read.
    if status == Status::END_OF_FILE && overlapped.is_null() {
        return TRUE;
    }
    // Neither is a Ctrl+C while reading from the keyboard.
    if status == Status::CANCELLED {
        check(status);
        return TRUE;
    }
    finish(status)
}

macro_rules! by_pages {
    ($($(#[$doc:meta])* $name:ident = $native:ident;)*) => { $(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            file: u64,
            pages: *const u64,
            length: u32,
            _reserved: *const u32,
            overlapped: *mut Overlapped,
        ) -> Bool {
            if overlapped.is_null() {
                return fail(error::INVALID_PARAMETER);
            }
            finish(unsafe {
                transfer(file, ptr::null_mut(), overlapped, |r| {
                    let key = ptr::null();
                    $native(
                        file, r.event, r.routine, r.context, r.io, pages, length, r.offset, key,
                    )
                })
            })
        }
    )* };
}

by_pages! {
    /// Reads into pages that do not have to be together.
    ReadFileScatter = NtReadFileScatter;
    WriteFileGather = NtWriteFileGather;
}

// --- Parts of a file for a single program ---

fn long(low: u32, high: u32) -> i64 {
    (low as u64 | (high as u64) << 32) as i64
}

/// It is always for writing, and does not wait.
#[unsafe(no_mangle)]
pub extern "system" fn LockFile(
    file: u64,
    start: u32,
    start_high: u32,
    length: u32,
    length_high: u32,
) -> Bool {
    const NOW_AND_EXCLUSIVE: u32 = 3;
    let mut place = Overlapped::at(long(start, start_high));
    // SAFETY: the kernel only uses the block during the call, because nothing is left pending.
    unsafe { LockFileEx(file, NOW_AND_EXCLUSIVE, 0, length, length_high, &mut place) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LockFileEx(
    file: u64,
    flags: u32,
    reserved: u32,
    length: u32,
    length_high: u32,
    overlapped: *mut Overlapped,
) -> Bool {
    const FAIL_IMMEDIATELY: u32 = 1;
    const EXCLUSIVE: u32 = 2;
    if overlapped.is_null() || reserved != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let length = long(length, length_high);
    let (now, exclusive) = (flags & FAIL_IMMEDIATELY != 0, flags & EXCLUSIVE != 0);
    finish(unsafe {
        transfer(file, ptr::null_mut(), overlapped, |r| {
            NtLockFile(
                file,
                r.event,
                r.routine,
                r.context,
                r.io,
                r.offset,
                &length,
                0,
                now as u8,
                exclusive as u8,
            )
        })
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn UnlockFile(
    file: u64,
    start: u32,
    start_high: u32,
    length: u32,
    length_high: u32,
) -> Bool {
    let mut place = Overlapped::at(long(start, start_high));
    // SAFETY: the block is only used during the call.
    unsafe { UnlockFileEx(file, 0, length, length_high, &mut place) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnlockFileEx(
    file: u64,
    reserved: u32,
    length: u32,
    length_high: u32,
    overlapped: *mut Overlapped,
) -> Bool {
    if overlapped.is_null() || reserved != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let length = long(length, length_high);
    unsafe {
        let start = &raw const (*overlapped).offset;
        check(NtUnlockFile(file, overlapped.cast(), start, &length, 0))
    }
}

type Completed = extern "system" fn(u32, u32, *mut Overlapped);

/// What `ntdll` calls when a `ReadFileEx` operation ends.
extern "system" fn completed(routine: Completed, overlapped: *mut Overlapped, _: u64) {
    // SAFETY: the program keeps it until its function is called.
    let (status, count) = unsafe { ((*overlapped).internal, (*overlapped).transferred) };
    // SAFETY: it has no requirements.
    let error = unsafe { RtlNtStatusToDosError(Status(status as u32)) };
    routine(error, count as u32, overlapped);
}

pub unsafe fn with_routine(
    overlapped: *mut Overlapped,
    routine: u64,
    operation: impl FnOnce(&Request) -> Status,
) -> Bool {
    let status = operation(&Request {
        io: overlapped.cast(),
        event: 0,
        routine: completed as *const () as u64,
        context: routine,
        offset: unsafe { &raw const (*overlapped).offset },
    });
    if status.is_success() {
        SetLastError(0);
    }
    check(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFileEx(
    handle: u64,
    buffer: *mut u8,
    length: u32,
    overlapped: *mut Overlapped,
    routine: u64,
) -> Bool {
    unsafe {
        with_routine(overlapped, routine, |r| {
            let key = ptr::null();
            NtReadFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFileEx(
    handle: u64,
    buffer: *const u8,
    length: u32,
    overlapped: *mut Overlapped,
    routine: u64,
) -> Bool {
    unsafe {
        with_routine(overlapped, routine, |r| {
            let key = ptr::null();
            NtWriteFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResultEx(
    handle: u64,
    overlapped: *const Overlapped,
    transferred: *mut u32,
    ms: u32,
    alertable: Bool,
) -> Bool {
    const WAIT_FAILED: u32 = u32::MAX;
    // The kernel changes it from outside this thread.
    let status = || Status(unsafe { (&raw const (*overlapped).internal).read_volatile() } as u32);
    let event = unsafe { (*overlapped).event } & !1;
    let start = crate::time::GetTickCount64();
    while status() == Status::PENDING {
        if ms == 0 {
            return fail(error::IO_INCOMPLETE);
        }
        let result = match event {
            0 => match unsafe { wait_for(handle, overlapped.cast(), ms, alertable) } {
                stopped @ (Status::USER_APC | Status::TIMEOUT) => stopped.0,
                _ => 0,
            },
            _ => crate::sync::WaitForSingleObjectEx(event, ms, alertable),
        };
        match result {
            WAIT_FAILED => return FALSE,
            result if result == Status::USER_APC.0 => return fail(result),
            _ => {}
        }
        let waited = crate::time::GetTickCount64() - start;
        if ms != INFINITE && waited >= ms as u64 && status() == Status::PENDING {
            return fail(Status::TIMEOUT.0);
        }
    }
    unsafe { *transferred = (*overlapped).transferred as u32 };
    check(status())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResult(
    handle: u64,
    overlapped: *const Overlapped,
    transferred: *mut u32,
    wait: Bool,
) -> Bool {
    let ms = if wait == FALSE { 0 } else { INFINITE };
    unsafe { GetOverlappedResultEx(handle, overlapped, transferred, ms, FALSE) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIoEx(handle: u64, overlapped: *const Overlapped) -> Bool {
    let mut io = IoStatus::default();
    // SAFETY: the kernel only compares the address of the operation.
    check(unsafe { NtCancelIoFileEx(handle, overlapped.cast(), &mut io) })
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIo(handle: u64) -> Bool {
    let mut io = IoStatus::default();
    // SAFETY: the pointers are valid during the call.
    match unsafe { NtCancelIoFileEx(handle, ptr::null(), &mut io) } {
        // Having nothing to cancel is not an error.
        Status::NOT_FOUND => TRUE,
        status => check(status),
    }
}

/// What `ntdll` calls for those of `QueueUserAPC`, which only receive one value.
extern "system" fn call(routine: extern "system" fn(u64), data: u64, _: u64) {
    routine(data);
}

#[unsafe(no_mangle)]
pub extern "system" fn QueueUserAPC(routine: u64, thread: u64, data: u64) -> u32 {
    let start = call as *const () as u64;
    // SAFETY: the program chooses the function.
    check(unsafe { NtQueueApcThread(thread, start, routine, data, 0) }) as u32
}

/// Waits for an event to be set after setting another object.
#[unsafe(no_mangle)]
pub extern "system" fn SignalObjectAndWait(signal: u64, wait: u64, ms: u32, _: Bool) -> u32 {
    if crate::sync::SetEvent(signal) == FALSE {
        return u32::MAX;
    }
    WaitForSingleObject(wait, ms)
}
