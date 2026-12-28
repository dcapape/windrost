//! Las fechas de COM (`DATE`): los días que han pasado desde el 30 de diciembre de 1899 y,
//! como parte decimal, la hora. En las anteriores la hora no va en negativo: -1.25 son las
//! seis de la mañana del día 29.

use crate::{E_INVALIDARG, S_OK, TYPE_MISMATCH};
use alloc::string::String;
use alloc::vec::Vec;
use comun::date::{Date, UNITS_PER_DAY, UNITS_PER_SECOND};
use comun::zone::{SystemTime, week_day};

/// Días entre el 1 de enero de 1601 y el 30 de diciembre de 1899.
const START: i64 = 109_205;
/// Del 1 de enero del año 100 al 31 de diciembre de 9999.
const FIRST: f64 = -657_434.0;
const END: f64 = 2_958_466.0;
const DAY: i64 = 86_400;

/// Partes que no se quieren, al escribirla o al leerla.
const TIME_ONLY: u32 = 1;
const DATE_ONLY: u32 = 2;

pub fn is_date(value: f64) -> bool {
    value > FIRST - 1.0 && value < END
}

/// La fecha en las unidades de Windows, redondeada al segundo.
pub fn units(value: f64) -> Option<i64> {
    if !is_date(value) {
        return None;
    }
    let days = value as i64;
    let seconds = ((value - days as f64).abs() * DAY as f64 + 0.5) as i64;
    let units = (days + START) * UNITS_PER_DAY + seconds * UNITS_PER_SECOND;
    Some(units)
}

fn from_parts(date: Date) -> f64 {
    let units = date.to_units();
    let days = units.div_euclid(UNITS_PER_DAY) - START;
    let time = units.rem_euclid(UNITS_PER_DAY) as f64 / UNITS_PER_DAY as f64;
    match days < 0 {
        true => days as f64 - time,
        false => days as f64 + time,
    }
}

/// `None` si ese día no existe.
fn checked(date: Date) -> Option<Date> {
    in_range(date).filter(|date| Date::from_units(date.to_units()) == *date)
}

/// `None` si algún número no puede ser. El 30 de febrero vale: es el 1 o el 2 de marzo.
fn in_range(date: Date) -> Option<Date> {
    let Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = date;
    let valid = (100..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second);
    valid.then_some(date)
}

/// Los años de dos cifras: hasta el 49, de este siglo.
fn whole_year(year: i64) -> i64 {
    match year {
        0..=49 => year + 2000,
        50..=99 => year + 1900,
        _ => year,
    }
}

// --- Textos ---

pub fn text(value: f64, flags: u32) -> Result<String, i32> {
    let units = units(value).ok_or(E_INVALIDARG)?;
    let date = Date::from_units(units);
    let half = if date.hour < 12 { "AM" } else { "PM" };
    let hour = (date.hour + 11) % 12 + 1;
    let day = alloc::format!("{}/{}/{}", date.month, date.day, date.year);
    let time = alloc::format!("{hour}:{:02}:{:02} {half}", date.minute, date.second);
    // El día cero quiere decir que solo es una hora.
    let has_day = units.div_euclid(UNITS_PER_DAY) != START;
    let has_time = units.rem_euclid(UNITS_PER_DAY) != 0;
    Ok(match flags & (TIME_ONLY | DATE_ONLY) {
        TIME_ONLY => time,
        DATE_ONLY => day,
        _ if !has_day => time,
        _ if !has_time => day,
        _ => alloc::format!("{day} {time}"),
    })
}

/// Lee una fecha, una hora o las dos, en cualquier orden: `12/31/2026`, `2026-12-31`,
/// `31 Dec 2026`, `14:30`, `2:30:15 PM`…
pub fn parse(text: &str, flags: u32) -> Result<f64, i32> {
    let (mut day, mut time) = (None, None);
    read(text, &mut day, &mut time).ok_or(TYPE_MISMATCH)?;
    let start = Date {
        year: 1899,
        month: 12,
        day: 30,
        hour: 0,
        minute: 0,
        second: 0,
    };
    let mut date = match day {
        Some(day) if flags & TIME_ONLY == 0 => day,
        _ => start,
    };
    if let (Some([hour, minute, second]), 0) = (time, flags & DATE_ONLY) {
        (date.hour, date.minute, date.second) = (hour, minute, second);
    }
    Ok(from_parts(checked(date).ok_or(TYPE_MISMATCH)?))
}

