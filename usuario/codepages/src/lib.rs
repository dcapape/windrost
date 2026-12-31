//! The code pages other than UTF-8, which is that of windrost. `kernel32.dll` only loads this DLL when a
//! program asks for one of them, which few do.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod dos;
mod windows;

use alloc::vec::Vec;
use comun::nt::console::{self, FIRST_OF_THREE, FOUR_LETTERS, LEAD, LONG_TABLE};
use comun::utf7;
use core::slice;
use encoding_rs::*;

comun::runtime!();

#[unsafe(no_mangle)]
pub extern "system" fn inicio_codepages(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

const LOST: u16 = 0xFFFD;

/// How the bytes of a page are read.
#[derive(Clone, Copy)]
enum Kind {
    /// The letters after those of ASCII.
    Dos(&'static str),
    Ascii,
    /// Each byte is the letter with its number.
    Latin,
    /// Turkish, without the letters that Windows added.
    Turkish,
    /// The letters of ASCII, with others inside in base 64.
    Utf7,
    /// How many bytes a letter can take, and between which ones the first of several is.
    Known(&'static Encoding, u32, &'static [u8]),
}

struct Page {
    number: u32,
    name: &'static str,
    kind: Kind,
}

const NO_LEAD: &[u8] = &[];
const ANY_LEAD: &[u8] = &[0x81, 0xFE];

const KNOWN: [(u32, &str, Kind); 38] = {
    use Kind::*;
    [
        (874, "ANSI/OEM - Thai", Known(WINDOWS_874, 1, NO_LEAD)),
        (
            932,
            "ANSI/OEM - Japanese Shift-JIS",
            Known(SHIFT_JIS, 2, &[0x81, 0x9F, 0xE0, 0xFC]),
        ),
        (
            936,
            "ANSI/OEM - Simplified Chinese GBK",
            Known(GBK, 2, ANY_LEAD),
        ),
        (949, "ANSI/OEM - Korean", Known(EUC_KR, 2, ANY_LEAD)),
        (
            950,
            "ANSI/OEM - Traditional Chinese Big5",
            Known(BIG5, 2, ANY_LEAD),
        ),
        (
            1250,
            "ANSI - Central Europe",
            Known(WINDOWS_1250, 1, NO_LEAD),
        ),
        (1251, "ANSI - Cyrillic", Known(WINDOWS_1251, 1, NO_LEAD)),
        (1252, "ANSI - Latin I", Known(WINDOWS_1252, 1, NO_LEAD)),
        (1253, "ANSI - Greek", Known(WINDOWS_1253, 1, NO_LEAD)),
        (1254, "ANSI - Turkish", Known(WINDOWS_1254, 1, NO_LEAD)),
        (1255, "ANSI - Hebrew", Known(WINDOWS_1255, 1, NO_LEAD)),
        (1256, "ANSI - Arabic", Known(WINDOWS_1256, 1, NO_LEAD)),
        (1257, "ANSI - Baltic", Known(WINDOWS_1257, 1, NO_LEAD)),
        (1258, "ANSI/OEM - Viet Nam", Known(WINDOWS_1258, 1, NO_LEAD)),
        (10000, "MAC - Roman", Known(MACINTOSH, 1, NO_LEAD)),
        (10007, "MAC - Cyrillic", Known(X_MAC_CYRILLIC, 1, NO_LEAD)),
        (20127, "US-ASCII", Ascii),
        (20866, "Russian - KOI8", Known(KOI8_R, 1, NO_LEAD)),
        (20936, "Simplified Chinese GB2312", Known(GBK, 2, ANY_LEAD)),
        (21866, "Ukrainian - KOI8-U", Known(KOI8_U, 1, NO_LEAD)),
        (28591, "ISO 8859-1 Latin I", Latin),
        (
            28592,
            "ISO 8859-2 Central Europe",
            Known(ISO_8859_2, 1, NO_LEAD),
        ),
        (28593, "ISO 8859-3 Latin 3", Known(ISO_8859_3, 1, NO_LEAD)),
        (28594, "ISO 8859-4 Baltic", Known(ISO_8859_4, 1, NO_LEAD)),
        (28595, "ISO 8859-5 Cyrillic", Known(ISO_8859_5, 1, NO_LEAD)),
        (28596, "ISO 8859-6 Arabic", Known(ISO_8859_6, 1, NO_LEAD)),
        (28597, "ISO 8859-7 Greek", Known(ISO_8859_7, 1, NO_LEAD)),
        (
            28598,
            "ISO 8859-8 Hebrew: Visual Ordering",
            Known(ISO_8859_8, 1, NO_LEAD),
        ),
        (28599, "ISO 8859-9 Latin 5", Turkish),
        (28603, "ISO 8859-13 Latin 7", Known(ISO_8859_13, 1, NO_LEAD)),
        (28605, "ISO 8859-15 Latin 9", Known(ISO_8859_15, 1, NO_LEAD)),
        (
            38598,
            "ISO 8859-8 Hebrew: Logical Ordering",
            Known(ISO_8859_8_I, 1, NO_LEAD),
        ),
        (51932, "EUC-Japanese", Known(EUC_JP, 3, NO_LEAD)),
        (51936, "EUC-Simplified Chinese", Known(GBK, 2, ANY_LEAD)),
        (51949, "EUC-Korean", Known(EUC_KR, 2, ANY_LEAD)),
        (
            54936,
            "GB18030 Simplified Chinese",
            Known(GB18030, 4, NO_LEAD),
        ),
        (utf7::PAGE, "UTF-7", Utf7),
        (65001, "UTF-8", Known(UTF_8, 4, NO_LEAD)),
    ]
};

fn all() -> impl Iterator<Item = Page> {
    let dos = dos::DOS.iter().map(|&(number, name, letters)| Page {
        number,
        name,
        kind: Kind::Dos(letters),
    });
    let known = KNOWN
        .iter()
        .map(|&(number, name, kind)| Page { number, name, kind });
    dos.chain(known)
}

fn find(number: u32) -> Option<Page> {
    all().find(|page| page.number == number)
}

impl Page {
    fn size(&self) -> u32 {
        match self.kind {
            Kind::Known(_, size, _) => size,
            Kind::Utf7 => utf7::MOST,
            _ => 1,
        }
    }

    fn lead(&self) -> &'static [u8] {
        match self.kind {
            Kind::Known(_, _, lead) => lead,
            _ => NO_LEAD,
        }
    }

    /// The letters after those of ASCII, if each one takes a byte.
    fn high(&self) -> Option<[u16; 128]> {
        let mut high = [LOST; 128];
        match self.kind {
            _ if self.size() > 1 => return None,
            Kind::Dos(letters) => {
                for (at, letter) in letters.chars().enumerate() {
                    // Those of control that a page does not use for anything else stay the same.
                    high[at] = match letter as u16 {
                        LOST if at < 0x20 => at as u16 + 0x80,
                        unit => unit,
                    };
                }
            }
            Kind::Ascii => high = core::array::from_fn(|at| at as u16),
            Kind::Utf7 => {}
            Kind::Latin => high = core::array::from_fn(|at| at as u16 + 0x80),
            Kind::Turkish | Kind::Known(..) => {
                let encoding = match self.kind {
                    Kind::Known(encoding, ..) => encoding,
                    _ => WINDOWS_1254,
                };
                for (at, place) in high.iter_mut().enumerate() {
                    if matches!(self.kind, Kind::Turkish) && at < 0x20 {
                        *place = at as u16 + 0x80;
                        continue;
                    }
                    let (letters, _) = decode_with(encoding, &[at as u8 + 0x80]);
                    *place = letters.first().copied().unwrap_or(LOST);
                }
            }
        }
        for (byte, place) in (0x80..).zip(&mut high) {
            if windows::has_no_letter(self.number, byte as u16) {
                *place = LOST;
            } else if let Some(letter) = windows::letter(self.number, byte as u16) {
                *place = letter;
            }
        }
        Some(high)
    }

    fn encoding(&self) -> &'static Encoding {
        match self.kind {
            Kind::Known(encoding, ..) => encoding,
            _ => WINDOWS_1252,
        }
    }

    /// Whether it is the first byte of two.
    fn is_lead(&self, byte: u8) -> bool {
        let mut lead = self.lead().as_chunks::<2>().0.iter();
        lead.any(|&[start, end]| (start..=end).contains(&byte))
    }

    /// The text, and whether there was something wrong in it.
    fn decode(&self, bytes: &[u8]) -> (Vec<u16>, bool) {
        if matches!(self.kind, Kind::Utf7) {
            let mut units = Vec::with_capacity(bytes.len());
            let mut decoder = utf7::Decoder::NEW;
            let mut is_wrong = false;
            for &byte in bytes {
                is_wrong |= !decoder.push(byte, |unit| units.push(unit));
            }
            return (units, is_wrong);
        }
        let Some(high) = self.high() else {
            return self.decode_pairs(bytes);
        };
        let mut is_wrong = false;
        let units = bytes.iter().map(|&byte| match byte {
            0x80.. => match high[byte as usize - 0x80] {
                LOST => {
                    is_wrong = true;
                    self.without_letter(&high, byte).unwrap_or(LOST)
                }
                unit => unit,
            },
            _ => byte as u16,
        });
        (units.collect(), is_wrong)
    }

    /// What a byte that is not a letter becomes, so that it can come back.
    fn without_letter(&self, high: &[u16; 128], byte: u8) -> Option<u16> {
        let first = windows::first_without_letter(self.number)?;
        let before = high[..byte as usize - 0x80].iter();
        Some(first + before.filter(|&&unit| unit == LOST).count() as u16)
    }

    /// Those of Windows go on their own, and the rest, together.
    fn decode_pairs(&self, bytes: &[u8]) -> (Vec<u16>, bool) {
        let (mut units, mut is_wrong) = (Vec::new(), false);
        let mut flush = |units: &mut Vec<u16>, part: &[u8]| {
            if !part.is_empty() {
                let (found, wrong) = decode_with(self.encoding(), part);
                units.extend(found);
                is_wrong |= wrong;
            }
        };
        // Those before `start` are already done.
        let (mut start, mut at) = (0, 0);
        let mut is_wrong_here = false;
        while let Some(&byte) = bytes.get(at) {
            let (code, size) = match bytes.get(at + 1) {
                Some(&second) if self.is_lead(byte) => (u16::from_be_bytes([byte, second]), 2),
                _ => (byte as u16, 1),
            };
            let is_lost = windows::has_no_letter(self.number, code);
            if byte >= 0x80
                && let Some(unit) = windows::letter(self.number, code).or(is_lost.then_some(LOST))
            {
                flush(&mut units, &bytes[start..at]);
                is_wrong_here |= is_lost;
                units.push(unit);
                start = at + size;
            }
            at += size;
        }
        flush(&mut units, &bytes[start..]);
        (units, is_wrong || is_wrong_here)
    }

    /// Writes a letter, if it is in the page.
    fn encode_one(&self, high: Option<&[u16; 128]>, letter: char, bytes: &mut Vec<u8>) -> bool {
        if letter.is_ascii() {
            bytes.push(letter as u8);
            return true;
        }
        let unit = u16::try_from(letter as u32).unwrap_or(LOST);
        if unit != LOST
            && let Some(code) = windows::bytes(self.number, unit)
        {
            let [first, second] = code.to_be_bytes();
            bytes.extend([first, second].iter().filter(|_| code > 0xFF));
            if code <= 0xFF {
                bytes.push(second);
            }
            return true;
        }
        let without_letter = || {
            let at = unit.checked_sub(windows::first_without_letter(self.number)?)? as usize;
            match high {
                Some(high) => {
                    let mut lost = (0x80..).zip(high).filter(|&(_, &unit)| unit == LOST);
                    lost.nth(at).map(|(byte, _)| byte)
                }
                // Those that are neither a letter nor the first byte of one.
                None => match self.number {
                    932 => [0xA0, 0xFD, 0xFE, 0xFF].get(at).copied(),
                    _ => [0xFF].get(at).copied(),
                },
            }
        };
        if let Some(byte) = without_letter() {
            bytes.push(byte);
            return true;
        }
        if let Some(high) = high {
            // In ASCII they are the same ones again, and they are already written.
            let mut all = high.iter().filter(|_| !matches!(self.kind, Kind::Ascii));
            let at = all.position(|&other| other == unit && unit != LOST);
            bytes.extend(at.map(|at| at as u8 + 0x80));
            return at.is_some();
        }
        let before = bytes.len();
        if !encode_with(self.encoding(), letter, bytes) {
            return false;
        }
        // It is where Windows has another one.
        if let [first, second] = bytes[before..] {
            let code = u16::from_be_bytes([first, second]);
            let has_other = windows::letter(self.number, code).is_some();
            if has_other || windows::has_no_letter(self.number, code) {
                bytes.truncate(before);
                return false;
            }
        }
        true
    }

    /// The bytes, and whether something was not in the page. `default` replaces it.
    fn encode(&self, units: &[u16], default: &[u8], looks_alike: bool) -> (Vec<u8>, bool) {
        if matches!(self.kind, Kind::Utf7) {
            let mut bytes = Vec::with_capacity(units.len());
            utf7::encode(units.iter().copied(), |byte| bytes.push(byte));
            return (bytes, false);
        }
        let mut bytes = Vec::with_capacity(units.len());
        let mut is_lost = false;
        let high = self.high();
        for letter in char::decode_utf16(units.iter().copied()) {
            let letter = letter.unwrap_or(char::REPLACEMENT_CHARACTER);
            let is_other = !looks_alike && windows::is_only_alike(self.number, letter);
            if !is_other && self.encode_one(high.as_ref(), letter, &mut bytes) {
                continue;
            }
            let other = alike(letter).filter(|_| looks_alike);
            let is_known =
                other.is_some_and(|other| self.encode_one(high.as_ref(), other, &mut bytes));
            if !is_known {
                is_lost = true;
                bytes.extend_from_slice(default);
            }
        }
        (bytes, is_lost)
    }
}

