//! The functions in C that support the locales: comparing texts, changing their case, converting
//! between bytes and `wchar_t`, and reading numbers.

use crate::crt::*;
use alloc::vec;
use alloc::vec::Vec;
use core::{ptr, slice};

/// What a locale needs to compare texts.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Collation {
    pub page: u32,
    pub locale: *const u16,
}

/// What a locale needs to classify characters.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ctypes {
    pub page: u32,
    pub table: *const u16,
    /// 1 if the table has to be freed, and -1 if it was made with `new[]`.
    pub owned: i32,
    pub locale: *const u16,
}

/// What a locale needs to convert characters.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Conversion {
    pub page: u32,
    pub max_bytes: u32,
    pub is_c: i32,
    lead_bytes: [u8; 32],
}

const UTF8: u32 = 65001;
/// Bits of the tables of characters.
pub mod mask {
    pub const UPPER: u16 = 1;
    pub const LOWER: u16 = 2;
    pub const LEAD_BYTE: u16 = 0x8000;
}

const EILSEQ: i32 = 42;
const EINVAL: i32 = 22;
const LC_TIME: usize = 5;

fn fail(error: i32) {
    // SAFETY: it is the one of this thread.
    unsafe { *_errno() = error };
}

/// Name of the current locale for something, or null if it is that of C.
fn locale_name(category: usize) -> *const u16 {
    // SAFETY: there is one for each category.
    unsafe { *___lc_locale_name_func().add(category) }
}

unsafe fn duplicate(name: *const u16) -> *const u16 {
    if name.is_null() {
        return name;
    }
    unsafe {
        let size = length(name) + 1;
        let copy = malloc(size * 2).cast::<u16>();
        if !copy.is_null() {
            ptr::copy_nonoverlapping(name, copy, size);
        }
        copy
    }
}

//= _Getcoll
pub extern "C" fn _Getcoll() -> Collation {
    // SAFETY: the name is that of the current locale.
    unsafe {
        Collation {
            page: ___lc_collate_cp_func(),
            locale: duplicate(locale_name(LC_COLLATE)),
        }
    }
}

//= _Getctype
pub extern "C" fn _Getctype() -> Ctypes {
    const COUNT: usize = 256;
    // SAFETY: the table of the current locale has 256 elements.
    unsafe {
        let current = __pctype_func();
        let copy = calloc(COUNT, 2).cast::<u16>();
        if !copy.is_null() {
            ptr::copy_nonoverlapping(current, copy, COUNT);
        }
        Ctypes {
            page: ___lc_codepage_func(),
            table: if copy.is_null() { current } else { copy },
            owned: !copy.is_null() as i32,
            locale: duplicate(locale_name(LC_COLLATE)),
        }
    }
}

//= _Getcvt
pub extern "C" fn _Getcvt() -> Conversion {
    // SAFETY: the table of the current locale has 256 elements.
    unsafe {
        let mut new = Conversion {
            page: ___lc_codepage_func(),
            max_bytes: ___mb_cur_max_func() as u32,
            is_c: locale_name(LC_CTYPE).is_null() as i32,
            lead_bytes: [0; 32],
        };
        if new.is_c == 0 {
            let table = slice::from_raw_parts(__pctype_func(), 256);
            for (byte, mask) in table.iter().enumerate() {
                if mask & mask::LEAD_BYTE != 0 {
                    new.lead_bytes[byte / 8] |= 1 << (byte % 8);
                }
            }
        }
        new
    }
}

//= _Getdateorder
pub extern "C" fn _Getdateorder() -> i32 {
    const NO_ORDER: i32 = 0;
    const DAY_MONTH_YEAR: i32 = 1;
    const MONTH_DAY_YEAR: i32 = 2;
    const YEAR_MONTH_DAY: i32 = 3;
    const LONG_DATE_ORDER: u32 = 0x22;
    let name = locale_name(LC_TIME);
    if name.is_null() {
        return MONTH_DAY_YEAR;
    }
    let mut text = [0u16; 2];
    // SAFETY: that is the size.
    unsafe { GetLocaleInfoEx(name, LONG_DATE_ORDER, text.as_mut_ptr(), 2) };
    match text[0] as u8 {
        b'0' => MONTH_DAY_YEAR,
        b'1' => DAY_MONTH_YEAR,
        b'2' => YEAR_MONTH_DAY,
        _ => NO_ORDER,
    }
}

