//! What is done with what cannot be converted: the program can give its own function.

use crate::convert::{put_bytes, put_units};
use crate::{BUFFER_OVERFLOW, Converter, Error, has_failed};
use core::ffi::c_void;
use core::ptr;

/// Why it is called (`UConverterCallbackReason`).
pub const UNASSIGNED: i32 = 0;
pub const ILLEGAL: i32 = 1;
const IRREGULAR: i32 = 2;
pub const RESET: i32 = 3;
pub const CLOSE: i32 = 4;

/// `UConverterToUnicodeArgs` and `UConverterFromUnicodeArgs`: they only differ in which side is which.
#[repr(C)]
pub struct Arguments<Source, Target> {
    pub size: u16,
    pub flush: i8,
    pub converter: *mut Converter,
    pub source: *const Source,
    pub source_limit: *const Source,
    pub target: *mut Target,
    pub target_limit: *const Target,
    pub offsets: *mut i32,
}

const _: () = assert!(size_of::<Arguments<u8, u16>>() == 56);

pub type ToArguments = Arguments<u8, u16>;
pub type FromArguments = Arguments<u16, u8>;

pub type ToCallback =
    unsafe extern "C" fn(*const c_void, *mut ToArguments, *const u8, i32, i32, *mut Error);
pub type FromCallback =
    unsafe extern "C" fn(*const c_void, *mut FromArguments, *const u16, i32, i32, i32, *mut Error);

impl<Source, Target> Arguments<Source, Target> {
    fn empty(converter: *mut Converter) -> Self {
        Arguments {
            size: size_of::<Self>() as u16,
            flush: 1,
            converter,
            source: ptr::null(),
            source_limit: ptr::null(),
            target: ptr::null_mut(),
            target_limit: ptr::null(),
            offsets: ptr::null_mut(),
        }
    }
}

/// Tells both functions that it starts again or that it is over.
pub unsafe fn announce(converter: *mut Converter, reason: i32) {
    unsafe {
        let mut error = 0;
        if let Some(callback) = (*converter).to_callback {
            let mut arguments = Arguments::empty(converter);
            let context = (*converter).to_context;
            callback(context, &mut arguments, ptr::null(), 0, reason, &mut error);
        }
        error = 0;
        if let Some(callback) = (*converter).from_callback {
            let mut arguments = Arguments::empty(converter);
            let context = (*converter).from_context;
            callback(
                context,
                &mut arguments,
                ptr::null(),
                0,
                0,
                reason,
                &mut error,
            );
        }
    }
}

/// Puts the sign of "there was something else here".
#[unsafe(no_mangle)]
pub unsafe extern "C" fn UCNV_TO_U_CALLBACK_SUBSTITUTE(
    _context: *const c_void,
    arguments: *mut ToArguments,
    _bytes: *const u8,
    _length: i32,
    reason: i32,
    error: *mut Error,
) {
    if reason <= IRREGULAR {
        unsafe {
            *error = 0;
            put_units(&mut *arguments, &[0xFFFD], 0, error);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn UCNV_FROM_U_CALLBACK_SUBSTITUTE(
    _context: *const c_void,
    arguments: *mut FromArguments,
    _units: *const u16,
    _length: i32,
    _letter: i32,
    reason: i32,
    error: *mut Error,
) {
    if reason <= IRREGULAR {
        unsafe {
            *error = 0;
            let sign: &[u8] = match (*(*arguments).converter).encoding.page {
                65001 => "\u{FFFD}".as_bytes(),
                _ => &[0x1A],
            };
            put_bytes(&mut *arguments, sign, 0, error);
        }
    }
}

/// For the functions of the program: writes this instead of what could not be converted.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_cbToUWriteUChars(
    arguments: *mut ToArguments,
    units: *const u16,
    length: i32,
    offset: i32,
    error: *mut Error,
) {
    unsafe {
        if !has_failed(error) && length > 0 {
            let units = core::slice::from_raw_parts(units, length as usize);
            put_units(&mut *arguments, units, offset, error);
        }
    }
}

/// The same the other way, with letters that are converted in turn.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_cbFromUWriteUChars(
    arguments: *mut FromArguments,
    source: *mut *const u16,
    limit: *const u16,
    offset: i32,
    error: *mut Error,
) {
    unsafe {
        if has_failed(error) {
            return;
        }
        let units = core::slice::from_raw_parts(*source, limit.offset_from(*source) as usize);
        *source = limit;
        let page = (*(*arguments).converter).encoding.page;
        for letter in char::decode_utf16(units.iter().copied()) {
            let letter = letter.unwrap_or('\u{FFFD}');
            let (bytes, count) = crate::convert::encode(page, letter).unwrap_or(([0x1A; 8], 1));
            // What does not fit is kept, so the rest also has to go on.
            put_bytes(&mut *arguments, &bytes[..count], offset, error);
            if *error > 0 && *error != BUFFER_OVERFLOW {
                return;
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_getToUCallBack(
    converter: *const Converter,
    action: *mut Option<ToCallback>,
    context: *mut *const c_void,
) {
    unsafe {
        *action = (*converter).to_callback;
        *context = (*converter).to_context;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_getFromUCallBack(
    converter: *const Converter,
    action: *mut Option<FromCallback>,
    context: *mut *const c_void,
) {
    unsafe {
        *action = (*converter).from_callback;
        *context = (*converter).from_context;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_setToUCallBack(
    converter: *mut Converter,
    action: Option<ToCallback>,
    context: *const c_void,
    old: *mut Option<ToCallback>,
    old_context: *mut *const c_void,
    error: *mut Error,
) {
    unsafe {
        if has_failed(error) {
            return;
        }
        let converter = &mut *converter;
        let before = core::mem::replace(&mut converter.to_callback, action);
        let context_before = core::mem::replace(&mut converter.to_context, context);
        if !old.is_null() {
            *old = before;
        }
        if !old_context.is_null() {
            *old_context = context_before;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_setFromUCallBack(
    converter: *mut Converter,
    action: Option<FromCallback>,
    context: *const c_void,
    old: *mut Option<FromCallback>,
    old_context: *mut *const c_void,
    error: *mut Error,
) {
    unsafe {
        if has_failed(error) {
            return;
        }
        let converter = &mut *converter;
        let before = core::mem::replace(&mut converter.from_callback, action);
        let context_before = core::mem::replace(&mut converter.from_context, context);
        if !old.is_null() {
            *old = before;
        }
        if !old_context.is_null() {
            *old_context = context_before;
        }
    }
}
