//! `xaudio2_9.dll` of windrost: XAudio2, which is how games of the last fifteen years sound. The names
//! of the previous versions lead here, and so do X3DAudio and the effects of XAPOFX.
//!
//! Compressed sound (xWMA and XMA) is missing: `CreateSourceVoice` says so.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod adpcm;
// `mmdevapi` uses the rest.
#[allow(dead_code)]
#[path = "../../mmdevapi/src/convert.rs"]
mod convert;
mod device;
mod effect;
mod engine;
mod filter;
mod graph;
mod matrix;
#[path = "../../combase/src/object.rs"]
mod object;
mod reverb;
mod simple;
mod source;
mod space;
#[allow(dead_code)]
#[path = "../../mmdevapi/src/stream.rs"]
mod stream;
mod voice;
mod xapo;

use core::ffi::c_void;
use object::{Object, Table, UNKNOWN, guid, interface, method, query, release};

comun::runtime!();

pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;
pub const E_POINTER: i32 = 0x8000_4003_u32 as i32;
pub const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
pub const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
pub const INVALID_CALL: i32 = 0x8896_0001_u32 as i32;
pub const CREATION_FAILED: i32 = 0x8896_0003_u32 as i32;
/// `AUDCLNT_E_UNSUPPORTED_FORMAT`.
pub const FORMAT_UNSUPPORTED: i32 = 0x8889_0008_u32 as i32;
const CLASS_NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;

#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoTaskMemAlloc(size: usize) -> *mut c_void;
    pub fn CoTaskMemFree(block: *mut c_void);
}

unsafe fn put(target: *mut u64, object: Option<u64>) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = object.unwrap_or(0) };
    match object {
        Some(_) => S_OK,
        None => E_OUTOFMEMORY,
    }
}

/// The flags, the processor and the version do not change anything.
unsafe extern "system" fn create(target: *mut u64, _flags: u32, _processor: u32) -> i32 {
    unsafe { put(target, device::create(false)) }
}

const VOLUME_METER: u128 = 0x4FC3B166_972A_40CF_BC37_7DB03DB2FBA3;
const REVERB: u128 = 0xC2633B16_471B_4498_B8C5_4F0959E2EC09;
/// Those of XAudio2 2.7.
const OLD_VOLUME_METER: u128 = 0xCAC1105F_619B_4D04_831A_44E1CBF12D57;
const OLD_REVERB: u128 = 0x6A93130E_1D53_41D1_A9CF_E758800BB179;

const EQUALIZER: u128 = 0xF5E01117_D6C4_485A_A3F5_695196F3DBFA;
const LIMITER: u128 = 0xC4137916_2BE1_46FD_8599_441536F49856;
const SIMPLE_REVERB: u128 = 0x7D9ACA56_CB68_4807_B632_B137352E8596;
const ECHO: u128 = 0x5039D740_F736_449A_84D3_A56202557B87;
/// In `xapofx1_5.dll` they are four in a row, in the same order.
const OLD_EFFECTS: u128 = 0xA90BC001_E897_E897_7439_435500000000;

unsafe extern "system" fn create_meter(target: *mut u64) -> i32 {
    let effect = xapo::create(VOLUME_METER, simple::Meter::default());
    unsafe { put(target, Some(effect)) }
}

unsafe extern "system" fn create_reverb(target: *mut u64) -> i32 {
    let effect = xapo::create(REVERB, reverb::Reverb::new(false));
    unsafe { put(target, Some(effect)) }
}

/// The old ones do not come with the last two arguments: there is whatever there was.
unsafe extern "system" fn create_effect(
    class: *const u8,
    target: *mut u64,
    data: *const f32,
    size: u32,
) -> i32 {
    if class.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let class = guid(class);
        let (known, is_old) = match class.wrapping_sub(OLD_EFFECTS) {
            0 => (EQUALIZER, true),
            1 => (LIMITER, true),
            2 => (SIMPLE_REVERB, true),
            3 => (ECHO, true),
            _ => (class, false),
        };
        let effect = match known {
            EQUALIZER => xapo::create(class, simple::Equalizer::default()),
            LIMITER => xapo::create(class, simple::Limiter::default()),
            SIMPLE_REVERB => xapo::create(class, reverb::Reverb::new(true)),
            ECHO => {
                let has_data = !is_old && !data.is_null() && size as usize >= size_of::<f32>();
                let longest = has_data.then(|| data.read_unaligned());
                xapo::create(class, simple::Echo::new(longest))
            }
            _ => return CLASS_NOT_AVAILABLE,
        };
        put(target, Some(effect))
    }
}

// --- The classes of version 2.7 ---

const FACTORY: u128 = interface(1);
const OLD_XAUDIO: u128 = 0x5A508685_A254_4FBA_9B82_9A24B00306AF;
const OLD_XAUDIO_DEBUG: u128 = 0xDB05EA35_0329_4D4B_A53A_6DEAD03D3852;

/// Stores the class that it makes.
static FACTORY_TABLE: Table<5> = Table([
    factory_query as *const (),
    Object::<u128>::add_reference as *const (),
    Object::<u128>::release as *const (),
    factory_create as *const (),
    factory_lock as *const (),
]);

unsafe extern "system" fn factory_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, FACTORY]) }
}

unsafe extern "system" fn factory_create(
    this: u64,
    outer: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const NO_AGGREGATION: i32 = 0x8004_0110_u32 as i32;
    if target.is_null() || id.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        if outer != 0 {
            return NO_AGGREGATION;
        }
        let object = match Object::<u128>::at(this).data {
            OLD_VOLUME_METER => Some(xapo::create(OLD_VOLUME_METER, simple::Meter::default())),
            OLD_REVERB => Some(xapo::create(OLD_REVERB, reverb::Reverb::new(false))),
            _ => device::create(true),
        };
        match object {
            Some(object) => hand_over(object, id, target),
            None => E_OUTOFMEMORY,
        }
    }
}

extern "system" fn factory_lock(_this: u64, _lock: i32) -> i32 {
    S_OK
}

/// Hands over an object just created: only with the interface that was asked for.
unsafe fn hand_over(object: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let ask: unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32 = method(object, 0);
        let status = ask(object, id, target);
        release(object);
        status
    }
}

unsafe extern "system" fn class_object(class: *const u8, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || class.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let class = guid(class);
        if ![OLD_XAUDIO, OLD_XAUDIO_DEBUG, OLD_VOLUME_METER, OLD_REVERB].contains(&class) {
            return CLASS_NOT_AVAILABLE;
        }
        hand_over(Object::create(&FACTORY_TABLE, class), id, target)
    }
}

extern "system" fn can_unload() -> i32 {
    S_FALSE
}

comun::numbered! {
    XAudio2Create: create = 1;
    CreateAudioReverb: create_reverb = 2;
    CreateAudioVolumeMeter: create_meter = 3;
    CreateFX: create_effect = 4;
    X3DAudioCalculate: space::calculate = 5;
    X3DAudioInitialize: space::initialize = 6;
    CreateAudioReverbV2_8: create_reverb = 7;
    XAudio2CreateV2_9: create = 8;
    XAudio2CreateWithVersionInfo: create = 9;
    XAudio2CreateWithSharedContexts: create = 10;
    DllCanUnloadNow: can_unload = 11;
    DllGetClassObject: class_object = 12;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_xaudio2(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
