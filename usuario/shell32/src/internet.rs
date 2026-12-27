//! Lo de bajar cosas de `wininet.dll` y `urlmon.dll`. No está hecho: abrir falla como en un
//! Windows sin conexión, y lo demás, como cuando se le da un identificador que no vale.

const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const INVALID_HANDLE: u32 = 6;
const NAME_NOT_RESOLVED: u32 = 12007;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

macro_rules! fails {
    ($error:expr, $($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            // SAFETY: solo guarda un número.
            unsafe { SetLastError($error) };
            0
        }
    )* };
}

fails! { NAME_NOT_RESOLVED, InternetOpenW }

fails! {
    INVALID_HANDLE,
    InternetConnectW InternetOpenUrlW InternetSetOptionW InternetReadFile InternetCloseHandle
    HttpOpenRequestW HttpSendRequestA HttpQueryInfoW
}

/// Lo que ha contestado el último servidor: nada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetLastResponseInfoA(
    error: *mut u32,
    text: *mut u8,
    size: *mut u32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !error.is_null() {
            *error = 0;
        }
        if !size.is_null() {
            if !text.is_null() && *size > 0 {
                *text = 0;
            }
            *size = 0;
        }
    }
    1
}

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
