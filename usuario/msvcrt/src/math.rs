//! Mathematical functions, with the x87 unit: it works with 64 bits of precision, 11 more than an
//! `f64`, so after rounding the result is almost always the exact one.

use crate::errno::{self, EDOM, ERANGE};
use core::arch::asm;
use core::arch::x86_64::{_mm_cvtsd_f64, _mm_set_sd, _mm_sqrt_sd};

/// 80-bit number.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Wide([u8; 16]);

/// While it exists, the x87 uses its full precision; Windows leaves it at 53 bits.
struct Precision(u16);

impl Precision {
    fn full() -> Self {
        let mut old = 0_u16;
        let full = 0x37F_u16;
        // SAFETY: it changes the x87 mode until the value is released.
        unsafe {
            asm!("fnstcw [{}]", "fldcw [{}]", in(reg) &mut old, in(reg) &full, options(nostack));
        }
        Self(old)
    }
}

impl Drop for Precision {
    fn drop(&mut self) {
        // SAFETY: it restores the previous mode; the pending flags do not matter.
        unsafe { asm!("fnclex", "fldcw [{}]", in(reg) &self.0, options(nostack)) };
    }
}

/// Operation with one or two numbers on the x87 stack.
macro_rules! x87 {
    ($a:expr, $($code:literal),+) => {{
        let mut result = Wide([0; 16]);
        // SAFETY: it leaves the x87 stack as it was and only writes the result.
        unsafe {
            asm!("fld tbyte ptr [{a}]", $($code,)+ "fstp tbyte ptr [{r}]",
                a = in(reg) &$a, r = in(reg) &mut result, out("ax") _,
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _, options(nostack))
        };
        result
    }};
    ($a:expr; $b:expr, $($code:literal),+) => {{
        let mut result = Wide([0; 16]);
        // SAFETY: same as above.
        unsafe {
            asm!("fld tbyte ptr [{a}]", "fld tbyte ptr [{b}]", $($code,)+
                "fstp tbyte ptr [{r}]",
                a = in(reg) &$a, b = in(reg) &$b, r = in(reg) &mut result, out("ax") _,
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _, options(nostack))
        };
        result
    }};
}

impl Wide {
    fn new(value: f64) -> Self {
        let mut result = Self([0; 16]);
        // SAFETY: it only reads `value` and writes the result.
        unsafe {
            asm!("fld qword ptr [{}]", "fstp tbyte ptr [{}]", in(reg) &value,
                in(reg) &mut result, out("st(0)") _, options(nostack))
        };
        result
    }

    fn from_integer(value: i64) -> Self {
        let mut result = Self([0; 16]);
        // SAFETY: same as above.
        unsafe {
            asm!("fild qword ptr [{}]", "fstp tbyte ptr [{}]", in(reg) &value,
                in(reg) &mut result, out("st(0)") _, options(nostack))
        };
        result
    }

    fn get(self) -> f64 {
        let mut result = 0.0;
        // SAFETY: same as above.
        unsafe {
            asm!("fld tbyte ptr [{}]", "fstp qword ptr [{}]", in(reg) &self,
                in(reg) &mut result, out("st(0)") _, options(nostack))
        };
        result
    }

    fn add(self, other: Self) -> Self {
        x87!(self; other, "faddp st(1), st")
    }

    fn sub(self, other: Self) -> Self {
        x87!(self; other, "fsubp st(1), st")
    }

    fn mul(self, other: Self) -> Self {
        x87!(self; other, "fmulp st(1), st")
    }

    fn div(self, other: Self) -> Self {
        x87!(self; other, "fdivp st(1), st")
    }

    fn sqrt(self) -> Self {
        x87!(self, "fsqrt")
    }

    fn negate(self) -> Self {
        x87!(self, "fchs")
    }

    fn round(self) -> Self {
        x87!(self, "frndint")
    }

    /// `self · 2^power`, with an integer `power`.
    fn scale(self, power: Self) -> Self {
        x87!(power; self, "fscale", "fstp st(1)")
    }

    /// `2^self - 1`, for values between -1 and 1.
    fn exp2_m1(self) -> Self {
        x87!(self, "f2xm1")
    }

    fn log2_e() -> Self {
        x87!(Self([0; 16]), "fstp st(0)", "fldl2e")
    }

    /// Logarithm in the base whose `log(2)` is `factor`.
    fn log(self, factor: Self) -> Self {
        x87!(factor; self, "fyl2x")
    }

    fn ln2() -> Self {
        x87!(Self([0; 16]), "fstp st(0)", "fldln2")
    }

    fn log10_2() -> Self {
        x87!(Self([0; 16]), "fstp st(0)", "fldlg2")
    }

    /// Angle of (`x`, `self`).
    fn atan2(self, x: Self) -> Self {
        x87!(self; x, "fpatan")
    }

    /// `e^self - 1` with full precision, for small values.
    fn small_exp_m1(self) -> Self {
        self.mul(Self::log2_e()).exp2_m1()
    }

