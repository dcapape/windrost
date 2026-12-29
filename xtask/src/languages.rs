//! The list of languages for dates and numbers. Like that of the time zones, it comes from this
//! Windows, in its language, and is not stored in the repository. `comun/src/language.rs` explains
//! the format.

use crate::Result;
use comun::language::{
    BETWEEN_FORMATS, CALENDAR, DATE_FORMATS, GENITIVE_MONTHS, SHORT_GENITIVE_MONTHS, TIME_FORMATS,
};
use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr::null;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn EnumDateFormatsExEx(
        callback: unsafe extern "system" fn(*const u16, u32, *mut c_void) -> i32,
        language: *const u16,
        flags: u32,
        list: *mut c_void,
    ) -> i32;
    fn EnumSystemLocalesEx(
        callback: unsafe extern "system" fn(*const u16, u32, *mut c_void) -> i32,
        kinds: u32,
        list: *mut c_void,
        reserved: *const c_void,
    ) -> i32;
    fn EnumTimeFormatsEx(
        callback: unsafe extern "system" fn(*const u16, *mut c_void) -> i32,
        language: *const u16,
        flags: u32,
        list: *mut c_void,
    ) -> i32;
    fn GetCalendarInfoEx(
        language: *const u16,
        calendar: u32,
        reserved: *const u16,
        kind: u32,
        target: *mut u16,
        size: i32,
        number: *mut u32,
    ) -> i32;
    fn GetLocaleInfoEx(language: *const u16, kind: u32, target: *mut u16, size: i32) -> i32;
    fn LocaleNameToLCID(language: *const u16, flags: u32) -> u32;
}

/// The letters of its fonts, its keyboards and the pages of codes, which mi-os has its own way.
const OF_THE_SYSTEM: [u32; 4] = [0x58, 0x5E, 0x5F, 0x1004];
/// Those of `kernel32` say something else in English.
const ALWAYS: [u32; 2] = [0x22, 0x100B];
/// Those that `kernel32` already has.
const KNOWN: [&str; 2] = ["en-US", "es-ES"];

/// Without what the user of this Windows has changed.
const NO_CHANGES: u32 = 0x8000_0000;

unsafe extern "system" fn note(text: *const u16, list: *mut c_void) -> i32 {
    // SAFETY: it is the list of whoever asks, and Windows gives a text that ends in a null.
    unsafe {
        let units = (0..).map(|at| *text.add(at));
        let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        (*list.cast::<Vec<String>>()).push(String::from_utf16_lossy(&units));
    }
    1
}

unsafe extern "system" fn note_with_number(text: *const u16, _: u32, list: *mut c_void) -> i32 {
    // SAFETY: it is what has been received.
    unsafe { note(text, list) }
}

struct Language {
    name: String,
    wide: Vec<u16>,
}

impl Language {
    fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            wide: name.encode_utf16().chain([0]).collect(),
        }
    }

    fn number(&self) -> u32 {
        // SAFETY: the name ends in a null.
        unsafe { LocaleNameToLCID(self.wide.as_ptr(), 0) }
    }

    fn text(&self, kind: u32) -> String {
        let mut text = [0; 256];
        // SAFETY: the name ends in a null and the room is given.
        let size = unsafe {
            GetLocaleInfoEx(
                self.wide.as_ptr(),
                kind | NO_CHANGES,
                text.as_mut_ptr(),
                256,
            )
        };
        String::from_utf16_lossy(&text[..(size - 1).max(0) as usize])
    }

    fn calendar(&self, kind: u32) -> String {
        const GREGORIAN: u32 = 1;
        let mut text = [0; 256];
        let kind = kind | NO_CHANGES;
        // SAFETY: same as above, and it is not asked for a number.
        let size = unsafe {
            let (name, target) = (self.wide.as_ptr(), text.as_mut_ptr());
            GetCalendarInfoEx(
                name,
                GREGORIAN,
                null(),
                kind,
                target,
                256,
                std::ptr::null_mut(),
            )
        };
        String::from_utf16_lossy(&text[..(size - 1).max(0) as usize])
    }

    /// The formats there are, with the usual one first and none twice.
    fn formats(&self, usual: u32, list: impl Fn(*const u16, *mut c_void)) -> String {
        let mut all = vec![self.text(usual)];
        let mut found: Vec<String> = Vec::new();
        list(self.wide.as_ptr(), (&raw mut found).cast());
        for format in found {
            if !all.contains(&format) {
                all.push(format);
            }
        }
        all.join(&String::from(BETWEEN_FORMATS))
    }

    /// Everything there is to know, always in the same order.
    fn data(&self) -> Vec<(u32, String)> {
        const FIRST_MONTH: u32 = 0x38;
        const FIRST_SHORT_MONTH: u32 = 0x44;
        const GENITIVE: u32 = 0x1000_0000;
        // The shown name goes first, which is what is asked of all of them.
        let kinds = [0x02, 0x01].into_iter().chain(0x03..=0x7C);
        let kinds = kinds.chain(0x1001..=0x1014);
        let kinds = kinds.filter(|kind| !OF_THE_SYSTEM.contains(kind));
        let mut data: Vec<(u32, String)> = kinds.map(|kind| (kind, self.text(kind))).collect();
        for (flags, usual) in [(1, 0x1F), (2, 0x20), (8, 0x1006)] {
            let formats = self.formats(usual, |name, list| {
                // SAFETY: the list lasts for the whole call.
                unsafe { EnumDateFormatsExEx(note_with_number, name, flags, list) };
            });
            data.push((DATE_FORMATS + flags, formats));
        }
        for (flags, usual) in [(0, 0x1003), (2, 0x79)] {
            let formats = self.formats(usual, |name, list| {
                // SAFETY: same as above.
                unsafe { EnumTimeFormatsEx(note, name, flags, list) };
            });
            data.push((TIME_FORMATS + flags, formats));
        }
        for (first, target) in [
            (FIRST_MONTH, GENITIVE_MONTHS),
            (FIRST_SHORT_MONTH, SHORT_GENITIVE_MONTHS),
        ] {
            let months = (0..12).map(|month| {
                let text = self.text((first + month) | GENITIVE);
                (target + month, text)
            });
            data.extend(months);
        }
        data.extend([2, 4].map(|kind| (CALENDAR + kind, self.calendar(kind))));
        data
    }
}

