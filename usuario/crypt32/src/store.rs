//! Almacenes de certificados. Todos están en la memoria del programa: los del sistema
//! se abren vacíos y no se pueden cambiar, porque no hay dónde guardarlos.

use crate::certificate::{self, Certificate, Data};
use crate::{Blob, Bool, Result, duplicate, error, finish, release};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::mem::ManuallyDrop;
use core::ptr;

pub struct Store {
    certificates: Lock<Vec<Arc<Data>>>,
    read_only: bool,
}

/// Qué hacer si el certificado ya está.
mod add {
    pub const NEW: u32 = 1;
    pub const USE_EXISTING: u32 = 2;
    pub const REPLACE_EXISTING: u32 = 3;
    pub const ALWAYS: u32 = 4;
    pub const REPLACE_EXISTING_INHERIT: u32 = 5;
    pub const NEWER: u32 = 6;
    pub const NEWER_INHERIT: u32 = 7;
}

/// Qué se busca. Las que comparan nombres dicen además si el propio o el del emisor.
mod find {
    pub const ANY: u32 = 0;
    pub const HASH: u32 = 0x1_0000;
    pub const NAME: u32 = 0x2_0007;
    pub const ISSUER_NAME: u32 = 0x2_0004;
    pub const TEXT: u32 = 0x8_0007;
    pub const ISSUER_TEXT: u32 = 0x8_0004;
    pub const CERTIFICATE: u32 = 0xB_0000;
    pub const ISSUER_OF: u32 = 0xC_0000;
    pub const SAME: u32 = 0xD_0000;
}

impl Store {
    /// Uno nuevo con esos certificados.
    pub fn with(certificates: Vec<Arc<Data>>) -> Arc<Self> {
        Arc::new(Self {
            certificates: Lock::new(certificates),
            read_only: false,
        })
    }

    pub fn certificates(&self) -> Vec<Arc<Data>> {
        self.certificates.lock().clone()
    }

    /// Dice en qué posición queda, y cuál: puede ser el que ya estaba.
    fn add(&self, data: Arc<Data>, disposition: u32) -> Result<(usize, Arc<Data>)> {
        if self.read_only {
            return Err(error::ACCESS_DENIED);
        }
        let mut list = self.certificates.lock();
        let existing = list.iter().position(|other| other.is_same(&data));
        let index = match (disposition, existing) {
            (add::ALWAYS, _) | (add::NEW..=add::NEWER_INHERIT, None) => {
                list.push(data);
                list.len() - 1
            }
            (add::USE_EXISTING, Some(index)) => index,
            (add::REPLACE_EXISTING | add::REPLACE_EXISTING_INHERIT, Some(index)) => {
                list[index] = data;
                index
            }
            (add::NEWER | add::NEWER_INHERIT, Some(index))
                if data.not_before() > list[index].not_before() =>
            {
                list[index] = data;
                index
            }
            (add::NEW | add::NEWER | add::NEWER_INHERIT, Some(_)) => return Err(error::EXISTS),
            _ => return Err(error::INVALID_ARGUMENT),
        };
        Ok((index, list[index].clone()))
    }
}

/// El almacén del programa, sin quitarle su referencia.
pub unsafe fn borrow(store: *const Store) -> Option<ManuallyDrop<Arc<Store>>> {
    // SAFETY: quien llama da uno que salió de `Arc::into_raw`.
    (!store.is_null()).then(|| ManuallyDrop::new(unsafe { Arc::from_raw(store) }))
}

unsafe fn add(
    store: *const Store,
    data: Result<Arc<Data>>,
    disposition: u32,
    added: *mut *const Certificate,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let store = unsafe { borrow(store) };
    let result = data.and_then(|data| match store {
        Some(store) => {
            let (index, data) = store.add(data, disposition)?;
            Ok(Certificate::new(data, Some(((*store).clone(), index))))
        }
        // Sin almacén solo se pide el contexto.
        None => Ok(Certificate::new(data, None)),
    });
    let (result, certificate) = match result {
        Ok(certificate) => (Ok(()), Some(certificate)),
        Err(error) => (Err(error), None),
    };
    if !added.is_null() {
        // SAFETY: igual que arriba.
        unsafe { added.write(certificate.map_or(ptr::null(), Arc::into_raw)) };
    }
    finish(result)
}

