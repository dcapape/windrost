//! Dates as MS-DOS stored them, which are those of ZIP files: two 16-bit numbers, with the seconds
//! two by two and the years since 1980.

use crate::time::SystemTime;
use crate::{Bool, FALSE, TRUE, error, fail};

const FIRST_YEAR: u16 = 1980;
const LAST_YEAR: u16 = FIRST_YEAR + 127;
/// Two seconds, in Windows units.
const STEP: i64 = 20_000_000;

/// An odd second goes to the next even one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToDosDateTime(
    time: *const i64,
    date: *mut u16,
    hour: *mut u16,
) -> Bool {
    // SAFETY: guaranteed by the caller. A `FILETIME` may not be aligned to eight.
    let units = unsafe { time.read_unaligned() };
    let rounded = match units.checked_add(STEP - 1) {
        Some(units) if units > 0 => units / STEP * STEP,
        _ => return fail(error::INVALID_PARAMETER),
    };
    let time = SystemTime::from_units(rounded);
    if !(FIRST_YEAR..=LAST_YEAR).contains(&time.year) {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *date = (time.year - FIRST_YEAR) << 9 | time.month << 5 | time.day;
        *hour = time.hour << 11 | time.minute << 5 | (time.second / 2);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DosDateTimeToFileTime(date: u16, hour: u16, time: *mut i64) -> Bool {
    let found = SystemTime {
        year: FIRST_YEAR + (date >> 9),
        month: date >> 5 & 15,
        day_of_week: 0,
        day: date & 31,
        hour: hour >> 11,
        minute: hour >> 5 & 63,
        second: (hour & 31) * 2,
        milliseconds: 0,
    };
    match found.to_units() {
        Some(units) => {
            // SAFETY: the caller guarantees it.
            unsafe { time.write_unaligned(units) };
            TRUE
        }
        None => {
            fail(error::INVALID_PARAMETER);
            FALSE
        }
    }
}
