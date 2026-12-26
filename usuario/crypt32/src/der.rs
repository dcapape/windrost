//! Lo justo para trocear un certificado en los campos de `CERT_INFO`. La comprobación
//! no sale de aquí: `webpki` lee el certificado por su cuenta.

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
pub const SEQUENCE: u8 = 0x30;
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