/// El nombre de un almacén del sistema, en ASCII y en mayúsculas.
unsafe fn system_name(name: *const u8, wide: bool) -> String {
    let unit = |index: usize| {
        // SAFETY: quien llama garantiza que acaba en un nulo.
        unsafe {
            match wide {
                true => name.cast::<u16>().add(index).read_unaligned(),
                false => name.add(index).read() as u16,
            }
        }
    };
    let units = (0..).map(unit).take_while(|&unit| unit != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('?').to_ascii_uppercase())
        .collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenStore(
    provider: *const u8,
    _encoding: u32,
    _cryptography: u64,
    _flags: u32,
    parameter: *const u8,
) -> *const Store {
    const MEMORY: usize = 2;
    const SYSTEM_A: usize = 9;
    const SYSTEM: usize = 10;
    let read_only = match provider.addr() {
        MEMORY => Ok(false),
        kind @ (SYSTEM_A | SYSTEM) if !parameter.is_null() => {
            // SAFETY: lo garantiza quien llama.
            match unsafe { system_name(parameter, kind == SYSTEM) }.as_str() {
                // De las raíces solo se tienen el nombre y la clave, no el certificado
                // que habría que enseñar. Decir que no hay ninguna sería mentir.
                "ROOT" | "AUTHROOT" => Err(error::FILE_NOT_FOUND),
                _ => Ok(true),
            }
        }
        SYSTEM_A | SYSTEM => Err(error::INVALID_ARGUMENT),
        _ => Err(error::FILE_NOT_FOUND),
    };
    match read_only {
        Ok(read_only) => Arc::into_raw(Arc::new(Store {
            certificates: Lock::new(Vec::new()),
            read_only,
        })),
        Err(error) => {
            finish(Err(error));
            ptr::null()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateStore(store: *const Store) -> *const Store {
    // SAFETY: lo garantiza quien llama.
    unsafe { duplicate(store) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCloseStore(store: *const Store, flags: u32) -> Bool {
    const CHECK: u32 = 2;
    // SAFETY: lo garantiza quien llama.
    let shared = unsafe { borrow(store) }.is_some_and(|store| Arc::strong_count(&store) > 1);
    // SAFETY: igual que arriba.
    unsafe { release(store) };
    finish(match shared && flags & CHECK != 0 {
        true => Err(error::PENDING_CLOSE),
        false => Ok(()),
    })
}

/// Da el siguiente a `previous`, y suelta este.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumCertificatesInStore(
    store: *const Store,
    previous: *const Certificate,
) -> *const Certificate {
    // SAFETY: lo garantiza quien llama.
    let (store, index) = unsafe {
        let index = previous.as_ref().map_or(0, |previous| previous.index + 1);
        release(previous);
        (borrow(store), index)
    };
    let next = store.and_then(|store| {
        let data = store.certificates.lock().get(index)?.clone();
        Some(Certificate::new(data, Some(((*store).clone(), index))))
    });
    match next {
        Some(certificate) => Arc::into_raw(certificate),
        None => {
            finish(Err(error::NOT_FOUND));
            ptr::null()
        }
    }
}

/// Si un certificado es el que se busca. `None` si eso no se sabe buscar.
unsafe fn matches(data: &Data, kind: u32, wanted: *const u8) -> Option<bool> {
    if kind == find::ANY {
        return Some(true);
    }
    if wanted.is_null() {
        return None;
    }
    // SAFETY: quien llama garantiza que `wanted` es lo que pide cada clase.
    unsafe {
        let blob = || {
            let blob = wanted.cast::<Blob>().read_unaligned();
            core::slice::from_raw_parts(blob.data, blob.size as usize)
        };
        let context = || &(*wanted.cast::<Certificate>()).data;
        Some(match kind {
            find::HASH => data.hash(crate::hash::SHA1) == blob(),
            find::NAME => data.subject() == blob(),
            find::ISSUER_NAME => data.issuer() == blob(),
            find::TEXT | find::ISSUER_TEXT => {
                let name = match kind {
                    find::TEXT => data.subject(),
                    _ => data.issuer(),
                };
                let text = system_name(wanted, true).to_lowercase();
                crate::names::searchable(name).contains(&text)
            }
            find::CERTIFICATE => data.is_described_by(wanted.cast()),
            find::ISSUER_OF => data.subject() == context().issuer(),
            find::SAME => data.is_same(context()),
            _ => return None,
        })
    }
}

/// Da el primero que lo cumpla detrás de `previous`, y suelta este.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindCertificateInStore(
    store: *const Store,
    _encoding: u32,
    _flags: u32,
    kind: u32,
    wanted: *const u8,
    previous: *const Certificate,
) -> *const Certificate {
    // SAFETY: lo garantiza quien llama.
    let mut found = unsafe { CertEnumCertificatesInStore(store, previous) };
    // SAFETY: igual que arriba, y `found` lo acaba de dar la de enumerar.
    unsafe {
        while let Some(certificate) = found.as_ref() {
            match matches(&certificate.data, kind, wanted) {
                Some(true) => return found,
                Some(false) => found = CertEnumCertificatesInStore(store, found),
                None => {
                    release(found);
                    finish(Err(error::NOT_FOUND));
                    return ptr::null();
                }
            }
        }
    }
    found
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddCertificateContextToStore(
    store: *const Store,
    certificate: *const Certificate,
    disposition: u32,
    added: *mut *const Certificate,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = certificate.as_ref().map(|found| found.data.clone());
        add(
            store,
            data.ok_or(error::INVALID_ARGUMENT),
            disposition,
            added,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddEncodedCertificateToStore(
    store: *const Store,
    encoding: u32,
    der: *const u8,
    size: u32,
    disposition: u32,
    added: *mut *const Certificate,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = certificate::parse(encoding, der, size);
        add(store, data, disposition, added)
    }
}
