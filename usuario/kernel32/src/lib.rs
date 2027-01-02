//! `kernel32.dll` of windrost: the part of the Win32 API used by simple console programs. Everything
//! relies on `ntdll.dll`.
//!
//! Functions ending in `A` interpret the text as UTF-8, which is also the code page declared by
//! `GetACP`.

#![no_std]
#![allow(non_snake_case)]
// The exported functions follow Microsoft's documentation: the caller is responsible for the
// pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod absent;
mod accounts;
mod acl;
mod activation;
mod ansi;
mod atoms;
mod audit;
mod audit_policy;
mod authz;
mod barrier;
mod bluetooth;
mod calendar;
mod cards;
mod console;
mod container;
mod counters;
mod credentials;
mod crypto;
mod csr;
mod dates;
mod debugger;
mod descriptor;
mod devices;
mod dos;
mod dump;
mod elevation;
mod entries;
mod environment;
mod event_log;
mod exception;
mod fiber;
mod file;
mod fold;
mod hash;
mod images;
mod job;
mod last;
mod leftover;
mod link;
mod local_atoms;
mod locale;
mod locale_numbers;
mod lsa;
mod lz;
mod machine;
mod mailslot;
mod mapping;
mod memory;
mod misc;
mod module;
mod national;
mod nations;
mod native;
mod net_folders;
mod other;
mod overlapped;
mod pages;
mod paths;
mod permissions;
mod pipe;
mod pool;
mod port;
mod power;
mod privileges;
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
mod sdp;
mod search;
mod security;
mod seldom;
mod serial;
mod service;
mod services;
mod sessions;
mod shares;
mod store;
mod symbols;
mod sync;
mod system;
mod tasks;
mod text;
mod thread;
mod time;
mod topology;
mod traces;
mod transactions;
mod ui_languages;
mod unusual;
mod usb;
mod volume;
mod waiter;
mod watch;
mod zone;

use comun::nt::Status;

/// Win32 `BOOL`.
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
    pub const INVALID_DATA: u32 = 13;
    pub const GEN_FAILURE: u32 = 31;
    pub const INVALID_NAME: u32 = 123;
    pub const LABEL_TOO_LONG: u32 = 154;
    pub const NEGATIVE_SEEK: u32 = 131;
    pub const ALREADY_EXISTS: u32 = 183;
    pub const ENVVAR_NOT_FOUND: u32 = 203;
    pub const IO_INCOMPLETE: u32 = 996;
    pub const IO_PENDING: u32 = 997;
    pub const DIRECTORY: u32 = 267;
    pub const NO_MORE_FILES: u32 = 18;
    pub const BUSY: u32 = 170;
    pub const NO_MORE_ITEMS: u32 = 259;
    pub const NOT_OWNER: u32 = 288;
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
    pub const NO_UNICODE_TRANSLATION: u32 = 1113;
    pub const TIMEOUT: u32 = 1460;
    pub const ALREADY_FIBER: u32 = 1280;
    pub const ALREADY_THREAD: u32 = 1281;
}

comun::runtime!();

#[unsafe(no_mangle)]
pub extern "system" fn inicio_kernel32(_module: u64, reason: u32, _reserved: u64) -> Bool {
    const PROCESS_ATTACH: u32 = 1;
    const THREAD_DETACH: u32 = 3;
    match reason {
        PROCESS_ATTACH => {
            console::start();
            environment::start();
        }
        THREAD_DETACH => process::forget_needs(thread::GetCurrentThreadId()),
        _ => {}
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLastError() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { native::RtlGetLastWin32Error() }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLastError(error: u32) {
    // SAFETY: it has no requirements.
    unsafe { native::RtlSetLastWin32Error(error) }
}

/// Records a Win32 error and returns `FALSE`.
fn fail(error: u32) -> Bool {
    SetLastError(error);
    FALSE
}

/// Converts the result of a call into a `BOOL`, recording the error.
fn finish(result: Result<(), Status>) -> Bool {
    match result {
        Ok(()) => TRUE,
        // SAFETY: it has no requirements.
        Err(status) => fail(unsafe { native::RtlNtStatusToDosError(status) }),
    }
}

fn check(status: Status) -> Bool {
    finish(status.ok().map(drop))
}
