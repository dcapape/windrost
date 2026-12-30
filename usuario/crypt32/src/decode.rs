//! `CryptDecodeObject`: from what is written in a certificate to the Windows structures.

use crate::der::{self, Item, Reader};
use crate::layout::Layout;
use crate::memory::{self, Name, Parameters, deliver};
use crate::message::{put_algorithm, put_attributes, put_signer, reversed};
use crate::names::{self, value};
use crate::signed::{self, Algorithm};
use crate::{Blob, Bool, Result, error, finish};
use alloc::string::String;
use alloc::vec::Vec;

/// The structures, by their number (`X509_*` and `PKCS_*`).
pub mod kind {
    pub const SIGNED: u32 = 1;
    pub const CERTIFICATE: u32 = 2;
    pub const REVOKED: u32 = 3;
    pub const REQUEST: u32 = 4;
    pub const EXTENSIONS: u32 = 5;
    pub const NAME_VALUE: u32 = 6;
    pub const NAME: u32 = 7;
    pub const PUBLIC_KEY: u32 = 8;
    pub const ALTERNATE_NAME: u32 = 12;
    pub const KEY_USAGE: u32 = 14;
    pub const BASIC_CONSTRAINTS: u32 = 15;
    pub const POLICIES: u32 = 16;
    pub const UTC_TIME: u32 = 17;
    pub const RSA_KEY: u32 = 19;
    pub const WIDE_NAME: u32 = 20;
    pub const ATTRIBUTE: u32 = 22;
    pub const WIDE_NAME_VALUE: u32 = 24;
    pub const OCTETS: u32 = 25;
    pub const BITS: u32 = 26;
    pub const INTEGER: u32 = 27;
    pub const BIG_INTEGER: u32 = 28;
    pub const ENUMERATED: u32 = 29;
    pub const TIME: u32 = 30;
    pub const AUTHORITY_KEY: u32 = 31;
    pub const AUTHORITY_ACCESS: u32 = 32;
    pub const CONTENT: u32 = 33;
    pub const DISTRIBUTION_POINTS: u32 = 35;
    pub const ENHANCED_USAGE: u32 = 36;
    pub const BIG_UNSIGNED: u32 = 38;
    pub const PRIVATE_RSA_KEY: u32 = 43;
    pub const PRIVATE_KEY: u32 = 44;
    pub const CURVE_SIGNATURE: u32 = 47;
    pub const OBJECT_IDENTIFIER: u32 = 73;
    pub const ALGORITHM: u32 = 74;
    pub const SIGNER: u32 = 500;
    /// These are only requested by their identifier; the numbers are our own.
    pub const PROGRAM_INFORMATION: u32 = 0xFFF0;
    pub const ATTRIBUTES: u32 = 48;
}

/// The number of the structure of an identifier.
pub fn kind_of(id: &str) -> Option<u32> {
    Some(match id {
        "2.5.29.14" => kind::OCTETS,
        "2.5.29.15" | "2.5.29.4" => kind::KEY_USAGE,
        "2.5.29.17" | "2.5.29.18" | "2.5.29.7" | "2.5.29.8" => kind::ALTERNATE_NAME,
        "2.5.29.19" => kind::BASIC_CONSTRAINTS,
        "2.5.29.31" | "2.5.29.46" => kind::DISTRIBUTION_POINTS,
        "2.5.29.32" => kind::POLICIES,
        "2.5.29.35" => kind::AUTHORITY_KEY,
        "2.5.29.37" => kind::ENHANCED_USAGE,
        "1.3.6.1.5.5.7.1.1" => kind::AUTHORITY_ACCESS,
        "1.2.840.113549.1.9.5" => kind::UTC_TIME,
        "1.2.840.113549.1.9.14" | "1.3.6.1.4.1.311.2.1.14" => kind::EXTENSIONS,
        "1.2.840.113549.1.9.6" => kind::SIGNER,
        "1.3.6.1.4.1.311.2.1.12" => kind::PROGRAM_INFORMATION,
        _ => return None,
    })
}

/// An identifier, without its null.
fn id(content: &[u8]) -> Option<String> {
    let mut text = der::oid_to_text(content)?;
    text.pop();
    Some(text)
}

/// Puts an identifier at `at`.
fn put_id(layout: &mut Layout, at: usize, content: &[u8]) -> Option<()> {
    layout.text(at, &der::oid_to_text(content)?);
    Some(())
}

