use crate::{error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::UnicodeString;
use core::slice;

const CP_ACP: u32 = 0;
const CP_OEM: u32 = 1;
const CP_THREAD_ACP: u32 = 3;
pub const CP_UTF8: u32 = 65001;
const ERROR_ON_INVALID_BYTES: u32 = 0x08;
const ERROR_ON_INVALID_UNITS: u32 = 0x80;
/// Do not use another letter that looks like it.
const NO_BEST_FIT: u32 = 0x400;

/// Null-terminated UTF-16 text, not including the null.
pub unsafe fn wide<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, lstrlenW(text) as usize) }
}

pub fn units(string: &UnicodeString) -> &[u16] {
    if string.length == 0 {
        return &[];
    }
    // SAFETY: it is a valid string of `length` bytes.
    unsafe { slice::from_raw_parts(string.buffer, string.length as usize / 2) }
}

/// Converts to UTF-16 the argument of a function ending in `A`, with its null.
pub unsafe fn to_wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    let bytes = unsafe { slice::from_raw_parts(text, lstrlenA(text) as usize) };
    let text = String::from_utf8_lossy(bytes);
    text.encode_utf16().chain([0]).collect()
}

/// Pointer for a function ending in `W`: null is still null.
pub fn pointer(text: &[u16]) -> *const u16 {
    if text.is_empty() {
        core::ptr::null()
    } else {
        text.as_ptr()
    }
}

/// Copies a text and its null if they fit. Returns the length without the null or, if it does not
/// fit, the size needed: the convention of almost the whole API.
pub unsafe fn copy_text<T: Copy + Default>(text: &[T], buffer: *mut T, size: u32) -> u32 {
    if text.len() >= size as usize {
        return text.len() as u32 + 1;
    }
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *buffer.add(text.len()) = T::default();
    }
    text.len() as u32
}

