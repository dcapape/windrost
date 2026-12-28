//! AES: by separate blocks, chained or with authentication.

use super::{INVALID_PARAMETER, Result, TAG_MISMATCH, bytes};
use aes::cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use alloc::vec::Vec;
use comun::user::Lock;
use ghash::GHash;
use ghash::universal_hash::UniversalHash;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Cbc,
    Ecb,
    Gcm,
}

impl Mode {
    pub fn from_number(number: u8) -> Self {
        [Self::Cbc, Self::Ecb, Self::Gcm][number as usize]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cbc => "ChainingModeCBC",
            Self::Ecb => "ChainingModeECB",
            Self::Gcm => "ChainingModeGCM",
        }
    }
}

#[derive(Clone)]
enum Cipher {
    Short(Aes128),
    Middle(Aes192),
    Long(Aes256),
}

impl Cipher {
    fn new(key: &[u8]) -> Option<Self> {
        Some(match key.len() {
            16 => Self::Short(Aes128::new_from_slice(key).ok()?),
            24 => Self::Middle(Aes192::new_from_slice(key).ok()?),
            32 => Self::Long(Aes256::new_from_slice(key).ok()?),
            _ => return None,
        })
    }

    fn encrypt(&self, block: &mut [u8; 16]) {
        let block: &mut Block<Aes128> = block.into();
        match self {
            Self::Short(cipher) => cipher.encrypt_block(block),
            Self::Middle(cipher) => cipher.encrypt_block(block),
            Self::Long(cipher) => cipher.encrypt_block(block),
        }
    }

    fn decrypt(&self, block: &mut [u8; 16]) {
        let block: &mut Block<Aes128> = block.into();
        match self {
            Self::Short(cipher) => cipher.decrypt_block(block),
            Self::Middle(cipher) => cipher.decrypt_block(block),
            Self::Long(cipher) => cipher.decrypt_block(block),
        }
    }
}

/// A key, which several threads can use at once.
pub struct Secret {
    bytes: Vec<u8>,
    cipher: Cipher,
    start: Lock<[u8; 16]>,
    /// The messages that are encrypted in several calls, each with the place the program gave to
    /// keep its progress.
    pending: Lock<Vec<(u64, Message)>>,
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        Self {
            bytes: self.bytes.clone(),
            cipher: self.cipher.clone(),
            start: Lock::new(self.start()),
            pending: Lock::new(Vec::new()),
        }
    }
}

/// `BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO`.
#[repr(C)]
pub struct Authenticated {
    size: u32,
    version: u32,
    nonce: *const u8,
    nonce_size: u32,
    extra: *const u8,
    extra_size: u32,
    tag: *mut u8,
    tag_size: u32,
    context: *mut u8,
    context_size: u32,
    extra_done: u32,
    data_done: u64,
    flags: u32,
}

const CHAINED: u32 = 1;
const IN_PROGRESS: u32 = 2;

/// An authenticated message in progress.
struct Message {
    hash: GHash,
    /// The one the tag is encrypted with, which is the first.
    first: [u8; 16],
    counter: u32,
    extra: u64,
    data: u64,
}

