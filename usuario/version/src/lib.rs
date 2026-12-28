//! `version.dll` de mi-os: lo que dice de sí mismo un programa o una DLL en su recurso
//! de versión (número, nombre, empresa...). `file` lo saca del archivo, sin cargarlo, y
//! `block` busca dentro.
//!
//! Lo que recibe el programa es el recurso tal cual y, detrás, sitio para pasar a UTF-8
//! los textos que pida con `VerQueryValueA`.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod block;
mod file;
mod install;

use alloc::vec::Vec;
use block::{Found, find};
use core::{ptr, slice};

comun::runtime!();

type Bool = i32;

mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    /// No es un programa.
    pub const RESOURCE_DATA_NOT_FOUND: u32 = 1812;
    /// No lleva recurso de versión.
    pub const RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
}

const UTF8: u32 = 65001;
/// La página de códigos de las funciones terminadas en `A`.
const ANSI: u32 = 0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn SetLastError(error: u32);
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        length: i32,
        target: *mut u8,
        size: i32,
        default: u64,
        used: u64,
    ) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_version(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Pasa a UTF-16, con su nulo, el texto de una función terminada en `A`.
unsafe fn to_wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return [0].into();
    }
    unsafe {
        let size = MultiByteToWideChar(ANSI, 0, text, -1, ptr::null_mut(), 0);
        let mut wide = alloc::vec![0; size.max(1) as usize];
        MultiByteToWideChar(ANSI, 0, text, -1, wide.as_mut_ptr(), size);
        wide
    }
}

unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, comun::crt::wcslen(text)) }
}

// --- La copia que recibe el programa ---

/// Va detrás del recurso y dice que después hay sitio para los textos en UTF-8.
const MARK: [u8; 4] = *b"MIOS";

/// Lo que ocupa la copia de un recurso. Cada unidad de UTF-16 da como mucho tres bytes.
const fn room(resource: usize) -> usize {
    resource + MARK.len() + resource.div_ceil(2) * 3
}

unsafe fn size(name: *const u16, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        unsafe { *handle = 0 };
    }
    match file::version(unsafe { units(name) }) {
        Ok(resource) => room(resource.len()) as u32,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

/// Si no hay sitio para todo, copia lo que cabe y lo anota en el propio recurso.
unsafe fn copy(name: *const u16, size: u32, target: *mut u8) -> Bool {
    let fail = |error| {
        unsafe { SetLastError(error) };
        0
    };
    let mut resource = match file::version(unsafe { units(name) }) {
        Ok(resource) => resource,
        Err(error) => return fail(error),
    };
    let size = size as usize;
    if size < room(resource.len()) {
        let fits = (size.saturating_sub(MARK.len()) * 2 / 5) & !3;
        if fits < block::MINIMUM {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        resource.truncate(fits);
        // Que el texto cortado también acabe en nulo.
        resource[fits - 2..].fill(0);
        resource[..2].copy_from_slice(&(fits as u16).to_le_bytes());
    }
    // SAFETY: quien llama garantiza `size` bytes, y se ha comprobado que cabe.
    unsafe {
        target.copy_from_nonoverlapping(resource.as_ptr(), resource.len());
        let mark = target.add(resource.len());
        mark.copy_from_nonoverlapping(MARK.as_ptr(), MARK.len());
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32 {
    unsafe { size(name, handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeA(name: *const u8, handle: *mut u32) -> u32 {
    unsafe { size(to_wide(name).as_ptr(), handle) }
}

/// Las opciones eligen entre el idioma del archivo y el del usuario, que Windows guarda
/// aparte. Aquí solo hay el del archivo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeExW(
    _flags: u32,
    name: *const u16,
    handle: *mut u32,
) -> u32 {
    unsafe { size(name, handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoW(
    name: *const u16,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(name, size, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoA(
    name: *const u8,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(to_wide(name).as_ptr(), size, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoExW(
    _flags: u32,
    name: *const u16,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(name, size, target) }
}

// --- Consultas ---

/// Busca en un recurso, que empieza diciendo cuánto ocupa.
unsafe fn query(resource: *const u8, path: &[u16], length: *mut u32) -> Option<Found> {
    // SAFETY: lo garantiza quien llama.
    let found = unsafe {
        let size = resource.cast::<u16>().read_unaligned() as usize;
        find(slice::from_raw_parts(resource, size), path)
    };
    if !length.is_null() {
        let length_found = found.as_ref().map_or(0, |found| found.length);
        unsafe { *length = length_found as u32 };
    }
    if found.is_none() {
        unsafe { SetLastError(error::RESOURCE_TYPE_NOT_FOUND) };
    }
    found
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerQueryValueW(
    resource: *const u8,
    path: *const u16,
    value: *mut *const u8,
    length: *mut u32,
) -> Bool {
    unsafe {
        let Some(found) = query(resource, units(path), length) else {
            return 0;
        };
        *value = resource.add(found.at);
    }
    1
}

/// Los textos los deja en UTF-8 detrás del recurso, cada uno en su sitio.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerQueryValueA(
    resource: *mut u8,
    path: *const u8,
    value: *mut *const u8,
    length: *mut u32,
) -> Bool {
    unsafe {
        let path = to_wide(path);
        let Some(found) = query(resource, &path[..path.len() - 1], length) else {
            return 0;
        };
        let source = resource.add(found.at);
        if !found.is_text || found.length == 0 {
            *value = source;
            return 1;
        }
        let end = resource.cast::<u16>().read_unaligned() as usize;
        let end = end.next_multiple_of(4);
        if resource.add(end).cast::<[u8; 4]>().read_unaligned() != MARK {
            // No es una copia de las de aquí: no hay dónde escribir.
            SetLastError(error::INSUFFICIENT_BUFFER);
            return 0;
        }
        let target = resource.add(end + MARK.len() + found.at / 2 * 3);
        let (count, size) = (found.length as i32, found.length as i32 * 3);
        let written = WideCharToMultiByte(UTF8, 0, source.cast(), count, target, size, 0, 0);
        *value = target;
        if !length.is_null() {
            *length = written as u32;
        }
    }
    1
}

/// Como `GetFileVersionInfoW`, con el archivo ya abierto. El bloque lo da `VirtualAlloc`, que
/// es como lo suelta quien llama.
#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoByHandle(
    _flags: u32,
    _file: u64,
    _target: *mut *mut u8,
    _size: *mut u32,
) -> Bool {
    const NOT_SUPPORTED: u32 = 50;
    // SAFETY: no tiene requisitos.
    unsafe { SetLastError(NOT_SUPPORTED) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeExA(
    _flags: u32,
    name: *const u8,
    handle: *mut u32,
) -> u32 {
    unsafe { size(to_wide(name).as_ptr(), handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoExA(
    _flags: u32,
    name: *const u8,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(to_wide(name).as_ptr(), size, target) }
}
