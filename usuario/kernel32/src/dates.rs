//! Dates and times written with the formats of a language (see `locale.rs`).

use crate::locale::{self, Language, Locale};
use crate::text::copy_text;
use crate::time::{GetLocalTime, SystemTime, SystemTimeToFileTime};
use crate::{FALSE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::mem::MaybeUninit;

pub const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Replaces each group of equal letters in a format with what `field` says, which receives the
/// letter and how many there are. What is between single quotes is copied as is.
fn fill(picture: &str, field: impl Fn(&mut String, char, usize) -> bool) -> String {
    let mut result = String::new();
    let mut rest = picture.chars().peekable();
    let mut quoted = false;
    while let Some(c) = rest.next() {
        if c == '\'' {
            // Two in a row inside a text are a real quote.
            if quoted && rest.next_if_eq(&'\'').is_some() {
                result.push('\'');
            } else {
                quoted = !quoted;
            }
            continue;
        }
        if quoted {
            result.push(c);
            continue;
        }
        let mut count = 1;
        while rest.next_if_eq(&c).is_some() {
            count += 1;
        }
        if !field(&mut result, c, count) {
            result.extend(core::iter::repeat_n(c, count));
        }
    }
    result
}

fn number(result: &mut String, value: u16, digits: usize) {
    let _ = write!(result, "{value:0digits$}");
}

/// Whether a format has the number of the day.
fn has_day(picture: &str) -> bool {
    let mut parts = picture.split('\'').step_by(2);
    parts.any(|part| {
        let mut runs = part.split(|c| c != 'd');
        runs.any(|run| matches!(run.len(), 1 | 2))
    })
}

fn date_text(language: Language, time: &SystemTime, picture: &str) -> String {
    let with_day = has_day(picture);
    fill(picture, |result, letter, count| {
        match (letter, count) {
            ('d', 1 | 2) => number(result, time.day, count),
            ('d', _) => {
                let first = if count == 3 { 0x31 } else { 0x2A };
                // They are kept from Monday.
                let day = (u32::from(time.day_of_week) + 6) % 7;
                result.push_str(language.data(first + day).unwrap_or_default());
            }
            ('M', 1 | 2) => number(result, time.month, count),
            ('M', _) => {
                let month = (u32::from(time.month) - 1) % 12;
                let name = language.month(month, count == 3, with_day);
                result.push_str(name.unwrap_or_default());
            }
            ('y', 1 | 2) => number(result, time.year % 100, count),
            ('y', _) => number(result, time.year, 4),
            ('g', _) => result.push_str(language.data(locale::ERA).unwrap_or_default()),
            _ => return false,
        }
        true
    })
}

/// `halves` is how the morning and the afternoon are called.
fn time_text(halves: &[String; 2], time: &SystemTime, picture: &str) -> String {
    let twelve = (time.hour + 11) % 12 + 1;
    fill(picture, |result, letter, count| {
        let digits = count.min(2);
        match letter {
            'h' => number(result, twelve, digits),
            'H' => number(result, time.hour, digits),
            'm' => number(result, time.minute, digits),
            's' => number(result, time.second, digits),
            't' => {
                let half = &halves[usize::from(time.hour >= 12)];
                match count {
                    1 => result.extend(half.chars().next()),
                    _ => result.push_str(half),
                }
            }
            _ => return false,
        }
        true
    })
}

/// The requested date or the current one. `None` if it does not exist.
unsafe fn given(time: *const SystemTime) -> Option<SystemTime> {
    if time.is_null() {
        let mut now = MaybeUninit::uninit();
        // SAFETY: `GetLocalTime` fills it in entirely.
        return Some(unsafe {
            GetLocalTime(now.as_mut_ptr());
            now.assume_init()
        });
    }
    let mut units = 0;
    unsafe { (SystemTimeToFileTime(time, &mut units) != FALSE).then(|| *time) }
}

unsafe fn picture(format: *const u16, usual: impl FnOnce() -> Option<String>) -> String {
    if format.is_null() {
        return usual().unwrap_or_default();
    }
    let length = unsafe { crate::text::lstrlenW(format) } as usize;
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(format, length) })
}

