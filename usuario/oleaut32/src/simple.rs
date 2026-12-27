//! Las conversiones sueltas, de un tipo a otro sin pasar por un `VARIANT`: `VarI4FromStr`,
//! `VarBstrFromR8`…

use crate::errors::put_text;
use crate::value::{Decimal, Value};
use crate::{E_INVALIDARG, S_OK, dates, new_text, text};
use alloc::string::String;

unsafe fn put<T>(target: *mut T, value: Result<T, i32>) -> i32 {
    match value {
        _ if target.is_null() => E_INVALIDARG,
        Ok(value) => {
            unsafe { target.write(value) };
            S_OK
        }
        Err(status) => status,
    }
}

macro_rules! from_text {
    ($($name:ident: $type:ty = $method:ident;)*) => { $(
        pub unsafe extern "system" fn $name(
            source: *const u16,
            _language: u32,
            _flags: u32,
            target: *mut $type,
        ) -> i32 {
            unsafe { put(target, Value::Text(text(source)).$method()) }
        }
    )* };
}

from_text! {
    VarI1FromStr: i8 = integer;
    VarUI1FromStr: u8 = integer;
    VarI2FromStr: i16 = integer;
    VarUI2FromStr: u16 = integer;
    VarI4FromStr: i32 = integer;
    VarUI4FromStr: u32 = integer;
    VarI8FromStr: i64 = integer;
    VarUI8FromStr: u64 = integer;
    VarR4FromStr: f32 = single;
    VarR8FromStr: f64 = real;
    VarCyFromStr: i64 = money;
}

pub unsafe extern "system" fn VarBoolFromStr(
    source: *const u16,
    _language: u32,
    _flags: u32,
    target: *mut i16,
) -> i32 {
    unsafe {
        let value = Value::Text(text(source)).boolean();
        put(target, value.map(|value| -(value as i16)))
    }
}

pub unsafe extern "system" fn VarDateFromStr(
    source: *const u16,
    _language: u32,
    flags: u32,
    target: *mut f64,
) -> i32 {
    unsafe {
        let source = String::from_utf16_lossy(text(source));
        put(target, dates::parse(&source, flags))
    }
}

pub unsafe extern "system" fn VarDecFromStr(
    source: *const u16,
    _language: u32,
    _flags: u32,
    target: *mut u8,
) -> i32 {
    match unsafe { Value::Text(text(source)).decimal() } {
        _ if target.is_null() => E_INVALIDARG,
        Ok(value) => {
            unsafe { value.write(target) };
            S_OK
        }
        Err(status) => status,
    }
}

macro_rules! to_text {
    ($($name:ident($source:ident: $type:ty) = $value:expr;)*) => { $(
        pub unsafe extern "system" fn $name(
            $source: $type,
            _language: u32,
            _flags: u32,
            target: *mut *mut u16,
        ) -> i32 {
            unsafe { put_text(target, $value.text(false).and_then(|text| new_text(&text))) }
        }
    )* };
}

to_text! {
    VarBstrFromUI1(value: u8) = Value::Integer(value as i128);
    VarBstrFromI2(value: i16) = Value::Integer(value as i128);
    VarBstrFromI4(value: i32) = Value::Integer(value as i128);
    VarBstrFromUI2(value: u16) = Value::Integer(value as i128);
    VarBstrFromUI4(value: u32) = Value::Integer(value as i128);
    VarBstrFromI1(value: i8) = Value::Integer(value as i128);
    VarBstrFromI8(value: i64) = Value::Integer(value as i128);
    VarBstrFromUI8(value: u64) = Value::Integer(value as i128);
    VarBstrFromR4(value: f32) = Value::Single(value);
    VarBstrFromR8(value: f64) = Value::Real(value);
    VarBstrFromCy(value: i64) = Value::Money(value);
    VarBstrFromDec(value: *const u8) = Value::Decimal(Decimal::read(value));
}

/// Aquí un sí o un no es siempre una palabra.
pub unsafe extern "system" fn VarBstrFromBool(
    value: i16,
    _language: u32,
    _flags: u32,
    target: *mut *mut u16,
) -> i32 {
    let text = Value::Bool(value != 0).text(true);
    unsafe { put_text(target, text.and_then(|text| new_text(&text))) }
}

