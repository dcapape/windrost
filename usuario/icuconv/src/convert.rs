//! The conversion, piece by piece: each call goes on where the one before ended.

use crate::callbacks::{FromArguments, ILLEGAL, ToArguments, UNASSIGNED};
use crate::{
    BUFFER_OVERFLOW, Converter, Error, ILLEGAL_ARGUMENT, ILLEGAL_CHARACTER, INVALID_CHARACTER,
    TRUNCATED_CHARACTER, has_failed,
};
use core::ptr;

const UTF8: u32 = 65001;
const GB18030: u32 = 54936;

/// `CPINFO`.
#[repr(C)]
struct PageInformation {
    longest: u32,
    default: [u8; 2],
    lead: [u8; 12],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCPInfo(page: u32, information: *mut PageInformation) -> i32;
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        text: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        text: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        default: *const u8,
        used: *mut i32,
    ) -> i32;
}

/// The bytes that the longest character takes, if this system has that code page.
pub fn longest(page: u32) -> Option<usize> {
    let mut information = PageInformation {
        longest: 0,
        default: [0; 2],
        lead: [0; 12],
    };
    // SAFETY: the pointer is valid during the call.
    let is_there = unsafe { GetCPInfo(page, &mut information) } != 0;
    is_there.then_some(information.longest as usize)
}

/// What these bytes are, if they are a whole character.
fn decode(page: u32, bytes: &[u8]) -> Option<([u16; 4], usize)> {
    const ONLY_VALID: u32 = 8;
    let mut units = [0; 4];
    // SAFETY: the pointers and sizes are those of the arrays.
    let count = unsafe {
        let (text, size) = (bytes.as_ptr(), bytes.len() as i32);
        MultiByteToWideChar(page, ONLY_VALID, text, size, units.as_mut_ptr(), 4)
    };
    (count > 0).then_some((units, count as usize))
}

/// Whether more bytes could still make a character of these.
fn is_start(page: u32, bytes: &[u8], longest: usize) -> bool {
    if bytes.len() >= longest {
        return false;
    }
    match page {
        // `error_len` is only there when what follows does not matter any more.
        UTF8 => core::str::from_utf8(bytes).is_err_and(|error| error.error_len().is_none()),
        GB18030 => match bytes {
            [0x81..=0xFE] => true,
            [_, 0x30..=0x39] => true,
            [_, 0x30..=0x39, 0x81..=0xFE] => true,
            _ => false,
        },
        _ => bytes[0] >= 0x80,
    }
}

/// The bytes of a letter, if the page has it.
pub fn encode(page: u32, letter: char) -> Option<([u8; 8], usize)> {
    const NOTHING_ALIKE: u32 = 0x400;
    let mut bytes = [0; 8];
    if page == UTF8 {
        let count = letter.encode_utf8(&mut bytes).len();
        return Some((bytes, count));
    }
    let mut units = [0; 2];
    let units = letter.encode_utf16(&mut units);
    let mut used = 0;
    // That page admits neither of the two.
    let (flags, used_pointer) = match page {
        GB18030 => (0, ptr::null_mut()),
        _ => (NOTHING_ALIKE, &raw mut used),
    };
    // SAFETY: the pointers and sizes are those of the arrays.
    let count = unsafe {
        WideCharToMultiByte(
            page,
            flags,
            units.as_ptr(),
            units.len() as i32,
            bytes.as_mut_ptr(),
            bytes.len() as i32,
            ptr::null(),
            used_pointer,
        )
    };
    (count > 0 && used == 0).then_some((bytes, count as usize))
}

macro_rules! put {
    ($name:ident, $arguments:ty, $unit:ty, $extra:ident) => {
        /// Writes in the target. What does not fit waits for the next call.
        pub unsafe fn $name(
            arguments: &mut $arguments,
            pieces: &[$unit],
            offset: i32,
            error: *mut Error,
        ) {
            unsafe {
                let waiting = &mut (*arguments.converter).$extra;
                for &piece in pieces {
                    if !waiting.is_empty()
                        || arguments.target.cast_const() >= arguments.target_limit
                    {
                        waiting.push(piece);
                        *error = BUFFER_OVERFLOW;
                        continue;
                    }
                    *arguments.target = piece;
                    arguments.target = arguments.target.add(1);
                    if !arguments.offsets.is_null() {
                        *arguments.offsets = offset;
                        arguments.offsets = arguments.offsets.add(1);
                    }
                }
            }
        }
    };
}

put!(put_units, ToArguments, u16, extra_units);
put!(put_bytes, FromArguments, u8, extra_bytes);

