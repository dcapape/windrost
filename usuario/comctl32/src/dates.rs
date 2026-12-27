//! Fechas del calendario y del selector: cuentas con días y los nombres del idioma.

use crate::native::GetLocaleInfoW;
use alloc::vec::Vec;
use comun::date::{Date, UNITS_PER_DAY};

/// `SYSTEMTIME`: año, mes, día de la semana (0, domingo), día, hora, minuto, segundo y
/// milésimas.
pub type SystemTime = [u16; 8];

/// Los días que admiten los controles: del 14 de septiembre de 1752, cuando los ingleses
/// cambiaron de calendario, al último de 9999.
pub const FIRST_DAY: i32 = 55_408;
pub const LAST_DAY: i32 = 3_067_670;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
}

pub fn now() -> SystemTime {
    let mut time = [0; 8];
    // SAFETY: el puntero es válido.
    unsafe { GetLocalTime(&mut time) };
    time
}

/// Días desde el 1 de enero de 1601, que fue lunes.
pub fn day_of(year: i32, month: i32, day: i32) -> i32 {
    let date = Date {
        year: year.into(),
        month: month.into(),
        day: day.into(),
        hour: 0,
        minute: 0,
        second: 0,
    };
    date.to_units().div_euclid(UNITS_PER_DAY) as i32
}

/// Año, mes y día.
pub fn date_of(day: i32) -> (i32, i32, i32) {
    let date = Date::from_units(day as i64 * UNITS_PER_DAY);
    (date.year as i32, date.month as i32, date.day as i32)
}

/// De 0, lunes, a 6, domingo.
pub fn weekday(day: i32) -> i32 {
    day.rem_euclid(7)
}

pub fn month_length(year: i32, month: i32) -> i32 {
    let next = match month {
        12 => day_of(year + 1, 1, 1),
        _ => day_of(year, month + 1, 1),
    };
    next - day_of(year, month, 1)
}

pub fn is_valid(time: &SystemTime) -> bool {
    let [year, month, _, day, hour, minute, second, thousandth] = time.map(i32::from);
    (1601..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=month_length(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
        && thousandth < 1000
}

/// El día de una fecha, sin la hora.
pub fn day_in(time: &SystemTime) -> i32 {
    day_of(time[0].into(), time[1].into(), time[3].into())
}

/// La misma hora en otro día.
pub fn with_day(time: &SystemTime, day: i32) -> SystemTime {
    let (year, month, date) = date_of(day);
    let mut time = *time;
    time[0] = year as u16;
    time[1] = month as u16;
    time[2] = ((weekday(day) + 1) % 7) as u16;
    time[3] = date as u16;
    time
}

pub fn from_day(day: i32) -> SystemTime {
    with_day(&[0; 8], day)
}

/// Datos del idioma (`GetLocaleInfo`).
pub mod locale {
    pub const SHORT_DATE: u32 = 0x1F;
    pub const LONG_DATE: u32 = 0x20;
    pub const MORNING: u32 = 0x28;
    pub const AFTERNOON: u32 = 0x29;
    pub const DAYS: u32 = 0x2A;
    pub const SHORT_DAYS: u32 = 0x31;
    pub const MONTHS: u32 = 0x38;
    pub const SHORT_MONTHS: u32 = 0x44;
    pub const SHORTEST_DAYS: u32 = 0x60;
    pub const TIME: u32 = 0x1003;
    pub const FIRST_DAY: u32 = 0x100C;
    pub const FIRST_WEEK: u32 = 0x100D;
}

pub fn info(kind: u32) -> Vec<u16> {
    const USER: u32 = 0x400;
    let mut text = [0u16; 128];
    // SAFETY: cabe lo que se dice.
    let count = unsafe { GetLocaleInfoW(USER, kind, text.as_mut_ptr(), 128) };
    text[..(count - 1).max(0) as usize].to_vec()
}

/// Un dato del idioma que es una cifra.
pub fn digit(kind: u32) -> i32 {
    let first = info(kind).first().copied();
    first.map_or(0, |unit| unit as i32 - b'0' as i32)
}

/// Escribe una fecha según un formato de Windows, sin mirar las letras que no son de fechas.
pub fn written(day: i32, pattern: &[u16]) -> Vec<u16> {
    let time = from_day(day);
    let mut text = Vec::new();
    for piece in pieces(pattern) {
        match piece {
            Piece::Text(literal) => text.extend(literal),
            Piece::Field(letter, count) => text.extend(field(&time, letter, count)),
        }
    }
    text
}

/// Un trozo de un formato.
#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    Text(Vec<u16>),
    /// Una letra de las que se cambian por algo, y cuántas veces seguidas.
    Field(u8, usize),
}

pub fn pieces(pattern: &[u16]) -> Vec<Piece> {
    const QUOTE: u16 = b'\'' as u16;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut literal = Vec::new();
    let mut at = 0;
    while at < pattern.len() {
        let unit = pattern[at];
        if unit == QUOTE {
            at += 1;
            while at < pattern.len() {
                match (pattern[at], pattern.get(at + 1)) {
                    // Dos seguidas son una comilla.
                    (QUOTE, Some(&QUOTE)) => at += 1,
                    (QUOTE, _) => break,
                    _ => {}
                }
                literal.push(pattern[at]);
                at += 1;
            }
            at += 1;
            continue;
        }
        if !b"dMyhHmstX".iter().any(|&letter| letter as u16 == unit) {
            literal.push(unit);
            at += 1;
            continue;
        }
        if !literal.is_empty() {
            pieces.push(Piece::Text(core::mem::take(&mut literal)));
        }
        let rest = &pattern[at..];
        let count = rest.iter().take_while(|&&other| other == unit).count();
        pieces.push(Piece::Field(unit as u8, count));
        at += count;
    }
    if !literal.is_empty() {
        pieces.push(Piece::Text(literal));
    }
    pieces
}

/// Lo que se ve de una fecha en un trozo del formato.
pub fn field(time: &SystemTime, letter: u8, count: usize) -> Vec<u16> {
    let [year, month, weekday, day, hour, minute, second, _] = time.map(u32::from);
    // En los nombres, el lunes es el primero.
    let weekday = (weekday + 6) % 7;
    let number = match (letter, count) {
        (b'd', 3) => return info(locale::SHORT_DAYS + weekday),
        (b'd', 4..) => return info(locale::DAYS + weekday),
        (b'M', 3) => return info(locale::SHORT_MONTHS + month - 1),
        (b'M', 4..) => return info(locale::MONTHS + month - 1),
        (b't', _) => {
            let text = info(match hour < 12 {
                true => locale::MORNING,
                false => locale::AFTERNOON,
            });
            let count = if count == 1 { 1 } else { text.len() };
            return text.into_iter().take(count).collect();
        }
        (b'y', 1 | 2) => year % 100,
        (b'y', _) => year,
        (b'd', _) => day,
        (b'M', _) => month,
        (b'h', _) => (hour + 11) % 12 + 1,
        (b'H', _) => hour,
        (b'm', _) => minute,
        _ => second,
    };
    let digits = if letter == b'y' && count > 2 {
        4
    } else {
        count
    };
    alloc::format!("{number:0digits$}").encode_utf16().collect()
}
