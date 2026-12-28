//! Null-terminated UTF-16 texts.

use alloc::vec::Vec;
use core::cmp::Ordering;
use core::{ptr, slice};

pub const BACKSLASH: u16 = b'\\' as u16;
pub const SLASH: u16 = b'/' as u16;
pub const COLON: u16 = b':' as u16;
pub const DOT: u16 = b'.' as u16;
/// Including the null, what fits in the paths of the old functions.
pub const MAX_PATH: usize = 260;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CompareStringOrdinal(
        a: *const u16,
        a_length: i32,
        b: *const u16,
        b_length: i32,
        ignore_case: i32,
    ) -> i32;
    fn lstrlenW(text: *const u16) -> i32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
}

/// Frees what an Explorer function has returned.
pub unsafe fn free(block: *mut u8) {
    unsafe { CoTaskMemFree(block) };
}

/// The text without its null. A null pointer counts as an empty one.
pub unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, lstrlenW(text) as usize) }
}

/// Copies it with its null. It has to fit.
pub unsafe fn put(target: *mut u16, text: &[u16]) {
    unsafe {
        target.copy_from(text.as_ptr(), text.len());
        *target.add(text.len()) = 0;
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn terminated(text: &[u16]) -> Vec<u16> {
    [text, &[0]].concat()
}

/// Which one goes first, ignoring case.
pub fn order(a: &[u16], b: &[u16]) -> Ordering {
    const EQUAL: i32 = 2;
    let (a_length, b_length) = (a.len() as i32, b.len() as i32);
    // SAFETY: the size of each one is given.
    let order = unsafe { CompareStringOrdinal(a.as_ptr(), a_length, b.as_ptr(), b_length, 1) };
    order.cmp(&EQUAL)
}

pub fn same(a: &[u16], b: &[u16]) -> bool {
    order(a, b) == Ordering::Equal
}

pub fn starts_with(text: &[u16], start: &str) -> bool {
    let start = wide(start);
    text.get(..start.len())
        .is_some_and(|part| same(part, &start))
}

pub fn is_letter(c: u16) -> bool {
    u8::try_from(c).is_ok_and(|c| c.is_ascii_alphabetic())
}

/// Copy for the program, which frees it with `CoTaskMemFree`. Null if there is no memory.
pub fn allocated(text: &[u16]) -> *mut u16 {
    // SAFETY: exactly what is going to be copied is allocated.
    unsafe {
        let block: *mut u16 = CoTaskMemAlloc((text.len() + 1) * 2).cast();
        if block.is_null() {
            return ptr::null_mut();
        }
        put(block, text);
        block
    }
}
