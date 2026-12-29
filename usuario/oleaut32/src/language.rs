//! The language numbers and dates are written and read in: the one given to the function and, if it
//! does not receive any, that of the user. Its data come from `kernel32`, with the changes of the
//! user.

use crate::{TlsAlloc, TlsGetValue, TlsSetValue};
use alloc::string::String;
use comun::date::{Date, UNITS_PER_DAY};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Data of a language (`LOCALE_…`).
pub const DIGITS: u32 = 0x11;
pub const DECIMAL: u32 = 0x0E;
pub const THOUSANDS: u32 = 0x0F;
pub const LEADING_ZERO: u32 = 0x12;
pub const NEGATIVE_ORDER: u32 = 0x1010;
pub const CURRENCY: u32 = 0x14;
pub const MONEY_DECIMAL: u32 = 0x16;
pub const MONEY_THOUSANDS: u32 = 0x17;
pub const MONEY_DIGITS: u32 = 0x19;
pub const MONEY_ORDER: u32 = 0x1B;
pub const MONEY_NEGATIVE_ORDER: u32 = 0x1C;
pub const DATE_SEPARATOR: u32 = 0x1D;
pub const TIME_SEPARATOR: u32 = 0x1E;
pub const SHORT_DATE: u32 = 0x1F;
pub const LONG_DATE: u32 = 0x20;
/// The number of the language, in hexadecimal: its last two digits are the same in all countries.
const OWN_NUMBER: u32 = 0x01;
/// Month, day and year; day, month and year; or year, month and day.
pub const DATE_ORDER: u32 = 0x21;
pub const MORNING: u32 = 0x28;
pub const AFTERNOON: u32 = 0x29;
pub const LONG_TIME: u32 = 0x1003;
pub const FIRST_DAY: u32 = 0x100C;
pub const FIRST_WEEK: u32 = 0x100D;
/// The first of the days, from Monday, and of the months.
const DAYS: u32 = 0x2A;
const SHORT_DAYS: u32 = 0x31;
const MONTHS: u32 = 0x38;
const SHORT_MONTHS: u32 = 0x44;
/// The name of a month when it goes with a day.
const GENITIVE: u32 = 0x1000_0000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocaleInfoW(language: u32, kind: u32, target: *mut u16, size: i32) -> i32;
}

const USER: u32 = 0x400;
static INDEX: AtomicU32 = AtomicU32::new(0);

pub fn start() {
    // SAFETY: it has no requirements.
    INDEX.store(unsafe { TlsAlloc() }, Relaxed);
}

/// Does something in a language, which is only for this thread.
pub fn with<T>(language: u32, action: impl FnOnce() -> T) -> T {
    let index = INDEX.load(Relaxed);
    // SAFETY: the index belongs to this DLL.
    let old = unsafe {
        let old = TlsGetValue(index);
        TlsSetValue(index, language.into());
        old
    };
    let result = action();
    // SAFETY: same as above.
    unsafe { TlsSetValue(index, old) };
    result
}

pub fn text(kind: u32) -> String {
    let mut text = [0; 128];
    // SAFETY: the index belongs to this DLL, and the room is given.
    let size = unsafe {
        let language = match TlsGetValue(INDEX.load(Relaxed)) as u32 {
            0 => USER,
            language => language,
        };
        GetLocaleInfoW(language, kind, text.as_mut_ptr(), text.len() as i32)
    };
    String::from_utf16_lossy(&text[..(size - 1).max(0) as usize])
}

pub fn number(kind: u32) -> usize {
    text(kind).parse().unwrap_or(0)
}

/// From Sunday, which is zero.
pub fn day_name(day: i64, is_short: bool) -> String {
    let first = if is_short { SHORT_DAYS } else { DAYS };
    text(first + (day + 6).rem_euclid(7) as u32)
}

/// From January, which is one.
pub fn month_name(month: i64, is_short: bool) -> String {
    let first = if is_short { SHORT_MONTHS } else { MONTHS };
    text(first + (month - 1).rem_euclid(12) as u32)
}

// --- Writing dates ---

