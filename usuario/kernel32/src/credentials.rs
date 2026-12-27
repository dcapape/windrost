//! Las contraseñas guardadas de `advapi32`. mi-os no tiene dónde guardarlas a salvo, así que
//! no hay ninguna, y guardar una falla.

use crate::memory::LocalFree;
use crate::{Bool, error, fail};

/// `ERROR_NO_SUCH_LOGON_SESSION`: lo que da Windows a quien no tiene almacén.
const NO_STORE: u32 = 1312;

#[unsafe(no_mangle)]
pub extern "system" fn CredWriteW(_credential: u64, _flags: u32) -> Bool {
    fail(NO_STORE)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredReadW(
    _name: *const u16,
    _kind: u32,
    _flags: u32,
    target: *mut u64,
) -> Bool {
    unsafe { *target = 0 };
    fail(error::NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn CredDeleteW(_name: *const u16, _kind: u32, _flags: u32) -> Bool {
    fail(error::NOT_FOUND)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredEnumerateW(
    _filter: *const u16,
    _flags: u32,
    count: *mut u32,
    target: *mut u64,
) -> Bool {
    unsafe { (*count, *target) = (0, 0) };
    fail(error::NOT_FOUND)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredFree(block: *mut u8) {
    unsafe { LocalFree(block) };
}
