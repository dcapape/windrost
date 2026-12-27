//! Almacenes de certificados. Todos están en la memoria del programa: los del sistema
//! se abren vacíos y no se pueden cambiar, porque no hay dónde guardarlos.

use crate::certificate::{self, Certificate, Data};
use crate::der;
use crate::layout::give;
use crate::message::Message;
use crate::property::Properties;
use crate::signed::Signed;
use crate::{Blob, Bool, Result, duplicate, error, finish, release};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::mem::ManuallyDrop;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[derive(Default)]
pub struct Store {
    /// Cada uno con su número, que no se repite: así se puede seguir una enumeración aunque
    /// se quite alguno.
    certificates: Lock<Vec<(usize, Arc<Data>)>>,
    read_only: bool,
    /// Los almacenes que junta, si es una colección, y si se puede añadir a cada uno.
    children: Lock<Vec<Child>>,
    pub properties: Properties,
}

struct Child {
    store: Arc<Store>,
    writable: bool,
    priority: u32,
}

fn next_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Relaxed)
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
pub mod find {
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
        let numbered = certificates.into_iter().map(|data| (next_id(), data));
        Arc::new(Self {
            certificates: Lock::new(numbered.collect()),
            ..Self::default()
        })
    }

    /// Los suyos y los de los almacenes que junta.
    fn entries(&self) -> Vec<(usize, Arc<Data>)> {
        let mut all = self.certificates.lock().clone();
        for child in self.children() {
            all.extend(child.entries());
        }
        all
    }

    fn children(&self) -> Vec<Arc<Self>> {
        let children = self.children.lock();
        children.iter().map(|child| child.store.clone()).collect()
    }

    pub fn certificates(&self) -> Vec<Arc<Data>> {
        self.entries().into_iter().map(|(_, data)| data).collect()
    }

    fn remove(&self, id: usize) -> Result {
        let mut list = self.certificates.lock();
        if let Some(at) = list.iter().position(|(other, _)| *other == id) {
            if self.read_only {
                return Err(error::ACCESS_DENIED);
            }
            list.remove(at);
            return Ok(());
        }
        drop(list);
        let mut children = self.children().into_iter();
        children
            .find_map(|child| match child.remove(id) {
                Err(error::NOT_FOUND) => None,
                other => Some(other),
            })
            .unwrap_or(Err(error::NOT_FOUND))
    }

    /// Dice con qué número queda, y cuál: puede ser el que ya estaba.
    fn add(&self, data: Arc<Data>, disposition: u32) -> Result<(usize, Arc<Data>)> {
        if self.read_only {
            return Err(error::ACCESS_DENIED);
        }
        let children = self.children.lock();
        if !children.is_empty() {
            let first = children.iter().find(|child| child.writable);
            let first = first.map(|child| child.store.clone());
            drop(children);
            return first.ok_or(error::ACCESS_DENIED)?.add(data, disposition);
        }
        drop(children);
        let mut list = self.certificates.lock();
        let existing = list.iter().position(|(_, other)| other.is_same(&data));
        let index = match (disposition, existing) {
            (add::ALWAYS, _) | (add::NEW..=add::NEWER_INHERIT, None) => {
                list.push((next_id(), data));
                list.len() - 1
            }
            (add::USE_EXISTING, Some(index)) => index,
            (add::REPLACE_EXISTING | add::REPLACE_EXISTING_INHERIT, Some(index)) => {
                list[index].1 = data;
                index
            }
            (add::NEWER | add::NEWER_INHERIT, Some(index))
                if data.not_before() > list[index].1.not_before() =>
            {
                list[index].1 = data;
                index
            }
            (add::NEW | add::NEWER | add::NEWER_INHERIT, Some(_)) => return Err(error::EXISTS),
            _ => return Err(error::INVALID_ARGUMENT),
        };
        Ok(list[index].clone())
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

/// El nombre de un almacén del sistema. Delante puede ir de quién es.
unsafe fn system_name(name: *const u8, wide: bool) -> String {
    let whole = unsafe { text(name, wide) }.to_ascii_uppercase();
    let last = whole.rsplit('\\').next();
    last.unwrap_or_default().into()
}

unsafe fn text(name: *const u8, wide: bool) -> String {
    if !wide {
        // SAFETY: lo garantiza quien llama.
        return String::from_utf8_lossy(unsafe { crate::ansi(name) }).into_owned();
    }
    let unit = |index: usize| {
        // SAFETY: quien llama garantiza que acaba en un nulo.
        unsafe { name.cast::<u16>().add(index).read_unaligned() }
    };
    let units = (0..).map(unit).take_while(|&unit| unit != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('?'))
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
    const MESSAGE: usize = 1;
    const MEMORY: usize = 2;
    const SYSTEM_A: usize = 9;
    const SYSTEM: usize = 10;
    const PKCS7: usize = 5;
    const SERIALIZED: usize = 6;
    const FILE_A: usize = 7;
    const FILE: usize = 8;
    const COLLECTION: usize = 11;
    // SAFETY: lo garantiza quien llama.
    let opened = unsafe {
        match provider.addr() {
            MEMORY | COLLECTION => Ok(Arc::new(Store::default())),
            _ if parameter.is_null() => Err(error::INVALID_ARGUMENT),
            kind @ (SYSTEM_A | SYSTEM) => match system_name(parameter, kind == SYSTEM).as_str() {
                // De las raíces solo se tienen el nombre y la clave, no el certificado
                // que habría que enseñar. Decir que no hay ninguna sería mentir.
                "ROOT" | "AUTHROOT" => Err(error::FILE_NOT_FOUND),
                _ => Ok(Arc::new(Store {
                    read_only: true,
                    ..Store::default()
                })),
            },
            MESSAGE => match (*parameter.cast::<Message>()).certificates() {
                Some(list) => Ok(Store::with(list)),
                None => Err(error::UNEXPECTED_ENCODING),
            },
            PKCS7 | SERIALIZED => {
                let bytes = parameter.cast::<Blob>().read_unaligned().bytes();
                saved(bytes).map(Store::with)
            }
            kind @ (FILE_A | FILE) => {
                let name = text(parameter, kind == FILE);
                let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
                let bytes = crate::file::read(name.as_ptr()).ok_or(error::FILE_NOT_FOUND);
                bytes.and_then(|bytes| saved(&bytes)).map(Store::with)
            }
            _ => Err(error::FILE_NOT_FOUND),
        }
    };
    match opened {
        Ok(store) => Arc::into_raw(store),
        Err(error) => {
            finish(Err(error));
            ptr::null()
        }
    }
}

/// Los que hay en un archivo, de la clase que sea.
fn saved(bytes: &[u8]) -> Result<Vec<Arc<Data>>> {
    if let Some(list) = deserialize(bytes) {
        return Ok(list);
    }
    let plain = crate::text::decode_any(bytes);
    let bytes = plain.as_deref().unwrap_or(bytes);
    if let Some(message) = Signed::parse(bytes) {
        let list = message.certificates.into_iter();
        return Ok(list.filter_map(Data::parse).collect());
    }
    let one = Data::parse(bytes).ok_or(error::NOT_FOUND)?;
    Ok([one].into())
}

/// Los del sistema, por su nombre.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenSystemStoreW(
    _provider: u64,
    name: *const u16,
) -> *const Store {
    const SYSTEM: *const u8 = ptr::without_provenance(10);
    // SAFETY: lo garantiza quien llama.
    unsafe { CertOpenStore(SYSTEM, 0, 0, 0, name.cast()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenSystemStoreA(
    _provider: u64,
    name: *const u8,
) -> *const Store {
    const SYSTEM: *const u8 = ptr::without_provenance(9);
    // SAFETY: lo garantiza quien llama.
    unsafe { CertOpenStore(SYSTEM, 0, 0, 0, name) }
}

// --- Colecciones ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddStoreToCollection(
    collection: *const Store,
    store: *const Store,
    flags: u32,
    priority: u32,
) -> Bool {
    const WRITABLE: u32 = 1;
    // SAFETY: lo garantiza quien llama.
    let (Some(collection), store) = (unsafe { (borrow(collection), borrow(store)) }) else {
        return finish(Err(error::INVALID_ARGUMENT));
    };
    // Nulo solo comprueba que la colección lo es.
    if let Some(store) = store {
        let mut children = collection.children.lock();
        let at = children.iter().position(|child| child.priority < priority);
        let at = at.unwrap_or(children.len());
        children.insert(
            at,
            Child {
                store: (*store).clone(),
                writable: flags & WRITABLE != 0,
                priority,
            },
        );
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertRemoveStoreFromCollection(
    collection: *const Store,
    store: *const Store,
) {
    // SAFETY: lo garantiza quien llama.
    if let Some(collection) = unsafe { collection.as_ref() } {
        let mut children = collection.children.lock();
        children.retain(|child| !ptr::eq(Arc::as_ptr(&child.store), store));
    }
}

/// Un almacén del sistema no cambia, así que siempre está al día y no hay de qué avisar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertControlStore(
    store: *const Store,
    _flags: u32,
    control: u32,
    _parameter: u64,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    finish(match unsafe { store.as_ref() } {
        Some(store) if store.read_only && (1..=5).contains(&control) => Ok(()),
        Some(_) => Err(error::NOT_SUPPORTED),
        None => Err(error::INVALID_ARGUMENT),
    })
}

// --- Guardarlos ---

/// Con qué número se escribe el propio certificado entre sus propiedades.
const CONTENT: u32 = 32;
/// Un cero y `CERT`.
const START: [u8; 8] = *b"\0\0\0\0CERT";

/// Sus propiedades y él: cada una, su número, un uno, lo que mide y lo que vale.
fn serialize_one(data: &Data) -> Vec<u8> {
    let mut parts = data.properties.list();
    parts.push((CONTENT, data.der().to_vec()));
    let write = |(id, bytes): &(u32, Vec<u8>)| {
        let head = [*id, 1, bytes.len() as u32].map(u32::to_le_bytes);
        [head.as_flattened(), bytes].concat()
    };
    parts.iter().flat_map(write).collect()
}

fn deserialize(bytes: &[u8]) -> Option<Vec<Arc<Data>>> {
    let mut rest = bytes.strip_prefix(&START)?;
    let mut list = Vec::new();
    while let Some((data, next)) = deserialize_one(rest) {
        list.push(data);
        rest = next;
    }
    Some(list)
}

fn deserialize_one(mut bytes: &[u8]) -> Option<(Arc<Data>, &[u8])> {
    let mut properties = Vec::new();
    loop {
        let (head, rest) = bytes.split_first_chunk::<12>()?;
        let number = |at: usize| Some(u32::from_le_bytes(head[at..at + 4].try_into().ok()?));
        let (value, rest) = rest.split_at_checked(number(8)? as usize)?;
        bytes = rest;
        match number(0)? {
            0 => return None,
            CONTENT => {
                let data = Data::parse(value)?;
                for (id, value) in properties {
                    data.properties.put(id, value);
                }
                return Some((data, rest));
            }
            id => properties.push((id, value.to_vec())),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSerializeCertificateStoreElement(
    certificate: *const Certificate,
    _flags: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        match certificate.as_ref() {
            Some(one) => finish(give(&serialize_one(&one.data), target, size)),
            None => finish(Err(error::INVALID_ARGUMENT)),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddSerializedElementToStore(
    store: *const Store,
    element: *const u8,
    size: u32,
    disposition: u32,
    _flags: u32,
    _wanted: u32,
    kind: *mut u32,
    added: *mut *const Certificate,
) -> Bool {
    const CERTIFICATE: u32 = 1;
    let blob = Blob {
        size,
        data: element,
    };
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = deserialize_one(blob.bytes()).map(|(data, _)| data);
        if !kind.is_null() {
            *kind = if data.is_some() { CERTIFICATE } else { 0 };
        }
        add(
            store,
            data.ok_or(error::UNEXPECTED_ENCODING),
            disposition,
            added,
        )
    }
}

/// Un mensaje firmado por nadie, que solo lleva certificados.
fn bundle(list: &[Arc<Data>]) -> Vec<u8> {
    let oid = |text| der::item(der::OID, &[&der::oid_from_text(text).unwrap_or_default()]);
    let certificates: Vec<_> = list.iter().map(|data| data.der()).collect();
    let certificates: Vec<&[u8]> = certificates.iter().map(|der| &**der).collect();
    let body = der::item(
        der::SEQUENCE,
        &[
            &der::unsigned(&[1]),
            &der::item(der::SET, &[]),
            &der::item(der::SEQUENCE, &[&oid("1.2.840.113549.1.7.1")]),
            &der::item(der::CONTEXT_WRAPPER, &certificates),
            &der::item(der::SET, &[]),
        ],
    );
    let wrapped = der::item(der::CONTEXT_WRAPPER, &[&body]);
    der::item(der::SEQUENCE, &[&oid("1.2.840.113549.1.7.2"), &wrapped])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSaveStore(
    store: *const Store,
    _encoding: u32,
    format: u32,
    kind: u32,
    target: *mut u8,
    _flags: u32,
) -> Bool {
    const SERIALIZED: u32 = 1;
    const PKCS7: u32 = 2;
    const TO_HANDLE: u32 = 1;
    const TO_MEMORY: u32 = 2;
    const TO_FILE_A: u32 = 3;
    const TO_FILE: u32 = 4;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(store) = store.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let list = store.certificates();
        let bytes = match format {
            SERIALIZED => {
                let mut bytes = START.to_vec();
                list.iter().for_each(|one| bytes.extend(serialize_one(one)));
                bytes.extend([0; 12]);
                bytes
            }
            PKCS7 => bundle(&list),
            _ => return finish(Err(error::INVALID_ARGUMENT)),
        };
        finish(match kind {
            TO_HANDLE => crate::file::write_to(target as u64, &bytes),
            TO_MEMORY => {
                let blob = &mut *target.cast::<Blob>();
                give(&bytes, blob.data.cast_mut(), &mut blob.size)
            }
            TO_FILE_A | TO_FILE => {
                let name = text(target, kind == TO_FILE);
                let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
                crate::file::write(&name, &bytes)
            }
            _ => Err(error::INVALID_ARGUMENT),
        })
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
    let (store, last) = unsafe {
        let last = previous.as_ref().map_or(0, |previous| previous.index);
        release(previous);
        (borrow(store), last)
    };
    let next = store.and_then(|store| {
        let list = store.entries();
        // Si lo han quitado, se sigue por el que se añadió después.
        let at = match list.iter().position(|(id, _)| *id == last) {
            Some(at) => at + 1,
            None => list.iter().position(|(id, _)| *id > last)?,
        };
        let (id, data) = list.get(at)?.clone();
        Some(Certificate::new(data, Some(((*store).clone(), id))))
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
                let text = text(wanted, true).to_lowercase();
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

/// El mismo certificado puede estar en varios almacenes a la vez.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddCertificateLinkToStore(
    store: *const Store,
    certificate: *const Certificate,
    disposition: u32,
    added: *mut *const Certificate,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { CertAddCertificateContextToStore(store, certificate, disposition, added) }
}

/// Lo quita de su almacén, y lo suelta aunque no se pueda.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDeleteCertificateFromStore(
    certificate: *const Certificate,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(one) = certificate.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let result = match &one.store {
            Some(store) => store.remove(one.index),
            None => Ok(()),
        };
        release(certificate);
        // Si ya no estaba, da igual.
        finish(result.or_else(|error| match error {
            error::NOT_FOUND => Ok(()),
            error => Err(error),
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetSubjectCertificateFromStore(
    store: *const Store,
    encoding: u32,
    wanted: *const u8,
) -> *const Certificate {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        CertFindCertificateInStore(store, encoding, 0, find::CERTIFICATE, wanted, ptr::null())
    }
}

// --- Listas de certificados revocados y de confianza: no se guardan ---

macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err(error::NOT_FOUND));
            0
        }
    )* };
}

nothing! { CertEnumCRLsInStore CertEnumCTLsInStore CertFindCRLInStore CertGetCRLFromStore
CertDuplicateCRLContext CertDuplicateCTLContext CertFindCTLInStore }

macro_rules! no_lists {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err(error::NOT_SUPPORTED));
            0
        }
    )* };
}

no_lists! { CertAddCRLContextToStore CertAddEncodedCRLToStore CertCreateCRLContext
CertCreateCTLContext CertFindSubjectInSortedCTL CryptMsgEncodeAndSignCTL }

/// Nunca se ha dado ninguna.
#[unsafe(no_mangle)]
pub extern "system" fn CertFreeCRLContext(_list: u64) -> Bool {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CertFreeCTLContext(_list: u64) -> Bool {
    1
}

/// La única clase que se sabe crear es la de los certificados.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateContext(
    kind: u32,
    encoding: u32,
    der: *const u8,
    size: u32,
    _flags: u32,
    _parameters: u64,
) -> *const Certificate {
    const CERTIFICATE: u32 = 1;
    if kind != CERTIFICATE {
        finish(Err(error::NOT_SUPPORTED));
        return ptr::null();
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { certificate::CertCreateCertificateContext(encoding, der, size) }
}
