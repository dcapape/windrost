//! Los catálogos (`CryptCATAdmin*`, de `wintrust.dll`): listas firmadas de archivos que
//! Windows usa para los suyos. Aquí no hay ninguna.

use crate::layout::give;
use crate::{Bool, error, file, finish, hash, signed};
use alloc::boxed::Box;

const NOT_FOUND: u32 = 1168;

/// Lo que hay detrás de un `HCATADMIN`: con qué se resumen los archivos.
pub struct Administrator(u32);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminAcquireContext(
    target: *mut *mut Administrator,
    _system: u64,
    _flags: u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { CryptCATAdminAcquireContext2(target, 0, core::ptr::null(), 0, 0) }
}

/// El resumen se dice por su nombre: sin él es SHA-1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminAcquireContext2(
    target: *mut *mut Administrator,
    _system: u64,
    algorithm: *const u16,
    _policy: u64,
    _flags: u32,
) -> Bool {
    if target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut number = hash::SHA1;
        if !algorithm.is_null() {
            let length = (0..).take_while(|&at| *algorithm.add(at) != 0).count();
            let name = core::slice::from_raw_parts(algorithm, length);
            number = match () {
                _ if crate::ansi_wide::same(name, "SHA1") => hash::SHA1,
                _ if crate::ansi_wide::same(name, "SHA256") => hash::SHA256,
                _ => return finish(Err(error::BAD_ALGORITHM)),
            };
        }
        *target = Box::into_raw(Box::new(Administrator(number)));
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminReleaseContext(
    administrator: *mut Administrator,
    _flags: u32,
) -> Bool {
    if administrator.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: es de `CryptCATAdminAcquireContext2`, y no se usa más.
    drop(unsafe { Box::from_raw(administrator) });
    finish(Ok(()))
}

/// De un programa, el resumen que se firma; de lo demás, el del archivo entero.
unsafe fn digest(algorithm: u32, handle: u64, size: *mut u32, target: *mut u8) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let Some(data) = (unsafe { file::read_open(handle) }) else {
        return finish(Err(error::INVALID_PARAMETER));
    };
    let digest = match signed::embedded(&data) {
        Some(Some(program)) => hash::of(algorithm, &program.hashed),
        Some(None) => hash::of(algorithm, &signed::unsigned_parts(&data)),
        None => hash::of(algorithm, &[&data]),
    };
    // SAFETY: igual que arriba.
    finish(match unsafe { give(&digest, target, size) } {
        Err(error::MORE_DATA) => Err(INSUFFICIENT_BUFFER),
        Ok(()) if target.is_null() => Err(INSUFFICIENT_BUFFER),
        other => other,
    })
}

const INSUFFICIENT_BUFFER: u32 = 122;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminCalcHashFromFileHandle(
    handle: u64,
    size: *mut u32,
    target: *mut u8,
    _flags: u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { digest(hash::SHA1, handle, size, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminCalcHashFromFileHandle2(
    administrator: *const Administrator,
    handle: u64,
    size: *mut u32,
    target: *mut u8,
    _flags: u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(administrator) = administrator.as_ref() else {
            return finish(Err(error::INVALID_PARAMETER));
        };
        digest(administrator.0, handle, size, target)
    }
}

/// En cuál está un archivo: en ninguno.
#[unsafe(no_mangle)]
pub extern "system" fn CryptCATAdminEnumCatalogFromHash(
    _administrator: u64,
    _hash: u64,
    _size: u32,
    _flags: u32,
    _previous: u64,
) -> u64 {
    finish(Err(NOT_FOUND));
    0
}

macro_rules! no_catalogs {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            finish(Err(error::INVALID_PARAMETER))
        }
    )* };
}

no_catalogs! { CryptCATAdminReleaseCatalogContext CryptCATCatalogInfoFromContext }