pub unsafe extern "system" fn VarBstrFromDate(
    value: f64,
    _language: u32,
    flags: u32,
    target: *mut *mut u16,
) -> i32 {
    let text = dates::text(value, flags).and_then(|text| {
        let text: alloc::vec::Vec<u16> = text.encode_utf16().collect();
        new_text(&text)
    });
    unsafe { put_text(target, text) }
}

macro_rules! between_numbers {
    ($($name:ident($source:ident: $from:ty) -> $to:ty = $value:expr, $method:ident;)*) => { $(
        pub unsafe extern "system" fn $name($source: $from, target: *mut $to) -> i32 {
            unsafe { put(target, $value.$method()) }
        }
    )* };
}

between_numbers! {
    VarI2FromI4(value: i32) -> i16 = Value::Integer(value as i128), integer;
    VarI2FromR4(value: f32) -> i16 = Value::Single(value), integer;
    VarI2FromR8(value: f64) -> i16 = Value::Real(value), integer;
    VarI2FromCy(value: i64) -> i16 = Value::Money(value), integer;
    VarI2FromDate(value: f64) -> i16 = Value::Date(value), integer;
    VarI2FromDec(value: *const u8) -> i16 = Value::Decimal(Decimal::read(value)), integer;
    VarI4FromR4(value: f32) -> i32 = Value::Single(value), integer;
    VarI4FromR8(value: f64) -> i32 = Value::Real(value), integer;
    VarI4FromCy(value: i64) -> i32 = Value::Money(value), integer;
    VarI4FromDate(value: f64) -> i32 = Value::Date(value), integer;
    VarI4FromDec(value: *const u8) -> i32 = Value::Decimal(Decimal::read(value)), integer;
    VarI8FromDec(value: *const u8) -> i64 = Value::Decimal(Decimal::read(value)), integer;
    VarUI8FromDec(value: *const u8) -> u64 = Value::Decimal(Decimal::read(value)), integer;
    VarUI1FromDec(value: *const u8) -> u8 = Value::Decimal(Decimal::read(value)), integer;
    VarUI2FromDec(value: *const u8) -> u16 = Value::Decimal(Decimal::read(value)), integer;
    VarUI4FromDec(value: *const u8) -> u32 = Value::Decimal(Decimal::read(value)), integer;
    VarR4FromI4(value: i32) -> f32 = Value::Integer(value as i128), single;
    VarR4FromR8(value: f64) -> f32 = Value::Real(value), single;
    VarR4FromCy(value: i64) -> f32 = Value::Money(value), single;
    VarR4FromDate(value: f64) -> f32 = Value::Date(value), single;
    VarR4FromDec(value: *const u8) -> f32 = Value::Decimal(Decimal::read(value)), single;
    VarR8FromI4(value: i32) -> f64 = Value::Integer(value as i128), real;
    VarR8FromR4(value: f32) -> f64 = Value::Single(value), real;
    VarR8FromCy(value: i64) -> f64 = Value::Money(value), real;
    VarR8FromDate(value: f64) -> f64 = Value::Date(value), real;
    VarR8FromBool(value: i16) -> f64 = Value::Bool(value != 0), real;
    VarR8FromDec(value: *const u8) -> f64 = Value::Decimal(Decimal::read(value)), real;
    VarDateFromI2(value: i16) -> f64 = Value::Integer(value as i128), date;
    VarDateFromI4(value: i32) -> f64 = Value::Integer(value as i128), date;
    VarDateFromR4(value: f32) -> f64 = Value::Single(value), date;
    VarDateFromR8(value: f64) -> f64 = Value::Real(value), date;
    VarDateFromCy(value: i64) -> f64 = Value::Money(value), date;
    VarDateFromBool(value: i16) -> f64 = Value::Bool(value != 0), date;
    VarCyFromI2(value: i16) -> i64 = Value::Integer(value as i128), money;
    VarCyFromI4(value: i32) -> i64 = Value::Integer(value as i128), money;
    VarCyFromR4(value: f32) -> i64 = Value::Single(value), money;
    VarCyFromR8(value: f64) -> i64 = Value::Real(value), money;
    VarCyFromDate(value: f64) -> i64 = Value::Date(value), money;
    VarCyFromBool(value: i16) -> i64 = Value::Bool(value != 0), money;
    VarCyFromDec(value: *const u8) -> i64 = Value::Decimal(Decimal::read(value)), money;
}

