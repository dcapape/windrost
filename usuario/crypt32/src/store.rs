//! Certificate stores. They are all in the program's memory; the changes of the system ones are also
//! saved, as `system` says.

use crate::certificate::{self, Certificate, Data};
use crate::der;
use crate::envelope::straight;
use crate::layout::give;
use crate::message::Message;
use crate::property::Properties;
use crate::signed::Signed;
use crate::system::{self, Place, Watch, flag};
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
    /// Each with its number, which is not repeated: that way an enumeration can go on even if one
    /// is removed.
    certificates: Lock<Vec<(usize, Arc<Data>)>>,
    read_only: bool,
    /// The stores it joins, if it is a collection, and whether each one can be added to.
    children: Lock<Vec<Child>>,
    /// Where it is saved, if it is.
    place: Option<Place>,
    /// For telling the program that it has changed.
    watch: Lock<Option<Watch>>,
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

/// What to do if the certificate is already there.
mod add {
    pub const NEW: u32 = 1;
    pub const USE_EXISTING: u32 = 2;
    pub const REPLACE_EXISTING: u32 = 3;
    pub const ALWAYS: u32 = 4;
    pub const REPLACE_EXISTING_INHERIT: u32 = 5;
    pub const NEWER: u32 = 6;
    pub const NEWER_INHERIT: u32 = 7;
}

