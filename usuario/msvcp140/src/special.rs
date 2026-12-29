//! The special functions of `<cmath>` since C++17, which Windows has in `msvcp140_2.dll`: orthogonal
//! polynomials, elliptic integrals, Bessel functions, the exponential integral, beta and zeta.
//!
//! The ones for `float` are calculated as `double`. Out of its domain, a function gives NaN and
//! leaves `EDOM` in `errno`.

use crate::crt::_errno;
use core::f64::consts::{FRAC_1_PI, FRAC_2_PI, FRAC_PI_2, LN_2, PI};
use libm::{atan, atanh, cos, exp, fabs, floor, lgamma, log, log1p, pow, sin, sqrt, tgamma};

const EULER: f64 = 0.577_215_664_901_532_9;
const EPSILON: f64 = f64::EPSILON;
const EDOM: i32 = 33;

fn domain_error() -> f64 {
    // SAFETY: it is the variable of this thread.
    unsafe { *_errno() = EDOM };
    f64::NAN
}

/// `1 / Γ(1 + z) = Σ INVERSE_GAMMA[k] z^k`.
const INVERSE_GAMMA: [f64; 20] = [
    1.0,
    EULER,
    -0.655_878_071_520_253_9,
    -0.042_002_635_034_095_24,
    0.166_538_611_382_291_48,
    -0.042_197_734_555_544_33,
    -0.009_621_971_527_876_973,
    0.007_218_943_246_663_1,
    -0.001_165_167_591_859_065_2,
    -0.000_215_241_674_114_950_98,
    0.000_128_050_282_388_116_2,
    -2.013_485_478_078_824e-5,
    -1.250_493_482_142_670_6e-6,
    1.133_027_231_981_696e-6,
    -2.056_338_416_977_607e-7,
    6.116_095_104_481_416e-9,
    5.002_007_644_469_223e-9,
    -1.181_274_570_487_02e-9,
    1.043_426_711_691_100_5e-10,
    7.782_263_439_905_071e-12,
];

/// The terms of `INVERSE_GAMMA` with odd or even powers, as a polynomial of `z²`.
fn half_inverse_gamma(start: usize, square: f64) -> f64 {
    let terms = INVERSE_GAMMA[start..].iter().step_by(2);
    terms.rev().fold(0.0, |all, term| all * square + term)
}

/// `e^x` times something, even if `e^x` does not fit.
fn times_exp(value: f64, x: f64) -> f64 {
    let half = exp(x / 2.0);
    value * half * half
}

// --- Polynomials ---

/// Goes up a recurrence from the terms 0 and 1 to `n`.
fn climb(n: u32, zero: f64, one: f64, next: impl Fn(f64, f64, f64) -> f64) -> f64 {
    if n == 0 {
        return zero;
    }
    let (mut before, mut now) = (zero, one);
    for i in 1..n {
        (before, now) = (now, next(i as f64, now, before));
    }
    now
}

fn hermite(n: u32, x: f64) -> f64 {
    climb(n, 1.0, 2.0 * x, |i, now, before| {
        2.0 * (x * now - i * before)
    })
}

fn laguerre(n: u32, x: f64) -> f64 {
    assoc_laguerre(n, 0, x)
}

fn assoc_laguerre(n: u32, m: u32, x: f64) -> f64 {
    let m = m as f64;
    climb(n, 1.0, 1.0 + m - x, |i, now, before| {
        ((2.0 * i + 1.0 + m - x) * now - (i + m) * before) / (i + 1.0)
    })
}

fn legendre(l: u32, x: f64) -> f64 {
    if fabs(x) > 1.0 {
        return domain_error();
    }
    climb(l, 1.0, x, |i, now, before| {
        ((2.0 * i + 1.0) * x * now - i * before) / (i + 1.0)
    })
}

fn assoc_legendre(l: u32, m: u32, x: f64) -> f64 {
    if fabs(x) > 1.0 {
        return domain_error();
    }
    if m > l {
        return 0.0;
    }
    let side = sqrt((1.0 - x) * (1.0 + x));
    let first = (1..=m).fold(1.0, |all, i| all * (2 * i as u64 - 1) as f64 * side);
    let m = m as f64;
    climb(
        l - m as u32,
        first,
        x * (2.0 * m + 1.0) * first,
        |i, now, before| ((2.0 * (i + m) + 1.0) * x * now - (i + 2.0 * m) * before) / (i + 1.0),
    )
}

