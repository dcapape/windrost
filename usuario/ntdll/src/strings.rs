//! NT texts: with their size in front and no null at the end, in UTF-16 or in the encoding of the
//! functions ending in `A`, which in windrost is UTF-8.

use crate::path::{from_pointer, units};
use crate::{heap, path};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::cmp::Ordering;
use core::ffi::CStr;

pub const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);

/// `ANSI_STRING`.
#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *mut u8,
}

/// As Windows compares: each unit on its own, and without changing size.
pub fn upper(unit: u16) -> u16 {
    let mut upper = match char::from_u32(unit as u32) {
        Some(c) => c.to_uppercase(),
        None => return unit,
    };
    match (upper.next(), upper.next()) {
        (Some(c), None) => u16::try_from(c as u32).unwrap_or(unit),
        _ => unit,
    }
}

pub fn lower(unit: u16) -> u16 {
    let mut lower = match char::from_u32(unit as u32) {
        Some(c) => c.to_lowercase(),
        None => return unit,
    };
    match (lower.next(), lower.next()) {
        (Some(c), None) => u16::try_from(c as u32).unwrap_or(unit),
        _ => unit,
    }
}

pub fn compare(a: &[u16], b: &[u16], ignore_case: u8) -> Ordering {
    if ignore_case == 0 {
        return a.cmp(b);
    }
    let folded = |text: &[u16]| -> Vec<u16> { text.iter().map(|&unit| upper(unit)).collect() };
    folded(a).cmp(&folded(b))
}

