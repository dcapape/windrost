//! Writing signed messages (PKCS #7 and CMS): `CryptSignMessage` and `CryptMsgOpenToEncode`.

use crate::bcrypt::{Kind, pkcs8::oid};
use crate::certificate::{Algorithm, Certificate, Data, Info};
use crate::der::{self, Reader, item};
use crate::encode::{Attribute, List, algorithm, attribute, list};
use crate::envelope;
use crate::keys::hash_of;
use crate::layout::give;
use crate::message::{Message, reversed};
use crate::property::{OwnKey, key_of};
use crate::sign::{SILENT, Signing, algorithm_item, give_signed};
use crate::{Blob, Bool, Result, ansi, error, finish, hash};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

pub const DATA: &str = "1.2.840.113549.1.7.1";
pub const SIGNED: &str = "1.2.840.113549.1.7.2";
const CONTENT_KIND: &str = "1.2.840.113549.1.9.3";
const CONTENT_HASH: &str = "1.2.840.113549.1.9.4";
const RSA: &str = "1.2.840.113549.1.1.1";
const SIGNED_ATTRIBUTES: u8 = der::CONTEXT_WRAPPER;
const UNSIGNED_ATTRIBUTES: u8 = der::CONTEXT_WRAPPER | 1;

/// Who the signer or the recipient says it is.
pub enum Who {
    /// The issuer of its certificate and its number, as they are written.
    Certificate(Vec<u8>, Vec<u8>),
    /// The identifier of its key.
    Key(Vec<u8>),
}

impl Who {
    pub fn of(data: &Data) -> Self {
        let serial = item(der::INTEGER, &[&data.serial()]);
        Self::Certificate(data.issuer().to_vec(), serial)
    }

    unsafe fn described(info: *const Info) -> Result<Self> {
        // SAFETY: the caller guarantees it.
        let info = unsafe { info.as_ref() }.ok_or(error::INVALID_ARGUMENT)?;
        // SAFETY: igual.
        unsafe {
            let serial = item(der::INTEGER, &[&reversed(info.serial.bytes())]);
            Ok(Self::Certificate(info.issuer.bytes().to_vec(), serial))
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Certificate(issuer, serial) => item(der::SEQUENCE, &[issuer, serial]),
            Self::Key(id) => item(der::CONTEXT, &[id]),
        }
    }
}

/// One of those that sign.
struct Signer {
    who: Who,
    handle: u64,
    /// The key, if it is not of the program.
    _own: Option<Arc<OwnKey>>,
    hash: String,
    signed: Vec<Vec<u8>>,
    unsigned: Vec<Vec<u8>>,
    flags: u32,
}

/// All that has to be written around the content.
pub struct Plan {
    signers: Vec<Signer>,
    certificates: Vec<Vec<u8>>,
    lists: Vec<Vec<u8>>,
    /// What kind of content it says that it is.
    inner: String,
    is_detached: bool,
    /// The content goes as bytes even if it is of another kind (CMS); if not, as it is (PKCS #7).
    is_wrapped: bool,
}

/// How to write it.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    ForReal,
    /// With signatures as long as they can be, without using the keys.
    Estimate,
}

fn hash_item(id: &str) -> Result<Vec<u8>> {
    match hash_of(id) {
        Some(_) => algorithm_item(id).ok_or(error::BAD_ALGORITHM),
        None => Err(error::BAD_ALGORITHM),
    }
}

