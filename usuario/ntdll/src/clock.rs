//! Dates: in units of 100 ns since 1601, in parts, and in seconds since 1970 or since 1980.

use comun::date::{Date, UNITS_PER_DAY, UNITS_PER_SECOND};

const TO_1970: i64 = 11_644_473_600;
const TO_1980: i64 = 11_960_006_400;

/// `TIME_FIELDS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Fields {
    year: i16,
    month: i16,
    day: i16,
    hour: i16,
    minute: i16,
    second: i16,
    milliseconds: i16,
    /// From Sunday, which is zero.
    weekday: i16,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTimeToTimeFields(time: *const i64, target: *mut Fields) {
    unsafe {
        let time = *time;
        let date = Date::from_units(time);
        *target = Fields {
            year: date.year as i16,
            month: date.month as i16,
            day: date.day as i16,
            hour: date.hour as i16,
            minute: date.minute as i16,
            second: date.second as i16,
            milliseconds: (time.rem_euclid(UNITS_PER_SECOND) / 10_000) as i16,
            // The first day of 1601 was a Monday.
            weekday: (time.div_euclid(UNITS_PER_DAY) + 1).rem_euclid(7) as i16,
        };
    }
}

/// The day of the week is not looked at. Zero if there is no such date.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTimeFieldsToTime(fields: *const Fields, target: *mut i64) -> u8 {
    let fields = unsafe { *fields };
    let is_valid = fields.year >= 1601
        && (1..=12).contains(&fields.month)
        && (1..=31).contains(&fields.day)
        && (0..24).contains(&fields.hour)
        && (0..60).contains(&fields.minute)
        && (0..60).contains(&fields.second)
        && (0..1000).contains(&fields.milliseconds);
    if !is_valid {
        return 0;
    }
    let date = Date {
        year: fields.year.into(),
        month: fields.month.into(),
        day: fields.day.into(),
        hour: fields.hour.into(),
        minute: fields.minute.into(),
        second: fields.second.into(),
    };
    let units = date.to_units();
    // The 30th of February would be another day.
    if Date::from_units(units) != date {
        return 0;
    }
    unsafe { *target = units + i64::from(fields.milliseconds) * 10_000 };
    1
}

/// Since midnight, or in days if there are more.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTimeToElapsedTimeFields(time: *const i64, target: *mut Fields) {
    unsafe {
        let time = *time;
        let seconds = time / UNITS_PER_SECOND;
        *target = Fields {
            year: 0,
            month: 0,
            day: (seconds / 86_400) as i16,
            hour: (seconds / 3600 % 24) as i16,
            minute: (seconds / 60 % 60) as i16,
            second: (seconds % 60) as i16,
            milliseconds: (time % UNITS_PER_SECOND / 10_000) as i16,
            weekday: 0,
        };
    }
}

macro_rules! seconds {
    ($($start:ident: $to:ident $from:ident;)*) => { $(
        /// Zero if it does not fit in 32 bits.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $to(time: *const i64, target: *mut u32) -> u8 {
            unsafe {
                match u32::try_from((*time).div_euclid(UNITS_PER_SECOND) - $start) {
                    Ok(seconds) => *target = seconds,
                    Err(_) => return 0,
                }
            }
            1
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $from(seconds: u32, target: *mut i64) {
            unsafe { *target = (i64::from(seconds) + $start) * UNITS_PER_SECOND };
        }
    )* };
}

seconds! {
    TO_1970: RtlTimeToSecondsSince1970 RtlSecondsSince1970ToTime;
    TO_1980: RtlTimeToSecondsSince1980 RtlSecondsSince1980ToTime;
}

/// When a change of time happens. Without a year, the day is which one of those of its weekday it
/// is in the month, and five is the last one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCutoverTimeToSystemTime(
    cutover: *const Fields,
    target: *mut i64,
    now: *const i64,
    is_this_year: u8,
) -> u8 {
    let rule = unsafe { *cutover };
    if rule.year != 0 {
        return unsafe { RtlTimeFieldsToTime(cutover, target) };
    }
    if !(1..=5).contains(&rule.day) || !(0..7).contains(&rule.weekday) {
        return 0;
    }
    let now = unsafe { *now };
    let mut today = rule;
    unsafe { RtlTimeToTimeFields(&now, &mut today) };
    for year in [today.year, today.year + 1] {
        let mut date = Fields {
            year,
            day: 1,
            ..rule
        };
        let mut time = 0;
        if unsafe { RtlTimeFieldsToTime(&date, &mut time) } == 0 {
            return 0;
        }
        unsafe { RtlTimeToTimeFields(&time, &mut date) };
        let mut day = 1 + (rule.weekday - date.weekday).rem_euclid(7) + (rule.day - 1) * 7;
        // The fifth one may not exist.
        loop {
            date.day = day;
            if unsafe { RtlTimeFieldsToTime(&date, &mut time) } != 0 {
                break;
            }
            day -= 7;
        }
        if is_this_year != 0 || time >= now {
            unsafe { *target = time };
            return 1;
        }
    }
    0
}
