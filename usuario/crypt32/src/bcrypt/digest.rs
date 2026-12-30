//! Hashes, with and without a key.

use super::{INVALID_PARAMETER, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;
use sha2::digest::DynDigest;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

/// Does the same with the type of each hash.
macro_rules! with_hash {
    ($kind:expr, $hash:ident => $action:expr) => {
        match $kind {
            $crate::bcrypt::digest::Kind::Md5 => {
                type $hash = md5::Md5;
                $action
            }
            $crate::bcrypt::digest::Kind::Sha1 => {
                type $hash = sha1::Sha1;
                $action
            }
            $crate::bcrypt::digest::Kind::Sha256 => {
                type $hash = sha2::Sha256;
                $action
            }
            $crate::bcrypt::digest::Kind::Sha384 => {
                type $hash = sha2::Sha384;
                $action
            }
            $crate::bcrypt::digest::Kind::Sha512 => {
                type $hash = sha2::Sha512;
                $action
            }
        }
    };
}
pub(super) use with_hash;

impl Kind {
    pub const ALL: [(&str, Self); 5] = [
        ("MD5", Self::Md5),
        ("SHA1", Self::Sha1),
        ("SHA256", Self::Sha256),
        ("SHA384", Self::Sha384),
        ("SHA512", Self::Sha512),
    ];

    pub fn named(name: &[u16]) -> Option<Self> {
        let known = Self::ALL
            .iter()
            .find(|(known, _)| crate::ansi_wide::same(name, known));
        known.map(|(_, kind)| *kind)
    }

    pub fn size(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    pub fn block(self) -> usize {
        match self {
            Self::Sha384 | Self::Sha512 => 128,
            _ => 64,
        }
    }

    fn start(self) -> Box<dyn DynDigest> {
        with_hash!(self, Hash => Box::new(<Hash as sha2::Digest>::new()))
    }
}

/// The hash of some consecutive pieces.
pub fn plain(kind: Kind, parts: &[&[u8]]) -> Vec<u8> {
    let mut state = kind.start();
    parts.iter().for_each(|part| state.update(part));
    state.finalize().into_vec()
}

/// What is behind a `BCRYPT_HASH_HANDLE`.
#[derive(Clone)]
pub struct Hash {
    pub kind: Kind,
    /// The key, already the size of a block, if it has one.
    secret: Option<Vec<u8>>,
    state: Box<dyn DynDigest>,
    is_reusable: bool,
    is_finished: bool,
}

impl Hash {
    pub fn new(kind: Kind, secret: Option<&[u8]>, is_reusable: bool) -> Self {
        let secret = secret.map(|secret| {
            let mut block = secret.to_vec();
            if block.len() > kind.block() {
                let mut hash = kind.start();
                hash.update(secret);
                block = hash.finalize().into_vec();
            }
            block.resize(kind.block(), 0);
            block
        });
        let mut hash = Self {
            kind,
            secret,
            state: kind.start(),
            is_reusable,
            is_finished: false,
        };
        hash.begin();
        hash
    }

    /// The key goes before the data, altered, and again before the result.
    fn begin(&mut self) {
        const INNER: u8 = 0x36;
        if let Some(secret) = &self.secret {
            let block: Vec<u8> = secret.iter().map(|c| c ^ INNER).collect();
            self.state.update(&block);
        }
    }

    pub fn update(&mut self, data: &[u8]) -> Result {
        if self.is_finished {
            return Err(INVALID_PARAMETER);
        }
        self.state.update(data);
        Ok(())
    }

    pub fn finish(&mut self) -> Result<Vec<u8>> {
        const OUTER: u8 = 0x5C;
        if self.is_finished {
            return Err(INVALID_PARAMETER);
        }
        let mut result = self.state.finalize_reset();
        if let Some(secret) = &self.secret {
            let block: Vec<u8> = secret.iter().map(|c| c ^ OUTER).collect();
            self.state.update(&block);
            self.state.update(&result);
            result = self.state.finalize_reset();
        }
        self.is_finished = !self.is_reusable;
        self.begin();
        Ok(result.into_vec())
    }
}

/// A keyed hash in one go.
pub fn keyed(kind: Kind, secret: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut hash = Hash::new(kind, Some(secret), false);
    for part in parts {
        hash.state.update(part);
    }
    hash.finish().unwrap_or_default()
}
