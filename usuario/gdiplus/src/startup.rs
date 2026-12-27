//! Empezar y acabar, y la memoria de los objetos de C++.

use crate::{Failure, api, put};
use comun::user::ProcessHeap;
use core::alloc::{GlobalAlloc, Layout};

type Hook = unsafe extern "system" fn(*mut u64) -> i32;
type Unhook = unsafe extern "system" fn(u64);

#[repr(C)]
pub struct Input {
    version: u32,
    debug: u64,
    /// El programa se encarga de lo que haría el hilo de GDI+.
    is_without_thread: i32,
    is_without_codecs: i32,
}

#[repr(C)]
pub struct Output {
    hook: Hook,
    unhook: Unhook,
}

/// Aquí no hay nada que preparar ni hilo que arrancar: basta con un número que no sea cero.
const TOKEN: u64 = 1;

unsafe extern "system" fn hook(token: *mut u64) -> i32 {
    unsafe { GdiplusNotificationHook(token) }
}

unsafe extern "system" fn unhook(_token: u64) {}

api! {
    fn GdiplusStartup(token: *mut u64, input: *const Input, output: *mut Output) {
        /// `UnsupportedGdiplusVersion` solo se da por encima de la última.
        const LAST: u32 = 3;
        let input = input.as_ref().ok_or(Failure::InvalidParameter)?;
        if !(1..=LAST).contains(&input.version) {
            return Err(Failure::InvalidParameter);
        }
        if input.is_without_thread != 0 {
            put(output, Output { hook, unhook })?;
        }
        put(token, TOKEN)?;
    }

    fn GdiplusNotificationHook(token: *mut u64) {
        put(token, TOKEN)?;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiplusNotificationUnhook(_token: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn GdiplusShutdown(_token: u64) {}

/// Delante de cada bloque va lo que ocupa.
const HEADER: usize = 16;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GdipAlloc(size: usize) -> *mut u8 {
    let Ok(layout) = Layout::from_size_align(size.saturating_add(HEADER), HEADER) else {
        return core::ptr::null_mut();
    };
    unsafe {
        let block = ProcessHeap.alloc_zeroed(layout);
        if block.is_null() {
            return block;
        }
        block.cast::<usize>().write(layout.size());
        block.add(HEADER)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GdipFree(block: *mut u8) {
    if block.is_null() {
        return;
    }
    unsafe {
        let block = block.sub(HEADER);
        let size = block.cast::<usize>().read();
        ProcessHeap.dealloc(block, Layout::from_size_align_unchecked(size, HEADER));
    }
}
