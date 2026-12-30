//! Encrypted messages (`EnvelopedData`), which only those that they are for can open: the content
//! goes with a new key, and that key, encrypted for each of them. For who has an RSA key, with it.
//! For who has one of a curve, with what it agrees with another one made for the occasion.

use crate::bcrypt::{Kind, Mode, Padding, Pair, Secret, ncrypt, pkcs8::oid, plain, random};
use crate::certificate::{Algorithm, Certificate, Data, Info};
use crate::compose::{self, SignWith, Who, encoded, hash_kind, inner_kind, wrapped};
use crate::der::{self, Item, Reader, item};
use crate::encode::{self, List};
use crate::layout::{Layout, give};
use crate::message::{Message, check, oid as id_with_nul, put_algorithm, reversed};
use crate::pfx::Cipher;
use crate::property::key_of;
use crate::sign::{SILENT, give_signed};
use crate::signed::{self, Signed};
use crate::store::{Store, borrow};
use crate::{Blob, Bool, Result, ansi, error, finish, keys};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;

pub const ENVELOPED: &str = "1.2.840.113549.1.7.3";
const RSA: &str = "1.2.840.113549.1.1.1";
const RSA_OAEP: &str = "1.2.840.113549.1.1.7";
const CURVE: &str = "1.2.840.10045.2.1";
const MASK: &str = "1.2.840.113549.1.1.8";
const SHA1: &str = "1.3.14.3.2.26";
/// Agreeing on it with SHA-256, and closing the key with AES-256.
const AGREED_SHA256: &str = "1.3.132.1.11.1";
const CLOSED_AES256: &str = "2.16.840.1.101.3.4.1.45";
const AES256: &str = "2.16.840.1.101.3.4.1.42";
/// The fields that are only told apart by their number.
const FIRST: u8 = der::CONTEXT_WRAPPER;
const SECOND: u8 = der::CONTEXT_WRAPPER | 1;

fn text(id: &[u8]) -> String {
    let mut text = der::oid_to_text(id).unwrap_or_default();
    text.pop();
    text
}

// --- The content ---

/// The algorithm of the content, and the bytes of its key. Zero, if the key itself says it.
fn cipher(id: &str) -> Option<(Cipher, usize)> {
    Some(match id {
        "2.16.840.1.101.3.4.1.2" => (Cipher::Aes, 16),
        "2.16.840.1.101.3.4.1.22" => (Cipher::Aes, 24),
        AES256 => (Cipher::Aes, 32),
        "1.2.840.113549.3.7" => (Cipher::TripleDes, 24),
        "1.2.840.113549.3.2" => (Cipher::Rc2, 0),
        _ => return None,
    })
}

// --- The key of the content ---

/// The hash that makes a key out of what was agreed.
fn agreement(id: &str) -> Option<Kind> {
    Some(match id {
        // With all these curves, the variant that multiplies by the cofactor gives the same.
        "1.3.133.16.840.63.0.2" | "1.3.133.16.840.63.0.3" => Kind::Sha1,
        AGREED_SHA256 | "1.3.132.1.14.1" => Kind::Sha256,
        "1.3.132.1.11.2" | "1.3.132.1.14.2" => Kind::Sha384,
        "1.3.132.1.11.3" | "1.3.132.1.14.3" => Kind::Sha512,
        _ => return None,
    })
}

/// The bytes of the key that closes others (RFC 3394).
fn closing(id: &str) -> Option<usize> {
    Some(match id {
        "2.16.840.1.101.3.4.1.5" => 16,
        "2.16.840.1.101.3.4.1.25" => 24,
        CLOSED_AES256 => 32,
        _ => return None,
    })
}

/// The key that closes the one of the content (RFC 5753, with the derivation of X9.63).
fn closing_key(
    kind: Kind,
    agreed: &[u8],
    closed: &[u8],
    material: Option<&[u8]>,
    size: usize,
) -> Vec<u8> {
    let material = material.map(|own| {
        let text = item(der::OCTET_STRING, &[own]);
        item(FIRST, &[&text])
    });
    let bits = item(der::OCTET_STRING, &[&(size as u32 * 8).to_be_bytes()]);
    let bits = item(der::CONTEXT_WRAPPER | 2, &[&bits]);
    let about = item(
        der::SEQUENCE,
        &[closed, &material.unwrap_or_default(), &bits],
    );
    let mut key = Vec::new();
    for number in 1u32.. {
        key.extend(plain(kind, &[agreed, &number.to_be_bytes(), &about]));
        if key.len() >= size {
            break;
        }
    }
    key.truncate(size);
    key
}