//= _Getwctype
pub extern "C" fn _Getwctype(elem: u16, _ctypes: *const Ctypes) -> i16 {
    let mut mask = 0;
    // SAFETY: it is a single character.
    if unsafe { GetStringTypeW(1, &elem, 1, &mut mask) } == 0 {
        return 0;
    }
    mask
}

//= _Getwctypes
pub unsafe extern "C" fn _Getwctypes(
    first: *const u16,
    last: *const u16,
    to: *mut i16,
    _ctypes: *const Ctypes,
) -> *const u16 {
    unsafe { GetStringTypeW(1, first, last.offset_from(first) as i32, to) };
    last
}

// --- Bytes and `wchar_t` ---

//= _Mbrtowc
pub unsafe extern "C" fn _Mbrtowc(
    to: *mut u16,
    from: *const u8,
    count: usize,
    _state: *mut State,
    conversion: *const Conversion,
) -> i32 {
    const PRECOMPOSED: u32 = 1;
    const ONLY_VALID: u32 = 8;
    /// The character continues further than what there is.
    const PARTIAL: i32 = -2;
    unsafe {
        if count == 0 {
            return 0;
        }
        let conversion = &*conversion;
        let first = *from;
        if first == 0 || conversion.is_c != 0 {
            *to = first as u16;
            return (first != 0) as i32;
        }
        if conversion.max_bytes == 4 && conversion.page == UTF8 {
            return match decode(slice::from_raw_parts(from, count)) {
                Some(Some((elem, bytes))) => {
                    *to = elem;
                    bytes
                }
                Some(None) => PARTIAL,
                None => {
                    fail(EILSEQ);
                    -1
                }
            };
        }
        let is_lead = conversion.lead_bytes[first as usize / 8] >> (first % 8) & 1 != 0;
        let bytes = 1 + (conversion.max_bytes > 1 && is_lead) as i32;
        if bytes as usize > count {
            return PARTIAL;
        }
        let flags = PRECOMPOSED | ONLY_VALID;
        if MultiByteToWideChar(conversion.page, flags, from, bytes, to, 1) == 0 {
            fail(EILSEQ);
            return -1;
        }
        bytes
    }
}

/// The first character of a text in UTF-8 and how many bytes it takes. Nothing if it is wrong or
/// does not fit in a `wchar_t`, and nothing inside if it is not whole.
fn decode(text: &[u8]) -> Option<Option<(u16, i32)>> {
    let first = text[0] as u32;
    let (more, least, mut code) = match first {
        0..0x80 => return Some(Some((first as u16, 1))),
        0xC0..0xE0 => (1, 0x80, first & 0x1F),
        0xE0..0xF0 => (2, 0x800, first & 0xF),
        _ => return None,
    };
    for at in 1..=more {
        let Some(&byte) = text.get(at) else {
            return Some(None);
        };
        if byte & 0xC0 != 0x80 {
            return None;
        }
        code = code << 6 | (byte & 0x3F) as u32;
    }
    if code < least || (0xD800..0xE000).contains(&code) {
        return None;
    }
    Some(Some((code as u16, more as i32 + 1)))
}

