//! The languages dates, numbers and money can be written in, and the changes the user has made to
//! the formats. They are in the registry, in the same key as in Windows (`Control Panel\
//! International`), and until someone chooses, the formats are those of Spain, like the language.

use crate::dates::{DAYS, MONTHS};
use crate::file::Handle;
use crate::registry::{SWITCHES, read_formats, save_formats};
use crate::text::wide;
use crate::{Bool, TRUE, error, fail};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::language::{
    BETWEEN_FORMATS, CALENDAR, DATE_FORMATS, Entry, FILE, GENITIVE_MONTHS, SHORT_GENITIVE_MONTHS,
    TIME_FORMATS, entries,
};
use comun::user::Lock;
use core::sync::atomic::Ordering;

#[derive(Clone, Copy, PartialEq)]
pub enum Language {
    English,
    Spanish,
    /// One of the list of languages.
    Listed(&'static Entry<'static>),
}

/// The ones of the list, once someone has asked for one. They stay until the program ends.
static LISTED: Lock<Option<&'static [Entry<'static>]>> = Lock::new(None);

fn listed() -> &'static [Entry<'static>] {
    let mut listed = LISTED.lock();
    if let Some(all) = *listed {
        return all;
    }
    let whole = |text: &str, is_all: bool| is_all.then(|| text.to_string());
    let Some(text) = crate::zone::read_lines(FILE, whole) else {
        return &[];
    };
    let all: Vec<_> = entries(text.leak()).collect();
    listed.insert(all.leak())
}

/// The first bits of the number are the language, and the rest the country.
const JUST_LANGUAGE: u32 = 0x3FF;

impl Language {
    /// The one of the texts of windrost.
    pub const SYSTEM: Self = Self::Spanish;

