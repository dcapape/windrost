//! The values inside and how to go from one to another: numbers, currency, dates and texts. They
//! are written and read in the language of `language.rs`.

use crate::dates;
use crate::language::{self, Marks};
use crate::{OVERFLOW, TYPE_MISMATCH};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

type Result<T> = core::result::Result<T, i32>;

pub enum Value<'a> {
    Empty,
    Integer(i128),
    Single(f32),
    Real(f64),
    /// In ten-thousandths.
    Money(i64),
    Date(f64),
    Bool(bool),
    Text(&'a [u16]),
    Decimal(Decimal),
}

/// Ten-thousandths in a unit of `CY`.
const MONEY: i128 = 10_000;

/// Divides and rounds to the nearest; halfway, to the even one.
pub fn divide(value: i128, by: i128) -> i128 {
    let (quotient, rest) = (value.div_euclid(by), value.rem_euclid(by));
    match (rest * 2).cmp(&by) {
        core::cmp::Ordering::Less => quotient,
        core::cmp::Ordering::Greater => quotient + 1,
        core::cmp::Ordering::Equal => quotient + (quotient & 1),
    }
}

/// To the nearest integer; halfway, to the even one.
fn round(value: f64) -> Result<i128> {
    /// Far above any integer type.
    const LIMIT: f64 = 1e30;
    if !(-LIMIT..=LIMIT).contains(&value) {
        return Err(OVERFLOW);
    }
    let whole = value as i128;
    let rest = value - whole as f64;
    let away = if value < 0.0 { -1 } else { 1 };
    Ok(match rest.abs() {
        rest if rest > 0.5 || rest == 0.5 && whole & 1 != 0 => whole + away,
        _ => whole,
    })
}

/// The digits and the exponent of a number written with that many significant digits.
fn digits(value: f64, count: usize) -> (String, i32) {
    let text = alloc::format!("{:.*e}", count - 1, value.abs());
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let digits = digits.replace('.', "");
    let digits = digits.trim_end_matches('0');
    (digits.into(), exponent.parse().unwrap_or(0))
}

