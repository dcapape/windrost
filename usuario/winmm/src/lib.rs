//! `winmm.dll` de mi-os: la hora en milisegundos, los avisos periódicos (`timer`) y el
//! sonido, que contesta como un Windows sin tarjeta.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod timer;

use core::ptr;

comun::runtime!();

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

/// No existe la tarjeta pedida, ni hay una por defecto.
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

/// Sin sonido, callarse sí se puede: es lo que se pide sin nombre.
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

/// Órdenes de texto como `open musica.mp3 alias m`. No hay controladores, así que no se
/// abre nada, y las demás órdenes van a algo que no está abierto.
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
    // SAFETY: lo garantiza quien llama.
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
        // Ya está todo cerrado.
        (Some(order), Some(device)) if is(order, "close") && is(device, "all") => 0,
        _ => INVALID_DEVICE_NAME,
    }
}

// --- Vídeo (`mfplat.dll`) ---

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

/// Media Foundation, que en mi-os no está: como en las ediciones de Windows sin ella.
#[unsafe(no_mangle)]
pub extern "system" fn MFStartup(_version: u32, _flags: u32) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn MFShutdown() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAttributes(target: *mut u64, _count: u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateDXGIDeviceManager(token: *mut u32, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { (*token, *target) = (0, 0) };
    E_NOTIMPL
}
