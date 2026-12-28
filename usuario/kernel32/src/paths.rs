//! The `PathCch` functions: they fix paths within the space they have, without overrunning it. They
//! return an `HRESULT`.

use crate::memory::LocalAlloc;
use crate::text::{copy_text, wide};
use alloc::vec::Vec;

type Hresult = u32;
const OK: Hresult = 0;
/// There was nothing to do.
const NOTHING_DONE: Hresult = 1;
const INVALID_ARGUMENT: Hresult = 0x8007_0057;
const NO_ROOM: Hresult = 0x8007_007A;
const NO_MEMORY: Hresult = 0x8007_000E;
const TOO_LONG: Hresult = 0x8007_00CE;

const SEPARATOR: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
const DOT: u16 = b'.' as u16;
/// The longest they accept, with the null.
const LONGEST: usize = 0x8000;
/// Unless something else is requested, the usual limit.
const USUAL: usize = 260;

fn same(a: &[u16], b: &str) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.bytes())
            .all(|(&unit, c)| u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&c)))
}

fn is_drive(path: &[u16]) -> bool {
    let is_letter = |unit: u16| u8::try_from(unit).is_ok_and(|c| c.is_ascii_alphabetic());
    matches!(path, [letter, COLON, ..] if is_letter(*letter))
}

/// Where the root ends: `C:\`, `\\equipo\carpeta`, `\`, and the same ones with `\\?\` in front.
fn root_end(path: &[u16]) -> usize {
    let drive = |start: usize| match path.get(start..) {
        Some(rest) if is_drive(rest) => Some(
            start
                + if rest.get(2) == Some(&SEPARATOR) {
                    3
                } else {
                    2
                },
        ),
        _ => None,
    };
    let share = |start: usize| {
        // The machine and the shared folder.
        let mut breaks = (start..path.len()).filter(|&at| path[at] == SEPARATOR);
        let first = breaks.next();
        first.map_or(path.len(), |_| breaks.next().unwrap_or(path.len()))
    };
    let prefix = |text: &str| {
        path.get(..text.len())
            .is_some_and(|start| same(start, text))
    };
    if prefix(r"\\?\UNC\") {
        share(8)
    } else if prefix(r"\\?\Volume{") {
        let end = path.iter().position(|&unit| unit == b'}' as u16);
        end.map_or(path.len(), |end| (end + 2).min(path.len()))
    } else if prefix(r"\\?\") {
        drive(4).unwrap_or(4)
    } else if prefix(r"\\") {
        share(2)
    } else if path.first() == Some(&SEPARATOR) {
        1
    } else {
        drive(0).unwrap_or(0)
    }
}

/// The path in a buffer of that size. `None` if its null does not fit.
unsafe fn read<'a>(path: *const u16, size: usize) -> Option<&'a [u16]> {
    if path.is_null() || size == 0 || size > LONGEST {
        return None;
    }
    let length = (0..size).find(|&at| unsafe { *path.add(at) } == 0)?;
    Some(unsafe { core::slice::from_raw_parts(path, length) })
}

unsafe fn write(text: &[u16], target: *mut u16, size: usize) -> Hresult {
    if text.len() >= size {
        // What was there is not valid as a result.
        if size > 0 {
            unsafe { *target = 0 };
        }
        return NO_ROOM;
    }
    unsafe { copy_text(text, target, size as u32) };
    OK
}

/// Removes the last backslash, except that of the root.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveBackslash(path: *mut u16, size: usize) -> Hresult {
    let none = core::ptr::null_mut();
    unsafe { PathCchRemoveBackslashEx(path, size, none, none.cast()) }
}

