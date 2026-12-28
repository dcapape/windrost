//! Un nombre en varios idiomas (`IDWriteLocalizedStrings`), y listas de nombres sueltos
//! (`IDWriteStringList`), que tienen las mismas funciones menos una.

use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, S_OK, text};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const STRINGS: u128 = 0x08256209_099A_4B34_B86D_C22B110E7771;
const LIST: u128 = 0xCFEE3140_1157_47CA_8B85_31BFCF3F2D0E;
pub const ENGLISH: &str = "en-us";

/// Un idioma y el nombre en él.
pub type Named = (String, String);

type Strings = Object<Vec<Named>>;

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

static LIST_TABLE: Table<8> = Table([
    query_list as *const (),
    Strings::add_reference as *const (),
    Strings::release as *const (),
    count as *const (),
    language_length as *const (),
    language as *const (),
    length as *const (),
    get as *const (),
]);

pub fn create(names: Vec<Named>) -> u64 {
    Strings::create(&TABLE, names)
}

pub fn list(names: Vec<Named>) -> u64 {
    Strings::create(&LIST_TABLE, names)
}

pub fn english(name: &str) -> Vec<Named> {
    alloc::vec![(ENGLISH.to_string(), name.to_string())]
}

unsafe extern "system" fn query_strings(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STRINGS]) }
}

unsafe extern "system" fn query_list(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[LIST]) }
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { Strings::at(this) }.data.len() as u32
}

unsafe extern "system" fn find(
    this: u64,
    language: *const u16,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    unsafe {
        let language = text::read(language);
        let names = &Strings::at(this).data;
        let found = names.iter().position(|(own, _)| text::same(own, &language));
        *index = found.map_or(u32::MAX, |at| at as u32);
        *exists = found.is_some() as i32;
    }
    S_OK
}

unsafe fn measure(this: u64, index: u32, target: *mut u32, which: fn(&Named) -> &String) -> i32 {
    unsafe {
        let name = Strings::at(this).data.get(index as usize);
        *target = name.map_or(u32::MAX, |name| text::length(which(name)));
        if name.is_some() { S_OK } else { E_INVALIDARG }
    }
}

unsafe fn copy(
    this: u64,
    index: u32,
    target: *mut u16,
    size: u32,
    which: fn(&Named) -> &String,
) -> i32 {
    unsafe {
        match Strings::at(this).data.get(index as usize) {
            Some(name) => text::give(which(name), target, size),
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn language_length(this: u64, index: u32, target: *mut u32) -> i32 {
    unsafe { measure(this, index, target, |name| &name.0) }
}

unsafe extern "system" fn language(this: u64, index: u32, target: *mut u16, size: u32) -> i32 {
    unsafe { copy(this, index, target, size, |name| &name.0) }
}

unsafe extern "system" fn length(this: u64, index: u32, target: *mut u32) -> i32 {
    unsafe { measure(this, index, target, |name| &name.1) }
}

unsafe extern "system" fn get(this: u64, index: u32, target: *mut u16, size: u32) -> i32 {
    unsafe { copy(this, index, target, size, |name| &name.1) }
}
