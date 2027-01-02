//! Certificates with their private key: from a `.pfx` file and to it. The keys stay in
//! `ncrypt.dll`, and the certificate only knows what its own is called.

use crate::bcrypt::{Pair, ncrypt, random};
use crate::certificate::{Certificate, Data};
use crate::pfx::{self, Package, Written};
use crate::property::{self, FRIENDLY_NAME, wide};
use crate::store::{Store, borrow};
use crate::{Blob, Bool, Result, error, finish, keys};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXIsPFXBlob(package: *const Blob) -> Bool {
    // SAFETY: the caller guarantees it.
    let blob = unsafe { package.as_ref().map(|blob| blob.bytes()) };
    blob.is_some_and(|blob| Package::parse(blob).is_some()) as Bool
}

/// The file, if the password is the right one.
unsafe fn unlock<'a>(package: *const Blob, password: &str) -> Result<Package<'a>> {
    const WRONG_PASSWORD: u32 = 86;
    // SAFETY: the caller guarantees it.
    let blob = unsafe { package.as_ref().ok_or(error::INVALID_PARAMETER)?.bytes() };
    let package = Package::parse(blob).ok_or(error::BAD_TAG)?;
    match package.accepts(password) {
        true => Ok(package),
        false => Err(WRONG_PASSWORD),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXVerifyPassword(
    package: *const Blob,
    password: *const u16,
    _flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe { unlock(package, &wide(password)) }.map(drop))
}

/// `PFXImportCertStore` and `PFXExportCertStoreEx`.
mod flag {
    pub const EXPORTABLE: u32 = 1;
    /// Asking the user each time that the key is used.
    pub const USER_PROTECTED: u32 = 2;
    pub const OF_MACHINE: u32 = 0x20;
    pub const ONLY_CERTIFICATES: u32 = 0x400;
    pub const DO_NOT_KEEP: u32 = 0x8000;

    pub const REPORT_NO_KEY: u32 = 1;
    pub const REPORT_NOT_EXPORTABLE: u32 = 2;
    pub const EXPORT_KEYS: u32 = 4;
    /// Protected for some users of a domain and not with a password.
    pub const FOR_DOMAIN: u32 = 0x20;
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, which nobody else has.
pub fn new_name() -> String {
    let mut bytes = [0; 16];
    random(&mut bytes);
    let mut name = String::from("{");
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            name.push('-');
        }
        name += &alloc::format!("{byte:02X}");
    }
    name + "}"
}

fn import(package: &Package, password: &str, flags: u32) -> Result<Arc<Store>> {
    /// `NCRYPT_ALLOW_EXPORT_FLAG`: only with a password.
    const CAN_LEAVE: u32 = 1;
    let content = package.open(password).ok_or(error::BAD_TAG)?;
    for one in &content.certificates {
        if let Some(name) = &one.friendly_name {
            let units = name.encode_utf16().chain([0]);
            let bytes = units.flat_map(u16::to_le_bytes).collect();
            one.data.properties.put(FRIENDLY_NAME, bytes);
        }
    }
    let list: Vec<Arc<Data>> = content
        .certificates
        .iter()
        .map(|one| one.data.clone())
        .collect();
    if flags & flag::ONLY_CERTIFICATES == 0 {
        if content.is_partial {
            return Err(error::KEY_NOT_SUPPORTED);
        }
        // All of them have to be understood before keeping any.
        let pairs = content.keys.iter().map(|key| Pair::from_pkcs8(key, false));
        let pairs = pairs.collect::<core::result::Result<Vec<_>, _>>();
        for pair in pairs.map_err(|_| error::KEY_NOT_SUPPORTED)? {
            let is_own = |data: &&Arc<Data>| keys::of(data).is_ok_and(|key| key.is_of(&pair));
            let owners: Vec<_> = list.iter().filter(is_own).collect();
            if owners.is_empty() {
                continue;
            }
            let keeps = flags & flag::DO_NOT_KEEP == 0;
            let of_machine = flags & flag::OF_MACHINE != 0;
            let exports = if flags & flag::EXPORTABLE != 0 {
                CAN_LEAVE
            } else {
                0
            };
            let terms = ncrypt::Terms {
                exports,
                asks: flags & flag::USER_PROTECTED != 0,
                about: crate::names::whole(owners[0].subject()),
            };
            let name = new_name();
            let kept = keeps.then_some(&name[..]);
            let key = ncrypt::bring(pair, kept, of_machine, &terms);
            let key = property::OwnKey::new(key.map_err(|code| code as u32)?);
            for owner in owners {
                match keeps {
                    true => owner.properties.put_place(&name, of_machine),
                    false => owner.properties.put_key(key.clone()),
                }
            }
        }
    }
    Ok(Store::with(list))
}