fn sph_legendre(l: u32, m: u32, theta: f64) -> f64 {
    if m > l {
        return 0.0;
    }
    let (x, side) = (cos(theta), sin(theta));
    // Already with the factor that makes them have the same size, so that nothing overflows.
    let first = (1..=m).fold(sqrt(0.25 * FRAC_1_PI), |all, i| {
        let i = i as f64;
        -all * side * sqrt((2.0 * i + 1.0) / (2.0 * i))
    });
    let m = m as f64;
    let factor = |l: f64| sqrt((4.0 * l * l - 1.0) / ((l - m) * (l + m)));
    let second = x * factor(m + 1.0) * first;
    climb(l - m as u32, first, second, |i, now, before| {
        let l = i + m;
        factor(l + 1.0) * (x * now - before / factor(l))
    })
}

// --- Beta and zeta ---

/// What Stirling's formula lacks to be `ln Γ(x)`.
fn stirling_rest(x: f64) -> f64 {
    let square = 1.0 / (x * x);
    (1.0 / 12.0 - square * (1.0 / 360.0 - square * (1.0 / 1260.0 - square / 1680.0))) / x
}

fn beta(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x <= 0.0 || y <= 0.0 {
        return domain_error();
    }
    let (big, small) = if x > y { (x, y) } else { (y, x) };
    let sum = big + small;
    if sum < 170.0 {
        if small < EPSILON {
            // The two others are almost the same.
            return if big < EPSILON {
                1.0 / big + 1.0 / small
            } else {
                1.0 / small
            };
        }
        return tgamma(big) / tgamma(sum) * tgamma(small);
    }
    // `Γ(big) / Γ(sum)`, with its logarithm.
    let ratio = -(big - 0.5) * log1p(small / big) + stirling_rest(big) - stirling_rest(sum);
    if small < 10.0 {
        return tgamma(small) * exp(ratio + small) * pow(sum, -small);
    }
    let ratio = ratio + stirling_rest(small) + small * log(small / sum);
    exp(ratio) * sqrt(2.0 * PI / small)
}

fn zeta(s: f64) -> f64 {
    /// Bernoulli's numbers, each one divided by the factorial of its place.
    const TERMS: [f64; 9] = [
        1.0 / 12.0,
        -1.0 / 720.0,
        1.0 / 30_240.0,
        -1.0 / 1_209_600.0,
        1.0 / 47_900_160.0,
        -691.0 / 1_307_674_368_000.0,
        1.0 / 74_724_249_600.0,
        -3617.0 / 10_670_622_842_880_000.0,
        43867.0 / 5_109_094_217_170_944_000.0,
    ];
    const COUNT: u32 = 12;
    if s == 1.0 {
        return domain_error();
    }
    if s > 60.0 {
        return 1.0 + pow(2.0, -s);
    }
    if s < 0.0 {
        if s % 2.0 == 0.0 {
            return 0.0;
        }
        // The other side, by reflection.
        let other = 1.0 - s;
        let sign = sin(FRAC_PI_2 * (s % 4.0));
        let size = if other < 170.0 {
            pow(2.0 * PI, -other) * tgamma(other)
        } else {
            exp(lgamma(other) - other * log(2.0 * PI))
        };
        return 2.0 * sign * size * zeta(other);
    }
    // The first terms, and the others as an integral with its corrections.
    let last = COUNT as f64;
    let mut sum: f64 = (1..COUNT).rev().map(|n| pow(n as f64, -s)).sum();
    let power = pow(last, -s);
    sum += power * (last / (s - 1.0) + 0.5);
    let mut factor = s * power / last;
    for (i, term) in TERMS.iter().enumerate() {
        sum += term * factor;
        let place = s + 2.0 * i as f64;
        factor *= (place + 1.0) * (place + 2.0) / (last * last);
    }
    sum
}

// --- The exponential integral ---

