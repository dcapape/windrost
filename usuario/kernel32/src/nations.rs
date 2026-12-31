//! The countries. The list is in a text file that `cargo xtask` extracts from the Windows where
//! windrost is prepared (see `xtask/src/nations.rs`). Without it, only Spain and the United States are
//! known.

use crate::locale::{set_user_nation, user_nation};
use crate::national::deliver;
use crate::text::wide;
use crate::{Bool, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nation::{FILE, KINDS, entries};
use comun::user::Lock;

const KNOWN: &str = "\
40.4\t-3.683\tES\tESP\t\t\tEspaña\tReino de España\t\t\t724\t39070\t34\tEUR\t€\tES\t217\n\
39.45\t-98.908\tUS\tUSA\ten-US\t0409\tEstados Unidos\tEstados Unidos de América\t\t\t840\t39070\t1\tUSD\t$\tUS\t244\n";

/// What can be asked about a country (`GEO_…`).
const NAME: u32 = 4;
const NUMBER: u32 = 18;
const NATION: u32 = 16;

/// The list, which is read only once.
fn list() -> &'static str {
    static LIST: Lock<Option<&'static str>> = Lock::new(None);
    let mut list = LIST.lock();
    list.get_or_insert_with(|| {
        let text = crate::zone::read_lines(FILE, |text, all| all.then(|| String::from(text)));
        match text.filter(|text| entries(text).next().is_some()) {
            Some(text) => alloc::boxed::Box::leak(text.into_boxed_str()),
            None => KNOWN,
        }
    })
}

fn nations() -> impl Iterator<Item = [&'static str; KINDS]> {
    entries(list())
}

fn text(nation: [&'static str; KINDS], kind: u32) -> Option<&'static str> {
    const FIRST: u32 = 2;
    let text = *nation.get(kind.checked_sub(FIRST)? as usize)?;
    (!text.is_empty()).then_some(text)
}

fn number(nation: [&'static str; KINDS]) -> i32 {
    let number = text(nation, NUMBER).and_then(|number| number.parse().ok());
    number.unwrap_or_default()
}

fn by_number(wanted: i32) -> Option<[&'static str; KINDS]> {
    nations().find(|&nation| number(nation) == wanted)
}

unsafe fn by_name(name: *const u16) -> Option<[&'static str; KINDS]> {
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    nations().find(|&nation| text(nation, NAME).is_some_and(|own| own.eq_ignore_ascii_case(&name)))
}

unsafe fn give(text: Option<&str>, target: *mut u16, size: i32) -> i32 {
    match text {
        Some(text) => {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            unsafe { deliver(&text, target, size) }
        }
        None => fail(error::INVALID_PARAMETER),
    }
}

/// With the classes for which the country has to be told.
#[unsafe(no_mangle)]
pub extern "system" fn GetUserGeoID(class: u32) -> i32 {
    const UNKNOWN: i32 = -1;
    match class {
        NATION => user_nation(),
        _ => UNKNOWN,
    }
}

fn choose(nation: Option<[&'static str; KINDS]>) -> Bool {
    let Some(nation) = nation else {
        return fail(error::INVALID_PARAMETER);
    };
    match set_user_nation(number(nation), text(nation, NAME).unwrap_or_default()) {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetUserGeoID(nation: i32) -> Bool {
    choose(by_number(nation))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetUserGeoName(name: *const u16) -> Bool {
    choose(unsafe { by_name(name) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserDefaultGeoName(target: *mut u16, size: i32) -> i32 {
    let name = by_number(user_nation()).and_then(|nation| text(nation, NAME));
    unsafe { give(name.or(Some("ES")), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoW(
    nation: i32,
    kind: u32,
    target: *mut u16,
    size: i32,
    _language: u16,
) -> i32 {
    let text = by_number(nation).and_then(|nation| text(nation, kind));
    unsafe { give(text, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoA(
    nation: i32,
    kind: u32,
    target: *mut u8,
    size: i32,
    _language: u16,
) -> i32 {
    match by_number(nation).and_then(|nation| text(nation, kind)) {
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
    unsafe {
        let text = by_name(nation).and_then(|nation| text(nation, kind));
        give(text, target, size)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemGeoID(
    class: u32,
    _parent: i32,
    callback: extern "system" fn(i32) -> Bool,
) -> Bool {
    if class != NATION {
        return fail(error::INVALID_FLAGS);
    }
    for nation in nations() {
        if callback(number(nation)) == 0 {
            break;
        }
    }
    TRUE
}

/// Countries, by their two-letter name.
#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemGeoNames(
    class: u32,
    callback: extern "system" fn(*const u16, u64) -> Bool,
    data: u64,
) -> Bool {
    if class != NATION {
        return fail(error::INVALID_FLAGS);
    }
    for name in nations().filter_map(|nation| text(nation, NAME)) {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        if callback(name.as_ptr(), data) == 0 {
            break;
        }
    }
    TRUE
}