const PIECE: usize = 8;
const START: [u8; PIECE] = [0xA6; PIECE];

/// Closes a key with another one, or opens it (RFC 3394).
fn close(secret: &Secret, start: [u8; PIECE], key: &mut [u8], closes: bool) -> [u8; PIECE] {
    const ROUNDS: usize = 6;
    let mut seal = start;
    let count = key.len() / PIECE;
    let mut step = |number: usize| {
        let place = &mut key[(number - 1) % count * PIECE..][..PIECE];
        let mix = |seal: &mut [u8; PIECE]| {
            let number = (number as u64).to_be_bytes();
            seal.iter_mut().zip(number).for_each(|(b, mask)| *b ^= mask);
        };
        if !closes {
            mix(&mut seal);
        }
        let mut block = [0; 2 * PIECE];
        block[..PIECE].copy_from_slice(&seal);
        block[PIECE..].copy_from_slice(place);
        secret.blocks(Mode::Ecb, &mut [0; 16], &mut block, closes);
        seal.copy_from_slice(&block[..PIECE]);
        place.copy_from_slice(&block[PIECE..]);
        if closes {
            mix(&mut seal);
        }
    };
    let last = count * ROUNDS;
    match closes {
        true => (1..=last).for_each(&mut step),
        false => (1..=last).rev().for_each(&mut step),
    }
    seal
}

fn close_key(with: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    let mut key = key.to_vec();
    let seal = close(&Secret::new(with)?, START, &mut key, true);
    Some([&seal[..], &key].concat())
}

fn open_key(with: &[u8], closed: &[u8]) -> Option<Vec<u8>> {
    let (seal, key) = closed.split_first_chunk::<PIECE>()?;
    if key.len() < 2 * PIECE || !key.len().is_multiple_of(PIECE) {
        return None;
    }
    let mut key = key.to_vec();
    let start = close(&Secret::new(with)?, *seal, &mut key, false);
    (start == START).then_some(key)
}

/// How RSA fills a key, by its algorithm.
fn filling(id: &str, parameters: &[u8]) -> Option<Padding> {
    match id {
        RSA => return Some(Padding::Pkcs1(None)),
        RSA_OAEP => {}
        _ => return None,
    }
    let mut hash = SHA1.into();
    let mut mask_hash = String::from(SHA1);
    let mut label = Vec::new();
    if !parameters.is_empty() {
        let mut fields = Reader(Reader(parameters).expect(der::SEQUENCE)?.content);
        let algorithm = |content: &[u8]| -> Option<(String, Vec<u8>)> {
            let mut fields = Reader(Reader(content).expect(der::SEQUENCE)?.content);
            Some((text(fields.expect(der::OID)?.content), fields.0.to_vec()))
        };
        if let Some(own) = fields.optional(FIRST) {
            hash = algorithm(own.content)?.0;
        }
        if let Some(own) = fields.optional(SECOND) {
            let (id, inside) = algorithm(own.content)?;
            mask_hash = algorithm(&inside).filter(|_| id == MASK)?.0;
        }
        if let Some(own) = fields.optional(der::CONTEXT_WRAPPER | 2) {
            let (_, inside) = algorithm(own.content)?;
            label = Reader(&inside).expect(der::OCTET_STRING)?.content.to_vec();
        }
    }
    let kind = hash_kind(&hash).filter(|_| hash == mask_hash)?;
    Some(Padding::Oaep(kind, label))
}

// --- Reading them ---

/// Which certificate it is for.
pub enum Whose<'a> {
    Certificate { issuer: &'a [u8], serial: &'a [u8] },
    Key(&'a [u8]),
}

impl<'a> Whose<'a> {
    fn parse(fields: &mut Reader<'a>) -> Option<Self> {
        let one = fields.next()?;
        match one.tag {
            der::SEQUENCE => {
                let mut fields = Reader(one.content);
                Some(Self::Certificate {
                    issuer: fields.expect(der::SEQUENCE)?.whole,
                    serial: fields.expect(der::INTEGER)?.content,
                })
            }
            der::CONTEXT => Some(Self::Key(one.content)),
            // The one of the agreed ones may also say when.
            FIRST => Some(Self::Key(
                Reader(one.content).expect(der::OCTET_STRING)?.content,
            )),
            _ => None,
        }
    }

