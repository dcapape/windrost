//! Mensajes firmados (PKCS #7): los de un archivo aparte y los que llevan dentro los
//! programas. Aquí solo se trocean.

use crate::der::{self, Item, Reader};
use alloc::vec::Vec;

const SIGNED_DATA: &str = "1.2.840.113549.1.7.2\0";
const PLAIN_DATA: &str = "1.2.840.113549.1.7.1\0";
/// Los campos opcionales, y el contenido, que va dentro de uno.
const FIRST: u8 = 0xA0;
const SECOND: u8 = 0xA1;
const SET: u8 = 0x31;

pub struct Signed<'a> {
    /// Qué es lo firmado: su identificador, sin traducir.
    pub kind: &'a [u8],
    pub content: Option<Item<'a>>,
    pub certificates: Vec<&'a [u8]>,
    pub signers: Vec<Signer<'a>>,
}

/// Quien firma: su certificado se reconoce por el emisor y el número de serie.
pub struct Signer<'a> {
    pub whole: &'a [u8],
    pub version: u8,
    pub issuer: &'a [u8],
    pub serial: &'a [u8],
    pub hash: Algorithm<'a>,
    pub encryption: Algorithm<'a>,
    pub signature: &'a [u8],
    pub signed: Vec<Attribute<'a>>,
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

/// Todos los elementos de una lista.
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
        // Windows no da los que no dicen nada.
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

fn attribute(item: Item) -> Option<Attribute> {
    let mut fields = Reader(item.content);
    let id = fields.expect(der::OID)?.content;
    let values = elements(fields.expect(SET)?.content)?;
    let values = values.into_iter().map(|value| value.whole).collect();
    Some(Attribute { id, values })
}

fn signer(item: Item) -> Option<Signer> {
    let mut fields = Reader(item.content);
    let version = *fields.expect(der::INTEGER)?.content.last()?;
    let mut who = Reader(fields.expect(der::SEQUENCE)?.content);
    Some(Signer {
        whole: item.whole,
        version,
        issuer: who.expect(der::SEQUENCE)?.whole,
        serial: who.expect(der::INTEGER)?.content,
        hash: Algorithm::parse(fields.expect(der::SEQUENCE)?.content)?,
        signed: attributes(fields.optional(FIRST))?,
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

    /// Lo firmado, sin el envoltorio que tienen los datos sin más.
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

/// La firma que lleva dentro un programa, y lo que se ha firmado de él: todo menos la
/// propia firma y los números que cambian al añadirla.
pub struct Embedded<'a> {
    pub message: &'a [u8],
    pub hashed: [&'a [u8]; 4],
}

/// Si es un programa, con su firma, si la tiene.
pub fn embedded(file: &[u8]) -> Option<Option<Embedded<'_>>> {
    const OPTIONAL_HEADER: usize = 24;
    const CHECKSUM: usize = OPTIONAL_HEADER + 64;
    const SECURITY: usize = 4;
    const ENTRY: usize = 8;
    /// Longitud, versión y tipo, antes del mensaje.
    const WRAPPER: usize = 8;
    const PKCS7: u16 = 2;
    let word = |at: usize| {
        let bytes = file.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let half = |at: usize| Some(word(at)? as u16);
    if !file.starts_with(b"MZ") {
        return None;
    }
    let start = word(0x3C)? as usize;
    if word(start)? != u32::from_le_bytes(*b"PE\0\0") {
        return None;
    }
    let directories = match half(start + OPTIONAL_HEADER)? {
        0x10B => 96,
        0x20B => 112,
        _ => return None,
    };
    let entry = start + OPTIONAL_HEADER + directories + SECURITY * ENTRY;
    let (table, size) = (word(entry)? as usize, word(entry + 4)? as usize);
    if table < entry + ENTRY || size < WRAPPER {
        return Some(None);
    }
    let found = || {
        let wrapped = file.get(table..table.checked_add(size)?)?;
        let length = word(table)? as usize;
        let message = wrapped.get(WRAPPER..length)?;
        let checksum = start + CHECKSUM;
        (half(table + 6)? == PKCS7).then_some(Embedded {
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
