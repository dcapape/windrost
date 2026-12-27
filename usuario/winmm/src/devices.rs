//! Tarjetas de sonido, instrumentos, mezcladores y mandos. No hay ninguno: no se abre nada, y
//! lo que se pida sobre uno abierto no vale.

use crate::text::{give, give_narrow};
use core::ptr;

const BAD_DEVICE: u32 = 2;
const INVALID_HANDLE: u32 = 5;
const NO_DRIVER: u32 = 6;
const BAD_ERROR: u32 = 9;
const INVALID_PARAMETER: u32 = 11;

macro_rules! answer {
    ($answer:ident: $($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> u32 {
            $answer
        }
    )* };
}

const NONE: u32 = 0;
answer! { NONE: midiInGetNumDevs(); midiOutGetNumDevs(); mixerGetNumDevs(); auxGetNumDevs(); }

answer! {
    INVALID_HANDLE:
    waveOutClose(u64);
    waveOutPrepareHeader(u64, u64, u32);
    waveOutUnprepareHeader(u64, u64, u32);
    waveOutWrite(u64, u64, u32);
    waveOutReset(u64);
    waveOutPause(u64);
    waveOutRestart(u64);
    waveOutBreakLoop(u64);
    waveOutGetPosition(u64, u64, u32);
    waveOutGetVolume(u64, u64);
    waveOutSetVolume(u64, u32);
    waveOutGetPitch(u64, u64);
    waveOutSetPitch(u64, u32);
    waveOutGetPlaybackRate(u64, u64);
    waveOutSetPlaybackRate(u64, u32);
    waveOutGetID(u64, u64);
    waveInClose(u64);
    waveInPrepareHeader(u64, u64, u32);
    waveInUnprepareHeader(u64, u64, u32);
    waveInAddBuffer(u64, u64, u32);
    waveInStart(u64);
    waveInStop(u64);
    waveInReset(u64);
    waveInGetPosition(u64, u64, u32);
    waveInGetID(u64, u64);
    midiInClose(u64);
    midiInPrepareHeader(u64, u64, u32);
    midiInUnprepareHeader(u64, u64, u32);
    midiInAddBuffer(u64, u64, u32);
    midiInStart(u64);
    midiInStop(u64);
    midiInReset(u64);
    midiInGetID(u64, u64);
    midiOutClose(u64);
    midiOutPrepareHeader(u64, u64, u32);
    midiOutUnprepareHeader(u64, u64, u32);
    midiOutShortMsg(u64, u32);
    midiOutLongMsg(u64, u64, u32);
    midiOutReset(u64);
    midiOutGetVolume(u64, u64);
    midiOutSetVolume(u64, u32);
    midiOutGetID(u64, u64);
    midiConnect(u64, u64, u64);
    midiDisconnect(u64, u64, u64);
    midiStreamClose(u64);
    midiStreamOut(u64, u64, u32);
    midiStreamPause(u64);
    midiStreamRestart(u64);
    midiStreamStop(u64);
    midiStreamPosition(u64, u64, u32);
    midiStreamProperty(u64, u64, u32);
    mixerClose(u64);
}

answer! {
    BAD_DEVICE:
    waveOutGetDevCapsW(u64, u64, u32);
    waveOutGetDevCapsA(u64, u64, u32);
    waveInGetDevCapsW(u64, u64, u32);
    waveInGetDevCapsA(u64, u64, u32);
    midiInGetDevCapsW(u64, u64, u32);
    midiInGetDevCapsA(u64, u64, u32);
    midiOutGetDevCapsW(u64, u64, u32);
    midiOutGetDevCapsA(u64, u64, u32);
    mixerGetDevCapsW(u64, u64, u32);
    mixerGetDevCapsA(u64, u64, u32);
    mixerGetLineInfoW(u64, u64, u32);
    mixerGetLineInfoA(u64, u64, u32);
    mixerGetLineControlsW(u64, u64, u32);
    mixerGetLineControlsA(u64, u64, u32);
    mixerGetControlDetailsW(u64, u64, u32);
    mixerGetControlDetailsA(u64, u64, u32);
    mixerSetControlDetails(u64, u64, u32);
    mixerGetID(u64, u64, u32);
    auxGetDevCapsW(u64, u64, u32);
    auxGetDevCapsA(u64, u64, u32);
    auxGetVolume(u32, u64);
    auxSetVolume(u32, u32);
}

