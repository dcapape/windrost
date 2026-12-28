//! Text conversion and character functions.

use crate::native::GetModuleHandleW;
use alloc::string::String;
use alloc::vec::Vec;

/// Text ending in a null, without the null. Empty if there is none.
pub unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    let mut length = 0;
    unsafe {
        while *text.add(length) != 0 {
            length += 1;
        }
        core::slice::from_raw_parts(text, length)
    }
}

/// Text of a function ending in `A`, which is interpreted as UTF-8, with its null.
pub unsafe fn wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    let text = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    let mut units: Vec<u16> = String::from_utf8_lossy(text.to_bytes())
        .encode_utf16()
        .collect();
    units.push(0);
    units
}

/// Copies as much of a text as fits, with its null. Returns how many units, without it.
pub unsafe fn give(text: &[u16], target: *mut u16, capacity: i32) -> i32 {
    if capacity <= 0 || target.is_null() {
        return 0;
    }
    let count = text.len().min(capacity as usize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), target, count);
        *target.add(count) = 0;
    }
    count as i32
}

pub unsafe fn give_narrow(text: &[u16], target: *mut u8, capacity: i32) -> i32 {
    if capacity <= 0 || target.is_null() {
        return 0;
    }
    let text = String::from_utf16_lossy(text);
    let mut count = text.len().min(capacity as usize - 1);
    while !text.is_char_boundary(count) {
        count -= 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), target, count);
        *target.add(count) = 0;
    }
    count as i32
}

/// A name that can also be a small number.
pub const fn is_number(name: u64) -> bool {
    name >> 16 == 0
}

pub fn lower(text: &[u16]) -> Vec<u16> {
    let characters = char::decode_utf16(text.iter().copied());
    let mut lowered = Vec::with_capacity(text.len());
    for c in characters {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        for c in c.to_lowercase() {
            lowered.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
    }
    lowered
}

/// Changes letters one by one; those that take up more when changed stay the same.
fn change(unit: u16, upper: bool) -> u16 {
    let Some(c) = char::from_u32(unit as u32) else {
        return unit;
    };
    let mut changed = [None; 2];
    if upper {
        changed
            .iter_mut()
            .zip(c.to_uppercase())
            .for_each(|(t, c)| *t = Some(c));
    } else {
        changed
            .iter_mut()
            .zip(c.to_lowercase())
            .for_each(|(t, c)| *t = Some(c));
    }
    match changed {
        [Some(c), None] if (c as u32) < 0x1_0000 => c as u16,
        _ => unit,
    }
}

unsafe fn change_text(text: *mut u16, upper: bool) -> *mut u16 {
    if is_number(text as u64) {
        return change(text as u16, upper) as *mut u16;
    }
    let mut at = text;
    unsafe {
        while *at != 0 {
            *at = change(*at, upper);
            at = at.add(1);
        }
    }
    text
}

unsafe fn change_buffer(text: *mut u16, count: u32, upper: bool) -> u32 {
    for index in 0..count as usize {
        unsafe { *text.add(index) = change(*text.add(index), upper) };
    }
    count
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharUpperW(text: *mut u16) -> *mut u16 {
    unsafe { change_text(text, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharLowerW(text: *mut u16) -> *mut u16 {
    unsafe { change_text(text, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharUpperBuffW(text: *mut u16, count: u32) -> u32 {
    unsafe { change_buffer(text, count, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharLowerBuffW(text: *mut u16, count: u32) -> u32 {
    unsafe { change_buffer(text, count, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharNextW(text: *const u16) -> *const u16 {
    unsafe { if *text == 0 { text } else { text.add(1) } }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharPrevW(start: *const u16, at: *const u16) -> *const u16 {
    if at > start {
        unsafe { at.sub(1) }
    } else {
        start
    }
}

fn character(unit: u16) -> char {
    char::from_u32(unit as u32).unwrap_or('\0')
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharAlphaW(unit: u16) -> i32 {
    character(unit).is_alphabetic() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharAlphaNumericW(unit: u16) -> i32 {
    character(unit).is_alphanumeric() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharUpperW(unit: u16) -> i32 {
    character(unit).is_uppercase() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharLowerW(unit: u16) -> i32 {
    character(unit).is_lowercase() as i32
}

/// Looks up a text in the resources of a program: they go in groups of sixteen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringW(
    module: u64,
    number: u32,
    target: *mut u16,
    capacity: i32,
) -> i32 {
    const STRINGS: u64 = 6;
    let module = match module {
        0 => unsafe { GetModuleHandleW(core::ptr::null()) },
        module => module,
    };
    let group = unsafe { crate::icon::resource(module, STRINGS, (number as u64 >> 4) + 1) };
    let Some(mut group) = group else {
        return 0;
    };
    for index in 0.. {
        let Some((length, rest)) = group.split_first_chunk() else {
            break;
        };
        let length = u16::from_le_bytes(*length) as usize;
        let Some((text, rest)) = rest.split_at_checked(length * 2) else {
            break;
        };
        if index == number & 0xF {
            if capacity == 0 {
                // Requests the address of the text instead of a copy.
                unsafe { target.cast::<*const u8>().write_unaligned(text.as_ptr()) };
                return length as i32;
            }
            let pairs = text.as_chunks().0.iter();
            let units: Vec<u16> = pairs.map(|&pair| u16::from_le_bytes(pair)).collect();
            return unsafe { give(&units, target, capacity) };
        }
        group = rest;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringA(
    module: u64,
    number: u32,
    target: *mut u8,
    capacity: i32,
) -> i32 {
    let mut units = [0; 1024];
    let count = unsafe { LoadStringW(module, number, units.as_mut_ptr(), 1024) };
    unsafe { give_narrow(&units[..count as usize], target, capacity) }
}
