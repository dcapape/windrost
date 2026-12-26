//! Números a texto y al revés.

use crate::errno::{self, EINVAL, ERANGE};
use crate::strings::{Unit, put};
use alloc::string::String;
use alloc::vec::Vec;

fn is_space(code: u32) -> bool {
    matches!(code, 9..=13 | 32)
}

fn digit(code: u32) -> u32 {
    char::from_u32(code)
        .and_then(|c| c.to_digit(36))
        .unwrap_or(u32::MAX)
}

/// Número entero leído de un texto.
pub struct Integer {
    pub magnitude: u64,
    pub negative: bool,
    pub overflow: bool,
    /// Unidades leídas; cero si no hay número.
    pub used: usize,
}

/// `next` da la unidad en cada posición, y cero al acabar.
pub fn parse_integer(next: impl Fn(usize) -> u32, mut base: u32) -> Integer {
    let mut at = 0;
    while is_space(next(at)) {
        at += 1;
    }
    let negative = next(at) == '-' as u32;
    if negative || next(at) == '+' as u32 {
        at += 1;
    }
    // Windows no lee ni el cero si detrás de «0x» no hay cifras.
    let has_prefix = next(at) == '0' as u32 && next(at + 1) | 0x20 == 'x' as u32;
    if base == 0 {
        base = match next(at) == '0' as u32 {
            _ if has_prefix => 16,
            true => 8,
            false => 10,
        };
    }
    if base == 16 && has_prefix {
        at += 2;
    }
    let start = at;
    let (mut magnitude, mut overflow) = (0_u64, false);
    while digit(next(at)) < base {
        let value = digit(next(at)) as u64;
        let grown = magnitude.checked_mul(base as u64);
        match grown.and_then(|grown| grown.checked_add(value)) {
            Some(grown) => magnitude = grown,
            None => overflow = true,
        }
        at += 1;
    }
    Integer {
        magnitude,
        negative,
        overflow,
        used: if at == start { 0 } else { at },
    }
}

unsafe fn integer<T: Unit>(text: *const T, end: *mut *const T, base: i32) -> Option<Integer> {
    if text.is_null() || base == 1 || !(0..=36).contains(&base) {
        errno::set(EINVAL);
        return None;
    }
    let found = parse_integer(|i| unsafe { (*text.add(i)).code() }, base as u32);
    if !end.is_null() {
        unsafe { *end = text.add(found.used) };
    }
    Some(found)
}

unsafe fn signed<T: Unit>(
    text: *const T,
    end: *mut *const T,
    base: i32,
    minimum: i64,
    maximum: i64,
) -> i64 {
    let Some(found) = (unsafe { integer(text, end, base) }) else {
        return 0;
    };
    let limit = if found.negative {
        minimum.unsigned_abs()
    } else {
        maximum as u64
    };
    if found.overflow || found.magnitude > limit {
        errno::set(ERANGE);
        return if found.negative { minimum } else { maximum };
    }
    let value = found.magnitude as i64;
    if found.negative {
        value.wrapping_neg()
    } else {
        value
    }
}

unsafe fn unsigned<T: Unit>(text: *const T, end: *mut *const T, base: i32, maximum: u64) -> u64 {
    let Some(found) = (unsafe { integer(text, end, base) }) else {
        return 0;
    };
    if found.overflow || found.magnitude > maximum {
        errno::set(ERANGE);
        // Hasta el máximo cambia de signo.
        return if found.negative { 1 } else { maximum };
    }
    if found.negative {
        found.magnitude.wrapping_neg() & maximum
    } else {
        found.magnitude
    }
}

/// Lo que se ha leído de un número con decimales.
pub struct Float {
    pub value: f64,
    pub used: usize,
    pub out_of_range: bool,
}

fn matches_word(next: &impl Fn(usize) -> u32, at: usize, word: &str) -> bool {
    let mut letters = word.bytes().enumerate();
    letters.all(|(i, c)| next(at + i) | 0x20 == c as u32)
}

