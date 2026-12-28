//! The `printf` family.

use crate::convert::digits;
use crate::errno::{self, EINVAL, ERANGE};
use crate::locale::{to_bytes, to_units};
use crate::streams::File;
use crate::strings::{Unit, length, slice};
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::VaList;

/// How the two Windows libraries differ.
#[derive(Clone, Copy)]
pub struct Style {
    /// Exact decimals, `inf`, `nan` and two-digit exponents.
    pub modern: bool,
    /// `%s` in the UTF-16 functions is also UTF-16.
    pub wide_strings: bool,
}

pub const OLD: Style = Style {
    modern: false,
    wide_strings: true,
};

impl Style {
    fn from_options(options: u64) -> Self {
        Self {
            modern: options & 0x18 == 0,
            wide_strings: options & 4 != 0,
        }
    }
}

/// Reads the variable arguments, which on x64 take eight bytes each.
struct Arguments(*const u64);

impl Arguments {
    unsafe fn next(&mut self) -> u64 {
        unsafe {
            let value = *self.0;
            self.0 = self.0.add(1);
            value
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Options {
    left: bool,
    plus: bool,
    space: bool,
    alternate: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

#[derive(PartialEq, Clone, Copy)]
enum Length {
    None,
    Short,
    Byte,
    Long,
    Wide,
}

/// Formats a text. `None` if some character cannot be converted.
pub unsafe fn format<T: Unit>(
    pattern: *const T,
    arguments: *const u64,
    style: Style,
) -> Option<Vec<T>> {
    let is_wide = size_of::<T>() == 2;
    let mut arguments = Arguments(arguments);
    let mut output: Vec<T> = Vec::new();
    let pattern = unsafe { slice(pattern) };
    let at = |i: usize| pattern.get(i).map_or(0, |c| c.code());
    let is = |i: usize, c: char| at(i) == c as u32;
    let mut i = 0;
    while i < pattern.len() {
        if !is(i, '%') {
            output.push(pattern[i]);
            i += 1;
            continue;
        }
        i += 1;
        let mut options = Options::default();
        loop {
            match char::from_u32(at(i)) {
                Some('-') => options.left = true,
                Some('+') => options.plus = true,
                Some(' ') => options.space = true,
                Some('#') => options.alternate = true,
                Some('0') => options.zero = true,
                _ => break,
            }
            i += 1;
        }
        let number = |i: &mut usize| {
            let mut value = 0_usize;
            while let digit @ 0x30..=0x39 = at(*i) {
                value = (value * 10 + digit as usize - 0x30).min(1 << 20);
                *i += 1;
            }
            value
        };
        if is(i, '*') {
            let width = unsafe { arguments.next() } as i32;
            options.left |= width < 0;
            options.width = width.unsigned_abs() as usize;
            i += 1;
        } else {
            options.width = number(&mut i);
        }
        if is(i, '.') {
            i += 1;
            options.precision = if is(i, '*') {
                i += 1;
                usize::try_from(unsafe { arguments.next() } as i32).ok()
            } else {
                Some(number(&mut i))
            };
        }
        let mut size = Length::None;
        loop {
            match char::from_u32(at(i)) {
                Some('h') if size == Length::Short && style.modern => size = Length::Byte,
                Some('h') => size = Length::Short,
                Some('l') if size == Length::Long => size = Length::Wide,
                Some('l' | 'w') => size = Length::Long,
                Some('z' | 't' | 'j' | 'I') => {
                    size = Length::Wide;
                    if is(i, 'I') && is(i + 1, '6') && is(i + 2, '4') {
                        i += 2;
                    } else if is(i, 'I') && is(i + 1, '3') && is(i + 2, '2') {
                        i += 2;
                        size = Length::None;
                    }
                }
                Some('L') => {}
                _ => break,
            }
            i += 1;
        }
        let Some(kind) = char::from_u32(at(i)).filter(|&c| c != '\0') else {
            break;
        };
        i += 1;

        let mut value = || unsafe { arguments.next() };
        match kind {
            'd' | 'i' => {
                let value = value();
                let value = match size {
                    Length::Byte => value as i8 as i64,
                    Length::Short => value as i16 as i64,
                    Length::Wide => value as i64,
                    _ => value as i32 as i64,
                };
                let digits = digits(value.unsigned_abs(), 10, false);
                let sign = sign(value < 0, &options);
                integer(&mut output, digits, sign, &options);
            }
            'u' | 'x' | 'X' | 'o' => {
                let value = value();
                let value = match size {
                    Length::Byte => value as u8 as u64,
                    Length::Short => value as u16 as u64,
                    Length::Wide => value,
                    _ => value as u32 as u64,
                };
                let base = match kind {
                    'u' => 10,
                    'o' => 8,
                    _ => 16,
                };
                let mut digits = digits(value, base, kind == 'X');
                let prefix = match kind {
                    'x' if options.alternate && value != 0 => "0x",
                    'X' if options.alternate && value != 0 => "0X",
                    _ => "",
                };
                if value == 0 && options.precision == Some(0) {
                    digits.clear();
                }
                if kind == 'o' && options.alternate && digits.first() != Some(&b'0') {
                    // With precision to spare, the zero is already in front.
                    if options.precision.is_none_or(|p| p <= digits.len()) {
                        digits.insert(0, b'0');
                    }
                }
                integer(&mut output, digits, prefix, &options);
            }
            'p' => {
                let digits = digits(value(), 16, true);
                options.precision = Some(16);
                integer(&mut output, digits, "", &options);
            }
            'c' | 'C' => {
                let c = value();
                let wide = match size {
                    Length::Short => false,
                    Length::Long => true,
                    _ => is_wide == ((kind == 'c') == (style.wide_strings || !is_wide)),
                };
                let text = if wide {
                    from_units::<T>(&[c as u16])?
                } else {
                    from_bytes::<T>(&[c as u8])?
                };
                pad(&mut output, &text, &options);
            }
            's' | 'S' => {
                let address = value();
                let wide = match size {
                    Length::Short => false,
                    Length::Long => true,
                    _ => is_wide == ((kind == 's') == (style.wide_strings || !is_wide)),
                };
                let limit = options.precision.unwrap_or(usize::MAX);
                let mut text = if address == 0 {
                    from_bytes(b"(null)")?
                } else if wide {
                    let start = address as *const u16;
                    let count = unsafe { length(start, limit) };
                    from_units(unsafe { core::slice::from_raw_parts(start, count) })?
                } else {
                    let start = address as *const u8;
                    let count = unsafe { length(start, limit) };
                    from_bytes(unsafe { core::slice::from_raw_parts(start, count) })?
                };
                text.truncate(limit);
                pad(&mut output, &text, &options);
            }
            // The old one neither writes it nor consumes its argument.
            'F' if !style.modern => {}
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'a' | 'A' => {
                let number = f64::from_bits(value());
                float(&mut output, number, kind, &options, style.modern);
            }
            'n' => {
                if style.modern {
                    errno::set(EINVAL);
                    return None;
                }
                let target = value();
                let count = output.len();
                unsafe {
                    match size {
                        Length::Wide => *(target as *mut u64) = count as u64,
                        Length::Short => *(target as *mut u16) = count as u16,
                        _ => *(target as *mut u32) = count as u32,
                    }
                }
            }
            other => output.push(T::from_code(other as u32)),
        }
    }
    Some(output)
}

fn from_units<T: Unit>(text: &[u16]) -> Option<Vec<T>> {
    if size_of::<T>() == 2 {
        return Some(text.iter().map(|&c| T::from_code(c as u32)).collect());
    }
    let bytes = to_bytes(text)?;
    Some(bytes.into_iter().map(|c| T::from_code(c as u32)).collect())
}

fn from_bytes<T: Unit>(text: &[u8]) -> Option<Vec<T>> {
    if size_of::<T>() == 1 {
        return Some(text.iter().map(|&c| T::from_code(c as u32)).collect());
    }
    let units = to_units(text)?;
    Some(units.into_iter().map(|c| T::from_code(c as u32)).collect())
}

fn sign(negative: bool, options: &Options) -> &'static str {
    match options {
        _ if negative => "-",
        _ if options.plus => "+",
        _ if options.space => " ",
        _ => "",
    }
}

fn fill<T: Unit>(output: &mut Vec<T>, c: char, count: usize) {
    output.resize(output.len() + count, T::from_code(c as u32));
}

fn ascii<T: Unit>(output: &mut Vec<T>, text: &[u8]) {
    output.extend(text.iter().map(|&c| T::from_code(c as u32)));
}

fn pad<T: Unit>(output: &mut Vec<T>, text: &[T], options: &Options) {
    let missing = options.width.saturating_sub(text.len());
    if options.left {
        output.extend_from_slice(text);
        fill(output, ' ', missing);
    } else {
        fill(output, if options.zero { '0' } else { ' ' }, missing);
        output.extend_from_slice(text);
    }
}

/// Writes an already converted number, with its sign or prefix before the zeros.
fn numeric<T: Unit>(output: &mut Vec<T>, prefix: &str, body: &[u8], options: &Options, zero: bool) {
    let missing = options.width.saturating_sub(prefix.len() + body.len());
    let zero = zero && !options.left;
    if !options.left && !zero {
        fill(output, ' ', missing);
    }
    ascii(output, prefix.as_bytes());
    if zero {
        fill(output, '0', missing);
    }
    ascii(output, body);
    if options.left {
        fill(output, ' ', missing);
    }
}

fn integer<T: Unit>(output: &mut Vec<T>, mut digits: Vec<u8>, prefix: &str, options: &Options) {
    if let Some(precision) = options.precision {
        if precision == 0 && digits == b"0" && !options.alternate {
            digits.clear();
        }
        let missing = precision.saturating_sub(digits.len());
        digits.splice(0..0, core::iter::repeat_n(b'0', missing));
    }
    let zero = options.zero && options.precision.is_none();
    numeric(output, prefix, &digits, options, zero);
}

/// Digits with the point after the first `point` ones.
struct Decimal {
    digits: Vec<u8>,
    point: i32,
}

impl Decimal {
    /// The 17 digits the old library works with. Special values are "digits" too: `1.#INF`.
    fn old(value: f64) -> Self {
        let special: &[u8] = if value.is_infinite() {
            b"1#INF"
        } else if value.is_nan() {
            match value.to_bits() {
                0xFFF8_0000_0000_0000 => b"1#IND",
                bits if bits >> 51 & 1 == 0 => b"1#SNAN",
                _ => b"1#QNAN",
            }
        } else {
            let text = alloc::format!("{:.16e}", value.abs());
            let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
            return Self {
                digits: mantissa.bytes().filter(|&c| c != b'.').collect(),
                point: exponent.parse::<i32>().unwrap_or(0) + 1,
            };
        };
        Self {
            digits: special.to_vec(),
            point: 1,
        }
    }

    /// Leaves `count` digits. It rounds by comparing characters, also in special values: that is
    /// why Windows sometimes writes `1.#IO`.
    fn round(mut self, count: i32) -> Self {
        let Ok(count) = usize::try_from(count) else {
            return Self {
                digits: Vec::new(),
                point: self.point,
            };
        };
        if count >= self.digits.len() {
            self.digits.resize(count, b'0');
            return self;
        }
        let up = self.digits[count] >= b'5';
        self.digits.truncate(count);
        if up {
            for digit in self.digits.iter_mut().rev() {
                if *digit != b'9' {
                    *digit += 1;
                    return self;
                }
                *digit = b'0';
            }
            self.digits.insert(0, b'1');
            self.digits.truncate(count.max(1));
            self.point += 1;
        }
        self
    }
}

/// `value` without sign, with that many decimals.
fn fixed(value: f64, precision: usize, modern: bool) -> String {
    if modern {
        return alloc::format!("{:.*}", precision, value.abs());
    }
    let number = Decimal::old(value);
    let point = number.point;
    let number = number.round(point.saturating_add(precision as i32));
    // Rounding can produce one more digit in front, and leave one missing at the end.
    let mut text = String::new();
    let digit = |at: i32| {
        let found = usize::try_from(at)
            .ok()
            .and_then(|at| number.digits.get(at));
        found.map_or('0', |&c| c as char)
    };
    let shift = if number.digits.is_empty() {
        0
    } else {
        number.point
    };
    text.extend((0..shift.max(0)).map(digit));
    if text.is_empty() {
        text.push('0');
    }
    if precision > 0 {
        text.push('.');
        text.extend((0..precision as i32).map(|i| digit(shift + i)));
    }
    text
}

/// Mantissa with that many decimals, and exponent.
fn exponential(value: f64, precision: usize, modern: bool) -> (String, i32) {
    if modern {
        let text = alloc::format!("{:.*e}", precision, value.abs());
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        return (mantissa.into(), exponent.parse().unwrap_or(0));
    }
    let number = Decimal::old(value).round(precision as i32 + 1);
    let mut text = String::new();
    text.push(number.digits[0] as char);
    if precision > 0 {
        text.push('.');
        text.extend(number.digits[1..].iter().map(|&c| c as char));
    }
    let exponent = if value == 0.0 { 0 } else { number.point - 1 };
    (text, exponent)
}

fn hexadecimal(value: f64, precision: Option<usize>, modern: bool) -> (String, i32) {
    const DIGITS: usize = 13;
    let precision = precision.unwrap_or(if modern { DIGITS } else { 6 });
    if !value.is_finite() {
        return (exponential(value, precision, false).0, 0);
    }
    let bits = value.to_bits();
    let biased = (bits >> 52 & 0x7FF) as i32;
    let mut mantissa = bits & ((1 << 52) - 1) | ((biased != 0) as u64) << 52;
    if precision < DIGITS {
        let dropped = (DIGITS - precision) * 4;
        // The old one only looks at the first digit it removes, and with an 8 it does not round.
        let half = if modern {
            1 << (dropped - 1)
        } else {
            7 << (dropped - 4)
        };
        mantissa = (mantissa + half) >> dropped << dropped;
    }
    let mut text = alloc::format!("{:x}", mantissa >> 52);
    if precision > 0 {
        let digits = alloc::format!("{:013x}", mantissa & ((1 << 52) - 1));
        text.push('.');
        text += &digits[..precision.min(DIGITS)];
        text.extend(core::iter::repeat_n('0', precision.saturating_sub(DIGITS)));
    }
    let exponent = match biased {
        0 if bits << 1 == 0 => 0,
        0 => -1022,
        _ => biased - 1023,
    };
    (text, exponent)
}

fn trim_zeros(text: &mut String) {
    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').len());
        text.truncate(text.trim_end_matches('.').len());
    }
}

fn float<T: Unit>(output: &mut Vec<T>, value: f64, kind: char, options: &Options, modern: bool) {
    let upper = kind.is_ascii_uppercase();
    let sign = sign(value.is_sign_negative(), options);
    if modern && !value.is_finite() {
        let text = match value.to_bits() {
            _ if value.is_infinite() => "inf",
            0xFFF8_0000_0000_0000 => "nan(ind)",
            bits if bits >> 51 & 1 == 0 => "nan(snan)",
            _ => "nan",
        };
        let text = if upper {
            text.to_ascii_uppercase()
        } else {
            text.into()
        };
        numeric(output, sign, text.as_bytes(), options, false);
        return;
    }
    let precision = options.precision.unwrap_or(6);
    let mut prefix = String::from(sign);
    let point = |text: &mut String| {
        if options.alternate && !text.contains('.') {
            text.push('.');
        }
    };
    let write_exponent = |text: &mut String, exponent: i32| {
        let sign = if exponent < 0 { '-' } else { '+' };
        let digits = if modern { 2 } else { 3 };
        *text += &alloc::format!("e{sign}{:0digits$}", exponent.unsigned_abs());
    };
    let mut text = match kind.to_ascii_lowercase() {
        'f' => {
            let mut text = fixed(value, precision, modern);
            point(&mut text);
            text
        }
        'e' => {
            let (mut text, exponent) = exponential(value, precision, modern);
            point(&mut text);
            write_exponent(&mut text, exponent);
            text
        }
        'a' => {
            prefix += "0x";
            let (mut text, exponent) = hexadecimal(value, options.precision, modern);
            point(&mut text);
            text += &alloc::format!("p{exponent:+}");
            text
        }
        _ => {
            let significant = precision.max(1);
            let (mut text, exponent) = exponential(value, significant - 1, modern);
            let scientific = exponent < -4 || exponent >= significant as i32;
            if !scientific {
                let decimals = (significant as i32 - 1 - exponent) as usize;
                text = fixed(value, decimals, modern);
            }
            if options.alternate {
                point(&mut text);
            } else {
                trim_zeros(&mut text);
            }
            if scientific {
                write_exponent(&mut text, exponent);
            }
            text
        }
    };
    if upper {
        text.make_ascii_uppercase();
        prefix.make_ascii_uppercase();
    }
    numeric(output, &prefix, text.as_bytes(), options, options.zero);
}

// --- Destinos ---

/// Rules of the different versions when the text does not fit.
#[derive(PartialEq, Clone, Copy)]
enum Room {
    /// No limit.
    Endless,
    /// `_snprintf`: truncates without a null and returns -1.
    Old,
    /// `snprintf`: truncates with a null and returns what the length would be.
    Standard,
    /// Truncates with a null and returns -1.
    Truncate,
    /// Those ending in `_s`: leaves the text empty and returns -1.
    Strict,
}

unsafe fn to_buffer<T: Unit>(text: Option<Vec<T>>, target: *mut T, size: usize, room: Room) -> i32 {
    let Some(text) = text else {
        if !target.is_null() && size > 0 {
            unsafe { *target = T::default() };
        }
        return -1;
    };
    let count = text.len();
    if target.is_null() {
        return if size == 0 { count as i32 } else { -1 };
    }
    unsafe {
        let write = |count: usize| target.copy_from_nonoverlapping(text.as_ptr(), count);
        if room == Room::Endless || count < size {
            write(count);
            *target.add(count) = T::default();
            return count as i32;
        }
        match room {
            Room::Old => {
                write(size);
                if count == size { count as i32 } else { -1 }
            }
            Room::Standard | Room::Truncate => {
                if size > 0 {
                    write(size - 1);
                    *target.add(size - 1) = T::default();
                }
                if room == Room::Standard {
                    count as i32
                } else {
                    -1
                }
            }
            _ => {
                if size > 0 {
                    *target = T::default();
                }
                errno::set(ERANGE);
                -1
            }
        }
    }
}

/// `_vsnprintf_s`: `count` is the most that is wanted to be written.
unsafe fn to_limited<T: Unit>(
    text: Option<Vec<T>>,
    target: *mut T,
    size: usize,
    count: usize,
) -> i32 {
    let (limit, room) = if count < size {
        (count + 1, Room::Truncate)
    } else if count == usize::MAX {
        (size, Room::Truncate)
    } else {
        (size, Room::Strict)
    };
    unsafe { to_buffer(text, target, limit, room) }
}

fn pointer(arguments: VaList) -> *const u64 {
    // SAFETY: on Windows, an argument list is just a pointer.
    unsafe { core::mem::transmute(arguments) }
}

/// The old functions, for bytes and for UTF-16.
macro_rules! family {
    ($unit:ty, $write:ident, $vfprintf:ident $fprintf:ident $vprintf:ident $printf:ident
     $vfprintf_s:ident $fprintf_s:ident $vprintf_s:ident $printf_s:ident
     $vscprintf:ident $scprintf:ident $vsnprintf:ident $snprintf:ident
     $vsprintf_s:ident $sprintf_s:ident $vsnprintf_s:ident $snprintf_s:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vfprintf(
            file: *mut File,
            pattern: *const $unit,
            arguments: *const u64,
        ) -> i32 {
            unsafe {
                format(pattern, arguments, OLD)
                    .map_or(-1, |text| crate::streams::$write(file, &text))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fprintf(
            file: *mut File,
            pattern: *const $unit,
            args: ...
        ) -> i32 {
            unsafe { $vfprintf(file, pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vprintf(pattern: *const $unit, arguments: *const u64) -> i32 {
            unsafe { $vfprintf(crate::streams::output(), pattern, arguments) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $printf(pattern: *const $unit, args: ...) -> i32 {
            unsafe { $vfprintf(crate::streams::output(), pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vfprintf_s(
            file: *mut File,
            pattern: *const $unit,
            arguments: *const u64,
        ) -> i32 {
            unsafe { $vfprintf(file, pattern, arguments) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fprintf_s(
            file: *mut File,
            pattern: *const $unit,
            args: ...
        ) -> i32 {
            unsafe { $vfprintf(file, pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vprintf_s(pattern: *const $unit, arguments: *const u64) -> i32 {
            unsafe { $vfprintf(crate::streams::output(), pattern, arguments) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $printf_s(pattern: *const $unit, args: ...) -> i32 {
            unsafe { $vfprintf(crate::streams::output(), pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vscprintf(pattern: *const $unit, arguments: *const u64) -> i32 {
            unsafe { format(pattern, arguments, OLD) }.map_or(-1, |text| text.len() as i32)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $scprintf(pattern: *const $unit, args: ...) -> i32 {
            unsafe { $vscprintf(pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vsnprintf(
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            arguments: *const u64,
        ) -> i32 {
            unsafe { to_buffer(format(pattern, arguments, OLD), target, size, Room::Old) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $snprintf(
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            args: ...
        ) -> i32 {
            unsafe { $vsnprintf(target, size, pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vsprintf_s(
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            arguments: *const u64,
        ) -> i32 {
            unsafe { to_buffer(format(pattern, arguments, OLD), target, size, Room::Strict) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sprintf_s(
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            args: ...
        ) -> i32 {
            unsafe { $vsprintf_s(target, size, pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vsnprintf_s(
            target: *mut $unit,
            size: usize,
            count: usize,
            pattern: *const $unit,
            arguments: *const u64,
        ) -> i32 {
            unsafe { to_limited(format(pattern, arguments, OLD), target, size, count) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $snprintf_s(
            target: *mut $unit,
            size: usize,
            count: usize,
            pattern: *const $unit,
            args: ...
        ) -> i32 {
            unsafe { $vsnprintf_s(target, size, count, pattern, pointer(args)) }
        }
    };
}

family!(u8, write, vfprintf fprintf vprintf printf
    vfprintf_s fprintf_s vprintf_s printf_s
    _vscprintf _scprintf _vsnprintf _snprintf
    vsprintf_s sprintf_s _vsnprintf_s _snprintf_s);
family!(u16, write_wide, vfwprintf fwprintf vwprintf wprintf
    vfwprintf_s fwprintf_s vwprintf_s wprintf_s
    _vscwprintf _scwprintf _vsnwprintf _snwprintf
    vswprintf_s swprintf_s _vsnwprintf_s _snwprintf_s);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vsprintf(target: *mut u8, pattern: *const u8, list: *const u64) -> i32 {
    unsafe { to_buffer(format(pattern, list, OLD), target, 0, Room::Endless) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sprintf(target: *mut u8, pattern: *const u8, args: ...) -> i32 {
    unsafe { vsprintf(target, pattern, pointer(args)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vsnprintf(
    target: *mut u8,
    size: usize,
    pattern: *const u8,
    list: *const u64,
) -> i32 {
    let room = if crate::start::is_modern() {
        Room::Standard
    } else {
        Room::Old
    };
    unsafe { to_buffer(format(pattern, list, OLD), target, size, room) }
}

// In `msvcrt`, `swprintf` does not receive the size of the destination.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vswprintf(target: *mut u16, pattern: *const u16, list: *const u64) -> i32 {
    unsafe { to_buffer(format(pattern, list, OLD), target, 0, Room::Endless) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn swprintf(target: *mut u16, pattern: *const u16, args: ...) -> i32 {
    unsafe { vswprintf(target, pattern, pointer(args)) }
}

/// The `ucrtbase` functions, which are the ones behind the whole family. The text that would come
/// out.
pub unsafe fn text(pattern: *const u8, list: *const u64, options: u64) -> Option<Vec<u8>> {
    unsafe { format(pattern, list, Style::from_options(options)) }
}

macro_rules! common {
    ($unit:ty, $write:ident, $to_file:ident $to_file_s:ident $to_file_p:ident $to_text:ident
     $to_text_s:ident $to_limited:ident $to_text_p:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_file(
            options: u64,
            file: *mut File,
            pattern: *const $unit,
            _locale: u64,
            list: *const u64,
        ) -> i32 {
            let text = unsafe { format(pattern, list, Style::from_options(options)) };
            text.map_or(-1, |text| unsafe { crate::streams::$write(file, &text) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_file_s(
            options: u64,
            file: *mut File,
            pattern: *const $unit,
            locale: u64,
            list: *const u64,
        ) -> i32 {
            unsafe { $to_file(options, file, pattern, locale, list) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_file_p(
            options: u64,
            file: *mut File,
            pattern: *const $unit,
            locale: u64,
            list: *const u64,
        ) -> i32 {
            unsafe { $to_file(options, file, pattern, locale, list) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_text(
            options: u64,
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            _locale: u64,
            list: *const u64,
        ) -> i32 {
            let room = match options & 3 {
                1 => Room::Old,
                2 => Room::Standard,
                _ => Room::Truncate,
            };
            // `sprintf` passes the largest possible size.
            let room = if size > isize::MAX as usize {
                Room::Endless
            } else {
                room
            };
            unsafe {
                let text = format(pattern, list, Style::from_options(options));
                to_buffer(text, target, size, room)
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_text_s(
            options: u64,
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            _locale: u64,
            list: *const u64,
        ) -> i32 {
            unsafe {
                let text = format(pattern, list, Style::from_options(options));
                to_buffer(text, target, size, Room::Strict)
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_text_p(
            options: u64,
            target: *mut $unit,
            size: usize,
            pattern: *const $unit,
            locale: u64,
            list: *const u64,
        ) -> i32 {
            unsafe { $to_text_s(options, target, size, pattern, locale, list) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $to_limited(
            options: u64,
            target: *mut $unit,
            size: usize,
            count: usize,
            pattern: *const $unit,
            _locale: u64,
            list: *const u64,
        ) -> i32 {
            unsafe {
                let text = format(pattern, list, Style::from_options(options));
                to_limited(text, target, size, count)
            }
        }
    };
}

common!(u8, write, __stdio_common_vfprintf __stdio_common_vfprintf_s __stdio_common_vfprintf_p
    __stdio_common_vsprintf __stdio_common_vsprintf_s __stdio_common_vsnprintf_s
    __stdio_common_vsprintf_p);
common!(u16, write_wide, __stdio_common_vfwprintf __stdio_common_vfwprintf_s
    __stdio_common_vfwprintf_p __stdio_common_vswprintf __stdio_common_vswprintf_s
    __stdio_common_vsnwprintf_s __stdio_common_vswprintf_p);