enum Piece {
    Number(i64, usize),
    Word(String),
    Mark(char),
}

fn pieces(text: &str) -> Option<Vec<Piece>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let belongs = |c: char| match first {
            _ if first.is_ascii_digit() => c.is_ascii_digit(),
            _ if first.is_alphabetic() => c.is_alphabetic(),
            _ => false,
        };
        let end = rest.find(|c| !belongs(c)).unwrap_or(rest.len());
        let (piece, after) = rest.split_at(end.max(first.len_utf8()));
        rest = after;
        match first {
            _ if first.is_ascii_digit() => {
                found.push(Piece::Number(piece.parse().ok()?, piece.len()));
            }
            _ if first.is_alphabetic() => found.push(Piece::Word(piece.to_ascii_lowercase())),
            _ if first.is_whitespace() => {}
            _ => found.push(Piece::Mark(first)),
        }
    }
    Some(found)
}

fn read(text: &str, day: &mut Option<Date>, time: &mut Option<[i64; 3]>) -> Option<()> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let pieces = pieces(text)?;
    if let Some(Piece::Mark(_)) = pieces.first() {
        return None;
    }
    let mut numbers: Vec<(i64, usize)> = Vec::new();
    let mut month = None;
    let mut at = 0;
    while at < pieces.len() {
        match &pieces[at..] {
            // Una hora, con sus minutos y quizá los segundos.
            [
                Piece::Number(hour, _),
                Piece::Mark(':'),
                Piece::Number(minute, _),
                rest @ ..,
            ] => {
                let second = match rest {
                    [Piece::Mark(':'), Piece::Number(second, _), ..] => Some(*second),
                    _ => None,
                };
                at += if second.is_some() { 5 } else { 3 };
                let new = [*hour, *minute, second.unwrap_or(0)];
                if time.replace(new).is_some() {
                    return None;
                }
            }
            [Piece::Number(hour, _), Piece::Word(word), ..] if is_half(word) => {
                if time.replace([*hour, 0, 0]).is_some() {
                    return None;
                }
                at += 1;
            }
            [Piece::Word(word), ..] if is_half(word) => {
                let hour = &mut time.as_mut()?[0];
                match word.starts_with('p') {
                    _ if !(1..=12).contains(hour) => return None,
                    true if *hour < 12 => *hour += 12,
                    false if *hour == 12 => *hour = 0,
                    _ => {}
                }
                at += 1;
            }
            // Lo que separa la fecha de la hora en ISO 8601.
            [Piece::Word(word), ..] if word == "t" && !numbers.is_empty() => at += 1,
            [Piece::Word(word), ..] => {
                let mut names = MONTHS.iter();
                let found = names.position(|name| {
                    word == name || word.len() == 3 && name.starts_with(word.as_str())
                });
                if month.replace(found? as i64 + 1).is_some() {
                    return None;
                }
                at += 1;
            }
            [Piece::Number(number, length), ..] => {
                numbers.push((*number, *length));
                at += 1;
            }
            [Piece::Mark('/' | '-' | ',' | '.'), ..] => at += 1,
            _ => return None,
        }
    }
    if numbers.is_empty() && month.is_none() {
        return time.map(drop);
    }
    let is_year = |&(number, length): &(i64, usize)| length > 2 || number > 31;
    let this_year = crate::this_year();
    let (year, month, day_number) = match (month, &numbers[..]) {
        (Some(month), [only]) if is_year(only) => (only.0, month, 1),
        (Some(month), [only]) => (this_year, month, only.0),
        (Some(month), [first, second]) => match is_year(first) {
            true => (first.0, month, second.0),
            false => (second.0, month, first.0),
        },
        (None, [first, second]) => fix_order(this_year, first.0, second.0),
        (None, [first, second, third]) => match is_year(first) {
            true => fix_order(first.0, second.0, third.0),
            false => fix_order(third.0, first.0, second.0),
        },
        _ => return None,
    };
    *day = Some(Date {
        year: whole_year(year),
        month,
        day: day_number,
        hour: 0,
        minute: 0,
        second: 0,
    });
    Some(())
}

