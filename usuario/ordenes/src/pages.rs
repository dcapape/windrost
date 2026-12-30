//! The code page of the console, which `chcp` changes: in it are the batch files and what the
//! commands write to a file or to another command. Consoles are written to in Unicode.

use std::borrow::Cow;
use std::io::{self, IsTerminal, Write};
use std::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleOutputCP() -> u32;
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        length: i32,
        target: *mut u8,
        size: i32,
        default: *const u8,
        used_default: *mut i32,
    ) -> i32;
}

const UTF8: u32 = 65001;

/// The page, except if it is UTF-8 or there is no console, when nothing has to be converted.
pub fn other() -> Option<u32> {
    // SAFETY: it has no requirements.
    let page = unsafe { GetConsoleOutputCP() };
    // In Windows, where only the tests run, the usual one is not UTF-8.
    (cfg!(not(test)) && ![0, UTF8].contains(&page)).then_some(page)
}

/// The text of some bytes.
pub fn decode(bytes: &[u8]) -> Cow<'_, str> {
    match other() {
        Some(page) if !bytes.is_ascii() => decode_from(page, bytes).into(),
        _ => String::from_utf8_lossy(bytes),
    }
}

/// The bytes of a text. What is not in the page is left as `?`.
pub fn encode(text: &str) -> Cow<'_, [u8]> {
    match other() {
        Some(page) if !text.is_ascii() => encode_to(page, text).into(),
        _ => text.as_bytes().into(),
    }
}

/// In pieces, because Windows counts with 32 bits. Text files are much smaller.
const MOST: usize = 1 << 28;

fn decode_from(page: u32, bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(MOST)];
    // A letter never takes less than a byte.
    let mut units = vec![0; bytes.len()];
    let size = bytes.len() as i32;
    // SAFETY: the sizes are those of the vectors.
    let count =
        unsafe { MultiByteToWideChar(page, 0, bytes.as_ptr(), size, units.as_mut_ptr(), size) };
    units.truncate(count.max(0) as usize);
    String::from_utf16_lossy(&units)
}

fn encode_to(page: u32, text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().take(MOST).collect();
    let mut bytes = vec![0; units.len() * 4];
    let (length, size) = (units.len() as i32, bytes.len() as i32);
    let (source, target) = (units.as_ptr(), bytes.as_mut_ptr());
    // SAFETY: the sizes are those of the vectors.
    let count = unsafe {
        let none = ptr::null_mut();
        WideCharToMultiByte(page, 0, source, length, target, size, ptr::null(), none)
    };
    bytes.truncate(count.max(0) as usize);
    bytes
}

/// Writes to the output or to the errors.
pub fn write(to: &mut (impl Write + IsTerminal), text: &str) -> io::Result<()> {
    match to.is_terminal() {
        true => to.write_all(text.as_bytes()),
        false => to.write_all(&encode(text)),
    }?;
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_come_back() {
        assert_eq!(encode_to(850, "añ"), b"a\xA4");
        assert_eq!(decode_from(850, b"a\xA4"), "añ");
        assert_eq!(decode_from(932, b"\x82\xA0"), "あ");
        assert_eq!(encode_to(1252, "a\u{4E00}"), b"a?");
        assert_eq!(decode_from(1252, b""), "");
    }
}
