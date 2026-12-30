//! The code pages other than UTF-8, which is that of mi-os. `kernel32.dll` only loads this DLL when a
//! program asks for one of them, which few do.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod dos;

use alloc::vec::Vec;
use comun::nt::console::LEAD;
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

const KNOWN: [(u32, &str, Kind); 37] = {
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
            Kind::Ascii => {}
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
        Some(high)
    }

    fn encoding(&self) -> &'static Encoding {
        match self.kind {
            Kind::Known(encoding, ..) => encoding,
            _ => WINDOWS_1252,
        }
    }

    /// The text, and whether there was something wrong in it.
    fn decode(&self, bytes: &[u8]) -> (Vec<u16>, bool) {
        let Some(high) = self.high() else {
            return decode_with(self.encoding(), bytes);
        };
        let unit = |&byte: &u8| match byte {
            0x80.. => high[byte as usize - 0x80],
            _ => byte as u16,
        };
        let units: Vec<u16> = bytes.iter().map(unit).collect();
        let is_wrong = units.contains(&LOST);
        (units, is_wrong)
    }

    /// The bytes, and whether something was not in the page. `default` replaces it.
    fn encode(&self, units: &[u16], default: &[u8], looks_alike: bool) -> (Vec<u8>, bool) {
        let mut bytes = Vec::with_capacity(units.len());
        let mut is_lost = false;
        let high = self.high();
        let one = |letter: char, bytes: &mut Vec<u8>| -> bool {
            if letter.is_ascii() {
                bytes.push(letter as u8);
                return true;
            }
            match &high {
                Some(high) => {
                    let wanted = u16::try_from(letter as u32).unwrap_or(LOST);
                    let at = high.iter().position(|&unit| unit == wanted && unit != LOST);
                    if let Some(at) = at {
                        bytes.push(at as u8 + 0x80);
                    }
                    at.is_some()
                }
                None => encode_with(self.encoding(), letter, bytes),
            }
        };
        for letter in char::decode_utf16(units.iter().copied()) {
            let letter = letter.unwrap_or(char::REPLACEMENT_CHARACTER);
            if one(letter, &mut bytes) {
                continue;
            }
            let other = alike(letter).filter(|_| looks_alike);
            if !other.is_some_and(|other| one(other, &mut bytes)) {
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

/// Returns how many bytes it is, even if they do not fit. There are at most four for each unit, or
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

/// The table that a console uses: the letter of each byte and, if some take two, `LEAD` for the first
/// of them and the letter of each pair. Returns how many units it has, or zero if it cannot be used.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CodePageTable(page: u32, target: *mut [u16; 1 << 16]) -> usize {
    let Some(page) = find(page).filter(|page| page.size() <= 2) else {
        return 0;
    };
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
    let lead = page.lead().as_chunks::<2>().0;
    for byte in 0..=0xFF {
        if !lead
            .iter()
            .any(|&[start, end]| (start..=end).contains(&byte))
        {
            table[byte as usize] = one(&[byte]);
            continue;
        }
        table[byte as usize] = LEAD;
        for second in 0x40..=0xFE {
            table[u16::from_be_bytes([byte, second]) as usize] = one(&[byte, second]);
        }
    }
    1 << 16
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