/// What is searched for. The ones that compare names also say whether it is its own or the
/// issuer's.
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
    /// A new one with those certificates.
    pub fn with(certificates: Vec<Arc<Data>>) -> Arc<Self> {
        let numbered = certificates.into_iter().map(|data| (next_id(), data));
        Arc::new(Self {
            certificates: Lock::new(numbered.collect()),
            ..Self::default()
        })
    }

    /// One that is saved there, with what it already has.
    pub fn placed(place: Place) -> Arc<Self> {
        let numbered = place.load().into_iter().map(|data| (next_id(), data));
        Arc::new(Self {
            certificates: Lock::new(numbered.collect()),
            place: Some(place),
            ..Self::default()
        })
    }

    /// One that cannot be changed.
    pub fn fixed(certificates: Vec<Arc<Data>>) -> Arc<Self> {
        let numbered = certificates.into_iter().map(|data| (next_id(), data));
        Arc::new(Self {
            certificates: Lock::new(numbered.collect()),
            read_only: true,
            ..Self::default()
        })
    }

    /// Several as one. What is added goes to the first one.
    pub fn joined(stores: Vec<Arc<Self>>, read_only: bool) -> Arc<Self> {
        let stores = stores.into_iter().enumerate();
        let children = stores.map(|(at, store)| Child {
            store,
            writable: at == 0,
            priority: 0,
        });
        Arc::new(Self {
            children: Lock::new(children.collect()),
            read_only,
            ..Self::default()
        })
    }

    /// Saves a certificate whose properties have changed, if it is of one that is saved.
    pub fn save(&self, id: usize) -> Result {
        let found = self
            .certificates
            .lock()
            .iter()
            .find(|one| one.0 == id)
            .cloned();
        match (found, &self.place) {
            (Some((_, data)), Some(place)) => place.save(&data),
            (Some(_), None) => Ok(()),
            (None, _) => self.children().iter().try_for_each(|child| child.save(id)),
        }
    }

    /// Reads again what is saved. The certificates that are still there keep their number.
    fn reload(&self) {
        if let Some(place) = &self.place {
            let new = place.load();
            let mut list = self.certificates.lock();
            let number = |data: Arc<Data>| {
                let old = list.iter().find(|(_, old)| old.der() == data.der());
                (old.map_or_else(next_id, |old| old.0), data)
            };
            let mut new: Vec<_> = new.into_iter().map(number).collect();
            new.sort_by_key(|one| one.0);
            *list = new;
        }
        self.children().iter().for_each(|child| child.reload());
    }

    fn watch(&self, event: u64) -> Result {
        if let Some(place) = &self.place {
            *self.watch.lock() = Some(place.notify(event)?);
        }
        self.children()
            .iter()
            .try_for_each(|child| child.watch(event))
    }

    /// Its own and those of the stores it joins.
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

    /// The guardian asks the user if it is the roots that are going to change. With nothing locked:
    /// the other threads of the program go on while the question is there.
    fn ask(&self, data: &Data, is_new: bool) -> Result {
        match self.place.as_ref().is_some_and(Place::needs_consent) {
            true => crate::bcrypt::keeper::trust(&data.der(), is_new),
            false => Ok(()),
        }
    }

    fn remove(&self, id: usize) -> Result {
        let own = self
            .certificates
            .lock()
            .iter()
            .find(|one| one.0 == id)
            .cloned();
        if let Some((_, data)) = own {
            self.ask(&data, false)?;
        }
        let mut list = self.certificates.lock();
        if let Some(at) = list.iter().position(|(other, _)| *other == id) {
            if self.read_only {
                return Err(error::ACCESS_DENIED);
            }
            if let Some(place) = &self.place {
                place.delete(&list[at].1)?;
            }
            list.remove(at);
            return Ok(());
        }
        drop(list);
        if self.read_only && self.entries().iter().any(|one| one.0 == id) {
            return Err(error::ACCESS_DENIED);
        }
        let mut children = self.children().into_iter();
        children
            .find_map(|child| match child.remove(id) {
                Err(error::NOT_FOUND) => None,
                other => Some(other),
            })
            .unwrap_or(Err(error::NOT_FOUND))
    }

    /// Says which number it ends up with, and which one it is: it may be the one that was already
    /// there.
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
        let old = self.certificates();
        let old = old.iter().find(|old| old.is_same(&data));
        let changes = match old {
            // The same one, with other properties.
            Some(old) if old.der() == data.der() => false,
            Some(_) => !matches!(disposition, add::NEW | add::USE_EXISTING),
            None => true,
        };
        if changes {
            self.ask(&data, true)?;
        }
        let mut list = self.certificates.lock();
        // It is only added if it can be saved.
        let save = |old: Option<&Data>| match &self.place {
            Some(place) => {
                place.save(&data)?;
                match old.filter(|old| old.der() != data.der()) {
                    Some(old) => place.delete(old),
                    None => Ok(()),
                }
            }
            None => Ok(()),
        };
        let existing = list.iter().position(|(_, other)| other.is_same(&data));
        let index = match (disposition, existing) {
            // One that is saved cannot be twice.
            (add::ALWAYS, Some(index)) if self.place.is_some() => {
                save(Some(&list[index].1))?;
                list[index].1 = data;
                index
            }
            (add::ALWAYS, _) | (add::NEW..=add::NEWER_INHERIT, None) => {
                save(None)?;
                list.push((next_id(), data));
                list.len() - 1
            }
            (add::USE_EXISTING, Some(index)) => index,
            (add::REPLACE_EXISTING | add::REPLACE_EXISTING_INHERIT, Some(index)) => {
                save(Some(&list[index].1))?;
                list[index].1 = data;
                index
            }
            (add::NEWER | add::NEWER_INHERIT, Some(index))
                if data.not_before() > list[index].1.not_before() =>
            {
                save(Some(&list[index].1))?;
                list[index].1 = data;
                index
            }
            (add::NEW | add::NEWER | add::NEWER_INHERIT, Some(_)) => return Err(error::EXISTS),
            _ => return Err(error::INVALID_ARGUMENT),
        };
        Ok(list[index].clone())
    }
}

/// The program's store, without taking its reference away.
pub unsafe fn borrow(store: *const Store) -> Option<ManuallyDrop<Arc<Store>>> {
    // SAFETY: the caller gives one that came from `Arc::into_raw`.
    (!store.is_null()).then(|| ManuallyDrop::new(unsafe { Arc::from_raw(store) }))
}

unsafe fn add(
    store: *const Store,
    data: Result<Arc<Data>>,
    disposition: u32,
    added: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let store = unsafe { borrow(store) };
    let result = data.and_then(|data| match store {
        Some(store) => {
            let (index, data) = store.add(data, disposition)?;
            Ok(Certificate::new(data, Some(((*store).clone(), index))))
        }
        // Without a store, only the context is requested.
        None => Ok(Certificate::new(data, None)),
    });
    let (result, certificate) = match result {
        Ok(certificate) => (Ok(()), Some(certificate)),
        Err(error) => (Err(error), None),
    };
    if !added.is_null() {
        // SAFETY: same as above.
        unsafe { added.write(certificate.map_or(ptr::null(), Arc::into_raw)) };
    }
    finish(result)
}

