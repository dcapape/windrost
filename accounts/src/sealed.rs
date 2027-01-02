//! What NTLM needs of each password, as it is kept in the disk. Like Windows, it is encrypted with a
//! key of this computer, which is next to it: that hides it from whoever only gets this file, not
//! from whoever takes the whole disk.
//!
//! Each one is tied to what is kept of the password in `model.rs`. If the password changes and this
//! cannot be written, the one of before is no longer good for anything.

use crate::model::Secret;
use crate::ntlm::Hash;
use crate::{Answer, Parts, Reader, error};
use aes::Aes256;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use hmac::{Hmac, Mac};
use sha2::Sha256;

pub type SystemKey = [u8; 32];

#[derive(Clone, Debug, PartialEq)]
struct Sealed {
    block: [u8; 16],
    tag: [u8; 32],
}

/// By the number of each user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hashes(BTreeMap<u32, Sealed>);

fn mac(key: &SystemKey, parts: &[&[u8]]) -> Hmac<Sha256> {
    let new = <Hmac<Sha256> as KeyInit>::new_from_slice(key);
    // Any length is good for a key.
    let mut mac = new.unwrap_or_else(|_| unreachable!());
    parts.iter().for_each(|part| mac.update(part));
    mac
}

/// The salt is different for each password, so each key only encrypts one block.
fn cipher(key: &SystemKey, id: u32, secret: &Secret) -> Aes256 {
    let own = mac(key, &[b"encrypt", &id.to_le_bytes(), &secret.salt]);
    Aes256::new(&own.finalize().into_bytes())
}

/// Says whose it is, and of which password.
fn tag(key: &SystemKey, id: u32, secret: &Secret, block: &[u8; 16]) -> Hmac<Sha256> {
    let id = id.to_le_bytes();
    mac(key, &[b"check", &id, &secret.salt, &secret.hash, block])
}

impl Hashes {
    pub fn get(&self, key: &SystemKey, id: u32, secret: &Secret) -> Option<Hash> {
        let one = self.0.get(&id)?;
        let tag = tag(key, id, secret, &one.block);
        tag.verify_slice(&one.tag).ok()?;
        let mut block = one.block.into();
        cipher(key, id, secret).decrypt_block(&mut block);
        Some(Hash(block.into()))
    }

    pub fn set(&mut self, key: &SystemKey, id: u32, secret: &Secret, hash: &Hash) {
        let mut block = hash.0.into();
        cipher(key, id, secret).encrypt_block(&mut block);
        let block = block.into();
        let tag = tag(key, id, secret, &block).finalize().into_bytes().into();
        self.0.insert(id, Sealed { block, tag });
    }

    pub fn has(&self, id: u32) -> bool {
        self.0.contains_key(&id)
    }

    pub fn remove(&mut self, id: u32) {
        self.0.remove(&id);
    }

    pub fn write(&self) -> Vec<u8> {
        let parts = Parts::default().number(self.0.len() as u64);
        let all = self.0.iter();
        all.fold(parts, |parts, (id, one)| {
            parts.number(*id).put(&one.block).put(&one.tag)
        })
        .0
    }

    pub fn read(data: &[u8]) -> Answer<Self> {
        const INVALID: u32 = error::INVALID_DATA;
        let mut reader = Reader(data);
        let mut all = BTreeMap::new();
        for _ in 0..reader.number()? {
            let id = reader.small()?;
            let block = reader.take()?.try_into().map_err(|_| INVALID)?;
            let tag = reader.take()?.try_into().map_err(|_| INVALID)?;
            all.insert(id, Sealed { block, tag });
        }
        match reader.0 {
            [] => Ok(Self(all)),
            _ => Err(INVALID),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: SystemKey = [7; 32];

    fn secret(salt: u8) -> Secret {
        Secret {
            salt: [salt; 16],
            hash: [salt ^ 0x55; 32],
        }
    }

    #[test]
    fn comes_back_from_the_disk() {
        let (mut all, hash) = (Hashes::default(), Hash::new("Password"));
        all.set(&KEY, 1001, &secret(1), &hash);
        all.set(&KEY, 1002, &secret(2), &hash);
        let data = all.write();
        // Neither as it is, nor the same for two with the same password.
        assert!(!data.windows(16).any(|part| part == hash.0));
        assert_ne!(all.0[&1001].block, all.0[&1002].block);
        let all = Hashes::read(&data).unwrap();
        for (id, salt) in [(1001, 1), (1002, 2)] {
            assert!(all.get(&KEY, id, &secret(salt)) == Some(hash.clone()));
        }
        for size in 0..data.len() {
            assert!(Hashes::read(&data[..size]).is_err());
        }
    }

    #[test]
    fn only_for_its_password_its_user_and_its_computer() {
        let mut all = Hashes::default();
        all.set(&KEY, 1001, &secret(1), &Hash::new("Password"));
        assert!(all.get(&KEY, 1001, &secret(2)).is_none());
        assert!(all.get(&[8; 32], 1001, &secret(1)).is_none());
        let moved = all.0[&1001].clone();
        all.0.insert(1002, moved);
        assert!(all.get(&KEY, 1002, &secret(1)).is_none());
        all.0.get_mut(&1001).unwrap().block[0] ^= 1;
        assert!(all.get(&KEY, 1001, &secret(1)).is_none());
        all.remove(1001);
        assert!(!all.has(1001));
    }
}