    fn is(&self, data: &Data) -> bool {
        match self {
            Self::Certificate { issuer, serial } => data.is_of(issuer, &reversed(serial)),
            Self::Key(id) => data.key_id() == *id,
        }
    }

    /// `CERT_ID`.
    fn put(&self, layout: &mut Layout, at: usize) {
        match self {
            Self::Certificate { issuer, serial } => {
                layout.number(at, 1);
                layout.blob(at + 8, issuer);
                layout.blob(at + 24, &reversed(serial));
            }
            Self::Key(id) => {
                layout.number(at, 2);
                layout.blob(at + 8, id);
            }
        }
    }
}

pub enum Recipient<'a> {
    Rsa {
        version: u8,
        whose: Whose<'a>,
        algorithm: signed::Algorithm<'a>,
        key: &'a [u8],
    },
    Curve {
        version: u8,
        /// The key of who sent it: the point, and its curve if it says so.
        point: &'a [u8],
        curve: &'a [u8],
        material: Option<&'a [u8]>,
        algorithm: signed::Algorithm<'a>,
        keys: Vec<(Whose<'a>, &'a [u8])>,
    },
    /// Any other way of doing it.
    Other,
}

pub struct Enveloped<'a> {
    pub recipients: Vec<Recipient<'a>>,
    pub kind: &'a [u8],
    pub algorithm: signed::Algorithm<'a>,
    /// Still encrypted.
    pub content: Vec<u8>,
}

fn algorithm<'a>(fields: &mut Reader<'a>) -> Option<signed::Algorithm<'a>> {
    signed::Algorithm::parse(fields.expect(der::SEQUENCE)?.content)
}

fn small(item: Item) -> Option<u8> {
    item.content.last().copied()
}

fn curve_recipient<'a>(content: &'a [u8]) -> Option<Recipient<'a>> {
    let mut fields = Reader(content);
    let version = small(fields.expect(der::INTEGER)?)?;
    let origin = Reader(fields.expect(FIRST)?.content).next()?;
    if origin.tag != SECOND {
        // With a key that was already known, whose certificate would have to be looked for.
        return Some(Recipient::Other);
    }
    let mut origin = Reader(origin.content);
    let curve = algorithm(&mut origin)?.parameters;
    let (_, point) = origin.expect(der::BIT_STRING)?.content.split_first()?;
    let material = match fields.optional(SECOND) {
        Some(own) => Some(Reader(own.content).expect(der::OCTET_STRING)?.content),
        None => None,
    };
    let algorithm = algorithm(&mut fields)?;
    let keys = der::elements(fields.expect(der::SEQUENCE)?.content);
    let keys = keys.map(|one| {
        let mut fields = Reader(one.content);
        let whose = Whose::parse(&mut fields)?;
        Some((whose, fields.expect(der::OCTET_STRING)?.content))
    });
    Some(Recipient::Curve {
        version,
        point,
        curve,
        material,
        algorithm,
        keys: keys.collect::<Option<_>>()?,
    })
}

fn recipient(one: Item) -> Option<Recipient> {
    match one.tag {
        der::SEQUENCE => {
            let mut fields = Reader(one.content);
            Some(Recipient::Rsa {
                version: small(fields.expect(der::INTEGER)?)?,
                whose: Whose::parse(&mut fields)?,
                algorithm: algorithm(&mut fields)?,
                key: fields.expect(der::OCTET_STRING)?.content,
            })
        }
        SECOND => curve_recipient(one.content),
        _ => Some(Recipient::Other),
    }
}

