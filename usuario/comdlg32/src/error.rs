//! Por qué ha fallado el último cuadro de cada hilo (`CommDlgExtendedError`).

use crate::native::GetCurrentThreadId;
use alloc::vec::Vec;
use comun::user::Lock;

pub const STRUCT_SIZE: u32 = 0x1;
pub const DIALOG_FAILURE: u32 = 0xFFFF;
pub const NO_DEFAULT_PRINTER: u32 = 0x1008;
pub const NO_FONTS: u32 = 0x2001;
pub const INVALID_NAME: u32 = 0x3002;
pub const BUFFER_TOO_SMALL: u32 = 0x3003;
pub const NO_BUFFER: u32 = 0x4001;

/// El hilo y su error. Solo están los que han fallado.
static ERRORS: Lock<Vec<(u32, u32)>> = Lock::new(Vec::new());

pub fn set(error: u32) {
    // SAFETY: solo lee un número.
    let thread = unsafe { GetCurrentThreadId() };
    let mut errors = ERRORS.lock();
    errors.retain(|&(other, _)| other != thread);
    if error != 0 {
        errors.push((thread, error));
    }
}

/// Deja el error y devuelve lo que devuelve un cuadro que falla.
pub fn fail(error: u32) -> i32 {
    set(error);
    0
}

pub extern "system" fn CommDlgExtendedError() -> u32 {
    // SAFETY: solo lee un número.
    let thread = unsafe { GetCurrentThreadId() };
    let errors = ERRORS.lock();
    let own = errors.iter().find(|&&(other, _)| other == thread);
    own.map_or(0, |&(_, error)| error)
}
