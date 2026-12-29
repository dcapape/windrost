//! `dsound.dll` of mi-os. It does not use the sound card yet: it answers like a Windows
//! without one, with empty lists and no device to open.

#![no_std]
#![allow(clippy::missing_safety_doc)]

comun::runtime!();

const S_OK: i32 = 0;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const CLASS_NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
/// `DSERR_NODRIVER`.
const NO_DRIVER: i32 = 0x8878_0078_u32 as i32;

unsafe fn nothing(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    NO_DRIVER
}

/// `DirectSoundCreate`, its version 8 and those of recording.
unsafe extern "system" fn create(_device: u64, target: *mut u64, _outer: u64) -> i32 {
    // SAFETY: the caller guarantees it.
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
    // SAFETY: the caller guarantees it.
    unsafe {
        nothing(record);
        nothing(play);
        nothing(both)
    }
}

/// It would call the function once for each device.
extern "system" fn enumerate(callback: u64, _context: u64) -> i32 {
    const INVALID_PARAMETER: i32 = 0x8007_0057_u32 as i32;
    if callback == 0 {
        INVALID_PARAMETER
    } else {
        S_OK
    }
}

/// Which device is the usual one.
extern "system" fn device_id(_wanted: u64, _target: u64) -> i32 {
    NO_DRIVER
}

extern "system" fn can_unload() -> i32 {
    S_OK
}

unsafe extern "system" fn class_object(_class: u64, _interface: u64, target: *mut u64) -> i32 {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *target = 0 };
    }
    CLASS_NOT_AVAILABLE
}

comun::numbered! {
    DirectSoundCreate: create = 1;
    DirectSoundEnumerateA: enumerate = 2;
    DirectSoundEnumerateW: enumerate = 3;
    DllCanUnloadNow: can_unload = 4;
    DllGetClassObject: class_object = 5;
    DirectSoundCaptureCreate: create = 6;
    DirectSoundCaptureEnumerateA: enumerate = 7;
    DirectSoundCaptureEnumerateW: enumerate = 8;
    GetDeviceID: device_id = 9;
    DirectSoundFullDuplexCreate: create_both = 10;
    DirectSoundCreate8: create = 11;
    DirectSoundCaptureCreate8: create = 12;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dsound(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