impl Signer {
    /// `content` is what the hash is made of.
    fn encode(&self, content: &[u8], plan: &Plan, way: Way) -> Result<Vec<u8>> {
        // SAFETY: `_own` or the program keep it open.
        let key = unsafe { Signing::with(self.handle) }?;
        let (kind, number) = hash_of(&self.hash).ok_or(error::BAD_ALGORITHM)?;
        let algorithm = key.algorithm(kind)?;
        let mut attributes = Vec::new();
        // If something else is signed too, what it is about goes in there.
        if !self.signed.is_empty() || plan.inner != DATA {
            let one = |id: &str, value: &[u8]| {
                let value = item(der::SET, &[value]);
                item(der::SEQUENCE, &[&oid(id), &value])
            };
            let digest = item(der::OCTET_STRING, &[&hash::of(number, &[content])]);
            let mut all = alloc::vec![
                one(CONTENT_KIND, &oid(&plan.inner)),
                one(CONTENT_HASH, &digest),
            ];
            let own = [CONTENT_KIND, CONTENT_HASH].map(oid);
            let others = self.signed.iter().filter(|other| {
                let inside = Reader(other).next().map_or(&[][..], |item| item.content);
                !own.iter().any(|id| inside.starts_with(id))
            });
            all.extend(others.cloned());
            attributes = der::set(der::SET, all);
        }
        let signature = match way {
            Way::Estimate => alloc::vec![0; key.longest()],
            Way::ForReal if attributes.is_empty() => key.sign(algorithm, &[content], self.flags)?,
            Way::ForReal => key.sign(algorithm, &[&attributes], self.flags)?,
        };
        // They are signed as a set, and they are kept as an optional field.
        if let Some(tag) = attributes.first_mut() {
            *tag = SIGNED_ATTRIBUTES;
        }
        let version = match self.who {
            Who::Certificate(..) => 1,
            Who::Key(_) => 3,
        };
        let unsigned = match self.unsigned.is_empty() {
            true => Vec::new(),
            false => der::set(UNSIGNED_ATTRIBUTES, self.unsigned.clone()),
        };
        // With RSA, the one of the key: the hash is already said.
        let encryption = match key.public.curve_size() {
            None => algorithm_item(RSA),
            Some(_) => algorithm_item(algorithm),
        };
        Ok(item(
            der::SEQUENCE,
            &[
                &der::unsigned(&[version]),
                &self.who.encode(),
                &hash_item(&self.hash)?,
                &attributes,
                &encryption.ok_or(error::BAD_ALGORITHM)?,
                &item(der::OCTET_STRING, &[&signature]),
                &unsigned,
            ],
        ))
    }
}

impl Plan {
    /// The `SignedData`, without saying what it is.
    fn encode(&self, content: &[u8], way: Way) -> Result<Vec<u8>> {
        let is_plain = self.inner == DATA || self.is_wrapped;
        let hashed = match is_plain {
            true => content,
            false => Reader(content).next().ok_or(error::BAD_TAG)?.content,
        };
        let inside = match (self.is_detached, is_plain) {
            (true, _) => Vec::new(),
            (false, true) => {
                let text = item(der::OCTET_STRING, &[content]);
                item(der::CONTEXT_WRAPPER, &[&text])
            }
            (false, false) => item(der::CONTEXT_WRAPPER, &[content]),
        };
        let signers = self.signers.iter();
        let signers = signers.map(|signer| signer.encode(hashed, self, way));
        let signers = signers.collect::<Result<Vec<_>>>()?;
        let mut hashes = Vec::new();
        for signer in &self.signers {
            let hash = hash_item(&signer.hash)?;
            if !hashes.contains(&hash) {
                hashes.push(hash);
            }
        }
        let optional = |tag, list: &[Vec<u8>]| match list.is_empty() {
            true => Vec::new(),
            false => der::set(tag, list.to_vec()),
        };
        let by_key = |signer: &Signer| matches!(signer.who, Who::Key(_));
        let is_new = self.is_wrapped && self.inner != DATA || self.signers.iter().any(by_key);
        Ok(item(
            der::SEQUENCE,
            &[
                &der::unsigned(&[if is_new { 3 } else { 1 }]),
                &der::set(der::SET, hashes),
                &item(der::SEQUENCE, &[&oid(&self.inner), &inside]),
                &optional(der::CONTEXT_WRAPPER, &self.certificates),
                &optional(der::CONTEXT_WRAPPER | 1, &self.lists),
                &der::set(der::SET, signers),
            ],
        ))
    }
}

/// `ContentInfo`: what comes, and that.
pub fn wrapped(kind: &str, content: &[u8]) -> Vec<u8> {
    let content = item(der::CONTEXT_WRAPPER, &[content]);
    item(der::SEQUENCE, &[&oid(kind), &content])
}

unsafe fn id(text: *const u8) -> Result<String> {
    if text.is_null() {
        return Err(error::INVALID_ARGUMENT);
    }
    // SAFETY: the caller guarantees it.
    let text = str::from_utf8(unsafe { ansi(text) });
    text.map(String::from).map_err(|_| error::INVALID_ARGUMENT)
}

unsafe fn attributes(all: &List<Attribute>) -> Result<Vec<Vec<u8>>> {
    // SAFETY: the caller guarantees it.
    let all = unsafe { all.items() }
        .iter()
        .map(|one| unsafe { attribute(one) });
    all.collect::<Option<_>>().ok_or(error::INVALID_ARGUMENT)
}

