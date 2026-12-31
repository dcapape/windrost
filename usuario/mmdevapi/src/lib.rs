//! `mmdevapi.dll` of windrost: the list of sound devices and WASAPI, which is how current programs
//! sound. On Windows the second one is in `audioses.dll`, which programs do not see.
//!
//! There is one output, the kernel's mixer, and one input if the card has it. The mode in which a program
//! keeps the card to itself (`AUDCLNT_SHAREMODE_EXCLUSIVE`) is not allowed.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod activate;
mod capture;
mod client;
mod convert;
mod device;
#[path = "../../combase/src/object.rs"]
mod object;
mod properties;
mod session;
mod stream;
mod volume;

use object::{Object, Table, UNKNOWN, guid, interface, query};

comun::runtime!();

pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;
pub const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
pub const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub const E_FAIL: i32 = 0x8000_4005_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
pub const E_NOTFOUND: i32 = 0x8007_0490_u32 as i32;
pub const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CloseHandle(handle: u64) -> i32;
    pub fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    pub fn GetCurrentProcessId() -> u32;
}

#[link(name = "combase")]
unsafe extern "system" {
    pub fn CoTaskMemAlloc(size: usize) -> *mut u8;
}

/// A text that the caller frees with `CoTaskMemFree`, or null if there is no memory.
pub fn give_text(text: &str) -> u64 {
    let units: alloc::vec::Vec<u16> = text.encode_utf16().chain([0]).collect();
    give_bytes(&units)
}

/// Same as `give_text`, with any data without gaps.
pub fn give_bytes<T: Copy>(data: &[T]) -> u64 {
    // SAFETY: the block is new and has that size.
    unsafe {
        let block = CoTaskMemAlloc(size_of_val(data));
        if !block.is_null() {
            block
                .cast::<T>()
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        block as u64
    }
}

/// Hands over an object just created: only with the interface that was asked for.
pub unsafe fn hand_over(object: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let ask: unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32 =
            object::method(object, 0);
        let status = ask(object, id, target);
        object::release(object);
        status
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_mmdevapi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// `MMDeviceEnumerator`.
const ENUMERATOR: u128 = 0xBCDE0395_E52F_467C_8E3D_C4579291692E;
const FACTORY: u128 = interface(1);

static FACTORY_TABLE: Table<5> = Table([
    factory_query as *const (),
    Object::<()>::add_reference as *const (),
    Object::<()>::release as *const (),
    factory_create as *const (),
    factory_lock as *const (),
]);

unsafe extern "system" fn factory_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, FACTORY]) }
}

unsafe extern "system" fn factory_create(
    _this: u64,
    outer: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const NO_AGGREGATION: i32 = 0x8004_0110_u32 as i32;
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        if outer != 0 {
            return NO_AGGREGATION;
        }
        hand_over(device::enumerator(), id, target)
    }
}

extern "system" fn factory_lock(_this: u64, _lock: i32) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const CLASS_NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
    if target.is_null() || class.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if guid(class) != ENUMERATOR {
            return CLASS_NOT_AVAILABLE;
        }
        hand_over(Object::create(&FACTORY_TABLE, ()), id, target)
    }
}

/// Whether both sides of the card sound the same. Only in windrost: it is what the settings window
/// asks.
#[unsafe(no_mangle)]
pub extern "system" fn MiosIsMono() -> i32 {
    (stream::card().is_mono != 0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn MiosSetMono(is_mono: i32) -> i32 {
    stream::set_card(comun::nt::sound::MONO, (is_mono != 0) as u64) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    S_FALSE
}