    /// The list is not read until one of its languages is wanted.
    pub fn all() -> impl Iterator<Item = Self> {
        let known = [Self::Spanish, Self::English].into_iter();
        let others = core::iter::once_with(listed).flatten();
        known.chain(others.map(Self::Listed))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::English => "en-US",
            Self::Spanish => "es-ES",
            Self::Listed(entry) => entry.name,
        }
    }

    pub fn number(self) -> u32 {
        match self {
            Self::English => 0x409,
            Self::Spanish => 0xC0A,
            Self::Listed(entry) => entry.number,
        }
    }

    /// By its name, or only by the language, without the country.
    pub fn by_name(name: &str) -> Option<Self> {
        if let Some(found) = Self::all().find(|own| own.name().eq_ignore_ascii_case(name)) {
            return Some(found);
        }
        let is_country = |language: &Self| {
            let own = language.name();
            let start = own.get(..name.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(name))
                && own.as_bytes()[name.len()] == b'-'
        };
        if name.is_empty() {
            return None;
        }
        // The main country has number one, except in Spanish, which goes first here.
        let is_main = |language: &Self| language.number() >> 10 == 1;
        let mut countries = Self::all().filter(is_country);
        let first = countries.next()?;
        if first == Self::Spanish || is_main(&first) {
            return Some(first);
        }
        countries.find(is_main).or(Some(first))
    }

    /// The one that most resembles the one requested, such as French for that of a country that is
    /// not here.
    pub fn closest(name: &str) -> Option<Self> {
        let mut name = name;
        loop {
            if let Some(found) = Self::by_name(name) {
                return Some(found);
            }
            (name, _) = name.rsplit_once('-')?;
        }
    }

    pub fn by_number(number: u32) -> Option<Self> {
        match number {
            0x409 | 0x9 => Some(Self::English),
            // Also the one with the traditional order.
            0xC0A | 0x40A | 0xA => Some(Self::Spanish),
            _ => {
                // Without a country, the main one.
                let wanted = match number {
                    ..=JUST_LANGUAGE => number | 0x400,
                    _ => number,
                };
                let mut all = listed().iter();
                all.find(|entry| entry.number == wanted).map(Self::Listed)
            }
        }
    }

    /// The formats it offers for dates, depending on what is requested (`DATE_SHORTDATE`…), with
    /// the usual one first.
    pub fn date_formats(self, flags: u32) -> Option<Vec<&'static str>> {
        let flags = flags & !NO_CHANGES;
        let formats: &[_] = match (self, flags) {
            (Self::Listed(entry), _) => {
                // The usual ones are the short ones.
                let kind = DATE_FORMATS + flags.max(1);
                return entry
                    .get(kind)
                    .map(split)
                    .or_else(|| Self::English.date_formats(flags));
            }
            (Self::English, 0 | 1) => {
                &["M/d/yyyy", "M/d/yy", "MM/dd/yy", "MM/dd/yyyy", "yyyy-MM-dd"]
            }
            (Self::English, 2) => &["dddd, MMMM d, yyyy", "MMMM d, yyyy"],
            (Self::English, 8) => &["MMMM yyyy"],
            (Self::Spanish, 0 | 1) => {
                &["dd/MM/yyyy", "dd/MM/yy", "d/M/yy", "dd-MM-yy", "yyyy-MM-dd"]
            }
            (Self::Spanish, 2) => &["dddd, d 'de' MMMM 'de' yyyy", "d 'de' MMMM 'de' yyyy"],
            (Self::Spanish, 8) => &["MMMM 'de' yyyy"],
            _ => return None,
        };
        Some(formats.into())
    }

    /// And for times, with seconds or without them.
    pub fn time_formats(self, flags: u32) -> Option<Vec<&'static str>> {
        let flags = flags & !NO_CHANGES;
        let formats: &[_] = match (self, flags) {
            (Self::Listed(entry), _) => {
                let formats = entry.get(TIME_FORMATS + flags).map(split);
                return formats.or_else(|| Self::English.time_formats(flags));
            }
            (Self::English, 0) => &["h:mm:ss tt", "hh:mm:ss tt", "H:mm:ss", "HH:mm:ss"],
            (Self::English, 2) => &["h:mm tt", "hh:mm tt", "H:mm", "HH:mm"],
            (Self::Spanish, 0) => &["H:mm:ss", "HH:mm:ss", "h:mm:ss tt", "hh:mm:ss tt"],
            (Self::Spanish, 2) => &["H:mm", "HH:mm", "h:mm tt", "hh:mm tt"],
            _ => return None,
        };
        Some(formats.into())
    }

    /// One of its data (`LOCALE_…`, or those of `comun/src/language.rs`), without the changes of
    /// the user.
    pub fn data(self, kind: u32) -> Option<&'static str> {
        match self {
            Self::English => english(kind),
            Self::Spanish => spanish(kind),
            Self::Listed(entry) => entry.get(kind).or_else(|| english(kind)),
        }
    }

    /// The name of a month, from zero, which in some languages changes if it goes with a day.
    pub fn month(self, month: u32, is_short: bool, with_day: bool) -> Option<&'static str> {
        let (usual, genitive) = match is_short {
            true => (0x44, SHORT_GENITIVE_MONTHS),
            false => (0x38, GENITIVE_MONTHS),
        };
        if let (Self::Listed(entry), true) = (self, with_day)
            && let Some(name) = entry.get(genitive + month)
        {
            return Some(name);
        }
        self.data(usual + month)
    }
}

fn split(formats: &'static str) -> Vec<&'static str> {
    formats.split(BETWEEN_FORMATS).collect()
}

/// The names of the days and the months, which go one after another: the days from Monday.
fn from_list<const SIZE: usize>(
    kind: u32,
    first: u32,
    names: &[&'static str; SIZE],
) -> Option<&'static str> {
    names.get(kind.checked_sub(first)? as usize).copied()
}

const SPANISH_DAYS: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];
const SPANISH_MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