impl<'a> Enveloped<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        let mut outer = Reader(Reader(data).expect(der::SEQUENCE)?.content);
        if text(outer.expect(der::OID)?.content) != ENVELOPED {
            return None;
        }
        let body = Reader(outer.expect(FIRST)?.content).expect(der::SEQUENCE)?;
        let mut body = Reader(body.content);
        body.expect(der::INTEGER)?;
        // Certificates of who sent it.
        body.optional(FIRST);
        let recipients = der::elements(body.expect(der::SET)?.content);
        let recipients = recipients.map(recipient).collect::<Option<_>>()?;
        let mut inner = Reader(body.expect(der::SEQUENCE)?.content);
        let kind = inner.expect(der::OID)?.content;
        let algorithm = algorithm(&mut inner)?;
        // Whole, or in pieces.
        let content = match inner.next() {
            Some(whole) if whole.tag == der::CONTEXT => whole.content.to_vec(),
            Some(pieces) if pieces.tag == FIRST => der::elements(pieces.content)
                .flat_map(|piece| piece.content.iter().copied())
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            recipients,
            kind,
            algorithm,
            content,
        })
    }

    /// With the key of the one with that number: the open content.
    pub unsafe fn open(
        &self,
        index: usize,
        is_own: impl Fn(&Whose) -> bool,
        handle: u64,
        flags: u32,
    ) -> Result<Vec<u8>> {
        let failed = |code: i32| code as u32;
        let key = match self.recipients.get(index).ok_or(error::INVALID_INDEX)? {
            Recipient::Rsa { algorithm, key, .. } => {
                let padding = filling(&text(algorithm.id), algorithm.parameters);
                let padding = padding.ok_or(error::BAD_ALGORITHM)?;
                // SAFETY: the caller guarantees that it is open.
                unsafe { ncrypt::decrypt_with(handle, key, &padding, flags) }.map_err(failed)?
            }
            Recipient::Curve {
                point,
                curve,
                material,
                algorithm,
                keys,
                ..
            } => {
                let kind = agreement(&text(algorithm.id)).ok_or(error::BAD_ALGORITHM)?;
                let closed = Reader(algorithm.parameters).expect(der::SEQUENCE);
                let closed = closed.ok_or(error::BAD_TAG)?;
                let id = Reader(closed.content).expect(der::OID);
                let size = id.and_then(|id| closing(&text(id.content)));
                let size = size.ok_or(error::BAD_ALGORITHM)?;
                // SAFETY: igual.
                let own = unsafe { ncrypt::public_of(handle) }.map_err(failed)?;
                let (_, own_curve, _) = own.public_info().map_err(|_| error::BAD_ALGORITHM)?;
                // It may not say it: then it is the same one.
                let curve = if curve.is_empty() { &own_curve } else { *curve };
                let other = keys::pair(CURVE, curve, point)?;
                // SAFETY: igual.
                let agreed = unsafe { ncrypt::agree_with(handle, &other, flags) };
                let with = closing_key(
                    kind,
                    &agreed.map_err(failed)?,
                    closed.whole,
                    *material,
                    size,
                );
                let mut mine = keys.iter().filter(|one| is_own(&one.0));
                let found = mine.find_map(|one| open_key(&with, one.1));
                found.ok_or(error::BAD_ENCRYPTED)?
            }
            Recipient::Other => return Err(error::BAD_ALGORITHM),
        };
        self.decrypt(&key).ok_or(error::BAD_ENCRYPTED)
    }

    fn decrypt(&self, key: &[u8]) -> Option<Vec<u8>> {
        let (cipher, size) = cipher(&text(self.algorithm.id))?;
        if size != 0 && key.len() != size {
            return None;
        }
        let parameters = self.algorithm.parameters;
        let start = match Reader(parameters).next()? {
            // RC2 also says how many bits its key has, which are all of them.
            list if list.tag == der::SEQUENCE => {
                let mut fields = Reader(list.content);
                fields.optional(der::INTEGER);
                fields.expect(der::OCTET_STRING)?
            }
            start => start,
        };
        cipher.decrypt(key, start.content, &self.content)
    }

    pub fn is_for(&self, index: usize, data: &Data) -> bool {
        match self.recipients.get(index) {
            Some(Recipient::Rsa { whose, .. }) => whose.is(data),
            Some(Recipient::Curve { keys, .. }) => keys.iter().any(|one| one.0.is(data)),
            _ => false,
        }
    }

    /// The first certificate that has a key for it, and what it opens.
    fn open_with(&self, stores: &[Arc<Data>], flags: u32) -> Result<(Vec<u8>, Arc<Data>)> {
        let mut found = Err(error::NO_RECIPIENT);
        for index in 0..self.recipients.len() {
            for data in stores.iter().filter(|data| self.is_for(index, data)) {
                let opened = key_of(data).and_then(|key| {
                    // SAFETY: `key` keeps it open.
                    unsafe { self.open(index, |whose| whose.is(data), key.handle(), flags) }
                });
                match opened {
                    Ok(content) => return Ok((content, data.clone())),
                    Err(error) => found = Err(error),
                }
            }
        }
        found
    }

    /// `CMSG_CMS_RECIPIENT_INFO`.
    pub fn put_recipient(&self, layout: &mut Layout, index: usize) -> Result {
        const RSA: u32 = 1;
        const AGREED: u32 = 2;
        const WITH_KEY: u32 = 3;
        let at = layout.reserve(16);
        match self.recipients.get(index).ok_or(error::INVALID_INDEX)? {
            Recipient::Rsa {
                version,
                whose,
                algorithm,
                key,
            } => {
                let place = layout.reserve(88);
                layout.number(at, RSA);
                layout.point(at + 8, place);
                layout.number(place, *version as u32);
                whose.put(layout, place + 8);
                put_algorithm(layout, place + 48, algorithm);
                layout.blob(place + 72, key);
            }
            Recipient::Curve {
                version,
                point,
                curve,
                material,
                algorithm,
                keys,
            } => {
                let place = layout.reserve(112);
                layout.number(at, AGREED);
                layout.point(at + 8, place);
                layout.number(place, *version as u32);
                layout.number(place + 4, WITH_KEY);
                layout.text(place + 8, &(String::from(CURVE) + "\0"));
                layout.blob(place + 16, curve);
                layout.bits(place + 32, &[&[0], *point].concat());
                layout.blob(place + 56, material.unwrap_or_default());
                put_algorithm(layout, place + 72, algorithm);
                let list = layout.reserve(keys.len() * 8);
                layout.number(place + 96, keys.len() as u32);
                layout.point(place + 104, list);
                for (index, (whose, key)) in keys.iter().enumerate() {
                    let one = layout.reserve(72);
                    layout.point(list + index * 8, one);
                    whose.put(layout, one);
                    layout.blob(one + 40, key);
                }
            }
            Recipient::Other => return Err(error::NOT_SUPPORTED),
        }
        Ok(())
    }

    /// A `CERT_INFO` with only who it is for, which the old programs understand.
    pub fn put_identity(&self, layout: &mut Layout, index: usize) -> Result {
        match self.recipients.get(index).ok_or(error::INVALID_INDEX)? {
            Recipient::Rsa {
                whose: Whose::Certificate { issuer, serial },
                ..
            } => {
                crate::certificate::put_identity(layout, issuer, &reversed(serial));
                Ok(())
            }
            _ => Err(error::INVALID_MESSAGE_TYPE),
        }
    }

    /// What kind of content it says that it carries, with its null.
    pub fn inner(&self) -> String {
        id_with_nul(self.kind)
    }
}

