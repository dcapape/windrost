//! `errno` and everything else each thread has separately.

use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

pub const ENOENT: i32 = 2;
pub const E2BIG: i32 = 7;
pub const ENOEXEC: i32 = 8;
pub const EBADF: i32 = 9;
pub const ECHILD: i32 = 10;
pub const EAGAIN: i32 = 11;
pub const ENOMEM: i32 = 12;
pub const EACCES: i32 = 13;
pub const EEXIST: i32 = 17;
pub const EXDEV: i32 = 18;
pub const EINVAL: i32 = 22;
pub const EMFILE: i32 = 24;
pub const ENOSPC: i32 = 28;
pub const EPIPE: i32 = 32;
pub const EDOM: i32 = 33;
pub const ERANGE: i32 = 34;
pub const ENOTEMPTY: i32 = 41;
pub const EILSEQ: i32 = 42;

/// Data of a thread.
pub struct ThreadData {
    pub errno: i32,
    pub os_error: u32,
    pub random: u32,
    pub token: u64,
    pub wide_token: u64,
    pub message: Vec<u8>,
    pub wide_message: Vec<u16>,
    pub date: crate::time::Date,
    pub date_text: [u8; 32],
    pub wide_date_text: [u16; 32],
    /// The exception being handled and its context (`__current_exception`).
    pub exception: [u64; 2],
    pub catches: Vec<crate::cxx::Catching>,
    /// The C++ exceptions it has thrown and nobody has caught yet.
    pub flying: i32,
    /// What `_ecvt` and `_fcvt` give.
    pub digits: Vec<u8>,
}

static INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

extern "system" fn release(data: u64) {
    // SAFETY: it is a block from `thread_data`, and the thread will not use it any more.
    drop(unsafe { Box::from_raw(data as *mut ThreadData) });
}

pub fn init() {
    // SAFETY: it has no requirements.
    INDEX.store(unsafe { FlsAlloc(release) }, Ordering::Relaxed);
}

