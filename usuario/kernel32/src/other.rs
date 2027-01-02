//! Small functions of other Windows DLLs that windrost gathers in this one: `advapi32`, `userenv` and
//! `bcryptprimitives`. Also what cannot be done yet and programs know may fail.

use crate::text::{collect, copy_text, pointer, to_wide, wide};
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;
use comun::nt::Status;
use core::ptr;

/// Randomness from `bcryptprimitives`, which is where Rust gets it from.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessPrng(buffer: *mut u8, length: usize) -> Bool {
    unsafe { comun::random::fill(core::slice::from_raw_parts_mut(buffer, length)) };
    TRUE
}

/// And with those of the old encryption library, of which there is only this.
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

/// Copies a text with the `advapi32` convention: the size comes in and goes out through `size`,
/// counting the null.
pub unsafe fn copy_sized<T: Copy + Default>(text: &[T], buffer: *mut T, size: *mut u32) -> Bool {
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

/// Where the folders of the users are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfilesDirectoryW(buffer: *mut u16, size: *mut u32) -> Bool {
    let path: Vec<u16> = r"C:\Users".encode_utf16().collect();
    unsafe { copy_sized(&path, buffer, size) }
}

/// Change notifications and others.
macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::NOT_SUPPORTED)
        }
    )* };
}

unsupported! {
    OpenFileById
    SetComputerNameExW
    GetSystemFirmwareTable
    GetProcessInformation GetProcessDEPPolicy GetProcessMitigationPolicy
    ImpersonateAnonymousToken
}

/// Whether it is a 32-bit program.
fn is_translated(process: u64) -> Result<bool, Status> {
    const WOW64_INFORMATION: u32 = 26;
    let mut block = 0u64;
    // SAFETY: the block is valid during the call.
    let status = unsafe {
        crate::native::NtQueryInformationProcess(
            process,
            WOW64_INFORMATION,
            (&raw mut block).cast(),
            size_of::<u64>() as u32,
            core::ptr::null_mut(),
        )
    };
    status.ok().map(|_| block != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64Process(process: u64, result: *mut Bool) -> Bool {
    match is_translated(process) {
        Ok(translated) => {
            unsafe { *result = translated as Bool };
            TRUE
        }
        Err(status) => crate::finish(Err(status)),
    }
}

/// The machine is always x86-64. Its programs are too, or 32-bit ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64Process2(
    process: u64,
    translated: *mut u16,
    native: *mut u16,
) -> Bool {
    const NOT_TRANSLATED: u16 = 0;
    const I386: u16 = 0x14C;
    const AMD64: u16 = 0x8664;
    if translated.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let kind = match is_translated(process) {
        Ok(true) => I386,
        Ok(false) => NOT_TRANSLATED,
        Err(status) => return crate::finish(Err(status)),
    };
    unsafe {
        *translated = kind;
        if !native.is_null() {
            *native = AMD64;
        }
    }
    TRUE
}

/// The same as in Windows: the kernel leaves it in the limit of a segment, which can be read
/// without calling it. It can change at any time.
#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessorNumber() -> u32 {
    let number: u32;
    // SAFETY: it only reads the size of the segment, which always exists.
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

// --- Rutas ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFullPathNameA(
    path: *const u8,
    size: u32,
    buffer: *mut u8,
    file_part: *mut *mut u8,
) -> u32 {
    let path = unsafe { to_wide(path) };
    // SAFETY: the path ends in a null and `collect` gives more than enough room.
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
    // SAFETY: same as above.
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

/// Here short and long names are the same.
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
    path: *const u8,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> Bool {
    unsafe { crate::volume::GetDiskFreeSpaceExW(pointer(&to_wide(path)), available, total, free) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceA(
    path: *const u8,
    sectors_per_unit: *mut u32,
    sector: *mut u32,
    free: *mut u32,
    total: *mut u32,
) -> Bool {
    unsafe {
        crate::volume::GetDiskFreeSpaceW(
            pointer(&to_wide(path)),
            sectors_per_unit,
            sector,
            free,
            total,
        )
    }
}

/// `number * numerator / denominator` without overflowing along the way, rounded.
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