fn english(kind: u32) -> Option<&'static str> {
    Some(match kind {
        0x01 | 0x09 => "0409",
        0x02 => "Inglés (Estados Unidos)",
        0x03 => "ENU",
        0x04 => "English",
        0x05 | 0x0A => "1", // the phone prefix
        0x06 => "Estados Unidos",
        0x08 => "United States",
        0x07 => "USA",
        0x0B => "437",
        0x0C => ",",
        0x0D => "1", // non-metric measurements
        0x0E => ".",
        0x0F => ",",
        0x10 => "3;0",
        0x11 => "2",
        0x12 => "1",
        0x13 => "0123456789",
        0x14 => "$",
        0x15 => "USD",
        0x16 => ".",
        0x17 => ",",
        0x18 => "3;0",
        0x19 | 0x1A => "2", // decimals of money
        0x1B | 0x1C => "0", // the symbol goes first, and what is owed, in parentheses
        0x1D => "/",
        0x1E => ":",
        0x1F => "M/d/yyyy",
        0x20 => "dddd, MMMM d, yyyy",
        0x21 | 0x23 => "0", // the month first, and 12 hours
        0x22 | 0x24 => "1",
        0x25..=0x27 => "0", // no leading zeros
        0x28 => "AM",
        0x29 => "PM",
        0x2A..=0x2F => DAYS[kind as usize - 0x29],
        0x30 => DAYS[0],
        0x31..=0x37 => {
            const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            return from_list(kind, 0x31, &NAMES);
        }
        0x38..=0x43 => return from_list(kind, 0x38, &MONTHS),
        0x44..=0x4F => {
            const NAMES: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            return from_list(kind, 0x44, &NAMES);
        }
        0x50 => "",
        0x51 => "-",
        0x52 => "3",
        0x53 | 0x55 | 0x57 => "0",
        0x54 | 0x56 => "1",
        0x59 => "en",
        0x5A => "US",
        0x5B => "244",
        0x5C => "en-US",
        0x5D => "h:mm:ss",
        0x60..=0x66 => {
            const NAMES: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
            return from_list(kind, 0x60, &NAMES);
        }
        0x67 => "eng",
        0x68 => "USA",
        0x69 => "NaN",
        0x6A => "∞",
        0x6B => "-∞",
        0x6C => "Latn;",
        0x6D => "en",
        0x6E | 0x7B => "en-US",
        0x6F => "Inglés",
        0x70 | 0x71 => "0", // left to right, and of a country
        0x72 | 0x73 => "English (United States)",
        0x74 | 0x75 => "1",
        0x76 => "%",
        0x77 => "‰",
        0x78 => "MMMM d",
        0x79 => "h:mm tt",
        0x7A => "ENG ",
        0x7C => "dddd, MMMM d",
        0x1001 => "English",
        0x1002 => "United States",
        0x1003 => "h:mm:ss tt",
        0x1004 => "65001",
        0x1005 => "0",
        0x1006 => "MMMM yyyy",
        0x1007 | 0x1008 => "US Dollar",
        0x1009 | 0x100A => "1", // Gregorian calendar and letter paper
        0x100B => "0",
        0x100C => "6", // the week starts on Sunday
        0x100D => "0", // the first one is that of January 1
        0x100E | 0x100F => "",
        0x1010 => "1",
        0x1011 => "10000",
        0x1012 => "037",
        0x1013 => "Default",
        0x1014 => "1",
        CALENDAR_NAME => "Gregorian Calendar",
        ERA => "A.D.",
        _ => return None,
    })
}

/// Only what is not as in English.
fn spanish(kind: u32) -> Option<&'static str> {
    Some(match kind {
        0x01 | 0x09 => "0c0a",
        0x02 => "Español (España)",
        0x03 => "ESN",
        0x04 => "español",
        0x05 | 0x0A => "34",
        0x06 | 0x08 => "España",
        0x07 => "ESP",
        0x0B => "850",
        0x0C => ";",
        0x0D => "0",
        0x0E | 0x16 => ",",
        0x0F | 0x17 => ".",
        0x14 => "€",
        0x15 => "EUR",
        0x1B => "3", // the symbol goes last, after a space
        0x1C => "8",
        0x1F => "dd/MM/yyyy",
        0x20 => "dddd, d 'de' MMMM 'de' yyyy",
        0x21 | 0x23 => "1", // the day first, and 24 hours
        0x26 | 0x27 => "1",
        0x28 => "a. m.",
        0x29 => "p. m.",
        0x2A..=0x30 => return from_list(kind, 0x2A, &SPANISH_DAYS),
        0x31..=0x37 => {
            const NAMES: [&str; 7] = ["lun.", "mar.", "mié.", "jue.", "vie.", "sáb.", "dom."];
            return from_list(kind, 0x31, &NAMES);
        }
        0x38..=0x43 => return from_list(kind, 0x38, &SPANISH_MONTHS),
        0x44..=0x4F => {
            const NAMES: [&str; 12] = [
                "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.",
                "nov.", "dic.",
            ];
            return from_list(kind, 0x44, &NAMES);
        }
        0x52 | 0x53 => "1",
        0x54 | 0x56 => "0",
        0x55 | 0x57 => "1",
        0x59 | 0x6D => "es",
        0x5A => "ES",
        0x5B => "217",
        0x5C | 0x6E | 0x7B => "es-ES",
        0x5D => "H:mm:ss",
        0x60..=0x66 => {
            const NAMES: [&str; 7] = ["lu", "ma", "mi", "ju", "vi", "sá", "do"];
            return from_list(kind, 0x60, &NAMES);
        }
        0x67 => "spa",
        0x68 => "ESP",
        0x6F => "Español",
        0x72 => "Spanish (Spain)",
        0x73 => "español (España)",
        0x74 | 0x75 => "0",
        0x78 => "d 'de' MMMM",
        0x79 => "H:mm",
        0x7A => "ESP ",
        0x7C => "dddd, d 'de' MMMM",
        0x1001 => "Spanish",
        0x1002 => "Spain",
        0x1003 => "H:mm:ss",
        0x1006 => "MMMM 'de' yyyy",
        0x1007 => "Euro",
        0x1008 => "euro",
        0x100A => "9", // A4
        0x100C => "0", // the week starts on Monday
        0x100D => "2", // the first one is the first with four days
        0x1012 => "20284",
        CALENDAR_NAME => "calendario gregoriano",
        ERA => "d. C.",
        _ => return english(kind),
    })
}

