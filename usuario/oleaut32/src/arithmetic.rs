//! Arithmetic with `VARIANT`, as done by the operators of Visual Basic: the type of the result
//! comes from those of the two values, and if it does not fit it moves to a larger one.

use crate::language::with;
use crate::lazy::lazy;
use crate::value::{Decimal, Value};
use crate::variant::{content, convert, follow, kind, kind_of, read};
use crate::{E_INVALIDARG, OVERFLOW, S_OK, TYPE_MISMATCH};

lazy! { c"msvcrt.dll":
    fn pow(base: f64, exponent: f64) -> f64;
}

const DIVIDED_BY_ZERO: i32 = 0x8002_0012_u32 as i32;

type Raw = [u64; crate::variant::SIZE / 8];
type Result<T = Raw> = core::result::Result<T, i32>;

fn address(value: &Raw) -> *const u8 {
    value.as_ptr().cast()
}

const NULL: Raw = [kind::NULL as u64, 0, 0];

fn real(value: f64) -> Raw {
    [kind::R8 as u64, value.to_bits(), 0]
}

fn decimal(value: Decimal) -> Raw {
    let mut new = [0; 3];
    // SAFETY: it fits. The type goes in the first two bytes, which the decimal leaves untouched.
    unsafe {
        let target = (&raw mut new).cast::<u8>();
        value.write(target);
        target.cast::<u16>().write(kind::DECIMAL);
    }
    new
}

fn whole(value: i64) -> Raw {
    [kind::I8 as u64, value as u64, 0]
}

/// Converts a result to its type or, if it does not fit, to the first larger one in which it does.
fn fit(value: Raw, mut wanted: u16) -> Result {
    loop {
        // SAFETY: it is a well-formed value, and without pointers.
        match unsafe { convert(address(&value), wanted, 0) } {
            Err(OVERFLOW) => {
                wanted = match wanted {
                    kind::UI1 => kind::I2,
                    kind::I2 => kind::I4,
                    kind::I4 | kind::I8 | kind::R4 => kind::R8,
                    _ => return Err(OVERFLOW),
                }
            }
            other => return other,
        }
    }
}

/// The type each one is computed with: those Visual Basic does not have go to the one that covers
/// them.
fn plain_kind(kind: u16) -> Result<u16> {
    Ok(match kind {
        kind::EMPTY | kind::BOOL | kind::I1 | kind::I2 => kind::I2,
        kind::UI2 | kind::I4 | kind::INT => kind::I4,
        kind::UI4 | kind::UINT | kind::I8 => kind::I8,
        kind::UI8 => kind::DECIMAL,
        kind::BSTR => kind::R8,
        kind::UI1 | kind::R4 | kind::R8 | kind::CY | kind::DATE | kind::DECIMAL => kind,
        _ => return Err(TYPE_MISMATCH),
    })
}

/// The more precise of two, in the order of that operation.
fn widest(first: u16, second: u16, order: &[u16]) -> u16 {
    let place = |kind| order.iter().position(|&other| other == kind);
    match place(first) > place(second) {
        true => first,
        false => second,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Add,
    Subtract,
    Multiply,
}
use Operation::{Add, Multiply, Subtract};

fn result_kind(first: u16, second: u16, operation: Operation) -> u16 {
    use kind::{CY, DATE, DECIMAL, I2, I4, I8, R4, R8, UI1};
    const SUM: [u16; 8] = [UI1, I2, I4, I8, R4, R8, CY, DECIMAL];
    const PRODUCT: [u16; 8] = [UI1, I2, I4, I8, R4, CY, R8, DECIMAL];
    let date_as_real = |kind| if kind == DATE { R8 } else { kind };
    match (first, second) {
        (DATE, DATE) if operation == Subtract => return R8,
        (DATE, _) | (_, DATE) if operation != Multiply => return DATE,
        (R4, I4 | I8) | (I4 | I8, R4) => return R8,
        _ => {}
    }
    let order = if operation == Multiply {
        &PRODUCT
    } else {
        &SUM
    };
    widest(date_as_real(first), date_as_real(second), order)
}

fn compute(first: &Value, second: &Value, wanted: u16, operation: Operation) -> Result {
    if let kind::R4 | kind::R8 | kind::DATE = wanted {
        let (a, b) = (first.real()?, second.real()?);
        let value = match operation {
            Add => a + b,
            Subtract => a - b,
            Multiply => a * b,
        };
        return match value.is_finite() {
            true => fit(real(value), wanted),
            false => Err(OVERFLOW),
        };
    }
    let (a, b) = (first.decimal()?, second.decimal()?);
    let value = match operation {
        Add => a.add(b),
        Subtract => a.add(b.negated()),
        Multiply => a.multiply(b),
    };
    match value {
        Ok(value) => fit(decimal(value), wanted),
        // Two very large integers do not fit even in a decimal.
        Err(OVERFLOW) if wanted == kind::I8 => compute(first, second, kind::R8, operation),
        Err(status) => Err(status),
    }
}

/// The two values, without pointers. They are read without copying them.
unsafe fn both(first: *const u8, second: *const u8) -> Result<(Raw, Raw)> {
    unsafe { Ok((follow(first)?, follow(second)?)) }
}

/// Writes the result, which can go on top of one of the values.
unsafe fn finish(target: *mut u8, result: Result) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    match result {
        // SAFETY: the caller guarantees it.
        Ok(new) => unsafe {
            target.cast::<Raw>().write_unaligned(new);
            S_OK
        },
        Err(status) => status,
    }
}

