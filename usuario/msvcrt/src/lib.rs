//! Own C library: it acts as `msvcrt.dll` and also, with its names, as `ucrtbase.dll`. Made from
//! the public documentation and from observing what programs write on Windows.

#![no_std]
#![no_builtins]
#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc)]

extern crate alloc;

mod compact;
mod conio;
mod convert;
mod ctype;
mod cxx;
mod environment;
mod errno;
mod files;
mod fma;
mod folders;
mod format;
mod jump;
mod locale;
mod math;
mod memory;
mod multibyte;
mod process;
mod rare;
mod scan;
mod seldom;
mod sort;
mod start;
mod streams;
mod strings;
mod sys;
mod time;
mod types;

comun::runtime!();

/// Exported data the program can change. Those of a C library belong to all threads, without
/// protection.
#[repr(transparent)]
pub struct Global<T>(core::cell::UnsafeCell<T>);

// SAFETY: it is the responsibility of whoever uses it, as in C.
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(value: T) -> Self {
        Self(core::cell::UnsafeCell::new(value))
    }

    pub const fn get(&self) -> *mut T {
        self.0.get()
    }
}

const PROCESS_DETACH: u32 = 0;
const PROCESS_ATTACH: u32 = 1;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_msvcrt(_module: u64, reason: u32, reserved: u64) -> i32 {
    match reason {
        PROCESS_ATTACH => {
            errno::init();
            process::init();
            streams::init();
            environment::init();
            start::init();
        }
        // If the process ends without going through `exit`, what is pending is saved.
        PROCESS_DETACH if reserved != 0 => start::detach(),
        _ => {}
    }
    1
}
