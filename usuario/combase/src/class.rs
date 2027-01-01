//! Written identifiers, and the memory manager as an object.

use crate::create::NAMES;
use crate::object::{Table, UNKNOWN, interface, query};
use crate::{CoTaskMemAlloc, CoTaskMemFree, CoTaskMemRealloc, E_INVALIDARG, Guid, S_OK};
use comun::user::process_heap;
use core::slice;

/// It is neither an identifier nor the name of a known class.
const CO_E_CLASSSTRING: i32 = 0x8004_01F3_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapSize(heap: u64, flags: u32, block: *const u8) -> usize;
    fn HeapValidate(heap: u64, flags: u32, block: *const u8) -> i32;
    fn lstrlenW(text: *const u16) -> i32;
}

const NONE: Guid = Guid {
    first: 0,
    second: 0,
    third: 0,
    rest: [0; 8],
};

/// Lee `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`.
pub fn parse(text: &[u16]) -> Option<Guid> {
    const LENGTH: usize = 38;
    const DASHES: [usize; 4] = [9, 14, 19, 24];
    if text.len() != LENGTH || text[0] != b'{' as u16 || text[LENGTH - 1] != b'}' as u16 {
        return None;
    }
    let mut value = 0u128;
    for (at, &unit) in text.iter().enumerate().take(LENGTH - 1).skip(1) {
        if DASHES.contains(&at) {
            if unit != b'-' as u16 {
                return None;
            }
            continue;
        }
        let digit = char::from_u32(unit as u32)?.to_digit(16)?;
        value = value << 4 | digit as u128;
    }
    Some(value.into())
}

/// The class with that name.
fn named(text: &[u16]) -> Option<Guid> {
    let is_same = |name: &str| {
        let units = text.iter().map(|&unit| char::from_u32(unit as u32));
        let units = units.map(|one| one.map(|one| one.to_ascii_lowercase()));
        units.eq(name.chars().map(|one| Some(one.to_ascii_lowercase())))
    };
    match NAMES.iter().find(|(name, _)| is_same(name)) {
        Some(found) => Some(found.1.into()),
        None => crate::installed::named(text),
    }
}

/// It also accepts the name of a class.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CLSIDFromString(text: *const u16, target: *mut Guid) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let guid = if text.is_null() {
        Some(NONE)
    } else {
        let text = unsafe { slice::from_raw_parts(text, lstrlenW(text) as usize) };
        parse(text).or_else(|| named(text))
    };
    unsafe { *target = guid.unwrap_or(NONE) };
    match guid {
        Some(_) => S_OK,
        None => CO_E_CLASSSTRING,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IIDFromString(text: *const u16, target: *mut Guid) -> i32 {
    match unsafe { CLSIDFromString(text, target) } {
        CO_E_CLASSSTRING => E_INVALIDARG,
        status => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CLSIDFromProgID(name: *const u16, target: *mut Guid) -> i32 {
    if name.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let found = named(unsafe { slice::from_raw_parts(name, lstrlenW(name) as usize) });
    unsafe { *target = found.unwrap_or(NONE) };
    match found {
        Some(_) => S_OK,
        None => CO_E_CLASSSTRING,
    }
}

// --- `IMalloc` ---

const MALLOC: u128 = interface(2);

static MALLOC_TABLE: Table<9> = Table([
    malloc_query as *const (),
    malloc_keep as *const (),
    malloc_keep as *const (),
    malloc_allocate as *const (),
    malloc_resize as *const (),
    malloc_free as *const (),
    malloc_size as *const (),
    malloc_owns as *const (),
    malloc_compact as *const (),
]);

/// The only object of this type, which lasts forever.
static MALLOC_OBJECT: &Table<9> = &MALLOC_TABLE;

unsafe extern "system" fn malloc_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, MALLOC]) }
}

extern "system" fn malloc_keep(_: u64) -> u32 {
    1
}

extern "system" fn malloc_allocate(_: u64, size: usize) -> *mut u8 {
    CoTaskMemAlloc(size)
}

unsafe extern "system" fn malloc_resize(_: u64, block: *mut u8, size: usize) -> *mut u8 {
    unsafe { CoTaskMemRealloc(block, size) }
}

unsafe extern "system" fn malloc_free(_: u64, block: *mut u8) {
    unsafe { CoTaskMemFree(block) };
}

unsafe extern "system" fn malloc_size(_: u64, block: *const u8) -> usize {
    if block.is_null() {
        return usize::MAX;
    }
    unsafe { HeapSize(process_heap(), 0, block) }
}

/// One if the block is its own, zero if not, and -1 if it does not know.
unsafe extern "system" fn malloc_owns(_: u64, block: *const u8) -> i32 {
    if block.is_null() {
        return -1;
    }
    unsafe { HeapValidate(process_heap(), 0, block) }
}

extern "system" fn malloc_compact(_: u64) {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetMalloc(_context: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = &raw const MALLOC_OBJECT as u64 };
    S_OK
}