fn arithmetic(first: &Raw, second: &Raw, operation: Operation) -> Result {
    let (a, b) = (address(first), address(second));
    // SAFETY: they are two well-formed values.
    unsafe {
        let kinds = (kind_of(a), kind_of(b));
        if kinds.0 == kind::NULL || kinds.1 == kind::NULL {
            return Ok(NULL);
        }
        if operation == Add && kinds == (kind::BSTR, kind::BSTR) {
            return join(first, second);
        }
        let wanted = result_kind(plain_kind(kinds.0)?, plain_kind(kinds.1)?, operation);
        compute(&read(a)?, &read(b)?, wanted, operation)
    }
}

fn join(first: &Raw, second: &Raw) -> Result {
    const ALPHA_BOOL: bool = true;
    let mut text = alloc::vec::Vec::new();
    for value in [first, second] {
        // SAFETY: it is a well-formed value.
        unsafe {
            if kind_of(address(value)) != kind::NULL {
                text.extend(read(address(value))?.text(ALPHA_BOOL)?);
            }
        }
    }
    let text = crate::new_text(&text)?;
    Ok([kind::BSTR as u64, text as u64, 0])
}

fn divide(first: &Raw, second: &Raw) -> Result {
    let (a, b) = (address(first), address(second));
    // SAFETY: they are two well-formed values.
    unsafe {
        let kinds = (kind_of(a), kind_of(b));
        if kinds.0 == kind::NULL || kinds.1 == kind::NULL {
            return Ok(NULL);
        }
        let kinds = (plain_kind(kinds.0)?, plain_kind(kinds.1)?);
        let (a, b) = (read(a)?, read(b)?);
        if b.real()? == 0.0 {
            return Err(DIVIDED_BY_ZERO);
        }
        if kinds.0 == kind::DECIMAL || kinds.1 == kind::DECIMAL {
            return Ok(decimal(a.decimal()?.divide(b.decimal()?)?));
        }
        let is_short = |kind| matches!(kind, kind::UI1 | kind::I2 | kind::R4);
        let has_single = kinds.0 == kind::R4 || kinds.1 == kind::R4;
        let value = a.real()? / b.real()?;
        if !value.is_finite() {
            return Err(OVERFLOW);
        }
        match has_single && is_short(kinds.0) && is_short(kinds.1) {
            true => fit(real(value), kind::R4),
            false => Ok(real(value)),
        }
    }
}

/// With both rounded to integers. The result has the larger type of the two.
fn whole_division(first: &Raw, second: &Raw, wants_rest: bool) -> Result {
    let (a, b) = (address(first), address(second));
    // SAFETY: they are two well-formed values.
    unsafe {
        let kinds = (kind_of(a), kind_of(b));
        if kinds.0 == kind::NULL || kinds.1 == kind::NULL {
            return Ok(NULL);
        }
        let wanted = widest(
            whole_kind(plain_kind(kinds.0)?),
            whole_kind(plain_kind(kinds.1)?),
            &WHOLE,
        );
        let (a, b): (i64, i64) = (read(a)?.integer()?, read(b)?.integer()?);
        if b == 0 {
            return Err(DIVIDED_BY_ZERO);
        }
        let value = match wants_rest {
            true => a.wrapping_rem(b),
            false => a.checked_div(b).ok_or(OVERFLOW)?,
        };
        fit(whole(value), wanted)
    }
}

const WHOLE: [u16; 4] = [kind::UI1, kind::I2, kind::I4, kind::I8];