/// The letters a font has, from its `cmap` table.
fn letters(font: &[u8]) -> Option<HashSet<char>> {
    let short =
        |at: usize| Some(u16::from_be_bytes(font.get(at..at + 2)?.try_into().ok()?) as usize);
    let long = |at: usize| Some(short(at)? << 16 | short(at + 2)?);
    let tables = (0..short(4)?).map(|index| 12 + index * 16);
    let mut maps = tables.filter(|&at| font.get(at..at + 4) == Some(b"cmap"));
    let start = long(maps.next()? + 8)?;
    let mut found = HashSet::new();
    for index in 0..short(start + 2)? {
        let table = start + long(start + 4 + index * 8 + 4)?;
        // The one with segments, which all of them have.
        if short(table)? != 4 {
            continue;
        }
        let size = short(table + 6)?;
        for at in (0..size).step_by(2) {
            let end = short(table + 14 + at)?;
            let first = short(table + 16 + size + at)?;
            let shift = short(table + 16 + size * 2 + at)?;
            let place = table + 16 + size * 3 + at;
            let offset = short(place)?;
            for code in first..=end {
                let glyph = match offset {
                    0 => (code + shift) & 0xFFFF,
                    _ => short(place + offset + (code - first) * 2).unwrap_or(0),
                };
                if glyph != 0 && code != 0xFFFF {
                    found.extend(char::from_u32(code as u32));
                }
            }
        }
    }
    Some(found)
}

/// The languages that are written with the letters of the font, and with the Gregorian calendar,
/// which is the only one of mi-os.
pub fn list(font: &[u8]) -> Result<String> {
    const FROM_WINDOWS: u32 = 1;
    const WITHOUT_NUMBER: u32 = 0x1000;
    const CALENDAR_KIND: u32 = 0x1009;
    const GREGORIAN: &str = "1";
    /// Of a language, without a country.
    const IS_NEUTRAL: u32 = 0x71;
    let letters = letters(font).ok_or("the font of the interface cannot be read")?;
    // Thin spaces, and marks of direction, are not drawn.
    let is_known = |c: char| letters.contains(&c) || c.is_whitespace() || !c.is_alphanumeric();
    let mut names: Vec<String> = Vec::new();
    // SAFETY: the list lasts for the whole call.
    unsafe {
        let list = (&raw mut names).cast();
        EnumSystemLocalesEx(note_with_number, FROM_WINDOWS, list, null());
    }
    let english = Language::new("en-US").data();
    let mut lines = String::new();
    for name in names {
        let language = Language::new(&name);
        let number = language.number();
        // Those with an underscore only sort in another way.
        let is_right = !name.contains('_')
            && !KNOWN.contains(&&*name)
            && language.text(IS_NEUTRAL) == "0"
            && ![0, WITHOUT_NUMBER].contains(&number)
            && language.text(CALENDAR_KIND) == GREGORIAN;
        if !is_right {
            continue;
        }
        let data = language.data();
        let is_written = |(kind, text): &(u32, String)| {
            // What is not used to write dates or numbers does not matter.
            !matches!(kind, 0x2A..=0x4F | 0x1F | 0x20 | 0x28 | 0x29 | 0x60..=0x66 | 0x14)
                || text.chars().all(is_known)
        };
        if !data.iter().all(is_written) {
            continue;
        }
        lines += &format!("{}\t{number:X}", language.name);
        for ((kind, text), (_, usual)) in data.iter().zip(&english) {
            if text != usual || ALWAYS.contains(kind) {
                let text = text.replace(['\t', '\n', '\r'], " ");
                lines += &format!("\t{kind:X}={text}");
            }
        }
        lines.push('\n');
    }
    match lines.is_empty() {
        true => Err("Windows does not say which languages there are".into()),
        false => Ok(lines),
    }
}