/// The kinds of message, and how the inner ones are called.
pub mod kind {
    pub const DATA: u32 = 1;
    pub const SIGNED: u32 = 2;
    pub const ENVELOPED: u32 = 3;
}

/// The identifier of a kind of message.
pub fn inner_kind(kind: u32) -> Result<&'static str> {
    Ok(match kind {
        0 | kind::DATA => DATA,
        kind::SIGNED => SIGNED,
        kind::ENVELOPED => envelope::ENVELOPED,
        5 => "1.2.840.113549.1.7.5",
        6 => "1.2.840.113549.1.7.6",
        _ => return Err(error::INVALID_MESSAGE_TYPE),
    })
}

/// `CRYPT_SIGN_MESSAGE_PARA`.
#[repr(C)]
pub struct SignWith {
    size: u32,
    encoding: u32,
    signer: *const Certificate,
    hash: Algorithm,
    auxiliary: u64,
    certificates: List<*const Certificate>,
    lists: List<u64>,
    signed: List<Attribute>,
    unsigned: List<Attribute>,
    flags: u32,
    inner: u32,
}

const _: () = assert!(size_of::<SignWith>() == 120);

/// `CRYPT_MESSAGE_*_FLAG`.
mod message_flag {
    pub const BARE: u32 = 1;
    pub const WRAPPED: u32 = 2;
    pub const BY_KEY: u32 = 4;
}

unsafe fn plan(with: &SignWith, is_detached: bool) -> Result<Plan> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let signer = with.signer.as_ref().ok_or(error::NO_SIGNER)?;
        if with.lists.count != 0 {
            return Err(error::NOT_SUPPORTED);
        }
        let own = key_of(&signer.data)?;
        let who = match with.flags & message_flag::BY_KEY {
            0 => Who::of(&signer.data),
            _ => Who::Key(signer.data.key_id()),
        };
        let certificates = with.certificates.items().iter();
        let certificates = certificates.map(|one| {
            let one = one.as_ref().ok_or(error::INVALID_ARGUMENT)?;
            Ok(one.data.der().to_vec())
        });
        Ok(Plan {
            signers: alloc::vec![Signer {
                who,
                handle: own.handle(),
                _own: Some(own),
                hash: id(with.hash.id)?,
                signed: attributes(&with.signed)?,
                unsigned: attributes(&with.unsigned)?,
                flags: with.flags & SILENT,
            }],
            certificates: certificates.collect::<Result<_>>()?,
            lists: Vec::new(),
            inner: inner_kind(with.inner)?.into(),
            is_detached,
            is_wrapped: with.flags & message_flag::WRAPPED != 0,
        })
    }
}

impl SignWith {
    fn finish(&self, plan: &Plan, content: &[u8], way: Way) -> Result<Vec<u8>> {
        let body = plan.encode(content, way)?;
        Ok(match self.flags & message_flag::BARE {
            0 => wrapped(SIGNED, &body),
            _ => body,
        })
    }

    /// A whole message that says who signs that.
    pub unsafe fn sign(&self, content: &[u8]) -> Result<Vec<u8>> {
        // SAFETY: the caller guarantees it.
        let plan = unsafe { plan(self, false) }?;
        self.finish(&plan, content, Way::ForReal)
    }

    /// How long it can be.
    pub unsafe fn estimate(&self, content: &[u8]) -> Result<Vec<u8>> {
        // SAFETY: the caller guarantees it.
        let plan = unsafe { plan(self, false) }?;
        self.finish(&plan, content, Way::Estimate)
    }
}

/// Signs with the key of a certificate, all at once.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSignMessage(
    with: *const SignWith,
    is_detached: Bool,
    count: u32,
    data: *const *const u8,
    sizes: *const u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        let run = || {
            let with = with.as_ref().ok_or(error::INVALID_ARGUMENT)?;
            let plan = plan(with, is_detached != 0)?;
            let content = crate::more::joined(count, data, sizes);
            let estimate = || Ok(with.finish(&plan, &content, Way::Estimate)?.len());
            let whole = || with.finish(&plan, &content, Way::ForReal);
            give_signed(target, size, estimate, whole)
        };
        run()
    })
}

// --- In pieces ---

/// `CMSG_*_FLAG`.
mod flag {
    pub const BARE: u32 = 1;
    pub const DETACHED: u32 = 4;
    pub const WRAPPED: u32 = 0x40;
    pub const RELEASE_KEY: u32 = 0x8000;
}