fn decode_with(encoding: &'static Encoding, mut bytes: &[u8]) -> (Vec<u16>, bool) {
    let mut units = Vec::new();
    let mut is_wrong = false;
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let room = decoder.max_utf16_buffer_length(bytes.len()).unwrap_or(0) + 1;
    let mut target = alloc::vec![0; room];
    loop {
        let (result, read, written) =
            decoder.decode_to_utf16_without_replacement(bytes, &mut target, true);
        units.extend_from_slice(&target[..written]);
        bytes = &bytes[read..];
        match result {
            DecoderResult::InputEmpty => return (units, is_wrong),
            DecoderResult::OutputFull => {}
            DecoderResult::Malformed(..) => {
                is_wrong = true;
                units.push(LOST);
            }
        }
    }
}

fn encode_with(encoding: &'static Encoding, letter: char, bytes: &mut Vec<u8>) -> bool {
    let mut text = [0; 4];
    let mut target = [0; 16];
    let mut encoder = encoding.new_encoder();
    let text = letter.encode_utf8(&mut text);
    let (result, _, written) =
        encoder.encode_from_utf8_without_replacement(text, &mut target, true);
    if result != EncoderResult::InputEmpty {
        return false;
    }
    bytes.extend_from_slice(&target[..written]);
    true
}

