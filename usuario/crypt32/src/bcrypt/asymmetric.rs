//! RSA and the P-256, P-384 and P-521 curves.

use super::digest::{Kind, with_hash};
use super::{
    BAD_DATA, INVALID_PARAMETER, INVALID_SIGNATURE, NOT_SUPPORTED, Result, bytes, numbers, wide,
};
use crate::ansi_wide::same;
use alloc::vec::Vec;
use core::convert::Infallible;
use p256::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
use p256::elliptic_curve::point::AffineCoordinates;
use rsa::rand_core::{TryCryptoRng, TryRng};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BoxedUint, Oaep, Pkcs1v15Encrypt, Pkcs1v15Sign, PrivateKey, Pss, PublicKey};

/// The system's random numbers.
struct Random;

impl TryRng for Random {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> core::result::Result<u32, Infallible> {
        let mut value = [0; 4];
        super::random(&mut value);
        Ok(u32::from_ne_bytes(value))
    }

    fn try_next_u64(&mut self) -> core::result::Result<u64, Infallible> {
        let mut value = [0; 8];
        super::random(&mut value);
        Ok(u64::from_ne_bytes(value))
    }

    fn try_fill_bytes(&mut self, target: &mut [u8]) -> core::result::Result<(), Infallible> {
        super::random(target);
        Ok(())
    }
}

impl TryCryptoRng for Random {}

#[derive(Clone)]
enum Keys {
    Rsa {
        public: PublicKey,
        private: Option<PrivateKey>,
        can_encrypt: bool,
    },
    P256 {
        public: p256::ecdsa::VerifyingKey,
        private: Option<p256::ecdsa::SigningKey>,
    },
    P384 {
        public: p384::ecdsa::VerifyingKey,
        private: Option<p384::ecdsa::SigningKey>,
    },
    P521 {
        public: p521::ecdsa::VerifyingKey,
        private: Option<p521::ecdsa::SigningKey>,
    },
}

#[derive(Clone)]
pub struct Pair(
    Keys,
    /// It is for agreeing on keys, not for signing.
    bool,
);

/// How what is signed or encrypted with RSA is padded.
pub enum Padding {
    None,
    /// `BCRYPT_PKCS1_PADDING_INFO`, with the hash if it says so.
    Pkcs1(Option<Kind>),
    Oaep(Kind, Vec<u8>),
    Pss(Kind, usize),
}

impl Padding {
    pub unsafe fn read(info: *const u8, flags: u32) -> Result<Self> {
        const PKCS1: u32 = 2;
        const OAEP: u32 = 4;
        const PSS: u32 = 8;
        #[repr(C)]
        struct Info {
            hash: *const u16,
            /// The OAEP label. In PSS, the size of the salt, in the first bytes.
            label: *const u8,
            label_size: u32,
        }
        if flags & (PKCS1 | OAEP | PSS) == 0 {
            return Ok(Self::None);
        }
        if info.is_null() {
            // Nothing else is needed to encrypt this way.
            return if flags & PKCS1 != 0 {
                Ok(Self::Pkcs1(None))
            } else {
                Err(INVALID_PARAMETER)
            };
        }
        // The other two are shorter: each field is read only if it is there.
        let info = info.cast::<Info>();
        let name = unsafe { wide((*info).hash) };
        let hash = Kind::named(name);
        if flags & PKCS1 != 0 {
            return match hash {
                None if !name.is_empty() => Err(NOT_SUPPORTED),
                hash => Ok(Self::Pkcs1(hash)),
            };
        }
        let hash = hash.ok_or(NOT_SUPPORTED)?;
        unsafe {
            if flags & PSS != 0 {
                let salt = (&raw const (*info).label).cast::<u32>().read();
                return Ok(Self::Pss(hash, salt as usize));
            }
            let label = bytes((*info).label, (*info).label_size);
            Ok(Self::Oaep(hash, label.to_vec()))
        }
    }
}

