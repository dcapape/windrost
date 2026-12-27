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
    /// Los mismos sin trocear, que es lo que se firma.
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

/// Los que hay en una lista, sin la cabecera de esta.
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

pub fn signer(item: Item) -> Option<Signer> {
    let mut fields = Reader(item.content);
    let version = *fields.expect(der::INTEGER)?.content.last()?;
    let mut who = Reader(fields.expect(der::SEQUENCE)?.content);
    let (issuer, serial) = (who.expect(der::SEQUENCE)?, who.expect(der::INTEGER)?);
    let hash = Algorithm::parse(fields.expect(der::SEQUENCE)?.content)?;
    let signed = fields.optional(FIRST);
    Some(Signer {
        whole: item.whole,
        version,
        issuer: issuer.whole,
        serial: serial.content,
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

impl<'a> Signed<'a> {
    /// Lo que entra en el resumen: el contenido sin su cabecera, sea de la clase que sea.
    pub fn hashed(&self) -> &'a [u8] {
        self.content.map_or(&[], |item| item.content)
    }
}

/// La firma que lleva dentro un programa, y lo que se ha firmado de él: todo menos la
/// propia firma y los números que cambian al añadirla.
pub struct Embedded<'a> {
    pub message: &'a [u8],
    pub hashed: [&'a [u8]; 4],
}

/// Dónde están en un programa las dos cosas que cambian al firmarlo: la suma de
/// comprobación y la entrada que dice dónde está la firma.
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

/// Lo que se firmaría de un programa que no lo está.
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

/// Si es un programa, con su firma, si la tiene.
pub fn embedded(file: &[u8]) -> Option<Option<Embedded<'_>>> {
    /// Longitud, versión y tipo, antes del mensaje.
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
