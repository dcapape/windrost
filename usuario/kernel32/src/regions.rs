//! Countries, numbers and money, and the single-byte versions of the language functions. The
//! formats are those of the United States; the country of the user, Spain, like their language.

use crate::dates::{GetDateFormatW, GetTimeFormatW};
use crate::national::{
    CompareStringW, GetStringTypeW, GetUserDefaultLocaleName, IGNORE_CASE, compare, deliver,
    known_locale, narrow,
};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::time::SystemTime;
use crate::{Bool, TRUE, error, fail};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const NAME: &str = "en-US";
const NUMBER: &str = "00000409";
const ENGLISH: u16 = 0x409;
const SPANISH: u16 = 0x0C0A;

// --- Countries ---

struct Nation {
    id: i32,
    /// What can be asked about it, starting from the latitude.
    data: [&'static str; 17],
}

const NATIONS: [Nation; 2] = [
    Nation {
        id: 217,
        data: [
            "40.4",
            "-3.683",
            "ES",
            "ESP",
            "",
            "",
            "Spain",
            "Kingdom of Spain",
            "",
            "",
            "724",
            "39070",
            "34",
            "EUR",
            "€",
            "ES",
            "217",
        ],
    },
    Nation {
        id: 244,
        data: [
            "39.45",
            "-98.908",
            "US",
            "USA",
            "en-US",
            "0409",
            "United States",
            "United States of America",
            "",
            "",
            "840",
            "39070",
            "1",
            "USD",
            "$",
            "US",
            "244",
        ],
    },
];

/// With the classes for which the country has to be told; the machine does not know what region it
/// is in.
#[unsafe(no_mangle)]
pub extern "system" fn GetUserGeoID(class: u32) -> i32 {
    const NATION: u32 = 16;
    const UNKNOWN: i32 = -1;
    match class {
        NATION => NATIONS[0].id,
        _ => UNKNOWN,
    }
}

/// The two-letter names.
pub fn names() -> impl Iterator<Item = &'static str> {
    NATIONS.iter().map(|nation| nation.data[2])
}

