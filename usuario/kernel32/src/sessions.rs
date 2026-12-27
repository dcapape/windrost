//! Las pocas funciones de `wtsapi32` que hay: quién usa el equipo. Solo hay una sesión.

use crate::memory::{LocalAlloc, LocalFree};
use crate::other::USER;
use crate::system::COMPUTER;
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;
use comun::nt::SESSION;

const ACTIVE: u32 = 0;
const STATION: &str = "Console";
const CURRENT_SESSION: u32 = u32::MAX;

/// `WTS_SESSION_INFOW`.
#[repr(C)]
pub struct SessionInfo {
    id: u32,
    station: *mut u16,
    state: u32,
}

fn terminated(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

/// Lo devuelve en un bloque que quien llama libera con `WTSFreeMemory`.
fn block(data: &[u8]) -> *mut u8 {
    let block = LocalAlloc(0, data.len());
    if !block.is_null() {
        // SAFETY: se acaba de reservar con ese tamaño.
        unsafe { block.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    }
    block
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSEnumerateSessionsW(
    _server: u64,
    _reserved: u32,
    _version: u32,
    target: *mut *mut SessionInfo,
    count: *mut u32,
) -> Bool {
    let name = terminated(STATION);
    let data = LocalAlloc(0, size_of::<SessionInfo>() + name.len());
    if data.is_null() {
        return fail(error::NOT_ENOUGH_MEMORY);
    }
    // SAFETY: caben la única sesión y, detrás, el nombre.
    unsafe {
        let session = data.cast::<SessionInfo>();
        let station = session.add(1).cast::<u8>();
        station.copy_from_nonoverlapping(name.as_ptr(), name.len());
        session.write(SessionInfo {
            id: SESSION,
            station: station.cast(),
            state: ACTIVE,
        });
        (*target, *count) = (session, 1);
    }
    TRUE
}

/// Igual, con el nombre en letras de un byte.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSEnumerateSessionsA(
    server: u64,
    reserved: u32,
    version: u32,
    target: *mut *mut SessionInfo,
    count: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama. El nombre ocupa ahora menos, y va en el mismo sitio.
    unsafe {
        if WTSEnumerateSessionsW(server, reserved, version, target, count) == 0 {
            return 0;
        }
        let station = (*target).add(1).cast::<u8>();
        for (at, byte) in STATION.bytes().chain([0]).enumerate() {
            station.add(at).write(byte);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSQuerySessionInformationW(
    _server: u64,
    session: u32,
    class: u32,
    target: *mut *mut u8,
    size: *mut u32,
) -> Bool {
    if session != SESSION && session != CURRENT_SESSION {
        return fail(error::FILE_NOT_FOUND);
    }
    let data = match class {
        4 => SESSION.to_le_bytes().to_vec(),
        5 => terminated(USER),
        6 => terminated(STATION),
        7 => terminated(COMPUTER),
        8 => ACTIVE.to_le_bytes().to_vec(),
        // Desde dónde se conecta: desde aquí mismo.
        10 => terminated(""),
        _ => return fail(error::NOT_SUPPORTED),
    };
    let block = block(&data);
    if block.is_null() {
        return fail(error::NOT_ENOUGH_MEMORY);
    }
    unsafe { (*target, *size) = (block, data.len() as u32) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSFreeMemory(block: *mut u8) {
    unsafe { LocalFree(block) };
}

/// Avisar a una ventana de que se bloquea la sesión o se cambia a otra: no pasa nunca.
#[unsafe(no_mangle)]
pub extern "system" fn WTSRegisterSessionNotification(_window: u64, _flags: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSUnRegisterSessionNotification(_window: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSDisconnectSession(_server: u64, _session: u32, _wait: Bool) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSLogoffSession(_server: u64, _session: u32, _wait: Bool) -> Bool {
    fail(error::NOT_SUPPORTED)
}

/// `WTS_PROCESS_INFOW`.
#[repr(C)]
pub struct ProcessInfo {
    session: u32,
    id: u32,
    name: *mut u16,
    /// De quién es: mi-os no lo distingue, y Windows tampoco lo dice si falta el permiso.
    owner: u64,
}

/// Los programas en marcha. Los nombres van detrás, en el mismo bloque.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSEnumerateProcessesW(
    _server: u64,
    _reserved: u32,
    _version: u32,
    target: *mut *mut ProcessInfo,
    count: *mut u32,
) -> Bool {
    if target.is_null() || count.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let Ok(all) = crate::processes::all() else {
        return fail(error::NOT_ENOUGH_MEMORY);
    };
    let names: Vec<Vec<u8>> = all
        .iter()
        .map(|process| terminated(&alloc::string::String::from_utf16_lossy(process.name())))
        .collect();
    let start = all.len() * size_of::<ProcessInfo>();
    let data = LocalAlloc(0, start + names.iter().map(Vec::len).sum::<usize>());
    if data.is_null() {
        return fail(error::NOT_ENOUGH_MEMORY);
    }
    // SAFETY: se ha reservado para todos los procesos y, detrás, sus nombres.
    unsafe {
        let mut place = data.add(start);
        for (at, (process, name)) in all.iter().zip(&names).enumerate() {
            place.copy_from_nonoverlapping(name.as_ptr(), name.len());
            data.cast::<ProcessInfo>().add(at).write(ProcessInfo {
                session: SESSION,
                id: process.information.id as u32,
                name: place.cast(),
                owner: 0,
            });
            place = place.add(name.len());
        }
        (*target, *count) = (data.cast(), all.len() as u32);
    }
    TRUE
}