    /// `e^self`, without overflowing: the x87 exponent allows for much more.
    fn exp(self) -> Self {
        // The product with the first part of ln 2 is exact.
        const LN2_HIGH: f64 = f64::from_bits(0x3FE6_2E42_FEE0_0000);
        const LN2_LOW: f64 = 1.908_214_929_270_587_7e-10;
        let count = self.mul(Self::log2_e()).round();
        let rest = self
            .sub(count.mul(Self::new(LN2_HIGH)))
            .sub(count.mul(Self::new(LN2_LOW)));
        let one = Self::new(1.0);
        rest.small_exp_m1().add(one).scale(count)
    }

    /// `e^self - 1`.
    fn exp_m1(self) -> Self {
        if self.get().abs() < 0.3 {
            self.small_exp_m1()
        } else {
            self.exp().sub(Self::new(1.0))
        }
    }

    /// `ln(1 + self)`.
    fn ln_1p(self) -> Self {
        if self.get().abs() < 0.29 {
            x87!(Self::ln2(); self, "fyl2xp1")
        } else {
            self.add(Self::new(1.0)).log(Self::ln2())
        }
    }

    fn exp2(self) -> Self {
        let count = self.round();
        let rest = self.sub(count);
        rest.exp2_m1().add(Self::new(1.0)).scale(count)
    }
}

/// Value the CPU gives when an operation makes no sense.
const INDEFINITE: f64 = f64::from_bits(0xFFF8_0000_0000_0000);

fn domain() -> f64 {
    errno::set(EDOM);
    INDEFINITE
}

/// Records whether a finite result does not fit.
fn ranged(result: f64) -> f64 {
    if result.is_infinite() {
        errno::set(ERANGE);
    }
    result
}

/// `mantissa · 2^exponent`, with a single rounding.
pub fn scale(mantissa: u64, exponent: i32) -> f64 {
    let _precision = Precision::full();
    // The high 63 bits, with the last one marking whether anything was missing.
    let (mantissa, exponent) = if mantissa >> 63 != 0 {
        (mantissa >> 1 | mantissa & 1, exponent + 1)
    } else {
        (mantissa, exponent)
    };
    let power = Wide::from_integer(exponent.clamp(-20_000, 20_000) as i64);
    Wide::from_integer(mantissa as i64).scale(power).get()
}

// --- Trigonometry ---

/// The first bits of 2/π.
static TWO_OVER_PI: [u64; 20] = [
    0xA2F9_836E_4E44_1529,
    0xFC27_57D1_F534_DDC0,
    0xDB62_9599_3C43_9041,
    0xFE51_63AB_DEBB_C561,
    0xB724_6E3A_424D_D2E0,
    0x0649_2EEA_09D1_921C,
    0xFE1D_EB1C_B129_A73E,
    0xE882_35F5_2EBB_4484,
    0xE99C_7026_B45F_7E41,
    0x3991_D639_8353_39F4,
    0x9C84_5F8B_BDF9_283B,
    0x1FF8_97FF_DE05_980F,
    0xEF2F_118B_5A0A_6D1F,
    0x6D36_7ECF_27CB_09B7,
    0x4F46_3F66_9E5F_EA2D,
    0x7527_BAC7_EBE5_F17B,
    0x3D07_39F7_8A52_92EA,
    0x6BFB_5FB1_1F8D_5D08,
    0x5603_3046_FC7B_6BAB,
    0xF0CF_BC20_9AF4_361D,
];

/// Brings an angle to [-π/4, π/4]. Also returns which quarter it was in.
fn reduce(x: f64) -> (Wide, u32) {
    if x.abs() <= core::f64::consts::FRAC_PI_4 {
        return (Wide::new(x), 0);
    }
    let bits = x.to_bits();
    let exponent = (bits >> 52 & 0x7FF) as i32 - 1075;
    let mantissa = (bits & ((1 << 52) - 1) | 1 << 52) as u128;
    // Of 2/π, only the bits that, because of the mantissa, do not give multiples of 4 count. 256
    // are taken starting from the first of them.
    let start = exponent - 2;
    let word = |index: i32| {
        let index = usize::try_from(index).ok();
        index.and_then(|i| TWO_OVER_PI.get(i)).copied().unwrap_or(0)
    };
    let (skip, shift) = (start.div_euclid(64), start.rem_euclid(64) as u32);
    let window = |i: i32| {
        let pair = (word(skip + i) as u128) << 64 | word(skip + i + 1) as u128;
        (pair << shift >> 64) as u64
    };
    let (mut product, mut carry) = ([0_u64; 4], 0_u128);
    for i in (0..4).rev() {
        let partial = window(i as i32) as u128 * mantissa + carry;
        product[i] = partial as u64;
        carry = partial >> 64;
    }
    // The two high bits are the integer part, modulo 4.
    let mut quadrant = (product[0] >> 62) as u32;
    let high = (product[0] as u128) << 64 | product[1] as u128;
    let mut fraction = high << 2 | (product[2] >> 62) as u128;
    let mut negative = x < 0.0;
    if fraction >> 127 != 0 {
        fraction = fraction.wrapping_neg();
        quadrant += 1;
        negative = !negative;
    }
    if x < 0.0 {
        quadrant = quadrant.wrapping_neg();
    }
    let zeros = fraction.leading_zeros().min(127);
    let top = (fraction << zeros >> 65) as i64;
    let scaled = Wide::from_integer(top)
        .scale(Wide::from_integer(-63 - zeros as i64))
        .mul(x87!(Wide([0; 16]), "fstp st(0)", "fldpi"))
        .mul(Wide::new(0.5));
    (
        if negative { scaled.negate() } else { scaled },
        quadrant % 4,
    )
}