/// Con `modern` admite además hexadecimales, infinito y NaN, como `ucrtbase`.
pub fn parse_float(next: impl Fn(usize) -> u32, modern: bool) -> Float {
    let mut at = 0;
    while is_space(next(at)) {
        at += 1;
    }
    let negative = next(at) == '-' as u32;
    if negative || next(at) == '+' as u32 {
        at += 1;
    }
    let finish = |value: f64, used, out_of_range| Float {
        value: if negative { -value } else { value },
        used,
        out_of_range,
    };
    if modern {
        if matches_word(&next, at, "infinity") {
            return finish(f64::INFINITY, at + 8, false);
        }
        if matches_word(&next, at, "inf") {
            return finish(f64::INFINITY, at + 3, false);
        }
        if matches_word(&next, at, "nan") {
            return finish(f64::NAN, at + 3, false);
        }
        if next(at) == '0' as u32
            && next(at + 1) | 0x20 == 'x' as u32
            && let Some((value, used)) = parse_hexadecimal(&next, at + 2)
        {
            return finish(value, used, value.is_infinite());
        }
    }
    let mut text = String::new();
    let (mut digits, mut has_point) = (0, false);
    loop {
        match char::from_u32(next(at)) {
            Some(c @ '0'..='9') => {
                text.push(c);
                digits += 1;
            }
            Some('.') if !has_point => {
                text.push('.');
                has_point = true;
            }
            _ => break,
        }
        at += 1;
    }
    if digits == 0 {
        return finish(0.0, 0, false);
    }
    // Las versiones antiguas admiten «d» por la costumbre de Fortran.
    if matches!(char::from_u32(next(at) | 0x20), Some('e' | 'd')) {
        let sign = matches!(char::from_u32(next(at + 1)), Some('+' | '-')) as usize;
        if digit(next(at + 1 + sign)) < 10 {
            text.push('e');
            if next(at + 1) == '-' as u32 {
                text.push('-');
            }
            at += 1 + sign;
            let mut exponent = 0_u32;
            while digit(next(at)) < 10 {
                exponent = (exponent * 10 + digit(next(at))).min(99_999);
                at += 1;
            }
            text += &alloc::format!("{exponent}");
        }
    }
    let value: f64 = text.parse().unwrap_or(0.0);
    let mantissa = text.split('e').next().unwrap_or("");
    let is_zero = !mantissa.bytes().any(|c| (b'1'..=b'9').contains(&c));
    finish(value, at, value.is_infinite() || value == 0.0 && !is_zero)
}

fn parse_hexadecimal(next: &impl Fn(usize) -> u32, mut at: usize) -> Option<(f64, usize)> {
    let (mut mantissa, mut exponent) = (0_u64, 0_i32);
    let (mut digits, mut has_point) = (0, false);
    loop {
        let c = next(at);
        if c == '.' as u32 && !has_point {
            has_point = true;
        } else if digit(c) < 16 {
            digits += 1;
            if mantissa >> 60 == 0 {
                mantissa = mantissa << 4 | digit(c) as u64;
                exponent -= if has_point { 4 } else { 0 };
            } else {
                // Los que no caben solo cuentan para redondear.
                mantissa |= (digit(c) != 0) as u64;
                exponent += if has_point { 0 } else { 4 };
            }
        } else {
            break;
        }
        at += 1;
    }
    if digits == 0 {
        return None;
    }
    if next(at) | 0x20 == 'p' as u32 {
        let sign = matches!(char::from_u32(next(at + 1)), Some('+' | '-')) as usize;
        if digit(next(at + 1 + sign)) < 10 {
            let negative = next(at + 1) == '-' as u32;
            at += 1 + sign;
            let mut value = 0;
            while digit(next(at)) < 10 {
                value = (value * 10 + digit(next(at)) as i32).min(99_999);
                at += 1;
            }
            exponent += if negative { -value } else { value };
        }
    }
    Some((crate::math::scale(mantissa, exponent), at))
}

unsafe fn float<T: Unit>(text: *const T, end: *mut *const T, modern: bool) -> f64 {
    if text.is_null() {
        errno::set(EINVAL);
        return 0.0;
    }
    let found = parse_float(|i| unsafe { (*text.add(i)).code() }, modern);
    if found.out_of_range {
        errno::set(ERANGE);
    }
    if !end.is_null() {
        unsafe { *end = text.add(found.used) };
    }
    found.value
}

