//! `shlwapi` paths. Almost all of them work only on the text, without looking at the disk.
//!
//! Those that write to the program's text rely on it having 260 characters, as their documentation
//! says.

use crate::text::*;
use alloc::vec::Vec;

type Bool = i32;

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const INVALID_ATTRIBUTES: u32 = u32::MAX;
const STAR: u16 = b'*' as u16;
const QUESTION: u16 = b'?' as u16;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileAttributesW(path: *const u16) -> u32;
}

fn is_separator(c: u16) -> bool {
    c == BACKSLASH || c == SLASH
}

/// Where the name starts. That of a path ending in a backslash includes it.
pub fn name_start(path: &[u16]) -> usize {
    let starts = |at: &usize| is_separator(path[at - 1]) && !is_separator(path[*at]);
    let start = (1..path.len()).rev().find(starts).unwrap_or(0);
    // A colon separates the drive. If there are more, they belong to an NTFS stream.
    let mut colons = (start..path.len()).filter(|&at| path[at] == COLON);
    match (colons.next(), colons.next()) {
        (Some(at), None) if path.get(at + 1).is_some_and(|&c| !is_separator(c)) => at + 1,
        _ => start,
    }
}

/// Where the dot of the extension is, or the end if there is none. A space after the dot means that
/// it is not one.
pub fn extension_start(path: &[u16]) -> usize {
    let stop = |&c: &u16| matches!(c, DOT | BACKSLASH) || c == b' ' as u16;
    match path.iter().rposition(stop) {
        Some(at) if path[at] == DOT => at,
        _ => path.len(),
    }
}

/// The drive it starts with, or nothing: `C:`, `C:\` or the same after `\\?\`.
fn drive_length(path: &[u16]) -> usize {
    let long = match path {
        [BACKSLASH, BACKSLASH, question, BACKSLASH, ..] if *question == b'?' as u16 => 4,
        _ => 0,
    };
    match path[long..] {
        [letter, COLON, BACKSLASH, ..] if is_letter(letter) => long + 3,
        [letter, COLON, ..] if is_letter(letter) => long + 2,
        _ => 0,
    }
}

