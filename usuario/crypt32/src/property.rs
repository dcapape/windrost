//! The notes the program adds to a certificate or to a store.

use crate::bcrypt::ncrypt;
use crate::certificate::{Certificate, Data};
use crate::layout::Layout;
use crate::store::Store;
use crate::{Blob, Bool, Result, error, finish};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;

/// The ones that are not just a block of bytes (`CERT_*_PROP_ID`).
const PROVIDER_HANDLE: u32 = 1;
const PROVIDER: u32 = 2;
const KEY_CONTEXT: u32 = 5;
const KEY_HANDLE: u32 = 78;
pub const ENHANCED_USAGE: u32 = 9;
pub const FRIENDLY_NAME: u32 = 11;

/// The provider of the keys that are kept.
const KEEPER: &str = "Microsoft Software Key Storage Provider";
/// `CRYPT_MACHINE_KEYSET`.
const OF_MACHINE: u32 = 0x20;

/// An open key of `ncrypt.dll`, which is released with the last one that uses it.
pub struct OwnKey(u64);

impl OwnKey {
    pub fn new(handle: u64) -> Arc<Self> {
        Arc::new(Self(handle))
    }

    pub fn handle(&self) -> u64 {
        self.0
    }

    /// Whoever takes it releases it.
    fn into_handle(self) -> u64 {
        core::mem::ManuallyDrop::new(self).0
    }
}

impl Drop for OwnKey {
    fn drop(&mut self) {
        // SAFETY: it is its own, and nobody uses it afterwards.
        unsafe { ncrypt::NCryptFreeObject(self.0) };
    }
}

#[derive(Clone)]
enum Property {
    Bytes(Vec<u8>),
    /// A private key that is not kept anywhere.
    Key(Arc<OwnKey>),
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
pub struct Provider {
    container: *const u16,
    provider: *const u16,
    kind: u32,
    flags: u32,
    parameter_count: u32,
    parameters: u64,
    which: u32,
}

impl Provider {
    /// Its name, the kind of provider and whether it is of the machine.
    pub unsafe fn read(&self) -> (String, u32, bool) {
        // SAFETY: the caller guarantees it.
        let name = unsafe { wide(self.container) };
        (name, self.kind, self.flags & OF_MACHINE != 0)
    }
}

pub unsafe fn wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: it ends in a null.
    let units = (0..).map(|at| unsafe { text.add(at).read_unaligned() });
    char::decode_utf16(units.take_while(|&unit| unit != 0))
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect()
}

/// With distances from the start instead of addresses, all of four bytes, as Windows saves it.
fn write_provider(container: &str, provider: &str, [kind, flags, which]: [u32; 3]) -> Vec<u8> {
    const HEAD: usize = 28;
    let text = |text: &str| -> Vec<u8> {
        let units = text.encode_utf16().chain([0]);
        units.flat_map(u16::to_le_bytes).collect()
    };
    let (container, provider) = (text(container), text(provider));
    let second = (HEAD + container.len()) as u32;
    let head = [HEAD as u32, second, kind, flags, 0, 0, which].map(u32::to_le_bytes);
    [head.as_flattened(), &container, &provider].concat()
}

fn read_provider(bytes: &[u8]) -> Option<Property> {
    let number = |at: usize| Some(u32::from_le_bytes(*bytes.get(at * 4..)?.first_chunk()?));
    let text = |at: usize| {
        let (units, _) = bytes.get(number(at)? as usize..)?.as_chunks();
        let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
        let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        Some(String::from_utf16_lossy(&units))
    };
    Some(Property::Provider {
        container: text(0)?,
        provider: text(1)?,
        kind: number(2)?,
        flags: number(3)?,
        which: number(6)?,
    })
}

impl Properties {
    pub fn get(&self, id: u32) -> Option<Layout> {
        let property = self.0.lock().get(&id).cloned()?;
        let mut layout = Layout::default();
        match property {
            Property::Bytes(bytes) => layout.bytes(&bytes),
            Property::Key(key) => layout.bytes(&key.0.to_le_bytes()),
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
            Property::Key(key) => Some(key.0.to_le_bytes().to_vec()),
            Property::Provider { .. } => None,
        }
    }

