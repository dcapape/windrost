//! The notes the program adds to a certificate or to a store.

use crate::certificate::Certificate;
use crate::layout::Layout;
use crate::store::Store;
use crate::{Blob, Bool, error, finish};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;

/// The ones that are not just a block of bytes (`CERT_*_PROP_ID`).
const PROVIDER_HANDLE: u32 = 1;
const PROVIDER: u32 = 2;
const KEY_CONTEXT: u32 = 5;
const KEY_HANDLE: u32 = 78;
pub const ENHANCED_USAGE: u32 = 9;

#[derive(Clone)]
enum Property {
    Bytes(Vec<u8>),
    /// Where the private key is: `CRYPT_KEY_PROV_INFO`.
    Provider {
        container: String,
        provider: String,
        /// The kind, the options and which of the two keys.
        kind: u32,
        flags: u32,
        which: u32,
    },
}

#[derive(Default)]
pub struct Properties(Lock<BTreeMap<u32, Property>>);

/// `CRYPT_KEY_PROV_INFO`.
#[repr(C)]
struct Provider {
    container: *const u16,
    provider: *const u16,
    kind: u32,
    flags: u32,
    parameter_count: u32,
    parameters: u64,
    which: u32,
}

unsafe fn wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: it ends in a null.
    let units = (0..).map(|at| unsafe { text.add(at).read_unaligned() });
    char::decode_utf16(units.take_while(|&unit| unit != 0))
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect()
}

impl Properties {
    pub fn get(&self, id: u32) -> Option<Layout> {
        let property = self.0.lock().get(&id).cloned()?;
        let mut layout = Layout::default();
        match property {
            Property::Bytes(bytes) => layout.bytes(&bytes),
            Property::Provider {
                container,
                provider,
                kind,
                flags,
                which,
            } => {
                let at = layout.reserve(size_of::<Provider>());
                layout.wide(at, &container);
                layout.wide(at + 8, &provider);
                layout.number(at + 16, kind);
                layout.number(at + 20, flags);
                layout.number(at + 40, which);
            }
        }
        Some(layout)
    }

    pub fn bytes(&self, id: u32) -> Option<Vec<u8>> {
        match self.0.lock().get(&id)? {
            Property::Bytes(bytes) => Some(bytes.clone()),
            Property::Provider { .. } => None,
        }
    }

    pub fn put(&self, id: u32, bytes: Vec<u8>) {
        self.0.lock().insert(id, Property::Bytes(bytes));
    }

    /// The ones that are bytes, for saving them. The handles of this process are no use.
    pub fn list(&self) -> Vec<(u32, Vec<u8>)> {
        let all = self.0.lock();
        let bytes = all.iter().filter_map(|(&id, property)| match property {
            Property::Bytes(bytes) if !matches!(id, PROVIDER_HANDLE | KEY_CONTEXT | KEY_HANDLE) => {
                Some((id, bytes.clone()))
            }
            _ => None,
        });
        bytes.collect()
    }

    /// The one after a given one, or zero.
    fn after(&self, id: u32) -> u32 {
        let all = self.0.lock();
        let next = all.range(id.saturating_add(1)..).next();
        next.map_or(0, |(&id, _)| id)
    }

    /// `value` points to what each one asks for. Null removes it.
    unsafe fn set(&self, id: u32, value: *const u8) {
        if value.is_null() {
            self.0.lock().remove(&id);
            return;
        }
        // SAFETY: the caller guarantees it.
        let property = unsafe {
            match id {
                // The value is the handle itself.
                PROVIDER_HANDLE | KEY_HANDLE => {
                    Property::Bytes((value as u64).to_le_bytes().to_vec())
                }
                KEY_CONTEXT => Property::Bytes(slice::from_raw_parts(value, 24).to_vec()),
                PROVIDER => {
                    let info = &*value.cast::<Provider>();
                    Property::Provider {
                        container: wide(info.container),
                        provider: wide(info.provider),
                        kind: info.kind,
                        flags: info.flags,
                        which: info.which,
                    }
                }
                _ => Property::Bytes(value.cast::<Blob>().read_unaligned().bytes().to_vec()),
            }
        };
        self.0.lock().insert(id, property);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSetCertificateContextProperty(
    certificate: *const Certificate,
    property: u32,
    _flags: u32,
    value: *const u8,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        match certificate.as_ref() {
            Some(certificate) => {
                certificate.data.properties.set(property, value);
                finish(match &certificate.store {
                    Some(store) => store.save(certificate.index),
                    None => Ok(()),
                })
            }
            None => finish(Err(error::INVALID_ARGUMENT)),
        }
    }
}

/// The added ones, in order. Zero when finished.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumCertificateContextProperties(
    certificate: *const Certificate,
    previous: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    let certificate = unsafe { certificate.as_ref() };
    certificate.map_or(0, |certificate| certificate.data.properties.after(previous))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSetStoreProperty(
    store: *const Store,
    property: u32,
    _flags: u32,
    value: *const u8,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        match store.as_ref() {
            Some(store) => store.properties.set(property, value),
            None => return finish(Err(error::INVALID_ARGUMENT)),
        }
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetStoreProperty(
    store: *const Store,
    property: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(store) = store.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        match store.properties.get(property) {
            Some(layout) => layout.give(target, size),
            None => finish(Err(error::NOT_FOUND)),
        }
    }
}

// --- The private key ---

/// The private keys of certificates are stored by `ncrypt.dll`, which does not exist here. Only the
/// one the program itself has set can be given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptAcquireCertificatePrivateKey(
    certificate: *const Certificate,
    _flags: u32,
    _parameter: u64,
    key: *mut u64,
    which: *mut u32,
    is_mine: *mut Bool,
) -> Bool {
    const NEW_KIND: u32 = u32::MAX;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(certificate) = certificate.as_ref().filter(|_| !key.is_null()) else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let properties = &certificate.data.properties;
        let number = |bytes: &[u8]| {
            let bytes = bytes[..8].try_into().unwrap_or_default();
            u64::from_le_bytes(bytes)
        };
        let context = properties.bytes(KEY_CONTEXT);
        let found = match (properties.bytes(KEY_HANDLE), &context) {
            (Some(handle), _) => Some((number(&handle), NEW_KIND)),
            (None, Some(context)) => {
                let kind = context[16..20].try_into().unwrap_or_default();
                Some((number(&context[8..]), u32::from_le_bytes(kind)))
            }
            _ => None,
        };
        if !is_mine.is_null() {
            *is_mine = 0;
        }
        let Some((handle, kind)) = found else {
            return finish(Err(error::NO_KEY));
        };
        *key = handle;
        if !which.is_null() {
            *which = kind;
        }
    }
    finish(Ok(()))
}

/// Looks for where the key of a certificate is: there is nowhere to look.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptFindCertificateKeyProvInfo(
    certificate: *const Certificate,
    _flags: u32,
    _reserved: u64,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let certificate = unsafe { certificate.as_ref() };
    let known = certificate.is_some_and(|c| c.data.properties.get(PROVIDER).is_some());
    finish(known.then_some(()).ok_or(error::NO_KEY))
}

/// Whether the certificate has a note of where its key is.
pub fn has_key(certificate: &crate::certificate::Data) -> bool {
    [PROVIDER_HANDLE, PROVIDER, KEY_CONTEXT, KEY_HANDLE]
        .into_iter()
        .any(|id| certificate.properties.get(id).is_some())
}