/// How many characters the root takes up, which cannot be removed: `C:\`, `\`, `\\`…
pub fn root_length(path: &[u16]) -> usize {
    match path {
        _ if drive_length(path) > 0 => drive_length(path),
        [BACKSLASH, BACKSLASH, ..] => 2,
        [BACKSLASH, ..] => 1,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindFileNameW(path: *const u16) -> *const u16 {
    let start = name_start(unsafe { units(path) });
    path.wrapping_add(start)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindExtensionW(path: *const u16) -> *const u16 {
    let start = extension_start(unsafe { units(path) });
    path.wrapping_add(start)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathStripPathW(path: *mut u16) {
    unsafe {
        let text = units(path);
        let start = name_start(text);
        if start > 0 {
            path.copy_from(path.add(start), text.len() - start + 1);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRemoveExtensionW(path: *mut u16) {
    unsafe {
        let text = units(path);
        let start = extension_start(text);
        if start < text.len() {
            *path.add(start) = 0;
        }
    }
}

/// Only adds it if it does not already have another one. If not specified, it is `.exe`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAddExtensionW(path: *mut u16, extension: *const u16) -> Bool {
    if path.is_null() {
        return 0;
    }
    unsafe {
        let text = units(path);
        let default = wide(".exe");
        let extension = match extension.is_null() {
            true => &default,
            false => units(extension),
        };
        let has_one = extension_start(text) < text.len();
        if has_one || text.len() + extension.len() >= MAX_PATH {
            return 0;
        }
        put(path.add(text.len()), extension);
    }
    1
}

/// Removes the last name and the backslash before it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRemoveFileSpecW(path: *mut u16) -> Bool {
    let text = unsafe { units(path) };
    let root = root_length(text);
    let inside = &text[root..];
    let bar = inside.iter().rposition(|&c| c == BACKSLASH);
    let mut end = root + bar.unwrap_or(0);
    // If the backslash is doubled, both go.
    if end > root && text[end - 1] == BACKSLASH {
        end -= 1;
    }
    if end == text.len() {
        return 0;
    }
    unsafe { *path.add(end) = 0 };
    1
}

/// Removes `.` and `..`. Only `\` acts as a separator.
pub fn canonical(path: &[u16]) -> Vec<u16> {
    // A normal path does not need `\\?\`.
    let path = match drive_length(path) {
        4.. => &path[4..],
        _ => path,
    };
    // From `\\equipo` it is possible to go up to the first backslash.
    let root = match path {
        [BACKSLASH, ..] if drive_length(path) == 0 => 1,
        _ => match drive_length(path) {
            length if length > 0 && path[length - 1] == BACKSLASH => length,
            _ => 0,
        },
    };
    let mut result = path[..root].to_vec();
    let is_network = |result: &[u16]| result == [BACKSLASH; 2];
    let mut rest = &path[root..];
    while !rest.is_empty() {
        let end = rest.iter().position(|&c| c == BACKSLASH);
        let (part, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        match part {
            [DOT] => {
                // It goes along with one of the backslashes around it.
                match rest {
                    [_, more @ ..] => rest = more,
                    [] if result.len() > root && !is_network(&result) => drop(result.pop()),
                    [] => {}
                }
                continue;
            }
            [DOT, DOT] => {
                // First its own backslash, and then the previous name with its own.
                if result.len() <= root || is_network(&result) {
                    rest = rest.get(1..).unwrap_or(&[]);
                    continue;
                }
                result.pop();
                let before = result[root.min(result.len())..].iter();
                let bar = before.clone().rposition(|&c| c == BACKSLASH);
                result.truncate(root + bar.unwrap_or(0));
                if bar.is_none() && root > 0 {
                    // The backslash is already in the root.
                    rest = rest.get(1..).unwrap_or(&[]);
                }
                continue;
            }
            _ => result.extend(part),
        }
        if let [bar, more @ ..] = rest {
            result.push(*bar);
            rest = more;
        }
    }
    while let [before @ .., DOT] = &result[..]
        && before.last() != Some(&(b'*' as u16))
    {
        result.pop();
    }
    if matches!(result[..], [] | [_, COLON]) {
        result.push(BACKSLASH);
    }
    result
}

/// 260 characters have to fit in `target`.
unsafe fn store(target: *mut u16, path: &[u16]) -> bool {
    let fits = path.len() < MAX_PATH;
    unsafe { put(target, if fits { path } else { &[] }) };
    fits
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCanonicalizeW(target: *mut u16, path: *const u16) -> Bool {
    if target.is_null() || path.is_null() {
        return 0;
    }
    unsafe { store(target, &canonical(units(path))) as Bool }
}

/// The root of a path, used to complete another one that starts with `\`.
fn root_of(path: &[u16]) -> &[u16] {
    let length = match path {
        [BACKSLASH, BACKSLASH, rest @ ..] => {
            // The machine and the shared folder.
            let mut bars = (0..rest.len()).filter(|&at| rest[at] == BACKSLASH);
            2 + bars.nth(1).unwrap_or(rest.len())
        }
        _ => root_length(path),
    };
    &path[..length]
}

/// Joins two paths, unless a root is needed and the first one does not have it.
fn join(folder: &[u16], more: &[u16]) -> Option<Vec<u16>> {
    let mut path = match more {
        [] => return Some(folder.to_vec()),
        [BACKSLASH, BACKSLASH, ..] => return Some(more.to_vec()),
        _ if folder.is_empty() || drive_length(more) > 0 => return Some(more.to_vec()),
        [BACKSLASH, ..] if root_length(folder) == 0 => return None,
        [BACKSLASH, ..] => root_of(folder).to_vec(),
        _ => folder.to_vec(),
    };
    let more = match more {
        [BACKSLASH, rest @ ..] => rest,
        _ => more,
    };
    if path.last().is_some_and(|&c| c != BACKSLASH) {
        path.push(BACKSLASH);
    }
    path.extend(more);
    Some(path)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCombineW(
    target: *mut u16,
    folder: *const u16,
    file: *const u16,
) -> *mut u16 {
    if target.is_null() {
        return target;
    }
    if folder.is_null() && file.is_null() {
        unsafe { *target = 0 };
        return core::ptr::null_mut();
    }
    let path = unsafe { join(units(folder), units(file)) };
    let path = path.map(|path| canonical(&path));
    unsafe {
        match path {
            Some(path) if store(target, &path) => target,
            _ => {
                *target = 0;
                core::ptr::null_mut()
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAppendW(path: *mut u16, more: *const u16) -> Bool {
    if path.is_null() || more.is_null() {
        return 0;
    }
    let text = unsafe { units(more) };
    // A leading backslash does not mean "from the root" here.
    let skipped = match text {
        [BACKSLASH, BACKSLASH, ..] => 0,
        [BACKSLASH, ..] => 1,
        _ => 0,
    };
    unsafe { !PathCombineW(path, path, more.add(skipped)).is_null() as Bool }
}

pub fn exists(path: &[u16]) -> bool {
    // SAFETY: the text ends in a null.
    unsafe { PathFileExistsW(crate::text::terminated(path).as_ptr()) != 0 }
}

pub fn is_folder(path: &[u16]) -> bool {
    // SAFETY: same as above.
    unsafe { PathIsDirectoryW(crate::text::terminated(path).as_ptr()) != 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFileExistsW(path: *const u16) -> Bool {
    if path.is_null() {
        return 0;
    }
    unsafe { (GetFileAttributesW(path) != INVALID_ATTRIBUTES) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsDirectoryW(path: *const u16) -> Bool {
    if path.is_null() {
        return 0;
    }
    match unsafe { GetFileAttributesW(path) } {
        INVALID_ATTRIBUTES => 0,
        attributes => (attributes & FILE_ATTRIBUTE_DIRECTORY) as Bool,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsRelativeW(path: *const u16) -> Bool {
    let path = unsafe { units(path) };
    (root_length(path) == 0) as Bool
}

/// From 0 (`A:`) to 25 (`Z:`), or -1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathGetDriveNumberW(path: *const u16) -> i32 {
    let path = unsafe { units(path) };
    let length = drive_length(path);
    match path[..length].iter().position(|&c| c == COLON) {
        Some(at) => (path[at - 1] as i32 | 0x20) - b'a' as i32,
        None => -1,
    }
}

fn blanks(text: &[u16]) -> usize {
    text.iter().take_while(|&&c| c == b' ' as u16).count()
}

/// `*` stands for any text and `?` for one character. The pattern may have left over at the end one
/// wildcard, or two with a dot in between: that is why `*.*` accepts names without an extension.
fn matches_one(name: &[u16], pattern: &[u16]) -> bool {
    /// That part of the pattern has just been reached.
    const NEW: u8 = 1;
    /// It is a `*` that has already taken something.
    const TAKING: u8 = 2;
    let wild = |c: &u16| *c == STAR || *c == QUESTION;
    // Parts of the pattern that may be active at the same time.
    let mut places = alloc::vec![0; pattern.len() + 1];
    places[0] = NEW;
    for unit in name {
        let mut next = alloc::vec![0; places.len()];
        for (at, c) in pattern.iter().enumerate() {
            if places[at] == 0 {
                continue;
            }
            if *c == STAR {
                next[at] |= TAKING;
                // It may stand for nothing. The spaces after it do not count.
                let after = at + 1;
                places[after + blanks(&pattern[after..])] |= NEW;
            } else if *c == QUESTION || same(&[*c], &[*unit]) {
                let after = at + 1;
                // Nor do those after `*.`.
                let skipped = match pattern[..after].ends_with(&[STAR, DOT]) {
                    true => blanks(&pattern[after..]),
                    false => 0,
                };
                next[after + skipped] |= NEW;
            }
        }
        places = next;
    }
    (0..places.len())
        .filter(|&at| places[at] != 0)
        .any(|at| match &pattern[at..] {
            [] => true,
            [c] => wild(c),
            [first, DOT, last] if places[at] & NEW != 0 => wild(first) && wild(last),
            left => *left == [STAR, DOT, STAR],
        })
}

/// Does it match any of the patterns, separated by `;`?
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathMatchSpecW(name: *const u16, patterns: *const u16) -> Bool {
    if name.is_null() || patterns.is_null() {
        return 0;
    }
    let (name, patterns) = unsafe { (units(name), units(patterns)) };
    if patterns.is_empty() {
        return 1;
    }
    let mut all = patterns.split(|&c| c == b';' as u16);
    all.any(|pattern| matches_one(name, &pattern[blanks(pattern)..])) as Bool
}

/// Shortens a path to `size` characters, including its null, by putting an ellipsis before the
/// name, and also after it if it still does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCompactPathExW(
    target: *mut u16,
    path: *const u16,
    size: u32,
    _flags: u32,
) -> Bool {
    if target.is_null() || path.is_null() || size == 0 {
        return 0;
    }
    let path = unsafe { units(path) };
    let room = size as usize - 1;
    // Windows also shortens one that fits exactly.
    if path.len() < room {
        unsafe { put(target, path) };
        return 1;
    }
    let dots = [DOT; 3];
    let start = name_start(path);
    let has_folder = start > 0 && is_separator(path[start - 1]);
    let last_bar = path.iter().rfind(|&&c| is_separator(c));
    let name = &path[start - has_folder as usize..];
    let mut short = Vec::new();
    if dots.len() + name.len() <= room && has_folder {
        short.extend(&path[..room - dots.len() - name.len()]);
        short.extend(dots);
        short.extend(last_bar);
        short.extend(&name[1..]);
    } else {
        // From the start, the dots and the backslash must be kept.
        let left = if has_folder {
            short.extend(dots);
            short.extend(last_bar);
            &name[1..]
        } else {
            name
        };
        let kept = room.saturating_sub(short.len() + dots.len());
        short.extend(&left[..kept.min(left.len())]);
        short.extend(dots);
    }
    short.truncate(room);
    unsafe { put(target, &short) };
    1
}
