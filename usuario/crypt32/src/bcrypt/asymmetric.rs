//! RSA y las curvas P-256 y P-384.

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

/// Los números aleatorios del sistema.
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
}

#[derive(Clone)]
pub struct Pair(
    Keys,
    /// Sirve para acordar claves, no para firmar.
    bool,
);

/// Cómo se completa lo que se firma o se cifra con RSA.
pub enum Padding {
    None,
    /// `BCRYPT_PKCS1_PADDING_INFO`, con el resumen si lo dice.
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
            /// La etiqueta de OAEP. En PSS, lo que mide la sal, en los primeros bytes.
            label: *const u8,
            label_size: u32,
        }
        if flags & (PKCS1 | OAEP | PSS) == 0 {
            return Ok(Self::None);
        }
        if info.is_null() {
            // Para cifrar así no hace falta nada más.
            return if flags & PKCS1 != 0 {
                Ok(Self::Pkcs1(None))
            } else {
                Err(INVALID_PARAMETER)
            };
        }
        // Las otras dos son más cortas: cada campo se lee solo si está.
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

/// Lo que va delante de un resumen en una firma: su identificador, en DER.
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

/// Un número con los bytes que se pidan, el más alto primero.
fn padded(value: &BoxedUint, size: usize) -> Vec<u8> {
    let short = value.to_be_bytes_trimmed_vartime();
    let mut whole = alloc::vec![0; size.saturating_sub(short.len())];
    whole.extend(&short);
    whole
}

/// Los datos de un bloque, uno detrás de otro.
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
/// Las de acordar claves dicen «ECK» en vez de «ECS».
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

    /// `expected` son los bytes de cada coordenada, o cero si vale cualquiera.
    pub fn import_curve(kind: &[u16], blob: &[u8], expected: u32, exchanges: bool) -> Result<Self> {
        let is_private = same(kind, "ECCPRIVATEBLOB");
        if !is_private && !same(kind, "ECCPUBLICBLOB") {
            return Err(NOT_SUPPORTED);
        }
        let mut fields = Fields(blob);
        // Las claves enteras llevan el número siguiente.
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
            _ => Err(INVALID_PARAMETER),
        }
    }

    /// De 512 a 16384 bits, de 64 en 64. Las largas tardan.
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

    /// `size` son los bytes de cada coordenada, o cero si los dicen los bits.
    pub fn new_curve(size: u32, bits: u32, exchanges: bool) -> Result<Self> {
        let expected = if size == 0 { bits } else { size * 8 };
        if bits != 0 && bits != expected {
            return Err(INVALID_PARAMETER);
        }
        macro_rules! make {
            ($curve:ident, $variant:ident, $size:literal) => {{
                // Casi cualquier número vale: si no, se prueba con otro.
                let key = loop {
                    let mut secret = [0; $size];
                    super::random(&mut secret);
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
            256 => make!(p256, P256, 32),
            384 => make!(p384, P384, 48),
            _ => return Err(NOT_SUPPORTED),
        };
        Ok(Self(keys, exchanges))
    }

    /// Lo que acuerdan una clave privada y la pública del otro: la coordenada del punto.
    pub fn agree(&self, other: &Self) -> Result<Vec<u8>> {
        if !self.1 || !other.1 {
            return Err(NOT_SUPPORTED);
        }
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
            // El punto lleva delante un cuatro: va sin comprimir.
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
        }
    }

    pub fn property(&self, name: &[u16]) -> Option<Vec<u8>> {
        let (algorithm, bits) = match &self.0 {
            Keys::Rsa { public, .. } => ("RSA", public.n().bit_width()),
            Keys::P256 { .. } if self.1 => ("ECDH_P256", 256),
            Keys::P384 { .. } if self.1 => ("ECDH_P384", 384),
            Keys::P256 { .. } => ("ECDSA_P256", 256),
            Keys::P384 { .. } => ("ECDSA_P384", 384),
        };
        Some(match () {
            _ if same(name, "AlgorithmName") => super::text(algorithm),
            _ if same(name, "KeyLength") || same(name, "KeyStrength") => numbers(&[bits]),
            _ if same(name, "SignatureLength") => numbers(&[self.empty().len() as u32]),
            _ if same(name, "BlockLength") => numbers(&[bits.div_ceil(8)]),
            _ => return None,
        })
    }

    /// Un resultado en blanco, para saber cuánto va a ocupar.
    pub fn empty(&self) -> Vec<u8> {
        let size = match &self.0 {
            Keys::Rsa { public, .. } => public.size(),
            Keys::P256 { .. } => 64,
            Keys::P384 { .. } => 96,
        };
        alloc::vec![0; size]
    }

    /// Los bytes de cada número de una firma, si es de curvas.
    pub fn curve_size(&self) -> Option<usize> {
        match &self.0 {
            Keys::Rsa { .. } => None,
            Keys::P256 { .. } => Some(32),
            Keys::P384 { .. } => Some(48),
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
        };
        if is_right {
            Ok(())
        } else {
            Err(INVALID_SIGNATURE)
        }
    }

    pub fn sign(&self, hash: &[u8], padding: &Padding) -> Result<Vec<u8>> {
        // Con solo la clave pública no se puede.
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
        }
        .ok_or(INVALID_PARAMETER)
    }

    /// Cifra con la clave pública o descifra con la privada.
    pub fn crypt(&self, data: &[u8], padding: &Padding, encrypts: bool) -> Result<Vec<u8>> {
        let Keys::Rsa {
            public,
            private,
            can_encrypt: true,
        } = &self.0
        else {
            return Err(NOT_SUPPORTED);
        };
        if encrypts {
            let done = match padding {
                Padding::Pkcs1(_) => public.encrypt(&mut Random, Pkcs1v15Encrypt, data),
                Padding::Oaep(kind, label) => with_hash!(*kind, Hash => {
                    let padding = Oaep::<Hash>::new_with_label(label.as_slice());
                    public.encrypt(&mut Random, padding, data)
                }),
                _ => return Err(NOT_SUPPORTED),
            };
            return done.map_err(|_| INVALID_PARAMETER);
        }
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