/// What goes before a hash in a signature: its identifier, in DER.
fn signed(kind: Option<Kind>) -> Pkcs1v15Sign {
    let Some(kind) = kind else {
        return Pkcs1v15Sign::new_unprefixed();
    };
    let id: &[u8] = match kind {
        Kind::Md5 => &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 2, 5],
        Kind::Sha1 => &[0x2B, 0x0E, 3, 2, 0x1A],
        Kind::Sha256 => &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1],
        Kind::Sha384 => &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 2],
        Kind::Sha512 => &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 3],
    };
    let (id_size, size) = (id.len() as u8, kind.size() as u8);
    let mut prefix = alloc::vec![0x30, id_size + size + 8, 0x30, id_size + 4, 6, id_size];
    prefix.extend(id);
    prefix.extend([5, 0, 4, size]);
    Pkcs1v15Sign {
        hash_len: Some(kind.size()),
        prefix: prefix.into_boxed_slice(),
    }
}

/// A number with the requested bytes, the highest first.
fn padded(value: &BoxedUint, size: usize) -> Vec<u8> {
    let short = value.to_be_bytes_trimmed_vartime();
    let mut whole = alloc::vec![0; size.saturating_sub(short.len())];
    whole.extend(&short);
    whole
}

/// The data of a block, one after another.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (field, rest) = self.0.split_at_checked(size).ok_or(INVALID_PARAMETER)?;
        self.0 = rest;
        Ok(field)
    }

    fn number(&mut self) -> Result<u32> {
        let field = self.take(4)?.try_into().map_err(|_| INVALID_PARAMETER)?;
        Ok(u32::from_le_bytes(field))
    }

    fn big(&mut self, size: u32) -> Result<BoxedUint> {
        Ok(BoxedUint::from_be_slice_vartime(self.take(size as usize)?))
    }
}

const RSA_PUBLIC: u32 = u32::from_le_bytes(*b"RSA1");
const RSA_PRIVATE: u32 = u32::from_le_bytes(*b"RSA2");
const RSA_FULL: u32 = u32::from_le_bytes(*b"RSA3");
const P256_PUBLIC: u32 = u32::from_le_bytes(*b"ECS1");
const P384_PUBLIC: u32 = u32::from_le_bytes(*b"ECS3");
const P521_PUBLIC: u32 = u32::from_le_bytes(*b"ECS5");
/// Those for agreeing on keys say "ECK" instead of "ECS".
const EXCHANGE: u32 = P256_PUBLIC - u32::from_le_bytes(*b"ECK1");

impl Pair {
    pub fn import_rsa(kind: &[u16], blob: &[u8], can_encrypt: bool) -> Result<Self> {
        let is_public = same(kind, "RSAPUBLICBLOB") || same(kind, "PUBLICBLOB");
        let is_private = same(kind, "RSAPRIVATEBLOB") || same(kind, "RSAFULLPRIVATEBLOB");
        if !is_public && !is_private {
            return Err(NOT_SUPPORTED);
        }
        let mut fields = Fields(blob);
        let magic = fields.number()?;
        let _bits = fields.number()?;
        let sizes = [(); 4].map(|()| fields.number());
        let [exponent, modulus, first, second] = sizes;
        let is_known = if is_public {
            magic == RSA_PUBLIC
        } else {
            magic == RSA_PRIVATE || magic == RSA_FULL
        };
        if !is_known {
            return Err(INVALID_PARAMETER);
        }
        let (exponent, modulus) = (fields.big(exponent?)?, fields.big(modulus?)?);
        let public = PublicKey::new_with_size_limits(modulus, exponent, 512..=16384)
            .map_err(|_| INVALID_PARAMETER)?;
        let private = if is_private {
            let (p, q) = (fields.big(first?)?, fields.big(second?)?);
            let (n, e) = (public.n().as_ref().clone(), public.e().clone());
            Some(PrivateKey::from_p_q(p, q, e).map_err(|_| INVALID_PARAMETER)?)
                .filter(|key| *key.n().as_ref() == n)
        } else {
            None
        };
        if is_private && private.is_none() {
            return Err(INVALID_PARAMETER);
        }
        Ok(Self(
            Keys::Rsa {
                public,
                private,
                can_encrypt,
            },
            false,
        ))
    }

