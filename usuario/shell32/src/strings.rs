//! Searching in texts, like `shlwapi`, and the parts of a path in the functions ending in `A`.

use crate::paths::{extension_start, name_start};
use crate::text::{same, units};
use alloc::vec::Vec;
use core::ffi::CStr;
use core::ptr::null;

/// Where the first one that matches starts. An empty text is not found anywhere.
fn find(text: &[u16], wanted: &[u16], is_same: impl Fn(&[u16], &[u16]) -> bool) -> Option<usize> {
    if wanted.is_empty() {
        return None;
    }
    let mut places = text.windows(wanted.len());
    places.position(|place| is_same(place, wanted))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrW(text: *const u16, wanted: *const u16) -> *const u16 {
    let found = unsafe { find(units(text), units(wanted), |a, b| a == b) };
    found.map_or(null(), |at| text.wrapping_add(at))
}

/// Case-insensitive.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrIW(text: *const u16, wanted: *const u16) -> *const u16 {
    let found = unsafe { find(units(text), units(wanted), same) };
    found.map_or(null(), |at| text.wrapping_add(at))
}

/// The last one that starts before `end`, or before the end of the text if it is null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRStrIW(
    text: *const u16,
    end: *const u16,
    wanted: *const u16,
) -> *const u16 {
    let (all, wanted) = unsafe { (units(text), units(wanted)) };
    if text.is_null() || wanted.is_empty() {
        return null();
    }
    let limit = match end.is_null() {
        true => all.len(),
        false => (end.addr().saturating_sub(text.addr()) / 2).min(all.len()),
    };
    let mut starts = (0..limit).rev();
    let found = starts.find(|&at| {
        let place = all.get(at..at + wanted.len());
        place.is_some_and(|place| same(place, wanted))
    });
    found.map_or(null(), |at| text.wrapping_add(at))
}

/// The separators are one byte long, so going byte by byte is enough.
unsafe fn inside(path: *const u8, start: fn(&[u16]) -> usize) -> *const u8 {
    if path.is_null() {
        return path;
    }
    let bytes = unsafe { CStr::from_ptr(path.cast()) }.to_bytes();
    let units: Vec<u16> = bytes.iter().map(|&byte| byte as u16).collect();
    path.wrapping_add(start(&units))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindFileNameA(path: *const u8) -> *const u8 {
    unsafe { inside(path, name_start) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathFindExtensionA(path: *const u8) -> *const u8 {
    unsafe { inside(path, extension_start) }
}