fn expint(x: f64) -> f64 {
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x < -1.0 {
        // As a continued fraction, from the end.
        let x = -x;
        let count = 20 + (90.0 / x) as i32;
        let fraction = (1..=count).rev().fold(0.0, |rest, i| {
            let i = i as f64;
            i / (1.0 + i / (x + rest))
        });
        return -exp(-x) / (x + fraction);
    }
    if x <= 40.0 {
        let (mut term, mut sum, mut k) = (1.0, 0.0, 1.0);
        loop {
            term *= x / k;
            sum += term / k;
            if fabs(term / k) <= EPSILON / 4.0 * fabs(sum) {
                return EULER + log(fabs(x)) + sum;
            }
            k += 1.0;
        }
    }
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    while term > EPSILON / 4.0 && k < x {
        term *= k / x;
        sum += term;
        k += 1.0;
    }
    times_exp(sum / x, x)
}

// --- Elliptic integrals, with the symmetric ones of Carlson ---

/// `R_C(x, y)`.
fn carlson_c(x: f64, y: f64) -> f64 {
    if x == 0.0 {
        return FRAC_PI_2 / sqrt(y);
    }
    let u = (y - x) / x;
    let shape = if fabs(u) < 0.002 {
        1.0 - u * (1.0 / 3.0 - u * (1.0 / 5.0 - u * (1.0 / 7.0 - u * (1.0 / 9.0 - u / 11.0))))
    } else if u > 0.0 {
        atan(sqrt(u)) / sqrt(u)
    } else {
        atanh(sqrt(-u)) / sqrt(-u)
    };
    shape / sqrt(x)
}

/// How far apart they can be for the final series to be exact.
const CLOSE: f64 = 0.0015;

/// `R_F(x, y, z)`.
fn carlson_f(mut x: f64, mut y: f64, mut z: f64) -> f64 {
    if (x == 0.0) as i32 + (y == 0.0) as i32 + (z == 0.0) as i32 > 1 {
        return f64::INFINITY;
    }
    loop {
        let mean = (x + y + z) / 3.0;
        let [dx, dy, dz] = [x, y, z].map(|value| (mean - value) / mean);
        if fabs(dx).max(fabs(dy)).max(fabs(dz)) < CLOSE {
            let second = dx * dy - dz * dz;
            let third = dx * dy * dz;
            let series = 1.0 + second * (second / 24.0 - 0.1 - 3.0 / 44.0 * third) + third / 14.0;
            return series / sqrt(mean);
        }
        let [rx, ry, rz] = [x, y, z].map(sqrt);
        let step = rx * (ry + rz) + ry * rz;
        [x, y, z] = [x, y, z].map(|value| 0.25 * (value + step));
    }
}

/// `R_J(x, y, z, p)`, with `p` positive. `R_D(x, y, z)` is the one with `p = z`.
fn carlson_j(mut x: f64, mut y: f64, mut z: f64, mut p: f64) -> f64 {
    let (mut sum, mut factor) = (0.0, 1.0);
    loop {
        let mean = 0.2 * (x + y + z + 2.0 * p);
        let [dx, dy, dz, dp] = [x, y, z, p].map(|value| (mean - value) / mean);
        if fabs(dx).max(fabs(dy)).max(fabs(dz)).max(fabs(dp)) < CLOSE {
            let second = dx * dy + dx * dz + dy * dz;
            let third = dx * dy * dz;
            let square = dp * dp;
            let e2 = second - 3.0 * square;
            let e3 = third + 2.0 * dp * (second - square);
            let series = 1.0
                + e2 * (-3.0 / 14.0 + 9.0 / 88.0 * e2 - 9.0 / 52.0 * e3)
                + third * (1.0 / 6.0 + dp * (-3.0 / 11.0 + 3.0 / 26.0 * dp))
                + dp * second * (1.0 / 3.0 - 3.0 / 22.0 * dp)
                - dp * square / 3.0;
            return 3.0 * sum + factor * series / (mean * sqrt(mean));
        }
        let [rx, ry, rz] = [x, y, z].map(sqrt);
        let step = rx * (ry + rz) + ry * rz;
        let alpha = p * (rx + ry + rz) + rx * ry * rz;
        let beta = p * (p + step) * (p + step);
        sum += factor * carlson_c(alpha * alpha, beta);
        factor *= 0.25;
        [x, y, z, p] = [x, y, z, p].map(|value| 0.25 * (value + step));
    }
}

