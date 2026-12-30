//! The encryption of 7z: AES-256 in a chain, with a key that costs a lot to get from the password.

use crate::*;
use aes::Aes256;
use aes::cipher::{Block, BlockCipherDecrypt, KeyInit};
use core::cell::RefCell;
use sha2::{Digest, Sha256};

const BLOCK: usize = 16;
/// How much is decrypted at once.
const WINDOW: usize = 1 << 16;
/// 7-Zip accepts no more either: it would take minutes.
const MAX_POWER: u8 = 24;
/// The number of rounds that means that there are none.
const NO_ROUNDS: u8 = 0x3F;

type Key = [u8; 32];

/// The password, and the keys already obtained from it: almost always there is only one.
#[derive(Default)]
pub struct Keys {
    /// In UTF-16, which is how it is used.
    password: Option<Vec<u8>>,
    known: RefCell<Vec<(u8, Vec<u8>, Key)>>,
}

impl Keys {
    pub fn new(password: Option<&str>) -> Self {
        Self {
            password: password.map(|text| text.encode_utf16().flat_map(u16::to_le_bytes).collect()),
            known: RefCell::default(),
        }
    }

    fn key(&self, power: u8, salt: &[u8]) -> Result<Key> {
        let password = self.password.as_ref().ok_or(Error::NeedsPassword)?;
        let mut known = self.known.borrow_mut();
        let same = |one: &&(u8, Vec<u8>, Key)| one.0 == power && one.1 == salt;
        if let Some((_, _, key)) = known.iter().find(same) {
            return Ok(*key);
        }
        let key = derive(password, power, salt);
        known.push((power, salt.to_vec(), key));
        Ok(key)
    }

    /// For what measures `size` bytes without encryption.
    pub fn decoder(&self, properties: &[u8], size: usize) -> Result<Decoder> {
        let (&first, rest) = properties.split_first().ok_or(Error::Damaged)?;
        let power = first & 0x3F;
        let (salt, start) = match rest.split_first() {
            Some((&sizes, rest)) if first & 0xC0 != 0 => {
                let salt = (first >> 7) as usize + (sizes >> 4) as usize;
                let start = (first >> 6 & 1) as usize + (sizes & 0xF) as usize;
                let (salt, rest) = rest.split_at_checked(salt).ok_or(Error::Damaged)?;
                (salt, rest.get(..start).ok_or(Error::Damaged)?)
            }
            None if first & 0xC0 != 0 => return Err(Error::Damaged),
            _ => (&[][..], &[][..]),
        };
        if power > MAX_POWER && power != NO_ROUNDS {
            return Err(Error::Unsupported);
        }
        let mut previous = [0; BLOCK];
        previous[..start.len()].copy_from_slice(start);
        Ok(Decoder {
            cipher: Aes256::new(&self.key(power, salt)?.into()),
            previous,
            plain: Vec::new(),
            at: 0,
            left: size,
        })
    }
}

fn derive(password: &[u8], power: u8, salt: &[u8]) -> Key {
    if power == NO_ROUNDS {
        let mut key = [0; 32];
        let bytes = salt.iter().chain(password);
        key.iter_mut().zip(bytes).for_each(|(to, &from)| *to = from);
        return key;
    }
    // Several rounds at a time: one by one, half of the time goes in handing them over.
    const TOGETHER: u64 = 64;
    let rounds = 1u64 << power;
    let round = salt.len() + password.len() + 8;
    let mut text = Vec::new();
    for _ in 0..rounds.min(TOGETHER) {
        text.extend_from_slice(salt);
        text.extend_from_slice(password);
        text.extend([0; 8]);
    }
    let mut hash = Sha256::new();
    let mut next = 0u64;
    while next < rounds {
        for one in text.chunks_exact_mut(round) {
            one[round - 8..].copy_from_slice(&next.to_le_bytes());
            next += 1;
        }
        hash.update(&text);
    }
    hash.finalize().into()
}

pub struct Decoder {
    cipher: Aes256,
    /// The previous encrypted block, which is mixed with the next one.
    previous: [u8; BLOCK],
    plain: Vec<u8>,
    at: usize,
    /// What is missing, without what fills the last block.
    left: usize,
}

impl Decoder {
    pub fn left(&self) -> usize {
        self.left
    }

    pub fn is_ready(&self) -> bool {
        self.at < self.plain.len()
    }

    /// Gives what is already decrypted.
    pub fn take(&mut self, target: &mut [u8]) -> usize {
        let ready = &self.plain[self.at..];
        let size = ready.len().min(target.len()).min(self.left);
        target[..size].copy_from_slice(&ready[..size]);
        self.at += size;
        self.left -= size;
        size
    }

    /// Decrypts the whole blocks there are, and answers how much it has used. Only when there is
    /// nothing left to give.
    pub fn put(&mut self, data: &[u8]) -> usize {
        let size = data.len().min(WINDOW) / BLOCK * BLOCK;
        let data = &data[..size];
        self.at = 0;
        self.plain.clear();
        self.plain.extend_from_slice(data);
        let (blocks, _) = self.plain.as_chunks_mut::<BLOCK>();
        let (encrypted, _) = data.as_chunks::<BLOCK>();
        for (block, encrypted) in blocks.iter_mut().zip(encrypted) {
            let whole: &mut Block<Aes256> = block.into();
            self.cipher.decrypt_block(whole);
            for (byte, mask) in block.iter_mut().zip(self.previous) {
                *byte ^= mask;
            }
            self.previous = *encrypted;
        }
        size
    }
}
