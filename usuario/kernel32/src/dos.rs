//! Fechas como las guardaba MS-DOS, que son las de los archivos ZIP: dos números de 16
//! bits, con los segundos de dos en dos y los años desde 1980.

use crate::time::SystemTime;
use crate::{Bool, FALSE, TRUE, error, fail};

const FIRST_YEAR: u16 = 1980;
const LAST_YEAR: u16 = FIRST_YEAR + 127;
/// Dos segundos, en las unidades de Windows.
const STEP: i64 = 20_000_000;

/// Un segundo impar pasa al par siguiente.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToDosDateTime(
    time: *const i64,
    date: *mut u16,
    hour: *mut u16,
) -> Bool {
    // SAFETY: lo garantiza quien llama. Un `FILETIME` puede no estar alineado a ocho.
    let units = unsafe { time.read_unaligned() };
    let rounded = match units.checked_add(STEP - 1) {
        Some(units) if units > 0 => units / STEP * STEP,
        _ => return fail(error::INVALID_PARAMETER),
    };
    let time = SystemTime::from_units(rounded);
    if !(FIRST_YEAR..=LAST_YEAR).contains(&time.year) {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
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
            // SAFETY: lo garantiza quien llama.
            unsafe { time.write_unaligned(units) };
            TRUE
        }
        None => {
            fail(error::INVALID_PARAMETER);
            FALSE
        }
    }
}
