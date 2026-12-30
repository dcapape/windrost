//! `CryptEncodeObject`: the other way round, from the Windows structures to the way they are
//! written in a certificate.

use crate::certificate::{Algorithm, Bits, Extension, Info};
use crate::decode::{kind, kind_of};
use crate::der::{self, item};
use crate::fields::NameInfo;
use crate::layout::Layout;
use crate::memory::{self, Name, Parameters, deliver};
use crate::message::reversed;
use crate::{Blob, Bool, Result, ansi, error, finish, keys, names};
use alloc::string::String;
use alloc::vec::Vec;
use core::slice;

pub unsafe fn id(text: *const u8) -> Option<Vec<u8>> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees it.
    let text = str::from_utf8(unsafe { ansi(text) }).ok()?;
    Some(item(der::OID, &[&der::oid_from_text(text)?]))
}

pub unsafe fn algorithm(algorithm: &Algorithm) -> Option<Vec<u8>> {
    const NULL: &[u8] = &[5, 0];
    // SAFETY: the caller guarantees it.
    unsafe {
        let id = id(algorithm.id)?;
        let parameters = match algorithm.parameters.bytes() {
            // Those of the signatures with curves are the only ones that do not even say so.
            [] if ansi(algorithm.id).starts_with(b"1.2.840.10045.4.") => &[],
            [] => NULL,
            parameters => parameters,
        };
        Some(item(der::SEQUENCE, &[&id, parameters]))
    }
}

pub unsafe fn bits(bits: &Bits) -> Vec<u8> {
    // SAFETY: the caller guarantees it.
    let data = unsafe { bits.data.bytes() };
    item(der::BIT_STRING, &[&[bits.unused as u8], data])
}

pub unsafe fn list<'a, T>(count: u32, list: *const T) -> &'a [T] {
    match list.is_null() {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { slice::from_raw_parts(list, count as usize) },
    }
}

/// How many and where: almost all lists start like this.
#[repr(C)]
pub struct List<T> {
    pub count: u32,
    pub items: *const T,
}

impl<T> List<T> {
    pub unsafe fn items(&self) -> &[T] {
        // SAFETY: the caller guarantees it.
        unsafe { list(self.count, self.items) }
    }
}

pub fn joined(tag: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    item(tag, &[&parts.concat()])
}

unsafe fn wide(text: *const u16) -> String {
    // SAFETY: it ends in a null.
    let units = (0..).map(|at| unsafe { text.add(at).read_unaligned() });
    char::decode_utf16(units.take_while(|&unit| unit != 0))
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect()
}

/// `CERT_ALT_NAME_ENTRY`.
#[repr(C)]
struct Alternative {
    choice: u32,
    value: Blob,
}

unsafe fn alternative(entry: &Alternative) -> Option<Vec<u8>> {
    const OTHER: u32 = 1;
    const FOLDER: u32 = 5;
    const ADDRESS: u32 = 8;
    const IDENTIFIER: u32 = 9;
    let tag = der::CONTEXT | entry.choice.checked_sub(1)? as u8;
    // In those that are a text, the first thing in the union is the pointer.
    let pointer = unsafe { (&raw const entry.value).cast::<*const u8>().read() };
    // SAFETY: the caller guarantees it.
    unsafe {
        Some(match entry.choice {
            2 | 3 | 7 => item(tag, &[wide(pointer.cast()).as_bytes()]),
            OTHER => {
                let other = &*pointer.cast::<Algorithm>();
                let value = item(der::CONTEXT_WRAPPER, &[other.parameters.bytes()]);
                item(der::CONTEXT_WRAPPER, &[&id(other.id)?, &value])
            }
            FOLDER => item(der::CONTEXT_WRAPPER | 4, &[entry.value.bytes()]),
            ADDRESS => item(tag, &[entry.value.bytes()]),
            IDENTIFIER => {
                let text = str::from_utf8(ansi(pointer)).ok()?;
                item(tag, &[&der::oid_from_text(text)?])
            }
            _ => return None,
        })
    }
}