// --- Writing them ---

struct Target {
    who: Who,
    key: Pair,
    /// How RSA fills it: the algorithm, written, and what it means.
    filling: Option<(Vec<u8>, Padding)>,
}

/// Who it is for, and how it is encrypted.
pub struct Plan {
    targets: Vec<Target>,
    cipher: String,
    inner: String,
}

/// `CMSG_ENVELOPED_ENCODE_INFO`. The last ones are only there if its size says so.
#[repr(C)]
struct EnvelopedInfo {
    size: u32,
    provider: u64,
    algorithm: Algorithm,
    auxiliary: u64,
    recipient_count: u32,
    recipients: *const *const Info,
    new_recipients: *const NewRecipient,
}

/// `CMSG_RECIPIENT_ENCODE_INFO`.
#[repr(C)]
struct NewRecipient {
    choice: u32,
    info: *const RsaRecipient,
}

/// `CMSG_KEY_TRANS_RECIPIENT_ENCODE_INFO`.
#[repr(C)]
struct RsaRecipient {
    size: u32,
    algorithm: Algorithm,
    auxiliary: u64,
    provider: u64,
    key: crate::certificate::Bits,
    choice: u32,
    id: Blob,
    serial: Blob,
}

const _: () = assert!(size_of::<EnvelopedInfo>() == 72 && size_of::<RsaRecipient>() == 112);

unsafe fn id(text: *const u8) -> Result<String> {
    if text.is_null() {
        return Err(error::BAD_ALGORITHM);
    }
    // SAFETY: the caller guarantees it.
    let text = str::from_utf8(unsafe { ansi(text) });
    text.map(String::from).map_err(|_| error::BAD_ALGORITHM)
}

