//! Certificates: `CERT_CONTEXT` and what it points to.

use crate::der::{self, Reader};
use crate::layout::{Layout, give};
use crate::property::Properties;
use crate::signed;
use crate::store::Store;
use crate::{Blob, Bool, Result, duplicate, error, finish, hash, release};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use core::slice;
use rustls::pki_types::CertificateDer;

/// The only type of certificate there is.
pub const X509: u32 = 1;

/// `CRYPT_ALGORITHM_IDENTIFIER`.
#[repr(C)]
pub struct Algorithm {
    pub id: *const u8,
    pub parameters: Blob,
}

/// `CRYPT_BIT_BLOB`.
#[repr(C)]
pub struct Bits {
    pub data: Blob,
    pub unused: u32,
}

/// `CERT_EXTENSION`.
#[repr(C)]
pub struct Extension {
    pub id: *const u8,
    pub critical: Bool,
    pub value: Blob,
}

/// `CERT_INFO`. The dates are `FILETIME`, which only requires an alignment of 4.
#[repr(C)]
pub struct Info {
    pub version: u32,
    pub serial: Blob,
    pub signature: Algorithm,
    pub issuer: Blob,
    pub not_before: [u32; 2],
    pub not_after: [u32; 2],
    pub subject: Blob,
    pub key_algorithm: Algorithm,
    pub key: Bits,
    pub issuer_id: Bits,
    pub subject_id: Bits,
    pub extension_count: u32,
    pub extensions: *const Extension,
}

const _: () = assert!(size_of::<Info>() == 208 && size_of::<Extension>() == 32);

/// An already parsed certificate, which several contexts can share. `info` points to the other
/// fields, which do not move or change.
pub struct Data {
    der: Box<[u8]>,
    info: Info,
    _serial: Vec<u8>,
    _texts: Vec<String>,
    extensions: Vec<Extension>,
    /// What the program adds. Everyone sharing the certificate sees it.
    pub properties: Properties,
}

// SAFETY: the pointers point to its own memory, which nobody changes.
unsafe impl Send for Data {}
unsafe impl Sync for Data {}

fn algorithm(content: &[u8], texts: &mut Vec<String>) -> Option<Algorithm> {
    let mut reader = Reader(content);
    let id = keep(texts, reader.expect(der::OID)?.content)?;
    Some(Algorithm {
        id,
        parameters: Blob::new(reader.0),
    })
}

/// Stores the text of an identifier and says where it ends up.
fn keep(texts: &mut Vec<String>, oid: &[u8]) -> Option<*const u8> {
    texts.push(der::oid_to_text(oid)?);
    texts.last().map(|text| text.as_ptr())
}

fn bits(content: &[u8]) -> Option<Bits> {
    let (&unused, data) = content.split_first()?;
    Some(Bits {
        data: Blob::new(data),
        unused: unused as u32,
    })
}

fn file_time(units: i64) -> [u32; 2] {
    [units as u32, (units >> 32) as u32]
}

impl Data {
    pub fn parse(der: &[u8]) -> Option<Arc<Self>> {
        // There may be something after it, which is not part of the certificate.
        let der: Box<[u8]> = Reader(der).expect(der::SEQUENCE)?.whole.into();
        let mut texts = Vec::new();
        let mut outer = Reader(Reader(&der).next()?.content);
        let mut body = Reader(outer.expect(der::SEQUENCE)?.content);
        let signature = outer.expect(der::SEQUENCE)?.content;
        outer.expect(der::BIT_STRING)?;

        let version = match body.optional(der::VERSION) {
            Some(version) => *Reader(version.content)
                .expect(der::INTEGER)?
                .content
                .last()?,
            None => 0,
        };
        // In Windows numbers go from the least significant byte to the most significant.
        let mut serial = body.expect(der::INTEGER)?.content.to_vec();
        serial.reverse();
        body.expect(der::SEQUENCE)?;
        let issuer = body.expect(der::SEQUENCE)?.whole;
        let mut validity = Reader(body.expect(der::SEQUENCE)?.content);
        let not_before = der::time(validity.next()?)?;
        let not_after = der::time(validity.next()?)?;
        let subject = body.expect(der::SEQUENCE)?.whole;
        let mut key = Reader(body.expect(der::SEQUENCE)?.content);
        let key_algorithm = key.expect(der::SEQUENCE)?.content;
        let key = key.expect(der::BIT_STRING)?.content;
        let mut unique_id = |tag| match body.optional(tag) {
            Some(id) => bits(id.content),
            None => bits(&[0]),
        };
        let issuer_id = unique_id(der::ISSUER_ID)?;
        let subject_id = unique_id(der::SUBJECT_ID)?;

        let mut extensions = Vec::new();
        if let Some(list) = body.optional(der::EXTENSIONS) {
            let mut list = Reader(Reader(list.content).expect(der::SEQUENCE)?.content);
            while !list.0.is_empty() {
                let mut fields = Reader(list.expect(der::SEQUENCE)?.content);
                let id = keep(&mut texts, fields.expect(der::OID)?.content)?;
                let critical = fields.optional(der::BOOLEAN);
                extensions.push(Extension {
                    id,
                    critical: critical.is_some_and(|flag| flag.content != [0]) as Bool,
                    value: Blob::new(fields.expect(der::OCTET_STRING)?.content),
                });
            }
        }
        let info = Info {
            version: version as u32,
            serial: Blob::new(&serial),
            signature: algorithm(signature, &mut texts)?,
            issuer: Blob::new(issuer),
            not_before: file_time(not_before),
            not_after: file_time(not_after),
            subject: Blob::new(subject),
            key_algorithm: algorithm(key_algorithm, &mut texts)?,
            key: bits(key)?,
            issuer_id,
            subject_id,
            extension_count: extensions.len() as u32,
            extensions: extensions.as_ptr(),
        };
        Some(Arc::new(Self {
            der,
            info,
            _serial: serial,
            _texts: texts,
            extensions,
            properties: Properties::default(),
        }))
    }