/// What the user can change: the number of the piece of data, the name of its value in the registry
/// and how long it can be. If it is a number, up to which.
const CHANGEABLE: [(u32, &str, Limit); 32] = [
    (0x0C, "sList", Limit::Length(3)),
    (0x0D, "iMeasure", Limit::Number(1)),
    (0x0E, "sDecimal", Limit::Length(3)),
    (0x0F, "sThousand", Limit::Length(3)),
    (0x10, "sGrouping", Limit::Length(9)),
    (0x11, "iDigits", Limit::Number(9)),
    (0x12, "iLZero", Limit::Number(1)),
    (0x13, "sNativeDigits", Limit::Length(10)),
    (0x14, "sCurrency", Limit::Length(12)),
    (0x16, "sMonDecimalSep", Limit::Length(3)),
    (0x17, "sMonThousandSep", Limit::Length(3)),
    (0x18, "sMonGrouping", Limit::Length(9)),
    (0x19, "iCurrDigits", Limit::Number(9)),
    (0x1B, "iCurrency", Limit::Number(3)),
    (0x1C, "iNegCurr", Limit::Number(15)),
    (SHORT_DATE, "sShortDate", Limit::Length(79)),
    (LONG_DATE, "sLongDate", Limit::Length(79)),
    (MORNING, "s1159", Limit::Length(14)),
    (AFTERNOON, "s2359", Limit::Length(14)),
    (0x50, "sPositiveSign", Limit::Length(4)),
    (0x51, "sNegativeSign", Limit::Length(4)),
    (SHORT_TIME, "sShortTime", Limit::Length(79)),
    (LONG_TIME, "sTimeFormat", Limit::Length(79)),
    (YEAR_MONTH, "sYearMonth", Limit::Length(79)),
    (0x1009, "iCalendarType", Limit::Number(1)),
    (0x100A, "iPaperSize", Limit::Number(118)),
    (0x100C, "iFirstDayOfWeek", Limit::Number(6)),
    (0x100D, "iFirstWeekOfYear", Limit::Number(2)),
    (0x1010, "iNegNumber", Limit::Number(4)),
    (0x1014, "NumShape", Limit::Number(2)),
    // These two are not data of a language, and `SetLocaleInfoW` does not accept them.
    (LANGUAGE, "LocaleName", Limit::Length(84)),
    (NATION, r"Geo\Nation", Limit::Length(9)),
];

const LANGUAGE: u32 = u32::MAX;
const NATION: u32 = u32::MAX - 1;

#[derive(Clone, Copy)]
enum Limit {
    Length(usize),
    Number(u32),
}

impl Limit {
    fn accepts(self, text: &str) -> bool {
        match self {
            Self::Length(most) => text.encode_utf16().count() <= most,
            Self::Number(most) => text.parse::<u32>().is_ok_and(|number| number <= most),
        }
    }
}

pub const SHORT_DATE: u32 = 0x1F;
pub const LONG_DATE: u32 = 0x20;
pub const MORNING: u32 = 0x28;
pub const AFTERNOON: u32 = 0x29;
pub const MONTH_DAY: u32 = 0x78;
pub const SHORT_TIME: u32 = 0x79;
pub const LONG_TIME: u32 = 0x1003;
pub const YEAR_MONTH: u32 = 0x1006;
pub const NEGATIVE_SIGN: u32 = 0x51;
/// What is written with a day may have another name (`LOCALE_RETURN_GENITIVE_NAMES`).
pub const GENITIVE: u32 = 0x1000_0000;
/// The name of the calendar, and that of its era.
pub const CALENDAR_NAME: u32 = CALENDAR + 2;
pub const ERA: u32 = CALENDAR + 4;