//= _Wcrtomb | __Wcrtomb_lk
pub unsafe extern "C" fn _Wcrtomb(
    to: *mut u8,
    elem: u16,
    _state: *mut State,
    conversion: *const Conversion,
) -> i32 {
    unsafe {
        let own;
        let conversion = match conversion.as_ref() {
            Some(conversion) => conversion,
            None => {
                own = _Getcvt();
                &own
            }
        };
        if conversion.is_c != 0 && elem < 256 {
            *to = elem as u8;
            return 1;
        }
        let mut replaced = 0;
        // UTF-8 does not admit being told what was replaced.
        let used = if conversion.page == UTF8 {
            ptr::null_mut()
        } else {
            &raw mut replaced
        };
        let (page, size) = (conversion.page, conversion.max_bytes as i32);
        let bytes = if conversion.is_c != 0 {
            0
        } else {
            WideCharToMultiByte(page, 0, &elem, 1, to, size, ptr::null(), used)
        };
        if bytes == 0 || replaced != 0 || (page == UTF8 && (0xD800..0xE000).contains(&elem)) {
            fail(EILSEQ);
            return -1;
        }
        bytes
    }
}

// --- Compare and transform ---

const SORT_KEY: u32 = 0x400;
const LOWERCASE: u32 = 0x100;
const UPPERCASE: u32 = 0x200;
const STRING_SORT: u32 = 0x1000;
/// What the functions that compare return if they cannot.
const CANNOT_COMPARE: i32 = i32::MAX;

/// What there is before the first zero, without going past `count`. Negative ones are left.
unsafe fn limited<E: crate::kind::Elem>(text: *const E, count: i32) -> i32 {
    if count <= 0 {
        return count;
    }
    let text = unsafe { slice::from_raw_parts(text, count as usize) };
    let end = text.iter().position(|&elem| elem == E::default());
    end.map_or(count, |end| end as i32)
}

/// Like `limited`, but with the zero, if there is one.
unsafe fn limited_with_zero<E: crate::kind::Elem>(text: *const E, count: i32) -> i32 {
    let limit = unsafe { limited(text, count) };
    if limit < count { limit + 1 } else { limit }
}

unsafe fn widen(page: u32, text: *const u8, count: i32) -> Option<Vec<u16>> {
    const PRECOMPOSED: u32 = 1;
    const ONLY_VALID: u32 = 8;
    let strict = PRECOMPOSED | ONLY_VALID;
    let flags = if page == UTF8 { ONLY_VALID } else { strict };
    unsafe {
        let size = MultiByteToWideChar(page, flags, text, count, ptr::null_mut(), 0);
        if size == 0 {
            return None;
        }
        let mut wide = vec![0; size as usize];
        MultiByteToWideChar(page, flags, text, count, wide.as_mut_ptr(), size);
        Some(wide)
    }
}

//= __crtCompareStringEx
pub unsafe extern "C" fn __crtCompareStringEx(
    locale: *const u16,
    flags: u32,
    first: *const u16,
    first_count: i32,
    second: *const u16,
    second_count: i32,
) -> i32 {
    unsafe {
        CompareStringEx(
            locale,
            flags,
            first,
            first_count,
            second,
            second_count,
            0,
            0,
            0,
        )
    }
}

//= __crtCompareStringW
pub unsafe extern "C" fn __crtCompareStringW(
    locale: *const u16,
    flags: u32,
    first: *const u16,
    first_count: i32,
    second: *const u16,
    second_count: i32,
) -> i32 {
    unsafe {
        let first_count = limited(first, first_count);
        let second_count = limited(second, second_count);
        if first_count == 0 || second_count == 0 {
            return 2 + (first_count - second_count).signum();
        }
        __crtCompareStringEx(locale, flags, first, first_count, second, second_count)
    }
}

//= __crtCompareStringA
pub unsafe extern "C" fn __crtCompareStringA(
    locale: *const u16,
    flags: u32,
    first: *const u8,
    first_count: i32,
    second: *const u8,
    second_count: i32,
    page: u32,
) -> i32 {
    unsafe {
        let first_count = limited(first, first_count);
        let second_count = limited(second, second_count);
        if first_count < -1 || second_count < -1 {
            return 0;
        }
        if first_count == 0 || second_count == 0 {
            return 2 + (first_count - second_count).signum();
        }
        let first = widen(page, first, first_count);
        let second = widen(page, second, second_count);
        let (Some(first), Some(second)) = (first, second) else {
            return 0;
        };
        let counts = (first.len() as i32, second.len() as i32);
        __crtCompareStringEx(
            locale,
            flags,
            first.as_ptr(),
            counts.0,
            second.as_ptr(),
            counts.1,
        )
    }
}

