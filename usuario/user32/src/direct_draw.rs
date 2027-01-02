//! The functions of `ddraw.dll`, which the loader looks for here. There is no DirectDraw: whoever asks for
//! it is told so, in the way that the cards that did not have it did, and can look at which displays there
//! are.

use crate::Bool;
use alloc::vec::Vec;
use core::ffi::CStr;

const OK: u32 = 0;
const INVALID_PARAMETERS: u32 = 0x8007_0057;
/// `DDERR_NODIRECTDRAWSUPPORT`.
const NOT_SUPPORTED: u32 = 0x8876_00DE;

/// What each display is told to: its identifier, which the main one does not have, its two names, what the
/// program gave and, in the newer functions, the monitor.
type Told<T> = unsafe extern "system" fn(u64, *const T, *const T, u64, u64) -> Bool;

const NAMES: [&CStr; 2] = [c"Primary Display Driver", c"display"];

unsafe fn tell(told: Option<Told<u8>>, context: u64) -> u32 {
    let Some(told) = told else {
        return INVALID_PARAMETERS;
    };
    let [description, name] = NAMES.map(|name| name.as_ptr().cast());
    // SAFETY: the texts last forever, and the function is the program's.
    unsafe { told(0, description, name, context, 0) };
    OK
}

unsafe fn tell_wide(told: Option<Told<u16>>, context: u64) -> u32 {
    let Some(told) = told else {
        return INVALID_PARAMETERS;
    };
    let names = NAMES.map(|name| {
        let units = name.to_bytes_with_nul().iter();
        units.map(|&unit| unit.into()).collect::<Vec<u16>>()
    });
    // SAFETY: the texts are valid during the call, and the function is the program's.
    unsafe { told(0, names[0].as_ptr(), names[1].as_ptr(), context, 0) };
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawEnumerateA(told: Option<Told<u8>>, context: u64) -> u32 {
    unsafe { tell(told, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawEnumerateW(told: Option<Told<u16>>, context: u64) -> u32 {
    unsafe { tell_wide(told, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawEnumerateExA(
    told: Option<Told<u8>>,
    context: u64,
    _flags: u32,
) -> u32 {
    unsafe { tell(told, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawEnumerateExW(
    told: Option<Told<u16>>,
    context: u64,
    _flags: u32,
) -> u32 {
    unsafe { tell_wide(told, context) }
}

unsafe fn none(target: *mut u64) -> u32 {
    if target.is_null() {
        return INVALID_PARAMETERS;
    }
    unsafe { *target = 0 };
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawCreate(_which: u64, target: *mut u64, _outer: u64) -> u32 {
    unsafe { none(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawCreateEx(
    _which: u64,
    target: *mut u64,
    _interface: u64,
    _outer: u64,
) -> u32 {
    unsafe { none(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectDrawCreateClipper(
    _flags: u32,
    target: *mut u64,
    _outer: u64,
) -> u32 {
    unsafe { none(target) }
}
