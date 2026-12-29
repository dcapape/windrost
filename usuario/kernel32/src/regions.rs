//! Numbers and money, which languages there are, and the single-byte versions of the language
//! functions.

use crate::dates::{GetDateFormatW, GetTimeFormatW};
use crate::locale::{self, Language, Locale};
use crate::national::{CompareStringW, GetStringTypeW, IGNORE_CASE, compare, deliver, narrow};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::time::SystemTime;
use crate::{Bool, TRUE, error, fail};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const SPANISH: u16 = 0x0C0A;

// --- Idiomas ---

/// The existing language that most resembles the requested one. If there is none, the neutral one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ResolveLocaleName(
    name: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    let asked = String::from_utf16_lossy(unsafe { wide(name) });
    let language = match name.is_null() {
        true => Some(locale::user_language()),
        false => Language::closest(&asked),
    };
    let found = language.map_or("", Language::name);
    let text: Vec<u16> = found.encode_utf16().chain([0]).collect();
    unsafe { deliver(&text, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidLocaleName(name: *const u16) -> Bool {
    unsafe { Locale::by_name(name).is_some() as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemDefaultLocaleName(target: *mut u16, size: i32) -> i32 {
    let name = Language::SYSTEM.name().encode_utf16().chain([0]);
    unsafe { deliver(&name.collect::<Vec<u16>>(), target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesEx(
    callback: extern "system" fn(*mut u16, u32, u64) -> Bool,
    _kinds: u32,
    context: u64,
    _reserved: u64,
) -> Bool {
    /// Of those that Windows comes with, and with a country.
    const WINDOWS_SPECIFIC: u32 = 0x21;
    for language in Language::all() {
        let mut name: Vec<u16> = language.name().encode_utf16().chain([0]).collect();
        if callback(name.as_mut_ptr(), WINDOWS_SPECIFIC, context) == 0 {
            break;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesW(
    callback: extern "system" fn(*mut u16) -> Bool,
    _kinds: u32,
) -> Bool {
    for language in Language::all() {
        let number = alloc::format!("{:08X}\0", language.number());
        let mut number: Vec<u16> = number.encode_utf16().collect();
        if callback(number.as_mut_ptr()) == 0 {
            break;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesA(
    callback: extern "system" fn(*mut u8) -> Bool,
    _kinds: u32,
) -> Bool {
    for language in Language::all() {
        let mut number = alloc::format!("{:08X}\0", language.number()).into_bytes();
        if callback(number.as_mut_ptr()) == 0 {
            break;
        }
    }
    TRUE
}

/// For the ones that can be installed or for the existing ones, always the same one.
#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemCodePagesW(
    callback: extern "system" fn(*mut u16) -> Bool,
    _kinds: u32,
) -> Bool {
    let mut page: Vec<u16> = "65001\0".encode_utf16().collect();
    callback(page.as_mut_ptr());
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemCodePagesA(
    callback: extern "system" fn(*mut u8) -> Bool,
    _kinds: u32,
) -> Bool {
    let mut page = *b"65001\0";
    callback(page.as_mut_ptr());
    TRUE
}

/// The neutral one, the user's one, the system's one and those without a country become the one
/// they stand for.
#[unsafe(no_mangle)]
pub extern "system" fn ConvertDefaultLocale(locale: u32) -> u32 {
    match locale {
        0 | 0x400 => locale::user_language().number(),
        0x800 => Language::SYSTEM.number(),
        ..0x400 => Language::by_number(locale).map_or(locale, Language::number),
        _ => locale,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultUILanguage() -> u16 {
    SPANISH
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadUILanguage() -> u16 {
    SPANISH
}

/// The texts of the system are only in one language: it is still that one, and it says so.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadUILanguage(_language: u16) -> u16 {
    SPANISH
}

/// It accepts it, like Windows with a language that is not there: the formats stay the same.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadLocale(_locale: u32) -> Bool {
    TRUE
}

macro_rules! choose_languages {
    ($($name:ident)*) => { $(
        /// Counts those in the list, which is what Windows answers.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            _flags: u32,
            languages: *const u16,
            count: *mut u32,
        ) -> Bool {
            let (mut at, mut found) = (languages, 0);
            unsafe {
                while !at.is_null() && *at != 0 {
                    found += 1;
                    at = at.add(wide(at).len() + 1);
                }
                if !count.is_null() {
                    *count = found;
                }
            }
            TRUE
        }
    )* };
}

choose_languages! { SetThreadPreferredUILanguages SetProcessPreferredUILanguages }

/// `CPINFOEXW`.
#[repr(C)]
pub struct NamedCodePage {
    maximum_size: u32,
    default: [u8; 2],
    lead: [u8; 12],
    wide_default: u16,
    page: u32,
    name: [u16; 260],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCPInfoExW(
    page: u32,
    _flags: u32,
    target: *mut NamedCodePage,
) -> Bool {
    const UTF8: u32 = 65001;
    if !matches!(page, 0..=3 | UTF8) || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let mut name = [0; 260];
    for (target, unit) in name.iter_mut().zip("65001 (UTF-8)".encode_utf16()) {
        *target = unit;
    }
    unsafe {
        *target = NamedCodePage {
            maximum_size: 4,
            default: [b'?', 0],
            lead: [0; 12],
            wide_default: 0xFFFD,
            page: UTF8,
            name,
        };
    }
    TRUE
}

// --- Numbers ---

/// `NUMBERFMTW`.
#[repr(C)]
pub struct NumberFormat {
    decimals: u32,
    leading_zero: u32,
    grouping: u32,
    decimal: *const u16,
    thousands: *const u16,
    negative: u32,
}

/// `CURRENCYFMTW`.
#[repr(C)]
pub struct CurrencyFormat {
    decimals: u32,
    leading_zero: u32,
    grouping: u32,
    decimal: *const u16,
    thousands: *const u16,
    negative: u32,
    positive: u32,
    symbol: *const u16,
}

struct Style {
    decimals: usize,
    leading_zero: bool,
    grouping: u32,
    decimal: String,
    thousands: String,
}

/// Rounds and separates the thousands. Also says whether it is negative. `None` if it is not a
/// number.
fn write_number(text: &str, style: &Style) -> Option<(bool, String)> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let are_digits = |text: &str| text.bytes().all(|c| c.is_ascii_digit());
    if digits.is_empty() || !are_digits(whole) || !are_digits(fraction) {
        return None;
    }
    let kept = fraction.bytes().chain(core::iter::repeat(b'0'));
    let mut all: Vec<u8> = whole.bytes().chain(kept.take(style.decimals)).collect();
    if fraction
        .as_bytes()
        .get(style.decimals)
        .is_some_and(|&next| next >= b'5')
    {
        // One is added at the end and carried along.
        let nines = all.iter().rev().take_while(|&&digit| digit == b'9').count();
        let end = all.len();
        all[end - nines..].fill(b'0');
        match (end - nines).checked_sub(1) {
            Some(at) => all[at] += 1,
            None => all.insert(0, b'1'),
        }
    }
    let point = all.len() - style.decimals;
    let whole = &all[..point];
    let zeros = whole.iter().take_while(|&&digit| digit == b'0').count();
    let mut whole = &whole[zeros..];
    if whole.is_empty() && style.leading_zero {
        whole = b"0";
    }
    // "3" separates all groups by threes; "32", one of three and the rest of two.
    let mut sizes: Vec<usize> = style
        .grouping
        .to_string()
        .bytes()
        .map(|digit| (digit - b'0') as usize)
        .collect();
    // With a zero at the end, the groups that are not named are not separated.
    let repeats = style.grouping > 0 && sizes.last() != Some(&0);
    sizes.retain(|&size| size > 0);
    let mut breaks = Vec::new();
    let mut left = whole.len();
    let last = sizes.last().copied().filter(|_| repeats);
    for size in sizes.into_iter().chain(last.into_iter().cycle()) {
        if left <= size {
            break;
        }
        left -= size;
        breaks.push(left);
    }
    let mut result = String::new();
    for (index, &digit) in whole.iter().enumerate() {
        if breaks.contains(&index) {
            result.push_str(&style.thousands);
        }
        result.push(digit as char);
    }
    if style.decimals > 0 {
        result.push_str(&style.decimal);
        result.extend(all[point..].iter().map(|&digit| digit as char));
    }
    // A zero has no sign, even if it comes from rounding.
    Some((negative && all.iter().any(|&digit| digit != b'0'), result))
}

unsafe fn text(text: *const u16) -> String {
    String::from_utf16_lossy(unsafe { wide(text) })
}

unsafe fn give(text: Option<String>, target: *mut u16, size: i32) -> i32 {
    match text {
        Some(text) => {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            unsafe { deliver(&text, target, size) }
        }
        None => fail(error::INVALID_PARAMETER),
    }
}

/// The one of a language. `kinds` are the data with the decimals, the groups and the symbols of
/// the decimals and the thousands.
fn usual(locale: Locale, flags: u32, kinds: [u32; 4]) -> Style {
    let text = |kind| {
        locale
            .text(kind | flags & locale::NO_CHANGES)
            .unwrap_or_default()
    };
    let [decimals, groups, decimal, thousands] = kinds.map(text);
    Style {
        decimals: decimals.parse().unwrap_or(2),
        leading_zero: text(0x12) != "0",
        grouping: grouping(&groups),
        decimal,
        thousands,
    }
}

/// From "3;0" to 3 and from "3;2;0" to 32. Without the last zero the group is not repeated, which
/// here is said with a zero at the end.
fn grouping(text: &str) -> u32 {
    let (text, repeats) = match text.strip_suffix(";0") {
        Some(text) => (text, true),
        None => (text, false),
    };
    let digits = text.bytes().filter(u8::is_ascii_digit).take(8);
    let number = digits.fold(0, |all, digit| all * 10 + u32::from(digit - b'0'));
    if repeats { number } else { number * 10 }
}

unsafe fn format_number(
    locale: Option<Locale>,
    flags: u32,
    value: *const u16,
    format: *const NumberFormat,
) -> Option<String> {
    let locale = locale?;
    const FURTHEST: u32 = 9;
    let (style, order) = match unsafe { format.as_ref() } {
        None => {
            let style = usual(locale, flags, [0x11, 0x10, 0x0E, 0x0F]);
            (style, locale.number(0x1010 | flags & locale::NO_CHANGES))
        }
        Some(format) if format.decimals > FURTHEST || format.negative > 4 => return None,
        Some(format) => {
            let (decimal, thousands) = unsafe { (text(format.decimal), text(format.thousands)) };
            let style = Style {
                decimals: format.decimals as usize,
                leading_zero: format.leading_zero != 0,
                grouping: format.grouping,
                decimal,
                thousands,
            };
            (style, format.negative)
        }
    };
    let (negative, number) = write_number(&unsafe { text(value) }, &style)?;
    let picture = match order {
        _ if !negative => "n",
        0 => "(n)",
        1 => "-n",
        2 => "- n",
        3 => "n-",
        _ => "n -",
    };
    Some(put(picture, &number, "", &negative_sign(locale, flags)))
}

unsafe fn format_currency(
    locale: Option<Locale>,
    flags: u32,
    value: *const u16,
    format: *const CurrencyFormat,
) -> Option<String> {
    let locale = locale?;
    const FURTHEST: u32 = 9;
    const POSITIVE: [&str; 4] = ["$n", "n$", "$ n", "n $"];
    const NEGATIVE: [&str; 16] = [
        "($n)", "-$n", "$-n", "$n-", "(n$)", "-n$", "n-$", "n$-", "-n $", "-$ n", "n $-", "$ n-",
        "$ -n", "n- $", "($ n)", "(n $)",
    ];
    let (style, orders, symbol) = match unsafe { format.as_ref() } {
        None => {
            let flags = flags & locale::NO_CHANGES;
            let style = usual(locale, flags, [0x19, 0x18, 0x16, 0x17]);
            let orders = [0x1B, 0x1C].map(|kind| locale.number(kind | flags) as usize);
            let symbol = locale.text(0x14 | flags).unwrap_or_default();
            (style, orders, symbol)
        }
        Some(format) if format.decimals > FURTHEST => return None,
        Some(format) => {
            let (decimal, thousands, symbol) = unsafe {
                (
                    text(format.decimal),
                    text(format.thousands),
                    text(format.symbol),
                )
            };
            let style = Style {
                decimals: format.decimals as usize,
                leading_zero: format.leading_zero != 0,
                grouping: format.grouping,
                decimal,
                thousands,
            };
            (
                style,
                [format.positive as usize, format.negative as usize],
                symbol,
            )
        }
    };
    let (negative, number) = write_number(&unsafe { text(value) }, &style)?;
    let picture = match negative {
        true => NEGATIVE.get(orders[1])?,
        false => POSITIVE.get(orders[0])?,
    };
    Some(put(
        picture,
        &number,
        &symbol,
        &negative_sign(locale, flags),
    ))
}

fn negative_sign(locale: Locale, flags: u32) -> String {
    let sign = locale.text(locale::NEGATIVE_SIGN | flags & locale::NO_CHANGES);
    sign.unwrap_or_default()
}

/// Writes a number as its picture says, such as `-n $`.
fn put(picture: &str, number: &str, symbol: &str, sign: &str) -> String {
    let mut result = String::new();
    for c in picture.chars() {
        match c {
            'n' => result.push_str(number),
            '$' => result.push_str(symbol),
            '-' => result.push_str(sign),
            other => result.push(other),
        }
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatEx(
    locale: *const u16,
    flags: u32,
    value: *const u16,
    format: *const NumberFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe {
        give(
            format_number(Locale::by_name(locale), flags, value, format),
            target,
            size,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatW(
    locale: u32,
    flags: u32,
    value: *const u16,
    format: *const NumberFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe {
        give(
            format_number(
                Some(Locale::by_number_or_english(locale)),
                flags,
                value,
                format,
            ),
            target,
            size,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatEx(
    locale: *const u16,
    flags: u32,
    value: *const u16,
    format: *const CurrencyFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe {
        give(
            format_currency(Locale::by_name(locale), flags, value, format),
            target,
            size,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatW(
    locale: u32,
    flags: u32,
    value: *const u16,
    format: *const CurrencyFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe {
        give(
            format_currency(
                Some(Locale::by_number_or_english(locale)),
                flags,
                value,
                format,
            ),
            target,
            size,
        )
    }
}

// --- With single-byte texts ---

unsafe fn units(text: *const u8, length: i32) -> Vec<u16> {
    let mut units = unsafe { narrow(text, length) };
    if length < 0 {
        units.pop();
    }
    units
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringA(
    locale: u32,
    flags: u32,
    a: *const u8,
    a_length: i32,
    b: *const u8,
    b_length: i32,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        let (a, b) = (units(a, a_length), units(b, b_length));
        let (a_length, b_length) = (a.len() as i32, b.len() as i32);
        CompareStringW(locale, flags, a.as_ptr(), a_length, b.as_ptr(), b_length)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpA(a: *const u8, b: *const u8) -> i32 {
    unsafe {
        let (a, b) = (to_wide(a), to_wide(b));
        compare(pointer(&a), pointer(&b), 0)
    }
}

/// Looks for a text inside another. Gives where it is and, in `found`, how long it is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNLSStringEx(
    _locale: *const u16,
    flags: u32,
    source: *const u16,
    source_length: i32,
    value: *const u16,
    value_length: i32,
    found: *mut i32,
    _version: u64,
    _reserved: u64,
    _parameter: u64,
) -> i32 {
    const STARTS_WITH: u32 = 0x10_0000;
    const ENDS_WITH: u32 = 0x20_0000;
    const FROM_END: u32 = 0x80_0000;
    /// Those that ignore case.
    const LOOSE: u32 = IGNORE_CASE | 0x10 | 0x1000_0000;
    const NOTHING: i32 = -1;
    if source.is_null() || value.is_null() {
        fail(error::INVALID_PARAMETER);
        return NOTHING;
    }
    let (source, value) = unsafe {
        (
            crate::national::text(source, source_length),
            crate::national::text(value, value_length),
        )
    };
    let key = |&unit: &u16| match flags & LOOSE {
        0 => unit,
        _ => crate::national::upper(unit),
    };
    let is_here = |&at: &usize| {
        let part = source[at..at + value.len()].iter();
        part.map(key).eq(value.iter().map(key))
    };
    let place = source
        .len()
        .checked_sub(value.len())
        .and_then(|last| match flags {
            _ if flags & STARTS_WITH != 0 => Some(0).filter(is_here),
            _ if flags & ENDS_WITH != 0 => Some(last).filter(is_here),
            _ if flags & FROM_END != 0 => (0..=last).rev().find(is_here),
            _ => (0..=last).find(is_here),
        });
    crate::SetLastError(0);
    match place {
        Some(at) => {
            if !found.is_null() {
                unsafe { *found = value.len() as i32 };
            }
            at as i32
        }
        None => NOTHING,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeA(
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

/// The one to call to get the date or the time.
type Writer =
    unsafe extern "system" fn(u32, u32, *const SystemTime, *const u16, *mut u16, i32) -> i32;

unsafe fn written(
    write: Writer,
    locale: u32,
    flags: u32,
    time: *const SystemTime,
    format: *const u8,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe {
        let format = to_wide(format);
        let needed = write(
            locale,
            flags,
            time,
            pointer(&format),
            core::ptr::null_mut(),
            0,
        );
        if needed == 0 {
            return 0;
        }
        let mut text = alloc::vec![0; needed as usize];
        write(
            locale,
            flags,
            time,
            pointer(&format),
            text.as_mut_ptr(),
            needed,
        );
        deliver(String::from_utf16_lossy(&text).as_bytes(), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatA(
    locale: u32,
    flags: u32,
    time: *const SystemTime,
    format: *const u8,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe { written(GetDateFormatW, locale, flags, time, format, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatA(
    locale: u32,
    flags: u32,
    time: *const SystemTime,
    format: *const u8,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe { written(GetTimeFormatW, locale, flags, time, format, target, size) }
}

/// Copies the text and its null. It is not checked whether it fits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpyA(target: *mut u8, source: *const u8) -> *mut u8 {
    if target.is_null() || source.is_null() {
        return core::ptr::null_mut();
    }
    // Pueden solaparse.
    unsafe { target.copy_from(source, crate::text::lstrlenA(source) as usize + 1) };
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcatA(target: *mut u8, source: *const u8) -> *mut u8 {
    if target.is_null() || source.is_null() {
        return core::ptr::null_mut();
    }
    unsafe { lstrcpyA(target.add(crate::text::lstrlenA(target) as usize), source) };
    target
}

/// Data of a calendar: only the Gregorian one is here, and of it, what is usually requested. Almost
/// all of it is also data of the language.
pub fn calendar_text(locale: Locale, kind: u32) -> Option<String> {
    Some(match kind & 0xFFFF {
        1 => "1".into(),
        2 => locale.language.data(locale::CALENDAR_NAME)?.into(),
        4 => locale.language.data(locale::ERA)?.into(),
        48 => "2029".into(),
        number => {
            let data = match number {
                5 => locale::SHORT_DATE,
                6 => locale::LONG_DATE,
                7..=13 => 0x2A + number - 7,
                14..=20 => 0x31 + number - 14,
                21..=32 => 0x38 + number - 21,
                34..=45 => 0x44 + number - 34,
                47 => locale::YEAR_MONTH,
                _ => return None,
            };
            return locale.text(data | kind & (locale::NO_CHANGES | locale::GENITIVE));
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCalendarInfoEx(
    locale: *const u16,
    _calendar: u32,
    _reserved: u64,
    kind: u32,
    target: *mut u16,
    size: i32,
    value: *mut u32,
) -> i32 {
    let Some(locale) = (unsafe { Locale::by_name(locale) }) else {
        return fail(error::INVALID_PARAMETER);
    };
    unsafe { calendar_info(locale, kind, target, size, value) }
}

unsafe fn calendar_info(
    locale: Locale,
    kind: u32,
    target: *mut u16,
    size: i32,
    value: *mut u32,
) -> i32 {
    const AS_NUMBER: u32 = 0x2000_0000;
    let Some(text) = calendar_text(locale, kind) else {
        return fail(error::INVALID_FLAGS);
    };
    if kind & AS_NUMBER != 0 {
        let Ok(number) = text.parse() else {
            return fail(error::INVALID_FLAGS);
        };
        unsafe { *value = number };
        return 2;
    }
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe { deliver(&text, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCalendarInfoW(
    locale: u32,
    _calendar: u32,
    kind: u32,
    target: *mut u16,
    size: i32,
    value: *mut u32,
) -> i32 {
    let locale = Locale::by_number_or_english(locale);
    unsafe { calendar_info(locale, kind, target, size, value) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumCalendarInfoA(
    callback: extern "system" fn(*mut u8) -> Bool,
    locale: u32,
    _calendar: u32,
    kind: u32,
) -> Bool {
    let Some(text) = calendar_text(Locale::by_number_or_english(locale), kind) else {
        return fail(error::INVALID_FLAGS);
    };
    let mut text: Vec<u8> = text.bytes().chain([0]).collect();
    callback(text.as_mut_ptr());
    TRUE
}

/// Copies a narrow text with the convention of almost the whole API.
pub unsafe fn give_narrow(text: Option<String>, target: *mut u8, size: u32) -> u32 {
    text.map_or(0, |text| unsafe {
        copy_text(text.as_bytes(), target, size)
    })
}
