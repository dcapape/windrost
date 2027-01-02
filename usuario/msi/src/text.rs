//! The texts that programs give and ask for, with the letters of each kind of function.

use crate::error;
use std::ptr::{null, null_mut};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        other: *const u8,
        used: *mut i32,
    ) -> i32;
}

pub trait Letter: Copy + Default + PartialEq + 'static {
    fn read(letters: &[Self]) -> String;
    fn write(text: &str) -> Vec<Self>;
}

impl Letter for u16 {
    fn read(letters: &[Self]) -> String {
        String::from_utf16_lossy(letters)
    }

    fn write(text: &str) -> Vec<Self> {
        text.encode_utf16().collect()
    }
}

/// That of the code page of the system.
impl Letter for u8 {
    fn read(letters: &[Self]) -> String {
        if letters.is_ascii() {
            return String::from_utf8_lossy(letters).into_owned();
        }
        let (source, size) = (letters.as_ptr(), letters.len() as i32);
        // SAFETY: the sizes are those of the texts.
        unsafe {
            let room = MultiByteToWideChar(0, 0, source, size, null_mut(), 0);
            let mut wide = vec![0; room.max(0) as usize];
            MultiByteToWideChar(0, 0, source, size, wide.as_mut_ptr(), room);
            String::from_utf16_lossy(&wide)
        }
    }

    fn write(text: &str) -> Vec<Self> {
        if text.is_ascii() {
            return text.into();
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let (source, size) = (wide.as_ptr(), wide.len() as i32);
        // SAFETY: the sizes are those of the texts.
        unsafe {
            let none = null_mut();
            let room = WideCharToMultiByte(0, 0, source, size, none, 0, null(), null_mut());
            let mut bytes = vec![0; room.max(0) as usize];
            let target = bytes.as_mut_ptr();
            WideCharToMultiByte(0, 0, source, size, target, room, null(), null_mut());
            bytes
        }
    }
}

/// `None` if there is none. It has to end in a null.
pub unsafe fn given<L: Letter>(text: *const L) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let size = (0..)
            .take_while(|&at| *text.add(at) != L::default())
            .count();
        Some(L::read(std::slice::from_raw_parts(text, size)))
    }
}

/// Empty if there is none.
pub unsafe fn or_empty<L: Letter>(text: *const L) -> String {
    // SAFETY: the same as in `given`.
    unsafe { given(text) }.unwrap_or_default()
}

/// Copies a text with its null. `size` has the room, and comes out with the length without it.
pub unsafe fn give<L: Letter>(text: &str, target: *mut L, size: *mut u32) -> u32 {
    if size.is_null() {
        return match target.is_null() {
            true => error::SUCCESS,
            false => error::INVALID_PARAMETER,
        };
    }
    let text = L::write(text);
    // SAFETY: the caller guarantees that there is room for as much as it says.
    unsafe {
        let room = size.replace(text.len() as u32) as usize;
        if target.is_null() {
            return error::SUCCESS;
        }
        let fits = text.len().min(room.saturating_sub(1));
        if room > 0 {
            target.copy_from_nonoverlapping(text.as_ptr(), fits);
            target.add(fits).write(L::default());
        }
        match fits < text.len() || room == 0 {
            true => error::MORE_DATA,
            false => error::SUCCESS,
        }
    }
}

/// Copies one into a place whose size is known, such as that of a code, if there is one.
pub unsafe fn give_known<L: Letter>(text: &str, target: *mut L, room: u32) {
    if !target.is_null() {
        // SAFETY: the caller guarantees that room.
        unsafe { give(text, target, &mut { room }) };
    }
}

/// The room of a code, with its null.
pub const CODE: u32 = 39;

/// Writes a number if someone wants it.
pub unsafe fn put<T>(target: *mut T, value: T) {
    if !target.is_null() {
        // SAFETY: the caller guarantees that it is valid.
        unsafe { target.write(value) };
    }
}
