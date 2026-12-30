//! The code pages of a console: how the bytes that programs write to it, or read from it, become text.
//! What each one is comes from the program that chooses it.

use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::{LEAD, UTF8};

/// The letter of each byte, and the same with that of each pair.
const SHORT: usize = 0x100;
const LONG: usize = 0x1_0000;

pub struct Page {
    pub number: u32,
    /// Nothing in UTF-8.
    table: Vec<u16>,
    /// The start of a letter whose other bytes have not arrived yet.
    pending: Vec<u8>,
}

impl Page {
    pub const UTF8: Self = Self {
        number: UTF8,
        table: Vec::new(),
        pending: Vec::new(),
    };

    pub fn new(number: u32, table: Vec<u16>) -> Result<Self, Status> {
        let is_known = match number {
            UTF8 => table.is_empty(),
            _ => matches!(table.len(), SHORT | LONG),
        };
        if !is_known {
            return Err(Status::INVALID_PARAMETER);
        }
        Ok(Self {
            number,
            table,
            pending: Vec::new(),
        })
    }

    /// The text of some bytes that follow the previous ones.
    pub fn decode(&mut self, new: &[u8]) -> String {
        let mut bytes = core::mem::take(&mut self.pending);
        bytes.extend_from_slice(new);
        if self.table.is_empty() {
            let end = bytes.len() - unfinished(&bytes);
            self.pending = bytes.split_off(end);
            return String::from_utf8_lossy(&bytes).into_owned();
        }
        let mut units = Vec::with_capacity(bytes.len());
        let mut rest = bytes.iter().copied();
        while let Some(byte) = rest.next() {
            let unit = self.table[byte as usize];
            if unit != LEAD {
                units.push(unit);
                continue;
            }
            let Some(second) = rest.next() else {
                self.pending.push(byte);
                break;
            };
            let pair = u16::from_be_bytes([byte, second]) as usize;
            units.push(self.table.get(pair).copied().unwrap_or(LEAD));
        }
        String::from_utf16_lossy(&units)
    }

    /// The bytes of a text. What is not in the page is left as `?`.
    pub fn encode(&self, text: &str) -> Vec<u8> {
        if self.table.is_empty() {
            return text.as_bytes().to_vec();
        }
        let mut bytes = Vec::with_capacity(text.len());
        for letter in text.chars() {
            if letter.is_ascii() {
                bytes.push(letter as u8);
                continue;
            }
            let known = u16::try_from(letter as u32).ok();
            let known = known.filter(|&unit| unit != LEAD && letter != char::REPLACEMENT_CHARACTER);
            let at = known.and_then(|unit| self.table.iter().position(|&other| other == unit));
            match at {
                None => bytes.push(b'?'),
                Some(at) if at < SHORT => bytes.push(at as u8),
                Some(at) => bytes.extend((at as u16).to_be_bytes()),
            }
        }
        bytes
    }
}

/// How many bytes at the end are the start of a UTF-8 letter that is not whole.
fn unfinished(bytes: &[u8]) -> usize {
    match core::str::from_utf8(bytes) {
        Err(error) if error.error_len().is_none() => bytes.len() - error.valid_up_to(),
        Ok(_) => 0,
        // There may be another one after the first mistake.
        Err(_) => {
            let start = bytes.len().saturating_sub(3);
            let at = (start..bytes.len()).find(|&at| {
                let error = core::str::from_utf8(&bytes[at..]).err();
                bytes[at] >= 0xC2
                    && error.is_some_and(|error| {
                        error.valid_up_to() == 0 && error.error_len().is_none()
                    })
            });
            at.map_or(0, |at| bytes.len() - at)
        }
    }
}

pub fn check() {
    let mut page = Page::UTF8;
    assert_eq!(page.decode(b"a\xC3"), "a");
    assert_eq!(page.decode(b"\xB1\xE2\x82"), "\u{F1}");
    assert_eq!(page.decode(b"\xAC\xFFb"), "\u{20AC}\u{FFFD}b");
    assert_eq!(page.decode(b"\xFF\xC3"), "\u{FFFD}");
    assert_eq!(page.decode(b"\xB1"), "\u{F1}");

    let mut table: Vec<u16> = (0..SHORT as u16).collect();
    table[0xA4] = 0xF1;
    let mut page = Page::new(850, table.clone()).ok().unwrap();
    assert_eq!(page.decode(b"a\xA4"), "a\u{F1}");
    assert_eq!(page.encode("a\u{F1}\u{20AC}"), b"a\xA4?");

    table.resize(LONG, 0xFFFD);
    (table[0x82], table[0x82A0]) = (LEAD, 0x3042);
    let mut page = Page::new(932, table).ok().unwrap();
    assert_eq!(page.decode(b"\x82"), "");
    assert_eq!(page.decode(b"\xA0b"), "\u{3042}b");
    assert_eq!(page.encode("\u{3042}"), b"\x82\xA0");
    assert!(Page::new(437, Vec::new()).is_err());
}
