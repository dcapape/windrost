//! Comparison and classification of texts, without differences between languages.

use crate::locale::{Language, Locale, user_language};
use crate::text::{CP_UTF8, copy_text, pointer, to_wide};
use crate::{Bool, FALSE, SetLastError, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::slice;
use unicode_normalization::UnicodeNormalization;

const LESS: i32 = 1;
const EQUAL: i32 = 2;
const GREATER: i32 = 3;

pub fn upper(c: u16) -> u16 {
    change(c, |c| c.to_uppercase())
}

fn lower(c: u16) -> u16 {
    change(c, |c| c.to_lowercase())
}

/// A character that turns into several when changed stays as it is.
fn change<I: Iterator<Item = char>>(c: u16, action: impl Fn(char) -> I) -> u16 {
    let Some(old) = char::from_u32(c as u32) else {
        return c;
    };
    let mut new = action(old);
    match (new.next(), new.next()) {
        (Some(new), None) => u16::try_from(new as u32).unwrap_or(c),
        _ => c,
    }
}

/// Text with its length, which if negative reaches up to the null.
pub unsafe fn text<'a>(text: *const u16, length: i32) -> &'a [u16] {
    if length < 0 {
        return unsafe { crate::text::wide(text) };
    }
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, length as usize) }
}

fn result(ordering: Ordering) -> i32 {
    match ordering {
        Ordering::Less => LESS,
        Ordering::Equal => EQUAL,
        Ordering::Greater => GREATER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringOrdinal(
    a: *const u16,
    a_length: i32,
    b: *const u16,
    b_length: i32,
    ignore_case: Bool,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let (a, b) = unsafe { (text(a, a_length), text(b, b_length)) };
    let key = |&c: &u16| if ignore_case != 0 { upper(c) } else { c };
    result(a.iter().map(key).cmp(b.iter().map(key)))
}

/// The first thing that counts when sorting a letter: neither case nor accents, and symbols before
/// numbers and letters. Hyphens and apostrophes, which do not have it, only decide when everything
/// else is equal: "co-op" goes next to "coop".
fn weight(c: u16) -> Option<char> {
    const SIGNS: &str = " !\"#$%&()*,./:;?@[\\]^_`{|}~+<=>";
    const FIRST_SIGN: u32 = 0x22;
    const FIRST_DIGIT: u32 = 0x42;
    const FIRST_LETTER: u32 = 0x4C;
    const SOFT_HYPHEN: u16 = 0xAD;
    let c = match lower(c) {
        HYPHEN | APOSTROPHE | SOFT_HYPHEN => return None,
        accented @ 0xE0..=0xFF => LATIN[accented as usize - 0xE0] as u32,
        other => other as u32,
    };
    let c = char::from_u32(c).unwrap_or('\u{FFFD}');
    let weight = match c {
        '\0'..='\x1F' => c as u32 + 2,
        '0'..='9' => c as u32 - '0' as u32 + FIRST_DIGIT,
        'a'..='z' => c as u32 - 'a' as u32 + FIRST_LETTER,
        _ => match SIGNS.find(c) {
            Some(place) => place as u32 + FIRST_SIGN,
            None => return Some(c),
        },
    };
    char::from_u32(weight)
}

const HYPHEN: u16 = b'-' as u16;
const APOSTROPHE: u16 = b'\'' as u16;
/// The letters from `U+00E0` to `U+00FF` without their accent. Those that have none stay the same.
const LATIN: [char; 32] = [
    'a', 'a', 'a', 'a', 'a', 'a', 'æ', 'c', 'e', 'e', 'e', 'e', 'i', 'i', 'i', 'i', 'ð', 'n', 'o',
    'o', 'o', 'o', 'o', '÷', 'ø', 'u', 'u', 'u', 'u', 'y', 'þ', 'y',
];

/// Approximate dictionary order: first the letters; if tied, the accents; then, lowercase first,
/// and finally the hyphens.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringW(
    _locale: u32,
    flags: u32,
    a: *const u16,
    a_length: i32,
    b: *const u16,
    b_length: i32,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let (a, b) = unsafe { (text(a, a_length), text(b, b_length)) };
    if a == b {
        return EQUAL;
    }
    let first = weights(a).cmp(weights(b));
    result(first.then_with(|| sort_key(a, flags).cmp(&sort_key(b, flags))))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringEx(
    _locale: u64,
    flags: u32,
    a: *const u16,
    a_length: i32,
    b: *const u16,
    b_length: i32,
    _version: u64,
    _reserved: u64,
    _parameter: u64,
) -> i32 {
    unsafe { CompareStringW(0, flags, a, a_length, b, b_length) }
}

/// Without either of them, they are equal; the missing one goes first.
pub unsafe fn compare(a: *const u16, b: *const u16, flags: u32) -> i32 {
    match (a.is_null(), b.is_null()) {
        (true, true) => 0,
        (true, false) => -1,
        (false, true) => 1,
        (false, false) => unsafe { CompareStringW(0, flags, a, -1, b, -1) - EQUAL },
    }
}

pub const IGNORE_CASE: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpW(a: *const u16, b: *const u16) -> i32 {
    unsafe { compare(a, b, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpiW(a: *const u16, b: *const u16) -> i32 {
    unsafe { compare(a, b, IGNORE_CASE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpiA(a: *const u8, b: *const u8) -> i32 {
    unsafe {
        let (a, b) = (to_wide(a), to_wide(b));
        compare(pointer(&a), pointer(&b), IGNORE_CASE)
    }
}

/// What gives the order of `CompareStringW` when comparing byte by byte. It holds no zeros, except
/// the final one.
fn sort_key(text: &[u16], flags: u32) -> Vec<u8> {
    const IGNORE_ACCENTS: u32 = 2;
    const SEPARATOR: u8 = 1;
    /// A letter without an accent, or a lowercase one.
    const PLAIN: u8 = 2;
    const CAPITAL: u8 = 3;
    let mut key = weights(text).collect::<String>().into_bytes();
    let letters = text.iter().filter(|&&c| weight(c).is_some());
    key.push(SEPARATOR);
    if flags & IGNORE_ACCENTS == 0 {
        key.extend(letters.clone().map(|&c| match lower(c) {
            c @ 0xE0..=0xFF if LATIN[c as usize - 0xE0].is_ascii() => c as u8,
            _ => PLAIN,
        }));
    }
    key.push(SEPARATOR);
    if flags & IGNORE_CASE == 0 {
        key.extend(letters.map(|&c| if c == lower(c) { PLAIN } else { CAPITAL }));
    }
    key.push(SEPARATOR);
    // The earlier a hyphen is, the later the text goes.
    let mut place = u8::MAX;
    for &c in text {
        match c {
            APOSTROPHE => key.extend([place, PLAIN]),
            HYPHEN => key.extend([place, CAPITAL]),
            _ => place = place.saturating_sub(1).max(PLAIN),
        }
    }
    key.push(0);
    key
}

fn weights(text: &[u16]) -> impl Iterator<Item = char> {
    text.iter().filter_map(|&c| weight(c))
}

const SORT_KEY: u32 = 0x400;

/// Copies the result if it fits. With size zero, it only measures it.
pub unsafe fn deliver<T: Copy>(result: &[T], target: *mut T, size: i32) -> i32 {
    if size == 0 {
        return result.len() as i32;
    }
    if result.len() > size as usize {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { target.copy_from(result.as_ptr(), result.len()) };
    result.len() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringW(
    _locale: u32,
    flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    const LOWERCASE: u32 = 0x100;
    const UPPERCASE: u32 = 0x200;
    if source.is_null() || length == 0 || size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut result = unsafe { text(source, length) }.to_vec();
    if flags & SORT_KEY != 0 {
        // They are bytes, and the size is also in bytes.
        return unsafe { deliver(&sort_key(&result, flags), target.cast(), size) };
    }
    if length < 0 {
        result.push(0);
    }
    for c in &mut result {
        *c = match flags {
            _ if flags & UPPERCASE != 0 => upper(*c),
            _ if flags & LOWERCASE != 0 => lower(*c),
            _ => *c,
        };
    }
    unsafe { deliver(&result, target, size) }
}

/// Text of a function ending in `A`. Up to the null, which also counts.
pub unsafe fn narrow(source: *const u8, length: i32) -> Vec<u16> {
    let length = match length {
        ..0 => unsafe { crate::text::lstrlenA(source) as usize + 1 },
        length => length as usize,
    };
    let bytes = unsafe { slice::from_raw_parts(source, length) };
    String::from_utf8_lossy(bytes).encode_utf16().collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringA(
    locale: u32,
    flags: u32,
    source: *const u8,
    length: i32,
    target: *mut u8,
    size: i32,
) -> i32 {
    if source.is_null() || length == 0 || size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut text = unsafe { narrow(source, length) };
    if flags & SORT_KEY != 0 {
        if length < 0 {
            text.pop();
        }
        return unsafe { deliver(&sort_key(&text, flags), target, size) };
    }
    let count = text.len() as i32;
    let mut mapped = alloc::vec![0; text.len()];
    unsafe {
        LCMapStringW(
            locale,
            flags,
            text.as_ptr(),
            count,
            mapped.as_mut_ptr(),
            count,
        );
        deliver(String::from_utf16_lossy(&mapped).as_bytes(), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringEx(
    _locale: u64,
    flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
    _version: u64,
    _reserved: u64,
    _parameter: u64,
) -> i32 {
    unsafe { LCMapStringW(0, flags, source, length, target, size) }
}

/// Joins letters with their accents or separates them and, if requested, changes the compatibility
/// characters to the ordinary ones. With size zero, it says how much it will take; if it does not
/// fit, the same as a negative number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NormalizeString(
    form: i32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    if source.is_null() || length < -1 || size < 0 || (target.is_null() && size > 0) {
        return fail(error::INVALID_PARAMETER);
    }
    let units = unsafe { text(source, length) };
    let mut valid = String::with_capacity(units.len());
    let mut at = 0;
    for c in char::decode_utf16(units.iter().copied()) {
        let c = match c {
            Ok(c) => c,
            // For measuring it does not matter if it is malformed.
            Err(_) if size == 0 => char::REPLACEMENT_CHARACTER,
            Err(error) => {
                // Where the thing that is not a character is: if it is half a pair, where the other
                // half should be.
                let half = (0xD800..0xDC00).contains(&error.unpaired_surrogate());
                let followed = at + 1 < units.len() || length < 0;
                SetLastError(error::NO_UNICODE_TRANSLATION);
                return -((at + (half && followed) as usize) as i32);
            }
        };
        at += c.len_utf16();
        valid.push(c);
    }
    let mut result: Vec<u16> = Vec::with_capacity(units.len() + 1);
    let mut add = |c: char| result.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    match form {
        1 => valid.nfc().for_each(&mut add),
        2 => valid.nfd().for_each(&mut add),
        5 => valid.nfkc().for_each(&mut add),
        6 => valid.nfkd().for_each(&mut add),
        _ => return fail(error::INVALID_PARAMETER),
    }
    if length < 0 {
        result.push(0);
    }
    SetLastError(0);
    match unsafe { deliver(&result, target, size) } {
        0 if !result.is_empty() => -(result.len() as i32),
        written => written,
    }
}

/// `GetStringType` types with class 1, the same as those of `ctype.h`.
fn all_that_are(kinds: &[(bool, u16)]) -> u16 {
    let kinds = kinds.iter().filter(|kind| kind.0);
    kinds.fold(0, |all, kind| all | kind.1)
}

fn general_class(c: char) -> u16 {
    all_that_are(&[
        (c.is_uppercase(), 1),
        (c.is_lowercase(), 2),
        (c.is_ascii_digit(), 4),
        (c.is_whitespace(), 8),
        (c.is_ascii_punctuation(), 0x10),
        (c.is_control(), 0x20),
        (c == ' ' || c == '\t', 0x40),
        (c.is_ascii_hexdigit(), 0x80),
        (c.is_alphabetic(), 0x100),
        // It is defined.
        (true, 0x200),
    ])
}

/// In which direction it is written and what it goes with. It does not distinguish those that go to
/// the left.
fn direction_class(c: char) -> u16 {
    match c {
        '0'..='9' | '²' | '³' | '¹' => 3,
        '+' | '-' => 4,
        '#'..='%' | '¢'..='¥' | '°' | '±' => 5,
        ',' | '.' | '/' | ':' | '\u{A0}' => 7,
        '\n' | '\r' | '\x1C'..='\x1E' | '\u{85}' => 8,
        '\t' | '\x0B' | '\x1F' => 9,
        '\x0C' | ' ' => 0xA,
        _ if c.is_control() || c == '\u{AD}' => 0,
        _ if c.is_alphabetic() => 1,
        _ => 0xB,
    }
}

/// Other data of each character. Outside the Latin ones it is approximate.
fn extra_class(c: char) -> u16 {
    const ACCENTED: u16 = 0x3;
    const SYMBOL: u16 = 0x8;
    const HALF_WIDTH: u16 = 0x40;
    const JOINS_WORDS: u16 = 0x400;
    const ALPHABETIC: u16 = 0x8000;
    match c {
        '\t'..='\r' => SYMBOL,
        '0'..='9' => HALF_WIDTH,
        '\'' | '-' => JOINS_WORDS | HALF_WIDTH,
        '^' | '`' => JOINS_WORDS | HALF_WIDTH | SYMBOL | 2,
        '"' | '$' | '/' | '=' | '@' | '\\' | '_' | '~' => JOINS_WORDS | HALF_WIDTH | SYMBOL,
        ' '..='~' if !c.is_ascii_alphabetic() => HALF_WIDTH | SYMBOL,
        'A'..='Z' | 'a'..='z' => ALPHABETIC | HALF_WIDTH,
        'ª' | 'º' => ALPHABETIC | JOINS_WORDS,
        'Æ' | 'Ð' | 'Þ' | 'ß' | 'æ' | 'ð' | 'þ' => ALPHABETIC,
        'À'..='ÿ' if c.is_alphabetic() => ALPHABETIC | ACCENTED,
        _ if c.is_alphabetic() => ALPHABETIC,
        '\u{A0}'..='¿' | '×' | '÷' if !c.is_numeric() => SYMBOL,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeW(
    class: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
) -> Bool {
    let classify = match class {
        1 => general_class,
        2 => direction_class,
        4 => extra_class,
        _ => return fail(error::INVALID_PARAMETER),
    };
    if source.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let mut units = unsafe { text(source, length) }.to_vec();
    if length < 0 {
        units.push(0);
    }
    for (index, unit) in units.into_iter().enumerate() {
        let c = char::from_u32(unit as u32).unwrap_or('\u{FFFD}');
        unsafe { *target.add(index) = classify(c) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeExW(
    _locale: u32,
    class: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
) -> Bool {
    unsafe { GetStringTypeW(class, source, length, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeExA(
    _locale: u32,
    class: u32,
    source: *const u8,
    length: i32,
    target: *mut u16,
) -> Bool {
    if source.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        let text = narrow(source, length);
        GetStringTypeW(class, text.as_ptr(), text.len() as i32, target)
    }
}

/// The double-byte code pages, Asian, are not supported.
#[unsafe(no_mangle)]
pub extern "system" fn IsDBCSLeadByte(_byte: u8) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsDBCSLeadByteEx(_page: u32, _byte: u8) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidCodePage(page: u32) -> Bool {
    (page == CP_UTF8) as Bool
}

/// `CPINFO`.
#[repr(C)]
pub struct CodePage {
    maximum_size: u32,
    default: [u8; 2],
    lead: [u8; 12],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCPInfo(_page: u32, target: *mut CodePage) -> Bool {
    unsafe {
        *target = CodePage {
            maximum_size: 4,
            default: [b'?', 0],
            lead: [0; 12],
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadLocale() -> u32 {
    user_language().number()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLCID() -> u32 {
    Language::SYSTEM.number()
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidLocale(locale: u32, _flags: u32) -> Bool {
    let mut numbers = Language::all().map(Language::number);
    numbers.any(|number| number == locale) as Bool
}

/// A piece of data of a language, as text or, if so requested, as a 32-bit number, which takes the
/// place of several characters.
unsafe fn locale_data<T: Copy + Default>(
    locale: Locale,
    kind: u32,
    convert: impl Fn(&str) -> Vec<T>,
    target: *mut T,
    size: i32,
) -> i32 {
    const AS_NUMBER: u32 = 0x2000_0000;
    const LANGUAGE: u32 = 0x01;
    let Some(text) = locale.text(kind) else {
        return fail(error::INVALID_FLAGS);
    };
    if kind & AS_NUMBER == 0 {
        let mut text = convert(&text);
        text.push(T::default());
        return unsafe { deliver(&text, target, size) };
    }
    let base = if kind & 0xFFFF == LANGUAGE { 16 } else { 10 };
    let Ok(number) = u32::from_str_radix(&text, base) else {
        return fail(error::INVALID_FLAGS);
    };
    let count = (size_of::<u32>() / size_of::<T>()) as i32;
    if size == 0 {
        return count;
    }
    if size < count {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { target.cast::<u32>().write_unaligned(number) };
    count
}

unsafe fn wide_data(locale: Locale, kind: u32, target: *mut u16, size: i32) -> i32 {
    let convert = |text: &str| text.encode_utf16().collect();
    unsafe { locale_data(locale, kind, convert, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoW(
    locale: u32,
    kind: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    if size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let locale = Locale::by_number_or_english(locale);
    unsafe { wide_data(locale, kind, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoA(
    locale: u32,
    kind: u32,
    target: *mut u8,
    size: i32,
) -> i32 {
    if size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let locale = Locale::by_number_or_english(locale);
    unsafe { locale_data(locale, kind, |text| text.into(), target, size) }
}

/// The number of a language, or zero if it is not known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocaleNameToLCID(name: *const u16, _flags: u32) -> u32 {
    match unsafe { Locale::by_name(name) } {
        Some(locale) => locale.language.number(),
        None => fail(error::INVALID_PARAMETER) as u32,
    }
}

/// And the other way round: the name of a language, among the existing ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCIDToLocaleName(
    number: u32,
    target: *mut u16,
    size: i32,
    _flags: u32,
) -> i32 {
    match Locale::by_number(number) {
        Some(locale) => unsafe { wide_data(locale, NAME, target, size) },
        None => fail(error::INVALID_PARAMETER),
    }
}

/// `LOCALE_SNAME`.
const NAME: u32 = 0x5C;

/// With the language given by name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoEx(
    locale: *const u16,
    kind: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    match unsafe { Locale::by_name(locale) } {
        Some(_) if size < 0 => fail(error::INVALID_PARAMETER),
        Some(locale) => unsafe { wide_data(locale, kind, target, size) },
        None => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserDefaultLocaleName(target: *mut u16, size: i32) -> i32 {
    unsafe { wide_data(Locale::user(), NAME, target, size) }
}

/// The language programs should show their texts in: English, which is the one they all have.
/// List of a single language, ending in an empty text. The size comes in and goes out through
/// `size`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserPreferredUILanguages(
    flags: u32,
    count: *mut u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    const BY_NUMBER: u32 = 4;
    let text = match flags & BY_NUMBER {
        0 => Language::English.name(),
        _ => "0409",
    };
    let list: alloc::vec::Vec<u16> = text.encode_utf16().chain([0]).collect();
    let needed = list.len() as u32 + 1;
    unsafe {
        *count = 1;
        let room = size.replace(needed);
        if target.is_null() && room == 0 {
            return TRUE;
        }
        if target.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        copy_text(&list, target, room);
    }
    TRUE
}

macro_rules! same_languages {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            flags: u32,
            count: *mut u32,
            target: *mut u16,
            size: *mut u32,
        ) -> Bool {
            unsafe { GetUserPreferredUILanguages(flags, count, target, size) }
        }
    )* };
}

same_languages! {
    GetThreadPreferredUILanguages GetSystemPreferredUILanguages GetProcessPreferredUILanguages
}
