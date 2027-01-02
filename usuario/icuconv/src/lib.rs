//! `icu.dll` and `icuuc.dll`, its old name, when a program imports them: the converters of ICU, the library of
//! Unicode that Windows includes. Programs made with Qt ask for them, even when they only write in UTF-8. The
//! conversion itself is that of `kernel32`.
//!
//! What ICU has and is not here: the rest of its functions, and the encodings that change halfway, such as
//! ISO-2022-JP.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any function of ICU.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod callbacks;
mod convert;
mod names;

use alloc::boxed::Box;
use alloc::vec::Vec;
use callbacks::{FromCallback, ToCallback};
use core::ffi::c_void;
use core::ptr;
use names::Encoding;

comun::runtime!();

#[unsafe(no_mangle)]
pub extern "system" fn inicio_icuconv(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// `UErrorCode`. The negative ones are only warnings.
pub type Error = i32;
pub const ILLEGAL_ARGUMENT: Error = 1;
/// What it gives for an encoding that it does not know.
const FILE_ACCESS: Error = 4;
pub const INVALID_CHARACTER: Error = 10;
pub const TRUNCATED_CHARACTER: Error = 11;
pub const ILLEGAL_CHARACTER: Error = 12;
pub const BUFFER_OVERFLOW: Error = 15;

/// `UConverter`: what is left halfway between two calls.
pub struct Converter {
    pub encoding: &'static Encoding,
    /// The bytes of the longest character.
    pub longest: usize,
    /// Bytes of a character that is not complete yet.
    pub bytes: Vec<u8>,
    /// The first half of a letter that takes two units.
    pub high: Option<u16>,
    /// What did not fit in the target, for the next call.
    pub extra_units: Vec<u16>,
    pub extra_bytes: Vec<u8>,
    pub to_callback: Option<ToCallback>,
    pub to_context: *const c_void,
    pub from_callback: Option<FromCallback>,
    pub from_context: *const c_void,
}

/// Whether there is an error from before, in which case nothing is done, or nowhere to say it.
unsafe fn has_failed(error: *const Error) -> bool {
    unsafe { error.is_null() || *error > 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_open(name: *const u8, error: *mut Error) -> *mut Converter {
    unsafe {
        if has_failed(error) {
            return ptr::null_mut();
        }
        let encoding = match name.is_null() {
            true => names::find(b"UTF-8"),
            false => names::find(names::text(name)),
        };
        let Some((encoding, longest)) =
            encoding.and_then(|one| Some((one, convert::longest(one.page)?)))
        else {
            *error = FILE_ACCESS;
            return ptr::null_mut();
        };
        Box::into_raw(Box::new(Converter {
            encoding,
            longest,
            bytes: Vec::new(),
            high: None,
            extra_units: Vec::new(),
            extra_bytes: Vec::new(),
            to_callback: Some(callbacks::UCNV_TO_U_CALLBACK_SUBSTITUTE),
            to_context: ptr::null(),
            from_callback: Some(callbacks::UCNV_FROM_U_CALLBACK_SUBSTITUTE),
            from_context: ptr::null(),
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_close(converter: *mut Converter) {
    if !converter.is_null() {
        unsafe {
            callbacks::announce(converter, callbacks::CLOSE);
            drop(Box::from_raw(converter));
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_reset(converter: *mut Converter) {
    if converter.is_null() {
        return;
    }
    unsafe {
        callbacks::announce(converter, callbacks::RESET);
        let converter = &mut *converter;
        converter.bytes.clear();
        converter.high = None;
        converter.extra_units.clear();
        converter.extra_bytes.clear();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_getMaxCharSize(converter: *const Converter) -> i8 {
    unsafe { (*converter).longest as i8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_getName(converter: *const Converter, error: *mut Error) -> *const u8 {
    unsafe {
        if has_failed(error) {
            return ptr::null();
        }
        if converter.is_null() {
            *error = ILLEGAL_ARGUMENT;
            return ptr::null();
        }
        (*converter).encoding.name()
    }
}

/// The name that a standard gives it: here, they all give the same.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_getStandardName(
    name: *const u8,
    standard: *const u8,
    error: *mut Error,
) -> *const u8 {
    unsafe {
        if has_failed(error) {
            return ptr::null();
        }
        if name.is_null() || standard.is_null() {
            *error = ILLEGAL_ARGUMENT;
            return ptr::null();
        }
        names::find(names::text(name)).map_or(ptr::null(), Encoding::name)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ucnv_countAvailable() -> i32 {
    names::available().count() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn ucnv_getAvailableName(index: i32) -> *const u8 {
    let index = usize::try_from(index).ok();
    let found = index.and_then(|index| names::available().nth(index));
    found.map_or(ptr::null(), Encoding::name)
}

/// How many units of the last source are still waiting for the rest of their letter.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_fromUCountPending(
    converter: *const Converter,
    error: *mut Error,
) -> i32 {
    unsafe {
        if has_failed(error) {
            return -1;
        }
        if converter.is_null() {
            *error = ILLEGAL_ARGUMENT;
            return -1;
        }
        (*converter).high.is_some() as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_toUCountPending(
    converter: *const Converter,
    error: *mut Error,
) -> i32 {
    unsafe {
        if has_failed(error) {
            return -1;
        }
        if converter.is_null() {
            *error = ILLEGAL_ARGUMENT;
            return -1;
        }
        (*converter).bytes.len() as i32
    }
}
