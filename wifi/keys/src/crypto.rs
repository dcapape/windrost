//! The arithmetic of the standard.

use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use alloc::vec::Vec;
use hmac::{Hmac, Mac as _};
use sha1::Sha1;
use sha2::Sha256;

pub fn sha1(key: &[u8], parts: &[&[u8]]) -> [u8; 20] {
    let mut mac = <Hmac<Sha1> as hmac::KeyInit>::new_from_slice(key).expect("any size will do");
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().into()
}

pub fn sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("any size will do");
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().into()
}

/// Whether they are the same, taking as long if they are not.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    let different = a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b));
    a.len() == b.len() && core::hint::black_box(different) == 0
}

/// The key of a WPA2 network, from its password and its name (PBKDF2). It is slow on purpose.
pub fn password_key(password: &[u8], name: &[u8]) -> [u8; 32] {
    const ROUNDS: u32 = 4096;
    let mut key = [0; 32];
    for (number, target) in (1u32..).zip(key.chunks_mut(20)) {
        let mut last = sha1(password, &[name, &number.to_be_bytes()]);
        let mut all = last;
        for _ in 1..ROUNDS {
            last = sha1(password, &[&last]);
            all.iter_mut()
                .zip(last)
                .for_each(|(all, last)| *all ^= last);
        }
        target.copy_from_slice(&all[..target.len()]);
    }
    key
}

/// The PRF of 12.7.1.2.
pub fn expand_sha1(key: &[u8], label: &str, data: &[u8], target: &mut [u8]) {
    for (number, target) in (0u8..).zip(target.chunks_mut(20)) {
        let block = sha1(key, &[label.as_bytes(), &[0], data, &[number]]);
        target.copy_from_slice(&block[..target.len()]);
    }
}

/// The KDF of 12.7.1.7.2, with SHA-256.
pub fn expand_sha256(key: &[u8], label: &str, data: &[u8], target: &mut [u8]) {
    let bits = (target.len() as u16 * 8).to_le_bytes();
    for (number, target) in (1u16..).zip(target.chunks_mut(32)) {
        let block = sha256(key, &[&number.to_le_bytes(), label.as_bytes(), data, &bits]);
        target.copy_from_slice(&block[..target.len()]);
    }
}

/// AES-128-CMAC (RFC 4493).
pub fn cmac(key: &[u8; 16], data: &[u8]) -> [u8; 16] {
    let cipher = Aes128::new(&Array::from(*key));
    let encrypt = |block: [u8; 16]| -> [u8; 16] {
        let mut block = Array::from(block);
        cipher.encrypt_block(&mut block);
        block.into()
    };
    let double = |block: [u8; 16]| {
        let number = u128::from_be_bytes(block);
        ((number << 1) ^ ((number >> 127) * 0x87)).to_be_bytes()
    };
    let xor =
        |a: [u8; 16], b: [u8; 16]| (u128::from_ne_bytes(a) ^ u128::from_ne_bytes(b)).to_ne_bytes();
    let whole = double(encrypt([0; 16]));
    let (start, last) = data.split_at(data.len().saturating_sub(1) / 16 * 16);
    let mut state = [0; 16];
    for block in start.as_chunks::<16>().0 {
        state = encrypt(xor(state, *block));
    }
    let mut end = [0; 16];
    end[..last.len()].copy_from_slice(last);
    let mask = if last.len() == 16 {
        whole
    } else {
        end[last.len()] = 0x80;
        double(whole)
    };
    encrypt(xor(state, xor(end, mask)))
}

const WRAPPED: u64 = 0xA6A6_A6A6_A6A6_A6A6;

/// Opens a key wrapped with another (RFC 3394), of 16 or 32 bytes. `None` if that is not the one.
pub fn unwrap(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let cipher = Cipher::new(key)?;
    let (start, rest) = data.split_first_chunk::<8>()?;
    let count = rest.len() / 8;
    if !rest.len().is_multiple_of(8) || count < 2 {
        return None;
    }
    let mut out = rest.to_vec();
    let mut check = u64::from_be_bytes(*start);
    for step in (1..=6 * count).rev() {
        let at = (step - 1) % count * 8;
        let mut block = [0; 16];
        block[..8].copy_from_slice(&(check ^ step as u64).to_be_bytes());
        block[8..].copy_from_slice(&out[at..at + 8]);
        let block = cipher.decrypt(block);
        check = u64::from_be_bytes(block[..8].try_into().ok()?);
        out[at..at + 8].copy_from_slice(&block[8..]);
    }
    (check == WRAPPED).then_some(out)
}

/// The opposite. `data` has at least 16 bytes, and is a multiple of eight.
pub fn wrap(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let cipher = Cipher::new(key)?;
    let count = data.len() / 8;
    if !data.len().is_multiple_of(8) || count < 2 {
        return None;
    }
    let mut out = data.to_vec();
    let mut check = WRAPPED;
    for step in 1..=6 * count {
        let at = (step - 1) % count * 8;
        let mut block = [0; 16];
        block[..8].copy_from_slice(&check.to_be_bytes());
        block[8..].copy_from_slice(&out[at..at + 8]);
        let block = cipher.encrypt(block);
        check = u64::from_be_bytes(block[..8].try_into().ok()?) ^ step as u64;
        out[at..at + 8].copy_from_slice(&block[8..]);
    }
    out.splice(..0, check.to_be_bytes());
    Some(out)
}

enum Cipher {
    Short(Aes128),
    Long(Aes256),
}

impl Cipher {
    fn new(key: &[u8]) -> Option<Self> {
        match key.len() {
            16 => Some(Self::Short(Aes128::new_from_slice(key).ok()?)),
            32 => Some(Self::Long(Aes256::new_from_slice(key).ok()?)),
            _ => None,
        }
    }

    fn encrypt(&self, block: [u8; 16]) -> [u8; 16] {
        let mut block = Array::from(block);
        match self {
            Self::Short(cipher) => cipher.encrypt_block(&mut block),
            Self::Long(cipher) => cipher.encrypt_block(&mut block),
        }
        block.into()
    }

    fn decrypt(&self, block: [u8; 16]) -> [u8; 16] {
        let mut block = Array::from(block);
        match self {
            Self::Short(cipher) => cipher.decrypt_block(&mut block),
            Self::Long(cipher) => cipher.decrypt_block(&mut block),
        }
        block.into()
    }
}
