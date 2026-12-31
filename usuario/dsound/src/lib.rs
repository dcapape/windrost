//! `dsound.dll` of windrost: DirectSound, which is how games up to around 2010 sound. Everything is
//! mixed here, in software, as Windows has done since Vista. There is nothing to record with.
//!
//! Effects (`SetFX`) are missing, and writing straight to the primary buffer.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod buffer;
// `mmdevapi` uses the rest.
#[allow(dead_code)]
#[path = "../../mmdevapi/src/convert.rs"]
mod convert;
mod device;
mod engine;
#[path = "../../combase/src/object.rs"]
mod object;
mod sounds;
mod space;
mod spatial;
#[allow(dead_code)]
#[path = "../../mmdevapi/src/stream.rs"]
mod stream;

use object::{Object, Table, UNKNOWN, guid, interface, method, query, release};

comun::runtime!();

pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;
pub const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
pub const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

/// The errors of DirectSound: `DSERR_…`.
const fn error(number: u32) -> i32 {
    (0x8878_0000 | number) as i32
}
pub const NOT_A_CONTROL: i32 = error(30);
pub const INVALID_CALL: i32 = error(50);
pub const NEEDS_PRIORITY: i32 = error(70);
pub const BAD_FORMAT: i32 = error(100);
pub const NO_DRIVER: i32 = error(120);
pub const ALREADY_INITIALIZED: i32 = error(130);
pub const NOT_INITIALIZED: i32 = error(170);
pub const NO_EFFECTS: i32 = error(180);
pub const NOT_FOUND: i32 = error(4449);

/// The volume that is no longer heard, in hundredths of a decibel.
pub const SILENCE: i32 = -10_000;

pub unsafe fn put<T>(target: *mut T, value: T) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { target.write_unaligned(value) };
    S_OK
}

/// Hands over an object just created: only with the interface that was asked for.
pub unsafe fn hand_over(object: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let ask: unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32 = method(object, 0);
        let status = ask(object, id, target);
        release(object);
        status
    }
}

/// `{6D692D6F-7300-4C0A-9E1F-000000000001}`: the same one that `mmdevapi` says.
const OUTPUT: u128 = 0x6D692D6F_7300_4C0A_9E1F_000000000001;
/// Those that mean the usual output, and the usual one for calls.
const USUAL: [u128; 2] = [
    0xDEF00000_9C6D_47ED_AAF1_4DDA8F2B5C03,
    0xDEF00002_9C6D_47ED_AAF1_4DDA8F2B5C03,
];

/// As they are kept in memory.
fn bytes(id: u128) -> [u8; 16] {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// Is that device ours? None is the usual one.
pub unsafe fn is_ours(device: *const u8) -> bool {
    if device.is_null() {
        return true;
    }
    let device = unsafe { guid(device) };
    device == 0 || device == OUTPUT || USUAL.contains(&device)
}

unsafe fn create(device: *const u8, target: *mut u64, outer: u64, is_new: bool) -> i32 {
    const NO_AGGREGATION: i32 = 0x8004_0110_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if outer != 0 {
            return NO_AGGREGATION;
        }
        if !is_ours(device) {
            return NO_DRIVER;
        }
        let Some(engine) = engine::engine() else {
            return NO_DRIVER;
        };
        *target = device::create(Some(engine), is_new);
    }
    S_OK
}

unsafe extern "system" fn create_old(device: *const u8, target: *mut u64, outer: u64) -> i32 {
    unsafe { create(device, target, outer, false) }
}

unsafe extern "system" fn create_new(device: *const u8, target: *mut u64, outer: u64) -> i32 {
    unsafe { create(device, target, outer, true) }
}

unsafe fn nothing(target: *mut u64) -> i32 {
    match unsafe { put(target, 0) } {
        S_OK => NO_DRIVER,
        error => error,
    }
}

/// There is nothing to record with.
unsafe extern "system" fn create_capture(_device: u64, target: *mut u64, _outer: u64) -> i32 {
    unsafe { nothing(target) }
}

unsafe extern "system" fn create_both(
    _record: u64,
    _play: u64,
    _record_buffer: u64,
    _play_buffer: u64,
    _window: u64,
    _level: u32,
    both: *mut u64,
    record: *mut u64,
    play: *mut u64,
    _outer: u64,
) -> i32 {
    unsafe {
        nothing(record);
        nothing(play);
        nothing(both)
    }
}