/// The letter that Windows uses for one that is not in the page: the same one without its accent, or
/// the sign that looks most like it.
fn alike(letter: char) -> Option<char> {
    const ALL: [(&str, char); 38] = [
        ("ÀÁÂÃÄÅĀĂĄ", 'A'),
        ("àáâãäåāăą", 'a'),
        ("ÇĆĈĊČ", 'C'),
        ("çćĉċč", 'c'),
        ("ÐĎĐ", 'D'),
        ("ďđ", 'd'),
        ("ÈÉÊËĒĔĖĘĚ", 'E'),
        ("èéêëēĕėęě", 'e'),
        ("ĜĞĠĢ", 'G'),
        ("ĝğġģ", 'g'),
        ("ÌÍÎÏĨĪĬĮİ", 'I'),
        ("ìíîïĩīĭįı", 'i'),
        ("ĹĻĽŁ", 'L'),
        ("ĺļľł", 'l'),
        ("ÑŃŅŇ", 'N'),
        ("ñńņň", 'n'),
        ("ÒÓÔÕÖØŌŎŐ", 'O'),
        ("òóôõöøōŏőº", 'o'),
        ("ŔŖŘ", 'R'),
        ("ŕŗř", 'r'),
        ("ŚŜŞŠ", 'S'),
        ("śŝşš", 's'),
        ("ŢŤŦ", 'T'),
        ("ţťŧ", 't'),
        ("ÙÚÛÜŨŪŬŮŰŲ", 'U'),
        ("ùúûüũūŭůűų", 'u'),
        ("ÝŶŸ", 'Y'),
        ("ýÿŷ", 'y'),
        ("ŹŻŽ", 'Z'),
        ("źżž", 'z'),
        ("ª", 'a'),
        ("‘’‛′´", '\''),
        ("“”„‟″", '"'),
        ("‐‑‒–—―", '-'),
        ("…", '.'),
        ("\u{A0}\u{2002}\u{2003}\u{2009}\u{202F}", ' '),
        ("‹", '<'),
        ("›", '>'),
    ];
    let found = ALL.iter().find(|(letters, _)| letters.contains(letter));
    found.map(|(_, other)| *other)
}

