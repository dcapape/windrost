//! Dates counted in a calendar (`CALDATETIME`), and what is known of each one. Only the Gregorian
//! one exists, which is also the answer for its variants in other languages.

use crate::regions::calendar_text;
use crate::time::SystemTime;
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const GREGORIAN: u32 = 1;
const TICKS_PER_SECOND: i64 = 10_000_000;
const TICKS_PER_DAY: i64 = 86_400 * TICKS_PER_SECOND;

/// `CALDATETIME`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Date {
    calendar: u32,
    era: u32,
    year: u32,
    month: u32,
    day: u32,
    week_day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    tick: u32,
}

impl Date {
    fn units(&self) -> Option<i64> {
        let time = SystemTime {
            year: self.year.try_into().ok()?,
            month: self.month.try_into().ok()?,
            day_of_week: 0,
            day: self.day.try_into().ok()?,
            hour: self.hour.try_into().ok()?,
            minute: self.minute.try_into().ok()?,
            second: self.second.try_into().ok()?,
            milliseconds: 0,
        };
        let fits = self.calendar == GREGORIAN && (self.tick as i64) < TICKS_PER_SECOND;
        Some(time.to_units().filter(|_| fits)? + self.tick as i64)
    }

    fn of(units: i64) -> Self {
        let time = SystemTime::from_units(units);
        Self {
            calendar: GREGORIAN,
            era: 1,
            year: time.year as u32,
            month: time.month as u32,
            day: time.day as u32,
            week_day: time.day_of_week as u32,
            hour: time.hour as u32,
            minute: time.minute as u32,
            second: time.second as u32,
            tick: (units % TICKS_PER_SECOND) as u32,
        }
    }
}

fn is_leap(year: u32) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}

fn days_in(year: u32, month: u32) -> u32 {
    match month {
        2 => 28 + is_leap(year) as u32,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertCalDateTimeToSystemTime(
    source: *const Date,
    target: *mut SystemTime,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(units) = source.as_ref().and_then(Date::units) else {
            return fail(error::INVALID_PARAMETER);
        };
        target.write(SystemTime::from_units(units));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSystemTimeToCalDateTime(
    source: *const SystemTime,
    calendar: u32,
    target: *mut Date,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        match source.as_ref().and_then(|time| time.to_units()) {
            Some(units) if calendar == GREGORIAN => target.write(Date::of(units)),
            _ => return fail(error::INVALID_PARAMETER),
        }
    }
    TRUE
}

/// Sets the corresponding day of the week.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateCalendarDayOfWeek(date: *mut Date) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(units) = date.as_ref().and_then(Date::units) else {
            return fail(error::INVALID_PARAMETER);
        };
        (*date).week_day = Date::of(units).week_day;
    }
    TRUE
}

/// Adds or subtracts. If the resulting month does not have that day, it stays on the last one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustCalendarDate(date: *mut Date, unit: u32, amount: i32) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some((now, units)) = date.as_ref().and_then(|date| Some((*date, date.units()?))) else {
            return fail(error::INVALID_PARAMETER);
        };
        let amount = amount as i64;
        let step = |size: i64| {
            let moved = units + amount * size;
            (moved >= 0).then_some(moved)
        };
        let months = |count: i64| {
            let all = now.year as i64 * 12 + now.month as i64 - 1 + count;
            let year = u32::try_from(all.div_euclid(12)).ok()?;
            let month = all.rem_euclid(12) as u32 + 1;
            let moved = Date {
                year,
                month,
                day: now.day.min(days_in(year, month)),
                ..now
            };
            moved.units()
        };
        // `CALDATETIME_DATEUNIT`: era, year, month, week, day, hour, minute, second and tick.
        let moved = match unit {
            0 if amount == 0 => Some(units),
            1 => months(amount * 12),
            2 => months(amount),
            3 => step(7 * TICKS_PER_DAY),
            4 => step(TICKS_PER_DAY),
            5 => step(3600 * TICKS_PER_SECOND),
            6 => step(60 * TICKS_PER_SECOND),
            7 => step(TICKS_PER_SECOND),
            8 => step(1),
            _ => None,
        };
        match moved {
            Some(moved) => date.write(Date::of(moved)),
            None => return fail(error::INVALID_PARAMETER),
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsCalendarLeapYear(calendar: u32, year: u32, _era: u32) -> Bool {
    match calendar {
        GREGORIAN => is_leap(year) as Bool,
        _ => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCalendarSupportedDateRange(
    calendar: u32,
    first: *mut Date,
    last: *mut Date,
) -> Bool {
    if calendar != GREGORIAN {
        return fail(error::INVALID_PARAMETER);
    }
    let end = Date {
        calendar,
        era: 1,
        year: 9999,
        month: 12,
        day: 31,
        week_day: 5,
        hour: 23,
        minute: 59,
        second: 59,
        tick: 9_999_999,
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        first.write(Date::of(0));
        last.write(end);
    }
    TRUE
}

/// Writes the date as the format says, like `GetDateFormatEx`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCalendarDateFormatEx(
    _locale: *const u16,
    flags: u32,
    date: *const Date,
    format: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(units) = date.as_ref().and_then(Date::units) else {
            return fail(error::INVALID_PARAMETER);
        };
        let time = SystemTime::from_units(units);
        crate::dates::GetDateFormatEx(ptr::null(), flags, &time, format, target, size, ptr::null())
    }
}

// --- Lists of formats ---

/// Which formats dates are written with, depending on what is requested (`DATE_SHORTDATE`…).
fn date_formats(flags: u32) -> Option<&'static [&'static str]> {
    Some(match flags {
        0 | 1 => &["M/d/yyyy", "M/d/yy", "MM/dd/yy", "MM/dd/yyyy", "yyyy-MM-dd"],
        2 => &["dddd, MMMM d, yyyy", "MMMM d, yyyy"],
        8 => &["MMMM yyyy"],
        _ => return None,
    })
}

