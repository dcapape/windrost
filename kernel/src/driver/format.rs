//! The formats of `printf`, as the C library of Windows has them. The arguments come one after
//! another in eight bytes each, which is how a `va_list` is on x64. There are no fractions: neither
//! are there in the kernel of Windows.

use super::layout;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::UnicodeString;

/// `ANSI_STRING`.
#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *mut u8,
}

#[derive(Default)]
struct Spec {
    is_left: bool,
    has_sign: bool,
    has_space: bool,
    has_prefix: bool,
    has_zeros: bool,
    width: usize,
    precision: Option<usize>,
}

impl Spec {
    /// Puts it in its place. `sign` goes before the zeros.
    fn put(&self, target: &mut Vec<u16>, sign: &str, text: &[u16]) {
        let used = sign.len() + text.len();
        let missing = self.width.saturating_sub(used);
        let fill = |target: &mut Vec<u16>, with: u8| {
            target.extend(core::iter::repeat_n(with as u16, missing));
        };
        let has_zeros = self.has_zeros && !self.is_left;
        if !self.is_left && !has_zeros {
            fill(target, b' ');
        }
        target.extend(sign.encode_utf16());
        if has_zeros {
            fill(target, b'0');
        }
        target.extend_from_slice(text);
        if self.is_left {
            fill(target, b' ');
        }
    }

    fn put_number(&self, target: &mut Vec<u16>, sign: &str, mut digits: String) {
        if let Some(precision) = self.precision {
            if precision == 0 && digits == "0" {
                digits.clear();
            }
            while digits.len() < precision {
                digits.insert(0, '0');
            }
        }
        let own = Self {
            has_zeros: self.has_zeros && self.precision.is_none(),
            ..*self
        };
        let digits: Vec<u16> = digits.encode_utf16().collect();
        own.put(target, sign, &digits);
    }
}

/// The text of a format, with its arguments. `is_wide` is what `%s` means.
///
/// # Safety
/// The arguments must be those that the format asks for.
pub unsafe fn format(text: &[u16], mut arguments: *const u64, is_wide: bool) -> Vec<u16> {
    let mut next = || {
        // SAFETY: the caller guarantees it.
        unsafe {
            let value = arguments.read();
            arguments = arguments.add(1);
            value
        }
    };
    let mut target = Vec::new();
    let mut rest = text;
    while let Some((&unit, after)) = rest.split_first() {
        rest = after;
        if unit != b'%' as u16 {
            target.push(unit);
            continue;
        }
        let mut take = |wanted: &str| {
            let length = wanted.len();
            let is = rest.len() >= length
                && rest.iter().zip(wanted.bytes()).all(|(&a, b)| a == b as u16);
            if is {
                rest = &rest[length..];
            }
            is
        };
        let mut spec = Spec::default();
        loop {
            if take("-") {
                spec.is_left = true;
            } else if take("+") {
                spec.has_sign = true;
            } else if take(" ") {
                spec.has_space = true;
            } else if take("#") {
                spec.has_prefix = true;
            } else if take("0") {
                spec.has_zeros = true;
            } else {
                break;
            }
        }
        const WIDEST: usize = 4096;
        let mut number = |take: &mut dyn FnMut(&str) -> bool| {
            if take("*") {
                return next() as i32 as i64;
            }
            let mut number = 0;
            while let Some(digit) = (0..10)
                .find(|digit| take(["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"][*digit]))
            {
                number = (number * 10 + digit as i64).min(WIDEST as i64);
            }
            number
        };
        let width = number(&mut take);
        spec.is_left |= width < 0;
        spec.width = (width.unsigned_abs() as usize).min(WIDEST);
        if take(".") {
            let precision = number(&mut take);
            spec.precision = usize::try_from(precision).ok();
        }
        // The size of the argument: that of an `int` if nothing is said.
        let mut bits = 32;
        let mut text_is_wide = None;
        if take("I64") || take("ll") || take("j") || take("z") || take("t") {
            bits = 64;
        } else if take("I32") {
        } else if take("I") {
            bits = 64;
        } else if take("l") || take("w") {
            text_is_wide = Some(true);
        } else if take("hh") {
            (bits, text_is_wide) = (8, Some(false));
        } else if take("h") {
            (bits, text_is_wide) = (16, Some(false));
        }
        let Some((&kind, after)) = rest.split_first() else {
            break;
        };
        rest = after;
        let kind = char::from_u32(kind as u32).unwrap_or('\0');
        match kind {
            '%' => target.push(b'%' as u16),
            'd' | 'i' => {
                let value = next() as i64;
                let value = value << (64 - bits) >> (64 - bits);
                let sign = match value {
                    ..0 => "-",
                    _ if spec.has_sign => "+",
                    _ if spec.has_space => " ",
                    _ => "",
                };
                let digits = alloc::format!("{}", value.unsigned_abs());
                spec.put_number(&mut target, sign, digits);
            }
            'u' | 'x' | 'X' | 'o' => {
                let value = next() << (64 - bits) >> (64 - bits);
                let (digits, prefix) = match kind {
                    'u' => (alloc::format!("{value}"), ""),
                    'x' => (alloc::format!("{value:x}"), "0x"),
                    'X' => (alloc::format!("{value:X}"), "0X"),
                    _ => (alloc::format!("{value:o}"), "0"),
                };
                let has_prefix = spec.has_prefix && value != 0;
                spec.put_number(&mut target, if has_prefix { prefix } else { "" }, digits);
            }
            'p' | 'P' => {
                spec.precision = None;
                spec.put_number(&mut target, "", alloc::format!("{:016X}", next()));
            }
            'c' | 'C' => {
                let value = next();
                let wide = text_is_wide.unwrap_or(is_wide == (kind == 'c'));
                let unit = if wide {
                    value as u16
                } else {
                    value as u8 as u16
                };
                spec.put(&mut target, "", &[unit]);
            }
            's' | 'S' => {
                let at = next();
                let wide = text_is_wide.unwrap_or(is_wide == (kind == 's'));
                let most = spec.precision.unwrap_or(usize::MAX);
                // SAFETY: the caller guarantees it.
                let units = unsafe { read(at, wide, most) };
                spec.put(&mut target, "", &units);
            }
            'Z' => {
                let at = next();
                let most = spec.precision.unwrap_or(usize::MAX);
                // SAFETY: as above.
                let units = unsafe {
                    if text_is_wide == Some(true) || is_wide && text_is_wide.is_none() {
                        layout::units(at as *const UnicodeString).to_vec()
                    } else {
                        let text = at as *const AnsiString;
                        match text.is_null() || (*text).buffer.is_null() {
                            true => Vec::new(),
                            false => read((*text).buffer as u64, false, (*text).length as usize),
                        }
                    }
                };
                spec.put(&mut target, "", &units[..units.len().min(most)]);
            }
            // Something that is not known leaves its argument unread.
            other => target.extend(other.encode_utf16(&mut [0; 2]).iter()),
        }
    }
    target
}

unsafe fn read(at: u64, is_wide: bool, most: usize) -> Vec<u16> {
    if at == 0 {
        return "(null)".encode_utf16().take(most).collect();
    }
    let unit = |index: usize| {
        // SAFETY: the caller guarantees that the text ends.
        unsafe {
            match is_wide {
                true => *(at as *const u16).add(index),
                false => *(at as *const u8).add(index) as u16,
            }
        }
    };
    (0..most).map(unit).take_while(|&unit| unit != 0).collect()
}
