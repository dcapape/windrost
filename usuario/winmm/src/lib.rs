//! `winmm.dll` of mi-os: the time in milliseconds, the periodic notifications (`timer`) and playing
//! sound (`wave`). There is nothing to record with.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

#[path = "../../mmdevapi/src/convert.rs"]
mod convert;
#[path = "../../mmdevapi/src/stream.rs"]
mod stream;

mod codecs;
mod devices;
mod foundation;
mod leftover;
mod media;
mod pieces;
mod play;
mod text;
mod timer;
mod wave;

use core::ptr;

comun::runtime!();

/// `MMSYSERR_INVALHANDLE`.
const INVALID_HANDLE: u32 = 5;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_winmm(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetNumDevs() -> u32 {
    0
}

/// Text commands like `open musica.mp3 alias m`. There are no drivers, so nothing is opened, and
/// the other commands go to something that is not open.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciSendStringW(
    command: *const u16,
    answer: *mut u16,
    size: u32,
    _window: u64,
) -> u32 {
    const INVALID_DEVICE_NAME: u32 = 263;
    const CANNOT_LOAD_DRIVER: u32 = 266;
    const MISSING_COMMAND: u32 = 267;
    const MISSING_DEVICE_NAME: u32 = 292;
    // SAFETY: the caller guarantees it.
    let command = unsafe {
        if !answer.is_null() && size > 0 {
            *answer = 0;
        }
        match command.is_null() {
            true => &[][..],
            false => &*ptr::slice_from_raw_parts(command, comun::crt::wcslen(command)),
        }
    };
    let is = |word: &[u16], text: &str| {
        let word = char::decode_utf16(word.iter().copied()).map(|c| c.unwrap_or('\0'));
        word.map(|c| c.to_ascii_lowercase()).eq(text.chars())
    };
    let mut words = command.split(|&c| c == b' ' as u16 || c == b'\t' as u16);
    let mut next = || words.find(|word| !word.is_empty());
    match (next(), next()) {
        (None, _) => MISSING_COMMAND,
        (_, None) => MISSING_DEVICE_NAME,
        (Some(order), _) if is(order, "open") => CANNOT_LOAD_DRIVER,
        // Everything is already closed.
        (Some(order), Some(device)) if is(order, "close") && is(device, "all") => 0,
        _ => INVALID_DEVICE_NAME,
    }
}
