//! The registry through the functions of `Rtl`, which find the usual places by a number, and what
//! `bridge.rs` does not have.

use crate::bridge::{
    NtCreateKey, NtDeleteValueKey, NtOpenKey, NtSetValueKey, RtlFormatCurrentUserKeyPath, is_key,
    read_value, status_of,
};
use crate::file::named;
use crate::path::{from_pointer, unicode, units};
use crate::syscalls::NtClose;
use alloc::vec::Vec;
use comun::nt::{IoStatus, Status, UnicodeString};
use core::ptr;

pub const READ: u32 = 0x2_0019;
pub const WRITE: u32 = 0x2_0006;

/// A key, which is closed at the end unless it belongs to the program.
pub struct Key {
    pub handle: u64,
    is_own: bool,
}

impl Key {
    /// One that has just been opened.
    pub fn own(handle: u64) -> Self {
        Self {
            handle,
            is_own: true,
        }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        if self.is_own {
            // SAFETY: it is one that has been opened here.
            unsafe { NtClose(self.handle) };
        }
    }
}

/// The place that `relative` says and what follows, separated by a backslash.
unsafe fn whole_path(relative: u32, path: &[u16]) -> Result<Vec<u16>, Status> {
    const SEPARATOR: u16 = b'\\' as u16;
    let start = match relative {
        0 => return Ok(path.to_vec()),
        1 => r"\Registry\Machine\System\CurrentControlSet\Services",
        2 => r"\Registry\Machine\System\CurrentControlSet\Control",
        3 => r"\Registry\Machine\Software\Microsoft\Windows NT\CurrentVersion",
        4 => r"\Registry\Machine\Hardware\DeviceMap",
        5 => "",
        _ => return Err(Status::INVALID_PARAMETER),
    };
    let mut whole: Vec<u16> = start.encode_utf16().collect();
    if whole.is_empty() {
        // Whoever is running the program.
        let mut user = unicode(&[0]);
        // SAFETY: the text is asked for here, and freed.
        unsafe {
            RtlFormatCurrentUserKeyPath(&mut user).ok()?;
            whole.extend(units(&user));
            crate::rtl::RtlFreeUnicodeString(&mut user);
        }
    }
    if !path.is_empty() {
        if path[0] != SEPARATOR {
            whole.push(SEPARATOR);
        }
        whole.extend(path);
    }
    Ok(whole)
}

/// The key of those functions: `path` can also be the key itself.
pub unsafe fn find_key(
    relative: u32,
    path: *const u16,
    access: u32,
    create: bool,
) -> Result<Key, Status> {
    const IS_HANDLE: u32 = 0x4000_0000;
    const IS_OPTIONAL: u32 = 0x8000_0000;
    if relative & IS_HANDLE != 0 {
        return Ok(Key {
            handle: path as u64,
            is_own: false,
        });
    }
    unsafe {
        let mut path = whole_path(relative & !IS_OPTIONAL, from_pointer(path))?;
        path.push(0);
        let (name, mut handle) = (unicode(&path), 0);
        let attributes = named(&name);
        match create {
            true => {
                let (class, state) = (ptr::null(), ptr::null_mut());
                NtCreateKey(&mut handle, access, &attributes, 0, class, 0, state)
            }
            false => NtOpenKey(&mut handle, access, &attributes),
        }
        .ok()?;
        Ok(Key {
            handle,
            is_own: true,
        })
    }
}

