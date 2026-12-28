//! Input and output completion ports.

use crate::native::*;
use crate::overlapped::Overlapped;
use crate::sync::{timeout, timeout_pointer};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, check, error, fail};
use comun::nt::{CompletionPacket, IoStatus, Status, file};
use core::ptr;

/// Changes something of the file that has to do with its port.
fn set<T>(handle: u64, class: u32, value: T) -> Bool {
    let mut io = IoStatus::default();
    let size = size_of::<T>() as u32;
    // SAFETY: the pointers are valid during the call.
    let status =
        unsafe { NtSetInformationFile(handle, &mut io, (&raw const value).cast(), size, class) };
    check(status)
}

/// Creates a port, associates a file with it, or both.
#[unsafe(no_mangle)]
pub extern "system" fn CreateIoCompletionPort(
    handle: u64,
    existing: u64,
    key: u64,
    threads: u32,
) -> u64 {
    let mut port = existing;
    if handle == INVALID_HANDLE && existing != 0 {
        fail(error::INVALID_PARAMETER);
        return 0;
    }
    if existing == 0 {
        // SAFETY: the pointer is valid during the call.
        let status = unsafe { NtCreateIoCompletion(&mut port, 0, ptr::null(), threads) };
        if check(status) == FALSE {
            return 0;
        }
    }
    if handle != INVALID_HANDLE && set(handle, file::COMPLETION_INFORMATION, [port, key]) == FALSE {
        if existing == 0 {
            // SAFETY: it has just been created and nobody else knows it.
            unsafe { NtClose(port) };
        }
        return 0;
    }
    port
}

#[unsafe(no_mangle)]
pub extern "system" fn SetFileCompletionNotificationModes(handle: u64, flags: u8) -> Bool {
    set(
        handle,
        file::COMPLETION_NOTIFICATION_INFORMATION,
        flags as u32,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn PostQueuedCompletionStatus(
    port: u64,
    transferred: u32,
    key: u64,
    overlapped: u64,
) -> Bool {
    // SAFETY: the kernel does not use the address, it only returns it.
    check(unsafe { NtSetIoCompletion(port, key, overlapped, 0, transferred as u64) })
}

/// Notifications in the form of `OVERLAPPED_ENTRY`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetQueuedCompletionStatusEx(
    port: u64,
    entries: *mut CompletionPacket,
    count: u32,
    removed: *mut u32,
    ms: u32,
    alertable: Bool,
) -> Bool {
    /// `WAIT_TIMEOUT`, and not the usual error of that code.
    const WAIT_TIMEOUT: u32 = 258;
    let timeout = timeout(ms);
    let limit = timeout_pointer(&timeout);
    let status =
        unsafe { NtRemoveIoCompletionEx(port, entries, count, removed, limit, alertable as u8) };
    match status {
        Status::SUCCESS => TRUE,
        Status::TIMEOUT => fail(WAIT_TIMEOUT),
        Status::USER_APC => fail(status.0),
        _ => check(status),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetQueuedCompletionStatus(
    port: u64,
    transferred: *mut u32,
    key: *mut u64,
    overlapped: *mut *mut Overlapped,
    ms: u32,
) -> Bool {
    let (mut packet, mut removed) = (CompletionPacket::default(), 0);
    unsafe {
        // Without a notification, this tells it from an operation that has failed.
        *overlapped = ptr::null_mut();
        if GetQueuedCompletionStatusEx(port, &mut packet, 1, &mut removed, ms, FALSE) == FALSE {
            return FALSE;
        }
        *transferred = packet.information as u32;
        *key = packet.key;
        *overlapped = packet.context as *mut Overlapped;
    }
    check(Status(packet.status as u32))
}
