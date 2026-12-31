//! The services of `advapi32`, and collecting events from other programs (ETW). windrost does not have
//! them: the list of services comes out empty, and the rest says that it is not possible.

use crate::file::CloseHandle;
use crate::sync::CreateEventW;
use crate::{Bool, FALSE, TRUE, error, fail};
use core::ptr;

const SERVICE_NOT_FOUND: u32 = 1060;

/// An object that can be closed is needed; nothing in it is used.
#[unsafe(no_mangle)]
pub extern "system" fn OpenSCManagerW(_machine: u64, _database: u64, _access: u32) -> u64 {
    // SAFETY: nulls stand for "no name" and "the usual".
    unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) }
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenSCManagerA(machine: u64, database: u64, access: u32) -> u64 {
    OpenSCManagerW(machine, database, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseServiceHandle(handle: u64) -> Bool {
    CloseHandle(handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumServicesStatusExW(
    _manager: u64,
    _level: u32,
    _kind: u32,
    _state: u32,
    _target: *mut u8,
    _size: u32,
    needed: *mut u32,
    count: *mut u32,
    _resume: *mut u32,
    _group: *const u16,
) -> Bool {
    unsafe { (*needed, *count) = (0, 0) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumServicesStatusW(
    _manager: u64,
    _kind: u32,
    _state: u32,
    _target: *mut u8,
    _size: u32,
    needed: *mut u32,
    count: *mut u32,
    _resume: *mut u32,
) -> Bool {
    unsafe { (*needed, *count) = (0, 0) };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenServiceA(manager: u64, name: u64, access: u32) -> u64 {
    OpenServiceW(manager, name, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenServiceW(_manager: u64, _name: u64, _access: u32) -> u64 {
    fail(SERVICE_NOT_FOUND) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateServiceW() -> u64 {
    fail(error::NOT_SUPPORTED) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateServiceA() -> u64 {
    CreateServiceW()
}

/// Since a service never gets opened, whatever they bring is not one.
macro_rules! need_a_service {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::INVALID_HANDLE)
        }
    )* };
}

need_a_service! {
    QueryServiceConfigW QueryServiceConfig2W QueryServiceStatusEx StartServiceW ControlService
    DeleteService ChangeServiceConfigW ChangeServiceConfig2W QueryServiceStatus
    SetServiceObjectSecurity SetServiceStatus
}

/// For a program that thinks it is a service: the service manager has not opened it.
#[unsafe(no_mangle)]
pub extern "system" fn StartServiceCtrlDispatcherW(_services: u64) -> Bool {
    const NOT_A_SERVICE: u32 = 1063;
    fail(NOT_A_SERVICE)
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterServiceCtrlHandlerExW(
    _name: *const u16,
    _handler: u64,
    _context: u64,
) -> u64 {
    fail(SERVICE_NOT_FOUND) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterServiceCtrlHandlerW(name: *const u16, handler: u64) -> u64 {
    RegisterServiceCtrlHandlerExW(name, handler, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn StartServiceCtrlDispatcherA(services: u64) -> Bool {
    StartServiceCtrlDispatcherW(services)
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterServiceCtrlHandlerA(_name: *const u8, _handler: u64) -> u64 {
    fail(SERVICE_NOT_FOUND) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterServiceCtrlHandlerExA(
    _name: *const u8,
    _handler: u64,
    _context: u64,
) -> u64 {
    fail(SERVICE_NOT_FOUND) as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumServicesStatusA(
    manager: u64,
    kind: u32,
    state: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    count: *mut u32,
    resume: *mut u32,
) -> Bool {
    unsafe { EnumServicesStatusW(manager, kind, state, target, size, needed, count, resume) }
}

/// These return the error instead of recording it.
macro_rules! no_traces {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            error::NOT_SUPPORTED
        }
    )* };
}

no_traces! { StartTraceW ControlTraceW EnableTraceEx2 ProcessTrace CloseTrace }

#[unsafe(no_mangle)]
pub extern "system" fn OpenTraceW(_file: u64) -> u64 {
    fail(error::NOT_SUPPORTED);
    u64::MAX
}
