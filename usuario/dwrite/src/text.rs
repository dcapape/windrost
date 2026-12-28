//! Textos UTF-16 que dan y piden los programas.

use alloc::string::String;
use alloc::vec::Vec;
use core::{ptr, slice};

/// El texto sin su nulo. Un puntero nulo vale como uno vacío.
pub unsafe fn read(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: quien llama garantiza que acaba en nulo.
    let units = unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        slice::from_raw_parts(text, length)
    };
    String::from_utf16_lossy(units)
}

pub fn length(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// Lo copia con su nulo. Si no cabe, falla sin copiar nada.
pub unsafe fn give(text: &str, target: *mut u16, size: u32) -> i32 {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    if target.is_null() || units.len() > size as usize {
        return crate::NO_ROOM;
    }
    // SAFETY: se acaba de comprobar que cabe.
    unsafe { ptr::copy_nonoverlapping(units.as_ptr(), target, units.len()) };
    crate::S_OK
}

/// Los nombres de letras y de idiomas no distinguen mayúsculas.
pub fn same(a: &str, b: &str) -> bool {
    let small = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    a.eq_ignore_ascii_case(b) || !a.is_ascii() && small(a) == small(b)
}
