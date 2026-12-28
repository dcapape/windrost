//! `crypt32.dll` de mi-os: certificados, almacenes en memoria y la comprobación de las
//! cadenas. De las firmas, las fechas, los usos y los nombres se encarga `webpki`, la
//! misma biblioteca que usa `rustls` en el gestor, y las raíces son las de Mozilla.
//!
//! También traduce de su formato a estructuras y al revés, y guarda secretos con una clave
//! que se queda en el equipo.
//!
//! También abre lo firmado, como la firma de los programas, y hace de `wintrust.dll`.
//!
//! También hace de `bcrypt.dll`, que es lo que usan los programas para cifrar.
//!
//! No sabe si un certificado se ha revocado: a quien lo pregunta le dice que no se sabe.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod ansi_wide;
mod bcrypt;
mod catalog;
mod certificate;
mod chain;
mod decode;
mod der;
mod encode;
mod fields;
mod file;
mod functions;
mod hash;
mod keys;
mod layout;
mod memory;
mod message;
mod more;
mod names;
mod oids;
mod personal;
mod property;
mod protect;
mod signed;
mod store;
mod text;
mod trust;

use alloc::sync::Arc;

comun::runtime!();

type Bool = i32;
type Result<T = ()> = core::result::Result<T, u32>;

/// Los que da `GetLastError`.
mod error {
    pub const INVALID_DATA: u32 = 13;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const MORE_DATA: u32 = 234;
    pub const ACCESS_DENIED: u32 = 0x8007_0005;
    pub const INVALID_ARGUMENT: u32 = 0x8007_0057;
    pub const NOT_FOUND: u32 = 0x8009_2004;
    pub const EXISTS: u32 = 0x8009_2005;
    pub const PENDING_CLOSE: u32 = 0x8009_200F;
    pub const UNEXPECTED_ENCODING: u32 = 0x8009_1005;
    pub const INVALID_MESSAGE_TYPE: u32 = 0x8009_1004;
    pub const INVALID_INDEX: u32 = 0x8009_1008;
    /// También vale para los certificados.
    pub const NO_ATTRIBUTES: u32 = 0x8009_100F;
    pub const NO_MATCH: u32 = 0x8009_2009;
    pub const BAD_TAG: u32 = 0x8009_310B;
    pub const NO_KEY: u32 = 0x8009_200B;
    pub const SELF_SIGNED: u32 = 0x8009_2007;
    pub const BAD_HASH: u32 = 0x8009_1007;
    pub const NO_SIGNER: u32 = 0x8009_200E;
    pub const SIGNER_NOT_FOUND: u32 = 0x8009_100E;
    pub const BAD_SIGNATURE: u32 = 0x8009_0006;
    pub const BAD_ALGORITHM: u32 = 0x8009_0008;
    pub const KEY_NOT_SUPPORTED: u32 = 0x8009_0029;
    pub const INVALID_NAME: u32 = 0x8009_2023;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn SetLastError(error: u32);
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_crypt32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Lo pide la parte de `rustls-rustcrypto` que cifra, que aquí no se usa: comprobar una
/// firma no necesita números aleatorios.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    _target: *mut u8,
    _size: usize,
) -> core::result::Result<(), getrandom::Error> {
    Err(getrandom::Error::UNSUPPORTED)
}

/// Como avisan de los errores casi todas las funciones de esta DLL.
fn finish(result: Result) -> Bool {
    if let Err(error) = result {
        // SAFETY: solo cambia el error del hilo.
        unsafe { SetLastError(error) };
    }
    result.is_ok() as Bool
}

/// `CRYPT_DATA_BLOB` y sus muchos nombres.
#[repr(C)]
#[derive(Clone, Copy)]
struct Blob {
    size: u32,
    data: *const u8,
}

impl Blob {
    /// Señala a unos datos que han de durar tanto como él.
    fn new(data: &[u8]) -> Self {
        Self {
            size: data.len() as u32,
            data: data.as_ptr(),
        }
    }

    /// Los datos de uno que da el programa.
    unsafe fn bytes<'a>(self) -> &'a [u8] {
        match self.data.is_null() {
            true => &[],
            // SAFETY: lo garantiza quien llama.
            false => unsafe { core::slice::from_raw_parts(self.data, self.size as usize) },
        }
    }
}

/// Los objetos que se dan al programa son punteros a un `Arc`: duplicarlos y soltarlos
/// es cambiar la cuenta de referencias.
unsafe fn duplicate<T>(object: *const T) -> *const T {
    if !object.is_null() {
        // SAFETY: quien llama da un objeto que salió de `Arc::into_raw`.
        unsafe { Arc::increment_strong_count(object) };
    }
    object
}

unsafe fn release<T>(object: *const T) {
    if !object.is_null() {
        // SAFETY: igual que arriba, y quien llama renuncia a su referencia.
        unsafe { Arc::decrement_strong_count(object) };
    }
}

/// Texto acabado en un nulo. Los que se pasan a esta DLL son cortos.
unsafe fn ansi<'a>(text: *const u8) -> &'a [u8] {
    // SAFETY: lo garantiza quien llama.
    unsafe { core::ffi::CStr::from_ptr(text.cast()).to_bytes() }
}
