//! Hashes of the old encryption library of `advapi32` (`CryptCreateHash` and the rest): MD5, SHA-1
//! and SHA-2, with the RustCrypto libraries. Without keys: `HMAC` is not here, and the answer is
//! that it is unknown.

use crate::{Bool, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::vec::Vec;
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

const BAD_HASH_STATE: u32 = 0x8009_000C;
const BAD_ALGORITHM: u32 = 0x8009_0008;
const BAD_PARAMETER_KIND: u32 = 0x8009_000A;

#[derive(Clone)]
enum Kind {
    Md5(Md5),
    Sha1(Sha1),
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
}

/// What is behind an `HCRYPTHASH`.
#[derive(Clone)]
struct Hash {
    algorithm: u32,
    kind: Kind,
    /// The result, once requested: from then on it accepts no more data.
    result: Option<Vec<u8>>,
}

impl Kind {
    fn new(algorithm: u32) -> Option<Self> {
        Some(match algorithm {
            0x8003 => Self::Md5(Md5::new()),
            0x8004 => Self::Sha1(Sha1::new()),
            0x800C => Self::Sha256(Sha256::new()),
            0x800D => Self::Sha384(Sha384::new()),
            0x800E => Self::Sha512(Sha512::new()),
            _ => return None,
        })
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Md5(hash) => hash.update(data),
            Self::Sha1(hash) => hash.update(data),
            Self::Sha256(hash) => hash.update(data),
            Self::Sha384(hash) => hash.update(data),
            Self::Sha512(hash) => hash.update(data),
        }
    }

    fn finish(&self) -> Vec<u8> {
        match self {
            Self::Md5(hash) => hash.clone().finalize().to_vec(),
            Self::Sha1(hash) => hash.clone().finalize().to_vec(),
            Self::Sha256(hash) => hash.clone().finalize().to_vec(),
            Self::Sha384(hash) => hash.clone().finalize().to_vec(),
            Self::Sha512(hash) => hash.clone().finalize().to_vec(),
        }
    }

    fn size(&self) -> u32 {
        match self {
            Self::Md5(_) => 16,
            Self::Sha1(_) => 20,
            Self::Sha256(_) => 32,
            Self::Sha384(_) => 48,
            Self::Sha512(_) => 64,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCreateHash(
    provider: u64,
    algorithm: u32,
    key: u64,
    _flags: u32,
    result: *mut u64,
) -> Bool {
    if provider == 0 || result.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let kind = Kind::new(algorithm).filter(|_| key == 0);
    let Some(kind) = kind else {
        return fail(BAD_ALGORITHM);
    };
    let hash = Box::new(Hash {
        algorithm,
        kind,
        result: None,
    });
    unsafe { *result = Box::into_raw(hash) as u64 };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashData(
    hash: u64,
    data: *const u8,
    size: u32,
    _flags: u32,
) -> Bool {
    if hash == 0 || data.is_null() && size != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: it comes from `CryptCreateHash`, and a program does not use it from two threads at
    // once.
    let hash = unsafe { &mut *(hash as *mut Hash) };
    if hash.result.is_some() {
        return fail(BAD_HASH_STATE);
    }
    if size != 0 {
        hash.kind
            .update(unsafe { core::slice::from_raw_parts(data, size as usize) });
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetHashParam(
    hash: u64,
    parameter: u32,
    target: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> Bool {
    const ALGORITHM: u32 = 1;
    const VALUE: u32 = 2;
    const SIZE: u32 = 4;
    if hash == 0 || size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: same as above.
    let hash = unsafe { &mut *(hash as *mut Hash) };
    let needed = match parameter {
        VALUE => hash.kind.size(),
        ALGORITHM | SIZE => 4,
        _ => return fail(BAD_PARAMETER_KIND),
    };
    let room = unsafe { size.replace(needed) };
    if target.is_null() {
        return TRUE;
    }
    if room < needed {
        return fail(error::MORE_DATA);
    }
    let data = match parameter {
        ALGORITHM => &hash.algorithm.to_le_bytes(),
        SIZE => &hash.kind.size().to_le_bytes(),
        _ => &hash.result.get_or_insert_with(|| hash.kind.finish())[..],
    };
    unsafe { target.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    TRUE
}

/// Only the result can be set, to sign one made elsewhere.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSetHashParam(
    hash: u64,
    parameter: u32,
    data: *const u8,
    _flags: u32,
) -> Bool {
    const VALUE: u32 = 2;
    if hash == 0 || data.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if parameter != VALUE {
        return fail(BAD_PARAMETER_KIND);
    }
    // SAFETY: as above, and the data is as long as that hash.
    unsafe {
        let hash = &mut *(hash as *mut Hash);
        let size = hash.kind.size() as usize;
        hash.result = Some(core::slice::from_raw_parts(data, size).to_vec());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDestroyHash(hash: u64) -> Bool {
    if hash == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: it comes from `CryptCreateHash`, and is not used again.
    drop(unsafe { Box::from_raw(hash as *mut Hash) });
    TRUE
}

/// Another one just like it, which continues on its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDuplicateHash(
    hash: u64,
    _reserved: u64,
    _flags: u32,
    result: *mut u64,
) -> Bool {
    if hash == 0 || result.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: it comes from `CryptCreateHash`.
    unsafe {
        let copy = (*(hash as *const Hash)).clone();
        *result = Box::into_raw(Box::new(copy)) as u64;
    }
    TRUE
}
