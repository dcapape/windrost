//! Archivos `.ini`: grupos entre corchetes con líneas `nombre=valor`.

use crate::file::{CloseHandle, CreateFileW, GetFileSize};
use crate::overlapped::ReadFile;
use crate::text::{copy_text, wide};
use crate::{INVALID_HANDLE, SetLastError, error};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

/// Un nombre sin carpeta es de un archivo de la de Windows; sin nombre, `win.ini`.
unsafe fn read(file: *const u16) -> Option<String> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const MAXIMUM: u32 = 16 << 20;
    let name = unsafe { wide(file) };
    let is_separator = |&c: &u16| c == b'\\' as u16 || c == b'/' as u16 || c == b':' as u16;
    let folder = match name.iter().any(is_separator) {
        true => "",
        false => r"C:\Windows\",
    };
    let usual = if name.is_empty() { "win.ini" } else { "" };
    let path = folder.encode_utf16().chain(name.iter().copied());
    let path: Vec<u16> = path.chain(usual.encode_utf16()).chain([0]).collect();
    let mut data;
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
    Some(match data.strip_prefix(&[0xFF, 0xFE]) {
        Some(units) => {
            let units = units
                .as_chunks()
                .0
                .iter()
                .map(|&unit| u16::from_le_bytes(unit));
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        None => {
            let text = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
            String::from_utf8_lossy(text).into_owned()
        }
    })
}

enum Line<'a> {
    Section(&'a str),
    Value(&'a str, &'a str),
}

/// Las líneas que dicen algo: ni comentarios ni nombres sin valor.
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

/// Solo cuenta el primer grupo que se llame así.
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

/// Copia lo que quepa y dice cuánto, sin contar el nulo.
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

/// Textos seguidos, cada uno con su nulo, y otro nulo al final.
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

/// Sin `key` da los nombres del grupo, y sin `section`, los de los grupos.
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
        }
        SetLastError(error::FILE_NOT_FOUND);
        give(text(default).trim_end_matches(' '), target, size)
    }
}

/// Lo que haya de número al principio del texto.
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
