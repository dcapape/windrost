//! The other `shlwapi` shortcuts for the registry: enumerating and deleting what is in both the
//! user's part and the machine's part, those that take byte texts, and values as `IStream`.

use crate::settings::*;
use crate::text::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

const FILE_NOT_FOUND: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const MORE_DATA: u32 = 234;
const NOT_EMPTY: u32 = 145;
const READ: u32 = 0x20019;
const ANY_KIND: u32 = 0xFFFF;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RegDeleteKeyW(key: u64, path: *const u16) -> u32;
    fn RegDeleteValueW(key: u64, name: *const u16) -> u32;
    fn RegEnumValueA(
        key: u64,
        index: u32,
        name: *mut u8,
        name_size: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegGetValueA(
        key: u64,
        path: *const u8,
        name: *const u8,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegQueryInfoKeyW(
        key: u64,
        class: *mut u16,
        class_size: *mut u32,
        reserved: *mut u32,
        keys: *mut u32,
        longest_key: *mut u32,
        longest_class: *mut u32,
        values: *mut u32,
        longest_name: *mut u32,
        longest_value: *mut u32,
        security: *mut u32,
        written: *mut u64,
    ) -> u32;
    fn RegOpenKeyExW(key: u64, path: *const u16, options: u32, access: u32, new: *mut u64) -> u32;
}

/// A `u16` name where a byte one is wanted. `size` is how much fits, and afterwards its length.
unsafe fn narrow(name: &[u16], target: *mut u8, size: *mut u32) -> u32 {
    let name = String::from_utf16_lossy(name);
    // SAFETY: the caller guarantees it.
    unsafe {
        if (*size as usize) <= name.len() {
            return MORE_DATA;
        }
        target.copy_from(name.as_ptr(), name.len());
        *target.add(name.len()) = 0;
        *size = name.len() as u32;
    }
    0
}

// --- One key ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryInfoKeyW(
    key: u64,
    keys: *mut u32,
    longest_key: *mut u32,
    values: *mut u32,
    longest_name: *mut u32,
) -> u32 {
    let (none, no_text) = (null_mut(), null_mut());
    // SAFETY: the caller guarantees it.
    unsafe {
        RegQueryInfoKeyW(
            key,
            no_text,
            none,
            none,
            keys,
            longest_key,
            none,
            values,
            longest_name,
            none,
            none,
            null_mut(),
        )
    }
}

