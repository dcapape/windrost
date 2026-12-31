//! How dates, numbers and money are written in many languages, with `kernel32` and `oleaut32`.
//! With `compare`, only what has to come out the same on Windows; without it, also what the user of
//! windrost sees, who has the Spanish formats.

use std::ptr::{null, null_mut};

/// `SYSTEMTIME`.
type Time = [u16; 8];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn EnumSystemLocalesEx(
        callback: extern "system" fn(*const u16, u32, *mut u32) -> i32,
        kinds: u32,
        count: *mut u32,
        reserved: usize,
    ) -> i32;
    fn GetCurrencyFormatEx(
        language: *const u16,
        flags: u32,
        value: *const u16,
        format: *const u8,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetDateFormatEx(
        language: *const u16,
        flags: u32,
        date: *const Time,
        format: *const u16,
        target: *mut u16,
        size: i32,
        calendar: *const u16,
    ) -> i32;
    fn GetLocaleInfoEx(language: *const u16, kind: u32, target: *mut u16, size: i32) -> i32;
    fn GetNumberFormatEx(
        language: *const u16,
        flags: u32,
        value: *const u16,
        format: *const u8,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetTimeFormatEx(
        language: *const u16,
        flags: u32,
        time: *const Time,
        format: *const u16,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn LocaleNameToLCID(language: *const u16, flags: u32) -> u32;
    fn ResolveLocaleName(language: *const u16, target: *mut u16, size: i32) -> i32;
}

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysFreeString(text: *mut u16);
    fn SysStringLen(text: *const u16) -> u32;
    fn VarBstrFromCy(value: i64, language: u32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarBstrFromDate(value: f64, language: u32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarBstrFromR8(value: f64, language: u32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarDateFromStr(text: *const u16, language: u32, flags: u32, target: *mut f64) -> i32;
    fn VarFormatCurrency(
        value: *const [u64; 3],
        decimals: i32,
        zero: i32,
        parentheses: i32,
        groups: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn VarFormatNumber(
        value: *const [u64; 3],
        decimals: i32,
        zero: i32,
        parentheses: i32,
        groups: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn VarFormatDateTime(
        value: *const [u64; 3],
        what: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn VarMonthName(month: i32, is_short: i32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarR8FromStr(text: *const u16, language: u32, flags: u32, target: *mut f64) -> i32;
}

const NO_CHANGES: u32 = 0x8000_0000;
/// Thursday 5 March 2026, at 14:07:09, as Windows and as COM say it.
const MOMENT: Time = [2026, 3, 4, 5, 14, 7, 9, 0];
const COM_MOMENT: f64 = 46086.0 + (14 * 3600 + 7 * 60 + 9) as f64 / 86400.0;

const NAMES: [&str; 48] = [
    "af-ZA", "ca-ES", "cs-CZ", "cy-GB", "da-DK", "de-AT", "de-CH", "de-DE", "en-AU", "en-CA",
    "en-GB", "en-IE", "en-IN", "en-NZ", "en-ZA", "es-AR", "es-CL", "es-CO", "es-MX", "es-PE",
    "es-US", "et-EE", "eu-ES", "fi-FI", "fil-PH", "fr-BE", "fr-CA", "fr-CH", "fr-FR", "ga-IE",
    "gl-ES", "hr-HR", "hu-HU", "id-ID", "is-IS", "it-IT", "lt-LT", "lv-LV", "nb-NO", "nl-NL",
    "pl-PL", "pt-BR", "pt-PT", "ro-RO", "sk-SK", "sl-SI", "sv-SE", "tr-TR",
];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What a function leaves in the room it is given.
fn given(ask: impl FnOnce(*mut u16, i32) -> i32) -> String {
    let mut text = [0; 256];
    let size = ask(text.as_mut_ptr(), 256);
    String::from_utf16_lossy(&text[..(size - 1).max(0) as usize])
}

/// What a function leaves in a text of its own.
fn own(ask: impl FnOnce(*mut *mut u16) -> i32) -> String {
    let mut text = null_mut();
    let status = ask(&mut text);
    if status != 0 {
        return format!("{status:#x}");
    }
    // SAFETY: the text has that length, and is no longer used.
    unsafe {
        let units = match text.is_null() {
            true => &[],
            false => std::slice::from_raw_parts(text, SysStringLen(text) as usize),
        };
        let result = String::from_utf16_lossy(units);
        SysFreeString(text);
        result
    }
}

fn info(name: &str, kind: u32) -> String {
    let name = wide(name);
    // SAFETY: the name ends in a null and the room is given.
    given(|target, size| unsafe { GetLocaleInfoEx(name.as_ptr(), kind, target, size) })
}

fn date(name: &str, flags: u32, format: Option<&str>) -> String {
    let (name, format) = (wide(name), format.map(wide));
    let format = format.as_ref().map_or(null(), |format| format.as_ptr());
    // SAFETY: same as above.
    given(|target, size| unsafe {
        GetDateFormatEx(name.as_ptr(), flags, &MOMENT, format, target, size, null())
    })
}

fn time(name: &str, flags: u32) -> String {
    let name = wide(name);
    // SAFETY: same as above.
    given(|target, size| unsafe {
        GetTimeFormatEx(name.as_ptr(), flags, &MOMENT, null(), target, size)
    })
}

fn describe(name: &str) {
    let name_units = wide(name);
    let locale = name_units.as_ptr();
    let value = wide("-1234567.891");
    let value = value.as_ptr();
    // SAFETY: the texts end in a null and the room is given.
    let (language, number, money) = unsafe {
        (
            LocaleNameToLCID(locale, 0),
            given(|t, s| GetNumberFormatEx(locale, NO_CHANGES, value, null(), t, s)),
            given(|t, s| GetCurrencyFormatEx(locale, NO_CHANGES, value, null(), t, s)),
        )
    };
    println!(
        "{name} {language:x}: {} | {} | {} | {}",
        info(name, 0x02 | NO_CHANGES),
        info(name, 0x73 | NO_CHANGES),
        info(name, 0x1007 | NO_CHANGES),
        info(name, 0x100C | NO_CHANGES)
    );
    println!(
        "  {} | {} | {} | {} | {}",
        date(name, 1 | NO_CHANGES, None),
        date(name, 2 | NO_CHANGES, None),
        date(name, 8 | NO_CHANGES, None),
        date(name, 0, Some("ddd d MMM, MMMM, 'd' d MMMM")),
        date(name, 0, Some("MMMM 'd' yyyy gg")),
    );
    println!(
        "  {} | {} | {number} | {money}",
        time(name, NO_CHANGES),
        time(name, 2 | NO_CHANGES)
    );
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let real = own(|target| VarBstrFromR8(-1234.5, language, NO_CHANGES, target));
        let cy = own(|target| VarBstrFromCy(12_345_600, language, NO_CHANGES, target));
        let dates = [0, 1, 2].map(|flags| {
            own(|target| VarBstrFromDate(COM_MOMENT, language, flags | NO_CHANGES, target))
        });
        let read = |text: &str| {
            let (text, mut value) = (wide(text), 0.0);
            match VarDateFromStr(text.as_ptr(), language, NO_CHANGES, &mut value) {
                0 => format!("{value:.4}"),
                status => format!("{status:#x}"),
            }
        };
        let long = date(name, 2 | NO_CHANGES, None);
        let back = [&*dates[0], &long, "3/4/2026", "2026-03-04"].map(read);
        let mut value = 0.0;
        VarR8FromStr(wide(&number).as_ptr(), language, NO_CHANGES, &mut value);
        println!("  {real} | {cy} | {}", dates.join(" | "));
        println!("  {} | {value}", back.join(" "));
    }
}

/// What is understood when reading, in Spanish and in English.
fn read_texts() {
    const DATES: [&str; 16] = [
        "5 de marzo de 2026",
        "5 marzo 2026",
        "marzo 2026",
        "5-mar-2026",
        "5 mar. 2026",
        "jueves 5 marzo 2026",
        "5 march 2026",
        "march 5, 2026",
        "14:07:09",
        "2:07 pm",
        "5/3/26 14:07",
        "13/3/2026",
        "3/13/2026",
        "5.3.2026",
        "2026-03-05T14:07:09",
        "26/3/5",
    ];
    const NUMBERS: [&str; 14] = [
        "1.5", "1,5", "1.234,5", "1,234.5", "-1,5", "1,5-", "(1,5)", "1,5 €", "€1,5", "$1.5",
        "1,5e3", "1e3", "&H10", "1 234",
    ];
    for language in [0xC0A, 0x409, 0x40C, 0x407] {
        let read = |text: &str, is_date: bool| {
            let (units, mut value) = (wide(text), 0.0);
            // SAFETY: the text ends in a null and the other pointer is valid.
            let status = unsafe {
                match is_date {
                    true => VarDateFromStr(units.as_ptr(), language, NO_CHANGES, &mut value),
                    false => VarR8FromStr(units.as_ptr(), language, NO_CHANGES, &mut value),
                }
            };
            match status {
                0 => println!("{language:x} «{text}»: {value:.4}"),
                _ => println!("{language:x} «{text}»: {status:#x}"),
            }
        };
        DATES.iter().for_each(|text| read(text, true));
        NUMBERS.iter().for_each(|text| read(text, false));
    }
}

/// The languages without a country and those that do not exist.
fn resolve() {
    for name in [
        "fr", "de", "es", "en", "pt", "sv", "fr-XX", "es-419", "de-DE", "x",
    ] {
        let name_units = wide(name);
        // SAFETY: the name ends in a null and the room is given.
        let found = given(|t, s| unsafe { ResolveLocaleName(name_units.as_ptr(), t, s) });
        println!("{name}: {found}");
    }
}

extern "system" fn count(_: *const u16, _: u32, total: *mut u32) -> i32 {
    // SAFETY: it is that of `main`.
    unsafe { *total += 1 };
    1
}

fn main() {
    for name in NAMES {
        describe(name);
    }
    resolve();
    read_texts();
    if std::env::args().nth(1).as_deref() == Some("compare") {
        return;
    }

    let mut total = 0;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        EnumSystemLocalesEx(count, 1, &mut total, 0);
        println!("hay más de cien: {}", total > 100);
        let number = [5, (-1234.5_f64).to_bits(), 0];
        let moment = [7, COM_MOMENT.to_bits(), 0];
        let texts = [
            own(|target| VarFormatNumber(&number, -1, -2, -2, -2, 0, target)),
            own(|target| VarFormatCurrency(&number, -1, -2, -2, -2, 0, target)),
            own(|target| VarFormatDateTime(&moment, 0, 0, target)),
            own(|target| VarFormatDateTime(&moment, 1, 0, target)),
            own(|target| VarMonthName(3, 0, 0, target)),
        ];
        println!("de quien lo usa: {}", texts.join(" | "));
    }
    println!("[ok] languages");
}