unsafe fn give<T: Copy>(found: &[T], target: *mut T, room: usize) -> usize {
    let count = found.len().min(room);
    // SAFETY: the caller guarantees the room.
    unsafe { target.copy_from_nonoverlapping(found.as_ptr(), count) };
    found.len()
}

/// How many bytes a letter can take. Zero if the page is not known.
#[unsafe(no_mangle)]
pub extern "system" fn CodePageSize(page: u32) -> u32 {
    find(page).map_or(0, |page| page.size())
}

/// Between which bytes the first of two is: pairs that end in zeros.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CodePageLead(page: u32, target: *mut [u8; 12]) {
    let mut lead = [0; 12];
    let found = find(page).map_or(NO_LEAD, |page| page.lead());
    lead[..found.len()].copy_from_slice(found);
    // SAFETY: the caller guarantees it.
    unsafe { *target = lead };
}

/// Returns how many units it is, even if they do not fit. There are never more than bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CodePageDecode(
    page: u32,
    bytes: *const u8,
    length: usize,
    target: *mut u16,
    room: usize,
    is_wrong: *mut u32,
) -> usize {
    let Some(page) = find(page) else {
        return 0;
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let (units, wrong) = page.decode(slice::from_raw_parts(bytes, length));
        *is_wrong = wrong as u32;
        give(&units, target, room)
    }
}