/// Cifras de un número en una base, sin signo.
pub fn digits(mut value: u64, base: u32, upper: bool) -> Vec<u8> {
    let mut result = Vec::new();
    loop {
        let c = char::from_digit((value % base as u64) as u32, base).unwrap_or('0') as u8;
        result.push(if upper { c.to_ascii_uppercase() } else { c });
        value /= base as u64;
        if value == 0 {
            result.reverse();
            return result;
        }
    }
}

unsafe fn write<T: Unit>(magnitude: u64, negative: bool, target: *mut T, base: i32) -> *mut T {
    let base = if (2..=36).contains(&base) { base } else { 10 };
    let sign = negative.then_some('-' as u32);
    let digits = digits(magnitude, base as u32, false);
    let text = sign.into_iter().chain(digits.into_iter().map(u32::from));
    let text: Vec<T> = text.map(T::from_code).collect();
    unsafe { put(target, &text) };
    target
}

/// El signo solo se escribe en base diez.
fn split(value: i64, base: i32, mask: u64) -> (u64, bool) {
    if base == 10 && value < 0 {
        (value.unsigned_abs(), true)
    } else {
        (value as u64 & mask, false)
    }
}

unsafe fn write_checked<T: Unit>(
    (magnitude, negative): (u64, bool),
    target: *mut T,
    size: usize,
    base: i32,
) -> i32 {
    let mut buffer = [T::default(); 66];
    unsafe {
        write(magnitude, negative, buffer.as_mut_ptr(), base);
        let text = crate::strings::slice(buffer.as_ptr());
        if text.len() >= size {
            if size > 0 {
                *target = T::default();
            }
            errno::set(ERANGE);
            return ERANGE;
        }
        put(target, text);
    }
    0
}

