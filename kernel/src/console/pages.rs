//! The code pages of a console: how the bytes that programs write to it, or read from it, become text.
//! What each one is comes from the program that chooses it.

use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::{
    FIRST_OF_THREE, FOUR_FAR, FOUR_LETTERS, LEAD, UTF8, four_bytes, four_place,
};
use comun::utf7::{self, Decoder};

/// The letter of each byte, and the same with that of each pair.
const SHORT: usize = 0x100;
const LONG: usize = 0x1_0000;
/// And with those of three bytes, or those of four.
const WITH_THREE: usize = 2 * LONG;
const WITH_FOUR: usize = LONG + FOUR_LETTERS;
const FAR: u32 = 0x1_0000;

const LOST: char = char::REPLACEMENT_CHARACTER;

pub struct Page {
    pub number: u32,
    /// Nothing in UTF-8 and in UTF-7.
    table: Vec<u16>,
    /// The start of a letter whose other bytes have not arrived yet.
    pending: Vec<u8>,
    /// For UTF-7: where it was, and the first half of a letter that takes two units.
    decoder: Decoder,
    half: Option<u16>,
}

impl Page {
    pub const UTF8: Self = Self {
        number: UTF8,
        table: Vec::new(),
        pending: Vec::new(),
        decoder: Decoder::NEW,
        half: None,
    };

    pub fn new(number: u32, table: Vec<u16>) -> Result<Self, Status> {
        let is_known = match number {
            UTF8 | utf7::PAGE => table.is_empty(),
            _ => matches!(table.len(), SHORT | LONG | WITH_THREE | WITH_FOUR),
        };
        if !is_known {
            return Err(Status::INVALID_PARAMETER);
        }
        Ok(Self {
            number,
            table,
            ..Self::UTF8
        })
    }

    /// The text of some bytes that follow the previous ones.
    pub fn decode(&mut self, new: &[u8]) -> String {
        if self.number == utf7::PAGE {
            return self.decode_utf7(new);
        }
        let mut bytes = core::mem::take(&mut self.pending);
        bytes.extend_from_slice(new);
        if self.table.is_empty() {
            let end = bytes.len() - unfinished(&bytes);
            self.pending = bytes.split_off(end);
            return String::from_utf8_lossy(&bytes).into_owned();
        }
        let mut text = String::with_capacity(bytes.len());
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            let Some((letter, size)) = self.letter(rest) else {
                self.pending = rest.to_vec();
                break;
            };
            text.push(letter);
            rest = &rest[size..];
        }
        text
    }

    fn decode_utf7(&mut self, new: &[u8]) -> String {
        let mut units: Vec<u16> = self.half.take().into_iter().collect();
        for &byte in new {
            self.decoder.push(byte, |unit| units.push(unit));
        }
        let is_half = |unit: &mut u16| (0xD800..0xDC00).contains(unit);
        self.half = units.pop_if(is_half);
        String::from_utf16_lossy(&units)
    }

    /// The first letter and how many bytes it takes, or `None` if some are missing.
    fn letter(&self, bytes: &[u8]) -> Option<(char, usize)> {
        let at = |place: usize| {
            let unit = self.table.get(place).copied().filter(|&unit| unit != LEAD);
            unit.and_then(|unit| char::from_u32(unit as u32))
                .unwrap_or(LOST)
        };
        let first = bytes[0];
        if self.table[first as usize] != LEAD {
            return Some((at(first as usize), 1));
        }
        let second = *bytes.get(1)?;
        match self.table.len() {
            WITH_THREE if first == FIRST_OF_THREE => {
                let pair = u16::from_be_bytes([second, *bytes.get(2)?]);
                Some((at(LONG + pair as usize), 3))
            }
            WITH_FOUR if second.is_ascii_digit() => {
                let all = [first, second, *bytes.get(2)?, *bytes.get(3)?];
                let letter = four_place(all).and_then(|place| match place {
                    FOUR_FAR.. => char::from_u32(place - FOUR_FAR + FAR),
                    _ => (place < FOUR_LETTERS as u32).then(|| at(LONG + place as usize)),
                });
                Some((letter.unwrap_or(LOST), 4))
            }
            _ => {
                let pair = u16::from_be_bytes([first, second]);
                Some((at(pair as usize), 2))
            }
        }
    }

    /// The bytes of a text. What is not in the page is left as `?`.
    pub fn encode(&self, text: &str) -> Vec<u8> {
        if self.number == utf7::PAGE {
            let mut bytes = Vec::with_capacity(text.len());
            utf7::encode(text.encode_utf16(), |byte| bytes.push(byte));
            return bytes;
        }
        if self.table.is_empty() {
            return text.as_bytes().to_vec();
        }
        let has_four = self.table.len() == WITH_FOUR;
        let mut bytes = Vec::with_capacity(text.len());
        for letter in text.chars() {
            if letter.is_ascii() {
                bytes.push(letter as u8);
                continue;
            }
            let far = (letter as u32).checked_sub(FAR);
            if let Some(far) = far.filter(|_| has_four) {
                bytes.extend(four_bytes(FOUR_FAR + far));
                continue;
            }
            let known = u16::try_from(letter as u32).ok();
            let known = known.filter(|&unit| unit != LEAD && letter != LOST);
            let at = known.and_then(|unit| self.table.iter().position(|&other| other == unit));
            match at {
                None => bytes.push(b'?'),
                Some(at) if at < SHORT => bytes.push(at as u8),
                Some(at) if at < LONG => bytes.extend((at as u16).to_be_bytes()),
                Some(at) if has_four => bytes.extend(four_bytes((at - LONG) as u32)),
                Some(at) => {
                    bytes.push(FIRST_OF_THREE);
                    bytes.extend(((at - LONG) as u16).to_be_bytes());
                }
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

    let mut page = Page::new(utf7::PAGE, Vec::new()).ok().unwrap();
    assert_eq!(page.decode(b"a+"), "a");
    assert_eq!(page.decode(b"APE-o 1+-1+2D"), "\u{F1}o 1+1");
    assert_eq!(page.decode(b"3cqQ-"), "\u{1F4A9}");
    assert_eq!(page.decode(b"+APE.\xF1"), "\u{F1}.\u{FFFD}");
    assert_eq!(
        page.encode("a\u{F1}o 1+1\u{1F4A9}"),
        b"a+APE-o 1+-1+2D3cqQ-"
    );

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

    let mut table = page.table;
    table.resize(WITH_THREE, 0xFFFD);
    (table[0x8F], table[LONG + 0xB0A1]) = (LEAD, 0x4E02);
    let mut page = Page::new(51932, table).ok().unwrap();
    assert_eq!(page.decode(b"\x82\xA0\x8F\xB0"), "\u{3042}");
    assert_eq!(page.decode(b"\xA1"), "\u{4E02}");
    assert_eq!(page.encode("\u{4E02}"), b"\x8F\xB0\xA1");

    let mut table = page.table;
    table.truncate(WITH_FOUR);
    (table[0x81], table[0x94]) = (LEAD, LEAD);
    (table[0x80], table[LONG]) = (0xFFFD, 0x80);
    let mut page = Page::new(54936, table).ok().unwrap();
    assert_eq!(page.decode(b"\x81\x30\x81"), "");
    assert_eq!(page.decode(b"\x30\x94\x39\xDA\x33"), "\u{80}\u{1F4A9}");
    assert_eq!(
        page.encode("\u{80}\u{1F4A9}"),
        b"\x81\x30\x81\x30\x94\x39\xDA\x33"
    );
    assert!(Page::new(437, Vec::new()).is_err());
}
