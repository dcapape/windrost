//! Memoria compartida y archivos proyectados en memoria. Todo lo hace el núcleo: quien tenga la
//! misma sección, o el mismo archivo, ve las mismas páginas, sea del proceso que sea.

use crate::native::{
    NtFlushVirtualMemory, NtMapViewOfSection, NtUnmapViewOfSection, RtlNtStatusToDosError,
};
use crate::sync::{Security, inherits, named, open};
use crate::text::{pointer, to_wide};
use crate::{Bool, INVALID_HANDLE, check, error, fail};
use comun::nt::{CURRENT_PROCESS, IoStatus, Status, memory, object};
use core::ptr;

const MAP_COPY: u32 = 1;
const MAP_WRITE: u32 = 2;
const MAP_READ: u32 = 4;
const MAP_EXECUTE: u32 = 0x20;

/// `SECTION_ALL_ACCESS`.
const ALL_ACCESS: u32 = 0xF001F;
/// Las protecciones; los demás bits son `SEC_*`.
const PROTECTIONS: u32 = 0xFF;
const SEC_COMMIT: u32 = 0x0800_0000;
const VIEW_UNMAP: u32 = 2;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMappingW(
    file: u64,
    security: *const Security,
    protection: u32,
    size_high: u32,
    size_low: u32,
    name: *const u16,
) -> u64 {
    let size = (size_high as i64) << 32 | size_low as i64;
    let file = if file == INVALID_HANDLE { 0 } else { file };
    if file == 0 && size == 0 {
        return fail(error::INVALID_PARAMETER) as u64;
    }
    let kind = match protection & !PROTECTIONS {
        0 => SEC_COMMIT,
        kind => kind,
    };
    let protection = match protection & PROTECTIONS {
        0 => memory::READ_ONLY,
        protection => protection,
    };
    let size = if size == 0 {
        ptr::null()
    } else {
        &raw const size
    };
    // SAFETY: los punteros valen durante la llamada, y el nombre lo garantiza quien llama.
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            crate::native::NtCreateSection(
                handle, ALL_ACCESS, attributes, size, protection, kind, file,
            )
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenFileMappingW(
    _access: u32,
    inherit: Bool,
    name: *const u16,
) -> u64 {
    unsafe { open(name, inherit, object::SECTION) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMappingA(
    file: u64,
    security: *const Security,
    protection: u32,
    size_high: u32,
    size_low: u32,
    name: *const u8,
) -> u64 {
    let name = unsafe { to_wide(name) };
    let name = pointer(&name);
    unsafe { CreateFileMappingW(file, security, protection, size_high, size_low, name) }
}

fn map(
    mapping: u64,
    process: u64,
    address: u64,
    offset: u64,
    size: usize,
    kind: u32,
    protection: u32,
) -> u64 {
    let (mut base, mut offset, mut size) = (address, offset as i64, size as u64);
    // SAFETY: los punteros valen durante la llamada.
    let status = unsafe {
        NtMapViewOfSection(
            mapping,
            process,
            &mut base,
            0,
            0,
            &mut offset,
            &mut size,
            VIEW_UNMAP,
            kind,
            protection,
        )
    };
    match status {
        // Un ejecutable que no ha cabido en su sitio también vale.
        Status::SUCCESS | Status::IMAGE_NOT_AT_BASE => base,
        // El identificador solo da los permisos con los que se creó.
        Status::SECTION_PROTECTION => fail(error::ACCESS_DENIED) as u64,
        // SAFETY: no tiene requisitos.
        status => fail(unsafe { RtlNtStatusToDosError(status) }) as u64,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileEx(
    mapping: u64,
    access: u32,
    offset_high: u32,
    offset_low: u32,
    size: usize,
    address: u64,
) -> u64 {
    let can_run = access & MAP_EXECUTE != 0;
    // `FILE_MAP_ALL_ACCESS` también lleva el bit de copiar, que ahí no cuenta.
    let protection = if access & MAP_WRITE != 0 {
        [memory::READ_WRITE, memory::EXECUTE_READ_WRITE][can_run as usize]
    } else if access & MAP_COPY != 0 {
        [memory::WRITE_COPY, memory::EXECUTE_WRITE_COPY][can_run as usize]
    } else if access & MAP_READ != 0 {
        [memory::READ_ONLY, memory::EXECUTE_READ][can_run as usize]
    } else {
        [memory::NO_ACCESS, memory::EXECUTE][can_run as usize]
    };
    let offset = (offset_high as u64) << 32 | offset_low as u64;
    map(
        mapping,
        CURRENT_PROCESS,
        address,
        offset,
        size,
        0,
        protection,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFile(
    mapping: u64,
    access: u32,
    offset_high: u32,
    offset_low: u32,
    size: usize,
) -> u64 {
    MapViewOfFileEx(mapping, access, offset_high, offset_low, size, 0)
}

/// En otro proceso, si hace falta. El nodo da igual: solo hay uno.
#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileNuma2(
    mapping: u64,
    process: u64,
    offset: u64,
    address: u64,
    size: usize,
    kind: u32,
    protection: u32,
    _node: u32,
) -> u64 {
    map(mapping, process, address, offset, size, kind, protection)
}

/// Los parámetros de más solo dicen dónde se prefiere, y sin ellos vale cualquier sitio.
#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFile3(
    mapping: u64,
    process: u64,
    address: u64,
    offset: u64,
    size: usize,
    kind: u32,
    protection: u32,
    _parameters: u64,
    count: u32,
) -> u64 {
    if count != 0 {
        return fail(error::NOT_SUPPORTED) as u64;
    }
    map(mapping, process, address, offset, size, kind, protection)
}

#[unsafe(no_mangle)]
pub extern "system" fn FlushViewOfFile(address: u64, size: usize) -> Bool {
    let (mut base, mut size) = (address, size as u64);
    let mut io = IoStatus::default();
    // SAFETY: los punteros valen durante la llamada.
    check(unsafe { NtFlushVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, &mut io) })
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFile(address: u64) -> Bool {
    UnmapViewOfFile2(CURRENT_PROCESS, address, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFile2(process: u64, address: u64, _flags: u32) -> Bool {
    // SAFETY: si ahí no hay nada, el núcleo lo rechaza.
    check(unsafe { NtUnmapViewOfSection(process, address) })
}
