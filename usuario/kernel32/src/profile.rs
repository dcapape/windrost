//! `.ini` files: groups in brackets with `nombre=valor` lines.

use crate::file::{CloseHandle, CreateFileW, GetFileSize};
use crate::overlapped::{ReadFile, WriteFile};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, SetLastError, TRUE, error};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const UTF16_MARK: &[u8] = &[0xFF, 0xFE];
const INVALID_DATA: u32 = 13;
const UTF8_MARK: &[u8] = b"\xEF\xBB\xBF";

/// A name without a folder is of a file in the Windows one; without a name, `win.ini`.
unsafe fn path_of(file: *const u16) -> Vec<u16> {
    let name = unsafe { wide(file) };
    let is_separator = |&c: &u16| c == b'\\' as u16 || c == b'/' as u16 || c == b':' as u16;
    let folder = match name.iter().any(is_separator) {
        true => "",
        false => r"C:\Windows\",
    };
    let usual = if name.is_empty() { "win.ini" } else { "" };
    let path = folder.encode_utf16().chain(name.iter().copied());
    path.chain(usual.encode_utf16()).chain([0]).collect()
}

fn read_bytes(path: &[u16]) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const MAXIMUM: u32 = 16 << 20;
    let mut data;
    // SAFETY: `path` ends in a null and the other pointers are from here.
    unsafe {
        let (path, none) = (path.as_ptr(), ptr::null_mut());
        let file = CreateFileW(
            path,
            GENERIC_READ,
            SHARE_ALL,
            ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        );
        if file == INVALID_HANDLE {
            return None;
        }
        let size = GetFileSize(file, none).min(MAXIMUM);
        data = alloc::vec![0; size as usize];
        let mut read = 0;
        ReadFile(file, data.as_mut_ptr(), size, &mut read, ptr::null_mut());
        CloseHandle(file);
        data.truncate(read as usize);
    }
    Some(data)
}

/// The beginning of any file.
pub fn start_of(path: &[u16], size: usize) -> Option<Vec<u8>> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut data = read_bytes(&path)?;
    data.truncate(size);
    Some(data)
}

fn decode(data: &[u8]) -> String {
    match data.strip_prefix(UTF16_MARK) {
        Some(units) => {
            let units = units
                .as_chunks()
                .0
                .iter()
                .map(|&unit| u16::from_le_bytes(unit));
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        None => {
            let text = data.strip_prefix(UTF8_MARK).unwrap_or(data);
            String::from_utf8_lossy(text).into_owned()
        }
    }
}

unsafe fn read(file: *const u16) -> Option<String> {
    let data = read_bytes(&unsafe { path_of(file) })?;
    Some(decode(&data))
}

enum Line<'a> {
    Section(&'a str),
    Value(&'a str, &'a str),
}

/// The lines that say something: no comments and no names without a value.
fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        if line.starts_with(';') {
            return None;
        }
        if let Some(name) = line.strip_prefix('[') {
            let name = name.split_once(']').map_or(name, |(name, _)| name);
            return Some(Line::Section(name.trim()));
        }
        let (name, value) = line.split_once('=')?;
        Some(Line::Value(name.trim_end(), value.trim_start()))
    })
}

fn same(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

/// Only the first group with that name counts.
fn values<'a>(text: &'a str, section: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    lines(text)
        .skip_while(move |line| !matches!(line, Line::Section(name) if same(name, section)))
        .skip(1)
        .map_while(|line| match line {
            Line::Value(name, value) => Some((name, value)),
            Line::Section(_) => None,
        })
}

fn value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let found = values(text, section).find(|(name, _)| same(name, key));
    found.map(|(_, value)| value)
}

fn section_names(text: &str) -> Vec<&str> {
    let names = lines(text).filter_map(|line| match line {
        Line::Section(name) => Some(name),
        Line::Value(..) => None,
    });
    names.collect()
}

fn without_quotes(value: &str) -> &str {
    let inner = |quote| value.strip_prefix(quote)?.strip_suffix(quote);
    inner('"').or_else(|| inner('\'')).unwrap_or(value)
}

/// Copies whatever fits and says how much, without counting the null.
unsafe fn give(text: &str, target: *mut u16, size: u32) -> u32 {
    if target.is_null() || size == 0 {
        return 0;
    }
    let mut text: Vec<u16> = text.encode_utf16().collect();
    if text.len() >= size as usize {
        text.truncate(size as usize - 1);
        SetLastError(error::MORE_DATA);
    }
    unsafe { copy_text(&text, target, size) }
}