unsafe fn alternatives(tag: u8, names: &List<Alternative>) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    let parts = unsafe { names.items() }
        .iter()
        .map(|entry| unsafe { alternative(entry) });
    Some(joined(tag, &parts.collect::<Option<Vec<_>>>()?))
}

unsafe fn name(name: &NameInfo, is_wide: bool) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let groups = list(name.count, name.groups).iter().map(|group| {
            let parts = list(group.count, group.parts).iter().map(|part| {
                let value = match is_wide {
                    true => {
                        let units = part.value.bytes().as_chunks().0.iter();
                        let units: Vec<u16> = units.map(|&u| u16::from_le_bytes(u)).collect();
                        // Without a stated length, it runs up to the null.
                        let text = match part.value.size {
                            0 if !part.value.data.is_null() => wide(part.value.data.cast()),
                            _ => String::from_utf16_lossy(&units),
                        };
                        names::write_value(&text, part.kind)
                    }
                    false => item(names::text_tag(part.kind), &[part.value.bytes()]),
                };
                Some(item(der::SEQUENCE, &[&id(part.id)?, &value]))
            });
            let mut parts = parts.collect::<Option<Vec<_>>>()?;
            // Sets are sorted.
            parts.sort();
            Some(joined(der::SET, &parts))
        });
        Some(joined(der::SEQUENCE, &groups.collect::<Option<Vec<_>>>()?))
    }
}

/// A Windows number, from the least significant byte to the most significant.
fn number(bytes: &[u8]) -> Vec<u8> {
    let mut number = reversed(bytes);
    // Bytes that only repeat the sign are superfluous.
    while let [first, second, ..] = number[..]
        && (first == 0 && second < 0x80 || first == 0xFF && second >= 0x80)
    {
        number.remove(0);
    }
    match number.is_empty() {
        true => item(der::INTEGER, &[&[0]]),
        false => item(der::INTEGER, &[&number]),
    }
}

fn small(value: i32) -> Vec<u8> {
    number(&value.to_le_bytes())
}

/// `PUBLICKEYBLOB` and `PRIVATEKEYBLOB`.
unsafe fn rsa_key(blob: *const u8, is_private: bool) -> Option<Vec<u8>> {
    const HEADER: usize = 20;
    // SAFETY: the caller guarantees it: the header says how long the rest is.
    unsafe {
        let head = slice::from_raw_parts(blob, HEADER);
        let magic: &[u8] = if is_private { b"RSA2" } else { b"RSA1" };
        if &head[8..12] != magic {
            return None;
        }
        let bits = u32::from_le_bytes(head[12..16].try_into().ok()?) as usize;
        let (whole, half) = (bits.div_ceil(8), bits.div_ceil(16));
        let sizes = [whole, half, half, half, half, half, whole];
        let sizes = if is_private { &sizes[..] } else { &sizes[..1] };
        let mut at = HEADER;
        let mut numbers = Vec::new();
        for &size in sizes {
            let part = slice::from_raw_parts(blob.add(at), size);
            numbers.push(der::unsigned(&reversed(part)));
            at += size;
        }
        let exponent = der::unsigned(&reversed(&head[16..20]));
        let parts = match &numbers[..] {
            [modulus] => alloc::vec![modulus.clone(), exponent],
            [modulus, first, second, one, two, coefficient, secret] => alloc::vec![
                der::unsigned(&[]),
                modulus.clone(),
                exponent,
                secret.clone(),
                first.clone(),
                second.clone(),
                one.clone(),
                two.clone(),
                coefficient.clone(),
            ],
            _ => return None,
        };
        Some(joined(der::SEQUENCE, &parts))
    }
}

