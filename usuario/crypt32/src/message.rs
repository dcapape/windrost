//! `CryptMsg…` and `CryptQueryObject`: opening something signed and asking about its parts.

use crate::bcrypt::Pair;
use crate::certificate::{self, Certificate, Data, X509};
use crate::compose::Writing;
use crate::der::Reader;
use crate::envelope::{Enveloped, straight};
use crate::layout::Layout;
use crate::signed::{Algorithm, Attribute, Signed, Signer, embedded, key_of_name};
use crate::store::Store;
use crate::{Blob, Bool, Result, der, duplicate, error, file, finish, keys, release, text};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::{ptr, slice};

const PKCS7: u32 = 0x1_0000;

/// What is behind an `HCRYPTMSG`: the whole message, which is split up when asked about.
#[derive(Default)]
pub struct Message {
    data: Lock<Vec<u8>>,
    /// It is a detached signature: what is signed goes separately.
    is_detached: bool,
    detached: Lock<Option<Vec<u8>>>,
    complete: AtomicBool,
    /// What an encrypted one said, once it has been opened.
    opened: Lock<Option<Vec<u8>>>,
    /// If it is being written and not read.
    written: Option<Box<Writing>>,
}

impl Message {
    pub fn written(writing: Box<Writing>) -> Self {
        Self {
            written: Some(writing),
            ..Self::default()
        }
    }

    /// Opens an encrypted one, with the key of the one with that number.
    unsafe fn open(&self, index: usize, key: u64) -> Result {
        let data = self.data.lock().clone();
        let message = Enveloped::parse(&data).ok_or(error::INVALID_MESSAGE_TYPE)?;
        if self.opened.lock().is_some() {
            return Err(error::ALREADY_DECRYPTED);
        }
        // SAFETY: the caller guarantees that it is open.
        let content = unsafe { message.open(index, |_| true, key, 0) }?;
        *self.opened.lock() = Some(content);
        Ok(())
    }

    /// A detached signature, with what was signed.
    pub fn apart(signature: Vec<u8>, content: Vec<u8>) -> Self {
        Self {
            is_detached: true,
            detached: Lock::new(Some(content)),
            ..Self::whole(&signature)
        }
    }

    pub fn whole(data: &[u8]) -> Self {
        Self {
            data: Lock::new(straight(data)),
            complete: AtomicBool::new(true),
            ..Self::default()
        }
    }

    pub fn certificates(&self) -> Option<Vec<Arc<Data>>> {
        let data = self.data.lock().clone();
        let list = Signed::parse(&data)?.certificates.into_iter();
        Some(list.filter_map(Data::parse).collect())
    }

    /// Verifies a signature with the key of a certificate or with the certificate itself.
    pub fn verify(&self, index: usize, key: &Pair) -> Result {
        let data = self.data.lock().clone();
        let message = Signed::parse(&data).ok_or(error::UNEXPECTED_ENCODING)?;
        let signer = message.signers.get(index).ok_or(error::INVALID_INDEX)?;
        let detached = self.detached.lock().clone();
        let content = detached.as_deref().unwrap_or(message.hashed());
        keys::verify_signer(signer, content, key)
    }

    /// What was signed, compared with its hash: it says nothing about who did it.
    fn verify_hash(&self) -> Result {
        let data = self.data.lock().clone();
        let message = Signed::parse(&data).ok_or(error::UNEXPECTED_ENCODING)?;
        let signer = message.signers.first().ok_or(error::NO_SIGNER)?;
        let detached = self.detached.lock().clone();
        let content = detached.as_deref().unwrap_or(message.hashed());
        match keys::content_matches(signer, content)? {
            true => Ok(()),
            false => Err(error::BAD_HASH),
        }
    }
}

/// What can be asked about.
mod parameter {
    pub const KIND: u32 = 1;
    pub const CONTENT: u32 = 2;
    pub const INNER_KIND: u32 = 4;
    pub const SIGNER_COUNT: u32 = 5;
    pub const SIGNER: u32 = 6;
    pub const SIGNER_CERTIFICATE: u32 = 7;
    pub const SIGNER_HASH: u32 = 8;
    pub const SIGNED_ATTRIBUTES: u32 = 9;
    pub const UNSIGNED_ATTRIBUTES: u32 = 10;
    pub const CERTIFICATE_COUNT: u32 = 11;
    pub const CERTIFICATE: u32 = 12;
    pub const CONTENT_ALGORITHM: u32 = 15;
    pub const RECIPIENT_COUNT: u32 = 17;
    pub const RECIPIENT_INDEX: u32 = 18;
    pub const RECIPIENT: u32 = 19;
    pub const SIGNATURE: u32 = 27;
    pub const ENCODED_SIGNER: u32 = 28;
    pub const ENCODED: u32 = 29;
    pub const VERSION: u32 = 30;
    pub const NEW_RECIPIENT_COUNT: u32 = 33;
    pub const NEW_RECIPIENT_INDEX: u32 = 34;
    pub const NEW_RECIPIENT: u32 = 36;
}