/// Writes a date with a format of the language, such as `d 'de' MMMM`. The ones of `kernel32` do
/// not write those before 1601.
pub fn write_date(units: i64, format: &str) -> String {
    let date = Date::from_units(units);
    // 1 January 1601 was a Monday.
    let week_day = units.div_euclid(UNITS_PER_DAY) + 1;
    let has_day = pieces(format).any(|piece| matches!(piece, ('d', 1 | 2)));
    let mut text = String::new();
    for (letter, count) in pieces(format) {
        let number = match (letter, count) {
            // Windows only changes the narrow spaces of the formats, not those of the names.
            ('\u{202F}', _) => {
                text.push(' ');
                continue;
            }
            (letter, 0) => {
                text.push(letter);
                continue;
            }
            ('d', 1 | 2) => date.day,
            ('d', _) => {
                text.push_str(&day_name(week_day, count == 3));
                continue;
            }
            ('M', 1 | 2) => date.month,
            ('M', _) => {
                let first = if count == 3 { SHORT_MONTHS } else { MONTHS };
                let genitive = if has_day { GENITIVE } else { 0 };
                text.push_str(&self::text((first + date.month as u32 - 1) | genitive));
                continue;
            }
            ('y', 1 | 2) => date.year % 100,
            ('y', _) => date.year,
            ('h', _) => (date.hour + 11) % 12 + 1,
            ('H', _) => date.hour,
            ('m', _) => date.minute,
            ('s', _) => date.second,
            ('t', _) => {
                let half = half(date.hour);
                let letters = if count == 1 { 1 } else { usize::MAX };
                text.extend(half.chars().take(letters));
                continue;
            }
            ('g', _) => continue,
            (letter, _) => {
                text.push(letter);
                continue;
            }
        };
        text.push_str(&alloc::format!("{number:0count$}"));
    }
    // Without a name for the half of the day.
    text.trim_end().into()
}

/// How the morning or the afternoon is called.
pub fn half(hour: i64) -> String {
    text(if hour < 12 { MORNING } else { AFTERNOON })
}

/// The letters of a format that mean something, with how many times they appear, and the rest, one
/// by one, with a zero.
fn pieces(format: &str) -> impl Iterator<Item = (char, usize)> {
    let mut quoted = false;
    let mut rest = format;
    core::iter::from_fn(move || {
        loop {
            let first = rest.chars().next()?;
            if first == '\'' {
                quoted = !quoted;
                rest = &rest[1..];
                continue;
            }
            if quoted || !"dMyhHmstg".contains(first) {
                rest = &rest[first.len_utf8()..];
                return Some((first, 0));
            }
            let count = rest.chars().take_while(|&c| c == first).count();
            rest = &rest[count..];
            return Some((first, count));
        }
    })
}

// --- Reading them ---

/// Which month a word is, from one, without capitals and without points. As in Windows, only in this
/// language, and any other word is an error, even the days of the week. The names that go with a day
/// are only understood in Polish.
pub fn read_month(word: &str) -> Option<i64> {
    const POLISH: &str = "15";
    let has_genitive = text(OWN_NUMBER).ends_with(POLISH);
    let is_it = |kind: u32| {
        let name = text(kind).to_lowercase();
        let name = name.trim_end_matches('.');
        !name.is_empty() && (name == word || word.len() == 3 && name.starts_with(word))
    };
    let found = (0..12).find(|month| {
        let kinds = [MONTHS + month, SHORT_MONTHS + month];
        kinds.into_iter().any(is_it) || has_genitive && is_it((MONTHS + month) | GENITIVE)
    });
    Some(i64::from(found?) + 1)
}

/// With the names of the halves of the day in English, which may have points and spaces.
pub fn with_english_halves(source: &str) -> String {
    let mut lower = source.to_lowercase();
    for (kind, english) in [(MORNING, " am "), (AFTERNOON, " pm ")] {
        let own = text(kind).to_lowercase();
        // The usual ones are already understood.
        if own.chars().count() > 1 && !matches!(&*own, "am" | "pm") {
            lower = lower.replace(&own, english);
        }
    }
    lower
}

// --- Numbers ---

/// What separates the parts of a number.
pub struct Marks {
    pub decimal: String,
    pub thousands: String,
}

impl Marks {
    pub fn numbers() -> Self {
        Self {
            decimal: text(DECIMAL),
            thousands: text(THOUSANDS),
        }
    }

    pub fn money() -> Self {
        Self {
            decimal: text(MONEY_DECIMAL),
            thousands: text(MONEY_THOUSANDS),
        }
    }
}

/// How an amount of money is written, with `$` for its symbol and `n` for the number.
pub fn money_pictures() -> (&'static str, &'static str) {
    const POSITIVE: [&str; 4] = ["$n", "n$", "$ n", "n $"];
    const NEGATIVE: [&str; 16] = [
        "($n)", "-$n", "$-n", "$n-", "(n$)", "-n$", "n-$", "n$-", "-n $", "-$ n", "n $-", "$ n-",
        "$ -n", "n- $", "($ n)", "(n $)",
    ];
    let positive = POSITIVE.get(number(MONEY_ORDER));
    let negative = NEGATIVE.get(number(MONEY_NEGATIVE_ORDER));
    (positive.unwrap_or(&"$n"), negative.unwrap_or(&"-$n"))
}

/// Only what `needle` says, wherever it is, and without the spaces around it.
pub fn without<'a>(text: &'a str, needle: &str) -> &'a str {
    if needle.is_empty() {
        return text;
    }
    let text = text.strip_prefix(needle).unwrap_or(text).trim_start();
    text.strip_suffix(needle).unwrap_or(text).trim_end()
}
