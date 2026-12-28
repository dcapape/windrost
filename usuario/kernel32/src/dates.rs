//! Dates and times written as in the United States, the only language there is.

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

fn date_text(time: &SystemTime, picture: &str) -> String {
    fill(picture, |result, letter, count| {
        match (letter, count) {
            ('d', 1 | 2) => number(result, time.day, count),
            ('d', _) => {
                let name = DAYS[time.day_of_week as usize % 7];
                result.push_str(if count == 3 { &name[..3] } else { name });
            }
            ('M', 1 | 2) => number(result, time.month, count),
            ('M', _) => {
                let name = MONTHS[(time.month as usize - 1) % 12];
                result.push_str(if count == 3 { &name[..3] } else { name });
            }
            ('y', 1 | 2) => number(result, time.year % 100, count),
            ('y', _) => number(result, time.year, 4),
            ('g', _) => result.push_str("A.D."),
            _ => return false,
        }
        true
    })
}

fn time_text(time: &SystemTime, picture: &str) -> String {
    let twelve = (time.hour + 11) % 12 + 1;
    fill(picture, |result, letter, count| {
        let digits = count.min(2);
        match letter {
            'h' => number(result, twelve, digits),
            'H' => number(result, time.hour, digits),
            'm' => number(result, time.minute, digits),
            's' => number(result, time.second, digits),
            't' => {
                let half = if time.hour < 12 { "AM" } else { "PM" };
                result.push_str(&half[..digits]);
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

unsafe fn picture(format: *const u16, usual: &str) -> String {
    if format.is_null() {
        return usual.into();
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

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatW(
    _locale: u32,
    flags: u32,
    time: *const SystemTime,
    format: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    const LONG: u32 = 2;
    const YEAR_MONTH: u32 = 8;
    const MONTH_DAY: u32 = 0x10;
    let usual = match flags & (LONG | YEAR_MONTH | MONTH_DAY) {
        LONG => "dddd, MMMM d, yyyy",
        YEAR_MONTH => "MMMM yyyy",
        MONTH_DAY => "MMMM d",
        _ => "M/d/yyyy",
    };
    unsafe {
        let Some(mut time) = given(time) else {
            return fail(error::INVALID_PARAMETER);
        };
        // The day of the week is calculated: the one passed does not count.
        time.day_of_week = crate::time::day_of_week(&time);
        give(&date_text(&time, &picture(format, usual)), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatW(
    _locale: u32,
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
    let hour = if flags & FULL_DAY != 0 { "H" } else { "h" };
    let rest = match flags {
        _ if flags & NO_MINUTES != 0 => "",
        _ if flags & NO_SECONDS != 0 => ":mm",
        _ => ":mm:ss",
    };
    let marker = if flags & NO_MARKER != 0 { "" } else { " tt" };
    let usual = [hour, rest, marker].concat();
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
    let Some(time) = time.filter(|t| t.hour < 24 && t.minute < 60 && t.second < 60) else {
        return fail(error::INVALID_PARAMETER);
    };
    unsafe { give(&time_text(time, &picture(format, &usual)), target, size) }
}

/// Like the one not ending in `Ex`, with the language given by name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatEx(
    _locale: *const u16,
    flags: u32,
    time: *const SystemTime,
    format: *const u16,
    target: *mut u16,
    size: i32,
    _calendar: *const u16,
) -> i32 {
    unsafe { GetDateFormatW(0, flags, time, format, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatEx(
    _locale: *const u16,
    flags: u32,
    time: *const SystemTime,
    format: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { GetTimeFormatW(0, flags, time, format, target, size) }
}
