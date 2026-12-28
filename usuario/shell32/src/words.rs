//! `shlwapi` texts: comparing, searching, trimming, numbers and sizes.

use crate::object::{Object, Table};
use crate::text::*;
use crate::{E_INVALIDARG, S_OK};
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::VaList;
use core::{ptr, slice};

type Bool = i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CompareStringW(
        locale: u32,
        flags: u32,
        a: *const u16,
        a_length: i32,
        b: *const u16,
        b_length: i32,
    ) -> i32;
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
}

// --- Comparar ---

const USER_LOCALE: u32 = 0x400;
const IGNORE_CASE: u32 = 1;

/// As the language sorts it: negative, zero or positive.
fn compare(a: &[u16], b: &[u16], flags: u32) -> i32 {
    const EQUAL: i32 = 2;
    let (a_length, b_length) = (a.len() as i32, b.len() as i32);
    // SAFETY: the size of each one is given.
    unsafe {
        CompareStringW(
            USER_LOCALE,
            flags,
            a.as_ptr(),
            a_length,
            b.as_ptr(),
            b_length,
        ) - EQUAL
    }
}

/// The first characters of a text that may end earlier.
unsafe fn first<'a, T: Copy + PartialEq + Default>(text: *const T, count: i32) -> &'a [T] {
    if text.is_null() {
        return &[];
    }
    // SAFETY: it does not go past the null.
    unsafe {
        let length = (0..count.max(0) as usize).take_while(|&at| *text.add(at) != T::default());
        slice::from_raw_parts(text, length.count())
    }
}

/// One byte per character, for what only looks at ASCII.
pub unsafe fn from_narrow(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: it ends in a null.
    let bytes = unsafe { core::ffi::CStr::from_ptr(text.cast()) }.to_bytes();
    wide(&String::from_utf8_lossy(bytes))
}

