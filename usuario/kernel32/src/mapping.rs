//! Archivos proyectados en memoria. No hay páginas compartidas: al proyectar se lee
//! el archivo entero, y lo cambiado se escribe al quitar la proyección. La memoria
//! sin archivo solo se comparte dentro del proceso.

use crate::file::GetFileSizeEx;
use crate::memory::{VirtualAlloc, VirtualFree};
use crate::native::{NtClose, NtDuplicateObject};
use crate::overlapped::{Overlapped, ReadFile, WriteFile};
use crate::sync::{CreateEventW, Security};
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, SetLastError, TRUE, error, fail};
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, memory};
use comun::user::Lock;
use core::ptr;

const MAP_COPY: u32 = 1;
const MAP_WRITE: u32 = 2;
const CHUNK: u64 = 1 << 20;

struct Mapping {
    /// Suceso que le presta su identificador, para poder cerrarlo como cualquiera.
    handle: u64,
    name: Vec<u16>,
    /// Copia propia del archivo, o cero si es solo memoria.
    file: u64,
    size: u64,
    /// Memoria sin archivo, común a todas las proyecciones.
    memory: u64,
}

struct View {
    address: u64,
    size: u64,
    /// Archivo al que devolver los cambios, o cero.
    file: u64,
    offset: u64,
    owned: bool,
}

struct State {
    mappings: Vec<Mapping>,
    views: Vec<View>,
}

static STATE: Lock<State> = Lock::new(State {
    mappings: Vec::new(),
    views: Vec::new(),
});

fn duplicate(handle: u64) -> u64 {
    let mut copy = 0;
    // SAFETY: el puntero es válido durante la llamada.
    unsafe {
        NtDuplicateObject(CURRENT_PROCESS, handle, CURRENT_PROCESS, &mut copy, 0, 0, 2);
    }
    copy
}

fn at(offset: u64) -> Overlapped {
    Overlapped::at(offset as i64)
}