    pub fn der(&self) -> CertificateDer<'_> {
        CertificateDer::from(&*self.der)
    }

    fn field(&self, blob: Blob) -> &[u8] {
        // SAFETY: those of `info` point to other fields of `self`.
        unsafe { slice::from_raw_parts(blob.data, blob.size as usize) }
    }

    pub fn not_before(&self) -> i64 {
        let [low, high] = self.info.not_before;
        (high as i64) << 32 | low as i64
    }

    /// Whether it can sign others, with that many authorities between it and the last one.
    pub fn is_authority(&self, between: usize) -> bool {
        let Some(limits) = self.extension("2.5.29.19") else {
            // Those of the first version could not say it.
            return self.info.version == 0;
        };
        let Some(limits) = Reader(limits).expect(der::SEQUENCE) else {
            return false;
        };
        let mut limits = Reader(limits.content);
        let is_authority = limits.optional(der::BOOLEAN);
        let longest = limits.optional(der::INTEGER).map(|item| {
            let bytes = item.content.iter();
            bytes.fold(0_usize, |all, &byte| all << 8 | byte as usize)
        });
        is_authority.is_some_and(|flag| flag.content != [0])
            && longest.is_none_or(|longest| between <= longest)
    }

    /// The identifier of each extension, and whether it is critical.
    pub fn extension_ids(&self) -> impl Iterator<Item = (&str, bool)> {
        self.extensions.iter().map(|extension| {
            // SAFETY: it is one of the texts of `_texts`, which end in a null.
            let id = unsafe { crate::ansi(extension.id) };
            let id = core::str::from_utf8(id).unwrap_or_default();
            (id, extension.critical != 0)
        })
    }

    /// The issuer is itself, or so it says: the signature is still to be checked.
    pub fn is_self_issued(&self) -> bool {
        self.field(self.info.issuer) == self.field(self.info.subject)
    }

    pub fn not_after(&self) -> i64 {
        let [low, high] = self.info.not_after;
        (high as i64) << 32 | low as i64
    }

    /// From the most significant byte to the least, as it is written.
    pub fn serial(&self) -> Vec<u8> {
        self._serial.iter().rev().copied().collect()
    }

    pub fn issuer(&self) -> &[u8] {
        self.field(self.info.issuer)
    }

    pub fn subject(&self) -> &[u8] {
        self.field(self.info.subject)
    }

    /// The contents of an extension, by its identifier.
    pub fn extension(&self, id: &str) -> Option<&[u8]> {
        let same = |extension: &&Extension| {
            // SAFETY: it is one of the texts of `_texts`, which end in a null.
            let own = unsafe { crate::ansi(extension.id) };
            own == id.as_bytes()
        };
        let found = self.extensions.iter().find(same)?;
        Some(self.field(found.value))
    }

    pub fn hash(&self, algorithm: u32) -> Vec<u8> {
        hash::of(algorithm, &[&self.der])
    }

    /// Whether the issuer and the serial number are those of a `CERT_INFO` of the program.
    pub unsafe fn is_described_by(&self, info: *const Info) -> bool {
        // SAFETY: the caller guarantees it.
        unsafe {
            let read = |blob: Blob| slice::from_raw_parts(blob.data, blob.size as usize);
            read((*info).issuer) == self.issuer()
                && read((*info).serial) == self.field(self.info.serial)
        }
    }

    /// Whether it is the one from that issuer with that number, already from the least significant
    /// byte to the most.
    pub fn is_of(&self, issuer: &[u8], serial: &[u8]) -> bool {
        match signed::key_of_name(issuer) {
            Some(key) => self.key_id() == key,
            None => self.issuer() == issuer && self.field(self.info.serial) == serial,
        }
    }

    /// The identifier of its key: the one that it says or, if it does not, its hash.
    pub fn key_id(&self) -> Vec<u8> {
        let written = self.extension("2.5.29.14");
        let written = written.and_then(|id| der::Reader(id).expect(der::OCTET_STRING));
        match written {
            Some(id) => id.content.to_vec(),
            None => hash::of(hash::SHA1, &[self.field(self.info.key.data)]),
        }
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// An issuer does not repeat serial numbers.
    pub fn is_same(&self, other: &Self) -> bool {
        let key = |data: &Self| (data.info.issuer, data.info.serial);
        let ((issuer, serial), (other_issuer, other_serial)) = (key(self), key(other));
        self.field(issuer) == other.field(other_issuer)
            && self.field(serial) == other.field(other_serial)
    }
}

