//! Resúmenes, con las funciones de `kernel32.dll`, que ya las tiene.

use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CryptCreateHash(provider: u64, algorithm: u32, key: u64, flags: u32, hash: *mut u64) -> i32;
    fn CryptHashData(hash: u64, data: *const u8, size: u32, flags: u32) -> i32;
    fn CryptGetHashParam(hash: u64, kind: u32, target: *mut u8, size: *mut u32, flags: u32) -> i32;
    fn CryptDestroyHash(hash: u64) -> i32;
}

pub const MD5: u32 = 0x8003;
pub const SHA1: u32 = 0x8004;
pub const SHA256: u32 = 0x800C;
const SHA384: u32 = 0x800D;
const SHA512: u32 = 0x800E;

/// El algoritmo de un identificador de los mensajes firmados.
pub fn from_oid(oid: &str) -> Option<u32> {
    Some(match oid.trim_end_matches('\0') {
        "1.2.840.113549.2.5" => MD5,
        "1.3.14.3.2.26" => SHA1,
        "2.16.840.1.101.3.4.2.1" => SHA256,
        "2.16.840.1.101.3.4.2.2" => SHA384,
        "2.16.840.1.101.3.4.2.3" => SHA512,
        _ => return None,
    })
}

/// El resumen de unos trozos seguidos.
pub fn of(algorithm: u32, parts: &[&[u8]]) -> Vec<u8> {
    /// Cualquiera: todas las funciones las hace el mismo.
    const PROVIDER: u64 = 1;
    const VALUE: u32 = 2;
    const LONGEST: u32 = 64;
    let mut result = alloc::vec![0; LONGEST as usize];
    let (mut hash, mut size) = (0, LONGEST);
    // SAFETY: los punteros valen durante cada llamada, y las longitudes son las suyas.
    unsafe {
        CryptCreateHash(PROVIDER, algorithm, 0, 0, &mut hash);
        for part in parts {
            CryptHashData(hash, part.as_ptr(), part.len() as u32, 0);
        }
        if CryptGetHashParam(hash, VALUE, result.as_mut_ptr(), &mut size, 0) == 0 {
            size = 0;
        }
        CryptDestroyHash(hash);
    }
    result.truncate(size as usize);
    result
}
