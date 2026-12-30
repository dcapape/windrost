//! `.pfx` and `.p12` files (PKCS #12): certificates with their private keys, under a password.
//!
//! They are read with any of the encryptions that programs have used. They are written with
//! AES-256 and SHA-256, which Windows and OpenSSL understand.

use crate::bcrypt::pkcs8::oid;
use crate::bcrypt::{Kind, Mode, Secret, keyed, pbkdf2, plain, random};
use crate::certificate::Data;
use crate::der::{self, Item, Reader};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use des::cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};

const DATA: &str = "1.2.840.113549.1.7.1";
const ENCRYPTED_DATA: &str = "1.2.840.113549.1.7.6";
const NESTED: &str = "1.2.840.113549.1.12.10.1.6";
const PLAIN_KEY: &str = "1.2.840.113549.1.12.10.1.1";
const SHROUDED_KEY: &str = "1.2.840.113549.1.12.10.1.2";
const CERTIFICATE: &str = "1.2.840.113549.1.12.10.1.3";
const X509: &str = "1.2.840.113549.1.9.22.1";
const FRIENDLY_NAME: &str = "1.2.840.113549.1.9.20";
const LOCAL_ID: &str = "1.2.840.113549.1.9.21";
const WITH_PARTS: &str = "1.2.840.113549.1.5.13";
const DERIVATION: &str = "1.2.840.113549.1.5.12";
const HMAC_SHA256: &str = "1.2.840.113549.2.9";
const AES256: &str = "2.16.840.1.101.3.4.1.42";
const SHA256: &str = "2.16.840.1.101.3.4.2.1";

/// How many rounds the password goes through in what is written: there are up to three passwords to
/// derive for each key, and .NET refuses files that ask for more than 600 000 in all.
const ROUNDS: u32 = 50_000;
/// No program asks for so many. More would leave the one that opens it waiting.
const MAX_ROUNDS: u32 = 10_000_000;
/// The boxes inside boxes that are followed.
const MAX_DEPTH: usize = 4;

/// What it carries, without its keys being tied to its certificates.
#[derive(Default)]
pub struct Content {
    pub certificates: Vec<Found>,
    /// Each one as PKCS #8.
    pub keys: Vec<Vec<u8>>,
    /// Some key is encrypted in a way that is not known.
    pub is_partial: bool,
}

pub struct Found {
    pub data: Arc<Data>,
    pub friendly_name: Option<String>,
}

/// A certificate that is going to be written, with its key if it has it.
pub struct Written {
    pub data: Arc<Data>,
    pub friendly_name: Option<String>,
    pub key: Option<Vec<u8>>,
}

/// The file as it comes: what it carries, and what the password is checked with.
pub struct Package<'a> {
    content: &'a [u8],
    kind: Kind,
    digest: &'a [u8],
    salt: &'a [u8],
    rounds: u32,
}

fn text(id: Item) -> Option<String> {
    let mut text = der::oid_to_text(id.content)?;
    text.pop();
    Some(text)
}

fn sequence(data: &[u8]) -> Option<Reader<'_>> {
    Some(Reader(Reader(data).expect(der::SEQUENCE)?.content))
}

fn small(item: Item) -> Option<u32> {
    let number = item.content.strip_prefix(&[0]).unwrap_or(item.content);
    (number.len() <= 4).then(|| number.iter().fold(0, |all, &byte| all << 8 | byte as u32))
}

fn rounds(item: Item) -> Option<u32> {
    small(item).filter(|rounds| (1..=MAX_ROUNDS).contains(rounds))
}

/// The password as two-byte letters, the most significant first, and with its null.
pub fn big_endian(password: &str) -> Vec<u8> {
    let units = password.encode_utf16().chain([0]);
    units.flat_map(u16::to_be_bytes).collect()
}

/// The key that comes out of a password in the way of these files (RFC 7292, appendix B).
fn derive(
    kind: Kind,
    purpose: u8,
    password: &[u8],
    salt: &[u8],
    rounds: u32,
    size: usize,
) -> Vec<u8> {
    let block = kind.block();
    let fill = |data: &[u8]| -> Vec<u8> {
        let size = data.len().next_multiple_of(block);
        data.iter().cycle().take(size).copied().collect()
    };
    let start = alloc::vec![purpose; block];
    let mut blocks = [fill(salt), fill(password)].concat();
    let mut key = Vec::new();
    loop {
        let mut hash = plain(kind, &[&start, &blocks]);
        for _ in 1..rounds {
            hash = plain(kind, &[&hash]);
        }
        key.extend(&hash);
        if key.len() >= size {
            key.truncate(size);
            return key;
        }
        // For the next piece, that hash plus one is added to each block.
        for part in blocks.chunks_mut(block) {
            let mut carry = 1;
            for (at, byte) in part.iter_mut().enumerate().rev() {
                carry += *byte as u16 + hash[at % hash.len()] as u16;
                *byte = carry as u8;
                carry >>= 8;
            }
        }
    }
}