//= __crtLCMapStringEx
pub unsafe extern "C" fn __crtLCMapStringEx(
    locale: *const u16,
    flags: u32,
    from: *const u16,
    from_count: i32,
    to: *mut u16,
    to_count: i32,
) -> i32 {
    unsafe { LCMapStringEx(locale, flags, from, from_count, to, to_count, 0, 0, 0) }
}

//= __crtLCMapStringW
pub unsafe extern "C" fn __crtLCMapStringW(
    locale: *const u16,
    flags: u32,
    from: *const u16,
    from_count: i32,
    to: *mut u16,
    to_count: i32,
) -> i32 {
    unsafe {
        let from_count = limited_with_zero(from, from_count);
        __crtLCMapStringEx(locale, flags, from, from_count, to, to_count)
    }
}

//= __crtLCMapStringA
pub unsafe extern "C" fn __crtLCMapStringA(
    locale: *const u16,
    flags: u32,
    from: *const u8,
    from_count: i32,
    to: *mut u8,
    to_count: i32,
    page: u32,
    _strict: i32,
) -> i32 {
    unsafe {
        let Some(from) = widen(page, from, limited_with_zero(from, from_count)) else {
            return 0;
        };
        let count = from.len() as i32;
        let from = from.as_ptr();
        let size = __crtLCMapStringEx(locale, flags, from, count, ptr::null_mut(), 0);
        if size == 0 {
            return 0;
        }
        if flags & SORT_KEY != 0 {
            // The key is made of bytes, not of characters.
            if to_count != 0 && size <= to_count {
                __crtLCMapStringEx(locale, flags, from, count, to.cast(), to_count);
            }
            return size;
        }
        let mut mapped = vec![0; size as usize];
        __crtLCMapStringEx(locale, flags, from, count, mapped.as_mut_ptr(), size);
        let to = if to_count == 0 { ptr::null_mut() } else { to };
        let used = ptr::null_mut();
        WideCharToMultiByte(
            page,
            0,
            mapped.as_ptr(),
            size,
            to,
            to_count,
            ptr::null(),
            used,
        )
    }
}

/// The locale and code page of what is given or, if nothing is, of the current one.
unsafe fn collation(given: *const Collation) -> Collation {
    unsafe {
        given.as_ref().copied().unwrap_or_else(|| Collation {
            page: ___lc_collate_cp_func(),
            locale: locale_name(LC_COLLATE),
        })
    }
}

fn from_system(result: i32) -> i32 {
    if result == 0 {
        fail(EINVAL);
        return CANNOT_COMPARE;
    }
    result - 2
}

fn order(result: core::cmp::Ordering) -> i32 {
    result as i32
}

//= _Strcoll
pub unsafe extern "C" fn _Strcoll(
    first: *const u8,
    first_end: *const u8,
    second: *const u8,
    second_end: *const u8,
    given: *const Collation,
) -> i32 {
    unsafe {
        let (one, two) = (between(first, first_end), between(second, second_end));
        let Collation { page, locale } = collation(given);
        if locale.is_null() {
            return order(one.cmp(two));
        }
        let (one_count, two_count) = (one.len() as i32, two.len() as i32);
        from_system(__crtCompareStringA(
            locale,
            STRING_SORT,
            first,
            one_count,
            second,
            two_count,
            page,
        ))
    }
}

//= _Wcscoll
pub unsafe extern "C" fn _Wcscoll(
    first: *const u16,
    first_end: *const u16,
    second: *const u16,
    second_end: *const u16,
    given: *const Collation,
) -> i32 {
    unsafe {
        let (one, two) = (between(first, first_end), between(second, second_end));
        let locale = collation(given).locale;
        if locale.is_null() {
            return order(one.cmp(two));
        }
        let (one_count, two_count) = (one.len() as i32, two.len() as i32);
        from_system(__crtCompareStringW(
            locale,
            STRING_SORT,
            first,
            one_count,
            second,
            two_count,
        ))
    }
}