#[unsafe(no_mangle)]
pub extern "system" fn SetUserGeoID(_nation: i32) -> Bool {
    fail(error::ACCESS_DENIED)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserDefaultGeoName(target: *mut u16, size: i32) -> i32 {
    let name: Vec<u16> = "ES\0".encode_utf16().collect();
    unsafe { deliver(&name, target, size) }
}

fn nation_text(nation: impl Fn(&Nation) -> bool, kind: u32) -> Option<&'static str> {
    const FIRST: u32 = 2;
    let found = NATIONS.iter().find(|&known| nation(known))?;
    let text = found.data.get(kind.checked_sub(FIRST)? as usize)?;
    (!text.is_empty()).then_some(*text)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoW(
    nation: i32,
    kind: u32,
    target: *mut u16,
    size: i32,
    _language: u16,
) -> i32 {
    match nation_text(|known| known.id == nation, kind) {
        Some(text) => {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            unsafe { deliver(&text, target, size) }
        }
        None => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoA(
    nation: i32,
    kind: u32,
    target: *mut u8,
    size: i32,
    _language: u16,
) -> i32 {
    match nation_text(|known| known.id == nation, kind) {
        Some(text) => unsafe { deliver(&[text.as_bytes(), &[0]].concat(), target, size) },
        None => fail(error::INVALID_PARAMETER),
    }
}

/// With the country given by its two-letter name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoEx(
    nation: *const u16,
    kind: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    const SHORT_NAME: usize = 2;
    let name = String::from_utf16_lossy(unsafe { wide(nation) });
    let is_it = |known: &Nation| known.data[SHORT_NAME].eq_ignore_ascii_case(&name);
    match nation_text(is_it, kind) {
        Some(text) => {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            unsafe { deliver(&text, target, size) }
        }
        None => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemGeoID(
    class: u32,
    _parent: i32,
    callback: extern "system" fn(i32) -> Bool,
) -> Bool {
    const NATION: u32 = 16;
    if class != NATION {
        return fail(error::INVALID_FLAGS);
    }
    for nation in &NATIONS {
        if callback(nation.id) == 0 {
            break;
        }
    }
    TRUE
}

// --- Idiomas ---

/// The existing language that most resembles the requested one. If there is none, the neutral one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ResolveLocaleName(
    name: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    let asked = String::from_utf16_lossy(unsafe { wide(name) });
    let language = asked.split('-').next().unwrap_or_default();
    let known = name.is_null() || language.eq_ignore_ascii_case("en");
    let found = if known { NAME } else { "" };
    let text: Vec<u16> = found.encode_utf16().chain([0]).collect();
    unsafe { deliver(&text, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidLocaleName(name: *const u16) -> Bool {
    unsafe { known_locale(name) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemDefaultLocaleName(target: *mut u16, size: i32) -> i32 {
    unsafe { GetUserDefaultLocaleName(target, size) }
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
    let mut name: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
    callback(name.as_mut_ptr(), WINDOWS_SPECIFIC, context);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesW(
    callback: extern "system" fn(*mut u16) -> Bool,
    _kinds: u32,
) -> Bool {
    let mut number: Vec<u16> = NUMBER.encode_utf16().chain([0]).collect();
    callback(number.as_mut_ptr());
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLocalesA(
    callback: extern "system" fn(*mut u8) -> Bool,
    _kinds: u32,
) -> Bool {
    let mut number: Vec<u8> = NUMBER.bytes().chain([0]).collect();
    callback(number.as_mut_ptr());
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

/// The neutral one, the user's one and the system's one become the existing one.
#[unsafe(no_mangle)]
pub extern "system" fn ConvertDefaultLocale(locale: u32) -> u32 {
    match locale {
        0 | 0x400 | 0x800 | 0x9 => ENGLISH as u32,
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

fn usual() -> Style {
    Style {
        decimals: 2,
        leading_zero: true,
        grouping: 3,
        decimal: ".".into(),
        thousands: ",".into(),
    }
}

unsafe fn format_number(value: *const u16, format: *const NumberFormat) -> Option<String> {
    const FURTHEST: u32 = 9;
    let (style, order) = match unsafe { format.as_ref() } {
        None => (usual(), 1),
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
    Some(picture.replace('n', &number))
}

unsafe fn format_currency(value: *const u16, format: *const CurrencyFormat) -> Option<String> {
    const FURTHEST: u32 = 9;
    const POSITIVE: [&str; 4] = ["$n", "n$", "$ n", "n $"];
    const NEGATIVE: [&str; 16] = [
        "($n)", "-$n", "$-n", "$n-", "(n$)", "-n$", "n-$", "n$-", "-n $", "-$ n", "n $-", "$ n-",
        "$ -n", "n- $", "($ n)", "(n $)",
    ];
    let (style, orders, symbol) = match unsafe { format.as_ref() } {
        None => (usual(), [0, 0], "$".into()),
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
    let mut result = String::new();
    for c in picture.chars() {
        match c {
            'n' => result.push_str(&number),
            '$' => result.push_str(&symbol),
            other => result.push(other),
        }
    }
    Some(result)
}

/// The options only serve to ignore the changes of the user, of which there are none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatEx(
    _locale: *const u16,
    _flags: u32,
    value: *const u16,
    format: *const NumberFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { give(format_number(value, format), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatW(
    _locale: u32,
    _flags: u32,
    value: *const u16,
    format: *const NumberFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { give(format_number(value, format), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatEx(
    _locale: *const u16,
    _flags: u32,
    value: *const u16,
    format: *const CurrencyFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { give(format_currency(value, format), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatW(
    _locale: u32,
    _flags: u32,
    value: *const u16,
    format: *const CurrencyFormat,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { give(format_currency(value, format), target, size) }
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
    flags: u32,
    time: *const SystemTime,
    format: *const u8,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe {
        let format = to_wide(format);
        let needed = write(0, flags, time, pointer(&format), core::ptr::null_mut(), 0);
        if needed == 0 {
            return 0;
        }
        let mut text = alloc::vec![0; needed as usize];
        write(0, flags, time, pointer(&format), text.as_mut_ptr(), needed);
        deliver(String::from_utf16_lossy(&text).as_bytes(), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatA(
    _locale: u32,
    flags: u32,
    time: *const SystemTime,
    format: *const u8,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe { written(GetDateFormatW, flags, time, format, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatA(
    _locale: u32,
    flags: u32,
    time: *const SystemTime,
    format: *const u8,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe { written(GetTimeFormatW, flags, time, format, target, size) }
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

/// Data of a calendar: only the Gregorian one is here, and of it, what is usually requested.
pub fn calendar_text(kind: u32) -> Option<&'static str> {
    use crate::dates::{DAYS, MONTHS};
    // Here the week starts on Monday.
    let day = |at: u32| DAYS[(at as usize + 1) % DAYS.len()];
    Some(match kind & 0xFFFF {
        1 => "1",
        2 => "Gregorian Calendar",
        5 => "M/d/yyyy",
        6 => "dddd, MMMM d, yyyy",
        kind @ 7..=13 => day(kind - 7),
        kind @ 14..=20 => &day(kind - 14)[..3],
        kind @ 21..=32 => MONTHS[kind as usize - 21],
        kind @ 34..=45 => &MONTHS[kind as usize - 34][..3],
        47 => "MMMM yyyy",
        48 => "2029",
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCalendarInfoEx(
    _locale: *const u16,
    _calendar: u32,
    _reserved: u64,
    kind: u32,
    target: *mut u16,
    size: i32,
    value: *mut u32,
) -> i32 {
    const AS_NUMBER: u32 = 0x2000_0000;
    let Some(text) = calendar_text(kind) else {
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
    _locale: u32,
    calendar: u32,
    kind: u32,
    target: *mut u16,
    size: i32,
    value: *mut u32,
) -> i32 {
    unsafe { GetCalendarInfoEx(core::ptr::null(), calendar, 0, kind, target, size, value) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumCalendarInfoA(
    callback: extern "system" fn(*mut u8) -> Bool,
    _locale: u32,
    _calendar: u32,
    kind: u32,
) -> Bool {
    let Some(text) = calendar_text(kind) else {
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