/// Primero va el mes, pero si no puede serlo es que es el día.
fn fix_order(year: i64, month: i64, day: i64) -> (i64, i64, i64) {
    match month > 12 && day <= 12 {
        true => (year, day, month),
        false => (year, month, day),
    }
}

fn is_half(word: &str) -> bool {
    matches!(word, "am" | "pm" | "a" | "p")
}

// --- Fechas por partes ---

fn to_system(units: i64) -> SystemTime {
    let date = Date::from_units(units);
    SystemTime {
        year: date.year as u16,
        month: date.month as u16,
        day_of_week: week_day(units),
        day: date.day as u16,
        hour: date.hour as u16,
        minute: date.minute as u16,
        second: date.second as u16,
        milliseconds: 0,
    }
}

fn from_system(time: &SystemTime) -> Option<Date> {
    in_range(Date {
        year: whole_year(time.year as i64),
        month: time.month as i64,
        day: time.day as i64,
        hour: time.hour as i64,
        minute: time.minute as i64,
        second: time.second as i64,
    })
}

pub unsafe extern "system" fn SystemTimeToVariantTime(
    time: *const SystemTime,
    target: *mut f64,
) -> i32 {
    match unsafe { from_system(&*time) } {
        Some(date) => {
            unsafe { *target = from_parts(date) };
            1
        }
        None => 0,
    }
}

pub unsafe extern "system" fn VariantTimeToSystemTime(value: f64, target: *mut SystemTime) -> i32 {
    match units(value) {
        Some(units) => {
            unsafe { *target = to_system(units) };
            1
        }
        None => 0,
    }
}

/// `UDATE`: la fecha y qué día del año es.
#[repr(C)]
pub struct Parts {
    time: SystemTime,
    day_of_year: u16,
}

pub unsafe extern "system" fn VarUdateFromDate(value: f64, _flags: u32, target: *mut Parts) -> i32 {
    let Some(units) = units(value) else {
        return E_INVALIDARG;
    };
    let first = Date {
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        ..Date::from_units(units)
    };
    let days = (units - first.to_units()) / UNITS_PER_DAY;
    unsafe {
        *target = Parts {
            time: to_system(units),
            day_of_year: days as u16 + 1,
        };
    }
    S_OK
}

pub unsafe extern "system" fn VarDateFromUdateEx(
    parts: *const Parts,
    _language: u32,
    flags: u32,
    target: *mut f64,
) -> i32 {
    unsafe { VarDateFromUdate(parts, flags, target) }
}

pub unsafe extern "system" fn VarDateFromUdate(
    parts: *const Parts,
    _flags: u32,
    target: *mut f64,
) -> i32 {
    match unsafe { from_system(&(*parts).time) } {
        Some(date) => {
            unsafe { *target = from_parts(date) };
            S_OK
        }
        None => E_INVALIDARG,
    }
}

/// Las fechas de MS-DOS: años desde 1980 y segundos de dos en dos.
pub unsafe extern "system" fn DosDateTimeToVariantTime(
    day: u16,
    time: u16,
    target: *mut f64,
) -> i32 {
    let date = checked(Date {
        year: 1980 + (day >> 9) as i64,
        month: (day >> 5 & 15) as i64,
        day: (day & 31) as i64,
        hour: (time >> 11) as i64,
        minute: (time >> 5 & 63) as i64,
        second: (time & 31) as i64 * 2,
    });
    match date {
        Some(date) => {
            unsafe { *target = from_parts(date) };
            1
        }
        None => 0,
    }
}

pub unsafe extern "system" fn VariantTimeToDosDateTime(
    value: f64,
    day: *mut u16,
    time: *mut u16,
) -> i32 {
    let Some(date) = units(value).map(Date::from_units) else {
        return 0;
    };
    if !(1980..=2099).contains(&date.year) {
        return 0;
    }
    unsafe {
        *day = ((date.year - 1980) << 9 | date.month << 5 | date.day) as u16;
        *time = (date.hour << 11 | date.minute << 5 | (date.second / 2)) as u16;
    }
    1
}
