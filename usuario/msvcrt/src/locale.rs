//! Only the "C" locale exists, with its one-byte texts or, if requested, in UTF-8.

use crate::Global;
use crate::ctype::__mb_cur_max;
use crate::errno::{self, EILSEQ, EINVAL, ERANGE};
use crate::strings::{bytes, wide};
use crate::sys::{CP_UTF8, CriticalSection};
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

/// 0 in the "C" locale; 65001 if the program has asked for UTF-8.
static CODE_PAGE: AtomicU32 = AtomicU32::new(0);

pub fn is_utf8() -> bool {
    CODE_PAGE.load(Ordering::Relaxed) == CP_UTF8
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_codepage_func() -> u32 {
    CODE_PAGE.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_func() -> i32 {
    if is_utf8() { 4 } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_handle_func() -> *const u32 {
    static HANDLES: [u32; 6] = [0; 6];
    HANDLES.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_locale_name_func() -> *const u64 {
    /// Whoever asks takes a null as "C", with characters of one byte: in UTF-8 the category of the
    /// characters, the third, is the invariant locale.
    struct Names([*const u16; 6]);
    // SAFETY: they point to a constant.
    unsafe impl Sync for Names {}
    static INVARIANT: u16 = 0;
    static NAMES: [Names; 2] = {
        let mut utf8 = [ptr::null(); 6];
        utf8[2] = &raw const INVARIANT;
        [Names([ptr::null(); 6]), Names(utf8)]
    };
    NAMES[is_utf8() as usize].0.as_ptr().cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_collate_cp_func() -> u32 {
    CODE_PAGE.load(Ordering::Relaxed)
}

/// Returns whether that locale is supported.
fn select(name: &[u8]) -> bool {
    let ends = |suffix: &[u8]| {
        name.len() >= suffix.len() && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    };
    let utf8 = ends(b".utf8") || ends(b".utf-8") || ends(b".65001");
    if !utf8 && !matches!(name, b"" | b"C" | b"POSIX") {
        return false;
    }
    CODE_PAGE.store(if utf8 { CP_UTF8 } else { 0 }, Ordering::Relaxed);
    // SAFETY: it is an integer; at most, another thread reads the previous value.
    unsafe { __mb_cur_max.get().write_volatile(___mb_cur_max_func()) };
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn setlocale(category: i32, name: *const u8) -> *const u8 {
    if !(0..=5).contains(&category) || !name.is_null() && !select(unsafe { bytes(name) }) {
        return ptr::null();
    }
    if is_utf8() {
        c"C.UTF-8".as_ptr().cast()
    } else {
        c"C".as_ptr().cast()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsetlocale(category: i32, name: *const u16) -> *const u16 {
    static NAMES: [[u16; 8]; 2] = [
        [0x43, 0, 0, 0, 0, 0, 0, 0],
        [0x43, 0x2E, 0x55, 0x54, 0x46, 0x2D, 0x38, 0],
    ];
    let text: Vec<u8> = unsafe { wide(name) }.iter().map(|&c| c as u8).collect();
    if !(0..=5).contains(&category) || !name.is_null() && !select(&text) {
        return ptr::null();
    }
    NAMES[is_utf8() as usize].as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn _configthreadlocale(_mode: i32) -> i32 {
    2 // disabled: a single locale for the whole process
}

/// `lconv`: eight texts, eight numbers and, at the end, the texts in UTF-16.
#[repr(C)]
pub struct Conventions {
    texts: [*const u8; 10],
    numbers: [u8; 8],
    wide: [*const u16; 8],
}

// SAFETY: apunta a textos constantes.
unsafe impl Sync for Conventions {}

#[unsafe(no_mangle)]
pub extern "C" fn localeconv() -> *const Conventions {
    static EMPTY: [u16; 2] = [0; 2];
    static DOT: [u16; 2] = [b'.' as u16, 0];
    static VALUES: Conventions = Conventions {
        texts: {
            let empty = c"".as_ptr().cast();
            let mut texts = [empty; 10];
            texts[0] = c".".as_ptr().cast();
            texts
        },
        numbers: [i8::MAX as u8; 8],
        wide: {
            let mut wide = [EMPTY.as_ptr(); 8];
            wide[0] = DOT.as_ptr();
            wide
        },
    };
    &VALUES
}

#[unsafe(no_mangle)]
pub extern "C" fn __lconv_init() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_current_locale() -> u64 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn _create_locale(_category: i32, _name: *const u8) -> u64 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn _wcreate_locale(_category: i32, _name: *const u16) -> u64 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn _free_locale(_locale: u64) {}

#[unsafe(no_mangle)]
pub extern "C" fn _setmbcp(_page: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _getmbcp() -> i32 {
    0
}

/// The numbered locks of the C library.
const LOCKS: usize = 64;
static LOCK_TABLE: Global<[CriticalSection; LOCKS]> =
    Global::new([const { CriticalSection([0; 40]) }; LOCKS]);

pub fn init_locks() {
    for index in 0..LOCKS {
        // SAFETY: it is called once, before there are more threads.
        unsafe {
            let section = LOCK_TABLE.get().cast::<CriticalSection>().add(index);
            crate::sys::InitializeCriticalSection(section);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _lock(index: i32) {
    if (index as usize) < LOCKS {
        // SAFETY: it is inside the table, already initialized.
        unsafe {
            let section = LOCK_TABLE
                .get()
                .cast::<CriticalSection>()
                .add(index as usize);
            crate::sys::EnterCriticalSection(section);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _unlock(index: i32) {
    if (index as usize) < LOCKS {
        // SAFETY: same as above.
        unsafe {
            let section = LOCK_TABLE
                .get()
                .cast::<CriticalSection>()
                .add(index as usize);
            crate::sys::LeaveCriticalSection(section);
        }
    }
}

// --- Conversion between bytes and UTF-16 ---

/// A character in bytes. In the "C" locale, one-byte characters have the value of that byte.
pub fn encode(c: u32, output: &mut Vec<u8>) -> bool {
    if is_utf8() {
        let c = char::from_u32(c).unwrap_or('\u{FFFD}');
        output.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
        return true;
    }
    match u8::try_from(c) {
        Ok(byte) => output.push(byte),
        Err(_) => {
            errno::set(EILSEQ);
            return false;
        }
    }
    true
}

/// Bytes the next character takes and its value; `None` if it is not valid.
pub fn decode(text: &[u8]) -> Option<(usize, u32)> {
    let first = *text.first()?;
    if first < 0x80 || !is_utf8() {
        return Some((1, first as u32));
    }
    let size = match first {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return None,
    };
    let text = core::str::from_utf8(text.get(..size)?).ok()?;
    Some((size, text.chars().next()? as u32))
}

/// Converts a whole text to bytes; `None` if some character does not fit.
pub fn to_bytes(text: &[u16]) -> Option<Vec<u8>> {
    let mut result = Vec::with_capacity(text.len());
    if is_utf8() {
        for c in char::decode_utf16(text.iter().copied()) {
            encode(c.unwrap_or('\u{FFFD}') as u32, &mut result);
        }
        return Some(result);
    }
    let valid = text.iter().all(|&c| encode(c as u32, &mut result));
    valid.then_some(result)
}

pub fn to_units(mut text: &[u8]) -> Option<Vec<u16>> {
    let mut result = Vec::with_capacity(text.len());
    while !text.is_empty() {
        let Some((size, c)) = decode(text) else {
            errno::set(EILSEQ);
            return None;
        };
        push_units(c, &mut result);
        text = &text[size..];
    }
    Some(result)
}

pub fn push_units(c: u32, output: &mut Vec<u16>) {
    match char::from_u32(c) {
        Some(c) => output.extend(c.encode_utf16(&mut [0; 2]).iter()),
        None => output.push(c as u16),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mblen(text: *const u8, size: usize) -> i32 {
    unsafe { mbtowc(ptr::null_mut(), text, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbtowc(target: *mut u16, text: *const u8, size: usize) -> i32 {
    if text.is_null() || size == 0 {
        return 0;
    }
    let available = (0..size.min(4)).take_while(|&i| i == 0 || unsafe { *text.add(i) } != 0);
    let text = unsafe { core::slice::from_raw_parts(text, available.count()) };
    match decode(text) {
        Some((size, c)) if c < 0x1_0000 => {
            if !target.is_null() {
                unsafe { *target = c as u16 };
            }
            if c == 0 { 0 } else { size as i32 }
        }
        _ => {
            errno::set(EILSEQ);
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn btowc(c: i32) -> u16 {
    match c {
        0..=0x7F => c as u16,
        0x80..=0xFF if !is_utf8() => c as u16,
        _ => u16::MAX,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wctomb(target: *mut u8, c: u16) -> i32 {
    if target.is_null() {
        return 0;
    }
    let mut encoded = Vec::new();
    if !encode(c as u32, &mut encoded) {
        return -1;
    }
    unsafe { target.copy_from_nonoverlapping(encoded.as_ptr(), encoded.len()) };
    encoded.len() as i32
}

/// Copies up to `size` elements and ends in a null if it fits. Returns the count without the null.
unsafe fn copy_limited<T: Copy + Default>(text: &[T], target: *mut T, size: usize) -> usize {
    let count = text.len().min(size);
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        if count < size {
            *target.add(count) = T::default();
        }
    }
    count
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbstowcs(target: *mut u16, text: *const u8, size: usize) -> usize {
    let Some(units) = to_units(unsafe { bytes(text) }) else {
        return usize::MAX;
    };
    if target.is_null() {
        return units.len();
    }
    unsafe { copy_limited(&units, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstombs(target: *mut u8, text: *const u16, size: usize) -> usize {
    let Some(converted) = to_bytes(unsafe { wide(text) }) else {
        return usize::MAX;
    };
    if target.is_null() {
        return converted.len();
    }
    unsafe { copy_limited(&converted, target, size) }
}

/// Common part of the versions with checks; `size` is that of the destination.
unsafe fn checked<T: Copy + Default>(
    converted: Option<Vec<T>>,
    done: *mut usize,
    target: *mut T,
    size: usize,
    maximum: usize,
) -> i32 {
    let Some(converted) = converted else {
        return EILSEQ;
    };
    let count = converted.len().min(maximum);
    unsafe {
        if !done.is_null() {
            *done = count + 1;
        }
        if target.is_null() {
            return if size == 0 { 0 } else { EINVAL };
        }
        if count >= size {
            if size > 0 {
                *target = T::default();
            }
            errno::set(ERANGE);
            return ERANGE;
        }
        copy_limited(&converted[..count], target, size);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbstowcs_s(
    done: *mut usize,
    target: *mut u16,
    size: usize,
    text: *const u8,
    maximum: usize,
) -> i32 {
    unsafe { checked(to_units(bytes(text)), done, target, size, maximum) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstombs_s(
    done: *mut usize,
    target: *mut u8,
    size: usize,
    text: *const u16,
    maximum: usize,
) -> i32 {
    unsafe { checked(to_bytes(wide(text)), done, target, size, maximum) }
}

// Versions with state. Only UTF-8 can be left halfway, and nothing of that is stored: the whole
// character is required.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbrtowc(
    target: *mut u16,
    text: *const u8,
    size: usize,
    _state: *mut u32,
) -> usize {
    match unsafe { mbtowc(target, text, size) } {
        -1 => usize::MAX,
        count => count as usize,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbrlen(text: *const u8, size: usize, state: *mut u32) -> usize {
    unsafe { mbrtowc(ptr::null_mut(), text, size, state) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcrtomb(target: *mut u8, c: u16, _state: *mut u32) -> usize {
    if target.is_null() {
        return 1;
    }
    match unsafe { wctomb(target, c) } {
        -1 => usize::MAX,
        count => count as usize,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbsrtowcs(
    target: *mut u16,
    source: *mut *const u8,
    size: usize,
    _state: *mut u32,
) -> usize {
    unsafe {
        let count = mbstowcs(target, *source, size);
        if !target.is_null() && count < size {
            *source = ptr::null();
        }
        count
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsrtombs(
    target: *mut u8,
    source: *mut *const u16,
    size: usize,
    _state: *mut u32,
) -> usize {
    unsafe {
        let count = wcstombs(target, *source, size);
        if !target.is_null() && count < size {
            *source = ptr::null();
        }
        count
    }
}

/// There is only one locale and it does not change, so it does not have to be protected.
#[unsafe(no_mangle)]
pub extern "C" fn _lock_locales() {}

#[unsafe(no_mangle)]
pub extern "C" fn _unlock_locales() {}

/// The length of a text, at most `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __strncnt(text: *const u8, size: usize) -> usize {
    (0..size)
        .find(|&at| unsafe { *text.add(at) } == 0)
        .unwrap_or(size)
}

#[unsafe(no_mangle)]
pub extern "C" fn iswascii(c: u16) -> i32 {
    (c < 0x80) as i32
}