unsafe fn first_narrow(text: *const u8, count: i32) -> Vec<u16> {
    wide(&String::from_utf8_lossy(unsafe { first(text, count) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpW(a: *const u16, b: *const u16) -> i32 {
    unsafe { compare(units(a), units(b), 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpIW(a: *const u16, b: *const u16) -> i32 {
    unsafe { compare(units(a), units(b), IGNORE_CASE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpNW(a: *const u16, b: *const u16, count: i32) -> i32 {
    unsafe { compare(first(a, count), first(b, count), 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpNIW(a: *const u16, b: *const u16, count: i32) -> i32 {
    unsafe { compare(first(a, count), first(b, count), IGNORE_CASE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpNA(a: *const u8, b: *const u8, count: i32) -> i32 {
    unsafe { compare(&first_narrow(a, count), &first_narrow(b, count), 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpNIA(a: *const u8, b: *const u8, count: i32) -> i32 {
    unsafe {
        compare(
            &first_narrow(a, count),
            &first_narrow(b, count),
            IGNORE_CASE,
        )
    }
}

/// Those ending in `C` compare the character codes, without a language.
fn order<T: Copy + Into<u32>>(a: &[T], b: &[T], ignore_case: bool) -> i32 {
    let value = |text: &[T], at: usize| {
        let c: u32 = text.get(at).map_or(0, |&c| c.into());
        match u8::try_from(c) {
            Ok(letter) if ignore_case => letter.to_ascii_lowercase() as i32,
            _ => c as i32,
        }
    };
    let differences = (0..a.len().max(b.len())).map(|at| value(a, at) - value(b, at));
    differences.into_iter().find(|&d| d != 0).unwrap_or(0)
}

const ALL: i32 = i32::MAX;

macro_rules! ordinal {
    ($($name:ident $kind:ty, $ignore:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(a: *const $kind, b: *const $kind) -> i32 {
            unsafe { order(first(a, ALL), first(b, ALL), $ignore) }
        }
    )* };
}

ordinal! {
    StrCmpCA u8, false;
    StrCmpCW u16, false;
}

macro_rules! counted {
    ($($name:ident $kind:ty, $ignore:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(a: *const $kind, b: *const $kind, count: i32) -> i32 {
            unsafe { order(first(a, count), first(b, count), $ignore) }
        }
    )* };
}

counted! {
    StrCmpNCA u8, false;
    StrCmpNCW u16, false;
    StrCmpNICA u8, true;
    StrCmpNICW u16, true;
}

unsafe extern "system" fn StrCmpICA(a: *const u8, b: *const u8) -> i32 {
    unsafe { order(first(a, ALL), first(b, ALL), true) }
}

unsafe extern "system" fn StrCmpICW(a: *const u16, b: *const u16) -> i32 {
    unsafe { order(first(a, ALL), first(b, ALL), true) }
}

comun::numbered! {
    StrCmpICA: StrCmpICA = 157;
    StrCmpICW: StrCmpICW = 158;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrIsIntlEqualW(
    sensitive: Bool,
    a: *const u16,
    b: *const u16,
    count: i32,
) -> Bool {
    let flags = if sensitive != 0 { 0 } else { IGNORE_CASE };
    unsafe { (compare(first(a, count), first(b, count), flags) == 0) as Bool }
}

// --- Buscar ---

fn same_letter(a: u16, b: u16, ignore_case: bool) -> bool {
    a == b || ignore_case && same(&[a], &[b])
}

/// A text inside another. The empty one is not in any.
unsafe fn find<T: Copy + PartialEq>(
    text: *const T,
    all: &[T],
    wanted: &[T],
    equal: impl Fn(&[T], &[T]) -> bool,
) -> *const T {
    if wanted.is_empty() {
        return ptr::null();
    }
    match all
        .windows(wanted.len())
        .position(|part| equal(part, wanted))
    {
        Some(at) => text.wrapping_add(at),
        None => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrA(text: *const u8, wanted: *const u8) -> *const u8 {
    unsafe { find(text, first(text, ALL), first(wanted, ALL), |a, b| a == b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrIA(text: *const u8, wanted: *const u8) -> *const u8 {
    unsafe {
        let equal = |a: &[u8], b: &[u8]| a.eq_ignore_ascii_case(b);
        find(text, first(text, ALL), first(wanted, ALL), equal)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrNW(
    text: *const u16,
    wanted: *const u16,
    count: u32,
) -> *const u16 {
    unsafe {
        let all = first(text, count.min(ALL as u32) as i32);
        find(text, all, units(wanted), |a, b| a == b)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrNIW(
    text: *const u16,
    wanted: *const u16,
    count: u32,
) -> *const u16 {
    unsafe {
        let all = first(text, count.min(ALL as u32) as i32);
        find(text, all, units(wanted), same)
    }
}

/// A character, which in the single-byte ones may take two if it is one of the old East Asian ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrA(text: *const u8, wanted: u16) -> *const u8 {
    unsafe { find(text, first(text, ALL), &[wanted as u8], |a, b| a == b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrIA(text: *const u8, wanted: u16) -> *const u8 {
    unsafe {
        let equal = |a: &[u8], b: &[u8]| a.eq_ignore_ascii_case(b);
        find(text, first(text, ALL), &[wanted as u8], equal)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrW(text: *const u16, wanted: u16) -> *const u16 {
    unsafe { find(text, units(text), &[wanted], |a, b| a == b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrIW(text: *const u16, wanted: u16) -> *const u16 {
    unsafe { find(text, units(text), &[wanted], same) }
}

/// The last one. The end may not be the null.
unsafe fn last<T: Copy + PartialEq + Default>(
    text: *const T,
    end: *const T,
    equal: impl Fn(T) -> bool,
) -> *const T {
    // SAFETY: the end belongs to the same text.
    let all = unsafe {
        match end.is_null() || text.is_null() {
            true => first(text, ALL),
            false => slice::from_raw_parts(text, end.offset_from(text).max(0) as usize),
        }
    };
    match all.iter().rposition(|&c| equal(c)) {
        Some(at) => text.wrapping_add(at),
        None => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRChrW(
    text: *const u16,
    end: *const u16,
    wanted: u16,
) -> *const u16 {
    unsafe { last(text, end, |c| c == wanted) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRChrIW(
    text: *const u16,
    end: *const u16,
    wanted: u16,
) -> *const u16 {
    unsafe { last(text, end, |c| same_letter(c, wanted, true)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRChrA(text: *const u8, end: *const u8, wanted: u16) -> *const u8 {
    unsafe { last(text, end, |c| c == wanted as u8) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrPBrkW(text: *const u16, wanted: *const u16) -> *const u16 {
    let (all, wanted) = unsafe { (units(text), units(wanted)) };
    match all.iter().position(|c| wanted.contains(c)) {
        Some(at) => text.wrapping_add(at),
        None => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrPBrkA(text: *const u8, wanted: *const u8) -> *const u8 {
    let (all, wanted) = unsafe { (first(text, ALL), first(wanted, ALL)) };
    match all.iter().position(|c| wanted.contains(c)) {
        Some(at) => text.wrapping_add(at),
        None => ptr::null(),
    }
}

/// How many characters there are before one that is, or is not, from the set.
fn span<T: PartialEq>(all: &[T], set: &[T], inside: bool) -> i32 {
    let stop = all.iter().position(|c| set.contains(c) != inside);
    stop.unwrap_or(all.len()) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrSpnW(text: *const u16, set: *const u16) -> i32 {
    unsafe { span(units(text), units(set), true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrSpnA(text: *const u8, set: *const u8) -> i32 {
    unsafe { span(first(text, ALL), first(set, ALL), true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCSpnW(text: *const u16, set: *const u16) -> i32 {
    unsafe { span(units(text), units(set), false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCSpnA(text: *const u8, set: *const u8) -> i32 {
    unsafe { span(first(text, ALL), first(set, ALL), false) }
}

// --- Copying and trimming ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCpyW(target: *mut u16, source: *const u16) -> *mut u16 {
    if !target.is_null() {
        unsafe { put(target, units(source)) };
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCpyNW(
    target: *mut u16,
    source: *const u16,
    size: i32,
) -> *mut u16 {
    if !target.is_null() && size > 0 {
        unsafe { put(target, first(source, size - 1)) };
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCatW(target: *mut u16, source: *const u16) -> *mut u16 {
    if !target.is_null() {
        unsafe { put(target.add(units(target).len()), units(source)) };
    }
    target
}

/// `size` is what fits in total.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCatBuffW(
    target: *mut u16,
    source: *const u16,
    size: i32,
) -> *mut u16 {
    if !target.is_null() {
        unsafe {
            let length = units(target).len();
            StrCpyNW(target.add(length), source, size - length as i32);
        }
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCatBuffA(
    target: *mut u8,
    source: *const u8,
    size: i32,
) -> *mut u8 {
    if !target.is_null() {
        unsafe {
            let length = first(target, ALL).len();
            let room = size - length as i32;
            if room > 0 {
                let source = first(source, room - 1);
                let target = target.add(length);
                target.copy_from(source.as_ptr(), source.len());
                *target.add(source.len()) = 0;
            }
        }
    }
    target
}

/// The copy is freed with `LocalFree`.
unsafe fn duplicate<T: Copy + PartialEq + Default>(text: *const T) -> *mut T {
    const ZEROED: u32 = 0x40;
    unsafe {
        let text = first(text, ALL);
        let block: *mut T = LocalAlloc(ZEROED, size_of_val(text) + size_of::<T>()).cast();
        if !block.is_null() {
            block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        }
        block
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrDupW(text: *const u16) -> *mut u16 {
    unsafe { duplicate(text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrDupA(text: *const u8) -> *mut u8 {
    unsafe { duplicate(text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStrDupA(text: *const u8, copy: *mut *mut u16) -> i32 {
    unsafe {
        *copy = ptr::null_mut();
        if text.is_null() {
            return E_INVALIDARG;
        }
        *copy = allocated(&from_narrow(text));
    }
    S_OK
}

/// Removes the characters of the set from both ends.
unsafe fn trim<T: Copy + PartialEq + Default>(text: *mut T, set: *const T) -> Bool {
    if text.is_null() || set.is_null() {
        return 0;
    }
    unsafe {
        let (all, set) = (first(text, ALL), first(set, ALL));
        let start = all.iter().position(|c| !set.contains(c));
        let end = all.iter().rposition(|c| !set.contains(c));
        let (start, end) = (
            start.unwrap_or(all.len()),
            end.map_or(all.len(), |at| at + 1),
        );
        if start == 0 && end == all.len() {
            return 0;
        }
        text.copy_from(text.add(start), end - start);
        *text.add(end - start) = T::default();
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrTrimW(text: *mut u16, set: *const u16) -> Bool {
    unsafe { trim(text, set) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrTrimA(text: *mut u8, set: *const u8) -> Bool {
    unsafe { trim(text, set) }
}

// --- Numbers ---

/// With `hexadecimal`, `0x` is also valid. Nothing if it does not start with a number.
fn parse(text: &[u16], hexadecimal: bool) -> Option<i64> {
    let is_blank = |&&c: &&u16| matches!(c, 9..=13 | 32);
    let text = &text[text.iter().take_while(is_blank).count()..];
    let (negative, text) = match text.first().and_then(|&c| u8::try_from(c).ok()) {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let (radix, text) = match hexadecimal && starts_with(text, "0x") {
        true => (16, &text[2..]),
        false => (10, text),
    };
    let digits = text
        .iter()
        .map_while(|&c| char::from_u32(c as u32)?.to_digit(radix));
    let mut any = false;
    let value = digits.fold(0i64, |value, digit| {
        any = true;
        value.wrapping_mul(radix as i64).wrapping_add(digit as i64)
    });
    any.then_some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

pub fn number(text: &[u16]) -> i32 {
    parse(text, false).unwrap_or(0) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrToIntW(text: *const u16) -> i32 {
    number(unsafe { units(text) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrToIntA(text: *const u8) -> i32 {
    number(&unsafe { from_narrow(text) })
}

unsafe fn give_number<T>(
    text: &[u16],
    flags: u32,
    target: *mut T,
    convert: impl Fn(i64) -> T,
) -> Bool {
    const HEXADECIMAL: u32 = 1;
    let value = parse(text, flags & HEXADECIMAL != 0);
    if target.is_null() {
        return 0;
    }
    unsafe { *target = convert(value.unwrap_or(0)) };
    value.is_some() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrToIntExW(text: *const u16, flags: u32, target: *mut i32) -> Bool {
    unsafe { give_number(units(text), flags, target, |value| value as i32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrToIntExA(text: *const u8, flags: u32, target: *mut i32) -> Bool {
    unsafe { give_number(&from_narrow(text), flags, target, |value| value as i32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrToInt64ExW(
    text: *const u16,
    flags: u32,
    target: *mut i64,
) -> Bool {
    unsafe { give_number(units(text), flags, target, |value| value) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrToInt64ExA(text: *const u8, flags: u32, target: *mut i64) -> Bool {
    unsafe { give_number(&from_narrow(text), flags, target, |value| value) }
}

// --- Sizes ---

fn with_commas(value: u64) -> String {
    let digits = alloc::format!("{value}");
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Three digits, without rounding: `1.46 KB`, `14.6 KB`, `146 KB`.
fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1024 {
        return alloc::format!("{bytes} bytes");
    }
    let mut value = bytes;
    let mut unit = 0;
    while value >= 1024 * 1000 {
        value /= 1024;
        unit += 1;
    }
    let whole = value / 1024;
    let hundredths = value % 1024 * 100 / 1024;
    let number = match whole {
        0..10 => alloc::format!("{whole}.{hundredths:02}"),
        10..100 => alloc::format!("{whole}.{}", hundredths / 10),
        _ => alloc::format!("{whole}"),
    };
    alloc::format!("{number} {}", UNITS[unit])
}

/// Always in thousands, and rounded up.
fn thousands_text(bytes: u64) -> String {
    alloc::format!("{} KB", with_commas(bytes.div_ceil(1024)))
}

unsafe fn give_text(text: &str, target: *mut u16, size: u32) -> *mut u16 {
    if target.is_null() || size == 0 {
        return ptr::null_mut();
    }
    let text = wide(text);
    unsafe { put(target, &text[..text.len().min(size as usize - 1)]) };
    target
}

unsafe fn give_narrow_text(text: &str, target: *mut u8, size: u32) -> *mut u8 {
    if target.is_null() || size == 0 {
        return ptr::null_mut();
    }
    let count = text.len().min(size as usize - 1);
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSizeW(
    bytes: i64,
    target: *mut u16,
    size: u32,
) -> *mut u16 {
    unsafe { give_text(&size_text(bytes.max(0) as u64), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSizeA(
    bytes: u32,
    target: *mut u8,
    size: u32,
) -> *mut u8 {
    unsafe { give_narrow_text(&size_text(bytes as u64), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSize64A(
    bytes: i64,
    target: *mut u8,
    size: u32,
) -> *mut u8 {
    unsafe { give_narrow_text(&size_text(bytes.max(0) as u64), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSizeEx(
    bytes: u64,
    _flags: u32,
    target: *mut u16,
    size: u32,
) -> i32 {
    match unsafe { give_text(&size_text(bytes), target, size) }.is_null() {
        true => E_INVALIDARG,
        false => S_OK,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatKBSizeW(
    bytes: i64,
    target: *mut u16,
    size: u32,
) -> *mut u16 {
    unsafe { give_text(&thousands_text(bytes.max(0) as u64), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatKBSizeA(bytes: i64, target: *mut u8, size: u32) -> *mut u8 {
    unsafe { give_narrow_text(&thousands_text(bytes.max(0) as u64), target, size) }
}

/// `2 hr 3 min 4 sec`, with the requested digits and zeros after them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFromTimeIntervalW(
    target: *mut u16,
    size: u32,
    ms: u32,
    digits: i32,
) -> i32 {
    let seconds = (ms as u64 + 500) / 1000;
    let parts = [
        (seconds / 3600, " hr"),
        (seconds / 60 % 60, " min"),
        (seconds % 60, " sec"),
    ];
    let mut left = digits.max(0) as u32;
    let mut text = String::new();
    for (value, name) in parts {
        if text.is_empty() && value == 0 && name != " sec" || left == 0 {
            continue;
        }
        let figures = value.checked_ilog10().map_or(1, |log| log + 1);
        // What does not fit in the requested digits becomes zero.
        let dropped = 10u64.pow(figures.saturating_sub(left));
        left = left.saturating_sub(figures);
        text.push_str(&alloc::format!(" {}{name}", value / dropped * dropped));
    }
    unsafe { give_text(&text, target, size) };
    text.len() as i32
}

// --- Texts with placeholders ---

crate::lazy::lazy! { c"user32.dll":
    fn wvsprintfW(target: *mut u16, pattern: *const u16, arguments: *const u64) -> i32;
    fn wvsprintfA(target: *mut u8, pattern: *const u8, arguments: *const u64) -> i32;
}

/// The longest text produced by those of `user32`, which are the ones that know how.
const LONGEST: usize = 1025;

/// Returns how many characters it has written, or a negative number if they did not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn wvnsprintfW(
    target: *mut u16,
    size: i32,
    pattern: *const u16,
    arguments: *const u64,
) -> i32 {
    if target.is_null() || size <= 0 {
        return -1;
    }
    let mut text = [0u16; LONGEST];
    unsafe {
        let length = wvsprintfW(text.as_mut_ptr(), pattern, arguments).max(0) as usize;
        let count = length.min(size as usize - 1);
        put(target, &text[..count]);
        if count < length { -1 } else { count as i32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn wvnsprintfA(
    target: *mut u8,
    size: i32,
    pattern: *const u8,
    arguments: *const u64,
) -> i32 {
    if target.is_null() || size <= 0 {
        return -1;
    }
    let mut text = [0u8; LONGEST];
    unsafe {
        let length = wvsprintfA(text.as_mut_ptr(), pattern, arguments).max(0) as usize;
        let count = length.min(size as usize - 1);
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
        if count < length { -1 } else { count as i32 }
    }
}

/// In Windows, an argument list is just a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wnsprintfW(
    target: *mut u16,
    size: i32,
    pattern: *const u16,
    arguments: ...
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let arguments = core::mem::transmute::<VaList, *const u64>(arguments);
        wvnsprintfW(target, size, pattern, arguments)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wnsprintfA(
    target: *mut u8,
    size: i32,
    pattern: *const u8,
    arguments: ...
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let arguments = core::mem::transmute::<VaList, *const u64>(arguments);
        wvnsprintfA(target, size, pattern, arguments)
    }
}

// --- `STRRET` ---

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemFree(block: *mut u8);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRetToBufW(
    value: *mut crate::items::StrRet,
    item: *const u8,
    target: *mut u16,
    size: u32,
) -> i32 {
    unsafe {
        let mut text = ptr::null_mut();
        let status = crate::items::StrRetToStrW(value, item, &mut text);
        if status != S_OK {
            return status;
        }
        StrCpyNW(target, text, size as i32);
        CoTaskMemFree(text.cast());
    }
    S_OK
}

// --- What something is opened with, as an object (`IQueryAssociations`) ---

const QUERY_ASSOCIATIONS: u128 = 0xC46CA590_3C3F_11D2_BEE6_0000F805CA57;

/// The type or class being asked about.
type Asked = Object<comun::user::Lock<Vec<u16>>>;

static ASKED_TABLE: Table<8> = Table([
    asked_query as *const (),
    Asked::add_reference as *const (),
    Asked::release as *const (),
    asked_start as *const (),
    asked_text as *const (),
    asked_nothing as *const (),
    asked_nothing as *const (),
    asked_nothing as *const (),
]);

unsafe extern "system" fn asked_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { crate::object::query(this, id, target, &[QUERY_ASSOCIATIONS]) }
}

unsafe extern "system" fn asked_start(
    this: u64,
    _flags: u32,
    name: *const u16,
    _key: u64,
    _window: u64,
) -> i32 {
    unsafe { *Asked::at(this).data.lock() = units(name).to_vec() };
    S_OK
}

unsafe extern "system" fn asked_text(
    this: u64,
    flags: u32,
    kind: u32,
    extra: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    unsafe {
        let name = terminated(&Asked::at(this).data.lock());
        crate::associations::AssocQueryStringW(flags, kind, name.as_ptr(), extra, target, size)
    }
}

/// The keys and the data, which are not stored that way.
extern "system" fn asked_nothing(_: u64, _: u32, _: u32, _: u64, _: u64) -> i32 {
    const NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;
    NO_ASSOCIATION
}

/// The class identifier is passed by value, which is sixteen bytes: a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocCreate(
    class: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    /// `CLSID_QueryAssociations`.
    const CLASS: u128 = 0xA07034FD_6CAA_4954_AC3F_97A27216F98A;
    const NO_CLASS: i32 = 0x8004_0111_u32 as i32;
    unsafe {
        *target = 0;
        if crate::object::guid(class) != CLASS {
            return NO_CLASS;
        }
        let made = Asked::create(&ASKED_TABLE, comun::user::Lock::new(Vec::new()));
        crate::item::hand_over(made, id, target)
    }
}