/// A `CERT_INFO` in which only which certificate it refers to is known.
pub fn put_identity(layout: &mut Layout, issuer: &[u8], serial: &[u8]) {
    let at = layout.reserve(size_of::<Info>());
    layout.blob(at + core::mem::offset_of!(Info, serial), serial);
    layout.blob(at + core::mem::offset_of!(Info, issuer), issuer);
}

/// `CERT_CONTEXT`, and after it what belongs only to this DLL.
#[repr(C)]
pub struct Certificate {
    encoding: u32,
    der: *const u8,
    size: u32,
    info: *const Info,
    store_handle: *const Store,
    pub data: Arc<Data>,
    /// The store it is in, which does not go away while one of these remains.
    pub store: Option<Arc<Store>>,
    /// Its number in it.
    pub index: usize,
}

// SAFETY: as in `Data`.
unsafe impl Send for Certificate {}
unsafe impl Sync for Certificate {}

impl Certificate {
    pub fn new(data: Arc<Data>, place: Option<(Arc<Store>, usize)>) -> Arc<Self> {
        let (store, index) = match place {
            Some((store, index)) => (Some(store), index),
            None => (None, 0),
        };
        Arc::new(Self {
            encoding: X509,
            der: data.der.as_ptr(),
            size: data.der.len() as u32,
            info: &data.info,
            store_handle: store.as_ref().map_or(ptr::null(), Arc::as_ptr),
            data,
            store,
            index,
        })
    }
}

/// Reads the certificate given by the program.
pub unsafe fn parse(encoding: u32, der: *const u8, size: u32) -> Result<Arc<Data>> {
    // The high 16 bits hold the format of the messages, which does not matter here.
    if encoding & 0xFFFF != X509 {
        return Err(error::FILE_NOT_FOUND);
    }
    if der.is_null() {
        return Err(error::BAD_TAG);
    }
    // SAFETY: the caller guarantees it.
    let der = unsafe { slice::from_raw_parts(der, size as usize) };
    Data::parse(der).ok_or(error::BAD_TAG)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateCertificateContext(
    encoding: u32,
    der: *const u8,
    size: u32,
) -> *const Certificate {
    // SAFETY: the caller guarantees it.
    match unsafe { parse(encoding, der, size) } {
        Ok(data) => Arc::into_raw(Certificate::new(data, None)),
        Err(error) => {
            finish(Err(error));
            ptr::null()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateCertificateContext(
    certificate: *const Certificate,
) -> *const Certificate {
    // SAFETY: the caller guarantees it.
    unsafe { duplicate(certificate) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateContext(certificate: *const Certificate) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { release(certificate) };
    1
}

/// Those calculated from the certificate itself.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetCertificateContextProperty(
    certificate: *const Certificate,
    property: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    const SHA1: u32 = 3;
    const MD5: u32 = 4;
    const KEY_ID: u32 = 20;
    const SHA256: u32 = 107;
    // SAFETY: the caller guarantees it.
    let Some(certificate) = (unsafe { certificate.as_ref() }) else {
        return finish(Err(error::INVALID_ARGUMENT));
    };
    let data = &certificate.data;
    if let Some(layout) = data.properties.get(property) {
        // SAFETY: same as above.
        return unsafe { layout.give(target, size) };
    }
    let value = match property {
        SHA1 => data.hash(hash::SHA1),
        MD5 => data.hash(hash::MD5),
        SHA256 => data.hash(hash::SHA256),
        KEY_ID => data.key_id(),
        _ => return finish(Err(error::NOT_FOUND)),
    };
    // SAFETY: same as above.
    finish(unsafe { give(&value, target, size) })
}
