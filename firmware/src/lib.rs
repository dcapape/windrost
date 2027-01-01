//! The firmware that adapters need each time they are turned on. It is not part of windrost: each
//! manufacturer lets its own be distributed, unchanged and with its license. That is why it goes in
//! separate files, compressed (gzip), and never inside the kernel.
//!
//! Here is what both the kernel and `cargo xtask` need: where the files are, and how to open them.

#![no_std]

extern crate alloc;

mod inflate;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Its folder, with one for each manufacturer.
pub const FOLDER: &str = r"C:\Windows\System32\drivers\firmware";
/// More than what any of them takes once opened.
const LARGEST: usize = 16 << 20;

const START: usize = 10;
const END: usize = 8;

/// Where the file that its manufacturer calls `name` is. The name can have folders, with `/`.
pub fn path(maker: &str, name: &str) -> String {
    let name = name.replace('/', r"\");
    format!(r"{FOLDER}\{maker}\{name}.gz")
}

pub fn checksum(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            sum >> 1 ^ (sum & 1).wrapping_neg() & 0xEDB8_8320
        })
    })
}

/// Makes a file out of what has already been compressed. `data` is how it was before.
pub fn wrap(data: &[u8], compressed: &[u8]) -> Vec<u8> {
    let mut file = Vec::with_capacity(START + compressed.len() + END);
    // Deflate, without a name or a date, from no system in particular.
    file.extend([0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF]);
    file.extend(compressed);
    file.extend(checksum(data).to_le_bytes());
    file.extend((data.len() as u32).to_le_bytes());
    file
}

/// Opens a file. `None` if it is cut or broken.
pub fn open(file: &[u8]) -> Option<Vec<u8>> {
    let (start, rest) = file.split_at_checked(START)?;
    let (compressed, end) = rest.split_at_checked(rest.len().checked_sub(END)?)?;
    let &[0x1F, 0x8B, 8, 0, ..] = start else {
        return None;
    };
    let (sum, size) = end.split_first_chunk()?;
    let size = u32::from_le_bytes(*size.first_chunk()?) as usize;
    if size > LARGEST {
        return None;
    }
    let data = inflate::inflate(compressed, size)?;
    (checksum(&data) == u32::from_le_bytes(*sum)).then_some(data)
}