/// The keys are kept, except if it is asked not to: then they last as long as the certificates.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXImportCertStore(
    package: *const Blob,
    password: *const u16,
    flags: u32,
) -> *const Store {
    // SAFETY: the caller guarantees it.
    let store = unsafe {
        let password = wide(password);
        unlock(package, &password).and_then(|package| import(&package, &password, flags))
    };
    match store {
        Ok(store) => Arc::into_raw(store),
        Err(error) => {
            finish(Err(error));
            ptr::null()
        }
    }
}

fn export(store: &Store, flags: u32) -> Result<Vec<Written>> {
    if flags & flag::FOR_DOMAIN != 0 {
        return Err(error::NOT_SUPPORTED);
    }
    let mut list = Vec::new();
    for data in store.certificates() {
        let mut key = None;
        if flags & flag::EXPORT_KEYS != 0 {
            match property::key_of(&data) {
                Ok(own) => {
                    // SAFETY: `own` keeps it open.
                    let out = unsafe { ncrypt::take_out(own.handle()) };
                    match out {
                        Ok(out) => key = Some(out),
                        Err(code) if flags & flag::REPORT_NOT_EXPORTABLE != 0 => {
                            return Err(code as u32);
                        }
                        Err(_) => {}
                    }
                }
                Err(error) if flags & flag::REPORT_NO_KEY != 0 => return Err(error),
                Err(_) => {}
            }
        }
        list.push(Written {
            friendly_name: data.properties.friendly_name(),
            data,
            key,
        });
    }
    Ok(list)
}

/// `target` says how much fits. Without a block, only how much it takes up is said.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXExportCertStoreEx(
    store: *const Store,
    target: *mut Blob,
    password: *const u16,
    _reserved: u64,
    flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (Some(store), Some(target)) = (borrow(store), target.as_mut()) else {
            return finish(Err(error::INVALID_PARAMETER));
        };
        finish(export(&store, flags).and_then(|list| {
            let whole = pfx::write(&list, &wide(password));
            crate::layout::give(&whole, target.data.cast_mut(), &mut target.size)
        }))
    }
}

/// The first one there was: only with the keys that can leave.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXExportCertStore(
    store: *const Store,
    target: *mut Blob,
    password: *const u16,
    flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { PFXExportCertStoreEx(store, target, password, 0, flags | flag::EXPORT_KEYS) }
}

/// `cryptnet.dll`: what a certificate says to fetch from the Internet to know if it is still valid. It is not
/// fetched, and whoever asks carries on as if there were no connection.
#[unsafe(no_mangle)]
pub extern "system" fn CryptRetrieveObjectByUrlW() -> Bool {
    const NO_CONNECTION: u32 = 0x8007_2EE7;
    finish(Err(NO_CONNECTION))
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptRetrieveObjectByUrlA() -> Bool {
    CryptRetrieveObjectByUrlW()
}

/// The addresses that it carries.
#[unsafe(no_mangle)]
pub extern "system" fn CryptGetObjectUrl() -> Bool {
    const NOT_FOUND: u32 = 0x8009_2004;
    finish(Err(NOT_FOUND))
}

/// Dates signed by others are neither requested nor verified.
#[unsafe(no_mangle)]
pub extern "system" fn CryptRetrieveTimeStamp() -> Bool {
    finish(Err(error::NOT_SUPPORTED))
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptVerifyTimeStampSignature() -> Bool {
    finish(Err(error::NOT_SUPPORTED))
}

/// The chains of the certificates one could present oneself with.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSelectCertificateChains(
    _context: u64,
    _flags: u32,
    _parameters: u64,
    _count: u32,
    _criteria: u64,
    _store: u64,
    count: *mut u32,
    list: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = 0;
        *list = ptr::null();
    }
    finish(Ok(()))
}

/// There is never a list to free.
#[unsafe(no_mangle)]
pub extern "system" fn CertFreeCertificateChainList(_list: u64) {}
