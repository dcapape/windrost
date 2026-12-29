//! Mathematics: what `<complex>` and `<random>` call.
//!
//! The approximations are those of `xexp.cpp`, `xcosh.cpp` and `xsinh.cpp` of Microsoft's standard
//! library, so that the last bit is the same too.

use crate::crt::{_errno, ERANGE};
use core::num::FpCategory;

/// Values of `fpclassify`.
mod class {
    pub const NORMAL: i16 = -1;
    pub const SUBNORMAL: i16 = -2;
    pub const ZERO: i16 = 0;
    pub const INFINITE: i16 = 1;
    pub const NAN: i16 = 2;
}

fn class_of(category: FpCategory) -> i16 {
    match category {
        FpCategory::Nan => class::NAN,
        FpCategory::Infinite => class::INFINITE,
        FpCategory::Zero => class::ZERO,
        FpCategory::Subnormal => class::SUBNORMAL,
        FpCategory::Normal => class::NORMAL,
    }
}

//= _Dtest | _LDtest
pub unsafe extern "C" fn _Dtest(x: *const f64) -> i16 {
    class_of(unsafe { *x }.classify())
}

//= _FDtest
pub unsafe extern "C" fn _FDtest(x: *const f32) -> i16 {
    class_of(unsafe { *x }.classify())
}

/// `x * 2^exponent`, rounding only once.
fn scale(x: f64, exponent: i32) -> f64 {
    const STEP: i32 = 900;
    let power = |exponent: i32| f64::from_bits(((exponent + 1023) as u64) << 52);
    // What rounds is the last step, if the result is subnormal: before, either there is nothing to
    // round or nothing is going to be left.
    let mut x = x * power(exponent % STEP);
    for _ in 0..(exponent / STEP).abs() {
        x *= power(STEP * exponent.signum());
    }
    x
}

/// `x = y * e^x * 2^offset`, and the class of what comes out.
//= _Exp | _LExp
pub unsafe extern "C" fn _Exp(x: *mut f64, y: f64, offset: i16) -> i16 {
    const LIMIT: f64 = 1842.0;
    const INFINITY: f64 = f64::INFINITY;
    const INVERSE_LN2: f64 = 1.442_695_040_888_963_4;
    const LN2_HIGH: f64 = 22713.0 / 32768.0;
    const LN2_LOW: f64 = 1.428_606_820_309_417_2e-6;
    const EPSILON: f64 = 1.0 / (1u64 << 54) as f64;
    let result = unsafe { &mut *x };
    let x = *result;
    if y == 0.0 {
        *result = y;
        return class::ZERO;
    }
    let (mut value, mut exponent) = (y, 0);
    if x < -LIMIT {
        value *= 0.0;
    } else if x > LIMIT {
        value *= INFINITY;
    } else {
        let whole = x * INVERSE_LN2;
        exponent += (whole + if whole < 0.0 { -0.5 } else { 0.5 }) as i16 as i32;
        let whole = exponent as f64;
        let rest = (x - whole * LN2_HIGH) - whole * LN2_LOW;
        if !(-EPSILON < rest && rest < EPSILON) {
            let z = rest * rest;
            let w = (30.01511290683317 * z + 3362.72154416553028) * z + 30265.40189360949691;
            let g = rest * ((z + 420.30235984910635) * z + 15132.70094680474802);
            value = (w + g) / (w - g) * 2.0 * y;
            exponent -= 1;
        }
    }
    let exponent = exponent + offset as i32;
    *result = scale(value, exponent);
    match result.classify() {
        FpCategory::Zero => class::ZERO,
        FpCategory::Infinite => class::INFINITE,
        FpCategory::Nan => class::NAN,
        _ => class::NORMAL,
    }
}

//= _FExp
pub unsafe extern "C" fn _FExp(x: *mut f32, y: f32, offset: i16) -> i16 {
    const LIMIT: f32 = 229.0;
    const INFINITY: f32 = f32::INFINITY;
    const INVERSE_LN2: f32 = 1.442_695_1;
    const LN2_HIGH: f32 = 22713.0 / 32768.0;
    const LN2_LOW: f32 = 1.428_606_8e-6;
    const EPSILON: f32 = 1.0 / (1u32 << 25) as f32;
    let result = unsafe { &mut *x };
    let x = *result;
    if y == 0.0 {
        *result = y;
        return class::ZERO;
    }
    let (mut value, mut exponent) = (y, 0);
    if x < -LIMIT {
        value *= 0.0;
    } else if x > LIMIT {
        value *= INFINITY;
    } else {
        let whole = x * INVERSE_LN2;
        exponent += (whole + if whole < 0.0 { -0.5 } else { 0.5 }) as i16 as i32;
        let whole = exponent as f32;
        let rest = (x - whole * LN2_HIGH) - whole * LN2_LOW;
        if !(-EPSILON < rest && rest < EPSILON) {
            let z = rest * rest;
            let w = 12.01517514 * z + 120.18228722;
            let g = rest * (z + 60.09114349);
            value = (w + g) / (w - g) * 2.0 * y;
            exponent -= 1;
        }
    }
    let exponent = exponent + offset as i32;
    // With twice the precision, only the last conversion rounds.
    *result = scale(value as f64, exponent) as f32;
    match result.classify() {
        FpCategory::Zero => class::ZERO,
        FpCategory::Infinite => class::INFINITE,
        FpCategory::Nan => class::NAN,
        _ => class::NORMAL,
    }
}

/// Sets `errno` if the result does not fit.
fn check(class: i16) {
    if class == class::ZERO || class == class::INFINITE {
        // SAFETY: it is the one of this thread.
        unsafe { *_errno() = ERANGE };
    }
}