/// `CMSG_SIGNER_ENCODE_INFO`. The last fields are only there if its size says so.
#[repr(C)]
struct SignerInfo {
    size: u32,
    certificate: *const Info,
    key: u64,
    which: u32,
    hash: Algorithm,
    auxiliary: u64,
    signed: List<Attribute>,
    unsigned: List<Attribute>,
    choice: u32,
    id: Blob,
    id_serial: Blob,
    encryption: Algorithm,
    encryption_auxiliary: u64,
}

const _: () = assert!(size_of::<SignerInfo>() == 168);

/// `CMSG_SIGNED_ENCODE_INFO`.
#[repr(C)]
struct SignedInfo {
    size: u32,
    /// Together with the number before: how many and where.
    signer_count: u32,
    signers: *const SignerInfo,
    certificates: List<Blob>,
    lists: List<Blob>,
}

const _: () = assert!(size_of::<SignedInfo>() == 48);

unsafe fn signer(info: *const SignerInfo, flags: u32) -> Result<Signer> {
    const BY_KEY: u32 = 2;
    const WITHOUT_CHOICE: u32 = 96;
    // SAFETY: the caller guarantees it, and the last fields are only read if they are there.
    unsafe {
        let has_choice = (*info).size > WITHOUT_CHOICE;
        let who = match has_choice.then(|| (*info).choice) {
            Some(BY_KEY) => Who::Key((*info).id.bytes().to_vec()),
            _ => Who::described((*info).certificate)?,
        };
        let own = (flags & flag::RELEASE_KEY != 0).then(|| OwnKey::new((*info).key));
        Ok(Signer {
            who,
            handle: (*info).key,
            _own: own,
            hash: id((*info).hash.id)?,
            signed: attributes(&(*info).signed)?,
            unsigned: attributes(&(*info).unsigned)?,
            flags: 0,
        })
    }
}

unsafe fn signed_plan(info: *const u8, inner: &str, flags: u32) -> Result<Plan> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let info = info.cast::<SignedInfo>();
        // Each one says how long it is, and the first one says it for all of them.
        let first = (*info).signers;
        let mut signers = Vec::new();
        for at in 0..(*info).signer_count as usize {
            let step = (*first).size as usize;
            let one = first.cast::<u8>().add(at * step.next_multiple_of(8));
            signers.push(signer(one.cast(), flags)?);
        }
        let encoded = |all: &List<Blob>| -> Vec<Vec<u8>> {
            let all = list(all.count, all.items).iter();
            all.map(|one| one.bytes().to_vec()).collect()
        };
        Ok(Plan {
            signers,
            certificates: encoded(&(*info).certificates),
            lists: encoded(&(*info).lists),
            inner: inner.into(),
            is_detached: flags & flag::DETACHED != 0,
            is_wrapped: flags & flag::WRAPPED != 0,
        })
    }
}

/// `CMSG_STREAM_INFO`: who is told what comes out.
#[repr(C)]
pub struct Stream {
    size: u32,
    tell: unsafe extern "system" fn(u64, *const u8, u32, Bool) -> Bool,
    argument: u64,
}

enum What {
    Signed(Plan),
    Enveloped(envelope::Plan),
}

/// A message that is being written.
pub struct Writing {
    what: What,
    is_bare: bool,
    content: Lock<Vec<u8>>,
    /// Without the wrapper, when it is finished.
    done: Lock<Option<Vec<u8>>>,
    stream: Option<(
        unsafe extern "system" fn(u64, *const u8, u32, Bool) -> Bool,
        u64,
    )>,
}

impl Writing {
    fn kind(&self) -> (u32, &'static str) {
        match self.what {
            What::Signed(_) => (kind::SIGNED, SIGNED),
            What::Enveloped(_) => (kind::ENVELOPED, envelope::ENVELOPED),
        }
    }

    /// With the last piece, it is all written.
    pub fn update(&self, data: &[u8], is_last: bool) -> Result {
        let mut content = self.content.lock();
        if self.done.lock().is_some() {
            return Err(error::INVALID_MESSAGE_TYPE);
        }
        content.extend_from_slice(data);
        if !is_last {
            return Ok(());
        }
        let body = match &self.what {
            What::Signed(plan) => plan.encode(&content, Way::ForReal)?,
            What::Enveloped(plan) => plan.encode(&content)?,
        };
        *self.done.lock() = Some(body);
        if let Some((tell, argument)) = self.stream {
            let whole = self.whole(self.is_bare)?;
            // SAFETY: it is what the program asked to be called.
            if unsafe { tell(argument, whole.as_ptr(), whole.len() as u32, 1) } == 0 {
                return Err(error::INVALID_ARGUMENT);
            }
        }
        Ok(())
    }

