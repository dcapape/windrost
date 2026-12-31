//! The command with which a program wants to be reopened if it closes abruptly. In windrost nobody
//! does it yet: it is only kept for whoever asks.

use crate::text::{copy_text, wide};
use alloc::vec::Vec;
use comun::nt::CURRENT_PROCESS;
use comun::user::Lock;

/// The results are `HRESULT`.
const S_OK: i32 = 0;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_NOT_FOUND: i32 = 0x8007_0490_u32 as i32;
const E_INSUFFICIENT_BUFFER: i32 = 0x8007_007A_u32 as i32;

struct Restart {
    command: Vec<u16>,
    flags: u32,
}

static RESTART: Lock<Option<Restart>> = Lock::new(None);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterApplicationRestart(command: *const u16, flags: u32) -> i32 {
    /// Counting the null.
    const MAXIMUM: usize = 1024;
    let command = unsafe { wide(command) };
    if command.len() >= MAXIMUM {
        return E_INVALIDARG;
    }
    *RESTART.lock() = Some(Restart {
        command: command.to_vec(),
        flags,
    });
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterApplicationRestart() -> i32 {
    *RESTART.lock() = None;
    S_OK
}

/// Only what concerns the process itself is known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetApplicationRestartSettings(
    process: u64,
    command: *mut u16,
    size: *mut u32,
    flags: *mut u32,
) -> i32 {
    let restart = RESTART.lock();
    let own = process == CURRENT_PROCESS
        || crate::process::GetProcessId(process) == crate::process::GetCurrentProcessId();
    let Some(restart) = restart.as_ref().filter(|_| own) else {
        if let Some(size) = unsafe { size.as_mut() } {
            *size = 0;
        }
        return E_NOT_FOUND;
    };
    if let Some(flags) = unsafe { flags.as_mut() } {
        *flags = restart.flags;
    }
    let Some(size) = (unsafe { size.as_mut() }) else {
        return if command.is_null() {
            S_OK
        } else {
            E_INVALIDARG
        };
    };
    let needed = restart.command.len() as u32 + 1;
    let room = core::mem::replace(size, needed);
    if command.is_null() {
        return S_OK;
    }
    if room < needed {
        return E_INSUFFICIENT_BUFFER;
    }
    unsafe { copy_text(&restart.command, command, room) };
    S_OK
}
