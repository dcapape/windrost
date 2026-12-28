//! More `shlwapi` paths: roots, quotes, network computers and relative paths.

use crate::E_INVALIDARG;
use crate::paths::{canonical, exists, extension_start, is_folder, name_start, root_length};
use crate::text::*;
use crate::urls::{has_scheme, to_path};
use alloc::vec::Vec;
use core::ptr;

type Bool = i32;

const BLANK: u16 = b' ' as u16;
const QUOTE: u16 = b'"' as u16;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut crate::items::Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut crate::items::Found) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn SearchPathW(
        folders: *const u16,
        name: *const u16,
        extension: *const u16,
        size: u32,
        target: *mut u16,
        name_part: *mut *mut u16,
    ) -> u32;
}

/// What follows `\\` if it is from a network computer.
fn after_network(path: &[u16]) -> Option<&[u16]> {
    match path {
        [BACKSLASH, BACKSLASH, rest @ ..] => match rest.first() {
            Some(&c) if c == b'?' as u16 => rest
                .get(2..)
                .filter(|rest| starts_with(rest, "UNC\\"))
                .map(|rest| &rest[4..]),
            _ => Some(rest),
        },
        _ => None,
    }
}

fn bars(text: &[u16]) -> usize {
    text.iter().filter(|&&c| c == BACKSLASH).count()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsUNCW(path: *const u16) -> Bool {
    after_network(unsafe { units(path) }).is_some() as Bool
}

/// Only the computer: `\\equipo`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsUNCServerW(path: *const u16) -> Bool {
    let path = unsafe { units(path) };
    after_network(path).is_some_and(|rest| bars(rest) == 0) as Bool
}

/// The computer and a shared folder: `\\equipo\carpeta`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsUNCServerShareW(path: *const u16) -> Bool {
    let path = unsafe { units(path) };
    after_network(path).is_some_and(|rest| bars(rest) == 1) as Bool
}

