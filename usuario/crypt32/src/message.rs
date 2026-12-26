//! `CryptMsg…` y `CryptQueryObject`: abrir algo firmado y preguntar por sus partes.

use crate::certificate::{self, Certificate, Data, X509};
use crate::der::Reader;
use crate::layout::Layout;
use crate::signed::{Algorithm, Attribute, Signed, Signer, embedded};
use crate::store::Store;
use crate::{Blob, Bool, Result, der, error, file, finish, release, text};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::{ptr, slice};

const PKCS7: u32 = 0x1_0000;

/// Lo que hay detrás de un `HCRYPTMSG`: el mensaje entero, que se trocea al preguntar.
pub struct Message(Vec<u8>);

/// Por qué se puede preguntar.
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
    pub const SIGNATURE: u32 = 27;
    pub const ENCODED_SIGNER: u32 = 28;
    pub const ENCODED: u32 = 29;
}

fn oid(id: &[u8]) -> alloc::string::String {
    der::oid_to_text(id).unwrap_or_else(|| "\0".into())
}

/// Los números de serie van en Windows del byte menos importante al más importante.
fn reversed(serial: &[u8]) -> Vec<u8> {
    serial.iter().rev().copied().collect()
}

/// `CRYPT_ALGORITHM_IDENTIFIER`.
fn put_algorithm(layout: &mut Layout, at: usize, algorithm: &Algorithm) {
    layout.text(at, &oid(algorithm.id));
    layout.blob(at + 8, algorithm.parameters);
}

/// `CRYPT_ATTRIBUTES`: cuántos y dónde. Cada uno, su nombre y sus valores.
fn put_attributes(layout: &mut Layout, at: usize, attributes: &[Attribute]) {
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
fn put_signer(layout: &mut Layout, signer: &Signer) {
    let at = layout.reserve(136);
    layout.number(at, signer.version as u32);
    layout.blob(at + 8, signer.issuer);
    layout.blob(at + 24, &reversed(signer.serial));
    put_algorithm(layout, at + 40, &signer.hash);
    put_algorithm(layout, at + 64, &signer.encryption);
    layout.blob(at + 88, signer.signature);
    put_attributes(layout, at + 104, &signer.signed);
    put_attributes(layout, at + 120, &signer.unsigned);
}

impl Message {
    fn answer(&self, kind: u32, index: usize) -> Result<Layout> {
        const SIGNED: u32 = 2;
        let message = Signed::parse(&self.0).ok_or(error::UNEXPECTED_ENCODING)?;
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
                certificate::put_identity(&mut layout, signer.issuer, &serial);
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
            parameter::ENCODED => bytes(&mut layout, &self.0),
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
    // SAFETY: lo garantiza quien llama.
    let message = unsafe { message.as_ref() }.ok_or(error::INVALID_ARGUMENT);
    match message.and_then(|message| message.answer(kind, index as usize)) {
        // SAFETY: igual que arriba.
        Ok(layout) => unsafe { layout.give(target, size) },
        Err(error) => finish(Err(error)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMsgClose(message: *const Message) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { release(message) };
    1
}

/// Lo que se ha encontrado al mirar unos datos.
struct Found {
    kind: u32,
    format: u32,
    certificates: Vec<Arc<Data>>,
    message: Option<Vec<u8>>,
    certificate: Option<Arc<Data>>,
}

/// Clases de contenido. Se piden con un bit por cada una.
const CERTIFICATE: u32 = 1;
const SIGNED: u32 = 8;
const EMBEDDED: u32 = 10;
const BINARY: u32 = 1;
const BASE64: u32 = 2;

fn look(data: &[u8], kinds: u32, formats: u32) -> Option<Found> {
    let wanted = |kind: u32| kinds & 1 << kind != 0;
    let signed = |message: &[u8], kind| {
        let certificates = Signed::parse(message)?.certificates;
        Some(Found {
            kind,
            format: BINARY,
            certificates: certificates.into_iter().filter_map(Data::parse).collect(),
            // Detrás puede haber relleno.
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

/// Mira qué hay en un archivo o en un bloque de memoria y abre lo que entiende: un
/// certificado, algo firmado o la firma de un programa.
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
    // SAFETY: lo garantiza quien llama; los que no quiere son nulos.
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
            let opened = content.map(|content| Arc::into_raw(Arc::new(Message(content))));
            message.write(opened.unwrap_or(ptr::null()));
        }
        if !context.is_null() {
            let opened = certificate.map(|data| Arc::into_raw(Certificate::new(data, None)));
            context.write(opened.unwrap_or(ptr::null()));
        }
        finish(result)
    }
}