/// In bytes, a name can take up to three for each character.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryInfoKeyA(
    key: u64,
    keys: *mut u32,
    longest_key: *mut u32,
    values: *mut u32,
    longest_name: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let error = SHQueryInfoKeyW(key, keys, longest_key, values, longest_name);
        for longest in [longest_key, longest_name] {
            if error == 0 && !longest.is_null() {
                *longest *= 3;
            }
        }
        error
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEnumKeyExA(
    key: u64,
    index: u32,
    name: *mut u8,
    size: *mut u32,
) -> u32 {
    let mut wide = [0u16; MAX_PATH];
    let mut length = MAX_PATH as u32;
    // SAFETY: the available room is given; the caller guarantees the rest.
    unsafe {
        match SHEnumKeyExW(key, index, wide.as_mut_ptr(), &mut length) {
            0 => narrow(&wide[..length as usize], name, size),
            error => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEnumValueA(
    key: u64,
    index: u32,
    name: *mut u8,
    name_size: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { RegEnumValueA(key, index, name, name_size, null_mut(), kind, data, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryValueExA(
    key: u64,
    name: *const u8,
    _reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { RegGetValueA(key, null(), name, ANY_KIND, kind, data, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetValueA(
    key: u64,
    path: *const u8,
    name: *const u8,
    flags: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { RegGetValueA(key, path, name, flags, kind, data, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCopyKeyA(from: u64, path: *const u8, to: u64, _: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let path = given(path);
        SHCopyKeyW(from, pointer(&path), to, 0)
    }
}

/// Only if it has neither values nor other keys inside.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteEmptyKeyW(key: u64, path: *const u16) -> u32 {
    let (mut keys, mut values) = (0, 0);
    // SAFETY: the caller guarantees it.
    unsafe {
        let error = match open(key, path, READ) {
            Ok(opened) => SHQueryInfoKeyW(opened.0, &mut keys, null_mut(), &mut values, null_mut()),
            Err(error) => error,
        };
        match error {
            0 if keys == 0 && values == 0 => RegDeleteKeyW(key, path),
            0 => NOT_EMPTY,
            error => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteEmptyKeyA(key: u64, path: *const u8) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let path = given(path);
        SHDeleteEmptyKeyW(key, pointer(&path))
    }
}

/// Another one for the same key, or zero if that is not possible.
#[unsafe(no_mangle)]
pub extern "system" fn SHRegDuplicateHKey(key: u64) -> u64 {
    const LARGEST_ALLOWED: u32 = 0x0200_0000;
    let mut new = 0;
    // SAFETY: without a path it is the same key.
    match unsafe { RegOpenKeyExW(key, null(), 0, LARGEST_ALLOWED, &mut new) } {
        0 => new,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetPathA(
    key: u64,
    path: *const u8,
    name: *const u8,
    target: *mut u8,
    _flags: u32,
) -> u32 {
    const TEXTS: u32 = 2;
    let mut size = MAX_PATH as u32;
    // SAFETY: the caller guarantees it.
    unsafe { RegGetValueA(key, path, name, TEXTS, null_mut(), target, &mut size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegSetPathA(
    key: u64,
    path: *const u8,
    name: *const u8,
    value: *const u8,
    flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (path, name, value) = (given(path), given(name), given(value));
        SHRegSetPathW(key, pointer(&path), pointer(&name), pointer(&value), flags)
    }
}

/// The user's and, if it is not there, the machine's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetValueFromHKCUHKLM(
    path: *const u16,
    name: *const u16,
    flags: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = if size.is_null() { 0 } else { *size };
        for root in [CURRENT_USER, LOCAL_MACHINE] {
            if !size.is_null() {
                *size = room;
            }
            let error = SHRegGetValueW(root, path, name, flags, kind, data, size);
            if error != FILE_NOT_FOUND {
                return error;
            }
        }
    }
    FILE_NOT_FOUND
}

// --- Both at once ---

/// Which one to search when enumerating.
mod which {
    pub const USER: u32 = 0;
    pub const MACHINE: u32 = 1;
    pub const EITHER: u32 = 2;
}

/// The first valid one of those requested.
unsafe fn one_of(key: u64, which: u32) -> Result<u64, u32> {
    // SAFETY: it was opened by `SHRegOpenUSKeyW`.
    let (user, machine) = unsafe { parts(key) }.ok_or(INVALID_PARAMETER)?;
    let found = match which {
        which::USER => user,
        which::MACHINE => machine,
        which::EITHER => user.or(machine),
        _ => return Err(INVALID_PARAMETER),
    };
    found.ok_or(FILE_NOT_FOUND)
}

/// The keys to delete from. If not specified (zero), from the first one there is.
unsafe fn to_delete(key: u64, which: u32) -> Result<Vec<u64>, u32> {
    const DEFAULT: u32 = 0;
    const FROM_USER: u32 = 1;
    const FROM_MACHINE: u32 = 0x10;
    const FROM_BOTH: u32 = 0x11;
    // SAFETY: igual.
    let (user, machine) = unsafe { parts(key) }.ok_or(INVALID_PARAMETER)?;
    let found: Vec<u64> = match which {
        DEFAULT => user.or(machine).into_iter().collect(),
        FROM_USER => user.into_iter().collect(),
        FROM_MACHINE => machine.into_iter().collect(),
        FROM_BOTH => [user, machine].into_iter().flatten().collect(),
        _ => return Err(INVALID_PARAMETER),
    };
    if found.is_empty() {
        Err(FILE_NOT_FOUND)
    } else {
        Ok(found)
    }
}

/// It is enough for it to be deleted from one.
fn delete_all(keys: Result<Vec<u64>, u32>, delete: impl Fn(u64) -> u32) -> u32 {
    let keys = match keys {
        Ok(keys) => keys,
        Err(error) => return error,
    };
    let errors: Vec<u32> = keys.into_iter().map(delete).collect();
    let bad = errors
        .iter()
        .find(|&&error| !matches!(error, 0 | FILE_NOT_FOUND));
    match bad {
        Some(&error) => error,
        None if errors.contains(&0) => 0,
        None => FILE_NOT_FOUND,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegDeleteUSValueW(key: u64, name: *const u16, which: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { delete_all(to_delete(key, which), |key| RegDeleteValueW(key, name)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegDeleteUSValueA(key: u64, name: *const u8, which: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = given(name);
        SHRegDeleteUSValueW(key, pointer(&name), which)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegDeleteEmptyUSKeyW(
    key: u64,
    path: *const u16,
    which: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { delete_all(to_delete(key, which), |key| SHDeleteEmptyKeyW(key, path)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegDeleteEmptyUSKeyA(key: u64, path: *const u8, which: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let path = given(path);
        SHRegDeleteEmptyUSKeyW(key, pointer(&path), which)
    }
}

macro_rules! for_one {
    ($($name:ident = $call:ident($($argument:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(key: u64, $($argument: $kind,)* which: u32) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                match one_of(key, which) {
                    Ok(key) => $call(key, $($argument),*),
                    Err(error) => error,
                }
            }
        }
    )* };
}

for_one! {
    SHRegEnumUSKeyW = SHEnumKeyExW(index: u32, name: *mut u16, size: *mut u32);
    SHRegEnumUSKeyA = SHEnumKeyExA(index: u32, name: *mut u8, size: *mut u32);
    SHRegEnumUSValueW = SHEnumValueW(
        index: u32,
        name: *mut u16,
        name_size: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32
    );
    SHRegEnumUSValueA = SHEnumValueA(
        index: u32,
        name: *mut u8,
        name_size: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32
    );
    SHRegQueryInfoUSKeyW = SHQueryInfoKeyW(
        keys: *mut u32,
        longest_key: *mut u32,
        values: *mut u32,
        longest_name: *mut u32
    );
    SHRegQueryInfoUSKeyA = SHQueryInfoKeyA(
        keys: *mut u32,
        longest_key: *mut u32,
        values: *mut u32,
        longest_name: *mut u32
    );
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegOpenUSKeyA(
    path: *const u8,
    access: u32,
    parent: *const u8,
    target: *mut u64,
    ignore_user: i32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let path = given(path);
        SHRegOpenUSKeyW(pointer(&path), access, parent, target, ignore_user)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegCreateUSKeyA(
    path: *const u8,
    access: u32,
    parent: *const u8,
    target: *mut u64,
    flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let path = given(path);
        SHRegCreateUSKeyW(pointer(&path), access, parent, target, flags)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegQueryUSValueA(
    key: u64,
    name: *const u8,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
    ignore_user: i32,
    default: *const u8,
    default_size: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some((user, machine)) = parts(key) else {
            return INVALID_PARAMETER;
        };
        let room = if size.is_null() { 0 } else { *size };
        let user = user.filter(|_| ignore_user == 0);
        for key in [user, machine].into_iter().flatten() {
            if !size.is_null() {
                *size = room;
            }
            let error = RegGetValueA(key, null(), name, ANY_KIND, kind, data, size);
            if error != FILE_NOT_FOUND {
                return error;
            }
        }
        if default.is_null() || data.is_null() || room < default_size {
            return FILE_NOT_FOUND;
        }
        data.copy_from(default, default_size as usize);
        *size = default_size;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetUSValueA(
    path: *const u8,
    name: *const u8,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
    ignore_user: i32,
    default: *const u8,
    default_size: u32,
) -> u32 {
    let mut key = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        if SHRegOpenUSKeyA(path, READ, null(), &mut key, ignore_user) != 0 {
            let room = if size.is_null() { 0 } else { *size };
            if default.is_null() || data.is_null() || room < default_size {
                return FILE_NOT_FOUND;
            }
            data.copy_from(default, default_size as usize);
            *size = default_size;
            return 0;
        }
        let (default_data, length) = (default, default_size);
        let user = ignore_user;
        let error = SHRegQueryUSValueA(key, name, kind, data, size, user, default_data, length);
        SHRegCloseUSKey(key);
        error
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetBoolUSValueA(
    path: *const u8,
    name: *const u8,
    ignore_user: i32,
    default: i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (path, name) = (given(path), given(name));
        SHRegGetBoolUSValueW(pointer(&path), pointer(&name), ignore_user, default)
    }
}

/// Texts are stored in `u16`, however they come.
unsafe fn widened(kind: u32, data: *const u8, size: u32) -> Vec<u8> {
    const TEXTS: [u32; 3] = [1, 2, 7];
    if data.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller guarantees it.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    if !TEXTS.contains(&kind) {
        return data.to_vec();
    }
    let text = String::from_utf8_lossy(data);
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegWriteUSValueA(
    key: u64,
    name: *const u8,
    kind: u32,
    data: *const u8,
    size: u32,
    flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (name, data) = (given(name), widened(kind, data, size));
        let size = data.len() as u32;
        SHRegWriteUSValueW(key, pointer(&name), kind, data.as_ptr(), size, flags)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegSetUSValueA(
    path: *const u8,
    name: *const u8,
    kind: u32,
    data: *const u8,
    size: u32,
    flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (path, name) = (given(path), given(name));
        let data = widened(kind, data, size);
        let size = data.len() as u32;
        SHRegSetUSValueW(
            pointer(&path),
            pointer(&name),
            kind,
            data.as_ptr(),
            size,
            flags,
        )
    }
}

// --- A value as `IStream` ---

/// A copy of what there is. If it is opened for writing, it is saved when released.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHOpenRegStream2W(
    key: u64,
    path: *const u16,
    name: *const u16,
    mode: u32,
) -> u64 {
    const WRITE_ONLY: u32 = 1;
    const READ_WRITE: u32 = 2;
    // SAFETY: the caller guarantees it. The size is asked for first.
    unsafe {
        if mode & 3 == WRITE_ONLY || mode & 3 == READ_WRITE {
            return crate::storage::registry_stream(key, path, name);
        }
        let Ok(opened) = open(key, path, READ) else {
            return 0;
        };
        match value(opened.0, name) {
            Some(data) => crate::storage::SHCreateMemStream(data.as_ptr(), data.len() as u32),
            None => 0,
        }
    }
}

/// What a value holds, whatever its type.
pub unsafe fn value(key: u64, name: *const u16) -> Option<Vec<u8>> {
    let mut size = 0;
    // SAFETY: the second time, the size reported by the first one fits.
    unsafe {
        let get = |data: *mut u8, size: &mut u32| {
            SHRegGetValueW(key, null(), name, ANY_KIND, null_mut(), data, size)
        };
        if get(null_mut(), &mut size) != 0 {
            return None;
        }
        let mut data = alloc::vec![0; size as usize];
        if get(data.as_mut_ptr(), &mut size) != 0 {
            return None;
        }
        data.truncate(size as usize);
        Some(data)
    }
}

/// The old one returns an empty one when it does not exist.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHOpenRegStreamW(
    key: u64,
    path: *const u16,
    name: *const u16,
    mode: u32,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match SHOpenRegStream2W(key, path, name, mode) {
            0 => crate::storage::SHCreateMemStream(null(), 0),
            stream => stream,
        }
    }
}

macro_rules! narrow_streams {
    ($($name:ident = $own:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            key: u64,
            path: *const u8,
            name: *const u8,
            mode: u32,
        ) -> u64 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let (path, name) = (given(path), given(name));
                $own(key, pointer(&path), pointer(&name), mode)
            }
        }
    )* };
}

narrow_streams! {
    SHOpenRegStreamA = SHOpenRegStreamW;
    SHOpenRegStream2A = SHOpenRegStream2W;
}

/// The `shell32` one, which is the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenRegStream(
    key: u64,
    path: *const u16,
    name: *const u16,
    mode: u32,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { SHOpenRegStreamW(key, path, name, mode) }
}
