//! UTF-7: mail that only lets ASCII through. The letters that do not fit in it go in base 64,
//! between `+` and `-`.

use crate::LOST;
use alloc::vec::Vec;

/// What one letter can take: `+AAAA-`.
pub const MOST: u32 = 5;

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn digit(byte: u8) -> Option<u32> {
    let at = DIGITS.iter().position(|&digit| digit == byte);
    at.map(|at| at as u32)
}

/// Those that Windows writes as they are.
fn goes_plain(unit: u16) -> bool {
    let Ok(byte) = u8::try_from(unit) else {
        return false;
    };
    byte.is_ascii_alphanumeric() || b"\0\t\n\r '(),-./:?".contains(&byte)
}

pub fn encode(units: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(units.len());
    let mut rest = units;
    while let Some((&unit, after)) = rest.split_first() {
        if goes_plain(unit) {
            bytes.push(unit as u8);
            rest = after;
            continue;
        }
        bytes.push(b'+');
        if unit == b'+' as u16 {
            bytes.push(b'-');
            rest = after;
            continue;
        }
        let end = rest.iter().position(|&unit| goes_plain(unit));
        let (together, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        let (mut bits, mut count) = (0_u32, 0);
        for &unit in together {
            bits = bits << 16 | unit as u32;
            count += 16;
            while count >= 6 {
                count -= 6;
                bytes.push(DIGITS[(bits >> count) as usize & 63]);
            }
            bits &= 63;
        }
        if count > 0 {
            bytes.push(DIGITS[(bits << (6 - count)) as usize & 63]);
        }
        bytes.push(b'-');
    }
    bytes
}

/// The text, and whether there was something wrong in it.
pub fn decode(bytes: &[u8]) -> (Vec<u16>, bool) {
    let mut units = Vec::with_capacity(bytes.len());
    let mut is_wrong = false;
    let mut rest = bytes.iter().copied().peekable();
    while let Some(byte) = rest.next() {
        if byte != b'+' {
            is_wrong |= !byte.is_ascii();
            units.push(if byte.is_ascii() { byte as u16 } else { LOST });
            continue;
        }
        if rest.next_if_eq(&b'-').is_some() {
            units.push(b'+' as u16);
            continue;
        }
        let (mut bits, mut count) = (0_u32, 0);
        while let Some(digit) = rest.peek().and_then(|&byte| digit(byte)) {
            rest.next();
            bits = bits << 6 | digit;
            count += 6;
            if count >= 16 {
                count -= 16;
                units.push((bits >> count) as u16);
                bits &= (1 << count) - 1;
            }
        }
        // It ends with a dash, or with anything that is not a digit, which is then a letter.
        rest.next_if_eq(&b'-');
    }
    (units, is_wrong)
}