fn sequence(data: &[u8]) -> Option<Reader<'_>> {
    Some(Reader(Reader(data).expect(der::SEQUENCE)?.content))
}

/// A list at `at`: how many and where. Each one is written by `put`.
fn list<'a>(
    layout: &mut Layout,
    at: usize,
    content: &'a [u8],
    size: usize,
    mut put: impl FnMut(&mut Layout, usize, Item<'a>) -> Option<()>,
) -> Option<()> {
    let items: Vec<Item> = der::elements(content).collect();
    layout.number(at, items.len() as u32);
    if items.is_empty() {
        return Some(());
    }
    let start = layout.reserve(items.len() * size);
    layout.point(at + 8, start);
    for (index, item) in items.into_iter().enumerate() {
        put(layout, start + index * size, item)?;
    }
    Some(())
}

/// The usages stated by a list of identifiers.
pub fn usages(data: &[u8]) -> Vec<String> {
    let content = Reader(data).expect(der::SEQUENCE);
    let items = content
        .into_iter()
        .flat_map(|list| der::elements(list.content));
    items.filter_map(|item| id(item.content)).collect()
}

/// `CERT_ENHKEY_USAGE`.
pub fn put_usages(layout: &mut Layout, usages: &[String]) {
    let at = layout.reserve(16);
    layout.number(at, usages.len() as u32);
    if usages.is_empty() {
        return;
    }
    let list = layout.reserve(usages.len() * 8);
    layout.point(at + 8, list);
    for (index, usage) in usages.iter().enumerate() {
        layout.text(list + index * 8, &(usage.clone() + "\0"));
    }
}

/// `CERT_ALT_NAME_ENTRY`: the kind and, depending on which, a text or some data.
fn put_alternative(layout: &mut Layout, at: usize, item: Item) -> Option<()> {
    const OTHER: u8 = 0;
    const FOLDER: u8 = 4;
    const ADDRESS: u8 = 7;
    const IDENTIFIER: u8 = 8;
    const TEXTS: [u8; 3] = [1, 2, 6];
    let number = item.tag & 0x1F;
    layout.number(at, number as u32 + 1);
    let place = at + 8;
    match number {
        OTHER => {
            let other = layout.reserve(24);
            layout.point(place, other);
            let mut fields = Reader(item.content);
            put_id(layout, other, fields.expect(der::OID)?.content)?;
            layout.blob(other + 8, fields.next()?.content);
        }
        number if TEXTS.contains(&number) => {
            layout.wide(place, &String::from_utf8_lossy(item.content));
        }
        FOLDER | ADDRESS => layout.blob(place, item.content),
        IDENTIFIER => put_id(layout, place, item.content)?,
        _ => layout.blob(place, item.whole),
    }
    Some(())
}

/// `CERT_ALT_NAME_INFO`.
fn put_alternatives(layout: &mut Layout, at: usize, content: &[u8]) -> Option<()> {
    list(layout, at, content, 24, put_alternative)
}

/// `CERT_NAME_INFO`. With two-byte characters, the texts are translated.
fn put_name(layout: &mut Layout, data: &[u8], is_wide: bool) -> Option<()> {
    let at = layout.reserve(16);
    let content = Reader(data).expect(der::SEQUENCE)?.content;
    list(layout, at, content, 16, |layout, at, group| {
        list(layout, at, group.content, 32, |layout, at, part| {
            let mut fields = Reader(part.content);
            put_id(layout, at, fields.expect(der::OID)?.content)?;
            put_value(layout, at + 8, fields.next()?, is_wide);
            Some(())
        })
    })
}

/// The kind of text and the text itself.
fn put_value(layout: &mut Layout, at: usize, item: Item, is_wide: bool) {
    layout.number(at, names::text_kind(item.tag));
    if !is_wide {
        return layout.blob(at + 8, item.content);
    }
    // The bytes are counted without the null, which is also there.
    let text = value(item);
    layout.wide(at + 16, &text);
    layout.number(at + 8, text.encode_utf16().count() as u32 * 2);
}

fn put_extensions(layout: &mut Layout, content: &[u8]) -> Option<()> {
    let at = layout.reserve(16);
    list(layout, at, content, 32, |layout, at, item| {
        let mut fields = Reader(item.content);
        put_id(layout, at, fields.expect(der::OID)?.content)?;
        let critical = fields.optional(der::BOOLEAN);
        layout.number(
            at + 8,
            critical.is_some_and(|flag| flag.content != [0]) as u32,
        );
        layout.blob(at + 16, fields.expect(der::OCTET_STRING)?.content);
        Some(())
    })
}