fn whole_kind(kind: u16) -> u16 {
    match kind {
        kind::UI1 | kind::I2 | kind::I8 => kind,
        _ => kind::I4,
    }
}

fn power(first: &Raw, second: &Raw) -> Result {
    let (a, b) = (address(first), address(second));
    // SAFETY: they are two well-formed values.
    unsafe {
        if kind_of(a) == kind::NULL || kind_of(b) == kind::NULL {
            return Ok(NULL);
        }
        raised(read(a)?.real()?, read(b)?.real()?).map(real)
    }
}

pub fn raised(base: f64, power: f64) -> Result<f64> {
    // SAFETY: it only does arithmetic.
    let value = unsafe { pow(base, power) };
    value.is_finite().then_some(value).ok_or(OVERFLOW)
}

// --- Bit operations ---

/// Two yes-or-no values give another. With the rest it is done bit by bit, as integers.
fn bitwise(first: &Raw, second: &Raw, operation: fn(i64, i64) -> i64) -> Result {
    let (a, b) = (address(first), address(second));
    // SAFETY: they are two well-formed values.
    unsafe {
        let kinds = (kind_of(a), kind_of(b));
        match kinds {
            (kind::NULL, kind::NULL) => return Ok(NULL),
            // With something unknown, the result is only known if it does not depend on it.
            (kind::NULL, other) | (other, kind::NULL) => {
                let is_first = kinds.0 == kind::NULL;
                let known = read(if is_first { b } else { a })?;
                let known: i64 = known.integer()?;
                let results = [0, -1].map(|unknown| match is_first {
                    true => operation(unknown, known),
                    false => operation(known, unknown),
                });
                return match results[0] == results[1] {
                    true => fit(whole(results[0]), bits_kind(other, other)?),
                    false => Ok(NULL),
                };
            }
            _ => {}
        }
        let (a, b): (i64, i64) = (read(a)?.integer()?, read(b)?.integer()?);
        fit(whole(operation(a, b)), bits_kind(kinds.0, kinds.1)?)
    }
}

fn bits_kind(first: u16, second: u16) -> Result<u16> {
    if (first, second) == (kind::BOOL, kind::BOOL) {
        return Ok(kind::BOOL);
    }
    let (first, second) = (plain_kind(first)?, plain_kind(second)?);
    Ok(widest(whole_kind(first), whole_kind(second), &WHOLE))
}

// --- With a single value ---

#[derive(Clone, Copy)]
enum Change {
    Negate,
    Absolute,
    /// Without decimals, towards zero.
    Cut,
    /// Without decimals, downwards.
    Lower,
    Round(u8),
}

/// The truly huge ones have no decimals.
fn without_decimals(value: f64, always_down: bool) -> f64 {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if value.abs() >= EXACT {
        return value;
    }
    let cut = value as i64 as f64;
    if always_down && cut > value {
        cut - 1.0
    } else {
        cut
    }
}

fn changed(value: &Raw, change: Change) -> Result {
    let at = address(value);
    // SAFETY: it is a well-formed value.
    unsafe {
        let own = kind_of(at);
        if own == kind::NULL {
            return Ok(NULL);
        }
        let value = read(at)?;
        let wanted = match (plain_kind(own)?, change) {
            // With the sign changed, a byte is no longer one.
            (kind::UI1, Change::Negate) => kind::I2,
            (wanted, _) => wanted,
        };
        let is_real = matches!(wanted, kind::R4 | kind::R8 | kind::DATE);
        if is_real && !matches!(change, Change::Round(_)) {
            let value = value.real()?;
            return fit(
                real(match change {
                    Change::Negate => -value,
                    Change::Absolute => value.abs(),
                    Change::Lower => without_decimals(value, true),
                    _ => without_decimals(value, false),
                }),
                wanted,
            );
        }
        if is_real && value.real()?.abs() >= 1e15 {
            return fit(real(value.real()?), wanted);
        }
        let value = value.decimal()?;
        fit(
            decimal(match change {
                Change::Negate => value.negated(),
                Change::Absolute => value.absolute(),
                Change::Cut => value.whole(false)?,
                Change::Lower => value.whole(true)?,
                Change::Round(decimals) => value.rounded(decimals),
            }),
            wanted,
        )
    }
}

fn opposite(value: &Raw) -> Result {
    let at = address(value);
    // SAFETY: it is a well-formed value.
    unsafe {
        match kind_of(at) {
            kind::NULL => Ok(NULL),
            kind::BOOL => fit(whole((content::<i16>(at) == 0) as i64), kind::BOOL),
            kind::UI1 => fit(whole(!content::<u8>(at) as i64), kind::UI1),
            own => {
                let value: i64 = read(at)?.integer()?;
                fit(whole(!value), whole_kind(plain_kind(own)?))
            }
        }
    }
}