/// Whether what was asked for can be written with that: all but RC2, which nobody should use.
fn check_cipher(id: &str) -> Result {
    match cipher(id) {
        Some((Cipher::Aes | Cipher::TripleDes, _)) => Ok(()),
        _ => Err(error::BAD_ALGORITHM),
    }
}

impl Target {
    unsafe fn new_kind(one: &NewRecipient) -> Result<Self> {
        const RSA_ONE: u32 = 1;
        const BY_KEY: u32 = 2;
        // SAFETY: the caller guarantees it.
        unsafe {
            let info = one.info.as_ref().filter(|_| one.choice == RSA_ONE);
            let info = info.ok_or(error::NOT_SUPPORTED)?;
            let algorithm = &info.algorithm;
            let padding = filling(&id(algorithm.id)?, algorithm.parameters.bytes());
            let padding = padding.ok_or(error::BAD_ALGORITHM)?;
            let who = match info.choice {
                BY_KEY => Who::Key(info.id.bytes().to_vec()),
                _ => Who::Certificate(
                    info.id.bytes().to_vec(),
                    item(der::INTEGER, &[&reversed(info.serial.bytes())]),
                ),
            };
            Ok(Self {
                who,
                key: keys::pair(RSA, &[], info.key.data.bytes())?,
                filling: Some((encoded(algorithm)?, padding)),
            })
        }
    }

    /// Its `RecipientInfo`, with the key of the content.
    fn encode(&self, key: &[u8]) -> Result<Vec<u8>> {
        let failed = |_| error::BAD_ALGORITHM;
        let who = self.who.encode();
        let Some(size) = self.key.curve_size() else {
            let usual = || (rsa_item(), Padding::Pkcs1(None));
            let own = usual();
            let (algorithm, padding) = match &self.filling {
                Some((algorithm, padding)) => (algorithm, padding),
                None => (&own.0, &own.1),
            };
            let key = self.key.encrypt(key, padding).map_err(failed)?;
            let version = match self.who {
                Who::Certificate(..) => 0,
                Who::Key(_) => 2,
            };
            let key = item(der::OCTET_STRING, &[&key]);
            let version = der::unsigned(&[version]);
            return Ok(item(der::SEQUENCE, &[&version, &who, algorithm, &key]));
        };
        let once = Pair::new_curve(size as u32, 0, true).map_err(failed)?;
        let agreed = once.shared(&self.key).map_err(failed)?;
        let closed = item(der::SEQUENCE, &[&oid(CLOSED_AES256)]);
        let with = closing_key(Kind::Sha256, &agreed, &closed, None, 32);
        let key = close_key(&with, key).ok_or(error::BAD_ALGORITHM)?;
        // An identifier alone goes inside another one here.
        let who = match &self.who {
            Who::Certificate(..) => who,
            Who::Key(id) => item(FIRST, &[&item(der::OCTET_STRING, &[id])]),
        };
        let key = item(der::SEQUENCE, &[&who, &item(der::OCTET_STRING, &[&key])]);
        let (_, curve, point) = once.public_info().map_err(failed)?;
        let algorithm = item(der::SEQUENCE, &[&oid(CURVE), &curve]);
        let origin = item(SECOND, &[&algorithm, &item(der::BIT_STRING, &[&point])]);
        const VERSION: u8 = 3;
        Ok(item(
            SECOND,
            &[
                &der::unsigned(&[VERSION]),
                &item(FIRST, &[&origin]),
                &item(der::SEQUENCE, &[&oid(AGREED_SHA256), &closed]),
                &item(der::SEQUENCE, &[&key]),
            ],
        ))
    }
}

fn rsa_item() -> Vec<u8> {
    const NULL: &[u8] = &[5, 0];
    item(der::SEQUENCE, &[&oid(RSA), NULL])
}