pub fn oid(id: &[u8]) -> alloc::string::String {
    der::oid_to_text(id).unwrap_or_else(|| "\0".into())
}

/// In Windows, serial numbers go from the least significant byte to the most significant.
pub fn reversed(serial: &[u8]) -> Vec<u8> {
    serial.iter().rev().copied().collect()
}

/// `CRYPT_ALGORITHM_IDENTIFIER`.
pub fn put_algorithm(layout: &mut Layout, at: usize, algorithm: &Algorithm) {
    layout.text(at, &oid(algorithm.id));
    layout.blob(at + 8, algorithm.parameters);
}

/// `CRYPT_ATTRIBUTES`: how many and where. Each one, its name and its values.
pub fn put_attributes(layout: &mut Layout, at: usize, attributes: &[Attribute]) {
    const SIZE: usize = 24;
    const BLOB: usize = size_of::<Blob>();
    if attributes.is_empty() {
        return;
    }
    let list = layout.reserve(attributes.len() * SIZE);
    layout.number(at, attributes.len() as u32);
    layout.point(at + 8, list);
    for (index, attribute) in attributes.iter().enumerate() {
        let place = list + index * SIZE;
        let values = layout.reserve(attribute.values.len() * BLOB);
        layout.text(place, &oid(attribute.id));
        layout.number(place + 8, attribute.values.len() as u32);
        layout.point(place + 16, values);
        for (index, value) in attribute.values.iter().enumerate() {
            layout.blob(values + index * BLOB, value);
        }
    }
}

/// `CMSG_SIGNER_INFO`.
pub fn put_signer(layout: &mut Layout, signer: &Signer) {
    let at = layout.reserve(136);
    layout.number(at, signer.version as u32);
    layout.blob(at + 8, &signer.issuer);
    layout.blob(at + 24, &reversed(signer.serial));
    put_algorithm(layout, at + 40, &signer.hash);
    put_algorithm(layout, at + 64, &signer.encryption);
    layout.blob(at + 88, signer.signature);
    put_attributes(layout, at + 104, &signer.signed);
    put_attributes(layout, at + 120, &signer.unsigned);
}

/// The one that goes first in all of them.
fn version(data: &[u8]) -> Option<u8> {
    let mut outer = Reader(Reader(data).expect(der::SEQUENCE)?.content);
    outer.expect(der::OID)?;
    let body = Reader(outer.next()?.content).expect(der::SEQUENCE)?;
    let version = Reader(body.content).expect(der::INTEGER)?;
    version.content.last().copied()
}

