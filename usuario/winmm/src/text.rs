//! Textos que van y vienen.

use alloc::string::String;
use alloc::vec::Vec;

/// Un texto acabado en nulo, con el nulo. Vacío si no hay.
pub unsafe fn wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return [0].into();
    }
    // SAFETY: lo garantiza quien llama.
    let bytes = unsafe { core::ffi::CStr::from_ptr(text.cast()) }.to_bytes();
    let text = String::from_utf8_lossy(bytes);
    text.encode_utf16().chain([0]).collect()
}

/// Copia lo que quepa, siempre con su nulo.
pub unsafe fn give(text: &str, target: *mut u16, size: u32) {
    if target.is_null() || size == 0 {
        return;
    }
    let mut at = 0;
    for unit in text.encode_utf16().take(size as usize - 1) {
        // SAFETY: caben `size`.
        unsafe { *target.add(at) = unit };
        at += 1;
    }
    // SAFETY: queda sitio para el nulo.
    unsafe { *target.add(at) = 0 };
}

/// Los textos de aquí son de ASCII.
pub unsafe fn give_narrow(text: &str, target: *mut u8, size: u32) {
    if target.is_null() || size == 0 {
        return;
    }
    let count = text.len().min(size as usize - 1);
    // SAFETY: caben `size`.
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
    }
}