/// `LOCALE_NOUSEROVERRIDE`: without the changes of the user.
pub const NO_CHANGES: u32 = 0x8000_0000;

// --- What the user has chosen ---

struct Cache {
    values: Vec<(u32, String)>,
    /// It is signaled on any change to the registry.
    changed: Handle,
    /// `SWITCHES` then.
    switches: u32,
}

static CACHE: Lock<Option<Cache>> = Lock::new(None);

/// A piece of data changed by the user. It is only read again if something has changed in the
/// registry.
fn chosen(kind: u32) -> Option<String> {
    const WAIT_TIMEOUT: u32 = 258;
    let mut cache = CACHE.lock();
    let is_current = cache.as_ref().is_some_and(|cache| {
        cache.switches == SWITCHES.load(Ordering::Relaxed)
            && crate::sync::WaitForSingleObject(cache.changed.0, 0) == WAIT_TIMEOUT
    });
    if !is_current {
        let names = CHANGEABLE.map(|(_, name, _)| name);
        // Without a registry, whatever is known.
        if let Ok((found, changed)) = read_formats(&names) {
            let values = CHANGEABLE.iter().zip(found);
            let values = values.filter_map(|((kind, _, limit), text)| {
                Some((*kind, text.filter(|text| limit.accepts(text))?))
            });
            *cache = Some(Cache {
                values: values.collect(),
                changed,
                switches: SWITCHES.load(Ordering::Relaxed),
            });
        }
    }
    let values = &cache.as_ref()?.values;
    let (_, text) = values.iter().find(|(known, _)| *known == kind)?;
    Some(text.clone())
}

/// The language of the formats of the user.
pub fn user_language() -> Language {
    let name = chosen(LANGUAGE);
    name.and_then(|name| Language::by_name(&name))
        .unwrap_or(Language::SYSTEM)
}

/// The number of the country of the user.
pub fn user_nation() -> i32 {
    const SPAIN: i32 = 217;
    let number = chosen(NATION).and_then(|number| number.parse().ok());
    number.unwrap_or(SPAIN)
}

pub fn set_user_nation(number: i32, name: &str) -> Result<(), u32> {
    save_formats(&[
        (r"Geo\Nation", Some(&number.to_string())),
        ("Geo\\Name", Some(name)),
    ])
}

// --- The language given to a function ---

#[derive(Clone, Copy)]
pub struct Locale {
    pub language: Language,
    /// With the changes of the user, which only count for their language.
    changed: bool,
}

impl Locale {
    pub fn user() -> Self {
        Self {
            language: user_language(),
            changed: true,
        }
    }

    fn of(language: Language) -> Self {
        Self {
            language,
            changed: language == user_language(),
        }
    }

    pub fn by_number(number: u32) -> Option<Self> {
        match number {
            // The neutral one, those of the user and the system, and the ones without a number.
            0 | 0x400 | 0x800 | 0xC00 | 0x1000 => Some(Self::user()),
            // The one of no language is like English.
            0x7F => Some(Self {
                language: Language::English,
                changed: false,
            }),
            // Only the language, without how it is sorted.
            _ => Language::by_number(number & 0xFFFF).map(Self::of),
        }
    }

    /// The ones that are not here are written as in English.
    pub fn by_number_or_english(number: u32) -> Self {
        Self::by_number(number).unwrap_or(Self {
            language: Language::English,
            changed: false,
        })
    }

    pub unsafe fn by_name(name: *const u16) -> Option<Self> {
        if name.is_null() {
            return Some(Self::user());
        }
        let name = String::from_utf16_lossy(unsafe { wide(name) });
        match &*name {
            "" => Self::by_number(0x7F),
            "!x-sys-default-locale" => Some(Self::user()),
            _ => Language::by_name(&name).map(Self::of),
        }
    }

    /// A piece of data. The high bit of `kind` asks for it without the changes of the user.
    pub fn text(self, kind: u32) -> Option<String> {
        let number = kind & 0xFFFF;
        if self.changed && kind & NO_CHANGES == 0 {
            if let Some(text) = chosen(number) {
                return Some(text);
            }
            if let Some(text) = derived(number) {
                return Some(text);
            }
        }
        // From there on they are not from Windows.
        if number >= DATE_FORMATS {
            return None;
        }
        let genitive = match number {
            0x38..=0x43 if kind & GENITIVE != 0 => self.language.month(number - 0x38, false, true),
            0x44..=0x4F if kind & GENITIVE != 0 => self.language.month(number - 0x44, true, true),
            _ => None,
        };
        let text = genitive.or_else(|| self.language.data(number));
        text.map(str::to_string)
    }