pub enum Cipher {
    Aes,
    TripleDes,
    /// With as many bits as its key has.
    Rc2,
}

/// The last block is filled with the number of bytes left over.
fn unfilled(mut data: Vec<u8>, block: usize) -> Option<Vec<u8>> {
    let extra = *data.last()? as usize;
    let start = data.len().checked_sub(extra)?;
    let is_right =
        (1..=block).contains(&extra) && data[start..].iter().all(|&b| b as usize == extra);
    is_right.then(|| {
        data.truncate(start);
        data
    })
}

fn chained<C: BlockCipherDecrypt>(cipher: &C, start: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    const BLOCK: usize = 8;
    let mut previous: [u8; BLOCK] = start.try_into().ok()?;
    let mut plain = data.to_vec();
    for block in plain.as_chunks_mut::<BLOCK>().0 {
        let next = *block;
        let whole: &mut Block<C> = (&mut block[..]).try_into().ok()?;
        cipher.decrypt_block(whole);
        block
            .iter_mut()
            .zip(previous)
            .for_each(|(b, mask)| *b ^= mask);
        previous = next;
    }
    unfilled(plain, BLOCK)
}

impl Cipher {
    pub fn block(&self) -> usize {
        if matches!(self, Self::Aes) { 16 } else { 8 }
    }

    /// RC2 is only for reading what others left.
    pub fn encrypt(&self, key: &[u8], start: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let block = self.block();
        let extra = block - data.len() % block;
        let mut closed = data.to_vec();
        closed.resize(data.len() + extra, extra as u8);
        match self {
            Self::Aes => {
                let mut start = start.try_into().ok()?;
                Secret::new(key)?.blocks(Mode::Cbc, &mut start, &mut closed, true);
            }
            Self::TripleDes => {
                let cipher = des::TdesEde3::new_from_slice(key).ok()?;
                let mut previous: [u8; 8] = start.try_into().ok()?;
                for block in closed.as_chunks_mut::<8>().0 {
                    block
                        .iter_mut()
                        .zip(previous)
                        .for_each(|(b, mask)| *b ^= mask);
                    let whole: &mut Block<des::TdesEde3> = (&mut block[..]).try_into().ok()?;
                    cipher.encrypt_block(whole);
                    previous = *block;
                }
            }
            Self::Rc2 => return None,
        }
        Some(closed)
    }

    pub fn decrypt(&self, key: &[u8], start: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let block = self.block();
        if data.is_empty() || !data.len().is_multiple_of(block) {
            return None;
        }
        match self {
            Self::Aes => {
                let mut start = start.try_into().ok()?;
                let mut plain = data.to_vec();
                Secret::new(key)?.blocks(Mode::Cbc, &mut start, &mut plain, false);
                unfilled(plain, block)
            }
            Self::TripleDes => chained(&des::TdesEde3::new_from_slice(key).ok()?, start, data),
            Self::Rc2 => chained(&rc2::Rc2::new_from_slice(key).ok()?, start, data),
        }
    }
}