/// Also gives where it ends and what is left of the buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveBackslashEx(
    path: *mut u16,
    size: usize,
    end: *mut *mut u16,
    left: *mut usize,
) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let mut length = text.len();
    let removes = length > root_end(text) && text.last() == Some(&SEPARATOR);
    unsafe {
        if removes {
            length -= 1;
            *path.add(length) = 0;
        }
        if !end.is_null() {
            *end = path.add(length);
        }
        if !left.is_null() {
            *left = size - length;
        }
    }
    if removes { OK } else { NOTHING_DONE }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAddBackslash(path: *mut u16, size: usize) -> Hresult {
    let none = core::ptr::null_mut();
    unsafe { PathCchAddBackslashEx(path, size, none, none.cast()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAddBackslashEx(
    path: *mut u16,
    size: usize,
    end: *mut *mut u16,
    left: *mut usize,
) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let mut length = text.len();
    let adds = text.last() != Some(&SEPARATOR);
    if adds && length + 2 > size {
        return NO_ROOM;
    }
    unsafe {
        if adds {
            *path.add(length) = SEPARATOR;
            length += 1;
            *path.add(length) = 0;
        }
        if !end.is_null() {
            *end = path.add(length);
        }
        if !left.is_null() {
            *left = size - length;
        }
    }
    if adds { OK } else { NOTHING_DONE }
}

/// Keeps the folder.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveFileSpec(path: *mut u16, size: usize) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let root = root_end(text);
    let last = text[root..].iter().rposition(|&unit| unit == SEPARATOR);
    let end = last.map_or(root, |at| root + at);
    if end == text.len() {
        return NOTHING_DONE;
    }
    unsafe { *path.add(end) = 0 };
    OK
}

/// Where the extension starts, with its dot. Without one, the end.
fn extension_start(path: &[u16]) -> usize {
    let is_break = |unit: &u16| *unit == SEPARATOR || *unit == b' ' as u16;
    let name = path.iter().rposition(is_break).map_or(0, |at| at + 1);
    let dot = path[name..].iter().rposition(|&unit| unit == DOT);
    dot.map_or(path.len(), |at| name + at)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchFindExtension(
    path: *const u16,
    size: usize,
    found: *mut *const u16,
) -> Hresult {
    match unsafe { read(path, size) } {
        Some(text) => {
            unsafe { *found = path.add(extension_start(text)) };
            OK
        }
        None => {
            unsafe { *found = core::ptr::null() };
            INVALID_ARGUMENT
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveExtension(path: *mut u16, size: usize) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let end = extension_start(text);
    if end == text.len() {
        return NOTHING_DONE;
    }
    unsafe { *path.add(end) = 0 };
    OK
}

/// With or without the dot.
unsafe fn extended(text: &[u16], extension: *const u16) -> Option<Vec<u16>> {
    let extension = unsafe { wide(extension) };
    let extension = extension.strip_prefix(&[DOT]).unwrap_or(extension);
    let is_bad = |unit: &u16| [SEPARATOR, DOT, b' ' as u16].contains(unit);
    if extension.iter().any(is_bad) {
        return None;
    }
    let mut result = text.to_vec();
    if !extension.is_empty() {
        result.push(DOT);
        result.extend_from_slice(extension);
    }
    Some(result)
}

/// Only adds it if it has none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAddExtension(
    path: *mut u16,
    size: usize,
    extension: *const u16,
) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    if extension_start(text) != text.len() {
        return NOTHING_DONE;
    }
    match unsafe { extended(text, extension) } {
        Some(new) if new.len() < size => unsafe { write(&new, path, size) },
        Some(_) => NO_ROOM,
        None => INVALID_ARGUMENT,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRenameExtension(
    path: *mut u16,
    size: usize,
    extension: *const u16,
) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    match unsafe { extended(&text[..extension_start(text)], extension) } {
        Some(new) if new.len() < size => unsafe { write(&new, path, size) },
        Some(_) => NO_ROOM,
        None => INVALID_ARGUMENT,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchIsRoot(path: *const u16) -> i32 {
    let path = unsafe { wide(path) };
    (!path.is_empty() && root_end(path) == path.len()) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchSkipRoot(path: *const u16, end: *mut *const u16) -> Hresult {
    let text = unsafe { wide(path) };
    let root = root_end(text);
    if path.is_null() || root == 0 {
        return INVALID_ARGUMENT;
    }
    // That of a shared folder ends after its backslash.
    let root = root + (text.get(root) == Some(&SEPARATOR)) as usize;
    unsafe { *end = path.add(root) };
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchStripToRoot(path: *mut u16, size: usize) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let root = root_end(text);
    unsafe { *path.add(root) = 0 };
    match root {
        0 => INVALID_ARGUMENT,
        _ if root == text.len() => NOTHING_DONE,
        _ => OK,
    }
}

/// Removes `\\?\` from the front, if the same can be said without it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchStripPrefix(path: *mut u16, size: usize) -> Hresult {
    let Some(text) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let new: Vec<u16> = if text.get(..8).is_some_and(|start| same(start, r"\\?\UNC\")) {
        [SEPARATOR; 2]
            .into_iter()
            .chain(text[8..].iter().copied())
            .collect()
    } else if text.get(..4).is_some_and(|start| same(start, r"\\?\")) && is_drive(&text[4..]) {
        text[4..].to_vec()
    } else {
        return NOTHING_DONE;
    };
    unsafe { write(&new, path, size) }
}

const ALLOW_LONG: u32 = 1;
const ENSURE_TRAILING: u32 = 0x20;

/// Removes the `.` and resolves the `..`, without going past the root.
fn canonical(path: &[u16], flags: u32) -> Vec<u16> {
    let root = root_end(path);
    let mut result = path[..root].to_vec();
    let mut parts: Vec<&[u16]> = Vec::new();
    let rest = &path[root..];
    for part in rest.split(|&unit| unit == SEPARATOR) {
        match part {
            [] | [DOT] => {}
            [DOT, DOT] => {
                parts.pop();
            }
            // Trailing dots are superfluous, as in any name.
            _ => parts.push(part),
        }
    }
    for part in &parts {
        if !result.is_empty() && result.last() != Some(&SEPARATOR) {
            result.push(SEPARATOR);
        }
        result.extend_from_slice(part);
    }
    // The trailing backslash is kept.
    let ends = rest.last() == Some(&SEPARATOR) || flags & ENSURE_TRAILING != 0;
    if ends && !parts.is_empty() && result.last() != Some(&SEPARATOR) {
        result.push(SEPARATOR);
    }
    if is_drive(&result) && result.len() == 2 {
        result.push(SEPARATOR);
    }
    if result.is_empty() {
        result.push(SEPARATOR);
    }
    result
}

fn too_long(path: &[u16], flags: u32) -> bool {
    path.len()
        >= if flags & ALLOW_LONG != 0 {
            LONGEST
        } else {
            USUAL
        }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCanonicalizeEx(
    target: *mut u16,
    size: usize,
    path: *const u16,
    flags: u32,
) -> Hresult {
    if target.is_null() || size == 0 {
        return INVALID_ARGUMENT;
    }
    let result = canonical(unsafe { wide(path) }, flags);
    match too_long(&result, flags) {
        true => TOO_LONG,
        false => unsafe { write(&result, target, size) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCanonicalize(
    target: *mut u16,
    size: usize,
    path: *const u16,
) -> Hresult {
    unsafe { PathCchCanonicalizeEx(target, size, path, 0) }
}

/// The second one, if absolute, replaces the first; if it just starts with a backslash, it keeps
/// the drive.
fn combined(first: &[u16], second: &[u16], flags: u32) -> Vec<u16> {
    if second.is_empty() {
        return canonical(first, flags);
    }
    let starts = |count: usize| {
        second.len() >= count && second[..count].iter().all(|&unit| unit == SEPARATOR)
    };
    if first.is_empty() || is_drive(second) || starts(2) {
        return canonical(second, flags);
    }
    let base = if starts(1) {
        &first[..root_end(first)]
    } else {
        first
    };
    let mut all = base.to_vec();
    if all.last() != Some(&SEPARATOR) {
        all.push(SEPARATOR);
    }
    all.extend_from_slice(second.strip_prefix(&[SEPARATOR]).unwrap_or(second));
    canonical(&all, flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCombineEx(
    target: *mut u16,
    size: usize,
    first: *const u16,
    second: *const u16,
    flags: u32,
) -> Hresult {
    if target.is_null() || size == 0 || (first.is_null() && second.is_null()) {
        return INVALID_ARGUMENT;
    }
    let result = unsafe { combined(wide(first), wide(second), flags) };
    match too_long(&result, flags) {
        true => TOO_LONG,
        false => unsafe { write(&result, target, size) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCombine(
    target: *mut u16,
    size: usize,
    first: *const u16,
    second: *const u16,
) -> Hresult {
    unsafe { PathCchCombineEx(target, size, first, second, 0) }
}

/// Like combining, but what is added cannot escape: its first backslash does not count.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAppendEx(
    path: *mut u16,
    size: usize,
    more: *const u16,
    flags: u32,
) -> Hresult {
    let Some(first) = (unsafe { read(path, size) }) else {
        return INVALID_ARGUMENT;
    };
    let mut second = unsafe { wide(more) };
    if !second.starts_with(&[SEPARATOR, SEPARATOR]) {
        second = second.strip_prefix(&[SEPARATOR]).unwrap_or(second);
    }
    let result = combined(first, second, flags);
    match too_long(&result, flags) {
        true => TOO_LONG,
        false => unsafe { write(&result, path, size) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAppend(
    path: *mut u16,
    size: usize,
    more: *const u16,
) -> Hresult {
    unsafe { PathCchAppendEx(path, size, more, 0) }
}

/// The caller frees the memory with `LocalFree`.
unsafe fn allocate(result: &[u16], flags: u32, target: *mut *mut u16) -> Hresult {
    unsafe {
        *target = core::ptr::null_mut();
        if too_long(result, flags) {
            return TOO_LONG;
        }
        let block = LocalAlloc(0, (result.len() + 1) * 2).cast::<u16>();
        if block.is_null() {
            return NO_MEMORY;
        }
        *target = block;
        write(result, block, result.len() + 1)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAllocCombine(
    first: *const u16,
    second: *const u16,
    flags: u32,
    target: *mut *mut u16,
) -> Hresult {
    if first.is_null() && second.is_null() {
        return INVALID_ARGUMENT;
    }
    unsafe { allocate(&combined(wide(first), wide(second), flags), flags, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAllocCanonicalize(
    path: *const u16,
    flags: u32,
    target: *mut *mut u16,
) -> Hresult {
    if path.is_null() {
        return INVALID_ARGUMENT;
    }
    unsafe { allocate(&canonical(wide(path), flags), flags, target) }
}

/// Whether it is `\\equipo`, `\\equipo\carpeta` or `\\?\UNC\…`, and where the machine starts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsUNCEx(path: *const u16, server: *mut *const u16) -> i32 {
    let text = unsafe { wide(path) };
    let long = text.get(..8).is_some_and(|start| same(start, r"\\?\UNC\"));
    let other = text.get(..4).is_some_and(|start| same(start, r"\\?\"));
    let start = match long {
        true => 8,
        false if text.starts_with(&[SEPARATOR, SEPARATOR]) && !other => 2,
        false => 0,
    };
    if !server.is_null() {
        let found = if start == 0 {
            core::ptr::null()
        } else {
            path.wrapping_add(start)
        };
        unsafe { *server = found };
    }
    (start > 0) as i32
}
