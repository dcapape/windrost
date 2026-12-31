//! The oldest registry functions, from when each key had a single value, and the missing ones
//! ending in `A`.

use super::*;

/// Copies a name if it fits in that space.
unsafe fn enumerate_old<T: Copy + Default>(
    key: u64,
    index: u32,
    convert: impl Fn(&[u16]) -> Vec<T>,
    name: *mut T,
    mut size: u32,
) -> u32 {
    let child = child_at(key, index);
    let class = (core::ptr::null_mut(), core::ptr::null_mut());
    let (none, time) = (core::ptr::null(), core::ptr::null_mut());
    unsafe { enumerate_key(child, convert, (name, &mut size), none, class, time) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyA(key: u64, index: u32, name: *mut u8, size: u32) -> u32 {
    unsafe { enumerate_old(key, index, to_narrow, name, size) }
}

/// The default value of a key. If it has none, an empty text.
unsafe fn query_old(
    key: u64,
    path: Option<Vec<u16>>,
    data: *mut u8,
    size: *mut u32,
    ansi: bool,
) -> u32 {
    let none = core::ptr::null_mut();
    unsafe {
        let mut found = 0;
        let status = open_old(key, path, &mut found);
        if status != 0 {
            return status;
        }
        let room = if size.is_null() { 0 } else { *size };
        let mut status = query(found, None, core::ptr::null(), none, data, size, ansi);
        if status == error::FILE_NOT_FOUND {
            if !size.is_null() {
                *size = room;
            }
            let empty = if ansi { &[0][..] } else { &[0, 0] };
            status = finish(give(empty, data, size));
        }
        if found != key {
            RegCloseKey(found);
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueW(
    key: u64,
    path: *const u16,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { query_old(key, given(path), data, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueA(
    key: u64,
    path: *const u8,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { query_old(key, narrow(path), data, size, true) }
}

/// Sets the default value of a key, which is created if it is not there. It can only be a text, and
/// it reaches up to its null: the size is not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueW(
    key: u64,
    path: *const u16,
    kind: u32,
    data: *const u16,
    _size: u32,
) -> u32 {
    const TEXT: u32 = 1;
    if kind != TEXT || data.is_null() {
        return error::INVALID_PARAMETER;
    }
    unsafe {
        let mut found = 0;
        let path = given(path).filter(|path| !path.is_empty());
        let status = match path {
            Some(path) => create_old(key, Some(path), &mut found),
            None => {
                found = key;
                0
            }
        };
        if status != 0 {
            return status;
        }
        let size = (crate::text::wide(data).len() as u32 + 1) * 2;
        let status = RegSetValueExW(found, core::ptr::null(), 0, kind, data.cast(), size);
        if found != key {
            RegCloseKey(found);
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueA(
    key: u64,
    path: *const u8,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    use crate::text::{pointer, to_wide};
    unsafe {
        let (path, data) = (to_wide(path), to_wide(data));
        RegSetValueW(key, pointer(&path), kind, pointer(&data), size)
    }
}

/// Like the one ending in `W`, with the sizes in single-byte letters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryInfoKeyA(
    key: u64,
    class: *mut u8,
    class_size: *mut u32,
    reserved: *const u32,
    children_count: *mut u32,
    longest_child: *mut u32,
    longest_class: *mut u32,
    values_count: *mut u32,
    longest_value_name: *mut u32,
    longest_data: *mut u32,
    security: *mut u32,
    modified: *mut i64,
) -> u32 {
    let none = core::ptr::null_mut();
    let status = unsafe {
        RegQueryInfoKeyW(
            key,
            core::ptr::null_mut(),
            none,
            reserved,
            children_count,
            none,
            none,
            values_count,
            none,
            none,
            security,
            modified,
        )
    };
    if status != 0 {
        return status;
    }
    finish(with(|store| {
        let tree = &store.tree;
        let places = places(tree, key, QUERY_VALUE)?;
        let children = children(tree, &places);
        let children = children.iter().filter_map(|&id| tree.get(id));
        let (mut child, mut child_class) = (0, 0);
        for key in children {
            child = child.max(to_narrow(&key.name).len());
            child_class = child_class.max(to_narrow(&key.class).len());
        }
        let (mut name, mut data) = (0, 0);
        for value in values(tree, &places) {
            name = name.max(to_narrow(&value.name).len());
            // The text may take more or less than in UTF-16: with this it always fits.
            data = data.max(value.data.len()).max(data_for(value, true).len());
        }
        let own = tree.get(places[0]).ok_or(KEY_DELETED)?;
        unsafe {
            give_class(&to_narrow(&own.class), class, class_size)?;
            put(longest_child, child as u32);
            put(longest_class, child_class as u32);
            put(longest_value_name, name as u32);
            put(longest_data, data as u32);
        }
        Ok(())
    }))
}

/// The keys of `HKEY_CURRENT_USER` are always those of the only user.
#[unsafe(no_mangle)]
pub extern "system" fn RegDisablePredefinedCache() -> u32 {
    0
}

/// Keys do not have permissions of their own: they belong to everyone.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegGetKeySecurity(
    key: u64,
    wanted: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let exists = finish(with(|store| places(&store.tree, key, 0).map(drop)));
    if exists != 0 {
        return exists;
    }
    unsafe {
        let room = *size;
        match crate::permissions::describe(wanted, target, room, size) {
            0 => error::INSUFFICIENT_BUFFER,
            _ => 0,
        }
    }
}
