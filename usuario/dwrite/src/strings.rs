//! Un nombre en varios idiomas (`IDWriteLocalizedStrings`). Aquí siempre es uno solo.

use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, S_OK, text};
use alloc::string::String;

const STRINGS: u128 = 0x08256209_099A_4B34_B86D_C22B110E7771;
const LANGUAGE: &str = "en-us";

type Strings = Object<String>;

static TABLE: Table<9> = Table([
    query_strings as *const (),
    Strings::add_reference as *const (),
    Strings::release as *const (),
    count as *const (),
    find as *const (),
    language_length as *const (),
    language as *const (),
    length as *const (),
    get as *const (),
]);

pub fn create(name: String) -> u64 {
    Strings::create(&TABLE, name)
}

unsafe extern "system" fn query_strings(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STRINGS]) }
}

extern "system" fn count(_: u64) -> u32 {
    1
}

unsafe extern "system" fn find(
    _: u64,
    language: *const u16,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    unsafe {
        let found = text::same(&text::read(language), LANGUAGE);
        *index = if found { 0 } else { u32::MAX };
        *exists = found as i32;
    }
    S_OK
}

unsafe extern "system" fn language_length(_: u64, index: u32, length: *mut u32) -> i32 {
    unsafe {
        *length = if index == 0 {
            text::length(LANGUAGE)
        } else {
            u32::MAX
        }
    };
    if index == 0 { S_OK } else { E_INVALIDARG }
}

unsafe extern "system" fn language(_: u64, index: u32, target: *mut u16, size: u32) -> i32 {
    match index {
        0 => unsafe { text::give(LANGUAGE, target, size) },
        _ => E_INVALIDARG,
    }
}

unsafe extern "system" fn length(this: u64, index: u32, length: *mut u32) -> i32 {
    unsafe {
        let name = &Strings::at(this).data;
        *length = if index == 0 {
            text::length(name)
        } else {
            u32::MAX
        };
    }
    if index == 0 { S_OK } else { E_INVALIDARG }
}

unsafe extern "system" fn get(this: u64, index: u32, target: *mut u16, size: u32) -> i32 {
    match index {
        0 => unsafe { text::give(&Strings::at(this).data, target, size) },
        _ => E_INVALIDARG,
    }
}