/// The three kinds between zero and an angle, which is at most a right angle: the third one if there
/// is a `nu`. `None` out of the domain.
struct Elliptic {
    first: f64,
    second: f64,
    third: f64,
}

fn elliptic(k: f64, nu: f64, s: f64, c: f64) -> Option<Elliptic> {
    let square = s * s;
    let y = (1.0 - k * s) * (1.0 + k * s);
    let p = 1.0 - nu * square;
    if y < 0.0 || p <= 0.0 {
        return None;
    }
    let x = c * c;
    let first = s * carlson_f(x, y, 1.0);
    let cube = s * square / 3.0;
    let second = if first.is_infinite() {
        // With `k = 1` it is the sine.
        s
    } else {
        first - k * k * cube * carlson_j(x, y, 1.0, 1.0)
    };
    let third = if nu == 0.0 || first.is_infinite() {
        first
    } else {
        first + nu * cube * carlson_j(x, y, 1.0, p)
    };
    Some(Elliptic {
        first,
        second,
        third,
    })
}

/// The same for any angle: each half turn adds twice the complete integral.
fn elliptic_to(k: f64, nu: f64, phi: f64, part: fn(Elliptic) -> f64) -> f64 {
    if phi.is_infinite() {
        return domain_error();
    }
    let turns = floor(fabs(phi) / PI + 0.5);
    const PI_LOW: f64 = 1.224_646_799_147_353_2e-16;
    let rest = fabs(phi) - turns * PI - turns * PI_LOW;
    let Some(values) = elliptic(k, nu, sin(rest), cos(rest)) else {
        return domain_error();
    };
    let mut value = part(values);
    if turns != 0.0 {
        let Some(complete) = elliptic(k, nu, 1.0, 0.0) else {
            return domain_error();
        };
        value += 2.0 * turns * part(complete);
    }
    if phi < 0.0 { -value } else { value }
}

fn complete(k: f64, nu: f64, part: fn(Elliptic) -> f64) -> f64 {
    elliptic(k, nu, 1.0, 0.0).map_or_else(domain_error, part)
}

fn comp_ellint_1(k: f64) -> f64 {
    complete(k, 0.0, |all| all.first)
}

fn comp_ellint_2(k: f64) -> f64 {
    complete(k, 0.0, |all| all.second)
}

fn comp_ellint_3(k: f64, nu: f64) -> f64 {
    complete(k, nu, |all| all.third)
}

fn ellint_1(k: f64, phi: f64) -> f64 {
    elliptic_to(k, 0.0, phi, |all| all.first)
}

fn ellint_2(k: f64, phi: f64) -> f64 {
    elliptic_to(k, 0.0, phi, |all| all.second)
}

fn ellint_3(k: f64, nu: f64, phi: f64) -> f64 {
    elliptic_to(k, nu, phi, |all| all.third)
}

// --- Bessel functions ---

