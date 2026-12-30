//! Signed messages (PKCS #7): those in a separate file and those that programs carry inside. Here
//! they are only split up.

use crate::bcrypt::pkcs8::oid;
use crate::der::{self, Item, Reader};
use alloc::borrow::Cow;
use alloc::vec::Vec;

const SIGNED_DATA: &str = "1.2.840.113549.1.7.2\0";
const PLAIN_DATA: &str = "1.2.840.113549.1.7.1\0";
/// The optional fields, and the content, which goes inside one.
const FIRST: u8 = 0xA0;
const SECOND: u8 = 0xA1;
const SET: u8 = 0x31;

pub struct Signed<'a> {
    /// What is signed: its identifier, untranslated.
    pub kind: &'a [u8],
    pub content: Option<Item<'a>>,
    pub certificates: Vec<&'a [u8]>,
    pub signers: Vec<Signer<'a>>,
}

/// The signer: its certificate is recognized by the issuer and the serial number, or by its key. For
/// the latter Windows has a special issuer, which only holds it, and the number zero.
pub struct Signer<'a> {
    pub whole: &'a [u8],
    pub version: u8,
    pub issuer: Cow<'a, [u8]>,
    pub serial: &'a [u8],
    pub hash: Algorithm<'a>,
    pub encryption: Algorithm<'a>,
    pub signature: &'a [u8],
    pub signed: Vec<Attribute<'a>>,
    /// The same ones without splitting, which is what is signed.
    pub signed_whole: Option<&'a [u8]>,
    pub unsigned: Vec<Attribute<'a>>,
}

pub struct Algorithm<'a> {
    pub id: &'a [u8],
    pub parameters: &'a [u8],
}

pub struct Attribute<'a> {
    pub id: &'a [u8],
    pub values: Vec<&'a [u8]>,
}

/// All the elements of a list.
fn elements(list: &[u8]) -> Option<Vec<Item<'_>>> {
    let mut reader = Reader(list);
    let mut found = Vec::new();
    while !reader.0.is_empty() {
        found.push(reader.next()?);
    }
    Some(found)
}

impl<'a> Algorithm<'a> {
    pub fn parse(content: &'a [u8]) -> Option<Self> {
        const NULL: &[u8] = &[5, 0];
        let mut reader = Reader(content);
        let id = reader.expect(der::OID)?.content;
        // Windows does not give the ones that say nothing.
        let parameters = if reader.0 == NULL { &[] } else { reader.0 };
        Some(Self { id, parameters })
    }
}

fn attributes(list: Option<Item>) -> Option<Vec<Attribute>> {
    let Some(list) = list else {
        return Some(Vec::new());
    };
    elements(list.content)?.into_iter().map(attribute).collect()
}

/// The ones in a list, without the list's header.
pub fn attribute_list(content: &[u8]) -> Option<Vec<Attribute<'_>>> {
    elements(content)?.into_iter().map(attribute).collect()
}

fn attribute(item: Item) -> Option<Attribute> {
    let mut fields = Reader(item.content);
    let id = fields.expect(der::OID)?.content;
    let values = elements(fields.expect(SET)?.content)?;
    let values = values.into_iter().map(|value| value.whole).collect();
    Some(Attribute { id, values })
}

const KEY_ID: &str = "1.3.6.1.4.1.311.10.7.1";

/// The issuer that says which key it is.
pub fn name_of_key(key: &[u8]) -> Vec<u8> {
    let key = der::item(der::OCTET_STRING, &[key]);
    let one = der::item(der::SEQUENCE, &[&oid(KEY_ID), &key]);
    der::item(der::SEQUENCE, &[&der::item(der::SET, &[&one])])
}

/// The key that an issuer like that says.
pub fn key_of_name(name: &[u8]) -> Option<&[u8]> {
    let names = Reader(name).expect(der::SEQUENCE)?;
    let one = Reader(names.content).expect(der::SET)?;
    let mut one = Reader(Reader(one.content).expect(der::SEQUENCE)?.content);
    let is_key = one.expect(der::OID)?.whole == oid(KEY_ID);
    let key = one.expect(der::OCTET_STRING)?.content;
    is_key.then_some(key)
}

pub fn signer(item: Item) -> Option<Signer> {
    let mut fields = Reader(item.content);
    let version = *fields.expect(der::INTEGER)?.content.last()?;
    let who = fields.next()?;
    let (issuer, serial) = match who.tag {
        der::SEQUENCE => {
            let mut who = Reader(who.content);
            let issuer = who.expect(der::SEQUENCE)?.whole;
            (Cow::Borrowed(issuer), who.expect(der::INTEGER)?.content)
        }
        der::CONTEXT => (Cow::Owned(name_of_key(who.content)), &[0][..]),
        _ => return None,
    };
    let hash = Algorithm::parse(fields.expect(der::SEQUENCE)?.content)?;
    let signed = fields.optional(FIRST);
    Some(Signer {
        whole: item.whole,
        version,
        issuer,
        serial,
        hash,
        signed: attributes(signed)?,
        signed_whole: signed.map(|item| item.whole),
        encryption: Algorithm::parse(fields.expect(der::SEQUENCE)?.content)?,
        signature: fields.expect(der::OCTET_STRING)?.content,
        unsigned: attributes(fields.optional(SECOND))?,
    })
}