/// `None` if the password is wrong or the encryption is not known.
fn decrypt(algorithm: &[u8], password: &str, data: &[u8]) -> Option<Vec<u8>> {
    let mut algorithm = Reader(algorithm);
    let id = text(algorithm.expect(der::OID)?)?;
    let mut parameters = sequence(algorithm.0)?;
    if id == WITH_PARTS {
        let mut derivation = Reader(parameters.expect(der::SEQUENCE)?.content);
        let mut encryption = Reader(parameters.expect(der::SEQUENCE)?.content);
        if text(derivation.expect(der::OID)?)? != DERIVATION {
            return None;
        }
        let mut derivation = sequence(derivation.0)?;
        let salt = derivation.expect(der::OCTET_STRING)?.content;
        let rounds = rounds(derivation.expect(der::INTEGER)?)?;
        let _size = derivation.optional(der::INTEGER);
        let hash = match derivation.optional(der::SEQUENCE) {
            Some(hash) => text(Reader(hash.content).expect(der::OID)?)?,
            None => "1.2.840.113549.2.7".into(),
        };
        let hash = match &hash[..] {
            "1.2.840.113549.2.7" => Kind::Sha1,
            HMAC_SHA256 => Kind::Sha256,
            "1.2.840.113549.2.10" => Kind::Sha384,
            "1.2.840.113549.2.11" => Kind::Sha512,
            _ => return None,
        };
        let (cipher, size) = match &text(encryption.expect(der::OID)?)?[..] {
            "2.16.840.1.101.3.4.1.2" => (Cipher::Aes, 16),
            "2.16.840.1.101.3.4.1.22" => (Cipher::Aes, 24),
            AES256 => (Cipher::Aes, 32),
            "1.2.840.113549.3.7" => (Cipher::TripleDes, 24),
            _ => return None,
        };
        let start = encryption.expect(der::OCTET_STRING)?.content;
        let mut key = alloc::vec![0; size];
        pbkdf2(hash, password.as_bytes(), salt, rounds as u64, &mut key);
        return cipher.decrypt(&key, start, data);
    }
    let (cipher, size) = match &id[..] {
        "1.2.840.113549.1.12.1.3" => (Cipher::TripleDes, 24),
        "1.2.840.113549.1.12.1.4" => (Cipher::TripleDes, 16),
        "1.2.840.113549.1.12.1.5" => (Cipher::Rc2, 16),
        "1.2.840.113549.1.12.1.6" => (Cipher::Rc2, 5),
        _ => return None,
    };
    let salt = parameters.expect(der::OCTET_STRING)?.content;
    let rounds = rounds(parameters.expect(der::INTEGER)?)?;
    let with = |password: &[u8]| {
        const FOR_KEY: u8 = 1;
        const FOR_START: u8 = 2;
        let mut key = derive(Kind::Sha1, FOR_KEY, password, salt, rounds, size);
        if matches!(cipher, Cipher::TripleDes) && size == 16 {
            key.extend_from_within(..8);
        }
        let start = derive(Kind::Sha1, FOR_START, password, salt, rounds, 8);
        cipher.decrypt(&key, &start, data)
    };
    // Without a password, some use the empty one and others none at all.
    match with(&big_endian(password)) {
        None if password.is_empty() => with(&[]),
        plain => plain,
    }
}

/// `EncryptedPrivateKeyInfo`. Without encryption, it is not one.
pub fn open_key(data: &[u8], password: &str) -> Option<Vec<u8>> {
    let mut whole = sequence(data)?;
    let algorithm = whole.expect(der::SEQUENCE)?.content;
    decrypt(
        algorithm,
        password,
        whole.expect(der::OCTET_STRING)?.content,
    )
}

impl<'a> Package<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        const VERSION: u32 = 3;
        let mut outer = sequence(data)?;
        if small(outer.expect(der::INTEGER)?)? != VERSION {
            return None;
        }
        let mut content = Reader(outer.expect(der::SEQUENCE)?.content);
        if text(content.expect(der::OID)?)? != DATA {
            return None;
        }
        let content = Reader(content.next()?.content).expect(der::OCTET_STRING)?;
        let mut check = Reader(outer.expect(der::SEQUENCE)?.content);
        let mut digest = Reader(check.expect(der::SEQUENCE)?.content);
        let algorithm = Reader(digest.expect(der::SEQUENCE)?.content).expect(der::OID)?;
        let kind = match &text(algorithm)?[..] {
            "1.3.14.3.2.26" => Kind::Sha1,
            SHA256 => Kind::Sha256,
            "2.16.840.1.101.3.4.2.2" => Kind::Sha384,
            "2.16.840.1.101.3.4.2.3" => Kind::Sha512,
            _ => return None,
        };
        let salt = check.expect(der::OCTET_STRING)?.content;
        let rounds = match check.optional(der::INTEGER) {
            Some(item) => rounds(item)?,
            None => 1,
        };
        Some(Self {
            content: content.content,
            kind,
            digest: digest.expect(der::OCTET_STRING)?.content,
            salt,
            rounds,
        })
    }

    pub fn accepts(&self, password: &str) -> bool {
        let is = |password: &[u8]| {
            let digest = check(self.kind, password, self.salt, self.rounds, self.content);
            digest == self.digest
        };
        is(&big_endian(password)) || password.is_empty() && is(&[])
    }

    /// What it has inside, with the right password. `None` if it is not well written.
    pub fn open(&self, password: &str) -> Option<Content> {
        let mut found = Content::default();
        for part in der::elements(sequence(self.content)?.0) {
            let mut part = Reader(part.content);
            let id = text(part.expect(der::OID)?)?;
            let value = part.expect(der::CONTEXT_WRAPPER)?.content;
            let boxes = match &id[..] {
                DATA => Reader(value).expect(der::OCTET_STRING)?.content.to_vec(),
                ENCRYPTED_DATA => {
                    let mut whole = sequence(value)?;
                    whole.expect(der::INTEGER)?;
                    let mut inside = Reader(whole.expect(der::SEQUENCE)?.content);
                    inside.expect(der::OID)?;
                    let algorithm = inside.expect(der::SEQUENCE)?.content;
                    let data = inside.expect(der::CONTEXT)?.content;
                    match decrypt(algorithm, password, data) {
                        Some(plain) => plain,
                        None => {
                            found.is_partial = true;
                            continue;
                        }
                    }
                }
                // For whoever has a certain key, instead of a password.
                _ => {
                    found.is_partial = true;
                    continue;
                }
            };
            found.boxes(&boxes, password, 0)?;
        }
        Some(found)
    }
}

