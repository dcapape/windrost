//! Funciones para programas antiguos, y otras que solo juntan lo que ya dicen las demás.

use crate::class::GetClassLongPtrW;
use crate::input::VkKeyScanW;
use crate::native::*;
use crate::{Bool, FALSE, TRUE};

/// Las dos páginas de códigos son UTF-8, así que no hay nada que convertir.
unsafe fn copy_text(source: *const u8, target: *mut u8) -> Bool {
    if source.is_null() || target.is_null() {
        return FALSE;
    }
    unsafe {
        let text = core::ffi::CStr::from_ptr(source.cast()).to_bytes_with_nul();
        // Pueden ser el mismo sitio.
        target.copy_from(text.as_ptr(), text.len());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharToOemA(source: *const u8, target: *mut u8) -> Bool {
    unsafe { copy_text(source, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OemToCharA(source: *const u8, target: *mut u8) -> Bool {
    unsafe { copy_text(source, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OemToCharBuffA(
    source: *const u8,
    target: *mut u8,
    count: u32,
) -> Bool {
    if source.is_null() || target.is_null() {
        return FALSE;
    }
    unsafe { target.copy_from(source, count as usize) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharToOemBuffA(
    source: *const u8,
    target: *mut u8,
    count: u32,
) -> Bool {
    unsafe { OemToCharBuffA(source, target, count) }
}

/// En el sitio cabe un byte por carácter, y en UTF-8 solo son así los de ASCII.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharToOemBuffW(
    source: *const u16,
    target: *mut u8,
    count: u32,
) -> Bool {
    if source.is_null() || target.is_null() {
        return FALSE;
    }
    for at in 0..count as usize {
        // SAFETY: lo garantiza quien llama. Pueden ser el mismo sitio: se lee antes.
        unsafe {
            let unit = source.add(at).read();
            *target.add(at) = if unit < 0x80 { unit as u8 } else { b'?' };
        }
    }
    TRUE
}

/// Solo hay una distribución de teclado.
#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanExW(unit: u16, _layout: u64) -> i16 {
    VkKeyScanW(unit)
}

/// `WINDOWINFO`.
#[repr(C)]
pub struct WindowInformation {
    size: u32,
    frame: Rect,
    client: Rect,
    style: u32,
    ex_style: u32,
    status: u32,
    border_width: u32,
    border_height: u32,
    class: u16,
    version: u16,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowInfo(window: u64, target: *mut WindowInformation) -> Bool {
    const CLASS_ATOM: i32 = -32;
    const VERSION: u16 = 0x500;
    let Some(found) = info(window) else {
        set_error(error::INVALID_WINDOW);
        return FALSE;
    };
    if target.is_null() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let border = (found.client.left - found.frame.left).max(0) as u32;
    // SAFETY: lo garantiza quien llama.
    let target = unsafe { &mut *target };
    // El tamaño se queda como estaba.
    *target = WindowInformation {
        size: target.size,
        frame: found.frame,
        client: found.client,
        style: found.style,
        ex_style: found.ex_style,
        status: (state().active == window) as u32,
        border_width: border,
        border_height: border,
        class: GetClassLongPtrW(window, CLASS_ATOM) as u16,
        version: VERSION,
    };
    TRUE
}