unsafe fn extensions(list: &[Extension]) -> Option<Vec<u8>> {
    let parts = list.iter().map(|one| {
        let critical = match one.critical {
            0 => Vec::new(),
            _ => item(der::BOOLEAN, &[&[0xFF]]),
        };
        // SAFETY: the caller guarantees it.
        unsafe {
            let value = item(der::OCTET_STRING, &[one.value.bytes()]);
            Some(item(der::SEQUENCE, &[&id(one.id)?, &critical, &value]))
        }
    });
    let parts: Option<Vec<_>> = parts.collect();
    parts.map(|parts| joined(der::SEQUENCE, &parts))
}

/// `CRYPT_ATTRIBUTE`.
#[repr(C)]
pub struct Attribute {
    id: *const u8,
    values: List<Blob>,
}

pub unsafe fn attribute(one: &Attribute) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let values = one.values.items().iter();
        let values = values.map(|value| value.bytes().to_vec()).collect();
        let values = der::set(der::SET, values);
        Some(item(der::SEQUENCE, &[&id(one.id)?, &values]))
    }
}

/// `CERT_SIGNED_CONTENT_INFO`. The signature goes from its last byte to its first, whatever its
/// algorithm.
#[repr(C)]
struct SignedContent {
    content: Blob,
    algorithm: Algorithm,
    signature: Bits,
}

/// What is signed, with what, and the signature.
pub fn signed(content: &[u8], algorithm: &[u8], signature: &[u8]) -> Vec<u8> {
    let signature = item(der::BIT_STRING, &[&[0], signature]);
    item(der::SEQUENCE, &[content, algorithm, &signature])
}

fn time([low, high]: [u32; 2]) -> Vec<u8> {
    der::write_time((high as i64) << 32 | low as i64)
}

unsafe fn certificate(info: &Info) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut parts = Vec::new();
        if info.version != 0 {
            let version = small(info.version as i32);
            parts.push(item(der::VERSION, &[&version]));
        }
        parts.push(number(info.serial.bytes()));
        parts.push(algorithm(&info.signature)?);
        parts.push(info.issuer.bytes().to_vec());
        let validity = [time(info.not_before), time(info.not_after)];
        parts.push(joined(der::SEQUENCE, &validity));
        parts.push(info.subject.bytes().to_vec());
        let key = item(
            der::SEQUENCE,
            &[&algorithm(&info.key_algorithm)?, &bits(&info.key)],
        );
        parts.push(key);
        for (tag, id) in [
            (der::ISSUER_ID, &info.issuer_id),
            (der::SUBJECT_ID, &info.subject_id),
        ] {
            if id.data.size != 0 {
                parts.push(item(tag, &[&[id.unused as u8], id.data.bytes()]));
            }
        }
        let own = list(info.extension_count, info.extensions);
        if !own.is_empty() {
            parts.push(item(der::EXTENSIONS, &[&extensions(own)?]));
        }
        Some(joined(der::SEQUENCE, &parts))
    }
}

/// `CRL_INFO`.
#[repr(C)]
pub struct Revoked {
    version: u32,
    pub signature: Algorithm,
    issuer: Blob,
    this_update: [u32; 2],
    next_update: [u32; 2],
    entries: List<RevokedOne>,
    extensions: List<Extension>,
}

/// `CRL_ENTRY`.
#[repr(C)]
struct RevokedOne {
    serial: Blob,
    date: [u32; 2],
    extensions: List<Extension>,
}

const _: () = assert!(size_of::<Revoked>() == 96 && size_of::<RevokedOne>() == 40);

unsafe fn revoked(info: &Revoked) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut parts = Vec::new();
        if info.version != 0 {
            parts.push(small(info.version as i32));
        }
        parts.push(algorithm(&info.signature)?);
        parts.push(info.issuer.bytes().to_vec());
        parts.push(time(info.this_update));
        if info.next_update != [0; 2] {
            parts.push(time(info.next_update));
        }
        let entries = info.entries.items().iter().map(|one| {
            let mut parts = alloc::vec![number(one.serial.bytes()), time(one.date)];
            if one.extensions.count != 0 {
                parts.push(extensions(one.extensions.items())?);
            }
            Some(joined(der::SEQUENCE, &parts))
        });
        let entries: Vec<_> = entries.collect::<Option<_>>()?;
        if !entries.is_empty() {
            parts.push(joined(der::SEQUENCE, &entries));
        }
        if info.extensions.count != 0 {
            let own = extensions(info.extensions.items())?;
            parts.push(item(der::CONTEXT_WRAPPER, &[&own]));
        }
        Some(joined(der::SEQUENCE, &parts))
    }
}