impl<'a> Signed<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        let mut outer = Reader(Reader(data).expect(der::SEQUENCE)?.content);
        if der::oid_to_text(outer.expect(der::OID)?.content)? != SIGNED_DATA {
            return None;
        }
        let body = Reader(outer.expect(FIRST)?.content).expect(der::SEQUENCE)?;
        let mut body = Reader(body.content);
        body.expect(der::INTEGER)?;
        body.expect(SET)?;
        let mut inner = Reader(body.expect(der::SEQUENCE)?.content);
        let kind = inner.expect(der::OID)?.content;
        let content = match inner.optional(FIRST) {
            Some(content) => Some(Reader(content.content).next()?),
            None => None,
        };
        let certificates = match body.optional(FIRST) {
            Some(list) => elements(list.content)?,
            None => Vec::new(),
        };
        body.optional(SECOND);
        let signers = elements(body.expect(SET)?.content)?;
        Some(Self {
            kind,
            content,
            certificates: certificates.into_iter().map(|item| item.whole).collect(),
            signers: signers.into_iter().map(signer).collect::<Option<_>>()?,
        })
    }

    /// What is signed, without the wrapper that plain data has.
    pub fn payload(&self) -> &'a [u8] {
        match self.content {
            Some(item) if der::oid_to_text(self.kind).as_deref() == Some(PLAIN_DATA) => {
                item.content
            }
            Some(item) => item.whole,
            None => &[],
        }
    }
}

impl<'a> Signed<'a> {
    /// What goes into the hash: the content without its header, whatever its kind.
    pub fn hashed(&self) -> &'a [u8] {
        self.content.map_or(&[], |item| item.content)
    }
}

/// The signature a program carries inside, and what has been signed of it: everything except the
/// signature itself and the numbers that change when it is added.
pub struct Embedded<'a> {
    pub message: &'a [u8],
    pub hashed: [&'a [u8]; 4],
}

/// Where in a program the two things that change when signing it are: the checksum and the entry
/// that says where the signature is.
fn places(file: &[u8]) -> Option<(usize, usize)> {
    const OPTIONAL_HEADER: usize = 24;
    const CHECKSUM: usize = OPTIONAL_HEADER + 64;
    const SECURITY: usize = 4;
    if !file.starts_with(b"MZ") {
        return None;
    }
    let start = word(file, 0x3C)? as usize;
    if word(file, start)? != u32::from_le_bytes(*b"PE\0\0") {
        return None;
    }
    let directories = match word(file, start + OPTIONAL_HEADER)? as u16 {
        0x10B => 96,
        0x20B => 112,
        _ => return None,
    };
    let entry = start + OPTIONAL_HEADER + directories + SECURITY * ENTRY;
    word(file, entry + 4)?;
    Some((start + CHECKSUM, entry))
}

const ENTRY: usize = 8;

fn word(file: &[u8], at: usize) -> Option<u32> {
    let bytes = file.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// What would be signed of a program that is not signed.
pub fn unsigned_parts(file: &[u8]) -> [&[u8]; 3] {
    match places(file) {
        Some((checksum, entry)) => [
            &file[..checksum],
            &file[checksum + 4..entry],
            &file[entry + ENTRY..],
        ],
        None => [file, &[], &[]],
    }
}

/// If it is a program, with its signature, if it has one.
pub fn embedded(file: &[u8]) -> Option<Option<Embedded<'_>>> {
    /// Length, version and type, before the message.
    const WRAPPER: usize = 8;
    const PKCS7: u32 = 2;
    let (checksum, entry) = places(file)?;
    let (table, size) = (word(file, entry)? as usize, word(file, entry + 4)? as usize);
    if table < entry + ENTRY || size < WRAPPER {
        return Some(None);
    }
    let found = || {
        let wrapped = file.get(table..table.checked_add(size)?)?;
        let length = word(file, table)? as usize;
        let message = wrapped.get(WRAPPER..length)?;
        (word(file, table + 4)? >> 16 == PKCS7).then_some(Embedded {
            message,
            hashed: [
                &file[..checksum],
                &file[checksum + 4..entry],
                &file[entry + ENTRY..table],
                &file[table + size..],
            ],
        })
    };
    Some(found())
}
