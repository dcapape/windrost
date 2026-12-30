//! Just enough to split up certificates and what they carry inside, and to write new pieces.
//! Verification does not come from here: `webpki` reads the certificate on its own.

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
/// An optional field that is only told apart by its number.
pub const CONTEXT: u8 = 0x80;
pub const CONTEXT_WRAPPER: u8 = 0xA0;
/// The optional fields of a certificate: `[0]`, `[1]`…
pub const VERSION: u8 = 0xA0;
pub const ISSUER_ID: u8 = 0x81;
pub const SUBJECT_ID: u8 = 0x82;
pub const EXTENSIONS: u8 = 0xA3;

/// What is left to read.
#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);

/// A whole element and just its contents.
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
            // Without a length (0x80) it is not DER.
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

    /// If what follows is not of that type, it is left unread.
    pub fn optional(&mut self, tag: u8) -> Option<Item<'a>> {
        match self.0.first() {
            Some(&next) if next == tag => self.next(),
            _ => None,
        }
    }
}

/// `2.5.29.17`, with a null at the end.
pub fn oid_to_text(oid: &[u8]) -> Option<String> {
    let mut text = String::new();
    let mut value: u128 = 0;
    for &byte in oid {
        value = value.checked_mul(128)? | (byte & 0x7F) as u128;
        if byte & 0x80 != 0 {
            continue;
        }
        if text.is_empty() {
            // The first one holds the first two numbers.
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

/// `UTCTime` or `GeneralizedTime`, in Windows units.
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

/// An element, with the consecutive pieces of its contents.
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

/// A list without an order: it is always written from the lowest to the highest.
pub fn set(tag: u8, mut parts: Vec<Vec<u8>>) -> Vec<u8> {
    parts.sort();
    item(tag, &[&parts.concat()])
}

/// The same data with all its lengths stated and its texts in one piece, if it did not have them.
/// Whoever writes a message as it goes does not know them.
pub fn straighten(data: &[u8]) -> Option<Vec<u8>> {
    /// The boxes inside boxes that are followed.
    const DEEPEST: usize = 32;
    let (whole, _) = straighten_one(data, DEEPEST)?;
    Some(whole)
}

/// The first element, and what is left after it.
fn straighten_one(data: &[u8], depth: usize) -> Option<(Vec<u8>, &[u8])> {
    const UNKNOWN: u8 = 0x80;
    const PIECES: u8 = 0x24;
    let depth = depth.checked_sub(1)?;
    let (&tag, rest) = data.split_first()?;
    if tag & 0x20 == 0 {
        let mut reader = Reader(data);
        return Some((reader.next()?.whole.to_vec(), reader.0));
    }
    let is_unknown = rest.first() == Some(&UNKNOWN);
    let (mut inside, after) = match is_unknown {
        true => (&rest[1..], None),
        false => {
            let mut reader = Reader(data);
            (reader.next()?.content, Some(reader.0))
        }
    };
    let mut parts = Vec::new();
    let after = loop {
        match after {
            Some(after) if inside.is_empty() => break after,
            None if inside.starts_with(&[0, 0]) => break &inside[2..],
            _ => {}
        }
        let (part, left) = straighten_one(inside, depth)?;
        parts.push(part);
        inside = left;
    };
    if tag == PIECES {
        let texts = parts
            .iter()
            .map(|part| Some(Reader(part).expect(OCTET_STRING)?.content));
        let texts: Vec<&[u8]> = texts.collect::<Option<_>>()?;
        return Some((item(OCTET_STRING, &texts), after));
    }
    Some((item(tag, &[&parts.concat()]), after))
}

/// An unsigned number, from the most significant byte to the least significant.
pub fn unsigned(number: &[u8]) -> Vec<u8> {
    let first = number.iter().position(|&byte| byte != 0);
    let number = &number[first.unwrap_or(number.len())..];
    match number.first() {
        Some(0..=0x7F) => item(INTEGER, &[number]),
        // With the first bit set it would look negative.
        _ => item(INTEGER, &[&[0], number]),
    }
}

/// The elements inside another one, one after another.
pub fn elements<'a>(content: &'a [u8]) -> impl Iterator<Item = Item<'a>> {
    let mut reader = Reader(content);
    core::iter::from_fn(move || reader.next())
}

/// A date, as the format requires: up to 2049, with a two-digit year.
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