/// A number with decimals, with that many digits at most.
fn real_text(value: f64, count: usize) -> String {
    if value == 0.0 {
        let text = if value.is_sign_negative() { "-0" } else { "0" };
        return text.into();
    }
    if !value.is_finite() {
        let text = match (value.is_nan(), value < 0.0) {
            (true, _) => "-1.#IND",
            (_, true) => "-1.#INF",
            _ => "1.#INF",
        };
        return text.into();
    }
    let (digits, exponent) = digits(value, count);
    let sign = if value < 0.0 { "-" } else { "" };
    // With an exponent, if its digits do not all fit on one side of the point.
    let decimals = digits.len() as i32 - 1 - exponent;
    let body = if exponent >= count as i32 || decimals > count as i32 {
        let (first, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        let mark = if exponent < 0 { '-' } else { '+' };
        alloc::format!("{first}{point}{rest}E{mark}{:02}", exponent.abs())
    } else {
        place_point(&digits, exponent + 1)
    };
    alloc::format!("{sign}{body}")
}

/// Puts the point after that many digits, with as many zeros as needed.
fn place_point(digits: &str, whole: i32) -> String {
    if whole <= 0 {
        return alloc::format!("0.{}{digits}", "0".repeat(-whole as usize));
    }
    let whole = whole as usize;
    match digits.len() > whole {
        true => alloc::format!("{}.{}", &digits[..whole], &digits[whole..]),
        false => alloc::format!("{digits}{}", "0".repeat(whole - digits.len())),
    }
}

/// `DECIMAL`: a 96-bit integer and how many of its digits are decimals.
#[derive(Clone, Copy)]
pub struct Decimal {
    negative: bool,
    scale: u8,
    value: u128,
}

impl Decimal {
    const LARGEST: u128 = (1 << 96) - 1;
    const LARGEST_SCALE: i32 = 28;

    /// Two bytes that are not its own, the scale, the sign, the high 32 bits and the low 64.
    pub unsafe fn read(source: *const u8) -> Self {
        unsafe {
            let high = source.add(4).cast::<u32>().read_unaligned() as u128;
            let low = source.add(8).cast::<u64>().read_unaligned() as u128;
            Self {
                negative: source.add(3).read() & 0x80 != 0,
                scale: source.add(2).read(),
                value: high << 64 | low,
            }
        }
    }

    pub unsafe fn write(self, target: *mut u8) {
        unsafe {
            target.add(2).write(self.scale);
            target.add(3).write((self.negative as u8) << 7);
            let high = target.add(4).cast::<u32>();
            high.write_unaligned((self.value >> 64) as u32);
            target
                .add(8)
                .cast::<u64>()
                .write_unaligned(self.value as u64);
        }
    }

    fn power(self) -> i128 {
        10i128.pow((self.scale as u32).min(Self::LARGEST_SCALE as u32))
    }

    fn signed(self) -> i128 {
        match self.negative {
            true => -(self.value as i128),
            false => self.value as i128,
        }
    }

    fn from_integer(value: i128) -> Result<Self> {
        let decimal = Self {
            negative: value < 0,
            scale: 0,
            value: value.unsigned_abs(),
        };
        (decimal.value <= Self::LARGEST)
            .then_some(decimal)
            .ok_or(OVERFLOW)
    }

    /// From some digits with the point after that many.
    fn from_digits(negative: bool, digits: &str, whole: i32) -> Result<Self> {
        let digits = digits.trim_start_matches('0');
        let mut scale = digits.len() as i32 - whole;
        let mut value = 0u128;
        // Those of a `u128` are more than enough: the rest could only affect rounding.
        let kept = digits.len().min(37);
        for digit in digits[..kept].bytes() {
            value = value * 10 + (digit - b'0') as u128;
        }
        scale -= (digits.len() - kept) as i32;
        while scale < 0 {
            value = value.checked_mul(10).ok_or(OVERFLOW)?;
            scale += 1;
        }
        // The extra ones are removed all at once, to round only once.
        let mut extra = (scale - Self::LARGEST_SCALE).max(0);
        loop {
            let shorter = match extra {
                0 => value,
                1..=37 => divide(value as i128, 10i128.pow(extra as u32)) as u128,
                _ => 0,
            };
            if shorter <= Self::LARGEST {
                return Ok(Self {
                    negative: negative && shorter != 0,
                    scale: (scale - extra).clamp(0, Self::LARGEST_SCALE) as u8,
                    value: shorter,
                });
            }
            extra += 1;
            if extra > scale {
                return Err(OVERFLOW);
            }
        }
    }

    // --- Cuentas ---

    /// The digits of both with the same decimals, and how many those are.
    fn aligned(self, other: Self) -> (String, String, i32) {
        let scale = self.scale.max(other.scale);
        let digits = |one: Self| {
            let zeros = "0".repeat((scale - one.scale) as usize);
            alloc::format!("{}{zeros}", one.value)
        };
        let (first, second) = (digits(self), digits(other));
        let width = first.len().max(second.len());
        let pad = |text: String| alloc::format!("{text:0>width$}");
        (pad(first), pad(second), scale as i32)
    }

    fn finish(negative: bool, digits: Vec<u8>, scale: i32) -> Result<Self> {
        let digits: String = digits.iter().map(|digit| (digit + b'0') as char).collect();
        let digits = digits.trim_start_matches('0');
        Self::from_digits(negative, digits, digits.len() as i32 - scale)
    }

    pub fn negated(self) -> Self {
        Self {
            negative: !self.negative && self.value != 0,
            ..self
        }
    }

    pub fn absolute(self) -> Self {
        Self {
            negative: false,
            ..self
        }
    }

    pub fn add(self, other: Self) -> Result<Self> {
        let (first, second, scale) = self.aligned(other);
        let is_sum = self.negative == other.negative;
        // When subtracting, the larger one goes first and gives the sign.
        let (first, second, negative) = match is_sum || first >= second {
            true => (first, second, self.negative),
            false => (second, first, other.negative),
        };
        let mut digits = Vec::new();
        let mut carry = 0;
        for (a, b) in first.bytes().rev().zip(second.bytes().rev()) {
            let (a, b) = ((a - b'0') as i8, (b - b'0') as i8);
            let sum = if is_sum { a + b } else { a - b } + carry;
            carry = sum.div_euclid(10);
            digits.push(sum.rem_euclid(10) as u8);
        }
        digits.push(carry as u8);
        digits.reverse();
        Self::finish(negative, digits, scale)
    }

    pub fn multiply(self, other: Self) -> Result<Self> {
        let (first, second) = (self.value.to_string(), other.value.to_string());
        let mut digits = alloc::vec![0u8; first.len() + second.len()];
        for (i, a) in first.bytes().rev().enumerate() {
            let mut carry = 0;
            for (j, b) in second
                .bytes()
                .rev()
                .map(|b| b - b'0')
                .chain([0])
                .enumerate()
            {
                let sum = digits[i + j] + (a - b'0') * b + carry;
                digits[i + j] = sum % 10;
                carry = sum / 10;
            }
        }
        digits.reverse();
        let scale = self.scale as i32 + other.scale as i32;
        Self::finish(self.negative != other.negative, digits, scale)
    }

    /// With all the digits that fit, without the extra zeros at the end.
    pub fn divide(self, other: Self) -> Result<Self> {
        const DIVISION_BY_ZERO: i32 = 0x8002_0012_u32 as i32;
        /// One more than fit, for rounding.
        const SIGNIFICANT: usize = 31;
        if other.value == 0 {
            return Err(DIVISION_BY_ZERO);
        }
        let mut scale = self.scale as i32 - other.scale as i32;
        let mut rest = 0;
        let mut digits = Vec::new();
        let mut step = |rest: &mut u128, digit: u8| {
            *rest = *rest * 10 + digit as u128;
            digits.push((*rest / other.value) as u8);
            *rest %= other.value;
            digits.iter().skip_while(|&&digit| digit == 0).count()
        };
        for digit in self.value.to_string().bytes() {
            step(&mut rest, digit - b'0');
        }
        while rest != 0 && scale < 2 * Self::LARGEST_SCALE {
            scale += 1;
            if step(&mut rest, 0) >= SIGNIFICANT {
                break;
            }
        }
        Self::finish(self.negative != other.negative, digits, scale)
    }

    pub fn compare(self, other: Self) -> core::cmp::Ordering {
        let (first, second, _) = self.aligned(other);
        let order = first.cmp(&second);
        match (self.negative, other.negative) {
            (false, false) => order,
            (true, true) => order.reverse(),
            _ if self.value == 0 && other.value == 0 => order,
            (true, _) => core::cmp::Ordering::Less,
            _ => core::cmp::Ordering::Greater,
        }
    }

    /// Without decimals: towards zero, or always downwards.
    pub fn whole(self, always_down: bool) -> Result<Self> {
        let value = self.signed();
        Self::from_integer(match always_down {
            true => value.div_euclid(self.power()),
            false => value / self.power(),
        })
    }

    pub fn rounded(self, decimals: u8) -> Self {
        let extra = self.scale.saturating_sub(decimals);
        Self {
            scale: self.scale - extra,
            value: divide(self.value as i128, 10i128.pow(extra as u32)) as u128,
            ..self
        }
    }

    fn text(self) -> String {
        let digits = self.value.to_string();
        let scale = self.scale as i32;
        let text = match scale {
            0 => digits,
            _ => {
                let padded = alloc::format!("{digits:0>width$}", width = scale as usize + 1);
                let (whole, rest) = padded.split_at(padded.len() - scale as usize);
                match rest.trim_end_matches('0') {
                    "" => whole.into(),
                    rest => alloc::format!("{whole}.{rest}"),
                }
            }
        };
        let sign = if self.negative && self.value != 0 {
            "-"
        } else {
            ""
        };
        alloc::format!("{sign}{text}")
    }
}

/// A written number.
struct Written {
    negative: bool,
    /// Without the point, which goes after `whole` digits.
    digits: String,
    whole: i32,
}

impl Written {
    fn parse(text: &[u16]) -> Result<Self> {
        let text = String::from_utf16_lossy(text);
        Self::read(&text).ok_or(TYPE_MISMATCH)
    }

    fn read(text: &str) -> Option<Self> {
        let mut text = text.trim();
        let mut negative = false;
        // In hexadecimal or octal, as in Visual Basic.
        for (mark, radix) in [("&H", 16), ("&h", 16), ("&O", 8), ("&o", 8)] {
            if let Some(number) = text.strip_prefix(mark) {
                let is_number = !number.is_empty() && number.chars().all(|c| c.is_digit(radix));
                let number = is_number.then(|| u64::from_str_radix(number, radix).ok())??;
                // Without a sign it is read as the shortest integer it fits in.
                let number = match number {
                    0x8000..=0xFFFF => number as u16 as i16 as i64,
                    0x8000_0000..=0xFFFF_FFFF => number as u32 as i32 as i64,
                    _ => number as i64,
                };
                let digits = number.unsigned_abs().to_string();
                return Some(Self {
                    negative: number < 0,
                    whole: digits.len() as i32,
                    digits,
                });
            }
        }
        // The sign can go before or after, or be parentheses.
        if let Some(inside) = text.strip_prefix('(') {
            (negative, text) = (true, inside.strip_suffix(')')?.trim());
        } else if let Some(rest) = text.strip_prefix(['-', '+']) {
            (negative, text) = (text.starts_with('-'), rest.trim_start());
        } else if let Some(rest) = text.strip_suffix(['-', '+']) {
            (negative, text) = (text.ends_with('-'), rest.trim_end());
        }
        // The most common ones need nothing from the language.
        let is_simple = |c: char| c.is_ascii_digit() || "-+eE".contains(c);
        let marks = match text.chars().all(is_simple) {
            true => None,
            false => {
                let symbol = language::text(language::CURRENCY);
                let is_money = text.contains(&symbol);
                text = language::without(text, &symbol);
                Some(if is_money {
                    Marks::money()
                } else {
                    Marks::numbers()
                })
            }
        };
        if let (false, Some(rest)) = (negative, text.strip_prefix('-')) {
            (negative, text) = (true, rest);
        }
        let (number, exponent) = match text.split_once(['e', 'E']) {
            Some((number, exponent)) => (number, exponent.parse::<i32>().ok()?),
            None => (text, 0),
        };
        let split = marks
            .as_ref()
            .and_then(|marks| number.split_once(&*marks.decimal));
        let (whole, rest) = split.unwrap_or((number, ""));
        // Thousands separators are accepted anywhere after a digit.
        let whole = match &marks {
            Some(Marks { thousands, .. }) if !thousands.is_empty() => {
                if whole.starts_with(&**thousands) {
                    return None;
                }
                let whole = whole.replace(&**thousands, "");
                // There are several spaces, but only one on the keyboard.
                match thousands.chars().all(char::is_whitespace) {
                    true => whole.replace(char::is_whitespace, ""),
                    false => whole,
                }
            }
            _ => whole.into(),
        };
        // Windows also skips them after the decimal separator.
        let rest = match &marks {
            Some(marks) if !marks.thousands.is_empty() => rest.replace(&*marks.thousands, ""),
            _ => rest.into(),
        };
        let digits = alloc::format!("{whole}{rest}");
        if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let zeros = digits.len() - digits.trim_start_matches('0').len();
        let whole = (whole.len() as i32 - zeros as i32).checked_add(exponent)?;
        Some(Self {
            negative,
            digits: digits[zeros..].into(),
            whole,
        })
    }

    fn real(&self) -> Result<f64> {
        if self.digits.is_empty() {
            return Ok(0.0);
        }
        let sign = if self.negative { "-" } else { "" };
        let text = alloc::format!("{sign}0.{}e{}", self.digits, self.whole);
        let value: f64 = text.parse().map_err(|_| TYPE_MISMATCH)?;
        value.is_finite().then_some(value).ok_or(OVERFLOW)
    }

    fn decimal(&self) -> Result<Decimal> {
        match self.digits.is_empty() {
            true => Decimal::from_integer(0),
            false => Decimal::from_digits(self.negative, &self.digits, self.whole),
        }
    }
}

/// The sign of a written number, its digits and how many go before the point.
pub fn split(text: &[u16]) -> Result<(bool, String, i32)> {
    let written = Written::parse(text)?;
    Ok((written.negative, written.digits, written.whole))
}

/// An integer type, and what "true" is in it: all bits set to one.
pub trait Integer: TryFrom<i128> {
    const TRUE: Self;
}

macro_rules! integers {
    ($($type:ty)*) => { $(
        impl Integer for $type {
            const TRUE: Self = !0;
        }
    )* };
}

integers! { i8 u8 i16 u16 i32 u32 i64 u64 }

impl Value<'_> {
    /// Which goes first. Those that are neither integers nor currency are compared as reals.
    pub fn compare(&self, other: &Self) -> Result<core::cmp::Ordering> {
        let is_real = |one: &Self| matches!(one, Self::Single(_) | Self::Real(_) | Self::Date(_));
        if is_real(self) || is_real(other) {
            let order = self.real()?.partial_cmp(&other.real()?);
            return Ok(order.unwrap_or(core::cmp::Ordering::Less));
        }
        Ok(self.decimal()?.compare(other.decimal()?))
    }

    pub fn integer<T: Integer>(&self) -> Result<T> {
        let whole = match self {
            Self::Bool(true) => return Ok(T::TRUE),
            Self::Empty | Self::Bool(false) => 0,
            Self::Integer(value) => *value,
            Self::Single(value) => round(*value as f64)?,
            Self::Real(value) | Self::Date(value) => round(*value)?,
            Self::Money(value) => divide(*value as i128, MONEY),
            Self::Decimal(value) => divide(value.signed(), value.power()),
            Self::Text(text) => {
                let value = Written::parse(text)?.decimal()?;
                divide(value.signed(), value.power())
            }
        };
        T::try_from(whole).map_err(|_| OVERFLOW)
    }

    pub fn real(&self) -> Result<f64> {
        Ok(match self {
            Self::Empty | Self::Bool(false) => 0.0,
            Self::Bool(true) => -1.0,
            Self::Integer(value) => *value as f64,
            Self::Single(value) => *value as f64,
            Self::Real(value) | Self::Date(value) => *value,
            Self::Money(value) => *value as f64 / MONEY as f64,
            Self::Decimal(value) => value.signed() as f64 / value.power() as f64,
            Self::Text(text) => Written::parse(text)?.real()?,
        })
    }

    pub fn single(&self) -> Result<f32> {
        let value = self.real()?;
        let short = value as f32;
        match short.is_finite() || !value.is_finite() {
            true => Ok(short),
            false => Err(OVERFLOW),
        }
    }

    pub fn money(&self) -> Result<i64> {
        let value = match self {
            Self::Money(value) => return Ok(*value),
            Self::Integer(value) => value.checked_mul(MONEY).ok_or(OVERFLOW)?,
            Self::Decimal(value) => scaled(*value)?,
            Self::Text(text) => scaled(Written::parse(text)?.decimal()?)?,
            other => round(other.real()? * MONEY as f64)?,
        };
        i64::try_from(value).map_err(|_| OVERFLOW)
    }

    pub fn date(&self) -> Result<f64> {
        let value = match self {
            Self::Text(text) => dates::parse(&String::from_utf16_lossy(text), 0)?,
            other => other.real()?,
        };
        dates::is_date(value).then_some(value).ok_or(OVERFLOW)
    }

    pub fn boolean(&self) -> Result<bool> {
        Ok(match self {
            Self::Bool(value) => *value,
            Self::Integer(value) => *value != 0,
            Self::Money(value) => *value != 0,
            Self::Decimal(value) => value.value != 0,
            Self::Text(text) => match boolean(text) {
                Some(value) => value,
                None => Written::parse(text)?.real()? != 0.0,
            },
            other => other.real()? != 0.0,
        })
    }

    pub fn decimal(&self) -> Result<Decimal> {
        /// The digits that can be trusted in each type.
        const SINGLE: usize = 7;
        const REAL: usize = 15;
        let from_real = |value: f64, count| {
            if value == 0.0 {
                return Decimal::from_integer(0);
            }
            if !value.is_finite() {
                return Err(OVERFLOW);
            }
            let (digits, exponent) = digits(value, count);
            Decimal::from_digits(value < 0.0, &digits, exponent.saturating_add(1))
        };
        match self {
            Self::Decimal(value) => Ok(*value),
            Self::Empty | Self::Bool(false) => Decimal::from_integer(0),
            Self::Bool(true) => Decimal::from_integer(-1),
            Self::Integer(value) => Decimal::from_integer(*value),
            Self::Single(value) => from_real(*value as f64, SINGLE),
            Self::Real(value) | Self::Date(value) => from_real(*value, REAL),
            Self::Money(value) => {
                // Without the extra zeros.
                let (mut value, mut scale) = (*value as i128, 4);
                while scale > 0 && value != 0 && value % 10 == 0 {
                    (value, scale) = (value / 10, scale - 1);
                }
                let decimal = Decimal::from_integer(value)?;
                Ok(Decimal { scale, ..decimal })
            }
            Self::Text(text) => Written::parse(text)?.decimal(),
        }
    }

    pub fn text(&self, alpha: bool) -> Result<Vec<u16>> {
        let text = match self {
            Self::Text(text) => return Ok(text.to_vec()),
            Self::Empty => String::new(),
            Self::Bool(true) if alpha => "True".into(),
            Self::Bool(false) if alpha => "False".into(),
            Self::Bool(value) => if *value { "-1" } else { "0" }.into(),
            Self::Integer(value) => value.to_string(),
            Self::Single(value) => localized(real_text(*value as f64, 7)),
            Self::Real(value) => localized(real_text(*value, 15)),
            Self::Date(value) => dates::text(*value, 0)?,
            Self::Decimal(value) => localized(value.text()),
            Self::Money(_) => localized(self.decimal()?.text()),
        };
        Ok(text.encode_utf16().collect())
    }
}

/// With the decimal separator of the language.
fn localized(text: String) -> String {
    match text.contains('.') {
        true => text.replace('.', &language::text(language::DECIMAL)),
        false => text,
    }
}

/// A decimal, in ten-thousandths.
fn scaled(value: Decimal) -> Result<i128> {
    let (whole, rest) = (
        value.signed() / value.power(),
        value.signed() % value.power(),
    );
    let whole = whole.checked_mul(MONEY).ok_or(OVERFLOW)?;
    Ok(whole + divide(rest * MONEY, value.power()))
}

/// "True" and "False", also as Visual Basic writes them in a file.
fn boolean(text: &[u16]) -> Option<bool> {
    let text = String::from_utf16_lossy(text);
    let is = |names: [&str; 2]| names.iter().any(|name| name.eq_ignore_ascii_case(&text));
    match (is(["True", "#TRUE#"]), is(["False", "#FALSE#"])) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    }
}
