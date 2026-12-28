//! Letters of one-byte texts, which here are UTF-8: a letter can take up several.

use crate::Bool;
use crate::text::is_number;

/// How many bytes the letter that starts there takes up, without going past the null.
unsafe fn length(text: *const u8) -> usize {
    // SAFETY: the text ends in a null.
    unsafe {
        if *text == 0 {
            return 0;
        }
        let is_rest = |at: &usize| *text.add(*at) & 0xC0 == 0x80;
        1 + (1..4).take_while(is_rest).count()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharNextA(text: *const u8) -> *const u8 {
    unsafe { text.add(length(text)) }
}

/// The other code pages have one byte per letter.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharNextExA(page: u16, text: *const u8, _: u32) -> *const u8 {
    const SYSTEM: u16 = 0;
    const UTF_8: u16 = 65001;
    unsafe {
        match page {
            SYSTEM | UTF_8 => CharNextA(text),
            _ => text.add((*text != 0) as usize),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharPrevA(start: *const u8, at: *const u8) -> *const u8 {
    let mut at = at;
    // SAFETY: both are from the same text, and it does not go before the start.
    unsafe {
        while at > start {
            at = at.sub(1);
            if *at & 0xC0 != 0x80 {
                break;
            }
        }
    }
    at
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharPrevExA(
    page: u16,
    start: *const u8,
    at: *const u8,
    _: u32,
) -> *const u8 {
    match page {
        0 | 65001 => unsafe { CharPrevA(start, at) },
        _ if at > start => unsafe { at.sub(1) },
        _ => start,
    }
}

/// Changes the letters in place. Those that take up a different size when changed stay the same.
fn change(text: &mut [u8], upper: bool) {
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let size = match rest[0] {
            0xF0.. => 4,
            0xE0.. => 3,
            0xC0.. => 2,
            _ => 1,
        };
        let size = size.min(rest.len());
        let letter = core::str::from_utf8(&rest[..size])
            .ok()
            .and_then(|text| text.chars().next());
        if let Some(letter) = letter {
            let mut both = [None; 2];
            let all: &mut dyn Iterator<Item = char> = match upper {
                true => &mut letter.to_uppercase(),
                false => &mut letter.to_lowercase(),
            };
            both.iter_mut()
                .zip(all)
                .for_each(|(slot, c)| *slot = Some(c));
            if let [Some(changed), None] = both
                && changed.len_utf8() == size
            {
                changed.encode_utf8(&mut text[at..at + size]);
            }
        }
        at += size;
    }
}

unsafe fn change_text(text: *mut u8, upper: bool) -> *mut u8 {
    if is_number(text as u64) {
        let mut letter = [text as u8];
        change(&mut letter, upper);
        return letter[0] as usize as *mut u8;
    }
    // SAFETY: it ends in a null.
    unsafe {
        let length = core::ffi::CStr::from_ptr(text.cast()).count_bytes();
        change(core::slice::from_raw_parts_mut(text, length), upper);
    }
    text
}

unsafe fn change_buffer(text: *mut u8, count: u32, upper: bool) -> u32 {
    // SAFETY: the caller guarantees it.
    change(
        unsafe { core::slice::from_raw_parts_mut(text, count as usize) },
        upper,
    );
    count
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharUpperA(text: *mut u8) -> *mut u8 {
    unsafe { change_text(text, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharLowerA(text: *mut u8) -> *mut u8 {
    unsafe { change_text(text, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharUpperBuffA(text: *mut u8, count: u32) -> u32 {
    unsafe { change_buffer(text, count, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharLowerBuffA(text: *mut u8, count: u32) -> u32 {
    unsafe { change_buffer(text, count, false) }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharAlphaA(letter: u8) -> Bool {
    letter.is_ascii_alphabetic() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharAlphaNumericA(letter: u8) -> Bool {
    letter.is_ascii_alphanumeric() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharUpperA(letter: u8) -> Bool {
    letter.is_ascii_uppercase() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsCharLowerA(letter: u8) -> Bool {
    letter.is_ascii_lowercase() as Bool
}
