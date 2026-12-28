//! Las fechas de HTTP: `Sun, 06 Nov 1994 08:49:37 GMT`.

use super::{error, finish};
use crate::text::{put, units, wide};
use crate::words::from_narrow;
use alloc::string::String;

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub week_day: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub ms: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn FileTimeToSystemTime(time: *const u64, target: *mut SystemTime) -> i32;
    fn GetSystemTimeAsFileTime(target: *mut u64);
    fn SystemTimeToFileTime(time: *const SystemTime, target: *mut u64) -> i32;
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub fn now() -> u64 {
    let mut now = 0;
    // SAFETY: escribe un número.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    now
}

/// Vale también con guiones y con el año de dos cifras, como se escribía antes.
pub fn parse_parts(text: &str) -> Option<SystemTime> {
    let mut time = SystemTime::default();
    let separators = |c: char| c == ' ' || c == ',' || c == '-' || c == '\t';
    for word in text.split(separators).filter(|word| !word.is_empty()) {
        let month = |name: &&str| word.len() >= 3 && word[..3].eq_ignore_ascii_case(name);
        if word.contains(':') {
            let mut parts = word.split(':').map(|part| part.parse::<u16>().ok());
            time.hour = parts.next()??;
            time.minute = parts.next()??;
            time.second = parts.next().flatten().unwrap_or(0);
        } else if let Ok(number) = word.parse::<u16>() {
            match () {
                _ if time.day == 0 => time.day = number,
                _ if time.year == 0 => {
                    time.year = match number {
                        0..70 => number + 2000,
                        70..100 => number + 1900,
                        _ => number,
                    }
                }
                _ => {}
            }
        } else if word.is_ascii()
            && let Some(at) = MONTHS.iter().position(month)
        {
            time.month = at as u16 + 1;
        }
    }
    (time.day != 0 && time.month != 0 && time.year != 0).then_some(())?;
    // De ida y vuelta, para saber el día de la semana y que la fecha existe.
    let mut whole = 0;
    // SAFETY: las dos escriben en variables de aquí.
    unsafe {
        if SystemTimeToFileTime(&time, &mut whole) == 0
            || FileTimeToSystemTime(&whole, &mut time) == 0
        {
            return None;
        }
    }
    Some(time)
}

pub fn parse(text: &str) -> Option<u64> {
    let time = parse_parts(text)?;
    let mut whole = 0;
    // SAFETY: escribe en una variable de aquí.
    (unsafe { SystemTimeToFileTime(&time, &mut whole) } != 0).then_some(whole)
}

fn write(time: &SystemTime) -> Option<String> {
    let day = DAYS.get(time.week_day as usize)?;
    let month = MONTHS.get((time.month as usize).checked_sub(1)?)?;
    let SystemTime {
        year,
        hour,
        minute,
        second,
        ..
    } = time;
    let number = time.day;
    Some(alloc::format!(
        "{day}, {number:02} {month} {year:04} {hour:02}:{minute:02}:{second:02} GMT"
    ))
}

/// Con el nulo caben en 30.
const SIZE: u32 = 30;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetTimeFromSystemTimeW(
    time: *const SystemTime,
    _format: u32,
    target: *mut u16,
    size: u32,
) -> i32 {
    unsafe {
        let text = time.as_ref().and_then(write);
        match text.filter(|_| !target.is_null()) {
            None => finish(Err(error::INVALID_PARAMETER)),
            // `size` va en bytes.
            Some(_) if size < SIZE * 2 => finish(Err(error::INSUFFICIENT_BUFFER)),
            Some(text) => {
                put(target, &wide(&text));
                finish(Ok(()))
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetTimeFromSystemTimeA(
    time: *const SystemTime,
    _format: u32,
    target: *mut u8,
    size: u32,
) -> i32 {
    unsafe {
        let text = time.as_ref().and_then(write);
        match text.filter(|_| !target.is_null()) {
            None => finish(Err(error::INVALID_PARAMETER)),
            Some(_) if size < SIZE => finish(Err(error::INSUFFICIENT_BUFFER)),
            Some(text) => {
                target.copy_from_nonoverlapping(text.as_ptr(), text.len());
                *target.add(text.len()) = 0;
                finish(Ok(()))
            }
        }
    }
}

/// Sin letra detrás es la de textos de un byte.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetTimeFromSystemTime(
    time: *const SystemTime,
    format: u32,
    target: *mut u8,
    size: u32,
) -> i32 {
    unsafe { InternetTimeFromSystemTimeA(time, format, target, size) }
}

/// Lo que no se entiende es ahora mismo.
unsafe fn read(text: &[u16], target: *mut SystemTime) -> i32 {
    let text = String::from_utf16_lossy(text);
    unsafe {
        if target.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        match parse_parts(&text) {
            Some(time) => *target = time,
            None => _ = FileTimeToSystemTime(&now(), target),
        }
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetTimeToSystemTimeW(
    text: *const u16,
    target: *mut SystemTime,
    _reserved: u32,
) -> i32 {
    unsafe { read(units(text), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetTimeToSystemTimeA(
    text: *const u8,
    target: *mut SystemTime,
    _reserved: u32,
) -> i32 {
    unsafe { read(&from_narrow(text), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetTimeToSystemTime(
    text: *const u8,
    target: *mut SystemTime,
    reserved: u32,
) -> i32 {
    unsafe { InternetTimeToSystemTimeA(text, target, reserved) }
}
