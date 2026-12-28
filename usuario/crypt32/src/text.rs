//! Data written as text: base 64, alone or between the `-----BEGIN` and `-----END` lines.

use crate::{Bool, Result, ansi, error, finish};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::slice;

/// Allows spaces and line breaks anywhere.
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

/// What is between the two lines, and where the first one starts.
fn decode_with_header(text: &[u8]) -> Option<(Vec<u8>, usize)> {
    let start = find(text, b"-----BEGIN ")?;
    let body = &text[start + 11..];
    let body = &body[find(body, b"-----")? + 5..];
    let body = &body[..find(body, b"-----END ")?];
    Some((decode(body)?, start))
}

/// With the two lines or without them.
pub fn decode_any(text: &[u8]) -> Option<Vec<u8>> {
    decode_with_header(text)
        .map(|(data, _)| data)
        .or_else(|| decode(text))
}

/// Kinds of text (`CRYPT_STRING_*`).
mod format {
    pub const HEADER: u32 = 0;
    pub const BASE64: u32 = 1;
    pub const BINARY: u32 = 2;
    pub const REQUEST_HEADER: u32 = 3;
    pub const HEX: u32 = 4;
    pub const HEX_ASCII: u32 = 5;
    pub const BASE64_ANY: u32 = 6;
    pub const ANY: u32 = 7;
    pub const HEX_ANY: u32 = 8;
    pub const LIST_HEADER: u32 = 9;
    pub const HEX_ADDRESS: u32 = 10;
    pub const HEX_ASCII_ADDRESS: u32 = 11;
    pub const HEX_RAW: u32 = 12;
}

struct Decoded {
    data: Vec<u8>,
    skipped: usize,
    format: u32,
}

/// Digits two by two, with spaces anywhere.
fn decode_hex(text: &[u8]) -> Option<Vec<u8>> {
    let digits = text.iter().filter(|c| !c.is_ascii_whitespace());
    let digits: Vec<u8> = digits
        .map(|&c| (c as char).to_digit(16).map(|digit| digit as u8))
        .collect::<Option<_>>()?;
    let (pairs, rest) = digits.as_chunks::<2>();
    let data = pairs.iter().map(|[high, low]| high << 4 | low).collect();
    rest.is_empty().then_some(data)
}

fn convert(text: &[u8], wanted: u32) -> Result<Decoded> {
    let formats: &[u32] = match wanted {
        format::HEADER | format::REQUEST_HEADER | format::LIST_HEADER => &[format::HEADER],
        format::BASE64 => &[format::BASE64],
        format::BINARY => &[format::BINARY],
        format::HEX => &[format::HEX],
        format::HEX_RAW => &[format::HEX_RAW],
        format::BASE64_ANY => &[format::HEADER, format::BASE64],
        format::ANY => &[format::HEADER, format::BASE64, format::BINARY],
        format::HEX_ANY => &[format::HEX],
        format::HEX_ASCII | format::HEX_ADDRESS | format::HEX_ASCII_ADDRESS => {
            return Err(error::NOT_SUPPORTED);
        }
        _ => return Err(error::INVALID_PARAMETER),
    };
    let found = formats.iter().find_map(|&kind| {
        let (data, skipped) = match kind {
            format::HEADER => decode_with_header(text)?,
            format::BASE64 => (decode(text)?, 0),
            format::BINARY => (text.to_vec(), 0),
            _ => (decode_hex(text)?, 0),
        };
        Some(Decoded {
            data,
            skipped,
            format: if formats.len() == 1 { wanted } else { kind },
        })
    });
    found.ok_or(error::INVALID_DATA)
}