impl Message {
    fn answer(&self, kind: u32, index: usize) -> Result<Layout> {
        const SIGNED: u32 = 2;
        let data = self.data.lock().clone();
        if kind == parameter::VERSION {
            let mut layout = Layout::default();
            let version = version(&data).ok_or(error::UNEXPECTED_ENCODING)?;
            layout.bytes(&(version as u32).to_le_bytes());
            return Ok(layout);
        }
        if let Some(message) = Enveloped::parse(&data) {
            return self.answer_encrypted(&message, kind, index);
        }
        let message = Signed::parse(&data).ok_or(error::UNEXPECTED_ENCODING)?;
        let mut layout = Layout::default();
        let signer = || message.signers.get(index).ok_or(error::INVALID_INDEX);
        let number = |layout: &mut Layout, value: u32| {
            let at = layout.reserve(4);
            layout.number(at, value);
        };
        let bytes = |layout: &mut Layout, bytes: &[u8]| layout.bytes(bytes);
        match kind {
            parameter::KIND => number(&mut layout, SIGNED),
            parameter::CONTENT => bytes(&mut layout, message.payload()),
            parameter::INNER_KIND => bytes(&mut layout, oid(message.kind).as_bytes()),
            parameter::SIGNER_COUNT => number(&mut layout, message.signers.len() as u32),
            parameter::SIGNER => put_signer(&mut layout, signer()?),
            parameter::SIGNER_CERTIFICATE => {
                let signer = signer()?;
                let serial = reversed(signer.serial);
                certificate::put_identity(&mut layout, &signer.issuer, &serial);
            }
            parameter::SIGNER_HASH => {
                let at = layout.reserve(24);
                put_algorithm(&mut layout, at, &signer()?.hash);
            }
            parameter::SIGNED_ATTRIBUTES | parameter::UNSIGNED_ATTRIBUTES => {
                let signer = signer()?;
                let attributes = match kind {
                    parameter::SIGNED_ATTRIBUTES => &signer.signed,
                    _ => &signer.unsigned,
                };
                if attributes.is_empty() {
                    return Err(error::NO_ATTRIBUTES);
                }
                let at = layout.reserve(16);
                put_attributes(&mut layout, at, attributes);
            }
            parameter::CERTIFICATE_COUNT => number(&mut layout, message.certificates.len() as u32),
            parameter::CERTIFICATE => {
                let found = message.certificates.get(index);
                bytes(&mut layout, found.ok_or(error::NO_ATTRIBUTES)?);
            }
            parameter::SIGNATURE => bytes(&mut layout, signer()?.signature),
            parameter::ENCODED_SIGNER => bytes(&mut layout, signer()?.whole),
            parameter::ENCODED => bytes(&mut layout, &data),
            _ => return Err(error::INVALID_MESSAGE_TYPE),
        }
        Ok(layout)
    }

