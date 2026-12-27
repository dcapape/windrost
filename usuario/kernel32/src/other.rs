//! Funciones pequeñas de otras DLL de Windows que mi-os reúne en esta: `advapi32`,
//! `userenv` y `bcryptprimitives`. También lo que aún no se puede hacer y los
//! programas saben que puede fallar.

use crate::text::{collect, copy_text, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::vec::Vec;
use core::ptr;

/// Azar de `bcryptprimitives`, que es de donde lo saca Rust.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessPrng(buffer: *mut u8, length: usize) -> Bool {
    unsafe { comun::random::fill(core::slice::from_raw_parts_mut(buffer, length)) };
    TRUE
}

/// La misma, con el nombre de `bcrypt`. Devuelve un `NTSTATUS`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenRandom(
    _algorithm: u64,
    buffer: *mut u8,
    length: u32,
    _flags: u32,
) -> u32 {
    unsafe { ProcessPrng(buffer, length as usize) };
    0
}

/// Y con los de la biblioteca de cifrado antigua, de la que solo hay esto.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGenRandom(_provider: u64, length: u32, buffer: *mut u8) -> Bool {
    unsafe { ProcessPrng(buffer, length as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptAcquireContextW(
    provider: *mut u64,
    _container: u64,
    _name: u64,
    _kind: u32,
    _flags: u32,
) -> Bool {
    unsafe { *provider = 1 };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptAcquireContextA(
    provider: *mut u64,
    container: u64,
    name: u64,
    kind: u32,
    flags: u32,
) -> Bool {
    unsafe { CryptAcquireContextW(provider, container, name, kind, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptReleaseContext(_provider: u64, _flags: u32) -> Bool {
    TRUE
}

/// Copia un texto con el convenio de `advapi32`: el tamaño entra y sale por
/// `size`, contando el nulo.
unsafe fn copy_sized<T: Copy + Default>(text: &[T], buffer: *mut T, size: *mut u32) -> Bool {
    let needed = text.len() as u32 + 1;
    unsafe {
        if buffer.is_null() || *size < needed {
            *size = needed;
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *size = needed;
        copy_text(text, buffer, needed);
    }
    TRUE
}

pub const USER: &str = "usuario";

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameW(buffer: *mut u16, size: *mut u32) -> Bool {
    unsafe { copy_sized(&USER.encode_utf16().collect::<Vec<_>>(), buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameA(buffer: *mut u8, size: *mut u32) -> Bool {
    unsafe { copy_sized(USER.as_bytes(), buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserProfileDirectoryW(
    _token: u64,
    buffer: *mut u16,
    size: *mut u32,
) -> Bool {
    let path = alloc::format!(r"C:\Users\{USER}");
    unsafe { copy_sized(&path.encode_utf16().collect::<Vec<_>>(), buffer, size) }
}

/// Donde están las carpetas de los usuarios.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfilesDirectoryW(buffer: *mut u16, size: *mut u32) -> Bool {
    let path: Vec<u16> = r"C:\Users".encode_utf16().collect();
    unsafe { copy_sized(&path, buffer, size) }
}

/// Avisos de cambios y otras.
macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::NOT_SUPPORTED)
        }
    )* };
}

unsupported! {
    ReadDirectoryChangesW OpenFileById
    SetSystemTime SetLocalTime SetComputerNameExW ReOpenFile GetLogicalProcessorInformationEx
    GetSystemFirmwareTable
    QueryThreadCycleTime
    GetProcessInformation GetProcessDEPPolicy GetProcessMitigationPolicy
    SetTokenInformation ImpersonateAnonymousToken
}

/// No hay programas de la tienda de Windows: ninguno es de un paquete.
macro_rules! no_package {
    ($($name:ident = $error:literal)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )* };
}

no_package! {
    GetPackageFullName = 15700
    GetCurrentPackageFullName = 15700
    GetPackagePathByFullName = 1168
    GetApplicationUserModelId = 15703
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64Process(_process: u64, result: *mut Bool) -> Bool {
    unsafe { *result = FALSE };
    TRUE
}

/// El equipo es siempre x86-64, y sus programas también: ninguno corre traducido.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64Process2(
    _process: u64,
    translated: *mut u16,
    native: *mut u16,
) -> Bool {
    const NOT_TRANSLATED: u16 = 0;
    const AMD64: u16 = 0x8664;
    if translated.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        *translated = NOT_TRANSLATED;
        if !native.is_null() {
            *native = AMD64;
        }
    }
    TRUE
}

/// Lo mismo que en Windows: el núcleo lo deja en el límite de un segmento, que se puede
/// leer sin llamarlo. Puede cambiar en cualquier momento.
#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessorNumber() -> u32 {
    let number: u32;
    // SAFETY: solo lee el tamaño del segmento, que siempre existe.
    unsafe {
        core::arch::asm!(
            "lsl {:e}, {:e}",
            out(reg) number,
            in(reg) comun::nt::PROCESSOR_SEGMENT,
            options(nomem, nostack),
        );
    }
    number
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaHighestNodeNumber(node: *mut u32) -> Bool {
    unsafe { *node = 0 };
    TRUE
}

/// La memoria nunca sale al disco, así que ya está fija.
#[unsafe(no_mangle)]
pub extern "system" fn VirtualLock(_address: u64, _size: usize) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualUnlock(_address: u64, _size: usize) -> Bool {
    TRUE
}

// --- Rutas ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFullPathNameA(
    path: *const u8,
    size: u32,
    buffer: *mut u8,
    file_part: *mut *mut u8,
) -> u32 {
    let path = unsafe { to_wide(path) };
    // SAFETY: la ruta acaba en nulo y `collect` da sitio de sobra.
    let full = collect(|size, target| unsafe {
        crate::file::GetFullPathNameW(path.as_ptr(), size, target, ptr::null_mut())
    });
    let Some(full) = full else {
        return 0;
    };
    let length = unsafe { copy_text(full.as_bytes(), buffer, size) };
    if !file_part.is_null() {
        let start = full.rfind('\\').map_or(0, |at| at + 1);
        let found = length < size && start < full.len();
        let part = if found {
            buffer.wrapping_add(start)
        } else {
            ptr::null_mut()
        };
        unsafe { *file_part = part };
    }
    length
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SearchPathA(
    folders: *const u8,
    name: *const u8,
    extension: *const u8,
    size: u32,
    buffer: *mut u8,
    file_part: *mut *mut u8,
) -> u32 {
    let (folders, name, extension) =
        unsafe { (to_wide(folders), to_wide(name), to_wide(extension)) };
    // SAFETY: igual que arriba.
    let found = collect(|size, target| unsafe {
        crate::process::SearchPathW(
            crate::text::pointer(&folders),
            crate::text::pointer(&name),
            crate::text::pointer(&extension),
            size,
            target,
            ptr::null_mut(),
        )
    });
    let Some(found) = found else {
        return 0;
    };
    let length = unsafe { copy_text(found.as_bytes(), buffer, size) };
    if !file_part.is_null() && length < size {
        let start = found.rfind('\\').map_or(0, |at| at + 1);
        unsafe { *file_part = buffer.add(start) };
    }
    length
}

/// Aquí los nombres cortos y los largos son el mismo.
unsafe fn same_name(path: *const u16, buffer: *mut u16, size: u32) -> u32 {
    unsafe {
        if crate::file::GetFileAttributesW(path) == u32::MAX {
            return 0;
        }
        copy_text(wide(path), buffer, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLongPathNameW(
    path: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    unsafe { same_name(path, buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetShortPathNameW(
    path: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    unsafe { same_name(path, buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceExA(
    _folder: *const u8,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> Bool {
    unsafe { crate::volume::GetDiskFreeSpaceExW(ptr::null(), available, total, free) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceA(
    _root: *const u8,
    sectors_per_unit: *mut u32,
    sector: *mut u32,
    free: *mut u32,
    total: *mut u32,
) -> Bool {
    unsafe { crate::volume::GetDiskFreeSpaceW(ptr::null(), sectors_per_unit, sector, free, total) }
}

/// `number * numerator / denominator` sin desbordarse por el camino, redondeado.
#[unsafe(no_mangle)]
pub extern "system" fn MulDiv(number: i32, numerator: i32, denominator: i32) -> i32 {
    const FAILED: i32 = -1;
    if denominator == 0 {
        return FAILED;
    }
    let product = number as i64 * numerator as i64;
    let divisor = denominator.unsigned_abs() as u64;
    let size = (product.unsigned_abs() + divisor / 2) / divisor;
    match i32::try_from(size) {
        Ok(size) if (product < 0) != (denominator < 0) => -size,
        Ok(size) => size,
        Err(_) => FAILED,
    }
}
