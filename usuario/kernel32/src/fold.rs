//! `FoldStringW`: escribe un texto con caracteres más corrientes.

use crate::text::wide;
use crate::{error, fail};
use alloc::vec::Vec;
use core::slice;
use unicode_normalization::UnicodeNormalization;

/// Caracteres de compatibilidad por los corrientes.
const COMPATIBLE: u32 = 0x10;
/// Letra y acento, juntos.
const JOINED: u32 = 0x20;
/// Letra y acento, separados.
const SPLIT: u32 = 0x40;
const DIGITS: u32 = 0x80;
const LIGATURES: u32 = 0x2000;
const ALL: u32 = COMPATIBLE | JOINED | SPLIT | DIGITS | LIGATURES;

/// El cero de cada escritura que tiene sus propias cifras. Las otras nueve van detrás.
const ZEROS: [u32; 29] = [
    0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66,
    0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620,
];

fn digit(c: char) -> char {
    let code = c as u32;
    if let Some(zero) = ZEROS
        .iter()
        .find(|&&zero| (zero..zero + 10).contains(&code))
    {
        return (b'0' + (code - zero) as u8) as char;
    }
    // Las que son otra forma de escribir una sola: de ancho completo, voladas o en círculo.
    let mut plain = [c].into_iter().nfkc();
    match (plain.next(), plain.next()) {
        (Some(plain), None) if plain.is_ascii_digit() => plain,
        _ => c,
    }
}

fn split_ligature(c: char, result: &mut Vec<char>) {
    let letters = match c {
        'Æ' => "AE",
        'æ' => "ae",
        'Œ' => "OE",
        'œ' => "oe",
        'ß' => "ss",
        'Ĳ' | 'ĳ' | 'Ǆ'..='ǌ' | 'Ǳ'..='ǳ' | 'ﬀ'..='ﬆ' => {
            return result.extend([c].into_iter().nfkc());
        }
        _ => return result.push(c),
    };
    result.extend(letters.chars());
}

/// Con tamaño cero, dice cuánto ocupará.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FoldStringW(
    flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    if source.is_null()
        || length == 0
        || size < 0
        || size > 0 && (target.is_null() || source == target)
    {
        return fail(error::INVALID_PARAMETER);
    }
    if flags & ALL == 0 || flags & !ALL != 0 || flags & JOINED != 0 && flags & SPLIT != 0 {
        return fail(error::INVALID_FLAGS);
    }
    let units = match length {
        // Con su nulo.
        ..0 => unsafe { slice::from_raw_parts(source, wide(source).len() + 1) },
        _ => unsafe { slice::from_raw_parts(source, length as usize) },
    };
    let mut text: Vec<char> = char::decode_utf16(units.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    if flags & COMPATIBLE != 0 {
        text = text.into_iter().nfkc().collect();
    }
    if flags & DIGITS != 0 {
        text.iter_mut().for_each(|c| *c = digit(*c));
    }
    if flags & LIGATURES != 0 {
        let mut result = Vec::with_capacity(text.len());
        text.iter().for_each(|&c| split_ligature(c, &mut result));
        text = result;
    }
    if flags & JOINED != 0 {
        text = text.into_iter().nfc().collect();
    } else if flags & SPLIT != 0 {
        text = text.into_iter().nfd().collect();
    }
    let mut result = Vec::with_capacity(text.len());
    for c in text {
        result.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    if size > 0 {
        if result.len() > size as usize {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        // SAFETY: caben, y el sitio lo garantiza quien llama.
        unsafe { target.copy_from(result.as_ptr(), result.len()) };
    }
    result.len() as i32
}