/// The name of a system store. Whose it is may go in front.
pub unsafe fn system_name(name: *const u8, wide: bool) -> String {
    // SAFETY: the caller guarantees it.
    let whole = unsafe { text(name, wide) };
    let last = whole.rsplit('\\').next();
    last.unwrap_or_default().into()
}

unsafe fn text(name: *const u8, wide: bool) -> String {
    if !wide {
        // SAFETY: the caller guarantees it.
        return String::from_utf8_lossy(unsafe { crate::ansi(name) }).into_owned();
    }
    let unit = |index: usize| {
        // SAFETY: the caller guarantees that it ends in a null.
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
    flags: u32,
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
    /// Only what is in the registry of one place.
    const REGISTRY_A: usize = 12;
    const REGISTRY: usize = 13;
    // SAFETY: the caller guarantees it.
    let opened = unsafe {
        match provider.addr() {
            MEMORY | COLLECTION => Ok(Arc::new(Store::default())),
            _ if parameter.is_null() => Err(error::INVALID_ARGUMENT),
            kind @ (SYSTEM_A | SYSTEM | REGISTRY_A | REGISTRY) => {
                let name = system_name(parameter, matches!(kind, SYSTEM | REGISTRY));
                let only_registry = matches!(kind, REGISTRY_A | REGISTRY);
                match system::open(&name, flags, only_registry) {
                    Ok(Some(store)) => Ok(store),
                    // Deleted. The program knows it because there is no error.
                    Ok(None) => Err(0),
                    Err(error) => Err(error),
                }
            }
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

/// The ones in a file, of whatever kind.
fn saved(bytes: &[u8]) -> Result<Vec<Arc<Data>>> {
    if let Some(list) = deserialize(bytes) {
        return Ok(list);
    }
    let plain = crate::text::decode_any(bytes);
    let bytes = plain.as_deref().unwrap_or(bytes);
    if let Some(message) = Signed::parse(&straight(bytes)) {
        let list = message.certificates.into_iter();
        return Ok(list.filter_map(Data::parse).collect());
    }
    let one = Data::parse(bytes).ok_or(error::NOT_FOUND)?;
    Ok([one].into())
}

/// The system ones, by their name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenSystemStoreW(
    _provider: u64,
    name: *const u16,
) -> *const Store {
    const SYSTEM: *const u8 = ptr::without_provenance(10);
    // SAFETY: the caller guarantees it.
    unsafe { CertOpenStore(SYSTEM, 0, 0, flag::OF_USER, name.cast()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenSystemStoreA(
    _provider: u64,
    name: *const u8,
) -> *const Store {
    const SYSTEM: *const u8 = ptr::without_provenance(9);
    // SAFETY: the caller guarantees it.
    unsafe { CertOpenStore(SYSTEM, 0, 0, flag::OF_USER, name) }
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
    // SAFETY: the caller guarantees it.
    let (Some(collection), store) = (unsafe { (borrow(collection), borrow(store)) }) else {
        return finish(Err(error::INVALID_ARGUMENT));
    };
    // Null only checks that the collection is one.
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
    // SAFETY: the caller guarantees it.
    if let Some(collection) = unsafe { collection.as_ref() } {
        let mut children = collection.children.lock();
        children.retain(|child| !ptr::eq(Arc::as_ptr(&child.store), store));
    }
}

/// Everything is saved as it is changed. What other programs do is only seen when it is asked for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertControlStore(
    store: *const Store,
    _flags: u32,
    control: u32,
    parameter: *const u64,
) -> Bool {
    const RESYNC: u32 = 1;
    const NOTIFY_CHANGE: u32 = 2;
    const COMMIT: u32 = 3;
    const CANCEL_NOTIFY: u32 = 5;
    // SAFETY: the caller guarantees it, and that if there is a parameter it is an event.
    unsafe {
        let Some(store) = store.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let event = parameter.as_ref().copied();
        let is_saved = store.place.is_some()
            || store.children().iter().any(|child| child.place.is_some())
            || store.read_only;
        finish(match (control, event) {
            _ if !is_saved => Err(error::NOT_SUPPORTED),
            (RESYNC, _) => {
                store.reload();
                event.map_or(Ok(()), |event| store.watch(event))
            }
            (NOTIFY_CHANGE, Some(event)) => store.watch(event),
            (COMMIT, _) => Ok(()),
            (CANCEL_NOTIFY, _) => {
                for child in store.children() {
                    child.watch.lock().take();
                }
                Ok(())
            }
            _ => Err(error::NOT_SUPPORTED),
        })
    }
}

// --- Guardarlos ---

/// The number under which the certificate itself is written among its properties.
const CONTENT: u32 = 32;
/// A zero and `CERT`.
const START: [u8; 8] = *b"\0\0\0\0CERT";

/// Its properties and itself: for each one, its number, a one, its length and its value.
pub fn serialize_one(data: &Data) -> Vec<u8> {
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

pub fn deserialize_one(mut bytes: &[u8]) -> Option<(Arc<Data>, &[u8])> {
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
    // SAFETY: the caller guarantees it.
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
    // SAFETY: the caller guarantees it.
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

/// A message signed by nobody, which only carries certificates.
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
    // SAFETY: the caller guarantees it.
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
    // SAFETY: the caller guarantees it.
    unsafe { duplicate(store) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCloseStore(store: *const Store, flags: u32) -> Bool {
    const CHECK: u32 = 2;
    // SAFETY: the caller guarantees it.
    let shared = unsafe { borrow(store) }.is_some_and(|store| Arc::strong_count(&store) > 1);
    // SAFETY: same as above.
    unsafe { release(store) };
    finish(match shared && flags & CHECK != 0 {
        true => Err(error::PENDING_CLOSE),
        false => Ok(()),
    })
}

/// Gives the one after `previous`, and releases the latter.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumCertificatesInStore(
    store: *const Store,
    previous: *const Certificate,
) -> *const Certificate {
    // SAFETY: the caller guarantees it.
    let (store, last) = unsafe {
        let last = previous.as_ref().map_or(0, |previous| previous.index);
        release(previous);
        (borrow(store), last)
    };
    let next = store.and_then(|store| {
        let list = store.entries();
        // If it has been removed, it goes on with the one that was added next.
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

/// Whether a certificate is the one being searched for. `None` if that cannot be searched for.
unsafe fn matches(data: &Data, kind: u32, wanted: *const u8) -> Option<bool> {
    if kind == find::ANY {
        return Some(true);
    }
    if wanted.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees that `wanted` is what each kind asks for.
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

/// Gives the first one that matches after `previous`, and releases the latter.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindCertificateInStore(
    store: *const Store,
    _encoding: u32,
    _flags: u32,
    kind: u32,
    wanted: *const u8,
    previous: *const Certificate,
) -> *const Certificate {
    // SAFETY: the caller guarantees it.
    let mut found = unsafe { CertEnumCertificatesInStore(store, previous) };
    // SAFETY: same as above, and `found` has just been given by the enumerating function.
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
    // SAFETY: the caller guarantees it.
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
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = certificate::parse(encoding, der, size);
        add(store, data, disposition, added)
    }
}

/// The same certificate can be in several stores at once.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddCertificateLinkToStore(
    store: *const Store,
    certificate: *const Certificate,
    disposition: u32,
    added: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { CertAddCertificateContextToStore(store, certificate, disposition, added) }
}

/// Removes it from its store, and releases it even if it cannot be removed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDeleteCertificateFromStore(
    certificate: *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(one) = certificate.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let result = match &one.store {
            Some(store) => store.remove(one.index),
            None => Ok(()),
        };
        release(certificate);
        // If it was no longer there, it does not matter.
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
    // SAFETY: the caller guarantees it.
    unsafe {
        CertFindCertificateInStore(store, encoding, 0, find::CERTIFICATE, wanted, ptr::null())
    }
}

// --- Revocation and trust lists: they are not stored ---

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

/// None has ever been given.
#[unsafe(no_mangle)]
pub extern "system" fn CertFreeCRLContext(_list: u64) -> Bool {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CertFreeCTLContext(_list: u64) -> Bool {
    1
}

/// The only kind that can be created is the certificate one.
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
    // SAFETY: the caller guarantees it.
    unsafe { certificate::CertCreateCertificateContext(encoding, der, size) }
}
