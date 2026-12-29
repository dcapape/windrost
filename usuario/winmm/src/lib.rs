//! `winmm.dll` of mi-os: the time in milliseconds, the periodic notifications (`timer`) and sound,
//! which answers like a Windows without a sound card.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod codecs;
mod devices;
mod foundation;
mod leftover;
mod media;
mod pieces;
mod text;
mod timer;

use core::ptr;

comun::runtime!();

/// `MMSYSERR_INVALHANDLE`.
const INVALID_HANDLE: u32 = 5;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_winmm(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

// --- Sonido ---

#[unsafe(no_mangle)]
pub extern "system" fn waveOutGetNumDevs() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetNumDevs() -> u32 {
    0
}

/// The requested card does not exist, nor is there a default one.
#[unsafe(no_mangle)]
pub extern "system" fn waveOutOpen(
    _device: u64,
    _number: u32,
    format: u64,
    _callback: u64,
    _instance: u64,
    _flags: u32,
) -> u32 {
    const BAD_DEVICE: u32 = 2;
    const INVALID_PARAMETER: u32 = 11;
    if format == 0 {
        INVALID_PARAMETER
    } else {
        BAD_DEVICE
    }
}

/// Without sound, going silent is possible: it is what is requested without a name.
fn play(sound: u64) -> i32 {
    (sound == 0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn PlaySoundW(sound: u64, _module: u64, _flags: u32) -> i32 {
    play(sound)
}

#[unsafe(no_mangle)]
pub extern "system" fn PlaySoundA(sound: u64, _module: u64, _flags: u32) -> i32 {
    play(sound)
}

#[unsafe(no_mangle)]
pub extern "system" fn sndPlaySoundW(sound: u64, _flags: u32) -> i32 {
    play(sound)
}

#[unsafe(no_mangle)]
pub extern "system" fn sndPlaySoundA(sound: u64, _flags: u32) -> i32 {
    play(sound)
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