    /// What the user or a file calls it.
    pub fn friendly_name(&self) -> Option<String> {
        let bytes = self.bytes(FRIENDLY_NAME)?;
        let (units, _) = bytes.as_chunks();
        let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
        let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// As they are saved.
    pub fn put(&self, id: u32, bytes: Vec<u8>) {
        let property = match id {
            PROVIDER => match read_provider(&bytes) {
                Some(provider) => provider,
                None => return,
            },
            _ => Property::Bytes(bytes),
        };
        self.0.lock().insert(id, property);
    }

    /// Where its private key is kept.
    pub fn put_place(&self, name: &str, of_machine: bool) {
        let provider = Property::Provider {
            container: name.into(),
            provider: KEEPER.into(),
            kind: 0,
            flags: if of_machine { OF_MACHINE } else { 0 },
            which: 0,
        };
        self.0.lock().insert(PROVIDER, provider);
    }

    pub fn put_key(&self, key: Arc<OwnKey>) {
        self.0.lock().insert(KEY_HANDLE, Property::Key(key));
    }

    /// The ones that are bytes, for saving them. The handles of this process are no use.
    pub fn list(&self) -> Vec<(u32, Vec<u8>)> {
        let all = self.0.lock();
        let bytes = all.iter().filter_map(|(&id, property)| match property {
            Property::Bytes(bytes) if !matches!(id, PROVIDER_HANDLE | KEY_CONTEXT | KEY_HANDLE) => {
                Some((id, bytes.clone()))
            }
            Property::Provider {
                container,
                provider,
                kind,
                flags,
                which,
            } => Some((
                id,
                write_provider(container, provider, [*kind, *flags, *which]),
            )),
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

/// The one that is kept, already open. `NO_KEY` if the certificate does not say where it is.
fn open_kept(data: &Data) -> Result<OwnKey> {
    let place = match data.properties.0.lock().get(&PROVIDER) {
        Some(Property::Provider {
            container,
            kind: 0,
            flags,
            ..
        }) => (container.clone(), flags & OF_MACHINE != 0),
        // The old providers keep nothing here.
        Some(_) => return Err(error::KEY_NOT_SUPPORTED),
        None => return Err(error::NO_KEY),
    };
    let key = ncrypt::open_saved(&place.0, place.1);
    key.map(OwnKey).map_err(|code| code as u32)
}

/// The key of a certificate, if it is of `ncrypt.dll`: the one that is kept or the one it carries.
pub fn key_of(data: &Data) -> Result<Arc<OwnKey>> {
    if let Some(Property::Key(key)) = data.properties.0.lock().get(&KEY_HANDLE) {
        return Ok(key.clone());
    }
    open_kept(data).map(Arc::new)
}

/// The one the program itself has set, or the one that is kept in `ncrypt.dll`. The latter is only
/// given to those who say that they understand it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptAcquireCertificatePrivateKey(
    certificate: *const Certificate,
    flags: u32,
    _parameter: u64,
    key: *mut u64,
    which: *mut u32,
    is_mine: *mut Bool,
) -> Bool {
    const NEW_KIND: u32 = u32::MAX;
    /// `CRYPT_ACQUIRE_ALLOW_`, `PREFER_` and `ONLY_NCRYPT_KEY_FLAG`.
    const UNDERSTANDS: u32 = 0x7_0000;
    const BAD_PROVIDER: u32 = 0x8009_0014;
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
            (Some(handle), _) => Ok((number(&handle), NEW_KIND, false)),
            (None, Some(context)) => {
                let kind = context[16..20].try_into().unwrap_or_default();
                Ok((number(&context[8..]), u32::from_le_bytes(kind), false))
            }
            _ => match open_kept(&certificate.data) {
                Ok(_) if flags & UNDERSTANDS == 0 => Err(BAD_PROVIDER),
                Ok(own) => Ok((own.into_handle(), NEW_KIND, true)),
                Err(error) => Err(error),
            },
        };
        let (handle, kind, is_new) = match found {
            Ok(found) => found,
            Err(error) => return finish(Err(error)),
        };
        if !is_mine.is_null() {
            *is_mine = is_new as Bool;
        }
        *key = handle;
        if !which.is_null() {
            *which = kind;
        }
    }
    finish(Ok(()))
}

/// Looks among the keys that are kept for the one of a certificate that does not say it, and leaves
/// it written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptFindCertificateKeyProvInfo(
    certificate: *const Certificate,
    _flags: u32,
    _reserved: u64,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let Some(certificate) = (unsafe { certificate.as_ref() }) else {
        return finish(Err(error::INVALID_ARGUMENT));
    };
    let data = &certificate.data;
    if key_of(data).is_ok() {
        return finish(Ok(()));
    }
    let found = crate::keys::of(data).map(|public| ncrypt::find_saved(&public));
    finish(match found {
        Ok(Some((name, of_machine))) => {
            data.properties.put_place(&name, of_machine);
            match &certificate.store {
                Some(store) => store.save(certificate.index),
                None => Ok(()),
            }
        }
        Ok(None) => Err(error::NO_KEY),
        Err(error) => Err(error),
    })
}

/// Whether the certificate has a note of where its key is.
pub fn has_key(certificate: &Data) -> bool {
    [PROVIDER_HANDLE, PROVIDER, KEY_CONTEXT, KEY_HANDLE]
        .into_iter()
        .any(|id| certificate.properties.get(id).is_some())
}
