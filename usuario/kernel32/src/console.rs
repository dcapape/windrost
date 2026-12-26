use crate::file::{GetFileType, ReadFile, TYPE_CHARACTER, WriteFile};
use crate::native::parameters;
use crate::text::CP_UTF8;
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use core::ptr;

const STD_INPUT: u32 = -10_i32 as u32;
const STD_OUTPUT: u32 = -11_i32 as u32;
const STD_ERROR: u32 = -12_i32 as u32;

/// Proceso de los finales de línea y ajuste al ancho de la pantalla.
const OUTPUT_MODE: u32 = 3;

fn standard(which: u32) -> Option<&'static mut u64> {
    // SAFETY: los parámetros viven tanto como el proceso, que tiene un solo hilo.
    let parameters = unsafe { &mut *parameters() };
    match which {
        STD_INPUT => Some(&mut parameters.standard_input),
        STD_OUTPUT => Some(&mut parameters.standard_output),
        STD_ERROR => Some(&mut parameters.standard_error),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetStdHandle(which: u32) -> u64 {
    match standard(which) {
        Some(handle) => *handle,
        None => {
            fail(error::INVALID_HANDLE);
            crate::INVALID_HANDLE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetStdHandle(which: u32, new: u64) -> Bool {
    match standard(which) {
        Some(handle) => {
            *handle = new;
            TRUE
        }
        None => fail(error::INVALID_HANDLE),
    }
}

fn is_console(handle: u64) -> bool {
    GetFileType(handle) == TYPE_CHARACTER
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleMode(console: u64, mode: *mut u32) -> Bool {
    if !is_console(console) {
        return fail(error::INVALID_HANDLE);
    }
    unsafe { *mode = OUTPUT_MODE };
    TRUE
}

/// La consola solo tiene un modo: se acepta el actual y se rechazan los demás.
#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleMode(console: u64, mode: u32) -> Bool {
    if !is_console(console) {
        fail(error::INVALID_HANDLE)
    } else if mode != OUTPUT_MODE {
        fail(error::INVALID_PARAMETER)
    } else {
        TRUE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleCP() -> u32 {
    CP_UTF8
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleOutputCP() -> u32 {
    CP_UTF8
}

fn set_code_page(code_page: u32) -> Bool {
    if code_page == CP_UTF8 {
        TRUE
    } else {
        fail(error::INVALID_PARAMETER)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCP(code_page: u32) -> Bool {
    set_code_page(code_page)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleOutputCP(code_page: u32) -> Bool {
    set_code_page(code_page)
}

unsafe fn write(console: u64, text: &[u8], count: u32, written: *mut u32) -> Bool {
    if !is_console(console) {
        return fail(error::INVALID_HANDLE);
    }
    let mut bytes = 0;
    let length = text.len() as u32;
    if unsafe { WriteFile(console, text.as_ptr(), length, &mut bytes, ptr::null_mut()) } == FALSE {
        return FALSE;
    }
    if !written.is_null() {
        unsafe { *written = count };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleA(
    console: u64,
    text: *const u8,
    count: u32,
    written: *mut u32,
    _reserved: u64,
) -> Bool {
    if count == 0 {
        return unsafe { write(console, &[], 0, written) };
    }
    let text = unsafe { core::slice::from_raw_parts(text, count as usize) };
    unsafe { write(console, text, count, written) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleW(
    console: u64,
    text: *const u16,
    count: u32,
    written: *mut u32,
    _reserved: u64,
) -> Bool {
    if count == 0 {
        return unsafe { write(console, &[], 0, written) };
    }
    let text = unsafe { core::slice::from_raw_parts(text, count as usize) };
    let text = String::from_utf16_lossy(text);
    unsafe { write(console, text.as_bytes(), count, written) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleW(
    console: u64,
    target: *mut u16,
    size: u32,
    count: *mut u32,
    _control: u64,
) -> Bool {
    if !is_console(console) {
        return fail(error::INVALID_HANDLE);
    }
    let mut bytes = alloc::vec![0_u8; size as usize];
    let mut read = 0;
    let buffer = bytes.as_mut_ptr();
    if unsafe { ReadFile(console, buffer, size, &mut read, ptr::null_mut()) } == FALSE {
        return FALSE;
    }
    let text = String::from_utf8_lossy(&bytes[..read as usize]);
    let mut length = 0;
    for c in text.encode_utf16() {
        unsafe { *target.add(length) = c };
        length += 1;
    }
    unsafe { *count = length as u32 };
    TRUE
}