/// `sin πx` and `cos πx`, exact where they are.
fn sin_cos_pi(x: f64) -> (f64, f64) {
    let rest = x % 2.0;
    let quarter = floor(2.0 * rest + 0.5);
    let angle = PI * (rest - 0.5 * quarter);
    let (s, c) = (sin(angle), cos(angle));
    match quarter as i32 & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// `Σ (sign · x²/4)^k / (k! (nu + 1)…(nu + k))`.
fn series(nu: f64, x: f64, sign: f64) -> f64 {
    let quarter = sign * x * x / 4.0;
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    while fabs(term) > EPSILON / 8.0 * fabs(sum) {
        term *= quarter / (k * (nu + k));
        sum += term;
        k += 1.0;
    }
    sum
}

/// `J` (with `sign` -1) or `I` (with 1) when `x` is small next to the order.
fn power_series(nu: f64, x: f64, sign: f64) -> f64 {
    let first = if nu < 100.0 {
        pow(x / 2.0, nu) / tgamma(nu + 1.0)
    } else {
        exp(nu * (log(x) - LN_2) - lgamma(nu + 1.0))
    };
    first * series(nu, x, sign)
}

/// Smallest that a denominator is allowed to be.
const TINY: f64 = 1e-300;

/// `J'/J` (with `sign` 1) or `I'/I` (with -1) of an order, as a continued fraction, and the sign that
/// `J` has.
fn slope(nu: f64, x: f64, sign: f64) -> (f64, f64) {
    let not_zero = |value: f64| if fabs(value) < TINY { TINY } else { value };
    let mut value = not_zero(nu / x);
    let (mut up, mut down) = (value, 0.0);
    let mut positive = 1.0;
    let mut i = 1.0;
    loop {
        let step = 2.0 * (nu + i) / x;
        down = 1.0 / not_zero(step - sign * down);
        up = not_zero(step - sign / up);
        let change = up * down;
        value *= change;
        if down < 0.0 {
            positive = -positive;
        }
        if fabs(change - 1.0) < EPSILON || i > 1e8 {
            return (value, positive);
        }
        i += 1.0;
    }
}

/// `J` and `Y` of an order that is not negative, with `x` positive.
fn bessel_jy(nu: f64, x: f64) -> (f64, f64) {
    if x.is_infinite() {
        return (0.0, 0.0);
    }
    if x > 1e4 && (nu * nu < x || x > 1e7) {
        return far_jy(nu, x);
    }
    let steps = if x < 2.0 {
        floor(nu + 0.5)
    } else {
        floor(nu - x + 1.5).max(0.0)
    };
    // A close order, with which the others can be reached: `Y` grows upwards and `J` downwards.
    let mu = nu - steps;
    let (mut slope_now, sign) = slope(nu, x, 1.0);
    let mut start = sign * 1e-200;
    let mut now = start;
    let mut rise = slope_now * now;
    let mut order = nu;
    for _ in 0..steps as u64 {
        let below = order / x * now + rise;
        order -= 1.0;
        rise = order / x * below - now;
        now = below;
        if fabs(now) > 1e200 {
            now *= 1e-250;
            rise *= 1e-250;
            start *= 1e-250;
        }
    }
    slope_now = rise / now;
    let area = FRAC_2_PI / x;
    let (j, mut y, mut y_next);
    if x < 2.0 {
        (y, y_next) = near_y(mu, x);
        let y_rise = mu / x * y - y_next;
        j = area / (y_rise - slope_now * y);
    } else {
        let (p, q) = far_slope(mu, x);
        let gamma = (p - slope_now) / q;
        let size = sqrt(area / ((p - slope_now) * gamma + q));
        j = if now < 0.0 { -size } else { size };
        y = gamma * j;
        y_next = mu / x * y - (p * y + q * j);
    }
    for i in 1..=steps as u64 {
        if y.is_infinite() {
            break;
        }
        (y, y_next) = (y_next, 2.0 * (mu + i as f64) / x * y_next - y);
    }
    let j = if x * x < 4.0 * (nu + 1.0) {
        power_series(nu, x, -1.0)
    } else {
        j / now * start
    };
    (j, y)
}

/// `Y` of an order between -1/2 and 1/2 and of the next one, by the series of Temme.
fn near_y(mu: f64, x: f64) -> (f64, f64) {
    let angle = PI * mu;
    let ratio = if mu == 0.0 { 1.0 } else { angle / sin(angle) };
    let logarithm = log(2.0 / x);
    let sigma = mu * logarithm;
    let (cosh, sinh_ratio) = {
        let up = exp(sigma);
        let sinh = if fabs(sigma) < 0.1 {
            let square = sigma * sigma;
            1.0 + square / 6.0
                * (1.0 + square / 20.0 * (1.0 + square / 42.0 * (1.0 + square / 72.0)))
        } else {
            (up - 1.0 / up) / (2.0 * sigma)
        };
        ((up + 1.0 / up) / 2.0, sinh)
    };
    let square = mu * mu;
    let gamma_1 = -half_inverse_gamma(1, square);
    let gamma_2 = half_inverse_gamma(0, square);
    let power = pow(x / 2.0, mu);
    let mut f = FRAC_2_PI * ratio * (cosh * gamma_1 + sinh_ratio * logarithm * gamma_2);
    // `1/Γ(1 ± mu)` is `gamma_2 ∓ mu · gamma_1`.
    let mut p = FRAC_1_PI / power / (gamma_2 - mu * gamma_1);
    let mut q = FRAC_1_PI * power / (gamma_2 + mu * gamma_1);
    let half = sin(angle / 2.0);
    let correction = if mu == 0.0 {
        0.0
    } else {
        2.0 / mu * half * half
    };
    let mut term = 1.0;
    let mut sum = f + correction * q;
    let mut next = p;
    let mut k = 1.0;
    loop {
        f = (k * f + p + q) / (k * k - square);
        p /= k - mu;
        q /= k + mu;
        term *= -x * x / 4.0 / k;
        let g = f + correction * q;
        sum += term * g;
        next += term * (p - k * g);
        if fabs(term * g) < EPSILON / 8.0 * fabs(sum) {
            return (-sum, -next * 2.0 / x);
        }
        k += 1.0;
    }
}

/// `p + iq = (J' + iY') / (J + iY)`, as a continued fraction. For `x` from 2 on.
fn far_slope(mu: f64, x: f64) -> (f64, f64) {
    type Complex = (f64, f64);
    let times = |a: Complex, b: Complex| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let inverse = |a: Complex| {
        let size = a.0 * a.0 + a.1 * a.1;
        (a.0 / size, -a.1 / size)
    };
    // The numerators are `(n - 1/2)² - mu²`, and the denominators `2(x + ni)`.
    let numerator = |n: f64| (n - 0.5 - mu) * (n - 0.5 + mu);
    let mut value = (2.0 * x, 2.0);
    let (mut up, mut down) = (value, (0.0, 0.0));
    let mut n = 2.0;
    loop {
        let a = numerator(n);
        let b = (2.0 * x, 2.0 * n);
        let lower = (b.0 + a * down.0, b.1 + a * down.1);
        down = inverse(lower);
        let over = inverse(up);
        up = (b.0 + a * over.0, b.1 + a * over.1);
        let change = times(up, down);
        value = times(value, change);
        if fabs(change.0 - 1.0) + fabs(change.1) < EPSILON || n > 1e5 {
            break;
        }
        n += 1.0;
    }
    let first = inverse(value);
    let a = numerator(1.0) / x;
    // `-1/(2x) + i + (i/x) · a / (…)`.
    (-0.5 / x - a * first.1, 1.0 + a * first.0)
}

/// Hankel's series, for `x` much larger than the order.
fn far_jy(nu: f64, x: f64) -> (f64, f64) {
    let square = 4.0 * nu * nu;
    let (mut p, mut q, mut term, mut k) = (1.0, 0.0, 1.0, 1.0);
    loop {
        let odd = 2.0 * k - 1.0;
        let new = term * (square - odd * odd) / (k * 8.0 * x);
        if fabs(new) >= fabs(term) && k > nu || fabs(new) < EPSILON / 8.0 {
            break;
        }
        term = new;
        match k as u64 & 3 {
            0 => p += term,
            1 => q += term,
            2 => p -= term,
            _ => q -= term,
        }
        k += 1.0;
    }
    // The angle is `x - (nu/2 + 1/4)π`.
    let (s, c) = (sin(x), cos(x));
    let (sin_shift, cos_shift) = sin_cos_pi(nu / 2.0 + 0.25);
    let cosine = c * cos_shift + s * sin_shift;
    let sine = s * cos_shift - c * sin_shift;
    let size = sqrt(FRAC_2_PI / x);
    (
        size * (p * cosine - q * sine),
        size * (p * sine + q * cosine),
    )
}

/// `K` of an order that is not negative and of the next one, times `e^x`.
fn bessel_k_scaled(nu: f64, x: f64) -> (f64, f64) {
    let steps = floor(nu + 0.5);
    let mu = nu - steps;
    // `∫ exp(-x (cosh t - 1)) cosh(mu t) dt` from zero on, by adding rectangles: with functions like
    // this one, that vanish so fast, it is as exact as the numbers are.
    let width = (0.6 / sqrt(x)).min(0.125);
    let (mut now, mut next) = (0.5, 0.5);
    let mut t = width;
    loop {
        let half = (exp(t / 2.0) - exp(-t / 2.0)) / 2.0;
        let fall = 2.0 * x * half * half;
        if fall > 745.0 {
            break;
        }
        let part = |order: f64| (exp(order * t - fall) + exp(-order * t - fall)) / 2.0;
        now += part(mu);
        next += part(mu + 1.0);
        if part(mu + 1.0) < EPSILON / 16.0 * next && fall > 1.0 {
            break;
        }
        t += width;
    }
    now *= width;
    next *= width;
    for i in 1..=steps as u64 {
        (now, next) = (next, 2.0 * (mu + i as f64) / x * next + now);
    }
    (now, next)
}

fn bessel_i(nu: f64, x: f64) -> f64 {
    if x < 30.0 || x * x < 4.0 * (nu + 1.0) {
        return power_series(nu, x, 1.0);
    }
    if x.is_infinite() {
        return x;
    }
    let (k, k_next) = bessel_k_scaled(nu, x);
    let k_rise = nu / x * k - k_next;
    let i = if x > 1e4 && nu * nu < x {
        far_i(nu, x)
    } else {
        1.0 / x / (slope(nu, x, -1.0).0 * k - k_rise)
    };
    times_exp(i, x)
}

/// `I` times `e^-x` for `x` much larger than the order.
fn far_i(nu: f64, x: f64) -> f64 {
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    while fabs(term) > EPSILON / 8.0 {
        let odd = 2.0 * k - 1.0;
        term *= -(4.0 * nu * nu - odd * odd) / (k * 8.0 * x);
        sum += term;
        k += 1.0;
    }
    sum / sqrt(2.0 * PI * x)
}

fn is_whole(nu: f64) -> bool {
    floor(nu) == nu
}

/// Takes `x` to the positive side, where only whole orders have a value on the other one.
fn mirrored(nu: f64, x: f64, function: impl Fn(f64) -> f64) -> f64 {
    if x >= 0.0 {
        return function(x);
    }
    if !is_whole(nu) {
        return domain_error();
    }
    let value = function(-x);
    if nu % 2.0 == 0.0 { value } else { -value }
}

fn cyl_bessel_j(nu: f64, x: f64) -> f64 {
    mirrored(nu, x, |x| {
        if x == 0.0 {
            return match nu {
                0.0 => 1.0,
                _ if nu > 0.0 || is_whole(nu) => 0.0,
                _ => domain_error(),
            };
        }
        let (j, y) = bessel_jy(fabs(nu), x);
        if nu >= 0.0 {
            return j;
        }
        let (s, c) = sin_cos_pi(-nu);
        if s == 0.0 { c * j } else { c * j - s * y }
    })
}

fn cyl_neumann(nu: f64, x: f64) -> f64 {
    if x < 0.0 || x == 0.0 && nu != 0.0 {
        return domain_error();
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    let (j, y) = bessel_jy(fabs(nu), x);
    if nu >= 0.0 {
        return y;
    }
    let (s, c) = sin_cos_pi(-nu);
    if s == 0.0 { c * y } else { s * j + c * y }
}

fn cyl_bessel_i(nu: f64, x: f64) -> f64 {
    mirrored(nu, x, |x| {
        if x == 0.0 {
            return match nu {
                0.0 => 1.0,
                _ if nu > 0.0 || is_whole(nu) => 0.0,
                _ => domain_error(),
            };
        }
        let i = bessel_i(fabs(nu), x);
        if nu >= 0.0 || is_whole(nu) {
            return i;
        }
        let (s, _) = sin_cos_pi(-nu);
        i + FRAC_2_PI * s * cyl_bessel_k(nu, x)
    })
}

fn cyl_bessel_k(nu: f64, x: f64) -> f64 {
    if x < 0.0 || x == 0.0 && nu != 0.0 {
        return domain_error();
    }
    if x == 0.0 {
        return f64::INFINITY;
    }
    if x.is_infinite() {
        return 0.0;
    }
    times_exp(bessel_k_scaled(fabs(nu), x).0, -x)
}

fn sph_bessel(n: u32, x: f64) -> f64 {
    if x < 0.0 {
        return domain_error();
    }
    if n == 0 {
        return match x {
            0.0 => 1.0,
            _ if x.is_infinite() => 0.0,
            _ => sin(x) / x,
        };
    }
    if x == 0.0 {
        return 0.0;
    }
    let order = n as f64 + 0.5;
    if x * x < 4.0 * (order + 1.0) {
        // The same series, but the first term does not go through powers that do not fit.
        let first = (1..=n).fold(1.0, |all, i| all * x / (2.0 * i as f64 + 1.0));
        return first * series(order, x, -1.0);
    }
    sqrt(FRAC_PI_2) / sqrt(x) * bessel_jy(order, x).0
}

fn sph_neumann(n: u32, x: f64) -> f64 {
    if x < 0.0 {
        return domain_error();
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return 0.0;
    }
    let zero = -cos(x) / x;
    climb(n, zero, (zero - sin(x)) / x, |i, now, before| {
        if now.is_infinite() {
            now
        } else {
            (2.0 * i + 1.0) / x * now - before
        }
    })
}

fn hypot3(x: f64, y: f64, z: f64) -> f64 {
    let [x, y, z] = [x, y, z].map(fabs);
    if x == f64::INFINITY || y == f64::INFINITY || z == f64::INFINITY {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() || z.is_nan() {
        return f64::NAN;
    }
    let size = x.max(y).max(z);
    if size == 0.0 {
        return 0.0;
    }
    let [x, y, z] = [x, y, z].map(|value| value / size);
    size * sqrt(x * x + y * y + z * z)
}

// --- What programs call ---

/// If one of the numbers is not a number, neither is the result.
trait Argument: Copy {
    fn is_nothing(self) -> bool;
}

impl Argument for u32 {
    fn is_nothing(self) -> bool {
        false
    }
}

impl Argument for f64 {
    fn is_nothing(self) -> bool {
        self.is_nan()
    }
}

macro_rules! special {
    ($($double:ident, $single:ident = $function:ident($($order:ident)* ; $($value:ident)*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $double($($order: u32,)* $($value: f64),*) -> f64 {
            if false $(|| $order.is_nothing())* $(|| $value.is_nothing())* {
                return f64::NAN;
            }
            $function($($order,)* $($value),*)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $single($($order: u32,)* $($value: f32),*) -> f32 {
            $double($($order,)* $($value as f64),*) as f32
        }
    )* };
}

special! {
    __std_smf_assoc_laguerre, __std_smf_assoc_laguerref = assoc_laguerre(n m; x);
    __std_smf_assoc_legendre, __std_smf_assoc_legendref = assoc_legendre(l m; x);
    __std_smf_beta, __std_smf_betaf = beta(; x y);
    __std_smf_comp_ellint_1, __std_smf_comp_ellint_1f = comp_ellint_1(; k);
    __std_smf_comp_ellint_2, __std_smf_comp_ellint_2f = comp_ellint_2(; k);
    __std_smf_comp_ellint_3, __std_smf_comp_ellint_3f = comp_ellint_3(; k nu);
    __std_smf_cyl_bessel_i, __std_smf_cyl_bessel_if = cyl_bessel_i(; nu x);
    __std_smf_cyl_bessel_j, __std_smf_cyl_bessel_jf = cyl_bessel_j(; nu x);
    __std_smf_cyl_bessel_k, __std_smf_cyl_bessel_kf = cyl_bessel_k(; nu x);
    __std_smf_cyl_neumann, __std_smf_cyl_neumannf = cyl_neumann(; nu x);
    __std_smf_ellint_1, __std_smf_ellint_1f = ellint_1(; k phi);
    __std_smf_ellint_2, __std_smf_ellint_2f = ellint_2(; k phi);
    __std_smf_ellint_3, __std_smf_ellint_3f = ellint_3(; k nu phi);
    __std_smf_expint, __std_smf_expintf = expint(; x);
    __std_smf_hermite, __std_smf_hermitef = hermite(n; x);
    __std_smf_laguerre, __std_smf_laguerref = laguerre(n; x);
    __std_smf_legendre, __std_smf_legendref = legendre(l; x);
    __std_smf_riemann_zeta, __std_smf_riemann_zetaf = zeta(; x);
    __std_smf_sph_bessel, __std_smf_sph_besself = sph_bessel(n; x);
    __std_smf_sph_legendre, __std_smf_sph_legendref = sph_legendre(l m; theta);
    __std_smf_sph_neumann, __std_smf_sph_neumannf = sph_neumann(n; x);
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_smf_hypot3(x: f64, y: f64, z: f64) -> f64 {
    hypot3(x, y, z)
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_smf_hypot3f(x: f32, y: f32, z: f32) -> f32 {
    hypot3(x as f64, y as f64, z as f64) as f32
}