macro_rules! to_flag {
    ($($name:ident($source:ident: $from:ty) = $value:expr;)*) => { $(
        pub unsafe extern "system" fn $name($source: $from, target: *mut i16) -> i32 {
            unsafe { put(target, $value.boolean().map(|value| -(value as i16))) }
        }
    )* };
}

to_flag! {
    VarBoolFromI2(value: i16) = Value::Integer(value as i128);
    VarBoolFromI4(value: i32) = Value::Integer(value as i128);
    VarBoolFromR4(value: f32) = Value::Single(value);
    VarBoolFromR8(value: f64) = Value::Real(value);
    VarBoolFromDate(value: f64) = Value::Date(value);
    VarBoolFromCy(value: i64) = Value::Money(value);
}

unsafe fn put_decimal(target: *mut u8, value: Result<Decimal, i32>) -> i32 {
    match value {
        _ if target.is_null() => E_INVALIDARG,
        Ok(value) => {
            unsafe { value.write(target) };
            S_OK
        }
        Err(status) => status,
    }
}

macro_rules! to_decimal {
    ($($name:ident($source:ident: $from:ty) = $value:expr;)*) => { $(
        pub unsafe extern "system" fn $name($source: $from, target: *mut u8) -> i32 {
            unsafe { put_decimal(target, $value) }
        }
    )* };
}

to_decimal! {
    VarDecFromUI1(value: u8) = Value::Integer(value as i128).decimal();
    VarDecFromI2(value: i16) = Value::Integer(value as i128).decimal();
    VarDecFromI4(value: i32) = Value::Integer(value as i128).decimal();
    VarDecFromI8(value: i64) = Value::Integer(value as i128).decimal();
    VarDecFromUI2(value: u16) = Value::Integer(value as i128).decimal();
    VarDecFromUI4(value: u32) = Value::Integer(value as i128).decimal();
    VarDecFromUI8(value: u64) = Value::Integer(value as i128).decimal();
    VarDecFromR4(value: f32) = Value::Single(value).decimal();
    VarDecFromR8(value: f64) = Value::Real(value).decimal();
    VarDecAbs(value: *const u8) = Ok(Decimal::read(value).absolute());
    VarDecNeg(value: *const u8) = Ok(Decimal::read(value).negated());
    VarDecFix(value: *const u8) = Decimal::read(value).whole(false);
    VarDecInt(value: *const u8) = Decimal::read(value).whole(true);
}

macro_rules! with_decimals {
    ($($name:ident($first:ident, $second:ident) = $value:expr;)*) => { $(
        pub unsafe extern "system" fn $name(
            first: *const u8,
            second: *const u8,
            target: *mut u8,
        ) -> i32 {
            unsafe {
                let ($first, $second) = (Decimal::read(first), Decimal::read(second));
                put_decimal(target, $value)
            }
        }
    )* };
}

with_decimals! {
    VarDecAdd(a, b) = a.add(b);
    VarDecSub(a, b) = a.add(b.negated());
    VarDecMul(a, b) = a.multiply(b);
    VarDecDiv(a, b) = a.divide(b);
}

pub unsafe extern "system" fn VarDecRound(value: *const u8, decimals: i32, target: *mut u8) -> i32 {
    match u8::try_from(decimals) {
        Ok(decimals) => unsafe { put_decimal(target, Ok(Decimal::read(value).rounded(decimals))) },
        Err(_) => E_INVALIDARG,
    }
}

/// Menor, igual o mayor, como en los textos.
pub unsafe extern "system" fn VarDecCmp(first: *const u8, second: *const u8) -> i32 {
    unsafe { Decimal::read(first).compare(Decimal::read(second)) as i32 + 1 }
}

macro_rules! with_money {
    ($($name:ident($first:ident, $second:ident) = $value:expr;)*) => { $(
        pub unsafe extern "system" fn $name(first: i64, second: i64, target: *mut i64) -> i32 {
            let ($first, $second) = (first as i128, second as i128);
            unsafe { put(target, i64::try_from($value).map_err(|_| crate::OVERFLOW)) }
        }
    )* };
}

with_money! {
    VarCyAdd(a, b) = a + b;
    VarCySub(a, b) = a - b;
    // Cada uno viene multiplicado por diez mil.
    VarCyMul(a, b) = crate::value::divide(a * b, 10_000);
}
