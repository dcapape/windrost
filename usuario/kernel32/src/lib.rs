//! `kernel32.dll` de mi-os: la parte de la API de Win32 que usan los programas de
//! consola sencillos. Todo se apoya en `ntdll.dll`.
//!
//! Las funciones terminadas en `A` interpretan el texto como UTF-8, que es también
//! la página de códigos que declara `GetACP`.

#![no_std]
#![allow(non_snake_case)]
// Las funciones exportadas siguen la documentación de Microsoft: quien llama
// responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod acl;
mod activation;
mod ansi;
mod atoms;
mod barrier;
mod calendar;
mod console;
mod counters;
mod credentials;
mod crypto;
mod dates;
mod descriptor;
mod devices;
mod dos;
mod dump;
mod entries;
mod environment;
mod exception;
mod fiber;
mod file;
mod fold;
mod hash;
mod job;
mod last;
mod leftover;
mod link;
mod local_atoms;
mod lz;
mod machine;
mod mapping;
mod memory;
mod misc;
mod module;
mod national;
mod native;
mod other;
mod overlapped;
mod paths;
mod pipe;
mod pool;
mod port;
mod power;
mod process;
mod processes;
mod profile;
mod pseudo;
mod regions;
mod registry;
mod remote;
mod resource;
mod restart;
mod rights;
mod search;
mod security;
mod seldom;
mod serial;
mod services;
mod sessions;
mod store;
mod symbols;
mod sync;
mod system;
mod text;
mod thread;
mod time;
mod topology;
mod traces;
mod unusual;
mod volume;
mod waiter;
mod watch;
mod zone;

use comun::nt::Status;

/// `BOOL` de Win32.
type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;
const INVALID_HANDLE: u64 = u64::MAX;

mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const PATH_NOT_FOUND: u32 = 3;
    pub const ACCESS_DENIED: u32 = 5;
    pub const INVALID_HANDLE: u32 = 6;
    pub const NOT_ENOUGH_MEMORY: u32 = 8;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const FILE_EXISTS: u32 = 80;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const BUFFER_OVERFLOW: u32 = 111;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const INVALID_NAME: u32 = 123;
    pub const NEGATIVE_SEEK: u32 = 131;
    pub const ALREADY_EXISTS: u32 = 183;
    pub const ENVVAR_NOT_FOUND: u32 = 203;
    pub const IO_INCOMPLETE: u32 = 996;
    pub const IO_PENDING: u32 = 997;
    pub const DIRECTORY: u32 = 267;
    pub const NO_MORE_FILES: u32 = 18;
    pub const BAD_LENGTH: u32 = 24;
    pub const BAD_EXE_FORMAT: u32 = 193;
    pub const SEM_TIMEOUT: u32 = 121;
    pub const PIPE_BUSY: u32 = 231;
    pub const MORE_DATA: u32 = 234;
    pub const NOT_FOUND: u32 = 1168;
    pub const CANNOT_IMPERSONATE: u32 = 1368;
    pub const MESSAGE_NOT_FOUND: u32 = 317;
    pub const INVALID_ADDRESS: u32 = 487;
    pub const INVALID_FLAGS: u32 = 1004;
    pub const FILE_INVALID: u32 = 1006;
    pub const NO_UNICODE_TRANSLATION: u32 = 1113;
    pub const TIMEOUT: u32 = 1460;
    pub const ALREADY_FIBER: u32 = 1280;
    pub const ALREADY_THREAD: u32 = 1281;
}

comun::runtime!();

#[unsafe(no_mangle)]
pub extern "system" fn inicio_kernel32(_module: u64, reason: u32, _reserved: u64) -> Bool {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        console::start();
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLastError() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { native::RtlGetLastWin32Error() }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLastError(error: u32) {
    // SAFETY: no tiene requisitos.
    unsafe { native::RtlSetLastWin32Error(error) }
}

/// Anota un error de Win32 y devuelve `FALSE`.
fn fail(error: u32) -> Bool {
    SetLastError(error);
    FALSE
}

/// Convierte el resultado de una llamada en `BOOL`, anotando el error.
fn finish(result: Result<(), Status>) -> Bool {
    match result {
        Ok(()) => TRUE,
        // SAFETY: no tiene requisitos.
        Err(status) => fail(unsafe { native::RtlNtStatusToDosError(status) }),
    }
}

fn check(status: Status) -> Bool {
    finish(status.ok().map(drop))
}