    /// The number the text starts with, or zero.
    pub fn number(self, kind: u32) -> u32 {
        let text = self.text(kind).unwrap_or_default();
        text.parse().unwrap_or(0)
    }
}

/// The data that repeats what a format says, when the user has changed that format.
fn derived(kind: u32) -> Option<String> {
    let format = |kind| {
        // What is between quotes does not count.
        let format = chosen(kind)?;
        Some(format.split('\'').step_by(2).collect::<String>())
    };
    let separator = |format: &str| {
        let after = format.trim_start_matches(|c: char| c.is_alphabetic());
        let end = after.find(|c: char| c.is_alphabetic());
        String::from(&after[..end.unwrap_or(after.len())])
    };
    let yes = |yes: bool| String::from(if yes { "1" } else { "0" });
    Some(match kind {
        0x1D => separator(&format(SHORT_DATE)?),
        0x1E => separator(&format(LONG_TIME)?),
        0x21 => {
            let format = format(SHORT_DATE)?;
            let order = ["M", "d", "y"]
                .iter()
                .position(|&part| format.starts_with(part));
            order.unwrap_or(0).to_string()
        }
        0x23 => yes(format(LONG_TIME)?.contains('H')),
        0x24 => yes(format(SHORT_DATE)?.contains("yyy")),
        0x25 => {
            let format = format(LONG_TIME)?;
            yes(format.contains("HH") || format.contains("hh"))
        }
        0x26 => yes(format(SHORT_DATE)?.contains("dd")),
        0x27 => yes(format(SHORT_DATE)?.contains("MM")),
        0x1005 => yes(format(LONG_TIME)?.starts_with('t')),
        _ => return None,
    })
}

// --- Changing them ---

unsafe fn change(locale: Option<Locale>, kind: u32, text: Option<String>) -> Bool {
    let Some((text, _)) = text.zip(locale) else {
        return fail(error::INVALID_PARAMETER);
    };
    let wanted = kind & 0xFFFF;
    let known = CHANGEABLE.iter().find(|(kind, ..)| *kind == wanted);
    let Some((_, name, limit)) = known else {
        return fail(error::INVALID_FLAGS);
    };
    if !limit.accepts(&text) {
        return fail(error::INVALID_PARAMETER);
    }
    // The number goes with the name.
    let number = (wanted == LANGUAGE)
        .then(|| Language::by_name(&text))
        .flatten()
        .map(|language| crate::locale_numbers::as_text(language.number()));
    let mut changes = alloc::vec![(*name, Some(&*text))];
    if let Some(number) = &number {
        changes.push(("Locale", Some(number)));
    }
    match save_formats(&changes) {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

/// Whatever the language given, what changes is the formats of the user.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetLocaleInfoW(locale: u32, kind: u32, text: *const u16) -> Bool {
    unsafe {
        let text = (!text.is_null()).then(|| String::from_utf16_lossy(wide(text)));
        change(Locale::by_number(locale), kind, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetLocaleInfoA(locale: u32, kind: u32, text: *const u8) -> Bool {
    unsafe {
        let text = (!text.is_null()).then(|| {
            let mut text = crate::text::to_wide(text);
            text.pop();
            String::from_utf16_lossy(&text)
        });
        change(Locale::by_number(locale), kind, text)
    }
}

/// Chooses the language of the formats, and leaves them as that language has them. In Windows only
/// its own settings can do it, so this one has a name of its own. The settings window of windrost looks
/// for it by name: without it, it does not offer to change the language.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSetUserLocale(name: *const u16) -> Bool {
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    let Some(language) = Language::by_name(&name) else {
        return fail(error::INVALID_PARAMETER);
    };
    let number = crate::locale_numbers::as_text(language.number());
    // The country is chosen separately.
    let changes: Vec<_> = CHANGEABLE
        .iter()
        .filter(|(_, name, _)| !name.starts_with("Geo"))
        .map(|&(kind, name, _)| (name, (kind == LANGUAGE).then(|| language.name())))
        .chain([("Locale", Some(&*number))])
        .collect();
    match save_formats(&changes) {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}
