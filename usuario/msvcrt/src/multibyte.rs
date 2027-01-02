//! More functions of `mbstring.h`, and others that popular apps ask for. In the "C" locale each character
//! is a byte, so these work with bytes.

use crate::errno::{EINVAL, ERANGE};
use core::cmp::Ordering;
use core::ptr;

/// `_TRUNCATE`.
const TRUNCATE: usize = usize::MAX;
/// `STRUNCATE`.
const TRUNCATED: i32 = 80;

/// The bytes of a text, without its null, and as many as `most`.
///
/// # Safety
/// The text ends in a null or has that many bytes.
unsafe fn bytes<'a>(text: *const u8, most: usize) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    unsafe {
        let length = (0..most).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length)
    }
}

fn order(a: &[u8], b: &[u8], same_case: bool) -> i32 {
    let fold = move |byte: &u8| match same_case {
        true => byte.to_ascii_lowercase(),
        false => *byte,
    };
    match a.iter().map(fold).cmp(b.iter().map(fold)) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// What these functions answer when they are called without a text: `_NLSCMPERROR`.
const NOT_COMPARED: i32 = i32::MAX;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbslen(text: *const u8) -> usize {
    unsafe { bytes(text, usize::MAX).len() }
}

/// The character before one, or null if it is the first.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsdec(start: *const u8, at: *const u8) -> *const u8 {
    match start.is_null() || at <= start {
        true => ptr::null(),
        // SAFETY: it does not go before the start.
        false => unsafe { at.sub(1) },
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _ismbcspace(c: u32) -> i32 {
    matches!(c, 9..=13 | 32) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsnbcmp(a: *const u8, b: *const u8, count: usize) -> i32 {
    match a.is_null() || b.is_null() {
        true if count != 0 => NOT_COMPARED,
        true => 0,
        false => unsafe { order(bytes(a, count), bytes(b, count), false) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsnbicmp(a: *const u8, b: *const u8, count: usize) -> i32 {
    match a.is_null() || b.is_null() {
        true if count != 0 => NOT_COMPARED,
        true => 0,
        false => unsafe { order(bytes(a, count), bytes(b, count), true) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbscoll(a: *const u8, b: *const u8) -> i32 {
    unsafe { _mbsnbcmp(a, b, usize::MAX) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsicoll(a: *const u8, b: *const u8) -> i32 {
    unsafe { _mbsnbicmp(a, b, usize::MAX) }
}

/// How many characters there are before one of the others.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbscspn(text: *const u8, others: *const u8) -> usize {
    let (text, others) = unsafe { (bytes(text, usize::MAX), bytes(others, usize::MAX)) };
    let found = text.iter().position(|byte| others.contains(byte));
    found.unwrap_or(text.len())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsrev(text: *mut u8) -> *mut u8 {
    // SAFETY: the caller guarantees that the text can be written.
    unsafe {
        let length = bytes(text, usize::MAX).len();
        core::slice::from_raw_parts_mut(text, length).reverse();
    }
    text
}

/// Changes a text that has to end within its block.
unsafe fn change(text: *mut u8, size: usize, change: fn(&mut [u8])) -> i32 {
    if text.is_null() || size == 0 {
        return EINVAL;
    }
    // SAFETY: the caller guarantees the size of the block.
    unsafe {
        let length = bytes(text, size).len();
        if length == size {
            *text = 0;
            return EINVAL;
        }
        change(core::slice::from_raw_parts_mut(text, length));
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbslwr_s(text: *mut u8, size: usize) -> i32 {
    unsafe { change(text, size, <[u8]>::make_ascii_lowercase) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsupr_s(text: *mut u8, size: usize) -> i32 {
    unsafe { change(text, size, <[u8]>::make_ascii_uppercase) }
}

/// Puts a text at a position of a block, with its null.
unsafe fn put(target: *mut u8, size: usize, at: usize, source: *const u8, count: usize) -> i32 {
    if target.is_null() || size == 0 {
        return EINVAL;
    }
    // SAFETY: the caller guarantees the size of the block and the end of the text.
    unsafe {
        if source.is_null() {
            *target = 0;
            return if count == 0 { 0 } else { EINVAL };
        }
        let source = bytes(source, count);
        let room = size - at;
        let fits = source.len() < room;
        if !fits && count != TRUNCATE {
            *target = 0;
            return ERANGE;
        }
        let length = source.len().min(room - 1);
        ptr::copy(source.as_ptr(), target.add(at), length);
        *target.add(at + length) = 0;
        if fits { 0 } else { TRUNCATED }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsnbcpy_s(
    target: *mut u8,
    size: usize,
    source: *const u8,
    count: usize,
) -> i32 {
    unsafe { put(target, size, 0, source, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbscat_s(target: *mut u8, size: usize, source: *const u8) -> i32 {
    if target.is_null() || size == 0 {
        return EINVAL;
    }
    // SAFETY: the caller guarantees the size of the block and the end of the text.
    unsafe {
        let at = bytes(target, size).len();
        if at == size || source.is_null() {
            *target = 0;
            return EINVAL;
        }
        // All of it: it is not one of those that cut.
        let length = bytes(source, usize::MAX).len();
        put(target, size, at, source, length)
    }
}

/// The next piece of a text, between separators. `rest` keeps where it was.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbstok_s(
    text: *mut u8,
    separators: *const u8,
    rest: *mut *mut u8,
) -> *mut u8 {
    // SAFETY: the caller guarantees that the texts end in a null and that the first can be written.
    unsafe {
        let start = if text.is_null() { *rest } else { text };
        if start.is_null() {
            return ptr::null_mut();
        }
        let separators = bytes(separators, usize::MAX);
        let (all, is) = (bytes(start, usize::MAX), |byte: &u8| {
            separators.contains(byte)
        });
        let Some(begin) = all.iter().position(|byte| !is(byte)) else {
            *rest = start.add(all.len());
            return ptr::null_mut();
        };
        let length = all[begin..].iter().position(is);
        let end = length.map_or(all.len(), |length| begin + length);
        *rest = start.add(end + length.is_some() as usize);
        *start.add(end) = 0;
        start.add(begin)
    }
}

// --- Numbers ---

/// `FLT_ROUNDS`: to the nearest, which is the only way there is (see `fegetround`).
#[unsafe(no_mangle)]
pub extern "C" fn __fpe_flt_rounds() -> i32 {
    1
}

/// No flags are kept.
#[unsafe(no_mangle)]
pub extern "C" fn feclearexcept(_flags: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn fetestexcept(_flags: i32) -> i32 {
    0
}

/// For Microsoft, `long double` is the same as `double`.
#[unsafe(no_mangle)]
pub extern "C" fn lgammal(x: f64) -> f64 {
    crate::math::lgamma(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn log2l(x: f64) -> f64 {
    crate::math::log2(x)
}

/// Whether the functions may use FMA3. They give the same with it and without it.
#[unsafe(no_mangle)]
pub extern "C" fn _set_FMA3_enable(wanted: i32) -> i32 {
    wanted
}