    /// `expected` is the bytes of each coordinate, or zero if any will do.
    pub fn import_curve(kind: &[u16], blob: &[u8], expected: u32, exchanges: bool) -> Result<Self> {
        let is_private = same(kind, "ECCPRIVATEBLOB");
        if !is_private && !same(kind, "ECCPUBLICBLOB") {
            return Err(NOT_SUPPORTED);
        }
        let mut fields = Fields(blob);
        // Full keys carry the next number.
        let magic = fields
            .number()?
            .wrapping_add(if exchanges { EXCHANGE } else { 0 });
        let curve = magic.wrapping_sub((is_private as u32) << 24);
        let size = fields.number()?;
        if expected != 0 && size != expected {
            return Err(INVALID_PARAMETER);
        }
        let point = [&[4], fields.take(size as usize * 2)?].concat();
        let secret = if is_private {
            fields.take(size as usize)?
        } else {
            &[]
        };
        macro_rules! read {
            ($curve:ident, $variant:ident) => {{
                use $curve::ecdsa::{SigningKey, VerifyingKey};
                let public = VerifyingKey::from_sec1_bytes(&point);
                let public = public.map_err(|_| INVALID_PARAMETER)?;
                let mut private = None;
                if is_private {
                    let key = SigningKey::from_slice(secret).map_err(|_| INVALID_PARAMETER)?;
                    if *key.verifying_key() != public {
                        return Err(INVALID_PARAMETER);
                    }
                    private = Some(key);
                }
                Ok(Self(Keys::$variant { public, private }, exchanges))
            }};
        }
        match (curve, size) {
            (P256_PUBLIC, 32) => read!(p256, P256),
            (P384_PUBLIC, 48) => read!(p384, P384),
            (P521_PUBLIC, 66) => read!(p521, P521),
            _ => Err(INVALID_PARAMETER),
        }
    }

    /// From 512 to 16384 bits, in steps of 64. Long ones take time.
    pub fn new_rsa(bits: u32, can_encrypt: bool) -> Result<Self> {
        if !(512..=16384).contains(&bits) || !bits.is_multiple_of(64) {
            return Err(INVALID_PARAMETER);
        }
        let key = PrivateKey::new(&mut Random, bits as usize).map_err(|_| INVALID_PARAMETER)?;
        let keys = Keys::Rsa {
            public: key.to_public_key(),
            private: Some(key),
            can_encrypt,
        };
        Ok(Self(keys, false))
    }

    /// `size` is the bytes of each coordinate, or zero if the bits say it.
    pub fn new_curve(size: u32, bits: u32, exchanges: bool) -> Result<Self> {
        let expected = if size == 0 {
            bits
        } else {
            super::curve_bits(size)
        };
        if bits != 0 && bits != expected {
            return Err(INVALID_PARAMETER);
        }
        macro_rules! make {
            ($curve:ident, $variant:ident, $size:literal, $first:literal) => {{
                // Almost any number is valid: if not, another is tried.
                let key = loop {
                    let mut secret = [0; $size];
                    super::random(&mut secret);
                    secret[0] &= $first;
                    if let Ok(key) = $curve::ecdsa::SigningKey::from_slice(&secret) {
                        break key;
                    }
                };
                Keys::$variant {
                    public: *key.verifying_key(),
                    private: Some(key),
                }
            }};
        }
        let keys = match expected {
            256 => make!(p256, P256, 32, 0xFF),
            384 => make!(p384, P384, 48, 0xFF),
            // Only one bit of the first byte is of the number.
            521 => make!(p521, P521, 66, 1),
            _ => return Err(NOT_SUPPORTED),
        };
        Ok(Self(keys, exchanges))
    }

    /// A curve key from its private number, of `size` bytes.
    pub fn from_secret(secret: &[u8], size: usize, exchanges: bool) -> Result<Self> {
        let first = secret.iter().position(|&byte| byte != 0);
        let secret = &secret[first.unwrap_or(secret.len())..];
        let mut whole = alloc::vec![0; size.checked_sub(secret.len()).ok_or(BAD_DATA)?];
        whole.extend(secret);
        macro_rules! read {
            ($curve:ident, $variant:ident) => {{
                let key = $curve::ecdsa::SigningKey::from_slice(&whole).map_err(|_| BAD_DATA)?;
                Keys::$variant {
                    public: *key.verifying_key(),
                    private: Some(key),
                }
            }};
        }
        let keys = match size {
            32 => read!(p256, P256),
            48 => read!(p384, P384),
            66 => read!(p521, P521),
            _ => return Err(NOT_SUPPORTED),
        };
        Ok(Self(keys, exchanges))
    }

