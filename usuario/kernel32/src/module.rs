use crate::native::*;
use crate::text::{copy_text, pointer, to_wide, units, wide};
use crate::{Bool, FALSE, TRUE, error, fail, finish};
use alloc::string::String;
use comun::nt::{Status, UnicodeString};

// Posiciones documentadas de `PEB_LDR_DATA` y `LDR_DATA_TABLE_ENTRY`, vistas
// desde la lista de módulos en memoria.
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

/// Deja el error anotado y devuelve cero si algo falla.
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
    if name.is_null() {
        fail(error::INVALID_PARAMETER);
        return 0;
    }
    let (none, mut base) = (core::ptr::null(), 0);
    let status = unsafe { LdrLoadDll(none, core::ptr::null(), &unicode(name), &mut base) };
    module_or_zero(status, base)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryA(name: *const u8) -> u64 {
    unsafe { LoadLibraryW(pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryExW(name: *const u16, _file: u64, _flags: u32) -> u64 {
    unsafe { LoadLibraryW(name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadLibraryExA(name: *const u8, _file: u64, _flags: u32) -> u64 {
    unsafe { LoadLibraryA(name) }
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
    // SAFETY: no tiene requisitos.
    crate::check(unsafe { LdrDisableThreadCalloutsForDll(module) })
}

/// Una carpeta más donde buscar las DLL. Con una vacía o sin nada, como al principio.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDllDirectoryW(path: *const u16) -> Bool {
    // SAFETY: el texto dura lo que la llamada.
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
    // SAFETY: `collect` da sitio de sobra. Sin carpeta no hay nada que copiar.
    let found = crate::text::collect(|size, target| unsafe { GetDllDirectoryW(size, target) });
    unsafe { copy_text(found.unwrap_or_default().as_bytes(), buffer, size) }
}

/// Devuelve un número con el que se quita, o cero.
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
    // SAFETY: no tiene requisitos.
    crate::check(unsafe { LdrRemoveDllDirectory(cookie) })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDefaultDllDirectories(_flags: u32) -> Bool {
    TRUE
}

/// Las DLL se quedan cargadas hasta que termina el proceso.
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
    // Un puntero tan bajo no es un nombre, sino el número de la función.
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

/// Ruta de un módulo cargado.
fn full_name(module: u64) -> Option<&'static [u16]> {
    // SAFETY: `ntdll` mantiene la lista, que es circular, y no borra elementos.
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

/// Si no cabe, se corta: es la excepción al convenio de los demás textos.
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

/// Ruta del programa de este proceso, o nada si no se sabe.
pub fn program_path() -> &'static [u16] {
    // SAFETY: el bloque del proceso siempre es válido.
    full_name(unsafe { (*peb()).image_base }).unwrap_or_default()
}

fn name_of(module: u64) -> Option<&'static [u16]> {
    // SAFETY: el bloque del proceso siempre es válido.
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

/// La cabecera de un programa o de una DLL que está en la memoria (de `dbghelp.dll`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageNtHeader(base: *const u8) -> *const u8 {
    /// Donde dice dónde está la cabecera de verdad.
    const OFFSET: usize = 0x3C;
    const FARTHEST: u32 = 1 << 28;
    // SAFETY: quien llama da la dirección de una imagen.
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