unsafe fn text<'a>(string: *const UnicodeString) -> &'a [u16] {
    match unsafe { string.as_ref() } {
        Some(string) => units(string),
        None => &[],
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareUnicodeString(
    a: *const UnicodeString,
    b: *const UnicodeString,
    ignore_case: u8,
) -> i32 {
    unsafe { compare(text(a), text(b), ignore_case) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualUnicodeString(
    a: *const UnicodeString,
    b: *const UnicodeString,
    ignore_case: u8,
) -> u8 {
    unsafe { compare(text(a), text(b), ignore_case).is_eq() as u8 }
}

/// Whether the second starts with the first.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPrefixUnicodeString(
    prefix: *const UnicodeString,
    string: *const UnicodeString,
    ignore_case: u8,
) -> u8 {
    let (prefix, string) = unsafe { (text(prefix), text(string)) };
    let start = string.get(..prefix.len());
    start.is_some_and(|start| compare(prefix, start, ignore_case).is_eq()) as u8
}

/// Copies what fits, followed by a null if there is room.
unsafe fn put(target: *mut UnicodeString, at: usize, source: &[u16]) {
    unsafe {
        let target = &mut *target;
        let room = target.maximum_length as usize / 2;
        let count = source.len().min(room.saturating_sub(at));
        // It can be a piece of the same text.
        target.buffer.add(at).copy_from(source.as_ptr(), count);
        if at + count < room {
            *target.buffer.add(at + count) = 0;
        }
        target.length = (at + count) as u16 * 2;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyUnicodeString(
    target: *mut UnicodeString,
    source: *const UnicodeString,
) {
    unsafe { put(target, 0, text(source)) };
}

unsafe fn append(target: *mut UnicodeString, more: &[u16]) -> Status {
    unsafe {
        let length = (*target).length as usize / 2;
        if (length + more.len()) * 2 > (*target).maximum_length as usize {
            return BUFFER_TOO_SMALL;
        }
        put(target, length, more);
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAppendUnicodeStringToString(
    target: *mut UnicodeString,
    source: *const UnicodeString,
) -> Status {
    unsafe { append(target, text(source)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAppendUnicodeToString(
    target: *mut UnicodeString,
    source: *const u16,
) -> Status {
    unsafe { append(target, from_pointer(source)) }
}

/// A text in a new block, which is freed with `RtlFreeUnicodeString`.
fn allocate(text: &[u16]) -> Option<UnicodeString> {
    let size = (text.len() + 1) * 2;
    let maximum_length = u16::try_from(size).ok()?;
    // SAFETY: the block is of that size.
    unsafe {
        let block = heap::RtlAllocateHeap(0, 0, size).cast::<u16>();
        if block.is_null() {
            return None;
        }
        block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *block.add(text.len()) = 0;
        Some(UnicodeString {
            length: maximum_length - 2,
            maximum_length,
            buffer: block,
        })
    }
}

/// Leaves the text in `target`, or in a new block if requested.
pub unsafe fn give(target: *mut UnicodeString, text: &[u16], is_new: u8) -> Status {
    const OVERFLOW: Status = Status(0x8000_0005);
    unsafe {
        if is_new != 0 {
            return match allocate(text) {
                Some(string) => {
                    *target = string;
                    Status::SUCCESS
                }
                None => Status::NO_MEMORY,
            };
        }
        if text.len() * 2 > (*target).maximum_length as usize {
            return OVERFLOW;
        }
        put(target, 0, text);
    }
    Status::SUCCESS
}

pub const EMPTY: UnicodeString = UnicodeString {
    length: 0,
    maximum_length: 0,
    buffer: core::ptr::null_mut(),
};

/// The same, from a text that is already written.
pub unsafe fn copy(target: *mut UnicodeString, source: &UnicodeString, is_new: u8) -> Status {
    unsafe { give(target, units(source), is_new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUpcaseUnicodeString(
    target: *mut UnicodeString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    let text: Vec<u16> = unsafe { text(source) }
        .iter()
        .map(|&unit| upper(unit))
        .collect();
    unsafe { give(target, &text, is_new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDowncaseUnicodeString(
    target: *mut UnicodeString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    let text: Vec<u16> = unsafe { text(source) }
        .iter()
        .map(|&unit| lower(unit))
        .collect();
    unsafe { give(target, &text, is_new) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlUpcaseUnicodeChar(unit: u16) -> u16 {
    upper(unit)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDowncaseUnicodeChar(unit: u16) -> u16 {
    lower(unit)
}

/// What is requested with `flags`: that it ends in a null (1) and, in addition, that an empty text
/// also has its block (2).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDuplicateUnicodeString(
    flags: u32,
    source: *const UnicodeString,
    target: *mut UnicodeString,
) -> Status {
    const ALWAYS_ALLOCATE: u32 = 2;
    let text = unsafe { text(source) };
    if text.is_empty() && flags & ALWAYS_ALLOCATE == 0 {
        unsafe { *target = EMPTY };
        return Status::SUCCESS;
    }
    unsafe { give(target, text, 1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUnicodeString(
    target: *mut UnicodeString,
    source: *const u16,
) -> u8 {
    unsafe { give(target, from_pointer(source), 1).is_success() as u8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUnicodeStringFromAsciiz(
    target: *mut UnicodeString,
    source: *const i8,
) -> u8 {
    let text = unsafe { CStr::from_ptr(source) }.to_string_lossy();
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { give(target, &text, 1).is_success() as u8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitUnicodeStringEx(
    target: *mut UnicodeString,
    text: *const u16,
) -> Status {
    const NAME_TOO_LONG: Status = Status(0xC000_0106);
    if unsafe { from_pointer(text) }.len() > 0x7FFE {
        return NAME_TOO_LONG;
    }
    unsafe { crate::rtl::RtlInitUnicodeString(target, text) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitAnsiString(target: *mut AnsiString, text: *const u8) {
    let length = match text.is_null() {
        true => 0,
        false => unsafe { CStr::from_ptr(text.cast()) }
            .to_bytes()
            .len()
            .min(0xFFFE) as u16,
    };
    unsafe {
        *target = AnsiString {
            length,
            maximum_length: length + !text.is_null() as u16,
            buffer: text.cast_mut(),
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeAnsiString(string: *mut AnsiString) {
    unsafe {
        heap::RtlFreeHeap(0, 0, (*string).buffer.cast());
        RtlInitAnsiString(string, core::ptr::null());
    }
}

pub unsafe fn bytes<'a>(string: *const AnsiString) -> &'a [u8] {
    unsafe {
        let string = &*string;
        match string.length {
            0 => &[],
            length => core::slice::from_raw_parts(string.buffer, length as usize),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAnsiStringToUnicodeString(
    target: *mut UnicodeString,
    source: *const AnsiString,
    is_new: u8,
) -> Status {
    let text = String::from_utf8_lossy(unsafe { bytes(source) });
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { give(target, &text, is_new) }
}

/// What it will take, with the null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToAnsiSize(source: *const UnicodeString) -> u32 {
    String::from_utf16_lossy(unsafe { text(source) }).len() as u32 + 1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToAnsiString(
    target: *mut AnsiString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    let text = String::from_utf16_lossy(unsafe { text(source) });
    let Ok(size) = u16::try_from(text.len() + 1) else {
        return Status(0xC000_00F0); // STATUS_INVALID_PARAMETER_2
    };
    unsafe {
        if is_new != 0 {
            let block = heap::RtlAllocateHeap(0, 0, size as usize);
            if block.is_null() {
                return Status::NO_MEMORY;
            }
            (*target).buffer = block;
            (*target).maximum_length = size;
        } else if (*target).maximum_length < size {
            return Status(0x8000_0005);
        }
        let buffer = (*target).buffer;
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *buffer.add(text.len()) = 0;
        (*target).length = size - 1;
    }
    Status::SUCCESS
}

/// The sizes are in bytes, and the result has no null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUTF8ToUnicodeN(
    target: *mut u16,
    size: u32,
    written: *mut u32,
    source: *const u8,
    length: u32,
) -> Status {
    const SOME_NOT_MAPPED: Status = Status(0x0000_0107);
    if source.is_null() || (target.is_null() && written.is_null()) {
        return Status::INVALID_PARAMETER;
    }
    let source = unsafe { core::slice::from_raw_parts(source, length as usize) };
    let is_valid = str::from_utf8(source).is_ok();
    let text: Vec<u16> = String::from_utf8_lossy(source).encode_utf16().collect();
    let count = match target.is_null() {
        true => text.len(),
        false => text.len().min(size as usize / 2),
    };
    unsafe {
        if !target.is_null() {
            target.copy_from_nonoverlapping(text.as_ptr(), count);
        }
        if !written.is_null() {
            *written = count as u32 * 2;
        }
    }
    match count < text.len() {
        true => BUFFER_TOO_SMALL,
        false if !is_valid => SOME_NOT_MAPPED,
        false => Status::SUCCESS,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeToUTF8N(
    target: *mut u8,
    size: u32,
    written: *mut u32,
    source: *const u16,
    length: u32,
) -> Status {
    if source.is_null() || (target.is_null() && written.is_null()) {
        return Status::INVALID_PARAMETER;
    }
    let source = unsafe { core::slice::from_raw_parts(source, length as usize / 2) };
    let text = String::from_utf16_lossy(source);
    let count = match target.is_null() {
        true => text.len(),
        false => text.floor_char_boundary(size as usize),
    };
    unsafe {
        if !target.is_null() {
            target.copy_from_nonoverlapping(text.as_ptr(), count);
        }
        if !written.is_null() {
            *written = count as u32;
        }
    }
    if count < text.len() {
        BUFFER_TOO_SMALL
    } else {
        Status::SUCCESS
    }
}

/// In the given base: 2, 8, 10 or 16. Zero is base 10.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIntegerToUnicodeString(
    value: u32,
    base: u32,
    target: *mut UnicodeString,
) -> Status {
    let text = match base {
        0 | 10 => alloc::format!("{value}"),
        2 => alloc::format!("{value:b}"),
        8 => alloc::format!("{value:o}"),
        16 => alloc::format!("{value:X}"),
        _ => return Status::INVALID_PARAMETER,
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { give(target, &text, 0) }
}

/// Compares a name with a pattern with `*` and `?`. The pattern is already in uppercase.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsNameInExpression(
    pattern: *const UnicodeString,
    name: *const UnicodeString,
    ignore_case: u8,
    _table: *const u16,
) -> u8 {
    let (pattern, name) = unsafe { (text(pattern), text(name)) };
    let fold = |unit: u16| if ignore_case != 0 { upper(unit) } else { unit };
    // The last asterisk seen and how far it has been extended: on failure, it is given one more.
    let (mut p, mut n, mut star) = (0, 0, None);
    while n < name.len() {
        match pattern.get(p) {
            Some(0x2A) => {
                star = Some((p, n));
                p += 1;
            }
            Some(&unit) if unit == b'?' as u16 || unit == fold(name[n]) => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, taken)) => {
                    star = Some((at, taken + 1));
                    p = at + 1;
                    n = taken + 1;
                }
                None => return 0,
            },
        }
    }
    pattern[p..].iter().all(|&unit| unit == b'*' as u16) as u8
}

/// Reads a number. With `base` at zero, the first two characters give it: `0x`, `0o` or `0b`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToInteger(
    text: *const UnicodeString,
    base: u32,
    value: *mut u32,
) -> Status {
    let text = unsafe { core::slice::from_raw_parts((*text).buffer, (*text).length as usize / 2) };
    let start = text.iter().position(|&c| c > 0x20);
    let mut rest = &text[start.unwrap_or(text.len())..];
    let is_negative = rest.first() == Some(&0x2D);
    if is_negative || rest.first() == Some(&0x2B) {
        rest = &rest[1..];
    }
    let mut base = base;
    if base == 0 {
        base = match rest {
            [0x30, 0x78, ..] => 16,
            [0x30, 0x6F, ..] => 8,
            [0x30, 0x62, ..] => 2,
            _ => 10,
        };
        if base != 10 {
            rest = &rest[2..];
        }
    }
    if !matches!(base, 2 | 8 | 10 | 16) {
        return Status::INVALID_PARAMETER;
    }
    let digits = rest
        .iter()
        .map_while(|&c| char::from_u32(c as u32)?.to_digit(base));
    let found = digits.fold(0u32, |all, digit| {
        all.wrapping_mul(base).wrapping_add(digit)
    });
    unsafe {
        *value = if is_negative {
            found.wrapping_neg()
        } else {
            found
        }
    };
    Status::SUCCESS
}