/// Consecutive texts, each with its null, and another null at the end.
unsafe fn give_list(list: &[&str], target: *mut u16, size: u32) -> u32 {
    if target.is_null() || size < 2 {
        return 0;
    }
    let units = list.iter().flat_map(|text| text.encode_utf16().chain([0]));
    let mut units: Vec<u16> = units.collect();
    let count = units.len().min(size as usize - 2);
    if units.len() >= size as usize {
        units.truncate(count);
        units.push(0);
        SetLastError(error::MORE_DATA);
        unsafe { copy_text(&units, target, size) };
        return count as u32;
    }
    unsafe { copy_text(&units, target, size) }
}

unsafe fn text(text: *const u16) -> String {
    String::from_utf16_lossy(unsafe { wide(text) })
}

/// Without `key` it gives the names of the group, and without `section`, those of the groups.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileStringW(
    section: *const u16,
    key: *const u16,
    default: *const u16,
    target: *mut u16,
    size: u32,
    file: *const u16,
) -> u32 {
    unsafe {
        if section.is_null() {
            return GetPrivateProfileSectionNamesW(target, size, file);
        }
        let content = read(file);
        let section = text(section);
        if key.is_null() {
            let content = content.as_deref().unwrap_or_default();
            let names: Vec<&str> = values(content, &section).map(|(name, _)| name).collect();
            if !names.is_empty() {
                return give_list(&names, target, size);
            }
        } else if let Some(found) = content
            .as_deref()
            .and_then(|content| value(content, &section, &text(key)))
        {
            return give(without_quotes(found), target, size);
        } else if file.is_null() && same(&section, "windows") && same(&text(key), "device") {
            // Where programs used to look for the default printer: it is that of `gdi32`.
            return give("Guardar como PDF,winspool,PORTPROMPT:", target, size);
        }
        SetLastError(error::FILE_NOT_FOUND);
        give(text(default).trim_end_matches(' '), target, size)
    }
}