impl Plan {
    pub unsafe fn read(info: *const u8, inner: &str) -> Result<Self> {
        const WITHOUT_NEW_ONES: u32 = 64;
        // SAFETY: the caller guarantees it, and the last field is only read if it is there.
        unsafe {
            let info = info.cast::<EnvelopedInfo>();
            let count = (*info).recipient_count;
            let mut targets = Vec::new();
            if !(*info).recipients.is_null() {
                for one in encode::list(count, (*info).recipients) {
                    let one = one.as_ref().ok_or(error::INVALID_ARGUMENT)?;
                    let serial = item(der::INTEGER, &[&reversed(one.serial.bytes())]);
                    targets.push(Target {
                        who: Who::Certificate(one.issuer.bytes().to_vec(), serial),
                        key: keys::from_info(&one.key_algorithm, &one.key)?,
                        filling: None,
                    });
                }
            } else if (*info).size > WITHOUT_NEW_ONES {
                for one in encode::list(count, (*info).new_recipients) {
                    targets.push(Target::new_kind(one)?);
                }
            }
            let cipher = id((*info).algorithm.id)?;
            check_cipher(&cipher)?;
            Ok(Self {
                targets,
                cipher,
                inner: inner.into(),
            })
        }
    }

    /// The `EnvelopedData`, without saying what it is.
    pub fn encode(&self, content: &[u8]) -> Result<Vec<u8>> {
        let (cipher, size) = cipher(&self.cipher).ok_or(error::BAD_ALGORITHM)?;
        let mut key = alloc::vec![0; size];
        random(&mut key);
        let mut start = alloc::vec![0; cipher.block()];
        random(&mut start);
        let closed = cipher.encrypt(&key, &start, content);
        let closed = closed.ok_or(error::BAD_ALGORITHM)?;
        let targets = self.targets.iter().map(|target| target.encode(&key));
        let targets = targets.collect::<Result<Vec<_>>>()?;
        let is_old = |target: &Target| {
            matches!(target.who, Who::Certificate(..)) && target.key.curve_size().is_none()
        };
        let version = if self.targets.iter().all(is_old) {
            0
        } else {
            2
        };
        let start = item(der::OCTET_STRING, &[&start]);
        let algorithm = item(der::SEQUENCE, &[&oid(&self.cipher), &start]);
        let inside = item(der::CONTEXT, &[&closed]);
        Ok(item(
            der::SEQUENCE,
            &[
                &der::unsigned(&[version]),
                &der::set(der::SET, targets),
                &item(der::SEQUENCE, &[&oid(&self.inner), &algorithm, &inside]),
            ],
        ))
    }
}

/// `CRYPT_ENCRYPT_MESSAGE_PARA`.
#[repr(C)]
pub struct EncryptWith {
    size: u32,
    encoding: u32,
    provider: u64,
    algorithm: Algorithm,
    auxiliary: u64,
    flags: u32,
    inner: u32,
}

const _: () = assert!(size_of::<EncryptWith>() == 56);

/// With another key each time, but always as long.
unsafe fn encrypt(
    with: *const EncryptWith,
    targets: &List<*const Certificate>,
    content: &[u8],
) -> Result<Vec<u8>> {
    const BARE: u32 = 1;
    const BY_KEY: u32 = 4;
    // SAFETY: the caller guarantees it.
    unsafe {
        let with = with.as_ref().ok_or(error::INVALID_ARGUMENT)?;
        let targets = targets.items().iter().map(|one| {
            let data = &one.as_ref().ok_or(error::INVALID_ARGUMENT)?.data;
            Ok(Target {
                who: match with.flags & BY_KEY {
                    0 => Who::of(data),
                    _ => Who::Key(data.key_id()),
                },
                key: keys::of(data)?,
                filling: None,
            })
        });
        let cipher = id(with.algorithm.id)?;
        check_cipher(&cipher)?;
        let plan = Plan {
            targets: targets.collect::<Result<_>>()?,
            cipher,
            inner: inner_kind(with.inner)?.into(),
        };
        let body = plan.encode(content)?;
        Ok(match with.flags & BARE {
            0 => wrapped(ENVELOPED, &body),
            _ => body,
        })
    }
}

unsafe fn bytes<'a>(data: *const u8, size: u32) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    unsafe { Blob { size, data }.bytes() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEncryptMessage(
    with: *const EncryptWith,
    count: u32,
    targets: *const *const Certificate,
    data: *const u8,
    data_size: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        let targets = List {
            count,
            items: targets,
        };
        let content = bytes(data, data_size);
        encrypt(with, &targets, content).and_then(|whole| give(&whole, target, size))
    })
}