/// Al cerrar el identificador; las proyecciones siguen valiendo.
pub fn closed(handle: u64) {
    let mut state = STATE.lock();
    if let Some(index) = state.mappings.iter().position(|m| m.handle == handle) {
        let mapping = state.mappings.swap_remove(index);
        if mapping.file != 0 {
            // `CloseHandle` volvería a pedir el cerrojo.
            // SAFETY: es la copia propia.
            unsafe { NtClose(mapping.file) };
        }
        // Lo que aún se esté viendo se libera con su última proyección.
        let used = state.views.iter_mut().find(|v| v.address == mapping.memory);
        match used {
            Some(view) => view.owned = true,
            None if mapping.memory != 0 => {
                // SAFETY: nadie la está usando.
                unsafe { VirtualFree(mapping.memory, 0, memory::RELEASE) };
            }
            None => {}
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMappingW(
    file: u64,
    security: *const Security,
    _protection: u32,
    size_high: u32,
    size_low: u32,
    name: *const u16,
) -> u64 {
    let mut size = (size_high as u64) << 32 | size_low as u64;
    let name = unsafe { wide(name) };
    if !name.is_empty() {
        let state = STATE.lock();
        if let Some(existing) = state.mappings.iter().find(|m| m.name == name) {
            let handle = duplicate(existing.handle);
            SetLastError(error::ALREADY_EXISTS);
            return handle;
        }
    }
    let (mut copy, mut memory) = (0, 0);
    if file == INVALID_HANDLE {
        let kind = memory::RESERVE | memory::COMMIT;
        memory = VirtualAlloc(0, size, kind, memory::READ_WRITE);
        if memory == 0 {
            return 0;
        }
    } else {
        let mut current = 0;
        if unsafe { GetFileSizeEx(file, &mut current) } == FALSE {
            return 0;
        }
        if size > current as u64 {
            // Pedir más que el archivo lo alarga.
            unsafe { WriteFile(file, [0].as_ptr(), 1, ptr::null_mut(), &mut at(size - 1)) };
        } else if size == 0 {
            size = current as u64;
        }
        if size == 0 {
            fail(error::FILE_INVALID);
            return 0;
        }
        copy = duplicate(file);
    }
    let handle = unsafe { CreateEventW(security, TRUE, FALSE, ptr::null()) };
    STATE.lock().mappings.push(Mapping {
        handle,
        name: name.to_vec(),
        file: copy,
        size,
        memory,
    });
    SetLastError(0);
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenFileMappingW(
    _access: u32,
    _inherit: Bool,
    name: *const u16,
) -> u64 {
    let name = unsafe { wide(name) };
    let state = STATE.lock();
    let mut named = state.mappings.iter().filter(|m| !m.name.is_empty());
    match named.find(|m| m.name == name) {
        Some(existing) => duplicate(existing.handle),
        None => fail(error::FILE_NOT_FOUND) as u64,
    }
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

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFile(
    mapping: u64,
    access: u32,
    offset_high: u32,
    offset_low: u32,
    size: usize,
) -> u64 {
    let offset = (offset_high as u64) << 32 | offset_low as u64;
    let mut state = STATE.lock();
    let Some(found) = state.mappings.iter().find(|m| m.handle == mapping) else {
        fail(error::INVALID_HANDLE);
        return 0;
    };
    let (file, memory) = (found.file, found.memory);
    let available = found.size.saturating_sub(offset);
    let size = if size == 0 { available } else { size as u64 };
    if size > available || !offset.is_multiple_of(0x1_0000) {
        fail(error::ACCESS_DENIED);
        return 0;
    }
    let mut view = View {
        address: memory + offset,
        size,
        file: 0,
        offset,
        owned: false,
    };
    if file != 0 {
        let kind = memory::RESERVE | memory::COMMIT;
        view.address = VirtualAlloc(0, size, kind, memory::READ_WRITE);
        if view.address == 0 {
            return 0;
        }
        view.owned = true;
        let mut done = 0;
        while done < size {
            let count = (size - done).min(CHUNK) as u32;
            let mut read = 0;
            let target = (view.address + done) as *mut u8;
            // SAFETY: la memoria se acaba de reservar con ese tamaño.
            let ok = unsafe { ReadFile(file, target, count, &mut read, &mut at(offset + done)) };
            if ok == FALSE || read == 0 {
                break;
            }
            done += read as u64;
        }
        if access & MAP_WRITE != 0 && access & MAP_COPY == 0 {
            view.file = duplicate(file);
        }
    }
    let address = view.address;
    state.views.push(view);
    address
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileEx(
    mapping: u64,
    access: u32,
    offset_high: u32,
    offset_low: u32,
    size: usize,
    _address: u64,
) -> u64 {
    MapViewOfFile(mapping, access, offset_high, offset_low, size)
}

fn write_back(view: &View) {
    let mut done = 0;
    while view.file != 0 && done < view.size {
        let count = (view.size - done).min(CHUNK) as u32;
        let source = (view.address + done) as *const u8;
        // SAFETY: es la memoria de la proyección.
        unsafe {
            WriteFile(
                view.file,
                source,
                count,
                ptr::null_mut(),
                &mut at(view.offset + done),
            )
        };
        done += count as u64;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlushViewOfFile(address: u64, _size: usize) -> Bool {
    let state = STATE.lock();
    let mut views = state.views.iter();
    match views.find(|v| (v.address..v.address + v.size).contains(&address)) {
        Some(view) => {
            write_back(view);
            TRUE
        }
        None => fail(error::INVALID_ADDRESS),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFile(address: u64) -> Bool {
    let mut state = STATE.lock();
    let Some(index) = state.views.iter().position(|v| v.address == address) else {
        return fail(error::INVALID_ADDRESS);
    };
    let view = state.views.swap_remove(index);
    write_back(&view);
    if view.file != 0 {
        // SAFETY: es la copia propia.
        unsafe { NtClose(view.file) };
    }
    if view.owned {
        // SAFETY: es la memoria de la proyección, que ya no vale.
        unsafe { VirtualFree(view.address, 0, memory::RELEASE) };
    }
    TRUE
}
