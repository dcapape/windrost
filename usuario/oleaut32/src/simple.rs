//! The standalone conversions, from one type to another without going through a `VARIANT`:
//! `VarI4FromStr`, `VarBstrFromR8`…

use crate::errors::put_text;
use crate::language::with;
use crate::value::{Decimal, Value};
use crate::variant::{convert, kind, size_of_kind};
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
            language: u32,
            _flags: u32,
            target: *mut $type,
        ) -> i32 {
            unsafe { put(target, with(language, || Value::Text(text(source)).$method())) }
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
    language: u32,
    _flags: u32,
    target: *mut i16,
) -> i32 {
    unsafe {
        let value = with(language, || Value::Text(text(source)).boolean());
        put(target, value.map(|value| -(value as i16)))
    }
}

pub unsafe extern "system" fn VarDateFromStr(
    source: *const u16,
    language: u32,
    flags: u32,
    target: *mut f64,
) -> i32 {
    unsafe {
        let source = String::from_utf16_lossy(text(source));
        put(target, with(language, || dates::parse(&source, flags)))
    }
}

pub unsafe extern "system" fn VarDecFromStr(
    source: *const u16,
    language: u32,
    _flags: u32,
    target: *mut u8,
) -> i32 {
    match unsafe { with(language, || Value::Text(text(source)).decimal()) } {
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
            language: u32,
            _flags: u32,
            target: *mut *mut u16,
        ) -> i32 {
            unsafe {
                let text = with(language, || $value.text(false));
                put_text(target, text.and_then(|text| new_text(&text)))
            }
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

/// Here a yes or no is always a word.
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
    language: u32,
    flags: u32,
    target: *mut *mut u16,
) -> i32 {
    let text = with(language, || dates::text(value, flags)).and_then(|text| {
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
    VarI2FromUI1(value: u8) -> i16 = Value::Integer(value as i128), integer;
    VarI2FromBool(value: i16) -> i16 = Value::Bool(value != 0), integer;
    VarI4FromUI1(value: u8) -> i32 = Value::Integer(value as i128), integer;
    VarI4FromI2(value: i16) -> i32 = Value::Integer(value as i128), integer;
    VarI4FromBool(value: i16) -> i32 = Value::Bool(value != 0), integer;
    VarR4FromUI1(value: u8) -> f32 = Value::Integer(value as i128), single;
    VarR4FromI2(value: i16) -> f32 = Value::Integer(value as i128), single;
    VarR4FromBool(value: i16) -> f32 = Value::Bool(value != 0), single;
    VarR8FromUI1(value: u8) -> f64 = Value::Integer(value as i128), real;
    VarR8FromI2(value: i16) -> f64 = Value::Integer(value as i128), real;
    VarDateFromUI1(value: u8) -> f64 = Value::Integer(value as i128), date;
    VarCyFromUI1(value: u8) -> i64 = Value::Integer(value as i128), money;
    VarUI1FromI2(value: i16) -> u8 = Value::Integer(value as i128), integer;
    VarUI1FromI4(value: i32) -> u8 = Value::Integer(value as i128), integer;
    VarUI1FromR4(value: f32) -> u8 = Value::Single(value), integer;
    VarUI1FromR8(value: f64) -> u8 = Value::Real(value), integer;
    VarUI1FromCy(value: i64) -> u8 = Value::Money(value), integer;
    VarUI1FromDate(value: f64) -> u8 = Value::Date(value), integer;
    VarUI1FromBool(value: i16) -> u8 = Value::Bool(value != 0), integer;
    VarI2FromI1(value: i8) -> i16 = Value::Integer(value as i128), integer;
    VarI2FromUI2(value: u16) -> i16 = Value::Integer(value as i128), integer;
    VarI2FromUI4(value: u32) -> i16 = Value::Integer(value as i128), integer;
    VarI4FromI1(value: i8) -> i32 = Value::Integer(value as i128), integer;
    VarI4FromUI2(value: u16) -> i32 = Value::Integer(value as i128), integer;
    VarI4FromUI4(value: u32) -> i32 = Value::Integer(value as i128), integer;
    VarR4FromI1(value: i8) -> f32 = Value::Integer(value as i128), single;
    VarR4FromUI2(value: u16) -> f32 = Value::Integer(value as i128), single;
    VarR4FromUI4(value: u32) -> f32 = Value::Integer(value as i128), single;
    VarR8FromI1(value: i8) -> f64 = Value::Integer(value as i128), real;
    VarR8FromUI2(value: u16) -> f64 = Value::Integer(value as i128), real;
    VarR8FromUI4(value: u32) -> f64 = Value::Integer(value as i128), real;
    VarDateFromI1(value: i8) -> f64 = Value::Integer(value as i128), date;
    VarDateFromUI2(value: u16) -> f64 = Value::Integer(value as i128), date;
    VarDateFromUI4(value: u32) -> f64 = Value::Integer(value as i128), date;
    VarDateFromDec(value: *const u8) -> f64 = Value::Decimal(Decimal::read(value)), date;
    VarCyFromI1(value: i8) -> i64 = Value::Integer(value as i128), money;
    VarCyFromUI2(value: u16) -> i64 = Value::Integer(value as i128), money;
    VarCyFromUI4(value: u32) -> i64 = Value::Integer(value as i128), money;
    VarUI1FromI1(value: i8) -> u8 = Value::Integer(value as i128), integer;
    VarUI1FromUI2(value: u16) -> u8 = Value::Integer(value as i128), integer;
    VarUI1FromUI4(value: u32) -> u8 = Value::Integer(value as i128), integer;
    VarI1FromUI1(value: u8) -> i8 = Value::Integer(value as i128), integer;
    VarI1FromI2(value: i16) -> i8 = Value::Integer(value as i128), integer;
    VarI1FromI4(value: i32) -> i8 = Value::Integer(value as i128), integer;
    VarI1FromR4(value: f32) -> i8 = Value::Single(value), integer;
    VarI1FromR8(value: f64) -> i8 = Value::Real(value), integer;
    VarI1FromDate(value: f64) -> i8 = Value::Date(value), integer;
    VarI1FromCy(value: i64) -> i8 = Value::Money(value), integer;
    VarI1FromBool(value: i16) -> i8 = Value::Bool(value != 0), integer;
    VarI1FromUI2(value: u16) -> i8 = Value::Integer(value as i128), integer;
    VarI1FromUI4(value: u32) -> i8 = Value::Integer(value as i128), integer;
    VarI1FromDec(value: *const u8) -> i8 = Value::Decimal(Decimal::read(value)), integer;
    VarUI2FromUI1(value: u8) -> u16 = Value::Integer(value as i128), integer;
    VarUI2FromI2(value: i16) -> u16 = Value::Integer(value as i128), integer;
    VarUI2FromI4(value: i32) -> u16 = Value::Integer(value as i128), integer;
    VarUI2FromR4(value: f32) -> u16 = Value::Single(value), integer;
    VarUI2FromR8(value: f64) -> u16 = Value::Real(value), integer;
    VarUI2FromDate(value: f64) -> u16 = Value::Date(value), integer;
    VarUI2FromCy(value: i64) -> u16 = Value::Money(value), integer;
    VarUI2FromBool(value: i16) -> u16 = Value::Bool(value != 0), integer;
    VarUI2FromI1(value: i8) -> u16 = Value::Integer(value as i128), integer;
    VarUI2FromUI4(value: u32) -> u16 = Value::Integer(value as i128), integer;
    VarUI4FromUI1(value: u8) -> u32 = Value::Integer(value as i128), integer;
    VarUI4FromI2(value: i16) -> u32 = Value::Integer(value as i128), integer;
    VarUI4FromI4(value: i32) -> u32 = Value::Integer(value as i128), integer;
    VarUI4FromR4(value: f32) -> u32 = Value::Single(value), integer;
    VarUI4FromR8(value: f64) -> u32 = Value::Real(value), integer;
    VarUI4FromDate(value: f64) -> u32 = Value::Date(value), integer;
    VarUI4FromCy(value: i64) -> u32 = Value::Money(value), integer;
    VarUI4FromBool(value: i16) -> u32 = Value::Bool(value != 0), integer;
    VarUI4FromI1(value: i8) -> u32 = Value::Integer(value as i128), integer;
    VarUI4FromUI2(value: u16) -> u32 = Value::Integer(value as i128), integer;
    VarI8FromUI1(value: u8) -> i64 = Value::Integer(value as i128), integer;
    VarI8FromI2(value: i16) -> i64 = Value::Integer(value as i128), integer;
    VarI8FromR4(value: f32) -> i64 = Value::Single(value), integer;
    VarI8FromR8(value: f64) -> i64 = Value::Real(value), integer;
    VarI8FromCy(value: i64) -> i64 = Value::Money(value), integer;
    VarI8FromDate(value: f64) -> i64 = Value::Date(value), integer;
    VarI8FromBool(value: i16) -> i64 = Value::Bool(value != 0), integer;
    VarI8FromI1(value: i8) -> i64 = Value::Integer(value as i128), integer;
    VarI8FromUI2(value: u16) -> i64 = Value::Integer(value as i128), integer;
    VarI8FromUI4(value: u32) -> i64 = Value::Integer(value as i128), integer;
    VarI2FromI8(value: i64) -> i16 = Value::Integer(value as i128), integer;
    VarI2FromUI8(value: u64) -> i16 = Value::Integer(value as i128), integer;
    VarI4FromI8(value: i64) -> i32 = Value::Integer(value as i128), integer;
    VarI4FromUI8(value: u64) -> i32 = Value::Integer(value as i128), integer;
    VarR4FromI8(value: i64) -> f32 = Value::Integer(value as i128), single;
    VarR4FromUI8(value: u64) -> f32 = Value::Integer(value as i128), single;
    VarR8FromI8(value: i64) -> f64 = Value::Integer(value as i128), real;
    VarR8FromUI8(value: u64) -> f64 = Value::Integer(value as i128), real;
    VarDateFromI8(value: i64) -> f64 = Value::Integer(value as i128), date;
    VarDateFromUI8(value: u64) -> f64 = Value::Integer(value as i128), date;
    VarCyFromI8(value: i64) -> i64 = Value::Integer(value as i128), money;
    VarCyFromUI8(value: u64) -> i64 = Value::Integer(value as i128), money;
    VarUI1FromI8(value: i64) -> u8 = Value::Integer(value as i128), integer;
    VarUI1FromUI8(value: u64) -> u8 = Value::Integer(value as i128), integer;
    VarI1FromI8(value: i64) -> i8 = Value::Integer(value as i128), integer;
    VarI1FromUI8(value: u64) -> i8 = Value::Integer(value as i128), integer;
    VarUI2FromI8(value: i64) -> u16 = Value::Integer(value as i128), integer;
    VarUI2FromUI8(value: u64) -> u16 = Value::Integer(value as i128), integer;
    VarUI4FromI8(value: i64) -> u32 = Value::Integer(value as i128), integer;
    VarUI4FromUI8(value: u64) -> u32 = Value::Integer(value as i128), integer;
    VarI8FromUI8(value: u64) -> i64 = Value::Integer(value as i128), integer;
    VarUI8FromI8(value: i64) -> u64 = Value::Integer(value as i128), integer;
    VarUI8FromUI1(value: u8) -> u64 = Value::Integer(value as i128), integer;
    VarUI8FromI2(value: i16) -> u64 = Value::Integer(value as i128), integer;
    VarUI8FromR4(value: f32) -> u64 = Value::Single(value), integer;
    VarUI8FromR8(value: f64) -> u64 = Value::Real(value), integer;
    VarUI8FromCy(value: i64) -> u64 = Value::Money(value), integer;
    VarUI8FromDate(value: f64) -> u64 = Value::Date(value), integer;
    VarUI8FromBool(value: i16) -> u64 = Value::Bool(value != 0), integer;
    VarUI8FromI1(value: i8) -> u64 = Value::Integer(value as i128), integer;
    VarUI8FromUI2(value: u16) -> u64 = Value::Integer(value as i128), integer;
    VarUI8FromUI4(value: u32) -> u64 = Value::Integer(value as i128), integer;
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
    VarBoolFromUI1(value: u8) = Value::Integer(value as i128);
    VarBoolFromI1(value: i8) = Value::Integer(value as i128);
    VarBoolFromUI2(value: u16) = Value::Integer(value as i128);
    VarBoolFromUI4(value: u32) = Value::Integer(value as i128);
    VarBoolFromDec(value: *const u8) = Value::Decimal(Decimal::read(value));
    VarBoolFromI8(value: i64) = Value::Integer(value as i128);
    VarBoolFromUI8(value: u64) = Value::Integer(value as i128);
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
    VarDecFromDate(value: f64) = Value::Date(value).decimal();
    VarDecFromCy(value: i64) = Value::Money(value).decimal();
    VarDecFromBool(value: i16) = Value::Bool(value != 0).decimal();
    VarDecFromI1(value: i8) = Value::Integer(value as i128).decimal();
}

macro_rules! from_object {
    ($($name:ident = $kind:ident;)*) => { $(
        pub unsafe extern "system" fn $name(object: u64, _language: u32, target: *mut u8) -> i32 {
            unsafe { from_object(object, kind::$kind, target) }
        }
    )* };
}

/// From an object, the value of its main property.
unsafe fn from_object(object: u64, wanted: u16, target: *mut u8) -> i32 {
    if object == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    let source = [kind::DISPATCH as u64, object, 0];
    match unsafe { convert((&raw const source).cast(), wanted, 0) } {
        Ok(new) => {
            let whole = (&raw const new).cast::<u8>();
            // A decimal takes the whole value, and the rest start at byte eight.
            let (from, size) = match wanted {
                kind::DECIMAL => (whole, 16),
                kind => (unsafe { whole.add(8) }, size_of_kind(kind).unwrap_or(8)),
            };
            unsafe { target.copy_from_nonoverlapping(from, size) };
            S_OK
        }
        Err(status) => status,
    }
}

from_object! {
    VarI2FromDisp = I2;
    VarI4FromDisp = I4;
    VarR4FromDisp = R4;
    VarR8FromDisp = R8;
    VarDateFromDisp = DATE;
    VarCyFromDisp = CY;
    VarBstrFromDisp = BSTR;
    VarBoolFromDisp = BOOL;
    VarUI1FromDisp = UI1;
    VarDecFromDisp = DECIMAL;
    VarI1FromDisp = I1;
    VarUI2FromDisp = UI2;
    VarUI4FromDisp = UI4;
    VarI8FromDisp = I8;
    VarUI8FromDisp = UI8;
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

/// Less, equal or greater, as in texts.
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
    // Each one comes multiplied by ten thousand.
    VarCyMul(a, b) = crate::value::divide(a * b, 10_000);
}

macro_rules! change_money {
    ($($name:ident($value:ident) = $new:expr;)*) => { $(
        pub unsafe extern "system" fn $name(value: i64, target: *mut i64) -> i32 {
            let $value = value as i128;
            unsafe { put(target, i64::try_from($new).map_err(|_| crate::OVERFLOW)) }
        }
    )* };
}

change_money! {
    VarCyAbs(value) = value.abs();
    VarCyNeg(value) = -value;
    VarCyFix(value) = value / 10_000 * 10_000;
    VarCyInt(value) = value.div_euclid(10_000) * 10_000;
}

pub unsafe extern "system" fn VarCyMulI4(first: i64, second: i32, target: *mut i64) -> i32 {
    unsafe { VarCyMulI8(first, second as i64, target) }
}

pub unsafe extern "system" fn VarCyMulI8(first: i64, second: i64, target: *mut i64) -> i32 {
    unsafe { put(target, first.checked_mul(second).ok_or(crate::OVERFLOW)) }
}

pub unsafe extern "system" fn VarCyRound(value: i64, decimals: i32, target: *mut i64) -> i32 {
    const DECIMALS: i32 = 4;
    match decimals {
        ..0 => E_INVALIDARG,
        DECIMALS.. => unsafe { put(target, Ok(value)) },
        _ => {
            let unit = 10_i128.pow((DECIMALS - decimals) as u32);
            let rounded = crate::value::divide(value as i128, unit) * unit;
            unsafe { put(target, i64::try_from(rounded).map_err(|_| crate::OVERFLOW)) }
        }
    }
}

/// Less, equal or greater. What is not a number cannot be compared.
fn order<T: PartialOrd>(first: T, second: T) -> i32 {
    first
        .partial_cmp(&second)
        .map_or(E_INVALIDARG, |order| order as i32 + 1)
}

pub extern "system" fn VarCyCmp(first: i64, second: i64) -> i32 {
    order(first, second)
}

pub extern "system" fn VarCyCmpR8(first: i64, second: f64) -> i32 {
    order(first as f64 / 10_000.0, second)
}

pub unsafe extern "system" fn VarDecCmpR8(first: *const u8, second: f64) -> i32 {
    match unsafe { Value::Decimal(Decimal::read(first)).real() } {
        Ok(first) => order(first, second),
        Err(status) => status,
    }
}

pub extern "system" fn VarR4CmpR8(first: f32, second: f64) -> i32 {
    order(first, second as f32)
}

pub unsafe extern "system" fn VarR8Pow(base: f64, power: f64, target: *mut f64) -> i32 {
    let value = crate::arithmetic::raised(base, power);
    // A negative raised to something with decimals is not any number.
    let has_none = base < 0.0 && power % 1.0 != 0.0;
    unsafe { put(target, if has_none { Err(E_INVALIDARG) } else { value }) }
}

/// Those that do not fit in a decimal have nothing to round.
fn rounded(value: f64, decimals: i32) -> f64 {
    let decimals = decimals.min(u8::MAX as i32) as u8;
    let short = Value::Real(value)
        .decimal()
        .map(|value| value.rounded(decimals));
    short
        .and_then(|short| Value::Decimal(short).real())
        .unwrap_or(value)
}

pub unsafe extern "system" fn VarR8Round(value: f64, decimals: i32, target: *mut f64) -> i32 {
    match decimals {
        ..0 => E_INVALIDARG,
        _ => unsafe { put(target, Ok(rounded(value, decimals))) },
    }
}
