//! Catalogs (`CryptCATAdmin*`, from `wintrust.dll`): signed lists of files that Windows uses for
//! its own. Here there are none to look in: a program can give its own to `WinVerifyTrust`.

use crate::layout::give;
use crate::{Bool, error, file, finish, hash, signed};
use alloc::boxed::Box;

const NOT_FOUND: u32 = 1168;

/// What is behind an `HCATADMIN`: what the files are hashed with.
pub struct Administrator(u32);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminAcquireContext(
    target: *mut *mut Administrator,
    _system: u64,
    _flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { CryptCATAdminAcquireContext2(target, 0, core::ptr::null(), 0, 0) }
}

/// The hash is given by its name: without one it is SHA-1.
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
    // SAFETY: the caller guarantees it.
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
    // SAFETY: it is from `CryptCATAdminAcquireContext2`, and is not used any more.
    drop(unsafe { Box::from_raw(administrator) });
    finish(Ok(()))
}

/// Of a program, the hash that is signed; of anything else, that of the whole file.
unsafe fn digest(algorithm: u32, handle: u64, size: *mut u32, target: *mut u8) -> Bool {
    // SAFETY: the caller guarantees it.
    let Some(data) = (unsafe { file::read_open(handle) }) else {
        return finish(Err(error::INVALID_PARAMETER));
    };
    let digest = match signed::embedded(&data) {
        Some(Some(program)) => hash::of(algorithm, &program.hashed),
        Some(None) => hash::of(algorithm, &signed::unsigned_parts(&data)),
        None => hash::of(algorithm, &[&data]),
    };
    // SAFETY: same as above.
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
    // SAFETY: the caller guarantees it.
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
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(administrator) = administrator.as_ref() else {
            return finish(Err(error::INVALID_PARAMETER));
        };
        digest(administrator.0, handle, size, target)
    }
}

/// Which one a file is in: none.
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