/// `STATUS_SUCCESS` if it exists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCheckRegistryKey(relative: u32, path: *const u16) -> Status {
    match unsafe { find_key(relative, path, READ, false) } {
        Ok(_) => Status::SUCCESS,
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateRegistryKey(relative: u32, path: *const u16) -> Status {
    match unsafe { find_key(relative, path, WRITE, true) } {
        Ok(_) => Status::SUCCESS,
        Err(status) => status,
    }
}

/// If the key does not exist, it creates it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWriteRegistryValue(
    relative: u32,
    path: *const u16,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    unsafe {
        let key = match find_key(relative, path, WRITE, true) {
            Ok(key) => key,
            Err(status) => return status,
        };
        let name = [from_pointer(name), &[0]].concat();
        NtSetValueKey(key.handle, &unicode(&name), 0, kind, data, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteRegistryValue(
    relative: u32,
    path: *const u16,
    name: *const u16,
) -> Status {
    unsafe {
        let key = match find_key(relative, path, WRITE, false) {
            Ok(key) => key,
            Err(status) => return status,
        };
        let name = [from_pointer(name), &[0]].concat();
        NtDeleteValueKey(key.handle, &unicode(&name))
    }
}

/// A value of the first key or, if it does not have it, of the second. Either can be missing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryRegistryValueWithFallback(
    first: u64,
    second: u64,
    name: *const UnicodeString,
    room: u32,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
) -> Status {
    let mut found = Err(Status::OBJECT_NAME_NOT_FOUND);
    for key in [first, second].into_iter().filter(|&key| key != 0) {
        found = unsafe { read_value(key, name) };
        if found.as_ref().err() != Some(&Status::OBJECT_NAME_NOT_FOUND) {
            break;
        }
    }
    let (its_kind, data) = match found {
        Ok(found) => found,
        Err(status) => return status,
    };
    unsafe {
        if let Some(kind) = kind.as_mut() {
            *kind = its_kind;
        }
        *size = data.len() as u32;
        if data.len() > room as usize {
            return Status::BUFFER_OVERFLOW;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Status::SUCCESS
}

/// `KEY_VALUE_ENTRY`.
#[repr(C)]
pub struct Value {
    name: *const UnicodeString,
    size: u32,
    /// Where it is, from the start of the data.
    place: u32,
    kind: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryMultipleValueKey(
    key: u64,
    values: *mut Value,
    count: u32,
    target: *mut u8,
    size: *mut u32,
    needed: *mut u32,
) -> Status {
    const ALIGNMENT: usize = 8;
    unsafe {
        let mut all = Vec::new();
        for at in 0..count as usize {
            let value = &mut *values.add(at);
            let (kind, data) = match read_value(key, value.name) {
                Ok(found) => found,
                Err(status) => return status,
            };
            all.resize(all.len().next_multiple_of(ALIGNMENT), 0);
            (value.kind, value.size) = (kind, data.len() as u32);
            value.place = all.len() as u32;
            all.extend(data);
        }
        let room = core::mem::replace(&mut *size, all.len() as u32);
        if let Some(needed) = needed.as_mut() {
            *needed = all.len() as u32;
        }
        if all.len() > room as usize {
            return Status::BUFFER_OVERFLOW;
        }
        target.copy_from_nonoverlapping(all.as_ptr(), all.len());
    }
    Status::SUCCESS
}

/// The next change of a key, by waiting for it or with an event. It does not say what it is, only
/// that there is one, so that the program looks again.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtNotifyChangeKey(
    key: u64,
    event: u64,
    routine: u64,
    context: u64,
    io: *mut IoStatus,
    filter: u32,
    tree: u8,
    _buffer: *mut u8,
    _size: u32,
    asynchronous: u8,
) -> Status {
    let watch = kernel32!("RegNotifyChangeKeyValue" as fn(u64, i32, u32, u64, i32) -> u32);
    if !is_key(key) {
        return Status::INVALID_HANDLE;
    }
    let (tree, later) = ((tree != 0) as i32, (asynchronous != 0) as i32);
    unsafe {
        // It is written now because the event is signaled from another place.
        *io = IoStatus {
            status: Status::NOTIFY_ENUM_DIR.0.into(),
            information: 0,
        };
        if asynchronous != 0 && (event == 0 || routine != 0) {
            let what = [event, routine, context, io as u64];
            return crate::hives::watch_with_routine(key, what, filter, tree);
        }
        match status_of(watch(key, tree, filter, event, later)) {
            Status::SUCCESS if asynchronous != 0 => Status::PENDING,
            Status::SUCCESS => Status::NOTIFY_ENUM_DIR,
            status => status,
        }
    }
}
