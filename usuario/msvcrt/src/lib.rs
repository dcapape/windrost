//! Biblioteca de C propia: hace de `msvcrt.dll` y también, con sus nombres, de
//! `ucrtbase.dll`. Hecha a partir de la documentación pública y de observar lo que
//! escriben los programas en Windows.

#![no_std]
#![no_builtins]
#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc)]

extern crate alloc;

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
mod process;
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

/// Dato exportado que puede cambiar el programa. Los de una biblioteca de C son de
/// todos los hilos, sin protección.
#[repr(transparent)]
pub struct Global<T>(core::cell::UnsafeCell<T>);

// SAFETY: es responsabilidad de quien lo usa, como en C.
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
        // Si el proceso acaba sin pasar por `exit`, se guarda lo pendiente.
        PROCESS_DETACH if reserved != 0 => start::detach(),
        _ => {}
    }
    1
}