/// Copies the text with its null and returns its size. With size zero, it only measures it.
unsafe fn give(text: &str, target: *mut u16, size: i32) -> i32 {
    let text: Vec<u16> = text.encode_utf16().collect();
    let needed = text.len() as i32 + 1;
    if size == 0 {
        return needed;
    }
    if size < needed {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { copy_text(&text, target, size as u32) };
    needed
}

/// A format without the fields of those letters, nor what separates them from what comes before.
fn without(picture: &str, letters: &str) -> String {
    let mut result = String::new();
    let (mut between, mut quoted) = (String::new(), false);
    for c in picture.chars() {
        quoted ^= c == '\'';
        if quoted || !c.is_ascii_alphabetic() {
            between.push(c);
        } else if letters.contains(c) {
            between.clear();
        } else {
            result.push_str(&between);
            between.clear();
            result.push(c);
        }
    }
    // At the start there is nothing to separate from.
    let result = result + &between;
    String::from(result.trim())
}

unsafe fn write_date(
    locale: Option<Locale>,
    flags: u32,
    time: *const SystemTime,
    format: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    const LONG: u32 = 2;
    const YEAR_MONTH: u32 = 8;
    const MONTH_DAY: u32 = 0x10;
    let kind = match flags & (LONG | YEAR_MONTH | MONTH_DAY) {
        LONG => locale::LONG_DATE,
        YEAR_MONTH => locale::YEAR_MONTH,
        MONTH_DAY => locale::MONTH_DAY,
        _ => locale::SHORT_DATE,
    };
    unsafe {
        let Some((locale, mut time)) = locale.zip(given(time)) else {
            return fail(error::INVALID_PARAMETER);
        };
        // The day of the week is calculated: the one passed does not count.
        time.day_of_week = crate::time::day_of_week(&time);
        let picture = picture(format, || locale.text(kind | flags & locale::NO_CHANGES));
        give(&date_text(locale.language, &time, &picture), target, size)
    }
}

unsafe fn write_time(
    locale: Option<Locale>,
    flags: u32,
    time: *const SystemTime,
    format: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    const NO_MINUTES: u32 = 1;
    const NO_SECONDS: u32 = 2;
    const NO_MARKER: u32 = 4;
    const FULL_DAY: u32 = 8;
    // Only the time matters: the date may not exist.
    let now;
    let time = unsafe {
        if time.is_null() {
            now = given(time);
            now.as_ref()
        } else {
            time.as_ref()
        }
    };
    let time = time.filter(|t| t.hour < 24 && t.minute < 60 && t.second < 60);
    let Some((locale, time)) = locale.zip(time) else {
        return fail(error::INVALID_PARAMETER);
    };
    let text = |kind| locale.text(kind | flags & locale::NO_CHANGES);
    let usual = || {
        let mut picture = match flags & (NO_MINUTES | NO_SECONDS) {
            NO_SECONDS => text(locale::SHORT_TIME)?,
            _ => text(locale::LONG_TIME)?,
        };
        if flags & NO_MINUTES != 0 {
            picture = without(&picture, "ms");
        }
        if flags & NO_MARKER != 0 {
            picture = without(&picture, "t");
        }
        if flags & FULL_DAY != 0 {
            picture = picture.replace('h', "H");
        }
        Some(picture)
    };
    let halves = [locale::MORNING, locale::AFTERNOON].map(|kind| text(kind).unwrap_or_default());
    unsafe {
        give(
            &time_text(&halves, time, &picture(format, usual)),
            target,
            size,
        )
    }
}

macro_rules! by_language {
    ($($number:ident $name:ident $write:ident ($($calendar:ident)?);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $number(
            locale: u32,
            flags: u32,
            time: *const SystemTime,
            format: *const u16,
            target: *mut u16,
            size: i32,
        ) -> i32 {
            let locale = Some(Locale::by_number_or_english(locale));
            unsafe { $write(locale, flags, time, format, target, size) }
        }

        /// The same, with the language given by name.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            locale: *const u16,
            flags: u32,
            time: *const SystemTime,
            format: *const u16,
            target: *mut u16,
            size: i32,
            $($calendar: *const u16,)?
        ) -> i32 {
            unsafe { $write(Locale::by_name(locale), flags, time, format, target, size) }
        }
    )* };
}

by_language! {
    GetDateFormatW GetDateFormatEx write_date (_calendar);
    GetTimeFormatW GetTimeFormatEx write_time ();
}
