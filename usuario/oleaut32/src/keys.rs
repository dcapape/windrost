//! The names of the properties (`System.Size`) and their keys. `known.txt` has each set with its
//! numbers: they are those of `propkey.h`, without the ones for devices and sensors.

use crate::conversions::read_class;
use crate::properties::{
    ELEMENT_NOT_FOUND, Key, TOO_SHORT, class_text, status, whole_text, wide_block,
};
use crate::{E_INVALIDARG, S_OK, text};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const KNOWN: &str = include_str!("known.txt");
const PREFIX: &str = "System.";

impl Key {
    pub fn new(set: [u8; 16], number: u32) -> Self {
        // SAFETY: they are the same sixteen bytes.
        let set = unsafe { core::mem::transmute::<[u8; 16], [u32; 4]>(set) };
        Self { set, number }
    }

    fn set_text(self) -> Vec<u16> {
        // SAFETY: igual.
        class_text(&unsafe { core::mem::transmute::<[u32; 4], [u8; 16]>(self.set) })
    }
}

/// Goes through the names: the set, the number and the name without `System.`.
fn known() -> impl Iterator<Item = (&'static str, u32, &'static str)> {
    let mut set = "";
    KNOWN.lines().filter_map(move |line| {
        if line.starts_with('{') {
            set = line;
            return None;
        }
        let (number, name) = line.split_once(' ')?;
        Some((set, number.parse().ok()?, name))
    })
}

pub fn name_of(key: Key) -> Option<String> {
    let set = String::from_utf16(&key.set_text()).ok()?;
    let found = known().find(|&(own, number, _)| number == key.number && own == set)?;
    Some(String::from(PREFIX) + found.2)
}

pub fn key_of(name: &str) -> Option<Key> {
    let start = name.get(..PREFIX.len())?;
    let rest = &name[PREFIX.len()..];
    if !start.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let (set, number, _) = known().find(|(_, _, own)| own.eq_ignore_ascii_case(rest))?;
    let set: Vec<u16> = set.encode_utf16().collect();
    Some(Key::new(read_class(&set)?, number))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetPropertyKeyFromName(name: *const u16, target: *mut Key) -> i32 {
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe {
        match key_of(&String::from_utf16_lossy(text(name))) {
            Some(key) => {
                target.write_unaligned(key);
                S_OK
            }
            None => ELEMENT_NOT_FOUND,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetNameFromPropertyKey(
    key: *const Key,
    target: *mut *mut u8,
) -> i32 {
    unsafe {
        *target = ptr::null_mut();
        let Some(name) = name_of(key.read_unaligned()) else {
            return ELEMENT_NOT_FOUND;
        };
        let name: Vec<u16> = name.encode_utf16().collect();
        let name = wide_block(&name);
        *target = name.unwrap_or(ptr::null_mut());
        status(name.map(drop))
    }
}

pub fn key_text(key: Key) -> Vec<u16> {
    let number = alloc::format!(" {}", key.number);
    [key.set_text(), number.encode_utf16().collect()].concat()
}

/// `{B725F130-47EF-101A-A5F1-02608C9EEBAC} 12`, with or without a comma.
pub fn read_key(text: &[u16]) -> Option<Key> {
    let end = text.iter().position(|&c| c == b'}' as u16)? + 1;
    let number = String::from_utf16(&text[end..]).ok()?;
    let number = number.trim_start_matches([' ', ',']).trim_end();
    Some(Key::new(read_class(&text[..end])?, number.parse().ok()?))
}

/// There has to be room for the longest one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSStringFromPropertyKey(
    key: *const Key,
    target: *mut u16,
    size: u32,
) -> i32 {
    unsafe {
        let text = key_text(key.read_unaligned());
        if text.len() >= size as usize {
            return TOO_SHORT;
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        target.add(text.len()).write(0);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyKeyFromString(name: *const u16, target: *mut Key) -> i32 {
    unsafe {
        match read_key(text(name)) {
            Some(key) => {
                target.write_unaligned(key);
                S_OK
            }
            None => E_INVALIDARG,
        }
    }
}

// --- Showing a value ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSFormatForDisplayAlloc(
    _key: *const Key,
    value: *const u8,
    _flags: u32,
    target: *mut *mut u8,
) -> i32 {
    unsafe {
        let text = whole_text(value, 0).and_then(|text| wide_block(&text));
        *target = text.unwrap_or(ptr::null_mut());
        status(text.map(drop))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSFormatForDisplay(
    _key: *const Key,
    value: *const u8,
    _flags: u32,
    target: *mut u16,
    size: u32,
) -> i32 {
    unsafe { crate::properties::PropVariantToString(value, target, size) }
}