/// Returns how many bytes it is, even if they do not fit. There are at most eight for each unit, or
/// what `default` measures.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CodePageEncode(
    page: u32,
    units: *const u16,
    length: usize,
    target: *mut u8,
    room: usize,
    default: *const u8,
    default_length: usize,
    looks_alike: u32,
    is_lost: *mut u32,
) -> usize {
    let Some(page) = find(page) else {
        return 0;
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let units = slice::from_raw_parts(units, length);
        let default = slice::from_raw_parts(default, default_length);
        let (bytes, lost) = page.encode(units, default, looks_alike != 0);
        *is_lost = lost as u32;
        give(&bytes, target, room)
    }
}

/// The table that a console uses: the letter of each byte and, if some take several, `LEAD` for the
/// first of them and the letter of each pair. Then come those of three bytes, or those of four.
/// Returns how many units it has, or zero if it cannot be used.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CodePageTable(page: u32, target: *mut [u16; LONG_TABLE]) -> usize {
    const PAIRS: usize = 1 << 16;
    // UTF-7 needs to know what came before, and UTF-8 has no table.
    let Some(page) = find(page).filter(|page| !matches!(page.kind, Kind::Utf7)) else {
        return 0;
    };
    if page.number == console::UTF8 {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let table = unsafe { &mut *target };
    let one = |bytes: &[u8]| match page.decode(bytes) {
        (units, false) if units.len() == 1 => units[0],
        _ => LOST,
    };
    if let Some(high) = page.high() {
        for (byte, place) in table[..0x80].iter_mut().enumerate() {
            *place = byte as u16;
        }
        table[0x80..0x100].copy_from_slice(&high);
        return 0x100;
    }
    table.fill(LOST);
    for byte in 0..=0xFF {
        let is_lead = match page.size() {
            2 => page.is_lead(byte),
            _ => byte >= 0x80 && one(&[byte]) == LOST && byte != 0xFF,
        };
        if !is_lead {
            table[byte as usize] = one(&[byte]);
            continue;
        }
        table[byte as usize] = LEAD;
        for second in 0x40..=0xFE {
            table[u16::from_be_bytes([byte, second]) as usize] = one(&[byte, second]);
        }
    }
    match page.size() {
        2 => PAIRS,
        3 => {
            for second in 0xA1..=0xFE {
                for third in 0xA1..=0xFE {
                    let at = PAIRS + u16::from_be_bytes([second, third]) as usize;
                    table[at] = one(&[FIRST_OF_THREE, second, third]);
                }
            }
            2 * PAIRS
        }
        _ => {
            for at in 0..FOUR_LETTERS {
                table[PAIRS + at] = one(&console::four_bytes(at as u32));
            }
            PAIRS + FOUR_LETTERS
        }
    }
}

/// The page with that place in the list, and its name with a null. Zero if there are no more.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CodePageName(at: u32, name: *mut [u16; 64]) -> u32 {
    let Some(page) = all().nth(at as usize) else {
        return 0;
    };
    let mut units = [0; 64];
    for (place, unit) in units.iter_mut().zip(page.name.encode_utf16()) {
        *place = unit;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *name = units };
    page.number
}
