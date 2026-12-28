//! The address sessions of `urlmon.dll`.

const E_FAIL: i32 = 0x8000_4005_u32 as i32;

/// Without a session, a program cannot add its own kinds of addresses.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetGetSession(
    _mode: u32,
    session: *mut u64,
    _reserved: u32,
) -> i32 {
    if !session.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *session = 0 };
    }
    E_FAIL
}