/// Calls a function that copies UTF-16 text and returns the result in UTF-8. `None` if it has
/// failed.
pub fn collect(get: impl Fn(u32, *mut u16) -> u32) -> Option<String> {
    let needed = get(0, core::ptr::null_mut());
    let mut text = alloc::vec![0; needed as usize];
    let length = get(needed, text.as_mut_ptr());
    (needed > 0).then(|| String::from_utf16_lossy(&text[..length as usize]))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrlenW(text: *const u16) -> i32 {
    if text.is_null() {
        return 0;
    }
    let length = (0..).find(|&i| unsafe { text.add(i).read_volatile() } == 0);
    length.unwrap_or(0) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrlenA(text: *const u8) -> i32 {
    if text.is_null() {
        return 0;
    }
    let length = (0..).find(|&i| unsafe { text.add(i).read_volatile() } == 0);
    length.unwrap_or(0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetACP() -> u32 {
    CP_UTF8
}

#[unsafe(no_mangle)]
pub extern "system" fn GetOEMCP() -> u32 {
    CP_UTF8
}

/// Like `String::from_utf8_lossy`, but with the same number of replacement characters that Windows
/// gives when the text is damaged.
fn decode_utf8(mut bytes: &[u8]) -> String {
    let mut text = String::new();
    loop {
        let error = match core::str::from_utf8(bytes) {
            Ok(rest) => {
                text.push_str(rest);
                return text;
            }
            Err(error) => error,
        };
        let (valid, rest) = bytes.split_at(error.valid_up_to());
        text.push_str(core::str::from_utf8(valid).unwrap_or_default());
        text.push(char::REPLACEMENT_CHARACTER);
        let mut skipped = error.error_len().unwrap_or(rest.len());
        // A second byte that is well formed but out of range, as in encoded surrogates, counts
        // together with the first.
        if let [0xE0 | 0xED | 0xF0 | 0xF4, 0x80..=0xBF, ..] = rest {
            skipped = skipped.max(2);
        }
        bytes = &rest[skipped..];
    }
}

/// The number of a page: those of the system are UTF-8.
pub fn real_page(code_page: u32) -> u32 {
    match code_page {
        CP_ACP | CP_OEM | CP_THREAD_ACP => CP_UTF8,
        other => other,
    }
}

fn is_supported(code_page: u32) -> bool {
    let page = real_page(code_page);
    page == CP_UTF8 || crate::pages::size(page).is_some()
}

/// Whether a byte is the first of two, in the pairs that `pages::lead` gives.
pub fn is_lead(lead: &[u8; 12], byte: u8) -> bool {
    let (pairs, _) = lead.as_chunks::<2>();
    let mut pairs = pairs.iter().filter(|pair| pair[0] != 0);
    pairs.any(|&[start, end]| (start..=end).contains(&byte))
}

/// Actual length of an argument: -1 means up to the null, included.
fn full_length(length: i32, terminated: impl FnOnce() -> i32) -> Option<usize> {
    match length {
        -1 => Some(terminated() as usize + 1),
        1.. => Some(length as usize),
        _ => None,
    }
}

/// Delivers the result of a conversion, or only its size if there is no destination.
unsafe fn deliver<T: Copy>(converted: &[T], target: *mut T, size: i32) -> i32 {
    if size == 0 {
        return converted.len() as i32;
    }
    if size < 0 || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let fits = converted.len().min(size as usize);
    unsafe { target.copy_from_nonoverlapping(converted.as_ptr(), fits) };
    if fits < converted.len() {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    fits as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MultiByteToWideChar(
    code_page: u32,
    flags: u32,
    source: *const u8,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    let real = full_length(length, || unsafe { lstrlenA(source) });
    let (Some(length), true, false) = (real, is_supported(code_page), source.is_null()) else {
        return fail(error::INVALID_PARAMETER);
    };
    let bytes = unsafe { slice::from_raw_parts(source, length) };
    if real_page(code_page) != CP_UTF8 {
        let Some((converted, is_wrong)) = crate::pages::decode(code_page, bytes) else {
            return fail(error::INVALID_PARAMETER);
        };
        if is_wrong && flags & ERROR_ON_INVALID_BYTES != 0 {
            return fail(error::NO_UNICODE_TRANSLATION);
        }
        return unsafe { deliver(&converted, target, size) };
    }
    if flags & ERROR_ON_INVALID_BYTES != 0 && core::str::from_utf8(bytes).is_err() {
        return fail(error::NO_UNICODE_TRANSLATION);
    }
    let converted: Vec<u16> = decode_utf8(bytes).encode_utf16().collect();
    unsafe { deliver(&converted, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WideCharToMultiByte(
    code_page: u32,
    flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u8,
    size: i32,
    default: *const u8,
    used_default: *mut i32,
) -> i32 {
    let real = full_length(length, || unsafe { lstrlenW(source) });
    let (Some(length), true, false) = (real, is_supported(code_page), source.is_null()) else {
        return fail(error::INVALID_PARAMETER);
    };
    // In UTF-8 everything can be represented, and Windows does not accept these two.
    if code_page == CP_UTF8 && !(default.is_null() && used_default.is_null()) {
        return fail(error::INVALID_PARAMETER);
    }
    if !used_default.is_null() {
        unsafe { *used_default = 0 };
    }
    let units = unsafe { slice::from_raw_parts(source, length) };
    if real_page(code_page) != CP_UTF8 {
        // One or two bytes, according to the first one.
        let default = match unsafe { default.as_ref() } {
            None => &b"?"[..],
            Some(&first) => {
                let is_double = is_lead(&crate::pages::lead(code_page), first);
                unsafe { slice::from_raw_parts(default, 1 + is_double as usize) }
            }
        };
        let looks_alike = flags & NO_BEST_FIT == 0;
        let converted = crate::pages::encode(code_page, units, default, looks_alike);
        let Some((converted, is_lost)) = converted else {
            return fail(error::INVALID_PARAMETER);
        };
        if !used_default.is_null() {
            unsafe { *used_default = is_lost as i32 };
        }
        return unsafe { deliver(&converted, target, size) };
    }
    if flags & ERROR_ON_INVALID_UNITS != 0 && String::from_utf16(units).is_err() {
        return fail(error::NO_UNICODE_TRANSLATION);
    }
    let converted = String::from_utf16_lossy(units);
    unsafe { deliver(converted.as_bytes(), target, size) }
}

/// Copies the text and its null. It is not checked whether it fits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpyW(target: *mut u16, source: *const u16) -> *mut u16 {
    if target.is_null() || source.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        // Pueden solaparse.
        target.copy_from(source, lstrlenW(source) as usize + 1);
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcatW(target: *mut u16, source: *const u16) -> *mut u16 {
    if target.is_null() || source.is_null() {
        return core::ptr::null_mut();
    }
    unsafe { lstrcpyW(target.add(lstrlenW(target) as usize), source) };
    target
}

/// Copies whatever fits in `size`, always with a null at the end.
unsafe fn copy_start<T: Copy + Default + PartialEq>(
    target: *mut T,
    source: *const T,
    size: i32,
) -> *mut T {
    if target.is_null() || source.is_null() {
        return core::ptr::null_mut();
    }
    // Each character is checked before moving on to the next: the source memory may end right where
    // what is copied ends.
    for index in 0..size.max(0) as usize {
        unsafe {
            let c = match index + 1 == size as usize {
                true => T::default(),
                false => source.add(index).read(),
            };
            target.add(index).write(c);
            if c == T::default() {
                break;
            }
        }
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpynW(
    target: *mut u16,
    source: *const u16,
    size: i32,
) -> *mut u16 {
    unsafe { copy_start(target, source, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpynA(target: *mut u8, source: *const u8, size: i32) -> *mut u8 {
    unsafe { copy_start(target, source, size) }
}
