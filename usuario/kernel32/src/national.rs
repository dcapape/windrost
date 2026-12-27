//! Comparación y clasificación de textos, sin diferencias entre idiomas.

use crate::dates::{DAYS, MONTHS};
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

/// Un carácter que al cambiar da varios se queda como está.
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

/// Texto con su longitud, que si es negativa llega hasta el nulo.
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

/// Lo primero que cuenta al ordenar una letra: ni las mayúsculas ni los acentos, y los
/// signos delante de los números y de las letras. Los guiones y los apóstrofos, que no
/// tienen, solo deciden cuando todo lo demás es igual: «co-op» va junto a «coop».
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
/// Las letras de `U+00E0` a `U+00FF` sin su acento. Las que no lo tienen siguen igual.
const LATIN: [char; 32] = [
    'a', 'a', 'a', 'a', 'a', 'a', 'æ', 'c', 'e', 'e', 'e', 'e', 'i', 'i', 'i', 'i', 'ð', 'n', 'o',
    'o', 'o', 'o', 'o', '÷', 'ø', 'u', 'u', 'u', 'u', 'y', 'þ', 'y',
];

/// Orden de diccionario aproximado: primero las letras; si empatan, los acentos; después,
/// las minúsculas delante, y al final los guiones.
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

/// Sin ninguno de los dos, son iguales; el que falta va delante.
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

/// Lo que da el orden de `CompareStringW` al comparar byte a byte. No lleva ceros, salvo
/// el del final.
fn sort_key(text: &[u16], flags: u32) -> Vec<u8> {
    const IGNORE_ACCENTS: u32 = 2;
    const SEPARATOR: u8 = 1;
    /// Una letra sin acento, o minúscula.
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
    // Cuanto antes está un guion, más detrás va el texto.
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

/// Copia el resultado si cabe. Con tamaño cero, solo lo mide.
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
        // Son bytes, y el tamaño también va en bytes.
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

/// Texto de una función acabada en `A`. Hasta el nulo, este también cuenta.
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

/// Junta o separa las letras de sus acentos y, si se pide, cambia los caracteres de
/// compatibilidad por los corrientes. Con tamaño cero, dice cuánto ocupará; si no cabe, lo
/// mismo en negativo.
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
            // Para medir da igual que esté mal.
            Err(_) if size == 0 => char::REPLACEMENT_CHARACTER,
            Err(error) => {
                // Dónde está lo que no es un carácter: si es media pareja, donde debería ir
                // la otra media.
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

/// Tipos de `GetStringType` con la clase 1, los mismos de `ctype.h`.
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
        // Está definido.
        (true, 0x200),
    ])
}

/// En qué dirección se escribe y con qué va. No distingue las que van hacia la izquierda.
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

/// Otros datos de cada carácter. Fuera de los latinos es aproximado.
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

/// Las páginas de códigos de dos bytes, asiáticas, no se admiten.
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