/// `CERT_REQUEST_INFO`.
#[repr(C)]
struct Request {
    version: u32,
    subject: Blob,
    key: keys::PublicKey,
    attributes: List<Attribute>,
}

const _: () = assert!(size_of::<Request>() == 88);

unsafe fn request(info: &Request) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let attributes = info.attributes.items().iter().map(|one| attribute(one));
        let attributes = attributes.collect::<Option<_>>()?;
        let parts = [
            small(info.version as i32),
            info.subject.bytes().to_vec(),
            keys::encode(&info.key)?,
            der::set(der::CONTEXT_WRAPPER, attributes),
        ];
        Some(joined(der::SEQUENCE, &parts))
    }
}

/// `Err` if it is of an unknown kind.
pub unsafe fn encode(wanted: u32, source: *const u8) -> Result<Option<Vec<u8>>> {
    // SAFETY: the caller gives the structure of that kind.
    let encoded = unsafe {
        match wanted {
            kind::EXTENSIONS => extensions((*source.cast::<List<Extension>>()).items()),
            kind::SIGNED => {
                let one = &*source.cast::<SignedContent>();
                algorithm(&one.algorithm).map(|algorithm| {
                    let signature = reversed(one.signature.data.bytes());
                    signed(one.content.bytes(), &algorithm, &signature)
                })
            }
            kind::CERTIFICATE => certificate(&*source.cast()),
            kind::REVOKED => revoked(&*source.cast()),
            kind::REQUEST => request(&*source.cast()),
            kind::ATTRIBUTE => attribute(&*source.cast()),
            kind::NAME => name(&*source.cast(), false),
            kind::WIDE_NAME => name(&*source.cast(), true),
            kind::PUBLIC_KEY => keys::encode(&*source.cast()),
            kind::ALGORITHM => algorithm(&*source.cast()),
            kind::ALTERNATE_NAME => alternatives(der::SEQUENCE, &*source.cast()),
            kind::KEY_USAGE | kind::BITS => Some(bits(&*source.cast())),
            kind::BASIC_CONSTRAINTS => {
                let [authority, has_length, length] = source.cast::<[u32; 3]>().read();
                let mut parts = Vec::new();
                if authority != 0 {
                    parts.push(item(der::BOOLEAN, &[&[0xFF]]));
                }
                if has_length != 0 {
                    parts.push(small(length as i32));
                }
                Some(joined(der::SEQUENCE, &parts))
            }
            kind::ENHANCED_USAGE => {
                let list = (*source.cast::<List<*const u8>>()).items().iter();
                let parts: Option<Vec<_>> = list.map(|&one| id(one)).collect();
                parts.map(|parts| joined(der::SEQUENCE, &parts))
            }
            kind::POLICIES => {
                /// `CERT_POLICY_INFO`.
                #[repr(C)]
                struct Policy {
                    id: *const u8,
                    qualifiers: List<Algorithm>,
                }
                let list = (*source.cast::<List<Policy>>()).items().iter();
                let parts = list.map(|policy| {
                    let qualifiers = policy.qualifiers.items().iter().map(|one| {
                        let value = one.parameters.bytes();
                        Some(item(der::SEQUENCE, &[&id(one.id)?, value]))
                    });
                    let qualifiers: Vec<_> = qualifiers.collect::<Option<_>>()?;
                    let qualifiers = match qualifiers.is_empty() {
                        true => Vec::new(),
                        false => joined(der::SEQUENCE, &qualifiers),
                    };
                    Some(item(der::SEQUENCE, &[&id(policy.id)?, &qualifiers]))
                });
                let parts: Option<Vec<_>> = parts.collect();
                parts.map(|parts| joined(der::SEQUENCE, &parts))
            }
            kind::AUTHORITY_KEY => {
                /// `CERT_AUTHORITY_KEY_ID2_INFO`.
                #[repr(C)]
                struct Authority {
                    key: Blob,
                    issuer: List<Alternative>,
                    serial: Blob,
                }
                let one = &*source.cast::<Authority>();
                let mut parts = Vec::new();
                if one.key.size != 0 {
                    parts.push(item(der::CONTEXT, &[one.key.bytes()]));
                }
                if one.issuer.count != 0 {
                    match alternatives(der::CONTEXT_WRAPPER | 1, &one.issuer) {
                        Some(issuer) => parts.push(issuer),
                        None => return Ok(None),
                    }
                }
                if one.serial.size != 0 {
                    let mut serial = number(one.serial.bytes());
                    serial[0] = der::CONTEXT | 2;
                    parts.push(serial);
                }
                Some(joined(der::SEQUENCE, &parts))
            }
            kind::OCTETS => {
                let blob = source.cast::<Blob>().read();
                Some(item(der::OCTET_STRING, &[blob.bytes()]))
            }
            kind::INTEGER => Some(small(source.cast::<i32>().read_unaligned())),
            kind::ENUMERATED => {
                let mut whole = small(source.cast::<i32>().read_unaligned());
                whole[0] = der::ENUMERATED;
                Some(whole)
            }
            kind::BIG_INTEGER => Some(number(source.cast::<Blob>().read().bytes())),
            kind::BIG_UNSIGNED => Some(der::unsigned(&reversed(
                source.cast::<Blob>().read().bytes(),
            ))),
            kind::UTC_TIME | kind::TIME => {
                Some(der::write_time(source.cast::<i64>().read_unaligned()))
            }
            kind::RSA_KEY => rsa_key(source, false),
            kind::PRIVATE_RSA_KEY => rsa_key(source, true),
            kind::PRIVATE_KEY => {
                /// `CRYPT_PRIVATE_KEY_INFO`.
                #[repr(C)]
                struct Private {
                    version: u32,
                    algorithm: Algorithm,
                    key: Blob,
                }
                let one = &*source.cast::<Private>();
                algorithm(&one.algorithm).map(|algorithm| {
                    let key = item(der::OCTET_STRING, &[one.key.bytes()]);
                    let version = small(one.version as i32);
                    item(der::SEQUENCE, &[&version, &algorithm, &key])
                })
            }
            kind::CURVE_SIGNATURE => {
                let parts = source.cast::<[Blob; 2]>().read();
                let parts = parts.map(|part| der::unsigned(&reversed(part.bytes())));
                Some(joined(der::SEQUENCE, &parts))
            }
            kind::OBJECT_IDENTIFIER => id(source.cast::<*const u8>().read()),
            _ => return Err(error::FILE_NOT_FOUND),
        }
    };
    Ok(encoded)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEncodeObjectEx(
    _encoding: u32,
    kind: *const u8,
    source: *const u8,
    flags: u32,
    parameters: *const Parameters,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let kind = match memory::name(kind) {
            Name::Number(number) => Some(number),
            Name::Text(id) => kind_of(id),
        };
        let Some(kind) = kind else {
            return finish(Err(error::FILE_NOT_FOUND));
        };
        if source.is_null() {
            return finish(Err(error::INVALID_ARGUMENT));
        }
        match encode(kind, source).and_then(|done| done.ok_or(error::INVALID_ARGUMENT)) {
            Ok(bytes) => {
                let mut layout = Layout::default();
                layout.bytes(&bytes);
                deliver(layout, flags, parameters, target, size)
            }
            Err(error) => finish(Err(error)),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEncodeObject(
    encoding: u32,
    kind: *const u8,
    source: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { CryptEncodeObjectEx(encoding, kind, source, 0, core::ptr::null(), target, size) }
}