macro_rules! family {
    ($unit:ty, $strtol:ident $strtoul:ident $strtoi64:ident $strtoui64:ident $strtoll:ident
     $strtoull:ident $strtoimax:ident $strtoumax:ident $strtol_l:ident $strtoul_l:ident
     $strtoi64_l:ident $strtoui64_l:ident $atoi:ident $atol:ident $atoi64:ident $atoll:ident
     $strtod:ident $strtod_l:ident $strtof:ident $strtof_l:ident $atof:ident
     $itoa:ident $ltoa:ident $ultoa:ident $i64toa:ident $ui64toa:ident
     $itoa_s:ident $ltoa_s:ident $ultoa_s:ident $i64toa_s:ident $ui64toa_s:ident) => {
        family!(@signed $unit, i32, i32::MIN as i64, i32::MAX as i64, $strtol);
        family!(@signed $unit, i64, i64::MIN, i64::MAX, $strtoi64 $strtoll $strtoimax);
        family!(@unsigned $unit, u32, $strtoul);
        family!(@unsigned $unit, u64, $strtoui64 $strtoull $strtoumax);
        family!(@local $unit, i32, $strtol_l = $strtol);
        family!(@local $unit, u32, $strtoul_l = $strtoul);
        family!(@local $unit, i64, $strtoi64_l = $strtoi64);
        family!(@local $unit, u64, $strtoui64_l = $strtoui64);

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $atoi(text: *const $unit) -> i32 {
            unsafe { $strtol(text, core::ptr::null_mut(), 10) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $atol(text: *const $unit) -> i32 {
            unsafe { $strtol(text, core::ptr::null_mut(), 10) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $atoi64(text: *const $unit) -> i64 {
            unsafe { $strtoi64(text, core::ptr::null_mut(), 10) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $atoll(text: *const $unit) -> i64 {
            unsafe { $strtoi64(text, core::ptr::null_mut(), 10) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $strtod(text: *const $unit, end: *mut *const $unit) -> f64 {
            unsafe { float(text, end, modern()) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $strtod_l(
            text: *const $unit,
            end: *mut *const $unit,
            _locale: u64,
        ) -> f64 {
            unsafe { float(text, end, modern()) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $strtof(text: *const $unit, end: *mut *const $unit) -> f32 {
            unsafe { float(text, end, true) as f32 }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $strtof_l(
            text: *const $unit,
            end: *mut *const $unit,
            _locale: u64,
        ) -> f32 {
            unsafe { float(text, end, true) as f32 }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $atof(text: *const $unit) -> f64 {
            unsafe { float(text, core::ptr::null_mut(), modern()) }
        }

        family!(@write $unit, i32, u32::MAX as u64, $itoa $itoa_s);
        family!(@write $unit, i32, u32::MAX as u64, $ltoa $ltoa_s);
        family!(@write $unit, i64, u64::MAX, $i64toa $i64toa_s);

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ultoa(value: u32, target: *mut $unit, base: i32) -> *mut $unit {
            unsafe { write(value as u64, false, target, base) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ui64toa(value: u64, target: *mut $unit, base: i32) -> *mut $unit {
            unsafe { write(value, false, target, base) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ultoa_s(
            value: u32,
            target: *mut $unit,
            size: usize,
            base: i32,
        ) -> i32 {
            unsafe { write_checked((value as u64, false), target, size, base) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ui64toa_s(
            value: u64,
            target: *mut $unit,
            size: usize,
            base: i32,
        ) -> i32 {
            unsafe { write_checked((value, false), target, size, base) }
        }
    };
    (@signed $unit:ty, $kind:ty, $minimum:expr, $maximum:expr, $($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(text: *const $unit, end: *mut *const $unit, base: i32) -> $kind {
            unsafe { signed(text, end, base, $minimum, $maximum) as $kind }
        }
    )* };
    (@unsigned $unit:ty, $kind:ty, $($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(text: *const $unit, end: *mut *const $unit, base: i32) -> $kind {
            unsafe { unsigned(text, end, base, <$kind>::MAX as u64) as $kind }
        }
    )* };
    (@local $unit:ty, $kind:ty, $name:ident = $base_name:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            text: *const $unit,
            end: *mut *const $unit,
            base: i32,
            _locale: u64,
        ) -> $kind {
            unsafe { $base_name(text, end, base) }
        }
    };
    (@write $unit:ty, $kind:ty, $mask:expr, $name:ident $checked:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(value: $kind, target: *mut $unit, base: i32) -> *mut $unit {
            let (magnitude, negative) = split(value as i64, base, $mask);
            unsafe { write(magnitude, negative, target, base) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $checked(
            value: $kind,
            target: *mut $unit,
            size: usize,
            base: i32,
        ) -> i32 {
            unsafe { write_checked(split(value as i64, base, $mask), target, size, base) }
        }
    };
}

family!(u8, strtol strtoul _strtoi64 _strtoui64 strtoll strtoull strtoimax strtoumax
    _strtol_l _strtoul_l _strtoi64_l _strtoui64_l atoi atol _atoi64 atoll
    strtod _strtod_l strtof _strtof_l atof
    _itoa _ltoa _ultoa _i64toa _ui64toa _itoa_s _ltoa_s _ultoa_s _i64toa_s _ui64toa_s);
family!(u16, wcstol wcstoul _wcstoi64 _wcstoui64 wcstoll wcstoull wcstoimax wcstoumax
    _wcstol_l _wcstoul_l _wcstoi64_l _wcstoui64_l _wtoi _wtol _wtoi64 _wtoll
    wcstod _wcstod_l wcstof _wcstof_l _wtof
    _itow _ltow _ultow _i64tow _ui64tow _itow_s _ltow_s _ultow_s _i64tow_s _ui64tow_s);

/// ¿Se ha iniciado el proceso como los de `ucrtbase`? Las dos bibliotecas de
/// Windows difieren en algunos detalles.
pub fn modern() -> bool {
    crate::start::is_modern()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _atodbl(target: *mut f64, text: *const u8) -> i32 {
    let found = parse_float(|i| unsafe { *text.add(i) } as u32, false);
    unsafe { *target = found.value };
    if found.out_of_range { 3 } else { 0 }
}