/// `\`, `X:\`, `\\equipo` o `\\equipo\carpeta`.
fn is_root(path: &[u16]) -> bool {
    match path {
        [BACKSLASH] => true,
        [letter, COLON, BACKSLASH] => is_letter(*letter),
        _ => {
            after_network(path).is_some_and(|rest| bars(rest) <= 1 && !rest.ends_with(&[BACKSLASH]))
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsRootW(path: *const u16) -> Bool {
    is_root(unsafe { units(path) }) as Bool
}

/// What the root takes up, with its backslash: `X:\` or `\\equipo\carpeta\`.
fn skipped(path: &[u16]) -> Option<usize> {
    if after_network(path).is_some() {
        let mut found = (0..path.len()).filter(|&at| path[at] == BACKSLASH);
        return found.nth(3).map(|at| at + 1);
    }
    match path {
        [letter, COLON, BACKSLASH, ..] if is_letter(*letter) => Some(3),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathSkipRootW(path: *const u16) -> *const u16 {
    match skipped(unsafe { units(path) }) {
        Some(at) => path.wrapping_add(at),
        None => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathStripToRootW(path: *mut u16) -> Bool {
    if path.is_null() {
        return 0;
    }
    unsafe {
        loop {
            if is_root(units(path)) {
                return 1;
            }
            if crate::paths::PathRemoveFileSpecW(path) == 0 {
                *path = 0;
                return 0;
            }
        }
    }
}

/// The root of a path, without its trailing backslash except for drives.
fn root(path: &[u16]) -> &[u16] {
    let mut path = path;
    while !is_root(path) {
        let start = root_length(path).min(path.len());
        match path[start..].iter().rposition(|&c| c == BACKSLASH) {
            Some(at) => path = &path[..start + at],
            None if start > 0 && start < path.len() => path = &path[..start],
            None => return &[],
        }
    }
    path
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsSameRootW(a: *const u16, b: *const u16) -> Bool {
    let (a, b) = unsafe { (root(units(a)), root(units(b))) };
    (!a.is_empty() && same(a, b)) as Bool
}

/// What two paths share, by whole names.
fn common(a: &[u16], b: &[u16]) -> usize {
    // A network one and a local one share nothing, even if they start with a backslash.
    if after_network(a).is_some() != after_network(b).is_some() {
        return 0;
    }
    let first = if after_network(a).is_some() { 2 } else { 0 };
    let is_end = |path: &[u16], at: usize| matches!(path.get(at), None | Some(&BACKSLASH));
    let longest = a.len().min(b.len());
    let mut length = 0;
    for at in first..=longest {
        if is_end(a, at) && is_end(b, at) {
            length = at;
        }
        if at < longest && !same(&a[at..=at], &b[at..=at]) {
            break;
        }
    }
    // The backslash of a drive is part of it.
    if length == 2 && a.get(1) == Some(&COLON) && a.get(2) == Some(&BACKSLASH) {
        length = 3;
    }
    length
}

/// Copies what they share, if told where, and returns how long it is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCommonPrefixW(
    a: *const u16,
    b: *const u16,
    target: *mut u16,
) -> i32 {
    unsafe {
        let a = units(a);
        let length = common(a, units(b)).min(MAX_PATH - 1);
        if !target.is_null() {
            put(target, &a[..length]);
        }
        length as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsPrefixW(prefix: *const u16, path: *const u16) -> Bool {
    let (prefix, path) = unsafe { (units(prefix), units(path)) };
    (common(prefix, path) == prefix.len()) as Bool
}

/// How to go from a folder, or from that of a file, to somewhere else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRelativePathToW(
    target: *mut u16,
    from: *const u16,
    from_attributes: u32,
    to: *const u16,
    _to_attributes: u32,
) -> Bool {
    const DIRECTORY: u32 = 0x10;
    if target.is_null() || from.is_null() || to.is_null() {
        return 0;
    }
    let (from, to) = unsafe { (units(from), units(to)) };
    let from = match from_attributes & DIRECTORY {
        0 => {
            let end = from.iter().rposition(|&c| c == BACKSLASH);
            &from[..end.unwrap_or(0)]
        }
        _ => from.strip_suffix(&[BACKSLASH]).unwrap_or(from),
    };
    let shared = common(from, to);
    if shared == 0 {
        unsafe { *target = 0 };
        return 0;
    }
    let left = from[shared..].split(|&c| c == BACKSLASH);
    let mut path = Vec::new();
    match left.filter(|name| !name.is_empty()).count() {
        0 => path.push(DOT),
        ups => {
            for at in 0..ups {
                path.extend_from_slice(if at == 0 {
                    &[DOT; 2]
                } else {
                    &[BACKSLASH, DOT, DOT]
                });
            }
        }
    }
    let rest = to[shared..]
        .strip_prefix(&[BACKSLASH])
        .unwrap_or(&to[shared..]);
    if !rest.is_empty() {
        path.push(BACKSLASH);
        path.extend(rest);
    }
    let fits = path.len() < MAX_PATH;
    unsafe { put(target, if fits { &path } else { &[] }) };
    fits as Bool
}

/// Returns where it ends, or nothing if it does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAddBackslashW(path: *mut u16) -> *mut u16 {
    if path.is_null() {
        return path;
    }
    unsafe {
        let text = units(path);
        let length = text.len();
        if length >= MAX_PATH - 1 {
            return ptr::null_mut();
        }
        if length > 0 && text[length - 1] != BACKSLASH {
            put(path.add(length), &[BACKSLASH]);
            return path.add(length + 1);
        }
        path.add(length)
    }
}

/// That of a root stays. Returns where it was, or where it ends.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRemoveBackslashW(path: *mut u16) -> *mut u16 {
    if path.is_null() {
        return path;
    }
    unsafe {
        let text = units(path);
        let Some(last) = text.len().checked_sub(1) else {
            return path;
        };
        if text[last] != BACKSLASH {
            return path.add(text.len());
        }
        if !is_root(text) {
            *path.add(last) = 0;
        }
        path.add(last)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindNextComponentW(path: *const u16) -> *const u16 {
    if path.is_null() || unsafe { *path } == 0 {
        return ptr::null();
    }
    let text = unsafe { units(path) };
    let Some(at) = text.iter().position(|&c| c == BACKSLASH) else {
        return path.wrapping_add(text.len());
    };
    // The two backslashes of a computer count as one.
    let double = text.get(at + 1) == Some(&BACKSLASH);
    path.wrapping_add(at + 1 + double as usize)
}

/// What a character can be: invalid, wildcard, for long or short names, and separator.
#[unsafe(no_mangle)]
pub extern "system" fn PathGetCharTypeW(unit: u16) -> u32 {
    const INVALID: u32 = 0;
    const LONG: u32 = 1;
    const SHORT: u32 = 2;
    const WILD: u32 = 4;
    const SEPARATOR: u32 = 8;
    match u8::try_from(unit) {
        Ok(b'*' | b'?') => WILD,
        Ok(b'\\' | b'/' | b':') => SEPARATOR,
        Ok(..b' ' | b'"' | b'<' | b'>' | b'|') => INVALID,
        Ok(b' ' | b'+' | b',' | b';' | b'=' | b'[' | b']' | b'.') => LONG,
        _ => LONG | SHORT,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn PathGetCharTypeA(unit: u8) -> u32 {
    PathGetCharTypeW(unit as u16)
}

/// Is it a name, without a folder or a drive?
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsFileSpecW(path: *const u16) -> Bool {
    if path.is_null() {
        return 0;
    }
    let path = unsafe { units(path) };
    !path.iter().any(|c| [BACKSLASH, COLON].contains(c)) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsURLW(path: *const u16) -> Bool {
    has_scheme(unsafe { units(path) }) as Bool
}

/// Searches for it in the given folders and in the system ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindOnPathW(name: *mut u16, folders: *const *const u16) -> Bool {
    if name.is_null() {
        return 0;
    }
    unsafe {
        let text = units(name).to_vec();
        let given = (0..).map_while(|at| {
            let folder = (!folders.is_null()).then(|| *folders.add(at))?;
            (!folder.is_null()).then(|| units(folder))
        });
        for folder in given {
            let bar = if folder.ends_with(&[BACKSLASH]) {
                &[][..]
            } else {
                &[BACKSLASH]
            };
            let path = [folder, bar, &text].concat();
            if path.len() < MAX_PATH && exists(&path) {
                put(name, &path);
                return 1;
            }
        }
        let mut target = alloc::vec![0; MAX_PATH];
        let (own, size) = (terminated(&text), MAX_PATH as u32);
        let none = ptr::null_mut();
        let length = SearchPathW(
            ptr::null(),
            own.as_ptr(),
            ptr::null(),
            size,
            target.as_mut_ptr(),
            none,
        );
        if !(1..size).contains(&length) {
            return 0;
        }
        put(name, &target[..length as usize]);
    }
    1
}

/// Only if it has spaces.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathQuoteSpacesW(path: *mut u16) -> Bool {
    if path.is_null() {
        return 0;
    }
    unsafe {
        let text = units(path);
        if !text.contains(&BLANK) || text.len() + 3 > MAX_PATH {
            return 0;
        }
        let quoted = [&[QUOTE], text, &[QUOTE]].concat();
        put(path, &quoted);
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathUnquoteSpacesW(path: *mut u16) -> Bool {
    unsafe {
        if let [QUOTE, inside @ .., QUOTE] = units(path) {
            let inside = inside.to_vec();
            put(path, &inside);
            return 1;
        }
    }
    0
}

/// Those on the sides.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRemoveBlanksW(path: *mut u16) {
    if path.is_null() {
        return;
    }
    unsafe {
        let text = units(path);
        let start = text.iter().position(|&c| c != BLANK).unwrap_or(text.len());
        let end = text.iter().rposition(|&c| c != BLANK);
        let kept = text[start..end.map_or(start, |at| at + 1)].to_vec();
        put(path, &kept);
    }
}

/// What follows the first space that is not inside quotes.
fn arguments(line: &[u16]) -> usize {
    let mut quoted = false;
    for (at, &c) in line.iter().enumerate() {
        match c {
            QUOTE => quoted = !quoted,
            BLANK if !quoted => return at + 1,
            _ => {}
        }
    }
    line.len()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathGetArgsW(line: *const u16) -> *const u16 {
    line.wrapping_add(arguments(unsafe { units(line) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRemoveArgsW(line: *mut u16) {
    unsafe {
        let text = units(line);
        let at = arguments(text);
        if at < text.len() || text.ends_with(&[BLANK]) {
            *line.add(at - 1) = 0;
        }
    }
}

/// Replaces whatever extension it has, or adds it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRenameExtensionW(path: *mut u16, extension: *const u16) -> Bool {
    unsafe {
        let start = extension_start(units(path));
        let extension = units(extension);
        if path.is_null() || start + extension.len() >= MAX_PATH {
            return 0;
        }
        put(path.add(start), extension);
    }
    1
}

/// A name all in uppercase, like those of MS-DOS, with only the first letter kept so.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathMakePrettyW(path: *mut u16) -> Bool {
    let text = unsafe { units(path) };
    let is_lower = |&c: &u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_lowercase());
    if text.is_empty() || text.iter().any(is_lower) {
        return 0;
    }
    for at in 1..text.len() {
        // SAFETY: it is inside the text.
        unsafe {
            if let Ok(letter) = u8::try_from(*path.add(at)) {
                *path.add(at) = letter.to_ascii_lowercase() as u16;
            }
        }
    }
    1
}

/// Separa `archivo,número`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathParseIconLocationW(path: *mut u16) -> i32 {
    unsafe {
        let text = units(path);
        let mut index = 0;
        if let Some(at) = text.iter().rposition(|&c| c == b',' as u16) {
            index = crate::words::number(&text[at + 1..]);
            *path.add(at) = 0;
        }
        PathUnquoteSpacesW(path);
        PathRemoveBlanksW(path);
        index
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsDirectoryEmptyW(path: *const u16) -> Bool {
    let path = unsafe { units(path) };
    if !is_folder(path) {
        return 0;
    }
    let bar = if path.ends_with(&[BACKSLASH]) {
        "*"
    } else {
        "\\*"
    };
    let pattern = terminated(&[path, &wide(bar)].concat());
    let mut found = crate::items::Found::new();
    // SAFETY: the text ends in a null, and the search is closed when finished.
    unsafe {
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == u64::MAX {
            return 1;
        }
        let mut empty = true;
        loop {
            empty &= matches!(found.name(), [DOT] | [DOT, DOT]);
            if !empty || FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
        empty as Bool
    }
}

/// A name that does not fit in the eight and three of MS-DOS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsLFNFileSpecW(name: *const u16) -> Bool {
    let name = unsafe { units(name) };
    let start = extension_start(name);
    let extension = name[start..].len().saturating_sub(1);
    (start > 8 || extension > 3 || name.contains(&BLANK)) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathMakeSystemFolderW(path: *const u16) -> Bool {
    is_folder(unsafe { units(path) }) as Bool
}

/// A full path that can be taken as good without checking it: the drive has to exist.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathSearchAndQualifyW(
    path: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFullPathNameW(
            path: *const u16,
            size: u32,
            target: *mut u16,
            name: *mut *mut u16,
        ) -> u32;
    }
    unsafe {
        let is_plain = PathIsFileSpecW(path) != 0;
        let none = ptr::null_mut();
        let length = match is_plain {
            true => SearchPathW(ptr::null(), path, ptr::null(), size, target, none),
            false => GetFullPathNameW(path, size, target, none),
        };
        (1..size).contains(&length) as Bool
    }
}

/// Replaces the beginning with the variable that says it, if there is one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathUnExpandEnvStringsW(
    path: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    const VARIABLES: [&str; 6] = [
        "APPDATA",
        "USERPROFILE",
        "ALLUSERSPROFILE",
        "ProgramFiles",
        "SystemRoot",
        "SystemDrive",
    ];
    let path = unsafe { units(path) };
    for name in VARIABLES {
        let variable = terminated(&wide(name));
        let mut value = [0u16; MAX_PATH];
        // SAFETY: the text ends in a null and how much fits is given.
        let length = unsafe {
            GetEnvironmentVariableW(variable.as_ptr(), value.as_mut_ptr(), MAX_PATH as u32)
        } as usize;
        let value = &value[..length.min(MAX_PATH)];
        if value.is_empty() || common(value, path) != value.len() {
            continue;
        }
        let short = [
            &wide("%")[..],
            &wide(name),
            &wide("%"),
            &path[value.len()..],
        ]
        .concat();
        if target.is_null() || short.len() >= size as usize {
            return 0;
        }
        unsafe { put(target, &short) };
        return 1;
    }
    0
}

/// Shortens a path until it fits in `width` pixels, removing from the middle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCompactPathW(context: u64, path: *mut u16, width: u32) -> Bool {
    if path.is_null() {
        return 0;
    }
    let text = unsafe { units(path) }.to_vec();
    // SAFETY: the borrowed context is given back.
    let context_used = match context {
        0 => unsafe { GetDC(0) },
        context => context,
    };
    let measure = |text: &[u16]| {
        let mut size = [0i32; 2];
        // SAFETY: the length of the text is given.
        unsafe { GetTextExtentPoint32W(context_used, text.as_ptr(), text.len() as i32, &mut size) };
        size[0] as u32
    };
    let mut done = 1;
    if measure(&text) > width {
        let start = name_start(&text);
        let start = start - (start > 0 && text[start - 1] == BACKSLASH) as usize;
        let (folder, name) = text.split_at(start);
        let dots = [DOT; 3];
        let short = (0..=folder.len())
            .rev()
            .map(|kept| [&folder[..kept], &dots, name].concat())
            .find(|short| measure(short) <= width);
        let short = short.unwrap_or_else(|| {
            // Not even the name alone: it is cut too.
            done = 0;
            let tail = (0..=name.len()).rev();
            let mut cut = tail.map(|kept| [&dots, &name[..kept], &dots].concat());
            cut.find(|short| measure(short) <= width)
                .unwrap_or(dots.to_vec())
        });
        if short.len() <= text.len() {
            unsafe { put(path, &short) };
        }
    }
    if context == 0 {
        // SAFETY: it was requested above.
        unsafe { ReleaseDC(0, context_used) };
    }
    done
}

crate::lazy::lazy! { c"user32.dll":
    fn GetDC(window: u64) -> u64;
    fn ReleaseDC(window: u64, context: u64) -> i32;
}

crate::lazy::lazy! { c"gdi32.dll":
    fn GetTextExtentPoint32W(context: u64, text: *const u16, count: i32, size: *mut [i32; 2]) -> i32;
}

/// `size` goes in with what fits and comes out with what was written, not counting the null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCreateFromUrlW(
    url: *const u16,
    target: *mut u16,
    size: *mut u32,
    _reserved: u32,
) -> i32 {
    if url.is_null() || target.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let Some(path) = to_path(units(url)) else {
            return E_INVALIDARG;
        };
        crate::address::give(&path, target, size)
    }
}

// --- From `shell32` ---

comun::numbered! {
    PathMakeUniqueName: PathMakeUniqueName = 47;
    PathResolve: PathResolve = 51;
}

/// A name that is not in the folder: `nombre (2).ext`, `nombre (3).ext`…
unsafe extern "system" fn PathMakeUniqueName(
    target: *mut u16,
    size: u32,
    _template: *const u16,
    long: *const u16,
    folder: *const u16,
) -> Bool {
    unsafe {
        let (name, folder) = (units(long), units(folder));
        let (name, extension) = name.split_at(extension_start(name));
        let bar = if folder.ends_with(&[BACKSLASH]) {
            &[][..]
        } else {
            &[BACKSLASH]
        };
        for number in 1..1000 {
            let mark = match number {
                1 => Vec::new(),
                _ => wide(&alloc::format!(" ({number})")),
            };
            let path = [folder, bar, name, &mark, extension].concat();
            if path.len() >= size as usize {
                return 0;
            }
            if !exists(&path) {
                put(target, &path);
                return 1;
            }
        }
    }
    0
}

/// Completes a path. If it is just a name, searches for it. Returns whether it has found it.
unsafe extern "system" fn PathResolve(
    path: *mut u16,
    folders: *const *const u16,
    _flags: u32,
) -> i32 {
    unsafe {
        if PathIsFileSpecW(path) != 0 {
            return PathFindOnPathW(path, folders);
        }
        let whole = canonical(units(path));
        if whole.len() < MAX_PATH {
            put(path, &whole);
        }
        exists(&whole) as i32
    }
}
