//! Las sesiones de direcciones de `urlmon.dll`.

const E_FAIL: i32 = 0x8000_4005_u32 as i32;

/// Sin sesión, un programa no puede añadir sus propias clases de direcciones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetGetSession(
    _mode: u32,
    session: *mut u64,
    _reserved: u32,
) -> i32 {
    if !session.is_null() {
        // SAFETY: lo garantiza quien llama.
        unsafe { *session = 0 };
    }
    E_FAIL
}