macro_rules! with_two {
    ($($name:ident($first:ident, $second:ident) = $value:expr;)*) => { $(
        pub unsafe extern "system" fn $name(
            first: *const u8,
            second: *const u8,
            target: *mut u8,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                match both(first, second) {
                    Ok((first, second)) => {
                        let ($first, $second) = (&first, &second);
                        finish(target, $value)
                    }
                    Err(status) => status,
                }
            }
        }
    )* };
}

with_two! {
    VarAdd(a, b) = arithmetic(a, b, Add);
    VarSub(a, b) = arithmetic(a, b, Subtract);
    VarMul(a, b) = arithmetic(a, b, Multiply);
    VarDiv(a, b) = divide(a, b);
    VarIdiv(a, b) = whole_division(a, b, false);
    VarMod(a, b) = whole_division(a, b, true);
    VarPow(a, b) = power(a, b);
    VarCat(a, b) = concatenate(a, b);
    VarAnd(a, b) = bitwise(a, b, |a, b| a & b);
    VarOr(a, b) = bitwise(a, b, |a, b| a | b);
    VarXor(a, b) = bitwise(a, b, |a, b| a ^ b);
    VarEqv(a, b) = bitwise(a, b, |a, b| !(a ^ b));
    VarImp(a, b) = bitwise(a, b, |a, b| !a | b);
}

/// Joins the two as texts. It only gives null if both are null.
fn concatenate(first: &Raw, second: &Raw) -> Result {
    let is_null = |value| unsafe { kind_of(address(value)) == kind::NULL };
    match is_null(first) && is_null(second) {
        true => Ok(NULL),
        false => join(first, second),
    }
}

macro_rules! with_one {
    ($($name:ident($value:ident) = $result:expr;)*) => { $(
        pub unsafe extern "system" fn $name(value: *const u8, target: *mut u8) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                match follow(value) {
                    Ok(value) => {
                        let $value = &value;
                        finish(target, $result)
                    }
                    Err(status) => status,
                }
            }
        }
    )* };
}

with_one! {
    VarNeg(value) = changed(value, Change::Negate);
    VarAbs(value) = changed(value, Change::Absolute);
    VarFix(value) = changed(value, Change::Cut);
    VarInt(value) = changed(value, Change::Lower);
    VarNot(value) = opposite(value);
}

pub unsafe extern "system" fn VarRound(value: *const u8, decimals: i32, target: *mut u8) -> i32 {
    let Ok(decimals) = u8::try_from(decimals) else {
        return E_INVALIDARG;
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        match follow(value) {
            Ok(value) => finish(target, changed(&value, Change::Round(decimals))),
            Err(status) => status,
        }
    }
}

// --- Written numbers, in parts ---

/// `NUMPARSE`.
#[repr(C)]
pub struct Parts {
    /// How many digits fit, and afterwards how many there are.
    count: i32,
    allowed: u32,
    found: u32,
    used: i32,
    bits: i32,
    power: i32,
}

/// Reads a number and leaves its digits, without zeros at the sides. Only in decimal.
pub unsafe extern "system" fn VarParseNumFromStr(
    text: *const u16,
    language: u32,
    _flags: u32,
    parts: *mut Parts,
    digits: *mut u8,
) -> i32 {
    const NEGATIVE: u32 = 0x1_0000;
    const INEXACT: u32 = 0x2_0000;
    if text.is_null() || parts.is_null() || digits.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it. `digits` has room for `count` digits.
    unsafe {
        let text = crate::text(text);
        let (negative, all, whole) = match with(language, || crate::value::split(text)) {
            Ok(found) => found,
            Err(status) => return status,
        };
        let parts = &mut *parts;
        let kept = all.trim_end_matches('0');
        let room = parts.count.max(0) as usize;
        let count = kept.len().min(room);
        for (at, digit) in kept[..count].bytes().enumerate() {
            digits.add(at).write(digit - b'0');
        }
        parts.found = parts.allowed & 0xFFFF;
        if negative {
            parts.found |= NEGATIVE;
        }
        if count < kept.len() {
            parts.found |= INEXACT;
        }
        parts.used = text.len() as i32;
        parts.bits = 0;
        parts.power = if count == 0 { 0 } else { whole - count as i32 };
        parts.count = count.max(1) as i32;
        if count == 0 && room > 0 {
            digits.write(0);
        }
    }
    S_OK
}

