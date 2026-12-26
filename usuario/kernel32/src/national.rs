//! Comparación y clasificación de textos, sin diferencias entre idiomas.

use crate::text::{CP_UTF8, copy_text};
use crate::{Bool, FALSE, SetLastError, TRUE, error, fail};
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::slice;

const LESS: i32 = 1;
const EQUAL: i32 = 2;
const GREATER: i32 = 3;

pub fn upper(c: u16) -> u16 {
    change(c, |c| c.to_uppercase())
}

fn lower(c: u16) -> u16 {
    change(c, |c| c.to_lowercase())
}

/// Un carácter que al cambiar da varios se queda como está.
fn change<I: Iterator<Item = char>>(c: u16, action: impl Fn(char) -> I) -> u16 {
    let Some(old) = char::from_u32(c as u32) else {
        return c;
    };
    let mut new = action(old);
    match (new.next(), new.next()) {
        (Some(new), None) => u16::try_from(new as u32).unwrap_or(c),
        _ => c,
    }
}

/// Texto con su longitud, que si es negativa llega hasta el nulo.
unsafe fn text<'a>(text: *const u16, length: i32) -> &'a [u16] {
    if length < 0 {
        return unsafe { crate::text::wide(text) };
    }
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, length as usize) }
}

fn result(ordering: Ordering) -> i32 {
    match ordering {
        Ordering::Less => LESS,
        Ordering::Equal => EQUAL,
        Ordering::Greater => GREATER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringOrdinal(
    a: *const u16,
    a_length: i32,
    b: *const u16,
    b_length: i32,
    ignore_case: Bool,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let (a, b) = unsafe { (text(a, a_length), text(b, b_length)) };
    let key = |&c: &u16| if ignore_case != 0 { upper(c) } else { c };
    result(a.iter().map(key).cmp(b.iter().map(key)))
}

/// Orden de diccionario aproximado: primero sin mirar mayúsculas y, si empatan, las
/// minúsculas delante.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringW(
    _locale: u32,
    flags: u32,
    a: *const u16,
    a_length: i32,
    b: *const u16,
    b_length: i32,
) -> i32 {
    const IGNORE_CASE: u32 = 1;
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let (a, b) = unsafe { (text(a, a_length), text(b, b_length)) };
    let first = a.iter().map(|&c| lower(c)).cmp(b.iter().map(|&c| lower(c)));
    let order = if flags & IGNORE_CASE != 0 {
        first
    } else {
        first.then_with(|| b.cmp(a))
    };
    result(order)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringEx(
    _locale: u64,
    flags: u32,
    a: *const u16,
    a_length: i32,
    b: *const u16,
    b_length: i32,
    _version: u64,
    _reserved: u64,
    _parameter: u64,
) -> i32 {
    unsafe { CompareStringW(0, flags, a, a_length, b, b_length) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringW(
    _locale: u32,
    flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    const LOWERCASE: u32 = 0x100;
    const UPPERCASE: u32 = 0x200;
    if source.is_null() || length == 0 || size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut result = unsafe { text(source, length) }.to_vec();
    if length < 0 {
        result.push(0);
    }
    for c in &mut result {
        *c = match flags {
            _ if flags & UPPERCASE != 0 => upper(*c),
            _ if flags & LOWERCASE != 0 => lower(*c),
            _ => *c,
        };
    }
    if size == 0 {
        return result.len() as i32;
    }
    if result.len() > size as usize {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { target.copy_from(result.as_ptr(), result.len()) };
    result.len() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringEx(
    _locale: u64,
    flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
    _version: u64,
    _reserved: u64,
    _parameter: u64,
) -> i32 {
    unsafe { LCMapStringW(0, flags, source, length, target, size) }
}

/// Tipos de `GetStringType` con la clase 1, los mismos de `ctype.h`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeW(
    class: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
) -> Bool {
    if source.is_null() || target.is_null() || class != 1 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut units = unsafe { text(source, length) }.to_vec();
    if length < 0 {
        units.push(0);
    }
    for (index, unit) in units.into_iter().enumerate() {
        const DEFINED: u16 = 0x200;
        let c = char::from_u32(unit as u32).unwrap_or('\u{FFFD}');
        let kinds = [
            (c.is_uppercase(), 1),
            (c.is_lowercase(), 2),
            (c.is_ascii_digit(), 4),
            (c.is_whitespace(), 8),
            (c.is_ascii_punctuation(), 0x10),
            (c.is_control(), 0x20),
            (c == ' ' || c == '\t', 0x40),
            (c.is_ascii_hexdigit(), 0x80),
            (c.is_alphabetic(), 0x100),
        ];
        let kinds = kinds.into_iter().filter(|kind| kind.0);
        unsafe { *target.add(index) = kinds.fold(DEFINED, |all, kind| all | kind.1) };
    }
    TRUE
}

/// Las páginas de códigos de dos bytes, asiáticas, no se admiten.
#[unsafe(no_mangle)]
pub extern "system" fn IsDBCSLeadByte(_byte: u8) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsDBCSLeadByteEx(_page: u32, _byte: u8) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidCodePage(page: u32) -> Bool {
    (page == CP_UTF8) as Bool
}

/// `CPINFO`.
#[repr(C)]
pub struct CodePage {
    maximum_size: u32,
    default: [u8; 2],
    lead: [u8; 12],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCPInfo(_page: u32, target: *mut CodePage) -> Bool {
    unsafe {
        *target = CodePage {
            maximum_size: 4,
            default: [b'?', 0],
            lead: [0; 12],
        };
    }
    TRUE
}

const ENGLISH: u32 = 0x409;

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadLocale() -> u32 {
    ENGLISH
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLCID() -> u32 {
    ENGLISH
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidLocale(locale: u32, _flags: u32) -> Bool {
    (locale == ENGLISH) as Bool
}

/// Los datos más pedidos de un idioma, en su versión estadounidense.
fn locale_text(kind: u32) -> Option<&'static str> {
    Some(match kind & 0xFFFF {
        0x01 => "0409",
        0x02 => "English (United States)",
        0x03 => "ENU",
        0x0B => "437",
        0x0C => ",",
        0x0E => ".",
        0x0F => ",",
        0x14 => "$",
        0x59 => "en",
        0x5A => "US",
        0x5C => "en-US",
        0x1001 => "English",
        0x1002 => "United States",
        0x1004 => "65001",
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoW(
    _locale: u32,
    kind: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    let Some(text) = locale_text(kind) else {
        return fail(error::INVALID_PARAMETER);
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    let count = unsafe { copy_text(&text, target, size.max(0) as u32) } as i32;
    if count > size && size > 0 {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    count.max(text.len() as i32 + 1)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoA(
    _locale: u32,
    kind: u32,
    target: *mut u8,
    size: i32,
) -> i32 {
    let Some(text) = locale_text(kind) else {
        return fail(error::INVALID_PARAMETER);
    };
    let count = unsafe { copy_text(text.as_bytes(), target, size.max(0) as u32) } as i32;
    if count > size && size > 0 {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    count.max(text.len() as i32 + 1)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserDefaultLocaleName(target: *mut u16, size: i32) -> i32 {
    unsafe { GetLocaleInfoW(0, 0x5C, target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesA(_callback: u64, _flags: u32) -> Bool {
    SetLastError(error::NOT_SUPPORTED);
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesW(_callback: u64, _flags: u32) -> Bool {
    SetLastError(error::NOT_SUPPORTED);
    FALSE
}

/// Lista de un solo idioma, acabada en un texto vacío. El tamaño entra y sale por
/// `size`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserPreferredUILanguages(
    flags: u32,
    count: *mut u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    const BY_NUMBER: u32 = 4;
    let kind = if flags & BY_NUMBER != 0 { 0x01 } else { 0x5C };
    let text = locale_text(kind).unwrap_or_default();
    let list: alloc::vec::Vec<u16> = text.encode_utf16().chain([0]).collect();
    let needed = list.len() as u32 + 1;
    unsafe {
        *count = 1;
        let room = size.replace(needed);
        if target.is_null() && room == 0 {
            return TRUE;
        }
        if target.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        copy_text(&list, target, room);
    }
    TRUE
}

macro_rules! same_languages {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            flags: u32,
            count: *mut u32,
            target: *mut u16,
            size: *mut u32,
        ) -> Bool {
            unsafe { GetUserPreferredUILanguages(flags, count, target, size) }
        }
    )* };
}

same_languages! {
    GetThreadPreferredUILanguages GetSystemPreferredUILanguages GetProcessPreferredUILanguages
}
