//! Functions of the C library that only some popular apps ask for.

use crate::errno::{self, EINVAL, thread_data};
use crate::locale::{___mb_cur_max_func, mbstowcs_s, wcstombs_s};
use crate::math::{asinh, exp, expm1, log1p, sin, sinh, sqrt};
use crate::strings;
use alloc::format;
use core::f64::consts::PI;
use core::ptr;

/// For Microsoft, `long double` is the same as `double`.
#[unsafe(no_mangle)]
pub extern "C" fn expm1l(x: f64) -> f64 {
    expm1(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn log1pl(x: f64) -> f64 {
    log1p(x)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strtold_l(text: *const u8, end: *mut *const u8, _locale: u64) -> f64 {
    unsafe { crate::convert::strtod(text, end) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _atof_l(text: *const u8, _locale: u64) -> f64 {
    unsafe { crate::convert::strtod(text, ptr::null_mut()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_l_func(_locale: u64) -> i32 {
    ___mb_cur_max_func()
}

/// Those of `tmpfile` are deleted by themselves when they are closed, so there is nothing to count.
#[unsafe(no_mangle)]
pub extern "C" fn _rmtmp() -> i32 {
    0
}

/// What is common to the two sizes of date.
unsafe fn date_text(target: *mut u8, size: usize, text: *const u8) -> i32 {
    unsafe {
        if target.is_null() || size == 0 || text.is_null() {
            if !target.is_null() && size != 0 {
                *target = 0;
            }
            errno::set(EINVAL);
            return EINVAL;
        }
        strings::strcpy_s(target, size, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ctime64_s(target: *mut u8, size: usize, time: *const i64) -> i32 {
    unsafe {
        let is_valid = !time.is_null() && *time >= 0;
        let text = is_valid.then(|| crate::time::_ctime64(time));
        date_text(target, size, text.unwrap_or(ptr::null()))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ctime32_s(target: *mut u8, size: usize, time: *const i32) -> i32 {
    unsafe {
        let is_valid = !time.is_null() && *time >= 0;
        let text = is_valid.then(|| crate::time::_ctime32(time));
        date_text(target, size, text.unwrap_or(ptr::null()))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbsrtowcs_s(
    done: *mut usize,
    target: *mut u16,
    size: usize,
    source: *mut *const u8,
    maximum: usize,
    _state: *mut u32,
) -> i32 {
    unsafe {
        let status = mbstowcs_s(done, target, size, *source, maximum);
        if status == 0 && !target.is_null() {
            *source = ptr::null();
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsrtombs_s(
    done: *mut usize,
    target: *mut u8,
    size: usize,
    source: *mut *const u16,
    maximum: usize,
    _state: *mut u32,
) -> i32 {
    unsafe {
        let status = wcstombs_s(done, target, size, *source, maximum);
        if status == 0 && !target.is_null() {
            *source = ptr::null();
        }
        status
    }
}

/// Leaves the digits in the memory of the thread.
unsafe fn digits(text: &str, value: f64, sign: *mut i32) -> *const u8 {
    unsafe { *sign = value.is_sign_negative() as i32 };
    let target = &mut thread_data().digits;
    target.clear();
    target.extend_from_slice(text.as_bytes());
    target.push(0);
    target.as_ptr()
}

/// The digits with so many of them after the decimal point, and where that point goes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fcvt(
    value: f64,
    count: i32,
    point: *mut i32,
    sign: *mut i32,
) -> *const u8 {
    let text = format!("{:.*}", count.clamp(0, 340) as usize, value.abs());
    let (whole, decimals) = text.split_once('.').unwrap_or((&text, ""));
    let whole = whole.trim_start_matches('0');
    let significant = match whole {
        "" if value != 0.0 => decimals.trim_start_matches('0'),
        _ => decimals,
    };
    unsafe {
        *point = match whole {
            "" => -((decimals.len() - significant.len()) as i32),
            _ => whole.len() as i32,
        };
        digits(&format!("{whole}{significant}"), value, sign)
    }
}

/// So many digits in all.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ecvt(
    value: f64,
    count: i32,
    point: *mut i32,
    sign: *mut i32,
) -> *const u8 {
    let count = count.clamp(0, 340) as usize;
    let text = format!("{:.*e}", count.max(1) - 1, value.abs());
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let text = mantissa.replace('.', "");
    unsafe {
        *point = match value {
            0.0 => 0,
            _ => exponent.parse::<i32>().unwrap_or(0) + 1,
        };
        digits(&text[..count.min(text.len())], value, sign)
    }
}

// --- Bessel functions of the second kind ---

/// The integral between two points, by Gauss's rule in pieces of the same size.
fn integral(from: f64, to: f64, pieces: usize, value: impl Fn(f64) -> f64) -> f64 {
    const POINTS: [(f64, f64); 4] = [
        (0.183_434_642_495_649_8, 0.362_683_783_378_362),
        (0.525_532_409_916_329, 0.313_706_645_877_887_3),
        (0.796_666_477_413_626_7, 0.222_381_034_453_374_48),
        (0.960_289_856_497_536_2, 0.101_228_536_290_376_26),
    ];
    let half = (to - from) / pieces as f64 / 2.0;
    let piece = |at: usize| {
        let middle = from + half * (2 * at + 1) as f64;
        let pair = |&(x, weight): &(f64, f64)| {
            weight * (value(middle - half * x) + value(middle + half * x))
        };
        POINTS.iter().map(pair).sum::<f64>()
    };
    half * (0..pieces).map(piece).sum::<f64>()
}

/// Order 0 or 1, through its integral.
fn second_kind(order: i32, x: f64) -> f64 {
    let n = order as f64;
    // From here on, what it tends to is as exact.
    if x > 1e5 {
        let phase = x - (n / 2.0 + 0.25) * PI + (4.0 * n * n - 1.0) / (8.0 * x);
        return sqrt(2.0 / (PI * x)) * sin(phase);
    }
    let pieces = 32 + (x / 2.0) as usize;
    let waves = integral(0.0, PI, pieces, |angle| sin(x * sin(angle) - n * angle));
    // Beyond, what is added no longer counts.
    let end = asinh(50.0 / x);
    let tail = integral(0.0, end, 64, |t| {
        let sine = sinh(t);
        let factor = if order == 0 { 1.0 } else { sine };
        2.0 * factor * exp(-x * sine)
    });
    (waves - tail) / PI
}

#[unsafe(no_mangle)]
pub extern "C" fn _yn(order: i32, x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x < 0.0 {
        return f64::NAN;
    }
    if x == f64::INFINITY {
        return 0.0;
    }
    let sign = if order < 0 && order % 2 != 0 {
        -1.0
    } else {
        1.0
    };
    let order = order.unsigned_abs();
    let (mut previous, mut current) = (second_kind(0, x), second_kind(1, x));
    if order == 0 {
        return previous;
    }
    for at in 1..order {
        (previous, current) = (current, 2.0 * at as f64 / x * current - previous);
        if current.is_infinite() {
            break;
        }
    }
    sign * current
}

#[unsafe(no_mangle)]
pub extern "C" fn _y0(x: f64) -> f64 {
    _yn(0, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _y1(x: f64) -> f64 {
    _yn(1, x)
}