//= _Strxfrm
pub unsafe extern "C" fn _Strxfrm(
    to: *mut u8,
    to_end: *mut u8,
    from: *const u8,
    from_end: *const u8,
    given: *const Collation,
) -> usize {
    unsafe {
        let room = to_end.offset_from(to) as usize;
        let text = between(from, from_end);
        let Collation { page, locale } = collation(given);
        if locale.is_null() && page == 0 {
            if text.len() <= room {
                ptr::copy_nonoverlapping(from, to, text.len());
            }
            return text.len();
        }
        let count = text.len() as i32;
        let map = |to, room| __crtLCMapStringA(locale, SORT_KEY, from, count, to, room, page, 1);
        let size = map(ptr::null_mut(), 0);
        if size == 0 {
            return usize::MAX;
        }
        if size as usize <= room {
            map(to, room as i32);
        }
        size as usize
    }
}

//= _Wcsxfrm
pub unsafe extern "C" fn _Wcsxfrm(
    to: *mut u16,
    to_end: *mut u16,
    from: *const u16,
    from_end: *const u16,
    given: *const Collation,
) -> usize {
    unsafe {
        let room = to_end.offset_from(to) as usize;
        let text = between(from, from_end);
        let locale = collation(given).locale;
        if locale.is_null() {
            if text.len() <= room {
                ptr::copy_nonoverlapping(from, to, text.len());
            }
            return text.len();
        }
        // The key is made of bytes, and each one goes in a character.
        let mut key = vec![0u8; room];
        let count = text.len() as i32;
        let map = |to, room| __crtLCMapStringW(locale, SORT_KEY, from, count, to, room);
        let mut size = 0;
        if room > 0 {
            size = map(key.as_mut_ptr().cast(), room as i32);
        }
        for at in 0..size as usize {
            to.add(at).write(key[at] as u16);
        }
        if size == 0 {
            size = map(ptr::null_mut(), 0);
        }
        if size == 0 { usize::MAX } else { size as usize }
    }
}

/// A character in the other case, in the locale of C.
fn ascii(elem: u32, flags: u32) -> u32 {
    match elem {
        0x41..=0x5A if flags == LOWERCASE => elem + 32,
        0x61..=0x7A if flags == UPPERCASE => elem - 32,
        _ => elem,
    }
}

/// A character of one or two bytes in the other case.
unsafe fn change_case(elem: i32, given: *const Ctypes, flags: u32, changes: u16) -> i32 {
    unsafe {
        let current = || Ctypes {
            page: ___lc_codepage_func(),
            table: __pctype_func(),
            owned: 0,
            locale: locale_name(LC_CTYPE),
        };
        let ctypes = given.as_ref().copied().unwrap_or_else(current);
        if ctypes.locale.is_null() {
            return ascii(elem as u32, flags) as i32;
        }
        let mask = |byte: u8| *ctypes.table.add(byte as usize);
        if (0..256).contains(&elem) && mask(elem as u8) & changes == 0 {
            return elem;
        }
        let lead = (elem >> 8) as u8;
        let (from, count) = if mask(lead) & mask::LEAD_BYTE != 0 {
            ([lead, elem as u8], 2)
        } else {
            ([elem as u8, 0], 1)
        };
        let mut to = [0u8; 3];
        let (from, to_start) = (from.as_ptr(), to.as_mut_ptr());
        match __crtLCMapStringA(
            ctypes.locale,
            flags,
            from,
            count,
            to_start,
            3,
            ctypes.page,
            1,
        ) {
            0 => elem,
            1 => to[0] as i32,
            _ => (to[0] as i32) << 8 | to[1] as i32,
        }
    }
}

//= _Tolower
pub unsafe extern "C" fn _Tolower(elem: i32, ctypes: *const Ctypes) -> i32 {
    unsafe { change_case(elem, ctypes, LOWERCASE, mask::UPPER) }
}

