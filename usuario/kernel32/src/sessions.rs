//! The few functions of `wtsapi32` there are: who is using the machine. There is only one session.

use crate::accounts::own_name;
use crate::memory::{LocalAlloc, LocalFree};
use crate::service::{Parts, Reader, Result};
use crate::services::ask;
use crate::system::COMPUTER;
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;
use comun::nt::SESSION;
use comun::service::operation;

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

/// Returns it in a block that the caller frees with `WTSFreeMemory`.
fn block(data: &[u8]) -> *mut u8 {
    let block = LocalAlloc(0, data.len());
    if !block.is_null() {
        // SAFETY: it has just been reserved with that size.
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
    // SAFETY: the only session and, behind it, the name fit.
    unsafe {
        let session = data.cast::<SessionInfo>();
        let station = session.add(1).cast::<u8>();
        station.copy_from_nonoverlapping(name.as_ptr(), name.len());
        session.write(SessionInfo {
            id: SESSION,
            station: station.cast(),
            state: state().0,
        });
        (*target, *count) = (session, 1);
    }
    TRUE
}

/// The same, with the name in single-byte characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSEnumerateSessionsA(
    server: u64,
    reserved: u32,
    version: u32,
    target: *mut *mut SessionInfo,
    count: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it. The name now takes less, and goes in the same place.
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
        5 => terminated(&own_name()),
        6 => terminated(STATION),
        7 => terminated(COMPUTER),
        8 => state().0.to_le_bytes().to_vec(),
        25 => details(),
        // Where the connection comes from: right here.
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

/// `WTSINFOEXW`: only what is known.
fn details() -> Vec<u8> {
    const SIZE: usize = 232;
    /// `WTS_SESSIONSTATE_LOCK` is zero.
    const UNLOCKED: u32 = 1;
    let (state, is_locked) = state();
    let mut data = alloc::vec![0; SIZE];
    let flags = if is_locked { 0 } else { UNLOCKED };
    let numbers = [(0, 1), (8, SESSION), (12, state), (16, flags)];
    for (at, number) in numbers {
        data[at..at + 4].copy_from_slice(&number.to_le_bytes());
    }
    for (at, text, most) in [
        (20, STATION, 33),
        (86, &own_name(), 21),
        (128, COMPUTER, 18),
    ] {
        let mut text = terminated(text);
        text.truncate((most - 1) * 2);
        data[at..at + text.len()].copy_from_slice(&text);
    }
    data
}

/// `services.exe`, which locks it, tells the window with `WM_WTSSESSION_CHANGE`.
fn listen(window: u64, is_added: bool) -> Bool {
    const INVALID_WINDOW: u32 = 1400;
    if window == 0 {
        return fail(INVALID_WINDOW);
    }
    let parts = Parts::default().number(window).number(is_added as u64);
    done(ask(operation::SESSION_WINDOW, parts))
}

fn done(result: Result<Vec<u8>>) -> Bool {
    match result {
        Ok(_) => TRUE,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSRegisterSessionNotification(window: u64, _flags: u32) -> Bool {
    listen(window, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSUnRegisterSessionNotification(window: u64) -> Bool {
    listen(window, false)
}

/// What `LockWorkStation` of `user32.dll` calls.
#[unsafe(no_mangle)]
pub extern "system" fn MiosLockSession(is_disconnected: Bool) -> Bool {
    let parts = Parts::default().number(is_disconnected as u64);
    done(ask(operation::LOCK_SESSION, parts))
}

/// It stays locked, and whoever comes in connects again.
#[unsafe(no_mangle)]
pub extern "system" fn WTSDisconnectSession(_server: u64, session: u32, _wait: Bool) -> Bool {
    match session {
        SESSION | CURRENT_SESSION => MiosLockSession(TRUE),
        _ => fail(error::FILE_NOT_FOUND),
    }
}

/// How it is: `WTSActive` or `WTSDisconnected`, and whether it is locked.
fn state() -> (u32, bool) {
    const DISCONNECTED: u32 = 4;
    let answer = ask(operation::SESSION_STATE, Parts::default()).unwrap_or_default();
    let mut answer = Reader(&answer);
    let mut is = || answer.number().is_ok_and(|one| one != 0);
    let (is_locked, is_disconnected) = (is(), is());
    let state = if is_disconnected {
        DISCONNECTED
    } else {
        ACTIVE
    };
    (state, is_locked)
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSLogoffSession(_server: u64, session: u32, _wait: Bool) -> Bool {
    match session {
        SESSION | CURRENT_SESSION => crate::csr::sign_out(),
        // Nobody signs in to that of the services.
        0 => fail(error::ACCESS_DENIED),
        _ => fail(error::FILE_NOT_FOUND),
    }
}

/// The credentials of whoever has signed in, only for the programs of the system.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSQueryUserToken(session: u32, token: *mut u64) -> Bool {
    const NO_TOKEN: u32 = 1008;
    const NO_PRIVILEGE: u32 = 1314;
    if token.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if ![SESSION, CURRENT_SESSION].contains(&session) {
        return fail(if session == 0 {
            NO_TOKEN
        } else {
            error::FILE_NOT_FOUND
        });
    }
    let found = crate::security::MiosSessionToken(comun::nt::integrity::MEDIUM);
    if found == 0 {
        let code = match crate::GetLastError() {
            error::ACCESS_DENIED | NO_PRIVILEGE => NO_PRIVILEGE,
            _ => NO_TOKEN,
        };
        return fail(code);
    }
    unsafe { *token = found };
    TRUE
}

/// `WTS_PROCESS_INFOW`.
#[repr(C)]
pub struct ProcessInfo {
    session: u32,
    id: u32,
    name: *mut u16,
    /// Who it belongs to: windrost does not distinguish it, and Windows does not say either if the
    /// permission is missing.
    owner: u64,
}

/// The running programs. The names go behind, in the same block.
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
    // SAFETY: space has been reserved for all the processes and, behind them, their names.
    unsafe {
        let mut place = data.add(start);
        for (at, (process, name)) in all.iter().zip(&names).enumerate() {
            place.copy_from_nonoverlapping(name.as_ptr(), name.len());
            data.cast::<ProcessInfo>().add(at).write(ProcessInfo {
                session: process.information.session,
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

// --- `winsta`: what is underneath, which Process Explorer uses ---

/// Who a program belongs to. There is only one user.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinStationGetProcessSid(
    _server: u64,
    _process: u32,
    _created: u64,
    target: *mut u8,
    size: *mut u32,
) -> u8 {
    let user = crate::security::USER;
    if size.is_null() {
        fail(error::INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = size.replace(user.len() as u32) as usize;
        if target.is_null() || room < user.len() {
            fail(error::INSUFFICIENT_BUFFER);
            return 0;
        }
        target.copy_from_nonoverlapping(user.as_ptr(), user.len());
    }
    1
}

/// Seeing or taking the session of another user.
#[unsafe(no_mangle)]
pub extern "system" fn WinStationConnectW() -> u8 {
    fail(error::NOT_SUPPORTED);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WinStationShadow() -> u8 {
    WinStationConnectW()
}
