//! The classes whose own messages have texts of one byte: `RichEdit20A` and `RICHEDIT`. Those of all text
//! boxes arrive converted by `user32.dll`.

use crate::base::{dispatch, read_text};
use crate::messages::{Search, TextRange, em};
use crate::rich::Rich;
use alloc::string::String;
use alloc::vec::Vec;

/// Copies a text with its null, and returns how many bytes.
unsafe fn give(text: &[u16], target: u64) -> u64 {
    let length = text.iter().position(|&unit| unit == 0);
    let text = String::from_utf16_lossy(&text[..length.unwrap_or(text.len())]);
    let target = target as *mut u8;
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *target.add(text.len()) = 0;
    }
    text.len() as u64
}

pub unsafe fn message(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const GET_TEXT_LENGTH: u32 = 0xE;
    let go = |message, wparam, lparam| unsafe { dispatch::<Rich>(window, message, wparam, lparam) };
    // Everything fits in as much as the whole text takes up.
    let room = || -> Vec<u16> { alloc::vec![0; go(GET_TEXT_LENGTH, 0, 0) as usize + 2] };
    unsafe {
        match message {
            em::GET_SEL_TEXT if lparam != 0 => {
                let mut text = room();
                go(message, wparam, text.as_mut_ptr() as u64);
                give(&text, lparam)
            }
            em::GET_TEXT_RANGE if lparam != 0 => {
                let asked = &*(lparam as *const TextRange);
                let target = asked.text;
                if target == 0 {
                    return 0;
                }
                let mut text = room();
                let own = TextRange {
                    range: asked.range,
                    text: text.as_mut_ptr() as u64,
                };
                go(message, wparam, &raw const own as u64);
                give(&text, target)
            }
            em::FIND_TEXT if lparam != 0 => {
                // It has the same as a range.
                let asked = &*(lparam as *const TextRange);
                let mut text = read_text(asked.text, true);
                text.push(0);
                let own = TextRange {
                    range: asked.range,
                    text: text.as_ptr() as u64,
                };
                go(message, wparam, &raw const own as u64)
            }
            em::FIND_TEXT_EX if lparam != 0 => {
                let asked = &mut *(lparam as *mut Search);
                let mut text = read_text(asked.text, true);
                text.push(0);
                let given = asked.text;
                asked.text = text.as_ptr() as u64;
                let result = go(message, wparam, lparam);
                asked.text = given;
                result
            }
            _ => go(message, wparam, lparam),
        }
    }
}