/// `CRL_DIST_POINTS_INFO`: where, why and who signs it.
fn put_points(layout: &mut Layout, content: &[u8]) -> Option<()> {
    const WHOLE_NAME: u32 = 1;
    const RELATIVE_NAME: u32 = 2;
    let at = layout.reserve(16);
    list(layout, at, content, 64, |layout, at, item| {
        for field in der::elements(item.content) {
            match field.tag & 0x1F {
                0 => {
                    let name = Reader(field.content).next()?;
                    let is_whole = name.tag & 0x1F == 0;
                    layout.number(at, if is_whole { WHOLE_NAME } else { RELATIVE_NAME });
                    if is_whole {
                        put_alternatives(layout, at + 8, name.content)?;
                    }
                }
                1 => layout.bits(at + 24, field.content),
                _ => put_alternatives(layout, at + 48, field.content)?,
            }
        }
        Some(())
    })
}

fn put_policies(layout: &mut Layout, content: &[u8]) -> Option<()> {
    let at = layout.reserve(16);
    list(layout, at, content, 24, |layout, at, item| {
        let mut fields = Reader(item.content);
        put_id(layout, at, fields.expect(der::OID)?.content)?;
        let Some(qualifiers) = fields.next() else {
            return Some(());
        };
        list(
            layout,
            at + 8,
            qualifiers.content,
            24,
            |layout, at, item| {
                let mut fields = Reader(item.content);
                put_id(layout, at, fields.expect(der::OID)?.content)?;
                layout.blob(at + 8, fields.0);
                Some(())
            },
        )
    })
}

/// A key of the old kind: `PUBLICKEYSTRUC`, `RSAPUBKEY` and the numbers, from the least significant
/// byte to the most significant.
fn rsa_blob(content: &[u8], is_private: bool) -> Option<Vec<u8>> {
    const EXCHANGE: u32 = 0xA400;
    let numbers: Vec<Vec<u8>> = der::elements(content)
        .map(|item| {
            let start = item.content.iter().position(|&byte| byte != 0);
            let number = &item.content[start.unwrap_or(item.content.len())..];
            number.iter().rev().copied().collect()
        })
        .collect();
    // The private one starts with its version.
    let numbers = if is_private {
        numbers.get(1..)?
    } else {
        &numbers
    };
    let (modulus, exponent) = (numbers.first()?, numbers.get(1)?);
    let bits = modulus.len().next_multiple_of(8) * 8;
    let mut blob = [if is_private { 7u8 } else { 6 }, 2, 0, 0].to_vec();
    blob.extend(EXCHANGE.to_le_bytes());
    blob.extend(if is_private { b"RSA2" } else { b"RSA1" });
    blob.extend((bits as u32).to_le_bytes());
    let mut short = exponent.clone();
    short.resize(4, 0);
    blob.extend(short);
    let mut add = |number: &[u8], size: usize| {
        blob.extend(number);
        blob.resize(blob.len() + size.checked_sub(number.len())?, 0);
        Some(())
    };
    add(modulus, bits / 8)?;
    if is_private {
        // Modulus, public, private, the two primes, the two exponents and the coefficient.
        let [
            _,
            _,
            secret,
            first,
            second,
            first_exponent,
            second_exponent,
            coefficient,
            ..,
        ] = numbers
        else {
            return None;
        };
        for number in [first, second, first_exponent, second_exponent, coefficient] {
            add(number, bits / 16)?;
        }
        add(secret, bits / 8)?;
    }
    Some(blob)
}

fn put_time(layout: &mut Layout, item: Item) -> Option<()> {
    let time = der::time(item)?;
    layout.bytes(&time.to_le_bytes());
    Some(())
}