/// Whatever number there is at the beginning of the text.
fn number(text: &str) -> u32 {
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (base, digits) = match text.get(..2) {
        Some("0x") => (16, &text[2..]),
        Some("0o") => (8, &text[2..]),
        Some("0b") => (2, &text[2..]),
        _ => (10, text),
    };
    let digits = digits.chars().map_while(|c| c.to_digit(base));
    let value = digits.fold(0u32, |all, digit| {
        all.wrapping_mul(base).wrapping_add(digit)
    });
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileIntW(
    section: *const u16,
    key: *const u16,
    default: i32,
    file: *const u16,
) -> u32 {
    let (section, key) = unsafe { (text(section), text(key)) };
    let content = unsafe { read(file) };
    let found = content
        .as_deref()
        .and_then(|content| value(content, &section, &key));
    match found {
        Some(found) if !found.is_empty() => number(found),
        Some(_) => default as u32,
        None => {
            SetLastError(error::FILE_NOT_FOUND);
            default as u32
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionNamesW(
    target: *mut u16,
    size: u32,
    file: *const u16,
) -> u32 {
    let content = unsafe { read(file) };
    if content.is_none() {
        SetLastError(error::FILE_NOT_FOUND);
    }
    let content = content.unwrap_or_default();
    unsafe { give_list(&section_names(&content), target, size) }
}

/// The lines of the group as they are, `nombre=valor`, without those that are comments.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionW(
    section: *const u16,
    target: *mut u16,
    size: u32,
    file: *const u16,
) -> u32 {
    let content = unsafe { read(file) };
    if content.is_none() {
        SetLastError(error::FILE_NOT_FOUND);
    }
    let content = content.unwrap_or_default();
    let section = unsafe { text(section) };
    let lines: Vec<String> = values(&content, &section)
        .map(|(name, value)| alloc::format!("{name}={value}"))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    unsafe { give_list(&lines, target, size) }
}

/// Sets a value in the text of a file, or removes the value or the whole group. The rest stays as
/// it was.
fn edit(content: &str, section: &str, key: Option<&str>, value: Option<&str>) -> String {
    let is_header = |line: &str| match lines(line).next() {
        Some(Line::Section(name)) => Some(same(name, section)),
        _ => None,
    };
    let all: Vec<&str> = content.split_inclusive('\n').collect();
    let mut result = String::with_capacity(content.len() + 64);
    let add_line = |result: &mut String, text: &[&str]| {
        if !result.is_empty() && !result.ends_with('\n') {
            result.push_str("\r\n");
        }
        text.iter().for_each(|part| result.push_str(part));
        result.push_str("\r\n");
    };
    let Some(start) = all.iter().position(|line| is_header(line) == Some(true)) else {
        result.push_str(content);
        if let (Some(key), Some(value)) = (key, value) {
            add_line(&mut result, &["[", section, "]"]);
            add_line(&mut result, &[key, "=", value]);
        }
        return result;
    };
    let inside = &all[start + 1..];
    let count = inside.iter().position(|line| is_header(line).is_some());
    let (inside, after) = inside.split_at(count.unwrap_or(inside.len()));
    all[..start].iter().for_each(|line| result.push_str(line));
    let Some(key) = key else {
        after.iter().for_each(|line| result.push_str(line));
        return result;
    };
    result.push_str(all[start]);
    let name_of = |line: &str| match lines(line).next() {
        Some(Line::Value(name, _)) => Some(same(name, key)),
        _ => None,
    };
    let old = inside.iter().position(|line| name_of(line) == Some(true));
    // A new one goes after the last existing one, before the comments and the gaps.
    let last = inside.iter().rposition(|line| name_of(line).is_some());
    let end = old.or(last.map(|last| last + 1)).unwrap_or(0);
    inside[..end].iter().for_each(|line| result.push_str(line));
    if let Some(value) = value {
        // The ending and the spelling of the name are kept from the previous line.
        match old.and_then(|at| inside[at].split_once('=')) {
            Some((name, before)) => {
                [name, "=", value]
                    .iter()
                    .for_each(|part| result.push_str(part));
                let end = before.trim_end_matches(['\r', '\n']).len();
                result.push_str(&before[end..]);
            }
            None => add_line(&mut result, &[key, "=", value]),
        }
    }
    let rest = &inside[end + old.is_some() as usize..];
    for line in rest.iter().chain(after) {
        result.push_str(line);
    }
    result
}

/// Without `value` it removes the value, and without `key`, the group. The file stays in the
/// encoding it had; a new one is in UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileStringW(
    section: *const u16,
    key: *const u16,
    value: *const u16,
    file: *const u16,
) -> Bool {
    if section.is_null() {
        // It is the way to ask for pending data to be saved, and here there is none left.
        return FALSE;
    }
    let optional = |pointer: *const u16| (!pointer.is_null()).then(|| unsafe { text(pointer) });
    let (section, key, value) = unsafe { (text(section), optional(key), optional(value)) };
    let creates = key.is_some() && value.is_some();
    // SAFETY: the caller guarantees it.
    unsafe {
        change(file, creates, |content| {
            edit(content, &section, key.as_deref(), value.as_deref())
        })
    }
}

/// Rewrites a file. If it is not there, it is only created if `creates`.
unsafe fn change(file: *const u16, creates: bool, edit: impl FnOnce(&str) -> String) -> Bool {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const SHARE_READ: u32 = 1;
    const CREATE_ALWAYS: u32 = 2;
    let path = unsafe { path_of(file) };
    let before = read_bytes(&path);
    if before.is_none() && !creates {
        return TRUE;
    }
    let before = before.unwrap_or_default();
    let content = decode(&before);
    let mut edited = edit(&content);
    // Like Windows, it does not leave the last line unfinished.
    if !edited.is_empty() && !edited.ends_with('\n') {
        edited.push_str("\r\n");
    }
    if edited == content {
        return TRUE;
    }
    let mut data = Vec::with_capacity(edited.len() + 3);
    if before.starts_with(UTF16_MARK) {
        data.extend_from_slice(UTF16_MARK);
        data.extend(edited.encode_utf16().flat_map(u16::to_le_bytes));
    } else {
        if before.starts_with(UTF8_MARK) {
            data.extend_from_slice(UTF8_MARK);
        }
        data.extend_from_slice(edited.as_bytes());
    }
    // SAFETY: `path` ends in a null and the other pointers are from here.
    unsafe {
        let file = CreateFileW(
            path.as_ptr(),
            GENERIC_WRITE,
            SHARE_READ,
            ptr::null(),
            CREATE_ALWAYS,
            0,
            0,
        );
        if file == INVALID_HANDLE {
            return FALSE;
        }
        let mut written = 0;
        let (bytes, size) = (data.as_ptr(), data.len() as u32);
        let done = WriteFile(file, bytes, size, &mut written, ptr::null_mut());
        CloseHandle(file);
        (done != FALSE && written == size) as Bool
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileStringA(
    section: *const u8,
    key: *const u8,
    value: *const u8,
    file: *const u8,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let [section, key, value, file] = [section, key, value, file].map(|text| to_wide(text));
        WritePrivateProfileStringW(
            pointer(&section),
            pointer(&key),
            pointer(&value),
            pointer(&file),
        )
    }
}

/// The new lines of a group, in place of the ones it had.
fn replace(content: &str, section: &str, new: &[String]) -> String {
    let is_header = |line: &str| match lines(line).next() {
        Some(Line::Section(name)) => Some(same(name, section)),
        _ => None,
    };
    let all: Vec<&str> = content.split_inclusive('\n').collect();
    let start = all.iter().position(|line| is_header(line) == Some(true));
    let (before, after) = match start {
        Some(start) => {
            let (before, rest) = all.split_at(start + 1);
            let end = rest.iter().position(|line| is_header(line).is_some());
            (before.concat(), rest[end.unwrap_or(rest.len())..].concat())
        }
        None => (content.into(), String::new()),
    };
    let mut result = before;
    if !result.is_empty() && !result.ends_with('\n') {
        result.push_str("\r\n");
    }
    if start.is_none() {
        result.push_str(&alloc::format!("[{section}]\r\n"));
    }
    for line in new {
        result.push_str(line);
        result.push_str("\r\n");
    }
    result + &after
}

unsafe fn write_section(section: *const u16, lines: Option<Vec<String>>, file: *const u16) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        if section.is_null() {
            return FALSE;
        }
        let section = text(section);
        change(file, lines.is_some(), |content| match &lines {
            Some(lines) => replace(content, &section, lines),
            None => edit(content, &section, None, None),
        })
    }
}

/// `lines` is several consecutive texts, `nombre=valor`, and an empty one at the end.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileSectionW(
    section: *const u16,
    lines: *const u16,
    file: *const u16,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let list = (!lines.is_null()).then(|| {
            let mut at = lines;
            let next = || {
                let line = wide(at);
                at = at.add(line.len() + 1);
                (!line.is_empty()).then(|| String::from_utf16_lossy(line))
            };
            core::iter::from_fn(next).collect()
        });
        write_section(section, list, file)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileSectionA(
    section: *const u8,
    lines: *const u8,
    file: *const u8,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let list = (!lines.is_null()).then(|| {
            let mut at = lines;
            let next = || {
                let line = core::ffi::CStr::from_ptr(at.cast()).to_bytes();
                at = at.add(line.len() + 1);
                (!line.is_empty()).then(|| String::from_utf8_lossy(line).into_owned())
            };
            core::iter::from_fn(next).collect()
        });
        let (section, file) = (to_wide(section), to_wide(file));
        write_section(pointer(&section), list, pointer(&file))
    }
}