fn time_formats(flags: u32) -> Option<&'static [&'static str]> {
    Some(match flags {
        0 => &["h:mm:ss tt", "hh:mm:ss tt", "H:mm:ss", "HH:mm:ss"],
        2 => &["h:mm tt", "hh:mm tt", "H:mm", "HH:mm"],
        _ => return None,
    })
}

/// Gives them one by one, until the program wants no more.
fn offer<T: From<u8>>(
    texts: Option<&[&str]>,
    units: impl Fn(&str) -> Vec<T>,
    mut callback: impl FnMut(*mut T) -> Bool,
) -> Bool {
    let Some(texts) = texts else {
        return fail(error::INVALID_FLAGS);
    };
    for text in texts {
        let mut text = units(text);
        text.push(T::from(0));
        if callback(text.as_mut_ptr()) == FALSE {
            break;
        }
    }
    TRUE
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn narrow(text: &str) -> Vec<u8> {
    String::from(text).into_bytes()
}

macro_rules! lists {
    ($($name:ident $formats:ident $units:ident $char:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            callback: Option<extern "system" fn(*mut $char) -> Bool>,
            _locale: u32,
            flags: u32,
        ) -> Bool {
            match callback {
                Some(callback) => offer($formats(flags), $units, |text| callback(text)),
                None => fail(error::INVALID_PARAMETER),
            }
        }
    )* };
}

lists! {
    EnumDateFormatsW date_formats wide u16;
    EnumDateFormatsA date_formats narrow u8;
    EnumTimeFormatsW time_formats wide u16;
    EnumTimeFormatsA time_formats narrow u8;
}

macro_rules! with_calendar {
    ($($dates:ident $facts:ident $units:ident $char:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $dates(
            callback: Option<extern "system" fn(*mut $char, u32) -> Bool>,
            _locale: u32,
            flags: u32,
        ) -> Bool {
            match callback {
                Some(callback) => {
                    offer(date_formats(flags), $units, |text| callback(text, GREGORIAN))
                }
                None => fail(error::INVALID_PARAMETER),
            }
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $facts(
            callback: Option<extern "system" fn(*mut $char, u32) -> Bool>,
            _locale: u32,
            _calendar: u32,
            kind: u32,
        ) -> Bool {
            let Some(callback) = callback else {
                return fail(error::INVALID_PARAMETER);
            };
            let text = calendar_text(kind);
            let text = text.as_ref().map(core::slice::from_ref);
            offer(text, $units, |text| callback(text, GREGORIAN))
        }
    )* };
}

with_calendar! {
    EnumDateFormatsExW EnumCalendarInfoExW wide u16;
    EnumDateFormatsExA EnumCalendarInfoExA narrow u8;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCalendarInfoA(
    _locale: u32,
    calendar: u32,
    kind: u32,
    target: *mut u8,
    size: i32,
    value: *mut u32,
) -> i32 {
    const AS_NUMBER: u32 = 0x2000_0000;
    // SAFETY: the caller guarantees it.
    unsafe {
        if kind & AS_NUMBER != 0 {
            let null = ptr::null_mut();
            return crate::regions::GetCalendarInfoW(0, calendar, kind, null, 0, value);
        }
        let Some(text) = calendar_text(kind) else {
            return fail(error::INVALID_FLAGS);
        };
        let text = [text.as_bytes(), &[0]].concat();
        crate::national::deliver(&text, target, size)
    }
}
