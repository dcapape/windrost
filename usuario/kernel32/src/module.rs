use crate::native::*;
use crate::text::{copy_text, pointer, to_wide, units, wide};
use crate::{Bool, FALSE, TRUE, error, fail, finish};
use alloc::string::String;
use comun::nt::{Status, UnicodeString};

// Documented positions of `PEB_LDR_DATA` and `LDR_DATA_TABLE_ENTRY`, seen from the in-memory module
// list.
const MEMORY_ORDER_LIST: u64 = 0x20;
const LINK_TO_BASE: u64 = 0x20;
const LINK_TO_FULL_NAME: u64 = 0x38;

unsafe fn unicode(name: *const u16) -> UnicodeString {
    let bytes = unsafe { wide(name) }.len() as u16 * 2;
    UnicodeString {
        length: bytes,
        maximum_length: bytes,
        buffer: name.cast_mut(),
    }
}

/// Leaves the error recorded and returns zero if something fails.
fn module_or_zero(status: Status, base: u64) -> u64 {
    if finish(status.ok().map(drop)) == FALSE {
        0
    } else {
        base
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleHandleW(name: *const u16) -> u64 {
    if name.is_null() {
        return unsafe { (*peb()).image_base };
    }
    let (none, mut base) = (core::ptr::null(), 0);
    let status = unsafe { LdrGetDllHandle(none, core::ptr::null(), &unicode(name), &mut base) };
    module_or_zero(status, base)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleHandleA(name: *const u8) -> u64 {
    unsafe { GetModuleHandleW(pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryW(name: *const u16) -> u64 {
    unsafe { LoadLibraryExW(name, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryA(name: *const u8) -> u64 {
    unsafe { LoadLibraryW(pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryExW(name: *const u16, _file: u64, flags: u32) -> u64 {
    const DONT_RESOLVE_DLL_REFERENCES: u32 = 1;
    const AS_DATAFILE: u32 = 2;
    const AS_IMAGE_RESOURCE: u32 = 0x20;
    const AS_DATAFILE_EXCLUSIVE: u32 = 0x40;
    /// What `ntdll` calls loading something without running any of its code.
    const AS_A_PROGRAM: u32 = 2;
    if name.is_null() {
        fail(error::INVALID_PARAMETER);
        return 0;
    }
    let only_to_read =
        DONT_RESOLVE_DLL_REFERENCES | AS_DATAFILE | AS_IMAGE_RESOURCE | AS_DATAFILE_EXCLUSIVE;
    let kind = if flags & only_to_read != 0 {
        AS_A_PROGRAM
    } else {
        0
    };
    let (none, mut base) = (core::ptr::null(), 0);
    let status = unsafe { LdrLoadDll(none, &kind, &unicode(name), &mut base) };
    module_or_zero(status, base)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryExA(name: *const u8, file: u64, flags: u32) -> u64 {
    unsafe { LoadLibraryExW(pointer(&to_wide(name)), file, flags) }
}

const FROM_ADDRESS: u32 = 4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleHandleExW(
    flags: u32,
    name: *const u16,
    module: *mut u64,
) -> Bool {
    let found = if flags & FROM_ADDRESS != 0 {
        let mut base = 0;
        let found = unsafe { RtlPcToFileHeader(name as u64, &mut base) };
        if found == 0 {
            finish(Err(Status::DLL_NOT_FOUND));
        }
        found
    } else {
        unsafe { GetModuleHandleW(name) }
    };
    unsafe { *module = found };
    (found != 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleHandleExA(
    flags: u32,
    name: *const u8,
    module: *mut u64,
) -> Bool {
    if flags & FROM_ADDRESS != 0 {
        return unsafe { GetModuleHandleExW(flags, name.cast(), module) };
    }
    unsafe { GetModuleHandleExW(flags, pointer(&to_wide(name)), module) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DisableThreadLibraryCalls(module: u64) -> Bool {
    // SAFETY: it has no requirements.
    crate::check(unsafe { LdrDisableThreadCalloutsForDll(module) })
}

/// One more folder in which to look for DLLs. With an empty one or nothing, as at the beginning.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDllDirectoryW(path: *const u16) -> Bool {
    // SAFETY: the text lasts as long as the call.
    crate::check(unsafe { LdrSetDllDirectory(&unicode(path)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDllDirectoryW(size: u32, buffer: *mut u16) -> u32 {
    let mut found = [0; 0x400];
    let mut string = UnicodeString {
        length: 0,
        maximum_length: size_of_val(&found) as u16,
        buffer: found.as_mut_ptr(),
    };
    unsafe {
        LdrGetDllDirectory(&mut string);
        copy_text(units(&string), buffer, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDllDirectoryA(size: u32, buffer: *mut u8) -> u32 {
    // SAFETY: `collect` gives more than enough room. Without a folder there is nothing to copy.
    let found = crate::text::collect(|size, target| unsafe { GetDllDirectoryW(size, target) });
    unsafe { copy_text(found.unwrap_or_default().as_bytes(), buffer, size) }
}

/// Returns a number with which it is removed, or zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddDllDirectory(path: *const u16) -> u64 {
    let mut cookie = 0;
    let is_absolute = matches!(unsafe { wide(path) }, [_, 0x3A, ..] | [0x5C, 0x5C, ..]);
    if !is_absolute {
        return fail(error::INVALID_PARAMETER) as u64;
    }
    if unsafe { crate::file::GetFileAttributesW(path) } == u32::MAX {
        return 0;
    }
    unsafe { LdrAddDllDirectory(&unicode(path), &mut cookie) };
    cookie
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveDllDirectory(cookie: u64) -> Bool {
    // SAFETY: it has no requirements.
    crate::check(unsafe { LdrRemoveDllDirectory(cookie) })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDefaultDllDirectories(_flags: u32) -> Bool {
    TRUE
}

/// DLLs stay loaded until the process ends.
#[unsafe(no_mangle)]
pub extern "system" fn FreeLibrary(module: u64) -> Bool {
    if full_name(module).is_some() {
        TRUE
    } else {
        fail(error::INVALID_HANDLE)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcAddress(module: u64, name: *const u8) -> u64 {
    let base = if module == 0 {
        unsafe { (*peb()).image_base }
    } else {
        module
    };
    let mut address = 0;
    // Such a low pointer is not a name, but the number of the function.
    let status = if (name as u64) < 0x1_0000 {
        let none = core::ptr::null();
        unsafe { LdrGetProcedureAddress(base, none, name as u32, &mut address) }
    } else {
        let length = unsafe { crate::text::lstrlenA(name) } as u16;
        let name = AnsiString {
            length,
            maximum_length: length,
            buffer: name,
        };
        unsafe { LdrGetProcedureAddress(base, &name, 0, &mut address) }
    };
    module_or_zero(status, address)
}

/// Path of a loaded module.
fn full_name(module: u64) -> Option<&'static [u16]> {
    // SAFETY: `ntdll` maintains the list, which is circular, and does not delete elements.
    unsafe {
        let list = (*peb()).loader_data + MEMORY_ORDER_LIST;
        let mut link = *(list as *const u64);
        while link != list {
            if *((link + LINK_TO_BASE) as *const u64) == module {
                return Some(units(
                    &*((link + LINK_TO_FULL_NAME) as *const UnicodeString),
                ));
            }
            link = *(link as *const u64);
        }
    }
    None
}

/// If it does not fit, it is cut: it is the exception to the convention of the other texts.
unsafe fn copy_cut<T: Copy + Default>(text: &[T], buffer: *mut T, size: u32) -> u32 {
    if size == 0 {
        return fail(error::INSUFFICIENT_BUFFER) as u32;
    }
    if text.len() < size as usize {
        return unsafe { copy_text(text, buffer, size) };
    }
    unsafe { copy_text(&text[..size as usize - 1], buffer, size) };
    fail(error::INSUFFICIENT_BUFFER);
    size
}

/// Path of the program of this process, or nothing if it is not known.
pub fn program_path() -> &'static [u16] {
    // SAFETY: the process block is always valid.
    full_name(unsafe { (*peb()).image_base }).unwrap_or_default()
}

fn name_of(module: u64) -> Option<&'static [u16]> {
    // SAFETY: the process block is always valid.
    let program = unsafe { (*peb()).image_base };
    let name = full_name(if module == 0 { program } else { module });
    if name.is_none() {
        finish(Err(Status::DLL_NOT_FOUND));
    }
    name
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleFileNameW(module: u64, buffer: *mut u16, size: u32) -> u32 {
    name_of(module).map_or(0, |name| unsafe { copy_cut(name, buffer, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleFileNameA(module: u64, buffer: *mut u8, size: u32) -> u32 {
    name_of(module).map_or(0, |name| {
        let name = String::from_utf16_lossy(name);
        unsafe { copy_cut(name.as_bytes(), buffer, size) }
    })
}

/// The header of a program or DLL that is in memory (from `dbghelp.dll`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageNtHeader(base: *const u8) -> *const u8 {
    /// Where it says where the real header is.
    const OFFSET: usize = 0x3C;
    const FARTHEST: u32 = 1 << 28;
    // SAFETY: the caller gives the address of an image.
    unsafe {
        if !base.is_null() && base.cast::<[u8; 2]>().read_unaligned() == *b"MZ" {
            let offset = base.add(OFFSET).cast::<u32>().read_unaligned();
            let header = base.wrapping_add(offset as usize);
            if offset < FARTHEST && header.cast::<[u8; 4]>().read_unaligned() == *b"PE\0\0" {
                return header;
            }
        }
    }
    fail(error::BAD_EXE_FORMAT);
    core::ptr::null()
}