/// From here on, `e^-x` does not count.
const BIG: f64 = (48.0 + 4.0 + 2.0) * 0.347;
const FLOAT_BIG: f32 = (16.0 + 7.0 + 2.0) * 0.347;

//= _Cosh | _LCosh
pub extern "C" fn _Cosh(x: f64, y: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return x;
    }
    if x == 0.0 || y == 0.0 {
        return y;
    }
    let mut x = x.abs();
    // SAFETY: it only touches its own copy.
    unsafe {
        if x < BIG {
            _Exp(&mut x, 1.0, -1);
            return y * (x + 0.25 / x);
        }
        check(_Exp(&mut x, y, -1));
    }
    x
}

//= _FCosh
pub extern "C" fn _FCosh(x: f32, y: f32) -> f32 {
    if x.is_nan() || x.is_infinite() {
        return x;
    }
    if x == 0.0 || y == 0.0 {
        return y;
    }
    let mut x = x.abs();
    // SAFETY: it only touches its own copy.
    unsafe {
        if x < FLOAT_BIG {
            _FExp(&mut x, 1.0, -1);
            return y * (x + 0.25 / x);
        }
        check(_FExp(&mut x, y, -1));
    }
    x
}

//= _Sinh | _LSinh
pub extern "C" fn _Sinh(x: f64, y: f64) -> f64 {
    const POLYNOMIAL: [f64; 6] = [
        0.0000000001632881,
        0.0000000250483893,
        0.0000027557344615,
        0.0001984126975233,
        0.0083333333334816,
        0.1666666666666574,
    ];
    const TINY: f64 = 1.0 / (1u32 << 27) as f64;
    if x.is_nan() {
        return x;
    }
    let is_negative = x < 0.0;
    if y == 0.0 {
        let zero = if x == 0.0 { x * y } else { y };
        return if is_negative { -zero } else { zero };
    }
    if x == 0.0 {
        return x * y;
    }
    if x.is_infinite() {
        return x;
    }
    let mut x = x.abs();
    // SAFETY: it only touches its own copy.
    unsafe {
        if x < TINY {
            x *= y;
        } else if x < 1.0 {
            let w = x * x;
            let sum = POLYNOMIAL[1..]
                .iter()
                .fold(POLYNOMIAL[0], |sum, term| sum * w + term);
            x += x * w * sum;
            x *= y;
        } else if x < BIG {
            _Exp(&mut x, 1.0, -1);
            x = y * (x - 0.25 / x);
        } else {
            check(_Exp(&mut x, y, -1));
        }
    }
    if is_negative { -x } else { x }
}

//= _FSinh
pub extern "C" fn _FSinh(x: f32, y: f32) -> f32 {
    const TINY: f32 = 1.0 / (1u32 << 12) as f32;
    if x.is_nan() {
        return x;
    }
    let is_negative = x < 0.0;
    if y == 0.0 {
        let zero = if x == 0.0 { x * y } else { y };
        return if is_negative { -zero } else { zero };
    }
    if x == 0.0 {
        return x * y;
    }
    if x.is_infinite() {
        return x;
    }
    let mut x = x.abs();
    // SAFETY: it only touches its own copy.
    unsafe {
        if x < TINY {
            x *= y;
        } else if x < 1.0 {
            let w = x * x;
            x += ((0.00020400 * w + 0.00832983) * w + 0.16666737) * w * x;
            x *= y;
        } else if x < FLOAT_BIG {
            _FExp(&mut x, 1.0, -1);
            x = y * (x - 0.25 / x);
        } else {
            check(_FExp(&mut x, y, -1));
        }
    }
    if is_negative { -x } else { x }
}

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn lgamma(x: f64) -> f64;
}

//= double _XLgamma(double) | ldouble _XLgamma(ldouble)
pub extern "C" fn log_gamma(x: f64) -> f64 {
    // SAFETY: it only calculates.
    unsafe { lgamma(x) }
}

//= float _XLgamma(float)
pub extern "C" fn log_gamma_float(x: f32) -> f32 {
    log_gamma(x as f64) as f32
}

// --- Numbers of 128 bits, which `linear_congruential_engine` keeps in pieces of 32 ---

type Pieces = [u64; 5];

fn join(pieces: &Pieces) -> u128 {
    let low = (pieces[1] << 32).wrapping_add(pieces[0]);
    let high = (pieces[3] << 32).wrapping_add(pieces[2]);
    (high as u128) << 64 | low as u128
}

fn split(value: u128) -> Pieces {
    let piece = |at: u32| (value >> (32 * at)) as u32 as u64;
    [piece(0), piece(1), piece(2), piece(3), 0]
}

//= u64 _MP_Get(u64*)
pub unsafe extern "C" fn _MP_Get(number: *const Pieces) -> u64 {
    join(unsafe { &*number }) as u64
}

//= void _MP_Add(u64*,u64)
pub unsafe extern "C" fn _MP_Add(number: *mut Pieces, more: u64) {
    unsafe { *number = split(join(&*number).wrapping_add(more as u128)) };
}

//= void _MP_Mul(u64*,u64,u64)
pub unsafe extern "C" fn _MP_Mul(number: *mut Pieces, first: u64, second: u64) {
    unsafe { *number = split(first as u128 * second as u128) };
}

//= void _MP_Rem(u64*,u64)
pub unsafe extern "C" fn _MP_Rem(number: *mut Pieces, divisor: u64) {
    unsafe { *number = split(join(&*number) % divisor as u128) };
}
