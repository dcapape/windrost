//! Sacar claves de una contraseña o de otra clave.

use super::digest::{Kind as HashKind, keyed, with_hash};
use super::{
    Algorithm, INVALID_PARAMETER, NOT_SUPPORTED, Object, Result, bytes, deliver, object, status,
    with_provider,
};
use crate::ansi_wide::same;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::user::Lock;
use core::{ptr, slice};
use hmac::{Hmac, KeyInit, Mac};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Pbkdf2,
    Counter,
    Hkdf,
}

pub struct Seed {
    kind: Kind,
    secret: Vec<u8>,
    /// Lo que HKDF pide como propiedades: el resumen y, después, la clave intermedia.
    hkdf: Lock<(Option<HashKind>, Option<Vec<u8>>)>,
}

impl Clone for Seed {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            secret: self.secret.clone(),
            hkdf: Lock::new(self.hkdf.lock().clone()),
        }
    }
}

impl Seed {
    pub fn new(kind: Kind, secret: &[u8]) -> Self {
        Self {
            kind,
            secret: secret.to_vec(),
            hkdf: Lock::new((None, None)),
        }
    }

    pub fn set(&self, name: &[u16], value: &[u8]) -> Result {
        if self.kind != Kind::Hkdf {
            return Err(NOT_SUPPORTED);
        }
        let mut hkdf = self.hkdf.lock();
        if same(name, "HkdfHashAlgorithm") {
            hkdf.0 = Some(hash_named(value)?);
            return Ok(());
        }
        let hash = hkdf.0.ok_or(INVALID_PARAMETER)?;
        hkdf.1 = Some(if same(name, "HkdfSaltAndFinalize") {
            keyed(hash, value, &[&self.secret])
        } else if same(name, "HkdfPrkAndFinalize") {
            self.secret.clone()
        } else {
            return Err(NOT_SUPPORTED);
        });
        Ok(())
    }
}

/// El nombre de un resumen, dado como datos.
pub fn hash_named(value: &[u8]) -> Result<HashKind> {
    let (units, _) = value.as_chunks();
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let name = units.split(|&unit| unit == 0).next().unwrap_or_default();
    HashKind::named(name).ok_or(INVALID_PARAMETER)
}

fn pbkdf2(kind: HashKind, password: &[u8], salt: &[u8], count: u64, target: &mut [u8]) {
    with_hash!(kind, Hash => {
        // Una clave de cualquier tamaño vale.
        let Ok(start) = Hmac::<Hash>::new_from_slice(password) else {
            return;
        };
        for (index, part) in target.chunks_mut(kind.size()).enumerate() {
            let mut mac = start.clone();
            mac.update(salt);
            mac.update(&(index as u32 + 1).to_be_bytes());
            let mut last = mac.finalize().into_bytes();
            let mut sum = last;
            for _ in 1..count {
                let mut mac = start.clone();
                mac.update(&last);
                last = mac.finalize().into_bytes();
                for (a, b) in sum.iter_mut().zip(&last) {
                    *a ^= b;
                }
            }
            part.copy_from_slice(&sum[..part.len()]);
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDeriveKeyPBKDF2(
    algorithm: u64,
    password: *const u8,
    password_size: u32,
    salt: *const u8,
    salt_size: u32,
    count: u64,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> Status {
    if target.is_null() || size == 0 || count == 0 {
        return INVALID_PARAMETER;
    }
    status(unsafe {
        with_provider(algorithm, |provider| {
            // Tiene que estar abierto para llevar clave.
            let Algorithm::Hash(kind) = provider.algorithm else {
                return Err(NOT_SUPPORTED);
            };
            if !provider.is_keyed {
                return Err(INVALID_PARAMETER);
            }
            let (password, salt) = (bytes(password, password_size), bytes(salt, salt_size));
            let target = slice::from_raw_parts_mut(target, size as usize);
            pbkdf2(kind, password, salt, count, target);
            Ok(())
        })
    })
}

/// `BCryptBuffer`.
#[repr(C)]
struct Parameter {
    size: u32,
    kind: u32,
    data: *const u8,
}

/// `BCryptBufferDesc`.
#[repr(C)]
pub struct Parameters {
    version: u32,
    count: u32,
    list: *const Parameter,
}

impl Parameters {
    pub unsafe fn find(&self, kind: u32) -> Option<&[u8]> {
        let list = unsafe { slice::from_raw_parts(self.list, self.count as usize) };
        let found = list.iter().find(|parameter| parameter.kind == kind)?;
        Some(unsafe { bytes(found.data, found.size) })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptKeyDerivation(
    key: u64,
    parameters: *const Parameters,
    target: *mut u8,
    size: u32,
    result: *mut u32,
    _flags: u32,
) -> Status {
    status(unsafe { derive(key, parameters, target, size, result) })
}

unsafe fn derive(
    key: u64,
    parameters: *const Parameters,
    target: *mut u8,
    size: u32,
    result: *mut u32,
) -> Result {
    const HASH: u32 = 0;
    const LABEL: u32 = 0xD;
    const CONTEXT: u32 = 0xE;
    const SALT: u32 = 0xF;
    const COUNT: u32 = 0x10;
    const INFO: u32 = 0x14;
    const DEFAULT_COUNT: u64 = 10_000;
    let Object::Seed(seed) = (unsafe { object(key)? }) else {
        return Err(NOT_SUPPORTED);
    };
    let empty = Parameters {
        version: 0,
        count: 0,
        list: ptr::NonNull::dangling().as_ptr(),
    };
    let parameters = unsafe { parameters.as_ref() }.unwrap_or(&empty);
    let find = |kind| unsafe { parameters.find(kind) }.unwrap_or_default();
    let mut derived = alloc::vec![0; size as usize];
    match seed.kind {
        Kind::Pbkdf2 => {
            let count = find(COUNT)
                .try_into()
                .map_or(DEFAULT_COUNT, u64::from_le_bytes);
            let hash = hash_named(find(HASH))?;
            pbkdf2(hash, &seed.secret, find(SALT), count, &mut derived);
        }
        Kind::Counter => {
            let hash = hash_named(find(HASH))?;
            let bits = (size * 8).to_be_bytes();
            for (index, part) in derived.chunks_mut(hash.size()).enumerate() {
                let number = (index as u32 + 1).to_be_bytes();
                let parts = [&number, find(LABEL), &[0], find(CONTEXT), &bits];
                part.copy_from_slice(&keyed(hash, &seed.secret, &parts)[..part.len()]);
            }
        }
        Kind::Hkdf => {
            let (hash, middle) = seed.hkdf.lock().clone();
            let (Some(hash), Some(middle)) = (hash, middle) else {
                return Err(INVALID_PARAMETER);
            };
            if derived.len() > hash.size() * 255 {
                return Err(INVALID_PARAMETER);
            }
            let mut last = Vec::new();
            for (index, part) in derived.chunks_mut(hash.size()).enumerate() {
                last = keyed(hash, &middle, &[&last, find(INFO), &[index as u8 + 1]]);
                part.copy_from_slice(&last[..part.len()]);
            }
        }
    }
    unsafe { deliver(&derived, target, size, result) }
}
