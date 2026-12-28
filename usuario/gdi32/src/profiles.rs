//! Color profiles, with the functions of `mscms.dll`. The screen has none: colors are shown as is,
//! and they say so like a Windows that has not been given one.

use crate::{Bool, FALSE, INVALID_PARAMETER, TRUE, fail};

const FILE_NOT_FOUND: u32 = 2;
const INSUFFICIENT_BUFFER: u32 = 122;

/// Where they would be. `size` is in bytes, including the final zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetColorDirectoryW(
    machine: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    const FOLDER: &str = "C:\\Windows\\System32\\spool\\drivers\\color\0";
    if !machine.is_null() || size.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let (room, needed) = (*size, 2 * FOLDER.len() as u32);
        *size = needed;
        if target.is_null() || room < needed {
            return fail(INSUFFICIENT_BUFFER);
        }
        for (index, unit) in FOLDER.encode_utf16().enumerate() {
            target.add(index).write_unaligned(unit);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn WcsGetDefaultColorProfileSize(
    _scope: u32,
    _device: *const u16,
    _kind: u32,
    _subkind: u32,
    _id: u32,
    _size: *mut u32,
) -> Bool {
    fail(FILE_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn WcsGetDefaultColorProfile(
    _scope: u32,
    _device: *const u16,
    _kind: u32,
    _subkind: u32,
    _id: u32,
    _size: u32,
    _name: *mut u16,
) -> Bool {
    fail(FILE_NOT_FOUND)
}

/// Whether the user uses their own instead of everyone's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WcsGetUsePerUserProfiles(
    _device: *const u16,
    _class: u32,
    own: *mut Bool,
) -> Bool {
    if own.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { *own = FALSE };
    TRUE
}
