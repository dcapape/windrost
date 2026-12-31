//! The values of AWK, which are numbers, text or both.

use std::borrow::Cow;
use std::rc::Rc;

use super::format;

#[derive(Clone, Debug, Default)]
pub enum Value {
    #[default]
    Nothing,
    Number(f64),
    Text(Rc<str>),
    /// Text that came from outside and looks like a number: it is compared as such.
    Both(Rc<str>, f64),
}

impl Value {
    pub fn text(text: &str) -> Self {
        Self::Text(text.into())
    }

    /// Something read from outside.
    pub fn read(text: &str) -> Self {
        let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
        let length = number_length(trimmed);
        if let Some(number) = not_finite(trimmed) {
            return Self::Both(text.into(), number);
        }
        if length > 0 && length == trimmed.len() {
            return Self::Both(text.into(), trimmed.parse().unwrap_or(0.0));
        }
        Self::text(text)
    }

    pub fn number(&self) -> f64 {
        match self {
            Self::Nothing => 0.0,
            Self::Number(number) | Self::Both(_, number) => *number,
            Self::Text(text) => {
                let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
                match not_finite(text.trim_end()) {
                    Some(number) => number,
                    None => text[..number_length(text)].parse().unwrap_or(0.0),
                }
            }
        }
    }

    /// As text, with the numbers that are not whole in this format.
    pub fn string(&self, format: &str) -> Rc<str> {
        match self {
            Self::Nothing => "".into(),
            Self::Text(text) | Self::Both(text, _) => text.clone(),
            Self::Number(number) => number_text(*number, format).into(),
        }
    }

    pub fn is_true(&self) -> bool {
        match self {
            Self::Nothing => false,
            Self::Number(number) | Self::Both(_, number) => *number != 0.0,
            Self::Text(text) => !text.is_empty(),
        }
    }

    pub fn is_text(&self) -> bool {
        matches!(self, Self::Text(_))
    }
}

impl From<f64> for Value {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Number(value.into())
    }
}

pub fn number_text(number: f64, format: &str) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 1e16 {
        return format!("{}", number as i64);
    }
    if !number.is_finite() {
        return format::not_finite(number, true).into();
    }
    if number.fract() == 0.0 {
        return format!("{number:.0}");
    }
    format::format(format, &[Value::Number(number)], format).unwrap_or_default()
}

/// They need the sign, so that a word is not taken for one of them.
fn not_finite(text: &str) -> Option<f64> {
    match text.to_ascii_lowercase().as_str() {
        "+inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        "+nan" => Some(f64::NAN),
        "-nan" => Some(-f64::NAN),
        _ => None,
    }
}

/// How much of the beginning of the text is a decimal number.
pub fn number_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        let rest = bytes.get(from..).unwrap_or_default();
        rest.iter().take_while(|byte| byte.is_ascii_digit()).count()
    };
    let sign = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let whole = digits(sign);
    let mut end = sign + whole;
    let mut any = whole > 0;
    if bytes.get(end) == Some(&b'.') {
        let part = digits(end + 1);
        if whole > 0 || part > 0 {
            end += 1 + part;
            any = true;
        }
    }
    if !any {
        return 0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    end
}

/// The bytes that are not UTF-8 are kept as characters that nobody uses, to be able to write them
/// again as they were.
const RAW: u32 = 0x10_FF00;

pub fn byte(value: u8) -> char {
    match value {
        0..=0x7F => value.into(),
        _ => char::from_u32(RAW + u32::from(value)).unwrap_or('\u{FFFD}'),
    }
}

pub fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = str::from_utf8(bytes) {
        return text.into();
    }
    let mut all = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        all.push_str(chunk.valid());
        all.extend(chunk.invalid().iter().map(|value| byte(*value)));
    }
    all.into()
}

pub fn encode(text: &str) -> Cow<'_, [u8]> {
    let is_raw = |c: char| (RAW + 0x80..=RAW + 0xFF).contains(&u32::from(c));
    // Those characters start with this byte.
    if !text.as_bytes().contains(&0xF4) || !text.contains(is_raw) {
        return text.as_bytes().into();
    }
    let mut all = Vec::with_capacity(text.len());
    for c in text.chars() {
        if is_raw(c) {
            all.push((u32::from(c) - RAW) as u8);
        } else {
            all.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    all.into()
}