//= _Toupper
pub unsafe extern "C" fn _Toupper(elem: i32, ctypes: *const Ctypes) -> i32 {
    unsafe { change_case(elem, ctypes, UPPERCASE, mask::LOWER) }
}

unsafe fn change_wide_case(elem: u16, ctypes: *const Ctypes, flags: u32) -> u16 {
    unsafe {
        let locale = (*ctypes).locale;
        if elem == 0xFFFF {
            return elem;
        }
        if locale.is_null() && elem < 256 {
            return ascii(elem as u32, flags) as u16;
        }
        let mut changed = 0;
        if __crtLCMapStringW(locale, flags, &elem, 1, &mut changed, 1) == 0 {
            return elem;
        }
        changed
    }
}

//= _Towlower
pub unsafe extern "C" fn _Towlower(elem: u16, ctypes: *const Ctypes) -> u16 {
    unsafe { change_wide_case(elem, ctypes, LOWERCASE) }
}

//= _Towupper
pub unsafe extern "C" fn _Towupper(elem: u16, ctypes: *const Ctypes) -> u16 {
    unsafe { change_wide_case(elem, ctypes, UPPERCASE) }
}

// --- Numbers ---

/// Calls something and says separately which error it leaves, without touching the previous one.
unsafe fn quietly<T>(error: *mut i32, body: impl FnOnce() -> T) -> T {
    unsafe {
        let errno = _errno();
        let before = errno.replace(0);
        let value = body();
        let after = errno.replace(before);
        if let Some(error) = error.as_mut() {
            *error = after;
        }
        value
    }
}

macro_rules! reals {
    ($($name:ident $plain:ident: $elem:ty, $type:ty = $read:ident $power:ident;)*) => { $(
        pub unsafe extern "C" fn $name(
            text: *const $elem,
            end: *mut *const $elem,
            power: i32,
            error: *mut i32,
        ) -> $type {
            unsafe {
                let value = quietly(error, || $read(text, end));
                if power == 0 { value } else { value * $power(10.0, power as $type) }
            }
        }
        pub unsafe extern "C" fn $plain(
            text: *const $elem,
            end: *mut *const $elem,
            power: i32,
        ) -> $type {
            unsafe { $name(text, end, power, ptr::null_mut()) }
        }
    )* };
}

//= _Stodx => _Stodx | _Stoldx => _Stodx | _Stod => _Stod | _Stold => _Stod
//= _Stofx => _Stofx | _Stof => _Stof
//= _WStodx => _WStodx | _WStoldx => _WStodx | _WStod => _WStod | _WStold => _WStod
//= _WStofx => _WStofx | _WStof => _WStof
reals! {
    _Stodx _Stod: u8, f64 = strtod pow;
    _Stofx _Stof: u8, f32 = strtof powf;
    _WStodx _WStod: u16, f64 = wcstod pow;
    _WStofx _WStof: u16, f32 = wcstof powf;
}

/// Reads an integer without sign of up to `max`: the value, how many bytes it takes, and whether
/// it did not fit. Nothing if there is none.
unsafe fn read_integer(text: *const u8, base: i32, max: u64) -> Option<(u64, usize, bool)> {
    unsafe {
        let mut at = 0;
        while matches!(*text.add(at), b' ' | b'\t'..=b'\r') {
            at += 1;
        }
        let sign = *text.add(at);
        at += matches!(sign, b'+' | b'-') as usize;
        let has_prefix = *text.add(at) == b'0' && *text.add(at + 1) | 0x20 == b'x';
        let base = match base {
            0 if has_prefix => 16,
            0 if *text.add(at) == b'0' => 8,
            0 => 10,
            2..=36 => base as u64,
            _ => return None,
        };
        at += 2 * (has_prefix && base == 16) as usize;
        let start = at;
        let (mut value, mut fits) = (0u64, true);
        while let Some(digit) = (*text.add(at) as char).to_digit(base as u32) {
            let next = value
                .checked_mul(base)
                .and_then(|v| v.checked_add(digit as u64));
            match next.filter(|&next| next <= max) {
                Some(next) if fits => value = next,
                _ => fits = false,
            }
            at += 1;
        }
        if at == start {
            return None;
        }
        let value = match (fits, sign) {
            (false, _) => max,
            (true, b'-') => value.wrapping_neg() & max,
            _ => value,
        };
        Some((value, at, !fits))
    }
}