const ENGLISH: u32 = 0x409;

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadLocale() -> u32 {
    ENGLISH
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLCID() -> u32 {
    ENGLISH
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidLocale(locale: u32, _flags: u32) -> Bool {
    (locale == ENGLISH) as Bool
}

/// Los datos de un idioma, en su versión estadounidense.
fn locale_text(kind: u32) -> Option<&'static str> {
    let kind = kind & 0xFFFF;
    // La semana empieza aquí en lunes.
    let day = |at: u32| (at as usize + 1) % DAYS.len();
    Some(match kind {
        0x01 => "0409",
        0x02 => "English (United States)",
        0x03 => "ENU",
        0x04 => "English",
        0x05 | 0x0A => "1", // el prefijo del teléfono
        0x06 | 0x08 => "United States",
        0x07 => "USA",
        0x09 => "0409",
        0x0B => "437",
        0x0C => ",",
        0x0D => "1", // medidas no métricas
        0x0E => ".",
        0x0F => ",",
        0x10 => "3;0",
        0x11 => "2",
        0x12 => "1",
        0x13 => "0123456789",
        0x14 => "$",
        0x15 => "USD",
        0x16 => ".",
        0x17 => ",",
        0x18 => "3;0",
        0x19 | 0x1A => "2", // decimales del dinero
        0x1B | 0x1C => "0", // el símbolo va delante, y lo que se debe, entre paréntesis
        0x1D => "/",
        0x1E => ":",
        0x1F => "M/d/yyyy",
        0x20 => "dddd, MMMM d, yyyy",
        0x21 | 0x23 => "0", // primero el mes, y 12 horas
        0x22 | 0x24 => "1",
        0x25..=0x27 => "0", // sin ceros delante
        0x28 => "AM",
        0x29 => "PM",
        0x2A..=0x30 => DAYS[day(kind - 0x2A)],
        0x31..=0x37 => &DAYS[day(kind - 0x31)][..3],
        0x38..=0x43 => MONTHS[kind as usize - 0x38],
        0x44..=0x4F => &MONTHS[kind as usize - 0x44][..3],
        0x50 => "",
        0x51 => "-",
        0x52 => "3",
        0x53 | 0x55 | 0x57 => "0",
        0x54 | 0x56 => "1",
        0x59 => "en",
        0x5A => "US",
        0x5B => "244",
        0x5C => "en-US",
        0x5D => "h:mm:ss",
        0x60..=0x66 => &DAYS[day(kind - 0x60)][..2],
        0x67 => "eng",
        0x68 => "USA",
        0x69 => "NaN",
        0x6A => "∞",
        0x6B => "-∞",
        0x6C => "Latn;",
        0x6D => "en",
        0x6E | 0x7B => "en-US",
        0x6F => "English",
        0x70 | 0x71 => "0", // de izquierda a derecha, y de un país
        0x72 | 0x73 => "English (United States)",
        0x74 | 0x75 => "1",
        0x76 => "%",
        0x77 => "‰",
        0x78 => "MMMM d",
        0x79 => "h:mm tt",
        0x7A => "ENG ",
        0x7C => "dddd, MMMM d",
        0x1001 => "English",
        0x1002 => "United States",
        0x1003 => "h:mm:ss tt",
        0x1004 => "65001",
        0x1005 => "0",
        0x1006 => "MMMM yyyy",
        0x1007 | 0x1008 => "US Dollar",
        0x1009 | 0x100A => "1", // calendario gregoriano y papel de carta
        0x100B => "0",
        0x100C => "6", // la semana empieza en domingo
        0x100D => "0", // la primera es la del 1 de enero
        0x100E | 0x100F => "",
        0x1010 => "1",
        0x1011 => "10000",
        0x1012 => "037",
        0x1013 => "Default",
        0x1014 => "1",
        _ => return None,
    })
}

/// Un dato de un idioma, como texto o, si se pide así, como número de 32 bits, que
/// ocupa el sitio de varios caracteres.
unsafe fn locale_data<T: Copy + Default>(
    kind: u32,
    convert: impl Fn(&str) -> Vec<T>,
    target: *mut T,
    size: i32,
) -> i32 {
    const AS_NUMBER: u32 = 0x2000_0000;
    const LANGUAGE: u32 = 0x01;
    let Some(text) = locale_text(kind) else {
        return fail(error::INVALID_FLAGS);
    };
    if kind & AS_NUMBER == 0 {
        let mut text = convert(text);
        text.push(T::default());
        return unsafe { deliver(&text, target, size) };
    }
    let base = if kind & 0xFFFF == LANGUAGE { 16 } else { 10 };
    let Ok(number) = u32::from_str_radix(text, base) else {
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

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoW(
    _locale: u32,
    kind: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    if size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { locale_data(kind, |text| text.encode_utf16().collect(), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoA(
    _locale: u32,
    kind: u32,
    target: *mut u8,
    size: i32,
) -> i32 {
    if size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { locale_data(kind, |text| text.into(), target, size) }
}

/// Solo está el idioma que hay, el del usuario (nulo) y el neutro.
pub unsafe fn known_locale(name: *const u16) -> bool {
    let name = String::from_utf16_lossy(unsafe { crate::text::wide(name) });
    let known = ["", "en-US", "!x-sys-default-locale"];
    known.iter().any(|known| known.eq_ignore_ascii_case(&name))
}

/// El número de un idioma, o cero si no se conoce.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocaleNameToLCID(name: *const u16, _flags: u32) -> u32 {
    const ENGLISH: u32 = 0x409;
    match unsafe { known_locale(name) } {
        true => ENGLISH,
        false => fail(error::INVALID_PARAMETER) as u32,
    }
}

/// Y al revés: el nombre de un idioma, de los que hay.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCIDToLocaleName(
    number: u32,
    target: *mut u16,
    size: i32,
    _flags: u32,
) -> i32 {
    /// Inglés, y las formas de decir «el del usuario» y «el del sistema».
    const KNOWN: [u32; 4] = [0x409, 0, 0x400, 0x800];
    if !KNOWN.contains(&number) {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { GetUserDefaultLocaleName(target, size) }
}

/// Con el idioma por su nombre.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoEx(
    locale: *const u16,
    kind: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    if !unsafe { known_locale(locale) } {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { GetLocaleInfoW(0, kind, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserDefaultLocaleName(target: *mut u16, size: i32) -> i32 {
    unsafe { GetLocaleInfoW(0, 0x5C, target, size) }
}

/// Lista de un solo idioma, acabada en un texto vacío. El tamaño entra y sale por
/// `size`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserPreferredUILanguages(
    flags: u32,
    count: *mut u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    const BY_NUMBER: u32 = 4;
    let kind = if flags & BY_NUMBER != 0 { 0x01 } else { 0x5C };
    let text = locale_text(kind).unwrap_or_default();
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