/// Signs it and closes the whole signed message inside another one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSignAndEncryptMessage(
    sign: *const SignWith,
    with: *const EncryptWith,
    count: u32,
    targets: *const *const Certificate,
    data: *const u8,
    data_size: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        let run = || {
            let sign = sign.as_ref().ok_or(error::INVALID_ARGUMENT)?;
            let targets = List {
                count,
                items: targets,
            };
            let content = bytes(data, data_size);
            let estimate = || Ok(encrypt(with, &targets, &sign.estimate(content)?)?.len());
            let whole = || encrypt(with, &targets, &sign.sign(content)?);
            give_signed(target, size, estimate, whole)
        };
        run()
    })
}

/// `CRYPT_DECRYPT_MESSAGE_PARA`. The last field is only there if its size says so.
#[repr(C)]
pub struct DecryptWith {
    size: u32,
    encoding: u32,
    stores: List<*const Store>,
    flags: u32,
}

impl DecryptWith {
    unsafe fn certificates(&self) -> Vec<Arc<Data>> {
        // SAFETY: the caller guarantees it.
        let stores = unsafe { self.stores.items() }.iter();
        // SAFETY: igual.
        let stores = stores.filter_map(|&store| unsafe { borrow(store) });
        stores.flat_map(|store| store.certificates()).collect()
    }

    unsafe fn flags(this: *const Self) -> u32 {
        const WITHOUT_FLAGS: u32 = 24;
        // SAFETY: the caller guarantees it.
        unsafe {
            match (*this).size > WITHOUT_FLAGS {
                true => (*this).flags & SILENT,
                false => 0,
            }
        }
    }
}

/// A message as it comes, with all its lengths.
pub fn straight(data: &[u8]) -> Vec<u8> {
    const UNKNOWN: u8 = 0x80;
    let has_none = data.get(1) == Some(&UNKNOWN);
    let done = has_none.then(|| der::straighten(data)).flatten();
    done.unwrap_or_else(|| data.to_vec())
}

unsafe fn decrypt(with: *const DecryptWith, data: &[u8]) -> Result<(Vec<u8>, Arc<Data>)> {
    if with.is_null() {
        return Err(error::INVALID_ARGUMENT);
    }
    let whole = straight(data);
    let message = Enveloped::parse(&whole).ok_or(error::BAD_TAG)?;
    // SAFETY: the caller guarantees it.
    let (certificates, flags) = unsafe { ((*with).certificates(), DecryptWith::flags(with)) };
    message.open_with(&certificates, flags)
}

unsafe fn give_certificate(target: *mut *const Certificate, data: Option<&Arc<Data>>) {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !target.is_null() {
            let context = data.map(|data| Certificate::new(data.clone(), None));
            *target = context.map_or(ptr::null(), Arc::into_raw);
        }
    }
}

/// Without room, it only says how much it can take up: the key is not used for that.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecryptMessage(
    with: *const DecryptWith,
    data: *const u8,
    data_size: u32,
    target: *mut u8,
    size: *mut u32,
    recipient: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        let data = bytes(data, data_size);
        give_certificate(recipient, None);
        if target.is_null() && !size.is_null() && recipient.is_null() {
            let whole = straight(data);
            let message = Enveloped::parse(&whole).ok_or(error::BAD_TAG);
            message.map(|message| *size = message.content.len() as u32)
        } else {
            decrypt(with, data).and_then(|(content, data)| {
                give_certificate(recipient, Some(&data));
                match size.is_null() {
                    true => Ok(()),
                    false => give(&content, target, size),
                }
            })
        }
    })
}

/// A signed message inside an encrypted one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecryptAndVerifyMessageSignature(
    with: *const DecryptWith,
    _verify: u64,
    index: u32,
    data: *const u8,
    data_size: u32,
    target: *mut u8,
    size: *mut u32,
    recipient: *mut *const Certificate,
    signer: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        give_certificate(recipient, None);
        give_certificate(signer, None);
        let run = || {
            let (content, own) = decrypt(with, bytes(data, data_size))?;
            // Some leave out what it is, because the outer one already says it.
            let content = straight(&content);
            let content = match Signed::parse(&content) {
                Some(_) => content,
                None => wrapped(compose::SIGNED, &content),
            };
            let message = Message::whole(&content);
            let found = check(&message, index as usize, &[], false)?;
            give_certificate(recipient, Some(&own));
            give_certificate(signer, Some(&found));
            let signed = Signed::parse(&content).ok_or(error::BAD_TAG)?;
            match size.is_null() {
                true => Ok(()),
                false => give(signed.payload(), target, size),
            }
        };
        run()
    })
}