const USUAL_NAME: &str = "Controlador primario de sonido\0";
const NAME: &str = "Altavoces (windrost)\0";
const MODULE: &str = "{0.0.0.00000000}.{6d692d6f-7300-4c0a-9e1f-000000000001}\0";

/// Calls the function for the usual device and for each of those there are, until it says no.
/// `texts` are the names in the letters it wants.
unsafe fn list<T: Copy>(
    callback: u64,
    context: u64,
    letters: fn(&str) -> alloc::vec::Vec<T>,
) -> i32 {
    type Tell = unsafe extern "system" fn(u64, u64, u64, u64) -> i32;
    if callback == 0 {
        return E_INVALIDARG;
    }
    if stream::card().is_present == 0 {
        return S_OK;
    }
    let output = bytes(OUTPUT);
    let (usual, name, module, none) = (
        letters(USUAL_NAME),
        letters(NAME),
        letters(MODULE),
        letters("\0"),
    );
    // SAFETY: the caller guarantees the function, and the texts live until it returns.
    unsafe {
        let tell = core::mem::transmute::<u64, Tell>(callback);
        if tell(0, usual.as_ptr() as u64, none.as_ptr() as u64, context) != 0 {
            let id = output.as_ptr() as u64;
            tell(id, name.as_ptr() as u64, module.as_ptr() as u64, context);
        }
    }
    S_OK
}

unsafe extern "system" fn list_narrow(callback: u64, context: u64) -> i32 {
    unsafe { list(callback, context, |text| text.as_bytes().to_vec()) }
}

unsafe extern "system" fn list_wide(callback: u64, context: u64) -> i32 {
    unsafe { list(callback, context, |text| text.encode_utf16().collect()) }
}

/// It would call the function for each device to record with.
extern "system" fn list_capture(callback: u64, _context: u64) -> i32 {
    match callback {
        0 => E_INVALIDARG,
        _ => S_OK,
    }
}

/// Which device is the usual one.
unsafe extern "system" fn device_id(wanted: *const u8, target: *mut [u8; 16]) -> i32 {
    if wanted.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if !is_ours(wanted) || stream::card().is_present == 0 {
            return NO_DRIVER;
        }
        put(target, bytes(OUTPUT))
    }
}

extern "system" fn can_unload() -> i32 {
    S_FALSE
}

const FACTORY: u128 = interface(1);
const DIRECT_SOUND: u128 = 0x47D4D946_62E8_11CF_93BC_444553540000;
const DIRECT_SOUND_8: u128 = 0x3901CC3F_84B5_4FA4_BA35_AA8172B8A09B;

/// Stores whether it makes the objects of version 8.
static FACTORY_TABLE: Table<5> = Table([
    factory_query as *const (),
    Object::<bool>::add_reference as *const (),
    Object::<bool>::release as *const (),
    factory_create as *const (),
    factory_lock as *const (),
]);

unsafe extern "system" fn factory_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, FACTORY]) }
}

/// These have to be told which device they are for, with `Initialize`.
unsafe extern "system" fn factory_create(
    this: u64,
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
        let is_new = Object::<bool>::at(this).data;
        hand_over(device::create(None, is_new), id, target)
    }
}

extern "system" fn factory_lock(_this: u64, _lock: i32) -> i32 {
    S_OK
}

unsafe extern "system" fn class_object(class: *const u8, id: *const u8, target: *mut u64) -> i32 {
    const CLASS_NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
    if target.is_null() || class.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let is_new = match guid(class) {
            DIRECT_SOUND => false,
            DIRECT_SOUND_8 => true,
            _ => return CLASS_NOT_AVAILABLE,
        };
        hand_over(Object::create(&FACTORY_TABLE, is_new), id, target)
    }
}

comun::numbered! {
    DirectSoundCreate: create_old = 1;
    DirectSoundEnumerateA: list_narrow = 2;
    DirectSoundEnumerateW: list_wide = 3;
    DllCanUnloadNow: can_unload = 4;
    DllGetClassObject: class_object = 5;
    DirectSoundCaptureCreate: create_capture = 6;
    DirectSoundCaptureEnumerateA: list_capture = 7;
    DirectSoundCaptureEnumerateW: list_capture = 8;
    GetDeviceID: device_id = 9;
    DirectSoundFullDuplexCreate: create_both = 10;
    DirectSoundCreate8: create_new = 11;
    DirectSoundCaptureCreate8: create_capture = 12;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dsound(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
