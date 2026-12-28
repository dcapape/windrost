//! Finding out what changes in a folder.

use crate::file::CloseHandle;
use crate::native::*;
use crate::overlapped::{Overlapped, Request, transfer, with_routine};
use crate::{Bool, FALSE, INVALID_HANDLE, check};
use comun::nt::{IoStatus, Status, file};
use core::cell::UnsafeCell;
use core::ptr;

/// With `OVERLAPPED` it returns right away, and if there is a function it is called at the end.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadDirectoryChangesW(
    folder: u64,
    buffer: *mut u8,
    size: u32,
    with_folders: Bool,
    filter: u32,
    count: *mut u32,
    overlapped: *mut Overlapped,
    routine: u64,
) -> Bool {
    let with_folders = (with_folders != FALSE) as u8;
    let ask = |r: &Request| unsafe {
        NtNotifyChangeDirectoryFile(
            folder,
            r.event,
            r.routine,
            r.context,
            r.io,
            buffer,
            size,
            filter,
            with_folders,
        )
    };
    if routine != 0 && !overlapped.is_null() {
        return unsafe { with_routine(overlapped, routine, ask) };
    }
    // With `OVERLAPPED`, being left pending is normal and not an error.
    done(unsafe { transfer(folder, count, overlapped, ask) })
}

/// Being left waiting means that it went well.
fn done(status: Status) -> Bool {
    check(match status {
        Status::PENDING => Status::SUCCESS,
        status => status,
    })
}

/// Where the kernel writes how these waits end, which is of no interest to anyone.
struct Nowhere(UnsafeCell<IoStatus>);

// SAFETY: only the kernel writes to it, and nobody reads it.
unsafe impl Sync for Nowhere {}

static NOWHERE: Nowhere = Nowhere(UnsafeCell::new(IoStatus {
    status: 0,
    information: 0,
}));

fn wait_next(folder: u64, filter: u32, with_folders: Bool) -> Status {
    let with_folders = (with_folders != FALSE) as u8;
    let nothing = ptr::null_mut();
    let io = NOWHERE.0.get();
    // SAFETY: `NOWHERE` always exists, and no data is given.
    unsafe { NtNotifyChangeDirectoryFile(folder, 0, 0, 0, io, nothing, 0, filter, with_folders) }
}

/// Returns a handle that is signaled when something changes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstChangeNotificationW(
    path: *const u16,
    with_folders: Bool,
    filter: u32,
) -> u64 {
    const LIST: u32 = file::READ_DATA | file::SYNCHRONIZE;
    const ANY_SHARE: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const FOLDERS_TOO: u32 = 0x0200_0000;
    let folder = unsafe {
        let nothing = ptr::null_mut();
        crate::file::CreateFileW(
            path,
            LIST,
            ANY_SHARE,
            nothing,
            OPEN_EXISTING,
            FOLDERS_TOO,
            0,
        )
    };
    if folder == INVALID_HANDLE {
        return folder;
    }
    let status = wait_next(folder, filter, with_folders);
    if status.is_failure() {
        CloseHandle(folder);
        check(status);
        return INVALID_HANDLE;
    }
    folder
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstChangeNotificationA(
    path: *const u8,
    with_folders: Bool,
    filter: u32,
) -> u64 {
    let path = unsafe { crate::text::to_wide(path) };
    unsafe { FindFirstChangeNotificationW(crate::text::pointer(&path), with_folders, filter) }
}

/// Waits for the next one. What is being looked for was already given at the start.
#[unsafe(no_mangle)]
pub extern "system" fn FindNextChangeNotification(folder: u64) -> Bool {
    let status = wait_next(folder, comun::nt::notify::ALL, FALSE);
    done(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindCloseChangeNotification(folder: u64) -> Bool {
    CloseHandle(folder)
}