/// What is given to the converters, already checked.
unsafe fn are_valid<S, T>(
    converter: *mut Converter,
    (target, target_limit): (*mut *mut T, *const T),
    (source, source_limit): (*mut *const S, *const S),
    error: *mut Error,
) -> bool {
    unsafe {
        if has_failed(error) {
            return false;
        }
        let is_valid = !converter.is_null()
            && !target.is_null()
            && !source.is_null()
            && (*source).cast::<u8>() <= source_limit.cast()
            && (*target).cast_const().cast::<u8>() <= target_limit.cast();
        if !is_valid {
            *error = ILLEGAL_ARGUMENT;
        }
        is_valid
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_toUnicode(
    converter: *mut Converter,
    target: *mut *mut u16,
    target_limit: *const u16,
    source: *mut *const u8,
    source_limit: *const u8,
    offsets: *mut i32,
    flush: i8,
    error: *mut Error,
) {
    unsafe {
        if !are_valid(
            converter,
            (target, target_limit),
            (source, source_limit),
            error,
        ) {
            return;
        }
        let start = *source;
        let mut arguments = ToArguments {
            size: size_of::<ToArguments>() as u16,
            flush,
            converter,
            source: start,
            source_limit,
            target: *target,
            target_limit,
            offsets,
        };
        let extra = core::mem::take(&mut (*converter).extra_units);
        put_units(&mut arguments, &extra, -1, error);
        let (page, longest) = ((*converter).encoding.page, (*converter).longest);
        while *error <= 0 && arguments.source < source_limit {
            let offset = arguments.source.offset_from(start) as i32;
            // With the target full it stops before, and not after having read one more.
            if arguments.target.cast_const() >= target_limit {
                *error = BUFFER_OVERFLOW;
                break;
            }
            let byte = *arguments.source;
            arguments.source = arguments.source.add(1);
            let pending = &mut (*converter).bytes;
            pending.push(byte);
            let offset = offset + 1 - pending.len() as i32;
            if let Some((units, count)) = decode(page, pending) {
                pending.clear();
                put_units(&mut arguments, &units[..count], offset.max(-1), error);
            } else if !is_start(page, pending, longest) {
                let mut wrong = core::mem::take(pending);
                // The last one may be the start of something good.
                if wrong.len() > 1 && (byte < 0x80 || page == UTF8) {
                    wrong.pop();
                    arguments.source = arguments.source.sub(1);
                }
                complain_bytes(&mut arguments, &wrong, ILLEGAL_CHARACTER, error);
            }
        }
        if *error <= 0 && flush != 0 {
            let left = core::mem::take(&mut (*converter).bytes);
            if !left.is_empty() {
                complain_bytes(&mut arguments, &left, TRUNCATED_CHARACTER, error);
            }
        }
        *source = arguments.source;
        *target = arguments.target;
    }
}

/// Leaves it to the function of the program.
unsafe fn complain_bytes(
    arguments: &mut ToArguments,
    wrong: &[u8],
    problem: Error,
    error: *mut Error,
) {
    unsafe {
        *error = problem;
        let (callback, context) = {
            let converter = &*arguments.converter;
            (converter.to_callback, converter.to_context)
        };
        if let Some(callback) = callback {
            let (bytes, count) = (wrong.as_ptr(), wrong.len() as i32);
            callback(context, arguments, bytes, count, ILLEGAL, error);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucnv_fromUnicode(
    converter: *mut Converter,
    target: *mut *mut u8,
    target_limit: *const u8,
    source: *mut *const u16,
    source_limit: *const u16,
    offsets: *mut i32,
    flush: i8,
    error: *mut Error,
) {
    unsafe {
        if !are_valid(
            converter,
            (target, target_limit),
            (source, source_limit),
            error,
        ) {
            return;
        }
        let start = *source;
        let mut arguments = FromArguments {
            size: size_of::<FromArguments>() as u16,
            flush,
            converter,
            source: start,
            source_limit,
            target: *target,
            target_limit,
            offsets,
        };
        let extra = core::mem::take(&mut (*converter).extra_bytes);
        put_bytes(&mut arguments, &extra, -1, error);
        let page = (*converter).encoding.page;
        while *error <= 0 && arguments.source < source_limit {
            if arguments.target.cast_const() >= target_limit {
                *error = BUFFER_OVERFLOW;
                break;
            }
            let offset = arguments.source.offset_from(start) as i32;
            let unit = *arguments.source;
            let high = (*converter).high.take();
            let is_low = (0xDC00..0xE000).contains(&unit);
            if let (Some(high), false) = (high, is_low) {
                // It was waiting for its other half, and this is not it.
                complain_units(&mut arguments, &[high], ILLEGAL, error);
                continue;
            }
            arguments.source = arguments.source.add(1);
            if (0xD800..0xDC00).contains(&unit) {
                (*converter).high = Some(unit);
                continue;
            }
            let pair = [high.unwrap_or(0), unit];
            let units = if high.is_some() {
                &pair[..]
            } else {
                &pair[1..]
            };
            let offset = offset + 1 - units.len() as i32;
            match char::decode_utf16(units.iter().copied()).next() {
                Some(Ok(letter)) => match encode(page, letter) {
                    Some((bytes, count)) => {
                        put_bytes(&mut arguments, &bytes[..count], offset, error);
                    }
                    None => complain_units(&mut arguments, units, UNASSIGNED, error),
                },
                _ => complain_units(&mut arguments, units, ILLEGAL, error),
            }
        }
        if *error <= 0
            && flush != 0
            && let Some(high) = (*converter).high.take()
        {
            complain_units(&mut arguments, &[high], ILLEGAL, error);
        }
        *source = arguments.source;
        *target = arguments.target;
    }
}

unsafe fn complain_units(
    arguments: &mut FromArguments,
    wrong: &[u16],
    reason: i32,
    error: *mut Error,
) {
    unsafe {
        *error = if reason == UNASSIGNED {
            INVALID_CHARACTER
        } else {
            ILLEGAL_CHARACTER
        };
        let (callback, context) = {
            let converter = &*arguments.converter;
            (converter.from_callback, converter.from_context)
        };
        let Some(callback) = callback else {
            return;
        };
        let letter = match *wrong {
            [high, low] => 0x10000 + ((high as i32 - 0xD800) << 10) + (low as i32 - 0xDC00),
            _ => wrong[0] as i32,
        };
        let (units, count) = (wrong.as_ptr(), wrong.len() as i32);
        callback(context, arguments, units, count, letter, reason, error);
    }
}
