//! Datos escritos como texto: base 64, sola o entre las líneas `-----BEGIN` y `-----END`.

use crate::{Bool, Result, ansi, error, finish};
use alloc::vec::Vec;
use core::slice;

const WITH_HEADER: u32 = 0;
const PLAIN: u32 = 1;
const EITHER: u32 = 6;

/// Admite espacios y saltos de línea en cualquier parte.
fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let (mut bits, mut count, mut padding) = (0u32, 0, 0);
    for &c in text.iter().filter(|c| !c.is_ascii_whitespace()) {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        bits = bits << 6 | value as u32;
        count += 1;
        if count % 4 == 0 {
            data.extend_from_slice(&bits.to_be_bytes()[1..]);
        }
    }
    match (count % 4, padding) {
        (0, 0) => {}
        (2, 2) => data.push((bits >> 4) as u8),
        (3, 1) => data.extend_from_slice(&(bits >> 2).to_be_bytes()[2..]),
        _ => return None,
    }
    (!data.is_empty()).then_some(data)
}

fn find(text: &[u8], pattern: &[u8]) -> Option<usize> {
    text.windows(pattern.len()).position(|part| part == pattern)
}

/// Lo que hay entre las dos líneas, y dónde empieza la primera.
fn decode_with_header(text: &[u8]) -> Option<(Vec<u8>, usize)> {
    let start = find(text, b"-----BEGIN ")?;
    let body = &text[start + 11..];
    let body = &body[find(body, b"-----")? + 5..];
    let body = &body[..find(body, b"-----END ")?];
    Some((decode(body)?, start))
}

/// Con las dos líneas o sin ellas.
pub fn decode_any(text: &[u8]) -> Option<Vec<u8>> {
    decode_with_header(text)
        .map(|(data, _)| data)
        .or_else(|| decode(text))
}

struct Decoded {
    data: Vec<u8>,
    skipped: usize,
    format: u32,
}

fn convert(text: &[u8], format: u32) -> Result<Decoded> {
    if !matches!(format, WITH_HEADER | PLAIN | EITHER) {
        return Err(error::NOT_SUPPORTED);
    }
    if format != PLAIN
        && let Some((data, skipped)) = decode_with_header(text)
    {
        return Ok(Decoded {
            data,
            skipped,
            format: WITH_HEADER,
        });
    }
    let data = (format != WITH_HEADER).then(|| decode(text)).flatten();
    Ok(Decoded {
        data: data.ok_or(error::INVALID_DATA)?,
        skipped: 0,
        format: PLAIN,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptStringToBinaryA(
    text: *const u8,
    length: u32,
    format: u32,
    target: *mut u8,
    size: *mut u32,
    skipped: *mut u32,
    found: *mut u32,
) -> Bool {
    if text.is_null() || size.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: lo garantiza quien llama; sin longitud, el texto acaba en un nulo.
    let text = unsafe {
        match length {
            0 => ansi(text),
            _ => slice::from_raw_parts(text, length as usize),
        }
    };
    finish(convert(text, format).and_then(|decoded| {
        let needed = decoded.data.len() as u32;
        // SAFETY: igual que arriba; `size` dice cuánto cabe.
        unsafe {
            let available = size.replace(needed);
            if let Some(skipped) = skipped.as_mut() {
                *skipped = decoded.skipped as u32;
            }
            if let Some(found) = found.as_mut() {
                *found = decoded.format;
            }
            if target.is_null() {
                return Ok(());
            }
            if available < needed {
                return Err(error::MORE_DATA);
            }
            target.copy_from_nonoverlapping(decoded.data.as_ptr(), decoded.data.len());
        }
        Ok(())
    }))
}

/// Cifrar un dato en la memoria con una clave del sistema. No la hay: el programa tiene que
/// saber que se queda como está.
#[unsafe(no_mangle)]
pub extern "system" fn CryptProtectMemory(_data: *mut u8, _size: u32, _flags: u32) -> i32 {
    const NOT_SUPPORTED: u32 = 50;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetLastError(error: u32);
    }
    // SAFETY: no tiene requisitos.
    unsafe { SetLastError(NOT_SUPPORTED) };
    0
}