    /// Whether both have the same public part, whatever they are for.
    pub fn is_of(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Keys::Rsa { public: one, .. }, Keys::Rsa { public: other, .. }) => one == other,
            (Keys::P256 { public: one, .. }, Keys::P256 { public: other, .. }) => one == other,
            (Keys::P384 { public: one, .. }, Keys::P384 { public: other, .. }) => one == other,
            (Keys::P521 { public: one, .. }, Keys::P521 { public: other, .. }) => one == other,
            _ => false,
        }
    }

    /// Without its private part.
    pub fn public(&self) -> Self {
        let mut own = self.clone();
        match &mut own.0 {
            Keys::Rsa { private, .. } => *private = None,
            Keys::P256 { private, .. } => *private = None,
            Keys::P384 { private, .. } => *private = None,
            Keys::P521 { private, .. } => *private = None,
        }
        own
    }

    /// It is of a curve and for agreeing on keys, not for signing.
    pub fn exchanges(&self) -> bool {
        self.1
    }

    pub fn has_private(&self) -> bool {
        match &self.0 {
            Keys::Rsa { private, .. } => private.is_some(),
            Keys::P256 { private, .. } => private.is_some(),
            Keys::P384 { private, .. } => private.is_some(),
            Keys::P521 { private, .. } => private.is_some(),
        }
    }

    /// What a private key and the other party's public one agree on: the coordinate of the point.
    pub fn agree(&self, other: &Self) -> Result<Vec<u8>> {
        match self.1 && other.1 {
            true => self.shared(other),
            false => Err(NOT_SUPPORTED),
        }
    }

    /// The same, also with keys that say they are for signing: a certificate may be for both.
    pub fn shared(&self, other: &Self) -> Result<Vec<u8>> {
        macro_rules! multiply {
            ($curve:ident, $private:expr, $public:expr) => {{
                let key = $private.as_ref().ok_or(INVALID_PARAMETER)?;
                let point = $curve::ProjectivePoint::from(*$public.as_affine());
                let shared = point * **key.as_nonzero_scalar();
                shared.to_affine().x().to_vec()
            }};
        }
        match (&self.0, &other.0) {
            (Keys::P256 { private, .. }, Keys::P256 { public, .. }) => {
                Ok(multiply!(p256, private, public))
            }
            (Keys::P384 { private, .. }, Keys::P384 { public, .. }) => {
                Ok(multiply!(p384, private, public))
            }
            (Keys::P521 { private, .. }, Keys::P521 { public, .. }) => {
                Ok(multiply!(p521, private, public))
            }
            _ => Err(INVALID_PARAMETER),
        }
    }

    pub fn export(&self, kind: &[u16]) -> Result<Vec<u8>> {
        let curve = |magic: u32, point: &[u8], secret: Option<Vec<u8>>| {
            let is_private = same(kind, "ECCPRIVATEBLOB");
            if !is_private && !same(kind, "ECCPUBLICBLOB") {
                return Err(NOT_SUPPORTED);
            }
            let secret = if is_private {
                secret.ok_or(NOT_SUPPORTED)?
            } else {
                Vec::new()
            };
            let magic = magic + ((is_private as u32) << 24) - if self.1 { EXCHANGE } else { 0 };
            let head = numbers(&[magic, point.len() as u32 / 2]);
            // The point has a four in front: it is uncompressed.
            Ok([&head, &point[1..], &secret].concat())
        };
        match &self.0 {
            Keys::Rsa {
                public, private, ..
            } => {
                let size = public.size();
                let exponent = public.e().to_be_bytes_trimmed_vartime();
                let is_full = same(kind, "RSAFULLPRIVATEBLOB");
                let is_private = is_full || same(kind, "RSAPRIVATEBLOB");
                if !is_private && !same(kind, "RSAPUBLICBLOB") {
                    return Err(NOT_SUPPORTED);
                }
                let magic = match (is_private, is_full) {
                    (false, _) => RSA_PUBLIC,
                    (true, false) => RSA_PRIVATE,
                    (true, true) => RSA_FULL,
                };
                let half = size.div_ceil(2);
                let prime = if is_private { half as u32 } else { 0 };
                let bits = public.n().bit_width();
                let sizes = [
                    magic,
                    bits,
                    exponent.len() as u32,
                    size as u32,
                    prime,
                    prime,
                ];
                let mut blob = numbers(&sizes);
                blob.extend(&exponent);
                blob.extend(padded(public.n().as_ref(), size));
                if is_private {
                    let key = private.as_ref().ok_or(NOT_SUPPORTED)?;
                    for prime in key.primes() {
                        blob.extend(padded(prime, half));
                    }
                    if is_full {
                        let (Some(dp), Some(dq)) = (key.dp(), key.dq()) else {
                            return Err(NOT_SUPPORTED);
                        };
                        let inverse = key.crt_coefficient().ok_or(NOT_SUPPORTED)?;
                        for part in [dp, dq, &inverse] {
                            blob.extend(padded(part, half));
                        }
                        blob.extend(padded(key.d(), size));
                    }
                }
                Ok(blob)
            }
            Keys::P256 { public, private } => curve(
                P256_PUBLIC,
                &public.to_sec1_bytes(),
                private.as_ref().map(|key| key.to_bytes().to_vec()),
            ),
            Keys::P384 { public, private } => curve(
                P384_PUBLIC,
                &public.to_sec1_bytes(),
                private.as_ref().map(|key| key.to_bytes().to_vec()),
            ),
            Keys::P521 { public, private } => curve(
                P521_PUBLIC,
                &public.to_sec1_bytes(),
                private.as_ref().map(|key| key.to_bytes().to_vec()),
            ),
        }
    }

    pub fn property(&self, name: &[u16]) -> Option<Vec<u8>> {
        let (algorithm, bits) = match &self.0 {
            Keys::Rsa { public, .. } => ("RSA", public.n().bit_width()),
            Keys::P256 { .. } if self.1 => ("ECDH_P256", 256),
            Keys::P384 { .. } if self.1 => ("ECDH_P384", 384),
            Keys::P521 { .. } if self.1 => ("ECDH_P521", 521),
            Keys::P256 { .. } => ("ECDSA_P256", 256),
            Keys::P384 { .. } => ("ECDSA_P384", 384),
            Keys::P521 { .. } => ("ECDSA_P521", 521),
        };
        Some(match () {
            _ if same(name, "AlgorithmName") => super::text(algorithm),
            _ if same(name, "KeyLength") || same(name, "KeyStrength") => numbers(&[bits]),
            _ if same(name, "SignatureLength") => numbers(&[self.empty().len() as u32]),
            _ if same(name, "BlockLength") => numbers(&[bits.div_ceil(8)]),
            _ => return None,
        })
    }

    /// A blank result, to know how much it is going to take up.
    pub fn empty(&self) -> Vec<u8> {
        let size = match &self.0 {
            Keys::Rsa { public, .. } => public.size(),
            Keys::P256 { .. } => 64,
            Keys::P384 { .. } => 96,
            Keys::P521 { .. } => 132,
        };
        alloc::vec![0; size]
    }

    /// The bytes of each number of a signature, if it is a curve one.
    pub fn curve_size(&self) -> Option<usize> {
        match &self.0 {
            Keys::Rsa { .. } => None,
            Keys::P256 { .. } => Some(32),
            Keys::P384 { .. } => Some(48),
            Keys::P521 { .. } => Some(66),
        }
    }

    pub fn verify(&self, hash: &[u8], signature: &[u8], padding: &Padding) -> Result {
        let is_right = match (&self.0, padding) {
            (Keys::Rsa { public, .. }, Padding::Pkcs1(kind)) => {
                public.verify(signed(*kind), hash, signature).is_ok()
            }
            (Keys::Rsa { public, .. }, Padding::Pss(kind, salt)) => {
                with_hash!(*kind, Hash => {
                    public.verify(Pss::<Hash>::new_with_salt(*salt), hash, signature).is_ok()
                })
            }
            (Keys::Rsa { .. }, _) => return Err(NOT_SUPPORTED),
            (Keys::P256 { public, .. }, _) => p256::ecdsa::Signature::from_slice(signature)
                .is_ok_and(|signature| public.verify_prehash(hash, &signature).is_ok()),
            (Keys::P384 { public, .. }, _) => p384::ecdsa::Signature::from_slice(signature)
                .is_ok_and(|signature| public.verify_prehash(hash, &signature).is_ok()),
            (Keys::P521 { public, .. }, _) => p521::ecdsa::Signature::from_slice(signature)
                .is_ok_and(|signature| public.verify_prehash(hash, &signature).is_ok()),
        };
        if is_right {
            Ok(())
        } else {
            Err(INVALID_SIGNATURE)
        }
    }

    pub fn sign(&self, hash: &[u8], padding: &Padding) -> Result<Vec<u8>> {
        // With only the public key it is not possible.
        const NO_KEY: comun::nt::Status = INVALID_PARAMETER;
        match (&self.0, padding) {
            (Keys::Rsa { private, .. }, Padding::Pkcs1(kind)) => {
                let key = private.as_ref().ok_or(NO_KEY)?;
                key.sign_with_rng(&mut Random, signed(*kind), hash).ok()
            }
            (Keys::Rsa { private, .. }, Padding::Pss(kind, salt)) => {
                let key = private.as_ref().ok_or(NO_KEY)?;
                with_hash!(*kind, Hash => {
                    key.sign_with_rng(&mut Random, Pss::<Hash>::new_with_salt(*salt), hash).ok()
                })
            }
            (Keys::Rsa { .. }, _) => return Err(NOT_SUPPORTED),
            (Keys::P256 { private, .. }, _) => {
                let key = private.as_ref().ok_or(NO_KEY)?;
                let signature: Option<p256::ecdsa::Signature> = key.sign_prehash(hash).ok();
                signature.map(|signature| signature.to_bytes().to_vec())
            }
            (Keys::P384 { private, .. }, _) => {
                let key = private.as_ref().ok_or(NO_KEY)?;
                let signature: Option<p384::ecdsa::Signature> = key.sign_prehash(hash).ok();
                signature.map(|signature| signature.to_bytes().to_vec())
            }
            (Keys::P521 { private, .. }, _) => {
                let key = private.as_ref().ok_or(NO_KEY)?;
                let signature: Option<p521::ecdsa::Signature> = key.sign_prehash(hash).ok();
                signature.map(|signature| signature.to_bytes().to_vec())
            }
        }
        .ok_or(INVALID_PARAMETER)
    }

    /// Encrypts with the public key or decrypts with the private one.
    pub fn crypt(&self, data: &[u8], padding: &Padding, encrypts: bool) -> Result<Vec<u8>> {
        match (&self.0, encrypts) {
            (
                Keys::Rsa {
                    can_encrypt: false, ..
                },
                _,
            ) => Err(NOT_SUPPORTED),
            (_, true) => self.encrypt(data, padding),
            (_, false) => self.decrypt(data, padding),
        }
    }

    /// Whatever the program said that the key was for.
    pub fn encrypt(&self, data: &[u8], padding: &Padding) -> Result<Vec<u8>> {
        let Keys::Rsa { public, .. } = &self.0 else {
            return Err(NOT_SUPPORTED);
        };
        let done = match padding {
            Padding::Pkcs1(_) => public.encrypt(&mut Random, Pkcs1v15Encrypt, data),
            Padding::Oaep(kind, label) => with_hash!(*kind, Hash => {
                let padding = Oaep::<Hash>::new_with_label(label.as_slice());
                public.encrypt(&mut Random, padding, data)
            }),
            _ => return Err(NOT_SUPPORTED),
        };
        done.map_err(|_| INVALID_PARAMETER)
    }

    pub fn decrypt(&self, data: &[u8], padding: &Padding) -> Result<Vec<u8>> {
        let Keys::Rsa { private, .. } = &self.0 else {
            return Err(NOT_SUPPORTED);
        };
        let key = private.as_ref().ok_or(INVALID_PARAMETER)?;
        let done = match padding {
            Padding::Pkcs1(_) => key.decrypt_blinded(&mut Random, Pkcs1v15Encrypt, data),
            Padding::Oaep(kind, label) => with_hash!(*kind, Hash => {
                let padding = Oaep::<Hash>::new_with_label(label.as_slice());
                key.decrypt_blinded(&mut Random, padding, data)
            }),
            _ => return Err(NOT_SUPPORTED),
        };
        done.map_err(|_| BAD_DATA)
    }
}
