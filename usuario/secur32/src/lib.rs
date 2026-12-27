//! `secur32.dll` de mi-os. Da acceso a los protocolos de seguridad de Windows, como
//! el TLS de `schannel`, y aquí no hay ninguno: los programas pueden cargarla, y al
//! pedir uno reciben el error de que no está. Los que traen su propio TLS no la usan.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

use core::ptr;

comun::runtime!();

const SEC_E_SECPKG_NOT_FOUND: u32 = 0x8009_0305;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_secur32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Todas dan el mismo error: sin protocolos tampoco hay sesiones que cerrar.
macro_rules! no_packages {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            SEC_E_SECPKG_NOT_FOUND
        }
    )* };
}

no_packages! {
    AcceptSecurityContext AcquireCredentialsHandleA AcquireCredentialsHandleW
    ApplyControlToken CompleteAuthToken DecryptMessage DeleteSecurityContext EncryptMessage
    FreeContextBuffer FreeCredentialsHandle InitializeSecurityContextA
    InitializeSecurityContextW QueryContextAttributesA QueryContextAttributesW
    QuerySecurityPackageInfoA QuerySecurityPackageInfoW
}

/// La lista de protocolos, vacía.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateSecurityPackagesW(count: *mut u32, list: *mut u64) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *count = 0;
        *list = 0;
    }
    0
}

/// Las sesiones iniciadas: ninguna, porque en mi-os nadie se identifica al entrar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaEnumerateLogonSessions(count: *mut u32, list: *mut u64) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *count = 0;
        *list = 0;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaGetLogonSessionData(_session: u64, _data: u64) -> u32 {
    const NO_SUCH_LOGON_SESSION: u32 = 0xC000_005F;
    NO_SUCH_LOGON_SESSION
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaFreeReturnBuffer(_buffer: u64) -> u32 {
    0
}

/// `SecurityFunctionTable`: la versión y punteros a las funciones de esta DLL.
#[repr(C)]
pub struct Functions {
    version: u32,
    list: Function,
    others: [Function; 31],
}

type Function = *const ();

// SAFETY: no cambia nunca.
unsafe impl Sync for Functions {}

static FUNCTIONS: Functions = Functions {
    version: 1,
    list: EnumerateSecurityPackagesW as *const (),
    others: [AcquireCredentialsHandleW as *const (); 31],
};

#[unsafe(no_mangle)]
pub extern "system" fn InitSecurityInterfaceW() -> *const Functions {
    ptr::from_ref(&FUNCTIONS)
}

#[unsafe(no_mangle)]
pub extern "system" fn InitSecurityInterfaceA() -> *const Functions {
    ptr::from_ref(&FUNCTIONS)
}

/// El nombre del usuario en un dominio. No hay ninguno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameExA(_form: i32, _name: *mut u8, size: *mut u32) -> u8 {
    const NONE_MAPPED: u32 = 1332;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetLastError(error: u32);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *size = 0;
        SetLastError(NONE_MAPPED);
    }
    0
}
