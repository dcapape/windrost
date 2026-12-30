//! Private keys as files carry them (PKCS #8), to and from the blocks of `bcrypt.dll`.

use super::{BAD_DATA, NOT_SUPPORTED, Pair, Result, numbers};
use crate::der::{self, Reader};
use alloc::vec::Vec;

const RSA: &str = "1.2.840.113549.1.1.1";
const CURVE: &str = "1.2.840.10045.2.1";
/// Each curve, with the bytes of its numbers.
const CURVES: [(&str, usize); 3] = [
    ("1.2.840.10045.3.1.7", 32),
    ("1.3.132.0.34", 48),
    ("1.3.132.0.35", 66),
];

const NULL: &[u8] = &[5, 0];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn oid(text: &str) -> Vec<u8> {
    let id = der::oid_from_text(text).unwrap_or_default();
    der::item(der::OID, &[&id])
}

fn is(id: der::Item, text: &str) -> bool {
    der::oid_from_text(text).is_some_and(|known| known == id.content)
}

impl Pair {
    /// `SubjectPublicKeyInfo`: the algorithm, with its parameters, and the key, as the contents of
    /// a `BIT STRING`.
    pub fn public_info(&self) -> Result<(&'static str, Vec<u8>, Vec<u8>)> {
        if let Some(size) = self.curve_size() {
            let blob = self.export(&wide("ECCPUBLICBLOB"))?;
            let curve = CURVES.iter().find(|one| one.1 == size);
            let curve = curve.ok_or(NOT_SUPPORTED)?;
            return Ok((CURVE, oid(curve.0), [&[0, 4], &blob[8..]].concat()));
        }
        let blob = self.export(&wide("RSAPUBLICBLOB"))?;
        let size = u32::from_le_bytes(*blob[8..].first_chunk().unwrap()) as usize;
        let (exponent, modulus) = blob[24..].split_at(size);
        let parts = [der::unsigned(modulus), der::unsigned(exponent)];
        let key = der::item(der::SEQUENCE, &[&parts[0], &parts[1]]);
        Ok((RSA, NULL.to_vec(), [&[0], &key[..]].concat()))
    }

    /// `PrivateKeyInfo`.
    pub fn to_pkcs8(&self) -> Result<Vec<u8>> {
        let version = |number: u8| der::unsigned(&[number]);
        let whole = |algorithm: &[&[u8]], key: &[u8]| {
            let algorithm = der::item(der::SEQUENCE, algorithm);
            let key = der::item(der::OCTET_STRING, &[key]);
            der::item(der::SEQUENCE, &[&version(0), &algorithm, &key])
        };
        if let Some(size) = self.curve_size() {
            let blob = self.export(&wide("ECCPRIVATEBLOB"))?;
            // The kind and the size go before.
            let (point, secret) = blob[8..].split_at(size * 2);
            let curve = CURVES
                .iter()
                .find(|one| one.1 == size)
                .ok_or(NOT_SUPPORTED)?;
            let public = der::item(der::BIT_STRING, &[&[0, 4], point]);
            let parts = [
                version(1),
                der::item(der::OCTET_STRING, &[secret]),
                der::item(der::CONTEXT_WRAPPER | 1, &[&public]),
            ];
            let key = der::item(der::SEQUENCE, &parts.each_ref().map(|part| &part[..]));
            return Ok(whole(&[&oid(CURVE), &oid(curve.0)], &key));
        }
        let blob = self.export(&wide("RSAFULLPRIVATEBLOB"))?;
        let size = |at: usize| u32::from_le_bytes(*blob[at..].first_chunk().unwrap()) as usize;
        let [exponent, modulus, half] = [size(8), size(12), size(16)];
        let mut rest = &blob[24..];
        let mut take = |size: usize| {
            let (part, after) = rest.split_at(size);
            rest = after;
            der::unsigned(part)
        };
        let (e, n) = (take(exponent), take(modulus));
        let [p, q, dp, dq, inverse] = [(); 5].map(|()| take(half));
        let d = take(modulus);
        let key = der::item(
            der::SEQUENCE,
            &[&version(0), &n, &e, &d, &p, &q, &dp, &dq, &inverse],
        );
        Ok(whole(&[&oid(RSA), NULL], &key))
    }

    /// `exchanges` is that a curve key is for agreeing on others and not for signing, which is not
    /// written in it.
    pub fn from_pkcs8(data: &[u8], exchanges: bool) -> Result<Self> {
        let mut whole = Reader(Reader(data).expect(der::SEQUENCE).ok_or(BAD_DATA)?.content);
        whole.expect(der::INTEGER).ok_or(BAD_DATA)?;
        let algorithm = whole.expect(der::SEQUENCE).ok_or(BAD_DATA)?.content;
        let mut algorithm = Reader(algorithm);
        let id = algorithm.expect(der::OID).ok_or(BAD_DATA)?;
        let key = whole.expect(der::OCTET_STRING).ok_or(BAD_DATA)?.content;
        let mut key = Reader(Reader(key).expect(der::SEQUENCE).ok_or(BAD_DATA)?.content);
        key.expect(der::INTEGER).ok_or(BAD_DATA)?;
        if is(id, CURVE) {
            let curve = algorithm.expect(der::OID).ok_or(NOT_SUPPORTED)?;
            let known = CURVES.iter().find(|one| is(curve, one.0));
            let &(_, size) = known.ok_or(NOT_SUPPORTED)?;
            let secret = key.expect(der::OCTET_STRING).ok_or(BAD_DATA)?.content;
            return Self::from_secret(secret, size, exchanges);
        }
        if !is(id, RSA) {
            return Err(NOT_SUPPORTED);
        }
        let mut number = || -> Result<&[u8]> {
            let number = key.expect(der::INTEGER).ok_or(BAD_DATA)?.content;
            Ok(number.strip_prefix(&[0]).unwrap_or(number))
        };
        let (n, e, _d) = (number()?, number()?, number()?);
        let (p, q) = (number()?, number()?);
        const PRIVATE: u32 = u32::from_le_bytes(*b"RSA2");
        let sizes = [n.len() * 8, e.len(), n.len(), p.len(), q.len()];
        let mut blob = numbers(&[PRIVATE]);
        blob.extend(numbers(&sizes.map(|size| size as u32)));
        blob.extend([e, n, p, q].concat());
        Self::import_rsa(&wide("RSAPRIVATEBLOB"), &blob, true)
    }
}