fn sine(x: f64, shift: u32) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.is_infinite() {
        return domain();
    }
    let _precision = Precision::full();
    let (angle, quadrant) = reduce(x);
    let quadrant = (quadrant + shift) % 4;
    let result = if quadrant.is_multiple_of(2) {
        x87!(angle, "fsin")
    } else {
        x87!(angle, "fcos")
    };
    if quadrant >= 2 {
        result.negate()
    } else {
        result
    }
    .get()
}

#[unsafe(no_mangle)]
pub extern "C" fn sin(x: f64) -> f64 {
    if x == 0.0 { x } else { sine(x, 0) }
}

#[unsafe(no_mangle)]
pub extern "C" fn cos(x: f64) -> f64 {
    sine(x, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn tan(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x.is_infinite() {
        return domain();
    }
    let _precision = Precision::full();
    let (angle, quadrant) = reduce(x);
    let (sine, cosine) = (x87!(angle, "fsin"), x87!(angle, "fcos"));
    if quadrant.is_multiple_of(2) {
        sine.div(cosine)
    } else {
        cosine.div(sine).negate()
    }
    .get()
}

#[unsafe(no_mangle)]
pub extern "C" fn atan(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    let _precision = Precision::full();
    Wide::new(x).atan2(Wide::new(1.0)).get()
}

#[unsafe(no_mangle)]
pub extern "C" fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    let _precision = Precision::full();
    Wide::new(y).atan2(Wide::new(x)).get()
}

/// `√(1 - x²)`.
fn complement(x: Wide) -> Wide {
    let one = Wide::new(1.0);
    one.sub(x).mul(one.add(x)).sqrt()
}

#[unsafe(no_mangle)]
pub extern "C" fn asin(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x.abs() > 1.0 {
        return domain();
    }
    let _precision = Precision::full();
    let wide = Wide::new(x);
    wide.atan2(complement(wide)).get()
}

#[unsafe(no_mangle)]
pub extern "C" fn acos(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.abs() > 1.0 {
        return domain();
    }
    let _precision = Precision::full();
    let wide = Wide::new(x);
    complement(wide).atan2(wide).get()
}

// --- Exponentials and logarithms ---

#[unsafe(no_mangle)]
pub extern "C" fn exp(x: f64) -> f64 {
    match x {
        _ if x.is_nan() || x == f64::INFINITY => x,
        _ if x < -800.0 => 0.0,
        _ if x > 800.0 => ranged(f64::INFINITY),
        _ => {
            let _precision = Precision::full();
            ranged(Wide::new(x).exp().get())
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn exp2(x: f64) -> f64 {
    match x {
        _ if x.is_nan() || x == f64::INFINITY => x,
        _ if x < -1100.0 => 0.0,
        _ if x > 1100.0 => ranged(f64::INFINITY),
        _ => {
            let _precision = Precision::full();
            ranged(Wide::new(x).exp2().get())
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn expm1(x: f64) -> f64 {
    match x {
        _ if x.is_nan() || x == 0.0 || x == f64::INFINITY => x,
        _ if x < -800.0 => -1.0,
        _ if x > 800.0 => ranged(f64::INFINITY),
        _ => {
            let _precision = Precision::full();
            ranged(Wide::new(x).exp_m1().get())
        }
    }
}

/// Logarithm of `x + offset`, after setting the special cases aside.
fn logarithm(x: f64, offset: f64, compute: impl FnOnce(Wide) -> Wide) -> f64 {
    let value = x + offset;
    if x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if value == 0.0 {
        errno::set(ERANGE);
        return f64::NEG_INFINITY;
    }
    if value < 0.0 {
        return domain();
    }
    let _precision = Precision::full();
    compute(Wide::new(x)).get()
}

#[unsafe(no_mangle)]
pub extern "C" fn log(x: f64) -> f64 {
    logarithm(x, 0.0, |x| x.log(Wide::ln2()))
}

#[unsafe(no_mangle)]
pub extern "C" fn log10(x: f64) -> f64 {
    logarithm(x, 0.0, |x| x.log(Wide::log10_2()))
}

#[unsafe(no_mangle)]
pub extern "C" fn log2(x: f64) -> f64 {
    logarithm(x, 0.0, |x| x.log(Wide::new(1.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn log1p(x: f64) -> f64 {
    if x == 0.0 {
        x
    } else {
        logarithm(x, 1.0, Wide::ln_1p)
    }
}

fn is_integer(x: f64) -> bool {
    floor(x) == x
}

fn is_odd(x: f64) -> bool {
    is_integer(x) && x.abs() < 9_007_199_254_740_992.0 && (x as i64) & 1 != 0
}

#[unsafe(no_mangle)]
pub extern "C" fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if y.is_infinite() {
        let grows = (x.abs() > 1.0) == (y > 0.0);
        return match x.abs() == 1.0 {
            true => 1.0,
            false if grows => f64::INFINITY,
            false => 0.0,
        };
    }
    let negative = x.is_sign_negative() && is_odd(y);
    let signed = |value: f64| if negative { -value } else { value };
    if x == 0.0 {
        if y < 0.0 {
            errno::set(ERANGE);
            return signed(f64::INFINITY);
        }
        return signed(0.0);
    }
    if x.is_infinite() {
        return signed(if y > 0.0 { f64::INFINITY } else { 0.0 });
    }
    if x < 0.0 && !is_integer(y) {
        return domain();
    }
    let _precision = Precision::full();
    let power = Wide::new(x.abs()).log(Wide::new(1.0)).mul(Wide::new(y));
    let size = power.get();
    let result = if size > 1100.0 {
        f64::INFINITY
    } else if size < -1100.0 {
        0.0
    } else {
        power.exp2().get()
    };
    signed(ranged(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn sqrt(x: f64) -> f64 {
    if x < 0.0 {
        return domain();
    }
    // SAFETY: SSE2 is in all 64-bit CPUs.
    unsafe {
        let value = _mm_set_sd(x);
        _mm_cvtsd_f64(_mm_sqrt_sd(value, value))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let _precision = Precision::full();
    let third = Wide::new(1.0).div(Wide::new(3.0));
    let size = Wide::new(x.abs());
    let root = size.log(Wide::new(1.0)).mul(third).exp2();
    // A Newton step to make it exact.
    let error = root.sub(size.div(root.mul(root))).mul(third);
    copysign(root.sub(error).get(), x)
}

#[unsafe(no_mangle)]
pub extern "C" fn hypot(x: f64, y: f64) -> f64 {
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    let _precision = Precision::full();
    let (a, b) = (Wide::new(x), Wide::new(y));
    let result = a.mul(a).add(b.mul(b)).sqrt().get();
    if x.is_nan() || y.is_nan() {
        result
    } else {
        ranged(result)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _hypot(x: f64, y: f64) -> f64 {
    hypot(x, y)
}

// --- Hyperbolics ---

#[unsafe(no_mangle)]
pub extern "C" fn sinh(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    if x.abs() > 800.0 {
        return ranged(copysign(f64::INFINITY, x));
    }
    let _precision = Precision::full();
    // (t + t/(t+1)) / 2, with t = e^|x| - 1, does not lose digits near zero.
    let t = Wide::new(x.abs()).exp_m1();
    let sum = t.add(t.div(t.add(Wide::new(1.0))));
    ranged(copysign(sum.mul(Wide::new(0.5)).get(), x))
}

#[unsafe(no_mangle)]
pub extern "C" fn cosh(x: f64) -> f64 {
    if !x.is_finite() {
        return x.abs();
    }
    if x.abs() > 800.0 {
        return ranged(f64::INFINITY);
    }
    let _precision = Precision::full();
    let e = Wide::new(x.abs()).exp();
    let sum = e.add(Wide::new(1.0).div(e));
    ranged(sum.mul(Wide::new(0.5)).get())
}

#[unsafe(no_mangle)]
pub extern "C" fn tanh(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    if x.abs() > 30.0 {
        return copysign(1.0, x);
    }
    let _precision = Precision::full();
    let t = Wide::new(2.0 * x.abs()).exp_m1();
    copysign(t.div(t.add(Wide::new(2.0))).get(), x)
}

#[unsafe(no_mangle)]
pub extern "C" fn asinh(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let _precision = Precision::full();
    let (size, one) = (Wide::new(x.abs()), Wide::new(1.0));
    let square = size.mul(size);
    let rest = square.div(one.add(square.add(one).sqrt()));
    copysign(size.add(rest).ln_1p().get(), x)
}

#[unsafe(no_mangle)]
pub extern "C" fn acosh(x: f64) -> f64 {
    if x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if x < 1.0 {
        return domain();
    }
    let _precision = Precision::full();
    let t = Wide::new(x).sub(Wide::new(1.0));
    t.add(t.mul(t.add(Wide::new(2.0))).sqrt()).ln_1p().get()
}

#[unsafe(no_mangle)]
pub extern "C" fn atanh(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() {
        return x;
    }
    if x.abs() > 1.0 {
        return domain();
    }
    if x.abs() == 1.0 {
        return ranged(copysign(f64::INFINITY, x));
    }
    let _precision = Precision::full();
    let size = Wide::new(x.abs());
    let ratio = size.add(size).div(Wide::new(1.0).sub(size));
    copysign(ratio.ln_1p().mul(Wide::new(0.5)).get(), x)
}

// --- Rounding and remainders ---

/// Above this there are no decimals.
const ALL_INTEGERS: f64 = 4_503_599_627_370_496.0;

#[unsafe(no_mangle)]
pub extern "C" fn trunc(x: f64) -> f64 {
    if x.abs() < ALL_INTEGERS {
        copysign(x as i64 as f64, x)
    } else {
        x
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn floor(x: f64) -> f64 {
    let whole = trunc(x);
    if whole > x { whole - 1.0 } else { whole }
}

#[unsafe(no_mangle)]
pub extern "C" fn ceil(x: f64) -> f64 {
    let whole = trunc(x);
    if whole < x {
        copysign(whole + 1.0, x + 1.0)
    } else {
        whole
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn round(x: f64) -> f64 {
    let whole = trunc(x);
    if (x - whole).abs() >= 0.5 {
        whole + copysign(1.0, x)
    } else {
        whole
    }
}

/// To the nearest even, which is the normal mode of the CPU.
#[unsafe(no_mangle)]
pub extern "C" fn rint(x: f64) -> f64 {
    if x.abs() >= ALL_INTEGERS || x.is_nan() {
        return x;
    }
    let offset = core::hint::black_box(copysign(ALL_INTEGERS, x));
    copysign(core::hint::black_box(x + offset) - offset, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn nearbyint(x: f64) -> f64 {
    rint(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn lrint(x: f64) -> i32 {
    rint(x) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn llrint(x: f64) -> i64 {
    rint(x) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn lround(x: f64) -> i32 {
    round(x) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn llround(x: f64) -> i64 {
    round(x) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn fmod(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if x.is_infinite() || y == 0.0 {
        return domain();
    }
    let _precision = Precision::full();
    let result = x87!(Wide::new(y); Wide::new(x), "2:", "fprem", "fnstsw ax", "test ah, 4",
        "jnz 2b", "fstp st(1)");
    copysign(result.get(), x)
}

#[unsafe(no_mangle)]
pub extern "C" fn remainder(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if x.is_infinite() || y == 0.0 {
        return domain();
    }
    let _precision = Precision::full();
    let result = x87!(Wide::new(y); Wide::new(x), "2:", "fprem1", "fnstsw ax", "test ah, 4",
        "jnz 2b", "fstp st(1)");
    result.get()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn modf(x: f64, whole: *mut f64) -> f64 {
    let integer = trunc(x);
    unsafe { *whole = integer };
    copysign(if x.is_infinite() { 0.0 } else { x - integer }, x)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn frexp(x: f64, exponent: *mut i32) -> f64 {
    let (mantissa, power) = split(x);
    unsafe { *exponent = power };
    mantissa
}

/// Mantissa in [0.5, 1) and exponent.
fn split(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let (value, extra) = if x.abs() < f64::MIN_POSITIVE {
        (x * 18_014_398_509_481_984.0, -54)
    } else {
        (x, 0)
    };
    let bits = value.to_bits();
    let exponent = (bits >> 52 & 0x7FF) as i32 - 1022;
    (
        f64::from_bits(bits & !(0x7FF << 52) | 1022 << 52),
        exponent + extra,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn ldexp(x: f64, power: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let _precision = Precision::full();
    let power = Wide::from_integer(power.clamp(-5000, 5000) as i64);
    ranged(Wide::new(x).scale(power).get())
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbn(x: f64, power: i32) -> f64 {
    ldexp(x, power)
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbln(x: f64, power: i32) -> f64 {
    ldexp(x, power)
}

#[unsafe(no_mangle)]
pub extern "C" fn _scalb(x: f64, power: i32) -> f64 {
    ldexp(x, power)
}

#[unsafe(no_mangle)]
pub extern "C" fn logb(x: f64) -> f64 {
    match x {
        _ if x == 0.0 => f64::NEG_INFINITY,
        _ if !x.is_finite() => x.abs(),
        _ => (split(x).1 - 1) as f64,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _logb(x: f64) -> f64 {
    logb(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn ilogb(x: f64) -> i32 {
    match x {
        _ if x == 0.0 || x.is_nan() => i32::MIN,
        _ if x.is_infinite() => i32::MAX,
        _ => split(x).1 - 1,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn fabs(x: f64) -> f64 {
    x.abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn copysign(x: f64, sign: f64) -> f64 {
    const SIGN: u64 = 1 << 63;
    f64::from_bits(x.to_bits() & !SIGN | sign.to_bits() & SIGN)
}

#[unsafe(no_mangle)]
pub extern "C" fn _copysign(x: f64, sign: f64) -> f64 {
    copysign(x, sign)
}

#[unsafe(no_mangle)]
pub extern "C" fn _chgsign(x: f64) -> f64 {
    -x
}

#[unsafe(no_mangle)]
pub extern "C" fn fmax(x: f64, y: f64) -> f64 {
    if x.is_nan() || y > x { y } else { x }
}

#[unsafe(no_mangle)]
pub extern "C" fn fmin(x: f64, y: f64) -> f64 {
    if x.is_nan() || y < x { y } else { x }
}

#[unsafe(no_mangle)]
pub extern "C" fn fdim(x: f64, y: f64) -> f64 {
    if x <= y { 0.0 } else { x - y }
}

#[unsafe(no_mangle)]
pub extern "C" fn nextafter(x: f64, to: f64) -> f64 {
    if x.is_nan() || to.is_nan() {
        return x + to;
    }
    if x == to {
        return to;
    }
    if x == 0.0 {
        return copysign(f64::from_bits(1), to);
    }
    // The next number is the next bit pattern.
    let away = (to > x) == (x > 0.0);
    f64::from_bits(if away {
        x.to_bits() + 1
    } else {
        x.to_bits() - 1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn _nextafter(x: f64, to: f64) -> f64 {
    nextafter(x, to)
}

#[unsafe(no_mangle)]
pub extern "C" fn _finite(x: f64) -> i32 {
    x.is_finite() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _isnan(x: f64) -> i32 {
    x.is_nan() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _fpclass(x: f64) -> i32 {
    use core::num::FpCategory::*;
    let negative = x.is_sign_negative();
    match x.classify() {
        Nan if x.to_bits() >> 51 & 1 == 0 => 1,
        Nan => 2,
        Infinite if negative => 4,
        Normal if negative => 8,
        Subnormal if negative => 0x10,
        Zero if negative => 0x20,
        Zero => 0x40,
        Subnormal => 0x80,
        Normal => 0x100,
        Infinite => 0x200,
    }
}

/// Classes of `math.h`: normal -1, subnormal -2, zero 0, infinity 1 and NaN 2.
#[unsafe(no_mangle)]
pub extern "C" fn _dclass(x: f64) -> i16 {
    use core::num::FpCategory::*;
    match x.classify() {
        Normal => -1,
        Subnormal => -2,
        Zero => 0,
        Infinite => 1,
        Nan => 2,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _fdclass(x: f32) -> i16 {
    use core::num::FpCategory::*;
    match x.classify() {
        Normal => -1,
        Subnormal => -2,
        Zero => 0,
        Infinite => 1,
        Nan => 2,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _dsign(x: f64) -> i32 {
    (x.is_sign_negative() as i32) << 15
}

#[unsafe(no_mangle)]
pub extern "C" fn _fdsign(x: f32) -> i32 {
    (x.is_sign_negative() as i32) << 15
}

/// Versions for `f32`.
macro_rules! single {
    ($($name:ident = $base:ident($($arg:ident),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name($($arg: f32),*) -> f32 {
            $base($($arg as f64),*) as f32
        }
    )* };
}

single! {
    sinf = sin(x); cosf = cos(x); tanf = tan(x);
    asinf = asin(x); acosf = acos(x); atanf = atan(x); atan2f = atan2(y, x);
    sinhf = sinh(x); coshf = cosh(x); tanhf = tanh(x);
    asinhf = asinh(x); acoshf = acosh(x); atanhf = atanh(x);
    expf = exp(x); exp2f = exp2(x); expm1f = expm1(x);
    logf = log(x); log10f = log10(x); log2f = log2(x); log1pf = log1p(x); logbf = logb(x);
    powf = pow(x, y); sqrtf = sqrt(x); cbrtf = cbrt(x); hypotf = hypot(x, y); _hypotf = hypot(x, y);
    floorf = floor(x); ceilf = ceil(x); truncf = trunc(x); roundf = round(x); rintf = rint(x);
    nearbyintf = rint(x); fmodf = fmod(x, y); remainderf = remainder(x, y);
    erff = erf(x); erfcf = erfc(x);
    tgammaf = tgamma(x); lgammaf = lgamma(x);
    fmaxf = fmax(x, y); fminf = fmin(x, y); fdimf = fdim(x, y);
    copysignf = copysign(x, y); _copysignf = copysign(x, y); fabsf = fabs(x);
}

#[unsafe(no_mangle)]
pub extern "C" fn lrintf(x: f32) -> i32 {
    rint(x as f64) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn lroundf(x: f32) -> i32 {
    round(x as f64) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn ldexpf(x: f32, power: i32) -> f32 {
    ldexp(x as f64, power) as f32
}

#[unsafe(no_mangle)]
pub extern "C" fn _finitef(x: f32) -> i32 {
    x.is_finite() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _isnanf(x: f32) -> i32 {
    x.is_nan() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn modff(x: f32, whole: *mut f32) -> f32 {
    let mut integer = 0.0;
    let rest = unsafe { modf(x as f64, &mut integer) };
    unsafe { *whole = integer as f32 };
    rest as f32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn frexpf(x: f32, exponent: *mut i32) -> f32 {
    unsafe { frexp(x as f64, exponent) as f32 }
}

/// The error function, by summing its series: all terms are positive.
fn error_series(x: f64) -> f64 {
    let (mut term, mut sum, mut n) = (x, x, 1.0);
    while term > sum * 1e-17 {
        n += 2.0;
        term *= 2.0 * x * x / n;
        sum += term;
    }
    core::f64::consts::FRAC_2_SQRT_PI * exp(-x * x) * sum
}

/// What it lacks to reach one, with a continued fraction. Only from 2 upwards.
fn error_rest(x: f64) -> f64 {
    let fraction = (1..=80).rev().fold(x, |all, n| x + n as f64 / 2.0 / all);
    core::f64::consts::FRAC_2_SQRT_PI / 2.0 * exp(-x * x) / fraction
}

#[unsafe(no_mangle)]
pub extern "C" fn erf(x: f64) -> f64 {
    let size = fabs(x);
    let value = match size {
        _ if x.is_nan() || x == 0.0 => return x,
        _ if size < 2.0 => error_series(size),
        _ if size < 6.0 => 1.0 - error_rest(size),
        _ => 1.0,
    };
    copysign(value, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn erfc(x: f64) -> f64 {
    match x {
        _ if x.is_nan() => x,
        _ if x < 0.5 => 1.0 - erf(x),
        _ if x < 2.0 => 1.0 - error_series(x),
        _ if x < 27.3 => error_rest(x),
        _ => 0.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ilogbf(x: f32) -> i32 {
    ilogb(x as f64)
}

#[unsafe(no_mangle)]
pub extern "C" fn nan(_tag: *const u8) -> f64 {
    f64::NAN
}

#[unsafe(no_mangle)]
pub extern "C" fn nanf(_tag: *const u8) -> f32 {
    f32::NAN
}

#[unsafe(no_mangle)]
pub extern "C" fn nextafterf(x: f32, to: f32) -> f32 {
    match x {
        _ if x.is_nan() || to.is_nan() => x + to,
        _ if x == to => to,
        _ if x == 0.0 => f32::from_bits(1).copysign(to),
        // Moving away from zero is adding one to the bits, whatever the sign.
        _ if (x < to) == (x > 0.0) => f32::from_bits(x.to_bits() + 1),
        _ => f32::from_bits(x.to_bits() - 1),
    }
}

/// `long double` is the same as `double`.
#[unsafe(no_mangle)]
pub extern "C" fn nexttoward(x: f64, to: f64) -> f64 {
    nextafter(x, to)
}

#[unsafe(no_mangle)]
pub extern "C" fn nexttowardl(x: f64, to: f64) -> f64 {
    nextafter(x, to)
}

#[unsafe(no_mangle)]
pub extern "C" fn nexttowardf(x: f32, to: f64) -> f32 {
    // `to` may be between two `f32`: only on which side it is counts.
    match (x as f64).partial_cmp(&to) {
        None => x + to as f32,
        Some(core::cmp::Ordering::Equal) => to as f32,
        Some(core::cmp::Ordering::Less) if x == 0.0 => f32::from_bits(1),
        Some(core::cmp::Ordering::Less) => nextafterf(x, f32::INFINITY),
        Some(core::cmp::Ordering::Greater) => nextafterf(x, f32::NEG_INFINITY),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbnf(x: f32, power: i32) -> f32 {
    scalbn(x as f64, power) as f32
}

#[unsafe(no_mangle)]
pub extern "C" fn llroundf(x: f32) -> i64 {
    llround(x as f64)
}

#[unsafe(no_mangle)]
pub extern "C" fn llrintf(x: f32) -> i64 {
    llrint(x as f64)
}

/// `long double` is the same as `double` here.
#[unsafe(no_mangle)]
pub extern "C" fn llroundl(x: f64) -> i64 {
    llround(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn roundl(x: f64) -> f64 {
    round(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _ldclass(x: f64) -> i16 {
    _dclass(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _ldsign(x: f64) -> i32 {
    _dsign(x)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _dtest(x: *const f64) -> i16 {
    _dclass(unsafe { *x })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ldtest(x: *const f64) -> i16 {
    _dclass(unsafe { *x })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fdtest(x: *const f32) -> i16 {
    _fdclass(unsafe { *x })
}

// --- Enteros ---

#[unsafe(no_mangle)]
pub extern "C" fn _byteswap_ushort(x: u16) -> u16 {
    x.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "C" fn _byteswap_ulong(x: u32) -> u32 {
    x.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "C" fn _byteswap_uint64(x: u64) -> u64 {
    x.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "C" fn _lrotl(x: u32, count: i32) -> u32 {
    x.rotate_left(count as u32 & 31)
}

#[unsafe(no_mangle)]
pub extern "C" fn _lrotr(x: u32, count: i32) -> u32 {
    x.rotate_right(count as u32 & 31)
}

#[unsafe(no_mangle)]
pub extern "C" fn abs(x: i32) -> i32 {
    x.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn labs(x: i32) -> i32 {
    x.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn llabs(x: i64) -> i64 {
    x.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn _abs64(x: i64) -> i64 {
    x.wrapping_abs()
}

#[repr(C)]
pub struct Division {
    quotient: i32,
    rest: i32,
}

#[unsafe(no_mangle)]
pub extern "C" fn div(a: i32, b: i32) -> Division {
    Division {
        quotient: a.wrapping_div(b),
        rest: a.wrapping_rem(b),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ldiv(a: i32, b: i32) -> Division {
    div(a, b)
}

#[repr(C)]
pub struct LongDivision {
    quotient: i64,
    rest: i64,
}

#[unsafe(no_mangle)]
pub extern "C" fn lldiv(a: i64, b: i64) -> LongDivision {
    LongDivision {
        quotient: a.wrapping_div(b),
        rest: a.wrapping_rem(b),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn imaxdiv(a: i64, b: i64) -> LongDivision {
    lldiv(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotl(value: u32, count: i32) -> u32 {
    value.rotate_left(count as u32 % 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotr(value: u32, count: i32) -> u32 {
    value.rotate_right(count as u32 % 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotl64(value: u64, count: i32) -> u64 {
    value.rotate_left(count as u32 % 64)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotr64(value: u64, count: i32) -> u64 {
    value.rotate_right(count as u32 % 64)
}

/// Microsoft's usual generator: the same seed gives the same series.
#[unsafe(no_mangle)]
pub extern "C" fn rand() -> i32 {
    let state = &mut errno::thread_data().random;
    *state = state.wrapping_mul(214_013).wrapping_add(2_531_011);
    (*state >> 16 & 0x7FFF) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn srand(seed: u32) {
    errno::thread_data().random = seed;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rand_s(target: *mut u32) -> i32 {
    unsafe { *target = comun::random::next() as u32 };
    0
}

// --- Calculation mode ---

/// Exceptions masked, rounding to nearest and 53 bits: the Windows one.
const DEFAULT_CONTROL: u32 = 0x9_001F;

/// The mode is accepted and returned, but not changed.
#[unsafe(no_mangle)]
pub extern "C" fn _controlfp(_new: u32, _mask: u32) -> u32 {
    DEFAULT_CONTROL
}

#[unsafe(no_mangle)]
pub extern "C" fn _control87(_new: u32, _mask: u32) -> u32 {
    DEFAULT_CONTROL
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _controlfp_s(current: *mut u32, _new: u32, _mask: u32) -> i32 {
    if !current.is_null() {
        unsafe { *current = DEFAULT_CONTROL };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _clearfp() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _statusfp() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _fpreset() {
    // SAFETY: it leaves the x87 as at the start of a thread.
    unsafe { asm!("fninit", options(nostack)) };
}

#[unsafe(no_mangle)]
pub extern "C" fn fegetround() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn fesetround(mode: i32) -> i32 {
    mode // only rounding to nearest is supported, which is zero
}

/// `fenv_t`.
#[repr(C)]
pub struct Environment {
    control: u32,
    status: u32,
}

/// The mode does not change and there are no flags, so it is always the same.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fegetenv(target: *mut Environment) -> i32 {
    let environment = Environment {
        control: DEFAULT_CONTROL,
        status: 0,
    };
    // SAFETY: the caller guarantees it.
    unsafe { target.write(environment) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn feholdexcept(target: *mut Environment) -> i32 {
    unsafe { fegetenv(target) }
}

#[unsafe(no_mangle)]
pub extern "C" fn fesetenv(_environment: *const Environment) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn feupdateenv(_environment: *const Environment) -> i32 {
    0
}

/// Math error notifications are given only through `errno`.
#[unsafe(no_mangle)]
pub extern "C" fn __setusermatherr(_handler: u64) {}

#[unsafe(no_mangle)]
pub static _HUGE: f64 = f64::INFINITY;

/// Compares two numbers: 1 if the first is less, 2 if they are equal and 4 if it is greater. Zero
/// if either is not a number.
#[unsafe(no_mangle)]
pub extern "C" fn _dpcomp(x: f64, y: f64) -> i32 {
    match x.partial_cmp(&y) {
        Some(core::cmp::Ordering::Less) => 1,
        Some(core::cmp::Ordering::Equal) => 2,
        Some(core::cmp::Ordering::Greater) => 4,
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _fdpcomp(x: f32, y: f32) -> i32 {
    _dpcomp(x as f64, y as f64)
}

/// `Γ(x)`.
#[unsafe(no_mangle)]
pub extern "C" fn tgamma(x: f64) -> f64 {
    let value = libm::tgamma(x);
    if value.is_nan() && !x.is_nan() {
        errno::set(EDOM);
    } else if value.is_infinite() && x.is_finite() {
        errno::set(ERANGE);
    }
    value
}

/// `ln |Γ(x)|`.
#[unsafe(no_mangle)]
pub extern "C" fn lgamma(x: f64) -> f64 {
    let value = libm::lgamma(x);
    if value.is_infinite() && x.is_finite() {
        errno::set(ERANGE);
    }
    value
}