/// Data of the current thread. The reference must not be stored.
pub fn thread_data() -> &'static mut ThreadData {
    let index = INDEX.load(Ordering::Relaxed);
    // SAFETY: each thread only receives its own, and they live as long as it does.
    unsafe {
        let error = GetLastError();
        let mut data = FlsGetValue(index) as *mut ThreadData;
        if data.is_null() {
            data = Box::into_raw(Box::new(ThreadData {
                errno: 0,
                os_error: 0,
                random: 1,
                token: 0,
                wide_token: 0,
                message: Vec::new(),
                wide_message: Vec::new(),
                date: Default::default(),
                date_text: [0; 32],
                wide_date_text: [0; 32],
                exception: [0; 2],
                catches: Vec::new(),
                flying: 0,
                digits: Vec::new(),
            }));
            FlsSetValue(index, data as u64);
        }
        // Querying them must not change the last Windows error.
        SetLastError(error);
        &mut *data
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

pub fn set(value: i32) {
    thread_data().errno = value;
}

/// Translates a Windows error.
pub fn from_windows(error: u32) -> i32 {
    match error {
        1 | 87 | 131 => EINVAL,
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => ENOENT,
        4 => EMFILE,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => EACCES,
        6 | 114 | 130 => EBADF,
        7..=9 | 14 | 164 | 1816 => ENOMEM,
        10 => E2BIG,
        11 | 188..=202 => ENOEXEC,
        17 => EXDEV,
        80 | 183 => EEXIST,
        89 | 215 => EAGAIN,
        109 | 232 => EPIPE,
        112 => ENOSPC,
        128 | 129 => ECHILD,
        145 => ENOTEMPTY,
        _ => EINVAL,
    }
}

/// Records the last Windows error and returns its equivalent.
pub fn from_last() -> i32 {
    // SAFETY: it has no requirements.
    let error = unsafe { GetLastError() };
    let data = thread_data();
    data.os_error = error;
    data.errno = from_windows(error);
    data.errno
}

#[unsafe(no_mangle)]
pub extern "C" fn _errno() -> *mut i32 {
    &mut thread_data().errno
}

#[unsafe(no_mangle)]
pub extern "C" fn __doserrno() -> *mut u32 {
    &mut thread_data().os_error
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_errno(value: i32) -> i32 {
    set(value);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_errno(value: *mut i32) -> i32 {
    unsafe { *value = thread_data().errno };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_doserrno(target: *mut u32) -> i32 {
    if target.is_null() {
        return EINVAL;
    }
    unsafe { *target = *__doserrno() };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_doserrno(value: u32) -> i32 {
    thread_data().os_error = value;
    0
}

/// The Windows texts, which programs may compare.
const MESSAGES: [&core::ffi::CStr; 44] = [
    c"No error",
    c"Operation not permitted",
    c"No such file or directory",
    c"No such process",
    c"Interrupted function call",
    c"Input/output error",
    c"No such device or address",
    c"Arg list too long",
    c"Exec format error",
    c"Bad file descriptor",
    c"No child processes",
    c"Resource temporarily unavailable",
    c"Not enough space",
    c"Permission denied",
    c"Bad address",
    c"Unknown error",
    c"Resource device",
    c"File exists",
    c"Improper link",
    c"No such device",
    c"Not a directory",
    c"Is a directory",
    c"Invalid argument",
    c"Too many open files in system",
    c"Too many open files",
    c"Inappropriate I/O control operation",
    c"Unknown error",
    c"File too large",
    c"No space left on device",
    c"Invalid seek",
    c"Read-only file system",
    c"Too many links",
    c"Broken pipe",
    c"Domain error",
    c"Result too large",
    c"Unknown error",
    c"Resource deadlock avoided",
    c"Unknown error",
    c"Filename too long",
    c"No locks available",
    c"Function not implemented",
    c"Directory not empty",
    c"Illegal byte sequence",
    c"Unknown error",
];

#[repr(transparent)]
pub struct Pointers<const N: usize>([*const i8; N]);

// SAFETY: apuntan a textos constantes.
unsafe impl<const N: usize> Sync for Pointers<N> {}

#[unsafe(no_mangle)]
pub static _sys_nerr: i32 = 43;

#[unsafe(no_mangle)]
pub static _sys_errlist: Pointers<44> = {
    let mut list = [core::ptr::null(); 44];
    let mut index = 0;
    while index < 44 {
        list[index] = MESSAGES[index].as_ptr();
        index += 1;
    }
    Pointers(list)
};

#[unsafe(no_mangle)]
pub extern "C" fn __sys_nerr() -> *const i32 {
    &_sys_nerr
}

#[unsafe(no_mangle)]
pub extern "C" fn __sys_errlist() -> *const *const u8 {
    _sys_errlist.0.as_ptr().cast()
}

pub fn message(error: i32) -> &'static [u8] {
    let index = usize::try_from(error).unwrap_or(43).min(43);
    MESSAGES[index].to_bytes()
}

#[unsafe(no_mangle)]
pub extern "C" fn strerror(error: i32) -> *const u8 {
    let data = thread_data();
    data.message = [message(error), &[0]].concat();
    data.message.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn _wcserror(error: i32) -> *const u16 {
    let data = thread_data();
    let text = message(error).iter().map(|&c| c as u16);
    data.wide_message = text.chain([0]).collect();
    data.wide_message.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strerror_s(buffer: *mut u8, size: usize, error: i32) -> i32 {
    if buffer.is_null() || size == 0 {
        return EINVAL;
    }
    let text = message(error);
    let count = text.len().min(size - 1);
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), count);
        *buffer.add(count) = 0;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn perror(prefix: *const u8) {
    let mut text = Vec::new();
    let prefix = unsafe { crate::strings::bytes(prefix) };
    if !prefix.is_empty() {
        text.extend(prefix);
        text.extend(b": ");
    }
    text.extend(message(thread_data().errno));
    text.push(b'\n');
    crate::streams::write_error(&text);
}