/// `SPC_SP_OPUS_INFO`: what the program is called and its page.
fn put_program(layout: &mut Layout, content: &[u8]) -> Option<()> {
    const ADDRESS: u32 = 1;
    const FILE: u32 = 3;
    let at = layout.reserve(24);
    let text = |item: Item| match item.tag & 0x1F {
        // Two-byte characters go from the most significant to the least significant.
        0 => {
            let units = item.content.as_chunks().0.iter();
            let units: Vec<u16> = units.map(|&unit| u16::from_be_bytes(unit)).collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(item.content).into_owned(),
    };
    for field in der::elements(content) {
        let inner = Reader(field.content).next()?;
        if field.tag & 0x1F == 0 {
            layout.wide(at, &text(inner));
            continue;
        }
        // `SPC_LINK`.
        let link = layout.reserve(32);
        let place = if field.tag & 0x1F == 1 {
            at + 8
        } else {
            at + 16
        };
        layout.point(place, link);
        match inner.tag & 0x1F {
            0 => {
                layout.number(link, ADDRESS);
                layout.wide(link + 8, &String::from_utf8_lossy(inner.content));
            }
            2 => {
                layout.number(link, FILE);
                layout.wide(link + 8, &text(Reader(inner.content).next()?));
            }
            _ => layout.number(link, 2),
        }
    }
    Some(())
}

fn decode(wanted: u32, data: &[u8], layout: &mut Layout) -> Result<Option<()>> {
    put(wanted, data, layout).map_err(|()| error::FILE_NOT_FOUND)
}

/// `Err` if it is of a kind that is not known, and `None` if it is not understood.
fn put(wanted: u32, data: &[u8], layout: &mut Layout) -> core::result::Result<Option<()>, ()> {
    let whole = |tag| Reader(data).expect(tag).map(|item| item.content);
    let mut run = || {
        match wanted {
            kind::EXTENSIONS => put_extensions(layout, whole(der::SEQUENCE)?)?,
            kind::NAME => put_name(layout, data, false)?,
            kind::WIDE_NAME => put_name(layout, data, true)?,
            kind::NAME_VALUE | kind::WIDE_NAME_VALUE => {
                let at = layout.reserve(24);
                let is_wide = wanted == kind::WIDE_NAME_VALUE;
                put_value(layout, at, Reader(data).next()?, is_wide);
            }
            kind::PUBLIC_KEY => {
                let mut fields = sequence(data)?;
                let at = layout.reserve(48);
                let algorithm = Algorithm::parse(fields.expect(der::SEQUENCE)?.content)?;
                put_algorithm(layout, at, &algorithm);
                layout.bits(at + 24, fields.expect(der::BIT_STRING)?.content);
            }
            kind::ALGORITHM => {
                let at = layout.reserve(24);
                put_algorithm(layout, at, &Algorithm::parse(whole(der::SEQUENCE)?)?);
            }
            kind::ALTERNATE_NAME => {
                let at = layout.reserve(16);
                put_alternatives(layout, at, whole(der::SEQUENCE)?)?;
            }
            kind::BASIC_CONSTRAINTS => {
                let mut fields = sequence(data)?;
                let at = layout.reserve(12);
                let authority = fields.optional(der::BOOLEAN);
                layout.number(at, authority.is_some_and(|flag| flag.content != [0]) as u32);
                if let Some(length) = fields.optional(der::INTEGER) {
                    layout.number(at + 4, 1);
                    layout.number(at + 8, *length.content.last()? as u32);
                }
            }
            kind::KEY_USAGE | kind::BITS => {
                let at = layout.reserve(24);
                layout.bits(at, whole(der::BIT_STRING)?);
            }
            kind::POLICIES => put_policies(layout, whole(der::SEQUENCE)?)?,
            kind::UTC_TIME | kind::TIME => put_time(layout, Reader(data).next()?)?,
            kind::OCTETS => {
                let at = layout.reserve(16);
                layout.blob(at, whole(der::OCTET_STRING)?);
            }
            kind::INTEGER | kind::ENUMERATED => {
                let tag = if wanted == kind::INTEGER {
                    der::INTEGER
                } else {
                    der::ENUMERATED
                };
                let content = whole(tag)?;
                let start = if content.first()? & 0x80 != 0 { -1 } else { 0 };
                if content.len() > 5 || content.len() == 5 && content[0] != 0 {
                    return None;
                }
                let number = content
                    .iter()
                    .fold(start, |all, &byte| all << 8 | byte as i32);
                layout.bytes(&number.to_le_bytes());
            }
            kind::BIG_INTEGER | kind::BIG_UNSIGNED => {
                let mut number = reversed(whole(der::INTEGER)?);
                if wanted == kind::BIG_UNSIGNED && number.len() > 1 && number.last() == Some(&0) {
                    number.pop();
                }
                let at = layout.reserve(16);
                layout.blob(at, &number);
            }
            kind::AUTHORITY_KEY => {
                let at = layout.reserve(48);
                for field in der::elements(whole(der::SEQUENCE)?) {
                    match field.tag & 0x1F {
                        0 => layout.blob(at, field.content),
                        1 => put_alternatives(layout, at + 16, field.content)?,
                        _ => layout.blob(at + 32, &reversed(field.content)),
                    }
                }
            }
            kind::AUTHORITY_ACCESS => {
                let at = layout.reserve(16);
                list(layout, at, whole(der::SEQUENCE)?, 32, |layout, at, item| {
                    let mut fields = Reader(item.content);
                    put_id(layout, at, fields.expect(der::OID)?.content)?;
                    put_alternative(layout, at + 8, fields.next()?)
                })?;
            }
            kind::CONTENT => {
                let mut fields = sequence(data)?;
                let at = layout.reserve(24);
                put_id(layout, at, fields.expect(der::OID)?.content)?;
                if let Some(content) = fields.next() {
                    layout.blob(at + 8, content.content);
                }
            }
            kind::DISTRIBUTION_POINTS => put_points(layout, whole(der::SEQUENCE)?)?,
            kind::ENHANCED_USAGE => {
                whole(der::SEQUENCE)?;
                put_usages(layout, &usages(data));
            }
            kind::RSA_KEY => layout.bytes(&rsa_blob(whole(der::SEQUENCE)?, false)?),
            kind::PRIVATE_RSA_KEY => layout.bytes(&rsa_blob(whole(der::SEQUENCE)?, true)?),
            kind::PRIVATE_KEY => {
                let mut fields = sequence(data)?;
                let at = layout.reserve(56);
                let version = fields.expect(der::INTEGER)?.content.last()?;
                layout.number(at, *version as u32);
                let algorithm = Algorithm::parse(fields.expect(der::SEQUENCE)?.content)?;
                put_algorithm(layout, at + 8, &algorithm);
                layout.blob(at + 32, fields.expect(der::OCTET_STRING)?.content);
            }
            kind::CURVE_SIGNATURE => {
                let mut fields = sequence(data)?;
                let at = layout.reserve(32);
                for place in [at, at + 16] {
                    let mut number = reversed(fields.expect(der::INTEGER)?.content);
                    if number.last() == Some(&0) {
                        number.pop();
                    }
                    layout.blob(place, &number);
                }
            }
            kind::OBJECT_IDENTIFIER => {
                let at = layout.reserve(8);
                put_id(layout, at, whole(der::OID)?)?;
            }
            kind::ATTRIBUTE | kind::ATTRIBUTES => {
                let is_one = wanted == kind::ATTRIBUTE;
                let content = if is_one { data } else { whole(der::SET)? };
                let attributes = signed::attribute_list(content)?;
                let at = layout.reserve(16);
                put_attributes(layout, at, &attributes);
            }
            kind::SIGNER => put_signer(layout, &signed::signer(Reader(data).next()?)?),
            kind::PROGRAM_INFORMATION => put_program(layout, whole(der::SEQUENCE)?)?,
            _ => return Some(false),
        }
        Some(true)
    };
    match run() {
        Some(false) => Err(()),
        Some(true) => Ok(Some(())),
        None => Ok(None),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecodeObjectEx(
    _encoding: u32,
    kind: *const u8,
    data: *const u8,
    size: u32,
    flags: u32,
    parameters: *const Parameters,
    target: *mut u8,
    target_size: *mut u32,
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
        let mut layout = Layout::default();
        let done = decode(kind, Blob { size, data }.bytes(), &mut layout);
        match done.and_then(|done| done.ok_or(error::BAD_TAG)) {
            Ok(()) => deliver(layout, flags, parameters, target, target_size),
            Err(error) => finish(Err(error)),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecodeObject(
    encoding: u32,
    kind: *const u8,
    data: *const u8,
    size: u32,
    flags: u32,
    target: *mut u8,
    target_size: *mut u32,
) -> Bool {
    const ALLOCATE: u32 = 0x8000;
    // SAFETY: the caller guarantees it.
    unsafe {
        CryptDecodeObjectEx(
            encoding,
            kind,
            data,
            size,
            flags & !ALLOCATE,
            core::ptr::null(),
            target,
            target_size,
        )
    }
}
