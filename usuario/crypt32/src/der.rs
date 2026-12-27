//! Lo justo para trocear los certificados y lo que llevan dentro, y para escribir trozos
//! nuevos. La comprobación no sale de aquí: `webpki` lee el certificado por su cuenta.

use alloc::string::String;
use alloc::vec::Vec;
use comun::date::Date;
use core::fmt::Write;

pub const BOOLEAN: u8 = 0x01;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const OID: u8 = 0x06;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const ENUMERATED: u8 = 0x0A;
pub const UTF8_STRING: u8 = 0x0C;
pub const PRINTABLE_STRING: u8 = 0x13;
pub const IA5_STRING: u8 = 0x16;
pub const TWO_BYTE_STRING: u8 = 0x1E;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;
/// Un campo opcional que solo se distingue por su número.
pub const CONTEXT: u8 = 0x80;
pub const CONTEXT_WRAPPER: u8 = 0xA0;
/// Los campos opcionales de un certificado: `[0]`, `[1]`…
pub const VERSION: u8 = 0xA0;
pub const ISSUER_ID: u8 = 0x81;
pub const SUBJECT_ID: u8 = 0x82;
pub const EXTENSIONS: u8 = 0xA3;

/// Lo que queda por leer.
#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);

/// Un elemento entero y solo su contenido.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub tag: u8,
    pub whole: &'a [u8],
    pub content: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn next(&mut self) -> Option<Item<'a>> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (length, rest) = match first {
            0..=0x7F => (first as usize, rest),
            0x81..=0x84 => {
                let (bytes, rest) = rest.split_at_checked(first as usize - 0x80)?;
                let length = bytes.iter().fold(0, |all, &byte| all << 8 | byte as usize);
                (length, rest)
            }
            // Sin longitud (0x80) no es DER.
            _ => return None,
        };
        let (content, rest) = rest.split_at_checked(length)?;
        let whole = &self.0[..self.0.len() - rest.len()];
        self.0 = rest;
        Some(Item {
            tag,
            whole,
            content,
        })
    }

    pub fn expect(&mut self, tag: u8) -> Option<Item<'a>> {
        self.next().filter(|item| item.tag == tag)
    }

    /// Si lo que sigue no es de ese tipo, lo deja sin leer.
    pub fn optional(&mut self, tag: u8) -> Option<Item<'a>> {
        match self.0.first() {
            Some(&next) if next == tag => self.next(),
            _ => None,
        }
    }
}

/// `2.5.29.17`, con un nulo al final.
pub fn oid_to_text(oid: &[u8]) -> Option<String> {
    let mut text = String::new();
    let mut value: u128 = 0;
    for &byte in oid {
        value = value.checked_mul(128)? | (byte & 0x7F) as u128;
        if byte & 0x80 != 0 {
            continue;
        }
        if text.is_empty() {
            // El primero lleva dentro los dos primeros números.
            let first = (value / 40).min(2);
            write!(text, "{first}.{}", value - first * 40).ok()?;
        } else {
            write!(text, ".{value}").ok()?;
        }
        value = 0;
    }
    text.push('\0');
    Some(text)
}

pub fn oid_from_text(text: &str) -> Option<Vec<u8>> {
    let mut numbers = text.split('.').map(|number| number.parse::<u128>().ok());
    let (first, second) = (numbers.next()??, numbers.next()??);
    if first > 2 || first < 2 && second > 39 {
        return None;
    }
    let mut oid = Vec::new();
    let joined = second.checked_add(first * 40);
    for number in core::iter::once(joined).chain(numbers) {
        let number = number?;
        let groups = (128 - number.leading_zeros()).div_ceil(7).max(1);
        for group in (0..groups).rev() {
            let more = if group > 0 { 0x80 } else { 0 };
            oid.push((number >> (group * 7)) as u8 & 0x7F | more);
        }
    }
    Some(oid)
}

/// `UTCTime` o `GeneralizedTime`, en las unidades de Windows.
pub fn time(item: Item) -> Option<i64> {
    let digits = item.content.strip_suffix(b"Z")?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number = |digits: &[u8]| {
        digits
            .iter()
            .fold(0, |all, &d| all * 10 + (d - b'0') as i64)
    };
    let (year, rest) = match (item.tag, digits.len()) {
        (UTC_TIME, 12) => match number(&digits[..2]) {
            year @ 50.. => (1900 + year, &digits[2..]),
            year => (2000 + year, &digits[2..]),
        },
        (GENERALIZED_TIME, 14) => (number(&digits[..4]), &digits[4..]),
        _ => return None,
    };
    let part = |index: usize| number(&rest[index * 2..][..2]);
    let date = Date {
        year,
        month: part(0),
        day: part(1),
        hour: part(2),
        minute: part(3),
        second: part(4),
    };
    ((1..=12).contains(&date.month) && (1..=31).contains(&date.day)).then(|| date.to_units())
}

/// Un elemento, con los trozos seguidos de su contenido.
pub fn item(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let size: usize = parts.iter().map(|part| part.len()).sum();
    let mut whole = [tag].to_vec();
    match size {
        0..=0x7F => whole.push(size as u8),
        _ => {
            let bytes = size.to_be_bytes();
            let first = bytes.iter().position(|&byte| byte != 0).unwrap_or(0);
            whole.push(0x80 | (bytes.len() - first) as u8);
            whole.extend(&bytes[first..]);
        }
    }
    parts.iter().for_each(|part| whole.extend(*part));
    whole
}

/// Un número sin signo, del byte más importante al menos importante.
pub fn unsigned(number: &[u8]) -> Vec<u8> {
    let first = number.iter().position(|&byte| byte != 0);
    let number = &number[first.unwrap_or(number.len())..];
    match number.first() {
        Some(0..=0x7F) => item(INTEGER, &[number]),
        // Con el primer bit puesto parecería negativo.
        _ => item(INTEGER, &[&[0], number]),
    }
}

/// Los elementos que hay dentro de otro, uno detrás de otro.
pub fn elements<'a>(content: &'a [u8]) -> impl Iterator<Item = Item<'a>> {
    let mut reader = Reader(content);
    core::iter::from_fn(move || reader.next())
}

/// Una fecha, como manda el formato: hasta 2049, con el año de dos cifras.
pub fn write_time(units: i64) -> Vec<u8> {
    let date = Date::from_units(units);
    let Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = date;
    let rest = alloc::format!("{month:02}{day:02}{hour:02}{minute:02}{second:02}Z");
    match year {
        1950..2050 => {
            let text = alloc::format!("{:02}{rest}", year % 100);
            item(UTC_TIME, &[text.as_bytes()])
        }
        _ => {
            let text = alloc::format!("{year:04}{rest}");
            item(GENERALIZED_TIME, &[text.as_bytes()])
        }
    }
}