impl Secret {
    pub fn new(key: &[u8]) -> Option<Self> {
        Some(Self {
            bytes: key.to_vec(),
            cipher: Cipher::new(key)?,
            start: Lock::new([0; 16]),
            pending: Lock::new(Vec::new()),
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn start(&self) -> [u8; 16] {
        *self.start.lock()
    }

    pub fn set_start(&self, value: &[u8]) -> Result {
        *self.start.lock() = value.try_into().map_err(|_| INVALID_PARAMETER)?;
        Ok(())
    }

    /// Whole blocks. Leaves in `start` what to continue with.
    pub fn blocks(&self, mode: Mode, start: &mut [u8; 16], data: &mut [u8], encrypts: bool) {
        for block in data.as_chunks_mut::<16>().0 {
            match (mode, encrypts) {
                (Mode::Cbc, true) => {
                    mix(block, start);
                    self.cipher.encrypt(block);
                    *start = *block;
                }
                (Mode::Cbc, false) => {
                    let next = *block;
                    self.cipher.decrypt(block);
                    mix(block, start);
                    *start = next;
                }
                (_, true) => self.cipher.encrypt(block),
                (_, false) => self.cipher.decrypt(block),
            }
        }
    }

    fn message(&self, nonce: &[u8]) -> Message {
        let mut key = [0; 16];
        self.cipher.encrypt(&mut key);
        let hash = GHash::new(&key.into());
        let mut first = [0; 16];
        if nonce.len() == 12 {
            first[..12].copy_from_slice(nonce);
            first[15] = 1;
        } else {
            let mut hash = hash.clone();
            hash.update_padded(nonce);
            hash.update_padded(&(nonce.len() as u128 * 8).to_be_bytes());
            first = hash.finalize().into();
        }
        let [.., a, b, c, d] = first;
        Message {
            hash,
            first,
            counter: u32::from_be_bytes([a, b, c, d]),
            extra: 0,
            data: 0,
        }
    }

    /// Encrypts or decrypts, and makes or checks the tag.
    pub unsafe fn authenticated(
        &self,
        info: &mut Authenticated,
        data: &mut [u8],
        encrypts: bool,
    ) -> Result {
        let is_chained = info.flags & CHAINED != 0;
        let place = info.context as u64;
        let mut message = None;
        if info.flags & IN_PROGRESS != 0 {
            let mut pending = self.pending.lock();
            let index = pending.iter().position(|(other, _)| *other == place);
            message = index.map(|index| pending.swap_remove(index).1);
        }
        let mut message = match message {
            Some(message) => message,
            None => {
                if info.nonce.is_null() || info.nonce_size == 0 {
                    return Err(INVALID_PARAMETER);
                }
                self.message(unsafe { bytes(info.nonce, info.nonce_size) })
            }
        };
        // All the chunks except the last have to be made of whole blocks.
        if is_chained && (place == 0 || !data.len().is_multiple_of(16)) {
            return Err(INVALID_PARAMETER);
        }
        let extra = unsafe { bytes(info.extra, info.extra_size) };
        message.hash.update_padded(extra);
        message.extra += extra.len() as u64;
        message.data += data.len() as u64;
        if !encrypts {
            message.hash.update_padded(data);
        }
        for part in data.chunks_mut(16) {
            message.counter = message.counter.wrapping_add(1);
            let mut stream = message.first;
            stream[12..].copy_from_slice(&message.counter.to_be_bytes());
            self.cipher.encrypt(&mut stream);
            mix(part, &stream);
        }
        if encrypts {
            message.hash.update_padded(data);
        }
        if is_chained {
            info.flags |= IN_PROGRESS;
            self.pending.lock().push((place, message));
            return Ok(());
        }
        info.flags &= !IN_PROGRESS;
        let sizes = ((message.extra as u128 * 8) << 64) | (message.data as u128 * 8);
        message.hash.update_padded(&sizes.to_be_bytes());
        let mut tag: [u8; 16] = message.hash.finalize().into();
        self.cipher.encrypt(&mut message.first);
        mix(&mut tag, &message.first);
        let size = info.tag_size as usize;
        if info.tag.is_null() || !(12..=16).contains(&size) {
            return Err(INVALID_PARAMETER);
        }
        if encrypts {
            unsafe { info.tag.copy_from_nonoverlapping(tag.as_ptr(), size) };
            return Ok(());
        }
        // All of them are looked at so that it takes the same time, wherever it fails.
        let given = unsafe { bytes(info.tag, info.tag_size) };
        let difference = given.iter().zip(&tag).fold(0, |all, (a, b)| all | a ^ b);
        if difference != 0 {
            Err(TAG_MISMATCH)
        } else {
            Ok(())
        }
    }
}

fn mix(target: &mut [u8], other: &[u8]) {
    for (a, b) in target.iter_mut().zip(other) {
        *a ^= b;
    }
}