    fn answer_encrypted(&self, message: &Enveloped, kind: u32, index: usize) -> Result<Layout> {
        const ENVELOPED: u32 = 3;
        let mut layout = Layout::default();
        let count = message.recipients.len() as u32;
        let number = |layout: &mut Layout, value: u32| layout.bytes(&value.to_le_bytes());
        match kind {
            parameter::KIND => number(&mut layout, ENVELOPED),
            // Until it is opened, it is what there is.
            parameter::CONTENT => match &*self.opened.lock() {
                Some(content) => layout.bytes(content),
                None => layout.bytes(&message.content),
            },
            parameter::INNER_KIND => layout.bytes(message.inner().as_bytes()),
            parameter::CONTENT_ALGORITHM => {
                let at = layout.reserve(24);
                put_algorithm(&mut layout, at, &message.algorithm);
            }
            parameter::RECIPIENT_COUNT | parameter::NEW_RECIPIENT_COUNT => {
                number(&mut layout, count);
            }
            parameter::RECIPIENT_INDEX | parameter::NEW_RECIPIENT_INDEX => {
                return Err(error::NOT_DECRYPTED);
            }
            parameter::RECIPIENT => message.put_identity(&mut layout, index)?,
            parameter::NEW_RECIPIENT => message.put_recipient(&mut layout, index)?,
            parameter::ENCODED => layout.bytes(&self.data.lock()),
            _ => return Err(error::INVALID_MESSAGE_TYPE),
        }
        Ok(layout)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgGetParam(
    message: *const Message,
    kind: u32,
    index: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let message = unsafe { message.as_ref() }.ok_or(error::INVALID_ARGUMENT);
    if let Ok(Message {
        written: Some(writing),
        ..
    }) = message
    {
        // SAFETY: igual.
        return finish(unsafe { writing.answer(kind, target, size) });
    }
    match message.and_then(|message| message.answer(kind, index as usize)) {
        // SAFETY: same as above.
        Ok(layout) => unsafe { layout.give(target, size) },
        Err(error) => finish(Err(error)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgClose(message: *const Message) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { release(message) };
    1
}

/// What has been found when looking at some data.
struct Found {
    kind: u32,
    format: u32,
    certificates: Vec<Arc<Data>>,
    message: Option<Vec<u8>>,
    certificate: Option<Arc<Data>>,
}

/// Kinds of content. They are requested with one bit for each.
const CERTIFICATE: u32 = 1;
const SIGNED: u32 = 8;
const EMBEDDED: u32 = 10;
const BINARY: u32 = 1;
const BASE64: u32 = 2;

fn look(data: &[u8], kinds: u32, formats: u32) -> Option<Found> {
    let wanted = |kind: u32| kinds & 1 << kind != 0;
    let signed = |message: &[u8], kind| {
        let message = &straight(message);
        let certificates = Signed::parse(message)?.certificates;
        Some(Found {
            kind,
            format: BINARY,
            certificates: certificates.into_iter().filter_map(Data::parse).collect(),
            // There may be padding after it.
            message: Some(Reader(message).next()?.whole.to_vec()),
            certificate: None,
        })
    };
    let plain = |data: &[u8]| {
        if wanted(CERTIFICATE)
            && let Some(certificate) = Data::parse(data)
        {
            return Some(Found {
                kind: CERTIFICATE,
                format: BINARY,
                certificates: [certificate.clone()].into(),
                message: None,
                certificate: Some(certificate),
            });
        }
        wanted(SIGNED).then(|| signed(data, SIGNED))?
    };
    if formats & 1 << BINARY != 0 {
        if let Some(found) = plain(data) {
            return Some(found);
        }
        if wanted(EMBEDDED)
            && let Some(program) = embedded(data).flatten()
            && let Some(found) = signed(program.message, EMBEDDED)
        {
            return Some(found);
        }
    }
    if formats & 1 << BASE64 != 0 {
        let format = BASE64;
        return plain(&text::decode_any(data)?).map(|found| Found { format, ..found });
    }
    None
}

/// Looks at what is in a file or a memory block and opens what it understands: a certificate,
/// something signed or the signature of a program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptQueryObject(
    object_kind: u32,
    object: *const u8,
    kinds: u32,
    formats: u32,
    _flags: u32,
    encoding: *mut u32,
    kind: *mut u32,
    format: *mut u32,
    store: *mut *const Store,
    message: *mut *const Message,
    context: *mut *const Certificate,
) -> Bool {
    const FILE: u32 = 1;
    const BLOB: u32 = 2;
    // SAFETY: the caller guarantees it; the ones it does not want are null.
    unsafe {
        let data = match object_kind {
            _ if object.is_null() => Err(error::INVALID_ARGUMENT),
            FILE => Ok(file::read(object.cast()).unwrap_or_default()),
            BLOB => {
                let blob = object.cast::<Blob>().read_unaligned();
                Ok(match blob.data.is_null() {
                    true => Vec::new(),
                    false => slice::from_raw_parts(blob.data, blob.size as usize).to_vec(),
                })
            }
            _ => Err(error::INVALID_ARGUMENT),
        };
        let found = data.and_then(|data| look(&data, kinds, formats).ok_or(error::NO_MATCH));
        let (found, result) = match found {
            Ok(found) => (Some(found), Ok(())),
            Err(error) => (None, Err(error)),
        };
        let set = |target: *mut u32, value: Option<u32>| {
            if !target.is_null() {
                target.write(value.unwrap_or(0));
            }
        };
        set(
            encoding,
            found.as_ref().map(|found| match found.message {
                Some(_) => X509 | PKCS7,
                None => X509,
            }),
        );
        set(kind, found.as_ref().map(|found| found.kind));
        set(format, found.as_ref().map(|found| found.format));
        let (certificates, content, certificate) = match found {
            Some(found) => (Some(found.certificates), found.message, found.certificate),
            None => (None, None, None),
        };
        if !store.is_null() {
            let opened = certificates.map(|list| Arc::into_raw(Store::with(list)));
            store.write(opened.unwrap_or(ptr::null()));
        }
        if !message.is_null() {
            let opened = content.map(|content| Arc::into_raw(Arc::new(Message::whole(&content))));
            message.write(opened.unwrap_or(ptr::null()));
        }
        if !context.is_null() {
            let opened = certificate.map(|data| Arc::into_raw(Certificate::new(data, None)));
            context.write(opened.unwrap_or(ptr::null()));
        }
        finish(result)
    }
}

// --- Giving the message in pieces ---

const DETACHED: u32 = 4;

/// Only signed ones and encrypted ones are understood. The kind is known when reading it.
#[unsafe(no_mangle)]
pub extern "system" fn CryptMsgOpenToDecode(
    _encoding: u32,
    flags: u32,
    kind: u32,
    _provider: u64,
    _recipient: u64,
    stream: u64,
) -> *const Message {
    const ANY: u32 = 0;
    const SIGNED: u32 = 2;
    const ENVELOPED: u32 = 3;
    // Reporting as it arrives is not supported: the whole thing is needed.
    if !matches!(kind, ANY | SIGNED | ENVELOPED) || stream != 0 {
        finish(Err(error::NOT_SUPPORTED));
        return ptr::null();
    }
    Arc::into_raw(Arc::new(Message {
        is_detached: flags & DETACHED != 0,
        ..Message::default()
    }))
}

/// With the last part, it is checked that it is understood. If it is a detached signature, what is
/// given afterwards is what was signed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgUpdate(
    message: *const Message,
    data: *const u8,
    size: u32,
    is_last: Bool,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let (message, data) = unsafe { (message.as_ref(), Blob { size, data }.bytes()) };
    let Some(message) = message else {
        return finish(Err(error::INVALID_ARGUMENT));
    };
    if let Some(writing) = &message.written {
        return finish(writing.update(data, is_last != 0));
    }
    if message.complete.load(Relaxed) {
        if !message.is_detached {
            return finish(Err(error::INVALID_MESSAGE_TYPE));
        }
        let mut detached = message.detached.lock();
        detached.get_or_insert_default().extend_from_slice(data);
        return finish(Ok(()));
    }
    let mut whole = message.data.lock();
    whole.extend_from_slice(data);
    if is_last != 0 {
        *whole = straight(&whole);
        if Signed::parse(&whole).is_none() && Enveloped::parse(&whole).is_none() {
            return finish(Err(error::BAD_TAG));
        }
        message.complete.store(true, Relaxed);
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgDuplicate(message: *const Message) -> *const Message {
    // SAFETY: the caller guarantees it.
    unsafe { duplicate(message) }
}

/// How to say which key to use: `CMSG_CTRL_VERIFY_SIGNATURE_EX_PARA`.
#[repr(C)]
struct VerifyWith {
    size: u32,
    provider: u64,
    index: u32,
    kind: u32,
    signer: *const u8,
}

/// `CMSG_CTRL_DECRYPT_PARA`.
#[repr(C)]
struct DecryptWithOld {
    size: u32,
    key: u64,
    which: u32,
    index: u32,
}

/// `CMSG_CTRL_KEY_TRANS_DECRYPT_PARA` and, as far as it is needed, `CMSG_CTRL_KEY_AGREE_DECRYPT_PARA`.
#[repr(C)]
struct DecryptWithNew {
    size: u32,
    key: u64,
    which: u32,
    recipient: u64,
    index: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgControl(
    message: *const Message,
    _flags: u32,
    control: u32,
    parameter: *const u8,
) -> Bool {
    const VERIFY_SIGNATURE: u32 = 1;
    const DECRYPT: u32 = 2;
    const VERIFY_HASH: u32 = 5;
    const DECRYPT_NEW: u32 = 16;
    const DECRYPT_AGREED: u32 = 17;
    const VERIFY_SIGNATURE_EX: u32 = 19;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(message) = message.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        finish(match control {
            VERIFY_HASH => message.verify_hash(),
            _ if parameter.is_null() => Err(error::INVALID_ARGUMENT),
            VERIFY_SIGNATURE => {
                // The certificate of whoever it is, which is looked up among the signers.
                let info = &*parameter.cast::<certificate::Info>();
                keys::from_info(&info.key_algorithm, &info.key).and_then(|key| {
                    let data = message.data.lock().clone();
                    let signed = Signed::parse(&data).ok_or(error::UNEXPECTED_ENCODING)?;
                    let is_it = |signer: &Signer| {
                        signer.issuer == info.issuer.bytes()
                            && reversed(signer.serial) == info.serial.bytes()
                    };
                    let signers = signed.signers.iter();
                    if let Some(at) = signers.clone().position(is_it) {
                        return message.verify(at, &key);
                    }
                    // Those that say which key it is are the one whose signature is right.
                    let is_key = |signer: &Signer| key_of_name(&signer.issuer).is_some();
                    let mut signers = signers.enumerate();
                    let found = signers
                        .any(|(at, signer)| is_key(signer) && message.verify(at, &key).is_ok());
                    found.then_some(()).ok_or(error::SIGNER_NOT_FOUND)
                })
            }
            VERIFY_SIGNATURE_EX => {
                let with = &*parameter.cast::<VerifyWith>();
                keys::signer(with.kind, with.signer)
                    .and_then(|key| message.verify(with.index as usize, &key))
            }
            DECRYPT => {
                let with = &*parameter.cast::<DecryptWithOld>();
                message.open(with.index as usize, with.key)
            }
            DECRYPT_NEW | DECRYPT_AGREED => {
                let with = &*parameter.cast::<DecryptWithNew>();
                message.open(with.index as usize, with.key)
            }
            _ => Err(error::NOT_SUPPORTED),
        })
    }
}

/// Looks for the signer's certificate and verifies the signature with it.
pub fn check(
    message: &Message,
    index: usize,
    others: &[Arc<Data>],
    only_find: bool,
) -> Result<Arc<Data>> {
    let data = message.data.lock().clone();
    let signed = Signed::parse(&data).ok_or(error::UNEXPECTED_ENCODING)?;
    if signed.signers.is_empty() {
        return Err(error::NO_SIGNER);
    }
    let signer = signed.signers.get(index).ok_or(error::INVALID_INDEX)?;
    let own = message.certificates().unwrap_or_default();
    let mut known = others.iter().chain(&own);
    let serial = reversed(signer.serial);
    let found = known.find(|one| one.is_of(&signer.issuer, &serial));
    let found = found.ok_or(error::NOT_FOUND)?.clone();
    if !only_find {
        message.verify(index, &keys::of(&found)?)?;
    }
    Ok(found)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgGetAndVerifySigner(
    message: *const Message,
    count: u32,
    stores: *const *const Store,
    flags: u32,
    target: *mut *const Certificate,
    index: *mut u32,
) -> Bool {
    const TRUSTED_ONLY: u32 = 1;
    const ONLY_FIND: u32 = 2;
    const USE_INDEX: u32 = 4;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(message) = message.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let stores = (0..count as usize).filter_map(|at| (*stores.add(at)).as_ref());
        let others: Vec<Arc<Data>> = stores.flat_map(|store| store.certificates()).collect();
        let first = if flags & USE_INDEX != 0 && !index.is_null() {
            *index
        } else {
            0
        };
        let only_find = flags & ONLY_FIND != 0;
        let found = check(message, first as usize, &others, only_find).and_then(|found| {
            let is_other = others.iter().any(|other| other.is_same(&found));
            let trusted = flags & TRUSTED_ONLY == 0 || is_other;
            trusted.then_some(found).ok_or(error::NOT_FOUND)
        });
        if !target.is_null() {
            let context = found
                .as_ref()
                .ok()
                .map(|data| Certificate::new(data.clone(), None));
            *target = context.map_or(ptr::null(), Arc::into_raw);
        }
        if !index.is_null() {
            *index = first;
        }
        finish(found.map(|_| ()))
    }
}

/// All at once: opens the message, checks who signs it and gives what is signed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyMessageSignature(
    _parameters: u64,
    index: u32,
    data: *const u8,
    size: u32,
    target: *mut u8,
    target_size: *mut u32,
    signer: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = straight(Blob { size, data }.bytes());
        let message = Message::whole(&data);
        let found = check(&message, index as usize, &[], false);
        if !signer.is_null() {
            let context = found
                .as_ref()
                .ok()
                .map(|data| Certificate::new(data.clone(), None));
            *signer = context.map_or(ptr::null(), Arc::into_raw);
        }
        if let Err(error) = found {
            return finish(Err(error));
        }
        match Signed::parse(&data) {
            Some(signed) if !target_size.is_null() => {
                finish(crate::layout::give(signed.payload(), target, target_size))
            }
            _ => finish(Ok(())),
        }
    }
}

/// A signature over another: that of whoever sets the date.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgVerifyCountersignatureEncodedEx(
    _provider: u64,
    _encoding: u32,
    signer: *const u8,
    signer_size: u32,
    counter: *const u8,
    counter_size: u32,
    kind: u32,
    with: *const u8,
    _flags: u32,
    _extra: u64,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let read = |data, size| Reader(Blob { size, data }.bytes()).next();
        let first = read(signer, signer_size).and_then(crate::signed::signer);
        let second = read(counter, counter_size).and_then(crate::signed::signer);
        let (Some(first), Some(second)) = (first, second) else {
            return finish(Err(error::BAD_TAG));
        };
        let key = keys::signer(kind, with);
        finish(key.and_then(|key| keys::verify_signer(&second, first.signature, &key)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgVerifyCountersignatureEncoded(
    provider: u64,
    encoding: u32,
    signer: *const u8,
    signer_size: u32,
    counter: *const u8,
    counter_size: u32,
    with: *const certificate::Info,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let key = (&raw const (*with).key_algorithm).cast();
        CryptMsgVerifyCountersignatureEncodedEx(
            provider,
            encoding,
            signer,
            signer_size,
            counter,
            counter_size,
            keys::PUBLIC_KEY,
            key,
            0,
            0,
        )
    }
}