/// The keyed hash of all that it carries.
fn check(kind: Kind, password: &[u8], salt: &[u8], rounds: u32, content: &[u8]) -> Vec<u8> {
    const FOR_CHECKING: u8 = 3;
    let key = derive(kind, FOR_CHECKING, password, salt, rounds, kind.size());
    keyed(kind, &key, &[content])
}

fn friendly_name(attributes: Option<Item>) -> Option<String> {
    for one in der::elements(attributes?.content) {
        let mut one = Reader(one.content);
        if text(one.expect(der::OID)?)? == FRIENDLY_NAME {
            let value = Reader(one.expect(der::SET)?.content).expect(der::TWO_BYTE_STRING)?;
            let (units, _) = value.content.as_chunks();
            let units: Vec<u16> = units.iter().map(|&unit| u16::from_be_bytes(unit)).collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    None
}

impl Content {
    fn boxes(&mut self, data: &[u8], password: &str, depth: usize) -> Option<()> {
        for one in der::elements(sequence(data)?.0) {
            let mut one = Reader(one.content);
            let id = text(one.expect(der::OID)?)?;
            let value = one.expect(der::CONTEXT_WRAPPER)?.content;
            let attributes = one.optional(der::SET);
            match &id[..] {
                PLAIN_KEY => self.keys.push(value.to_vec()),
                SHROUDED_KEY => match open_key(value, password) {
                    Some(key) => self.keys.push(key),
                    None => self.is_partial = true,
                },
                CERTIFICATE => {
                    let mut inside = sequence(value)?;
                    if text(inside.expect(der::OID)?)? != X509 {
                        continue;
                    }
                    let inside = Reader(inside.expect(der::CONTEXT_WRAPPER)?.content);
                    let der = { inside }.expect(der::OCTET_STRING)?.content;
                    self.certificates.push(Found {
                        data: Data::parse(der)?,
                        friendly_name: friendly_name(attributes),
                    });
                }
                NESTED if depth < MAX_DEPTH => self.boxes(value, password, depth + 1)?,
                // Lists of revoked ones and other secrets.
                _ => {}
            }
        }
        Some(())
    }
}

// --- Writing them ---

fn identifier(id: &str, parameters: &[u8]) -> Vec<u8> {
    der::item(der::SEQUENCE, &[&oid(id), parameters])
}

const NULL: &[u8] = &[5, 0];

/// The algorithm, with what is needed to decrypt it, and the encrypted data.
fn encrypt(data: &[u8], password: &str) -> (Vec<u8>, Vec<u8>) {
    const BLOCK: usize = 16;
    let (mut salt, mut start, mut key) = ([0; 16], [0; BLOCK], [0; 32]);
    random(&mut salt);
    random(&mut start);
    pbkdf2(
        Kind::Sha256,
        password.as_bytes(),
        &salt,
        ROUNDS as u64,
        &mut key,
    );
    let derivation = der::item(
        der::SEQUENCE,
        &[
            &der::item(der::OCTET_STRING, &[&salt]),
            &der::unsigned(&ROUNDS.to_be_bytes()),
            &identifier(HMAC_SHA256, NULL),
        ],
    );
    let encryption = identifier(AES256, &der::item(der::OCTET_STRING, &[&start]));
    let parts = [identifier(DERIVATION, &derivation), encryption].concat();
    let algorithm = identifier(WITH_PARTS, &der::item(der::SEQUENCE, &[&parts]));

    let mut whole = data.to_vec();
    let extra = BLOCK - whole.len() % BLOCK;
    whole.resize(whole.len() + extra, extra as u8);
    if let Some(cipher) = Secret::new(&key) {
        cipher.blocks(Mode::Cbc, &mut start, &mut whole, true);
    }
    (algorithm, whole)
}

pub fn close_key(key: &[u8], password: &str) -> Vec<u8> {
    let (algorithm, data) = encrypt(key, password);
    let data = der::item(der::OCTET_STRING, &[&data]);
    der::item(der::SEQUENCE, &[&algorithm, &data])
}

/// `id` ties a certificate to its key.
fn boxed(kind: &str, value: &[u8], name: Option<&str>, id: Option<u32>) -> Vec<u8> {
    let attribute = |kind: &str, value: Vec<u8>| {
        let values = der::item(der::SET, &[&value]);
        der::item(der::SEQUENCE, &[&oid(kind), &values])
    };
    let mut attributes = Vec::new();
    if let Some(id) = id {
        let id = der::item(der::OCTET_STRING, &[&id.to_le_bytes()]);
        attributes.push(attribute(LOCAL_ID, id));
    }
    if let Some(name) = name {
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let name = der::item(der::TWO_BYTE_STRING, &[&units]);
        attributes.push(attribute(FRIENDLY_NAME, name));
    }
    let value = der::item(der::CONTEXT_WRAPPER, &[value]);
    let attributes = match attributes.is_empty() {
        true => Vec::new(),
        false => {
            // In DER, those of a set go in order.
            attributes.sort();
            der::item(der::SET, &[&attributes.concat()])
        }
    };
    der::item(der::SEQUENCE, &[&oid(kind), &value, &attributes])
}

pub fn write(list: &[Written], password: &str) -> Vec<u8> {
    let (mut keys, mut certificates) = (Vec::new(), Vec::new());
    for (at, one) in list.iter().enumerate() {
        let id = one.key.is_some().then_some(at as u32 + 1);
        let name = one.friendly_name.as_deref();
        if let Some(key) = &one.key {
            let key = close_key(key, password);
            keys.extend(boxed(SHROUDED_KEY, &key, name, id));
        }
        let der = der::item(der::OCTET_STRING, &[&one.data.der()]);
        let der = der::item(der::CONTEXT_WRAPPER, &[&der]);
        let certificate = der::item(der::SEQUENCE, &[&oid(X509), &der]);
        certificates.extend(boxed(CERTIFICATE, &certificate, name, id));
    }
    let plain = |data: &[u8]| {
        let data = der::item(der::OCTET_STRING, &[data]);
        let data = der::item(der::CONTEXT_WRAPPER, &[&data]);
        der::item(der::SEQUENCE, &[&oid(DATA), &data])
    };
    let mut parts = Vec::new();
    if !keys.is_empty() {
        parts.extend(plain(&der::item(der::SEQUENCE, &[&keys])));
    }
    let (algorithm, data) = encrypt(&der::item(der::SEQUENCE, &[&certificates]), password);
    let data = der::item(der::CONTEXT, &[&data]);
    let inside = der::item(der::SEQUENCE, &[&oid(DATA), &algorithm, &data]);
    let secret = der::item(der::SEQUENCE, &[&der::unsigned(&[0]), &inside]);
    let secret = der::item(der::CONTEXT_WRAPPER, &[&secret]);
    parts.extend(der::item(der::SEQUENCE, &[&oid(ENCRYPTED_DATA), &secret]));

    let content = der::item(der::SEQUENCE, &[&parts]);
    let mut salt = [0; 16];
    random(&mut salt);
    let digest = check(Kind::Sha256, &big_endian(password), &salt, ROUNDS, &content);
    let digest = der::item(der::OCTET_STRING, &[&digest]);
    let digest = der::item(der::SEQUENCE, &[&identifier(SHA256, NULL), &digest]);
    let salt = der::item(der::OCTET_STRING, &[&salt]);
    let checked = der::item(
        der::SEQUENCE,
        &[&digest, &salt, &der::unsigned(&ROUNDS.to_be_bytes())],
    );
    der::item(
        der::SEQUENCE,
        &[&der::unsigned(&[3]), &plain(&content), &checked],
    )
}