    fn whole(&self, is_bare: bool) -> Result<Vec<u8>> {
        let done = self.done.lock();
        let body = done.as_ref().ok_or(error::INVALID_MESSAGE_TYPE)?;
        Ok(match is_bare {
            true => body.clone(),
            false => wrapped(self.kind().1, body),
        })
    }

    /// What can be asked about one that is being written.
    pub unsafe fn answer(&self, wanted: u32, target: *mut u8, size: *mut u32) -> Result {
        const KIND: u32 = 1;
        const CONTENT: u32 = 2;
        const BARE_CONTENT: u32 = 3;
        let answer = match wanted {
            KIND => self.kind().0.to_le_bytes().to_vec(),
            CONTENT => self.whole(self.is_bare)?,
            BARE_CONTENT => self.whole(true)?,
            _ => return Err(error::INVALID_MESSAGE_TYPE),
        };
        // SAFETY: the caller guarantees it.
        unsafe { give(&answer, target, size) }
    }
}

unsafe fn what(kind: u32, info: *const u8, inner: *const u8, flags: u32) -> Result<What> {
    if info.is_null() {
        return Err(error::INVALID_ARGUMENT);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let inner = match inner.is_null() {
            true => DATA.into(),
            false => id(inner)?,
        };
        Ok(match kind {
            kind::SIGNED => What::Signed(signed_plan(info, &inner, flags)?),
            kind::ENVELOPED => What::Enveloped(envelope::Plan::read(info, &inner)?),
            _ => return Err(error::INVALID_MESSAGE_TYPE),
        })
    }
}

/// Signed messages and encrypted ones. The rest of the kinds are written in one go by their own
/// functions.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgOpenToEncode(
    _encoding: u32,
    flags: u32,
    kind: u32,
    info: *const u8,
    inner: *const u8,
    stream: *const Stream,
) -> *const Message {
    // SAFETY: the caller guarantees it.
    let what = unsafe { what(kind, info, inner, flags) };
    match what {
        Ok(what) => {
            let writing = Writing {
                what,
                is_bare: flags & flag::BARE != 0,
                content: Lock::new(Vec::new()),
                done: Lock::new(None),
                // SAFETY: igual.
                stream: unsafe { stream.as_ref() }.map(|stream| (stream.tell, stream.argument)),
            };
            Arc::into_raw(Arc::new(Message::written(Box::new(writing))))
        }
        Err(error) => {
            finish(Err(error));
            ptr::null()
        }
    }
}

/// As much as it can take up: zero if it cannot be known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgCalculateEncodedLength(
    _encoding: u32,
    flags: u32,
    kind: u32,
    info: *const u8,
    inner: *const u8,
    size: u32,
) -> u32 {
    // Not to be released: this only looks at them.
    let flags = flags & !flag::RELEASE_KEY;
    // SAFETY: the caller guarantees it.
    let length = unsafe { what(kind, info, inner, flags) }.and_then(|what| {
        // Of any kind, with its header.
        let content = alloc::vec![0; size as usize];
        let (body, id) = match &what {
            What::Signed(plan) if plan.inner == DATA || plan.is_wrapped => {
                (plan.encode(&content, Way::Estimate)?, SIGNED)
            }
            What::Signed(plan) => {
                let content = item(der::OCTET_STRING, &[&content]);
                (plan.encode(&content, Way::Estimate)?, SIGNED)
            }
            What::Enveloped(plan) => (plan.encode(&content)?, envelope::ENVELOPED),
        };
        Ok(match flags & flag::BARE {
            0 => wrapped(id, &body).len(),
            _ => body.len(),
        })
    });
    match length {
        Ok(length) => length as u32,
        Err(error) => {
            finish(Err(error));
            0
        }
    }
}

/// Which algorithm a program asks for, as it is written.
pub unsafe fn encoded(own: &Algorithm) -> Result<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe { algorithm(own) }.ok_or(error::BAD_ALGORITHM)
}

/// The hash of an identifier, for who makes keys with it.
pub fn hash_kind(id: &str) -> Option<Kind> {
    hash_of(id).map(|(kind, _)| kind)
}