// --- Datos ---

/// The data goes in hexadecimal, followed by the sum of all of it to know whether it is intact.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WritePrivateProfileStructW(
    section: *const u16,
    key: *const u16,
    data: *const u8,
    size: u32,
    file: *const u16,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        if data.is_null() {
            return WritePrivateProfileStringW(section, key, ptr::null(), file);
        }
        let data = core::slice::from_raw_parts(data, size as usize);
        let sum = data.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
        let bytes = data.iter().chain([&sum]);
        let text: String = bytes.map(|byte| alloc::format!("{byte:02X}")).collect();
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        WritePrivateProfileStringW(section, key, text.as_ptr(), file)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileStructW(
    section: *const u16,
    key: *const u16,
    target: *mut u8,
    size: u32,
    file: *const u16,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let content = read(file).unwrap_or_default();
        let Some(found) = value(&content, &text(section), &text(key)) else {
            SetLastError(error::FILE_NOT_FOUND);
            return FALSE;
        };
        let digits = found.as_bytes().as_chunks::<2>().0.iter();
        let byte = |pair: &[u8; 2]| u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok();
        let bytes: Option<Vec<u8>> = digits.map(byte).collect();
        let is_right = |bytes: &Vec<u8>| {
            bytes.len() == size as usize + 1 && found.len() == bytes.len() * 2 && {
                let sum = |sum: u8, &byte: &u8| sum.wrapping_add(byte);
                bytes[..size as usize].iter().fold(0, sum) == bytes[size as usize]
            }
        };
        let Some(bytes) = bytes.filter(is_right) else {
            SetLastError(INVALID_DATA);
            return FALSE;
        };
        target.copy_from_nonoverlapping(bytes.as_ptr(), size as usize);
        TRUE
    }
}