// Los mensajes para el controlador, que no está.
answer! {
    NO_DRIVER:
    waveOutMessage(u64, u32, u64, u64);
    waveInMessage(u64, u32, u64, u64);
    midiOutMessage(u64, u32, u64, u64);
    midiInMessage(u64, u32, u64, u64);
    mixerMessage(u64, u32, u64, u64);
    auxOutMessage(u32, u32, u64, u64);
}

/// Deja sin identificador a quien quería abrir algo.
unsafe fn open(target: *mut u64) -> u32 {
    // SAFETY: lo garantiza quien llama.
    if let Some(target) = unsafe { target.as_mut() } {
        *target = 0;
    }
    BAD_DEVICE
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInOpen(
    _target: u64,
    _number: u32,
    format: u64,
    _callback: u64,
    _instance: u64,
    _flags: u32,
) -> u32 {
    if format == 0 {
        INVALID_PARAMETER
    } else {
        BAD_DEVICE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInOpen(target: *mut u64, _: u32, _: u64, _: u64, _: u32) -> u32 {
    unsafe { open(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiOutOpen(target: *mut u64, _: u32, _: u64, _: u64, _: u32) -> u32 {
    unsafe { open(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiStreamOpen(
    target: *mut u64,
    _: u64,
    _: u32,
    _: u64,
    _: u64,
    _: u32,
) -> u32 {
    unsafe { open(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerOpen(target: *mut u64, _: u32, _: u64, _: u64, _: u32) -> u32 {
    unsafe { open(target) }
}

// Textos de los errores.

fn describe(error: u32) -> Option<&'static str> {
    Some(match error {
        0 => "The specified command was carried out.",
        1 => "Undefined external error.",
        2 => "A device ID has been used that is out of range for your system.",
        3 => "The driver was not enabled.",
        4 => "The specified device is already in use. Wait until it is free, and then try again.",
        5 => "The specified device handle is invalid.",
        6 => "There is no driver installed on your system.",
        7 => "There is not enough memory available for this task.",
        8 => "This function is not supported.",
        9 => "An error number was specified that is not defined in the system.",
        10 => "An invalid flag was passed to a system function.",
        11 => "An invalid parameter was passed to a system function.",
        32 => "The specified format is not supported or cannot be translated.",
        33 => "Cannot perform this operation while media data is still playing.",
        34 => "The wave header was not prepared.",
        64 => "The MIDI header was not prepared.",
        65 => "Cannot perform this operation while media data is still playing.",
        _ => return None,
    })
}

macro_rules! error_texts {
    ($($wide:ident $narrow:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(error: u32, target: *mut u16, size: u32) -> u32 {
            let Some(text) = describe(error) else {
                return BAD_ERROR;
            };
            // SAFETY: lo garantiza quien llama.
            unsafe { give(text, target, size) };
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $narrow(error: u32, target: *mut u8, size: u32) -> u32 {
            let Some(text) = describe(error) else {
                return BAD_ERROR;
            };
            // SAFETY: lo garantiza quien llama.
            unsafe { give_narrow(text, target, size) };
            0
        }
    )* };
}

error_texts! {
    waveOutGetErrorTextW waveOutGetErrorTextA;
    waveInGetErrorTextW waveInGetErrorTextA;
    midiOutGetErrorTextW midiOutGetErrorTextA;
    midiInGetErrorTextW midiInGetErrorTextA;
}

// Mandos: hay sitio para dieciséis, y ninguno está enchufado.

const JOYSTICKS: u32 = 16;
const JOYSTICK_PARAMETER: u32 = 165;
const UNPLUGGED: u32 = 167;

#[unsafe(no_mangle)]
pub extern "system" fn joyGetNumDevs() -> u32 {
    JOYSTICKS
}

fn joystick(number: u32, target: u64) -> u32 {
    match number < JOYSTICKS && target != 0 {
        true => UNPLUGGED,
        false => JOYSTICK_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn joyGetPos(number: u32, target: u64) -> u32 {
    joystick(number, target)
}

#[unsafe(no_mangle)]
pub extern "system" fn joyGetPosEx(number: u32, target: u64) -> u32 {
    joystick(number, target)
}

answer! {
    JOYSTICK_PARAMETER:
    joyGetDevCapsW(u64, u64, u32);
    joyGetDevCapsA(u64, u64, u32);
}

#[unsafe(no_mangle)]
pub extern "system" fn joySetCapture(_window: u64, number: u32, _: u32, _: i32) -> u32 {
    joystick(number, 1)
}

#[unsafe(no_mangle)]
pub extern "system" fn joyReleaseCapture(number: u32) -> u32 {
    joystick(number, 1)
}

#[unsafe(no_mangle)]
pub extern "system" fn joyGetThreshold(number: u32, target: u64) -> u32 {
    joystick(number, target)
}

#[unsafe(no_mangle)]
pub extern "system" fn joySetThreshold(number: u32, _: u32) -> u32 {
    joystick(number, 1)
}

// Controladores.

#[unsafe(no_mangle)]
pub extern "system" fn OpenDriver(_name: u64, _section: u64, _parameter: u64) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseDriver(_driver: u64, _: u64, _: u64) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SendDriverMessage(_driver: u64, _: u32, _: u64, _: u64) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DrvGetModuleHandle(_driver: u64) -> u64 {
    0
}

/// Lo que contesta a los mensajes corrientes un controlador que no tiene nada que decir.
#[unsafe(no_mangle)]
pub extern "system" fn DefDriverProc(_: u64, _: u64, message: u32, _: u64, _: u64) -> u64 {
    // Cargarse, activarse, desactivarse e instalarse.
    matches!(message, 1 | 2 | 5 | 6 | 9) as u64
}

// Órdenes del reproductor.

const MCI_INVALID_DEVICE: u32 = 257;
const MCI_CANNOT_LOAD: u32 = 266;

fn command(message: u32) -> u32 {
    const OPEN: u32 = 0x803;
    match message {
        OPEN => MCI_CANNOT_LOAD,
        _ => MCI_INVALID_DEVICE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn mciSendCommandW(_device: u32, message: u32, _: u64, _: u64) -> u32 {
    command(message)
}

#[unsafe(no_mangle)]
pub extern "system" fn mciSendCommandA(_device: u32, message: u32, _: u64, _: u64) -> u32 {
    command(message)
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetDeviceIDW(_name: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetDeviceIDA(_name: u64) -> u32 {
    0
}

fn describe_command(error: u32) -> Option<&'static str> {
    Some(match error {
        257 => "Invalid MCI device ID. Use the ID returned when opening the MCI device.",
        263 => "The specified device is not open or is not recognized by MCI.",
        266 => "Cannot load the specified device driver.",
        267 => "The driver cannot recognize the specified command.",
        292 => "The specified command requires an alias, file, driver, or device name.",
        error => return describe(error),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciGetErrorStringW(error: u32, target: *mut u16, size: u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    describe_command(error).map_or(0, |text| unsafe {
        give(text, target, size);
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciGetErrorStringA(error: u32, target: *mut u8, size: u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    describe_command(error).map_or(0, |text| unsafe {
        give_narrow(text, target, size);
        1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciSendStringA(
    command: *const u8,
    answer: *mut u8,
    size: u32,
    window: u64,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !answer.is_null() && size > 0 {
            *answer = 0;
        }
        let wide = crate::text::wide(command);
        let command = match command.is_null() {
            true => ptr::null(),
            false => wide.as_ptr(),
        };
        crate::mciSendStringW(command, ptr::null_mut(), 0, window)
    }
}