unsafe fn deliver(
    text: &[u8],
    format: u32,
    target: *mut u8,
    size: *mut u32,
    skipped: *mut u32,
    found: *mut u32,
) -> Bool {
    const STRICT: u32 = 0x2000_0000;
    finish(convert(text, format & !STRICT).and_then(|decoded| {
        // SAFETY: the caller guarantees it; `size` says how much fits.
        unsafe {
            if let Some(skipped) = skipped.as_mut() {
                *skipped = decoded.skipped as u32;
            }
            if let Some(found) = found.as_mut() {
                *found = decoded.format;
            }
            crate::layout::give(&decoded.data, target, size)
        }
    }))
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
    // SAFETY: the caller guarantees it; without a length, the text ends in a null.
    unsafe {
        let text = match length {
            0 => ansi(text),
            _ => slice::from_raw_parts(text, length as usize),
        };
        deliver(text, format, target, size, skipped, found)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptStringToBinaryW(
    text: *const u16,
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
    // SAFETY: same as above.
    unsafe {
        let length = match length {
            0 => (0..).take_while(|&at| *text.add(at) != 0).count(),
            length => length as usize,
        };
        // What does not fit in one byte cannot be part of the data.
        let units = slice::from_raw_parts(text, length).iter();
        let text: Vec<u8> = units.map(|&u| u8::try_from(u).unwrap_or(b'?')).collect();
        deliver(&text, format, target, size, skipped, found)
    }
}

// --- Escribirlos ---

fn encode(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in data.chunks(3) {
        let byte = |at: usize| group.get(at).copied().unwrap_or(0) as u32;
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for at in 0..4 {
            text.push(match at <= group.len() {
                true => LETTERS[(bits >> (18 - at * 6)) as usize & 63] as char,
                false => '=',
            });
        }
    }
    text
}

/// Sixteen per line, with the letters beside them and the position in front, if requested.
fn dump(data: &[u8], end: &str, with_address: bool, with_letters: bool) -> String {
    let mut text = String::new();
    for (row, line) in data.chunks(16).enumerate() {
        if with_address {
            text.push_str(&format!("{:04x}", row * 16));
        }
        let start = if with_address { "    " } else { "" };
        text.push_str(start);
        for at in 0..16 {
            let gap = match at {
                0 => "",
                8 => "  ",
                _ => " ",
            };
            match line.get(at) {
                Some(byte) => text.push_str(&format!("{gap}{byte:02x}")),
                None if with_letters => text.push_str(&format!("{gap}  ")),
                None => {}
            }
        }
        if with_letters {
            text.push_str("   ");
            let is_shown = |byte: &u8| byte.is_ascii_graphic() || *byte == b' ';
            let letters = line
                .iter()
                .map(|byte| if is_shown(byte) { *byte as char } else { '.' });
            text.extend(letters);
        }
        text.push_str(end);
    }
    text
}

fn write(data: &[u8], flags: u32) -> Result<String> {
    const NO_LINES: u32 = 0x4000_0000;
    const ONLY_NEW_LINE: u32 = 0x8000_0000;
    const WIDTH: usize = 64;
    let end = match flags {
        _ if flags & NO_LINES != 0 => "",
        _ if flags & ONLY_NEW_LINE != 0 => "\n",
        _ => "\r\n",
    };
    let base64 = || {
        let text = encode(data);
        let lines = text.as_bytes().chunks(WIDTH);
        let lines = lines.map(|line| String::from_utf8_lossy(line).into_owned() + end);
        lines.collect::<String>()
    };
    let between = |name: &str| {
        let body = base64();
        // The two lines have a line break even if the rest does not.
        let end = if end.is_empty() { "\r\n" } else { end };
        format!("-----BEGIN {name}-----{end}{body}-----END {name}-----{end}")
    };
    Ok(match flags & 0xFF {
        format::HEADER => between("CERTIFICATE"),
        format::REQUEST_HEADER => between("NEW CERTIFICATE REQUEST"),
        format::LIST_HEADER => between("X509 CRL"),
        format::BASE64 => base64(),
        format::HEX if end.is_empty() => {
            let bytes: Vec<String> = data.iter().map(|byte| format!("{byte:02x}")).collect();
            bytes.join(" ")
        }
        format::HEX => dump(data, end, false, false),
        format::HEX_ASCII => dump(data, end, false, true),
        format::HEX_ADDRESS => dump(data, end, true, false),
        format::HEX_ASCII_ADDRESS => dump(data, end, true, true),
        format::HEX_RAW => {
            let digits: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
            digits + end
        }
        _ => return Err(error::INVALID_PARAMETER),
    })
}

/// When asking for the size the null is counted; when writing it, it is not.
unsafe fn give_text<T: Copy + From<u8>>(text: &str, target: *mut T, size: *mut u32) -> Result {
    // SAFETY: the caller guarantees it; `size` says how much fits.
    unsafe {
        let needed = text.len() as u32 + 1;
        if target.is_null() {
            *size = needed;
            return Ok(());
        }
        if core::mem::replace(&mut *size, needed) < needed {
            return Err(error::MORE_DATA);
        }
        for (at, byte) in text.bytes().chain([0]).enumerate() {
            target.add(at).write_unaligned(T::from(byte));
        }
        *size = needed - 1;
    }
    Ok(())
}

unsafe fn binary_to_string<T: Copy + From<u8>>(
    data: *const u8,
    length: u32,
    flags: u32,
    target: *mut T,
    size: *mut u32,
) -> Bool {
    if data.is_null() || size.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = slice::from_raw_parts(data, length as usize);
        finish(write(data, flags).and_then(|text| give_text(&text, target, size)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptBinaryToStringA(
    data: *const u8,
    length: u32,
    flags: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { binary_to_string(data, length, flags, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptBinaryToStringW(
    data: *const u8,
    length: u32,
    flags: u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { binary_to_string(data, length, flags, target, size) }
}

/// A piece of a certificate, for reading it. Of any kind, its bytes are shown, which is what
/// Windows does with those it does not know.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptFormatObject(
    _encoding: u32,
    _kind: u32,
    _flags: u32,
    _format: u64,
    _structure: u64,
    data: *const u8,
    length: u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    if data.is_null() || size.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = slice::from_raw_parts(data, length as usize);
        let bytes: Vec<String> = data.iter().map(|byte| format!("{byte:02x}")).collect();
        let units: Vec<u8> = bytes
            .join(" ")
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        finish(crate::layout::give(&units, target.cast(), size))
    }
}
