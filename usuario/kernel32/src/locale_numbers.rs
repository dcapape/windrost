//! The numbers of the language of the user and of the system, as `NtSetDefaultLocale` notes them. As in
//! Windows, any number is kept, even that of no language. That of the user does not change the formats,
//! which come from `LocaleName`, and that of the system counts for the programs opened later.

use crate::locale::{Language, user_language};
use crate::registry::{RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const CURRENT_USER: u64 = 0x8000_0001;
const LOCAL_MACHINE: u64 = 0x8000_0002;
/// A root, a key and a value.
type Place = (u64, &'static str, &'static str);
const OF_USER: Place = (CURRENT_USER, r"Control Panel\International", "Locale");
const OF_SYSTEM: Place = (
    LOCAL_MACHINE,
    r"SYSTEM\CurrentControlSet\Control\Nls\Language",
    "Default",
);
/// There only the last 16 bits fit. Windows keeps the whole number in its kernel, and here it is in a key
/// that is gone when the computer is turned off.
const WHOLE: Place = (
    LOCAL_MACHINE,
    r"SYSTEM\CurrentControlSet\Control\Nls\MiosCurrent",
    "Locale",
);

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn read((root, key, name): Place) -> Option<u32> {
    const ONLY_TEXT: u32 = 2;
    let mut text = [0_u16; 12];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: there is as much room as it is told.
    let status = unsafe {
        RegGetValueW(
            root,
            units(key).as_ptr(),
            units(name).as_ptr(),
            ONLY_TEXT,
            ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = text.iter().position(|&unit| unit == 0)?;
    let text = String::from_utf16_lossy(&text[..end]);
    (status == 0)
        .then(|| u32::from_str_radix(&text, 16).ok())
        .flatten()
}

/// Returns the error.
fn write((root, key, name): Place, text: &str, is_volatile: bool) -> u32 {
    const SET_VALUE: u32 = 2;
    const TEXT: u32 = 1;
    let mut handle = 0;
    // SAFETY: the texts end in a null, and the key is closed.
    unsafe {
        let status = RegCreateKeyExW(
            root,
            units(key).as_ptr(),
            0,
            ptr::null(),
            is_volatile.into(),
            SET_VALUE,
            0,
            &mut handle,
            ptr::null_mut(),
        );
        if status != 0 {
            return status;
        }
        let text = units(text);
        let size = size_of_val(&text[..]) as u32;
        let data = text.as_ptr().cast();
        let status = RegSetValueExW(handle, units(name).as_ptr(), 0, TEXT, data, size);
        RegCloseKey(handle);
        status
    }
}

/// How the number of the user is noted.
pub fn as_text(number: u32) -> String {
    alloc::format!("{number:08X}")
}

/// The language of the system for this program, which does not change while it is open.
pub fn system_language() -> Language {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let mut number = NUMBER.load(Relaxed);
    if number == 0 {
        // As in Windows, English stands for the one that is not known.
        let known = |number| Language::by_number(number).unwrap_or(Language::English);
        number = read(OF_SYSTEM).map_or(Language::SYSTEM, known).number();
        NUMBER.store(number, Relaxed);
    }
    Language::by_number(number).unwrap_or(Language::SYSTEM)
}

/// The one that is noted. For `NtQueryDefaultLocale`.
#[unsafe(no_mangle)]
pub extern "system" fn MiosLocaleNumber(of_user: u8) -> u32 {
    match of_user {
        0 => read(WHOLE)
            .or_else(|| read(OF_SYSTEM))
            .unwrap_or_else(|| Language::SYSTEM.number()),
        _ => read(OF_USER).unwrap_or_else(|| user_language().number()),
    }
}

/// Notes another one, and returns the error. With a zero, it is the one of the registry again. For
/// `NtSetDefaultLocale`.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSetLocaleNumber(of_user: u8, number: u32) -> u32 {
    if of_user != 0 {
        return match number {
            0 => 0,
            _ => write(OF_USER, &as_text(number), false),
        };
    }
    // For this program it stays as it was.
    system_language();
    let (kept, whole) = match number {
        0 => {
            let kept = read(OF_SYSTEM).unwrap_or_else(|| Language::SYSTEM.number());
            (kept & 0xFFFF, kept)
        }
        _ => (number & 0xFFFF, number),
    };
    match write(OF_SYSTEM, &alloc::format!("{kept:04X}"), false) {
        0 => write(WHOLE, &as_text(whole), true),
        error => error,
    }
}