unsafe fn finish(text: *const u8, end: *mut *const u8, bytes: usize, error: *mut i32, bad: bool) {
    unsafe {
        if let Some(end) = end.as_mut() {
            *end = text.add(bytes);
        }
        if bad {
            fail(ERANGE);
        }
        if let Some(error) = error.as_mut() {
            *error = bad as i32;
        }
    }
}

unsafe fn unsigned(
    text: *const u8,
    end: *mut *const u8,
    base: i32,
    error: *mut i32,
    max: u64,
) -> u64 {
    unsafe {
        let (value, bytes, bad) = read_integer(text, base, max).unwrap_or((0, 0, false));
        finish(text, end, bytes, error, bad);
        value
    }
}

/// With sign, whose largest value is half of `max`.
unsafe fn signed(
    text: *const u8,
    end: *mut *const u8,
    base: i32,
    error: *mut i32,
    max: u64,
) -> i64 {
    unsafe {
        let spaces = (0..).find(|&at| !matches!(*text.add(at), b' ' | b'\t'..=b'\r'));
        let first = text.add(spaces.unwrap_or(0));
        let is_negative = *first == b'-';
        let digits = matches!(*first, b'+' | b'-') as usize;
        let read = read_integer(first.add(digits), base, max);
        let (value, bytes, bad) = read.unwrap_or((0, 0, false));
        let limit = max / 2 + is_negative as u64;
        let bad = bad || value > limit;
        let value = if bad { limit } else { value };
        let bytes = if bytes == 0 {
            0
        } else {
            first.offset_from(text) as usize + digits + bytes
        };
        finish(text, end, bytes, error, bad);
        if is_negative {
            (value as i64).wrapping_neg()
        } else {
            value as i64
        }
    }
}

//= _Stoulx
pub unsafe extern "C" fn _Stoulx(
    text: *const u8,
    end: *mut *const u8,
    base: i32,
    error: *mut i32,
) -> u32 {
    unsafe { unsigned(text, end, base, error, u32::MAX as u64) as u32 }
}

//= _Stoul
pub unsafe extern "C" fn _Stoul(text: *const u8, end: *mut *const u8, base: i32) -> u32 {
    unsafe { _Stoulx(text, end, base, ptr::null_mut()) }
}

//= _Stoullx
pub unsafe extern "C" fn _Stoullx(
    text: *const u8,
    end: *mut *const u8,
    base: i32,
    error: *mut i32,
) -> u64 {
    unsafe { unsigned(text, end, base, error, u64::MAX) }
}

//= _Stoull
pub unsafe extern "C" fn _Stoull(text: *const u8, end: *mut *const u8, base: i32) -> u64 {
    unsafe { _Stoullx(text, end, base, ptr::null_mut()) }
}

//= _Stolx
pub unsafe extern "C" fn _Stolx(
    text: *const u8,
    end: *mut *const u8,
    base: i32,
    error: *mut i32,
) -> i32 {
    unsafe { signed(text, end, base, error, u32::MAX as u64) as i32 }
}

//= _Stollx
pub unsafe extern "C" fn _Stollx(
    text: *const u8,
    end: *mut *const u8,
    base: i32,
    error: *mut i32,
) -> i64 {
    unsafe { signed(text, end, base, error, u64::MAX) }
}

//= _Stoll
pub unsafe extern "C" fn _Stoll(text: *const u8, end: *mut *const u8, base: i32) -> i64 {
    unsafe { _Stollx(text, end, base, ptr::null_mut()) }
}