/// Makes a number with those digits, of the first of the requested types in which it fits as an
/// integer or, if there is none, of one with decimals.
pub unsafe extern "system" fn VarNumFromParseNum(
    parts: *const Parts,
    digits: *const u8,
    wanted: u32,
    target: *mut u8,
) -> i32 {
    const NEGATIVE: u32 = 0x1_0000;
    const WHOLE: [u16; 8] = [
        kind::I1,
        kind::UI1,
        kind::I2,
        kind::UI2,
        kind::I4,
        kind::UI4,
        kind::I8,
        kind::UI8,
    ];
    const OTHERS: [u16; 4] = [kind::R4, kind::R8, kind::CY, kind::DECIMAL];
    if parts.is_null() || digits.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let parts = &*parts;
        let mut text = alloc::string::String::new();
        if parts.found & NEGATIVE != 0 {
            text.push('-');
        }
        for at in 0..parts.count.max(0) as usize {
            text.push((b'0' + digits.add(at).read() % 10) as char);
        }
        // A number in binary, octal or hexadecimal says how many bits, and is not given here.
        text.push_str(&alloc::format!("e{}", parts.power));
        let text: alloc::vec::Vec<u16> = text.encode_utf16().collect();
        let value = Value::Text(&text);
        let is_whole = parts.power >= 0;
        let whole = WHOLE.iter().filter(|_| is_whole);
        for &one in whole.chain(&OTHERS) {
            if wanted & 1 << one == 0 {
                continue;
            }
            let source = match one {
                kind::R4 | kind::R8 => value.real().map(real),
                _ => value.decimal().map(decimal),
            };
            match source.and_then(|source| convert(address(&source), one, 0)) {
                Ok(new) => return finish(target, Ok(new)),
                Err(OVERFLOW) => {}
                Err(status) => return status,
            }
        }
        OVERFLOW
    }
}

// --- Nombres ---

/// A number for each name, ignoring case and accents. It is the same as the Windows one in Western
/// European languages, because it goes inside the type library files.
fn hash(system: u32, name: impl Iterator<Item = u16>) -> u32 {
    const MACINTOSH: u32 = 2;
    const LATIN: u32 = 0x10;
    let step = |hash: u32, unit: u16| hash.wrapping_mul(37).wrapping_add(folded(unit) as u32);
    let hash = name.fold(0x0DEA_DBEE, step);
    (LATIN | (system == MACINTOSH) as u32) << 16 | ((hash % 65_599) & 0xFFFF)
}

/// The letter that counts instead of another: without accent and in uppercase. W counts as V and Y
/// as U.
fn folded(unit: u16) -> u8 {
    let Ok(byte) = u8::try_from(unit) else {
        return b'?';
    };
    match byte {
        b'/' => 0,
        b'w' | b'W' => b'V',
        b'y' | b'Y' => b'U',
        0x80..=0x9F => b'?',
        0xAA | 0xC0..=0xC6 | 0xE0..=0xE6 => b'A',
        0xAD => 0x96,
        0xB2 => b'2',
        0xB3 => b'3',
        0xB9 => b'1',
        0xC7 | 0xE7 => b'C',
        0xC8..=0xCB | 0xE8..=0xEB => b'E',
        0xCC..=0xCF | 0xEC..=0xEF => b'I',
        0xD0 | 0xF0 => b'D',
        0xD1 | 0xF1 => b'N',
        0xBA | 0xD2..=0xD6 | 0xD8 | 0xF2..=0xF6 | 0xF8 => b'O',
        0xD9..=0xDD | 0xF9..=0xFD | 0xFF => b'U',
        0xFE => 0xDE,
        _ => byte.to_ascii_uppercase(),
    }
}

pub unsafe extern "system" fn LHashValOfNameSys(
    system: u32,
    _language: u32,
    name: *const u16,
) -> u32 {
    match name.is_null() {
        true => 0,
        // SAFETY: the caller guarantees it.
        false => hash(system, unsafe { crate::text(name) }.iter().copied()),
    }
}

pub unsafe extern "system" fn LHashValOfNameSysA(
    system: u32,
    _language: u32,
    name: *const u8,
) -> u32 {
    if name.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let name = unsafe { core::ffi::CStr::from_ptr(name.cast()) }.to_string_lossy();
    hash(system, name.encode_utf16())
}

pub extern "system" fn OaBuildVersion() -> u32 {
    // That of Windows 10: 10.0.
    const MAJOR: u32 = 10;
    MAJOR << 16
}
