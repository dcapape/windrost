//! The public keys of certificates, and verifying signatures with them.

use crate::bcrypt::{self, Kind, Padding, Pair};
use crate::certificate::{Algorithm, Bits, Certificate, Data, Info};
use crate::chain::Chain;
use crate::der::{self, Reader};
use crate::layout::give;
use crate::signed::{Algorithm as Parsed, Signer};
use crate::{Blob, Bool, Result, ansi, error, finish, hash};
use alloc::vec::Vec;
use rustls::pki_types::{
    AlgorithmIdentifier, InvalidSignature, SignatureVerificationAlgorithm, alg_id,
};

/// `CERT_PUBLIC_KEY_INFO`.
#[repr(C)]
pub struct PublicKey {
    pub algorithm: Algorithm,
    pub key: Bits,
}

const RSA: &str = "1.2.840.113549.1.1.1";
const CURVE: &str = "1.2.840.10045.2.1";
const P256: &str = "1.2.840.10045.3.1.7";
const P384: &str = "1.3.132.0.34";
const P521: &str = "1.3.132.0.35";

/// Who signs, for verifying it (`CRYPT_VERIFY_CERT_SIGN_ISSUER_*`).
pub const PUBLIC_KEY: u32 = 1;
const CERTIFICATE: u32 = 2;
const CHAIN: u32 = 3;

/// A key the way `BCryptImportKeyPair` wants it.
struct Exported {
    algorithm: &'static str,
    kind: &'static str,
    blob: Vec<u8>,
    bits: u32,
}

fn export(id: &str, parameters: &[u8], key: &[u8]) -> Result<Exported> {
    let bad = error::BAD_TAG;
    match id {
        RSA => {
            let mut fields = Reader(Reader(key).expect(der::SEQUENCE).ok_or(bad)?.content);
            let mut number = || -> Result<&[u8]> {
                let number = fields.expect(der::INTEGER).ok_or(bad)?.content;
                Ok(number.strip_prefix(&[0]).unwrap_or(number))
            };
            let (modulus, exponent) = (number()?, number()?);
            let first = modulus.first().ok_or(bad)?;
            let bits = modulus.len() as u32 * 8 - first.leading_zeros();
            let mut blob = b"RSA1".to_vec();
            for value in [bits, exponent.len() as u32, modulus.len() as u32, 0, 0] {
                blob.extend(value.to_le_bytes());
            }
            blob.extend(exponent);
            blob.extend(modulus);
            Ok(Exported {
                algorithm: "RSA",
                kind: "RSAPUBLICBLOB",
                blob,
                bits,
            })
        }
        CURVE => {
            let curve = Reader(parameters).expect(der::OID).ok_or(bad)?.content;
            let curve = der::oid_to_text(curve).ok_or(bad)?;
            let (algorithm, magic, size) = match curve.trim_end_matches('\0') {
                P256 => ("ECDSA_P256", b"ECS1", 32u32),
                P384 => ("ECDSA_P384", b"ECS3", 48),
                P521 => ("ECDSA_P521", b"ECS5", 66),
                _ => return Err(error::BAD_ALGORITHM),
            };
            // There is a 4 in front: both coordinates in full.
            let point = key.strip_prefix(&[4]).ok_or(bad)?;
            if point.len() != size as usize * 2 {
                return Err(bad);
            }
            Ok(Exported {
                algorithm,
                kind: "ECCPUBLICBLOB",
                blob: [&magic[..], &size.to_le_bytes(), point].concat(),
                bits: bcrypt::curve_bits(size),
            })
        }
        _ => Err(error::BAD_ALGORITHM),
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn pair(id: &str, parameters: &[u8], key: &[u8]) -> Result<Pair> {
    let Exported { kind, blob, .. } = export(id, parameters, key)?;
    let pair = match id {
        RSA => Pair::import_rsa(&units(kind), &blob, false),
        _ => Pair::import_curve(&units(kind), &blob, 0, false),
    };
    pair.map_err(|_| error::BAD_TAG)
}

unsafe fn parts(algorithm: &Algorithm, key: &Bits) -> Result<Exported> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let id = str::from_utf8(ansi(algorithm.id)).unwrap_or_default();
        export(id, algorithm.parameters.bytes(), key.data.bytes())
    }
}

pub unsafe fn from_info(algorithm: &Algorithm, key: &Bits) -> Result<Pair> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let id = str::from_utf8(ansi(algorithm.id)).unwrap_or_default();
        pair(id, algorithm.parameters.bytes(), key.data.bytes())
    }
}

pub fn of(certificate: &Data) -> Result<Pair> {
    let info = certificate.info();
    // SAFETY: the pointers of a certificate point to its own data.
    unsafe { from_info(&info.key_algorithm, &info.key) }
}

/// The one of whoever is given.
pub unsafe fn signer(kind: u32, who: *const u8) -> Result<Pair> {
    if who.is_null() {
        return Err(error::INVALID_ARGUMENT);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        match kind {
            PUBLIC_KEY => {
                let key = &*who.cast::<PublicKey>();
                from_info(&key.algorithm, &key.key)
            }
            CERTIFICATE => of(&(*who.cast::<Certificate>()).data),
            CHAIN => of((*who.cast::<Chain>()).certificate()),
            _ => Err(error::INVALID_ARGUMENT),
        }
    }
}

// --- Firmas ---

/// The hash of a signature algorithm.
pub fn hash_of(id: &str) -> Option<(Kind, u32)> {
    let name = match id {
        "1.2.840.113549.1.1.4" => "1.2.840.113549.2.5",
        "1.2.840.113549.1.1.5" | "1.3.14.3.2.29" | "1.2.840.10045.4.1" => "1.3.14.3.2.26",
        "1.2.840.113549.1.1.11" | "1.2.840.10045.4.3.2" => "2.16.840.1.101.3.4.2.1",
        "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" => "2.16.840.1.101.3.4.2.2",
        "1.2.840.113549.1.1.13" | "1.2.840.10045.4.3.4" => "2.16.840.1.101.3.4.2.3",
        // It may also already be that of the hash.
        id => id,
    };
    let kind = match name {
        "1.2.840.113549.2.5" => Kind::Md5,
        "1.3.14.3.2.26" => Kind::Sha1,
        "2.16.840.1.101.3.4.2.1" => Kind::Sha256,
        "2.16.840.1.101.3.4.2.2" => Kind::Sha384,
        "2.16.840.1.101.3.4.2.3" => Kind::Sha512,
        _ => return None,
    };
    Some((kind, hash::from_oid(name)?))
}

/// Curve signatures are two numbers, and here they are wanted one after the other and of the same
/// size.
fn plain_signature(key: &Pair, signature: &[u8]) -> Option<Vec<u8>> {
    let size = key.curve_size()?;
    let fields = Reader(signature).expect(der::SEQUENCE)?;
    let mut plain = Vec::new();
    for number in der::elements(fields.content) {
        let start = number.content.iter().position(|&byte| byte != 0);
        let number = &number.content[start.unwrap_or(number.content.len())..];
        plain.resize(plain.len() + size.checked_sub(number.len())?, 0);
        plain.extend(number);
    }
    (plain.len() == size * 2).then_some(plain)
}

fn verify(key: &Pair, algorithm: &str, data: &[&[u8]], signature: &[u8]) -> Result {
    let (kind, number) = hash_of(algorithm).ok_or(error::BAD_ALGORITHM)?;
    let digest = hash::of(number, data);
    let plain = match key.curve_size() {
        Some(_) => plain_signature(key, signature).ok_or(error::BAD_SIGNATURE)?,
        None => signature.to_vec(),
    };
    key.verify(&digest, &plain, &Padding::Pkcs1(Some(kind)))
        .map_err(|_| error::BAD_SIGNATURE)
}

fn text(id: &[u8]) -> alloc::string::String {
    let mut text = der::oid_to_text(id).unwrap_or_default();
    text.pop();
    text
}

/// The signatures with P-521 of the certificates of a chain, which `rustls-rustcrypto` does not
/// check.
#[derive(Debug)]
struct WithP521(AlgorithmIdentifier, &'static str);

impl SignatureVerificationAlgorithm for WithP521 {
    fn verify_signature(
        &self,
        key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> core::result::Result<(), InvalidSignature> {
        let curve = bcrypt::pkcs8::oid(P521);
        let key = pair(CURVE, &curve, key).map_err(|_| InvalidSignature)?;
        verify(&key, self.1, &[message], signature).map_err(|_| InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_P521
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.0
    }
}

/// All those that a chain can be signed with.
pub fn algorithms() -> Vec<&'static dyn SignatureVerificationAlgorithm> {
    static OWN: [WithP521; 3] = [
        WithP521(alg_id::ECDSA_SHA512, "1.2.840.10045.4.3.4"),
        WithP521(alg_id::ECDSA_SHA384, "1.2.840.10045.4.3.3"),
        WithP521(alg_id::ECDSA_SHA256, "1.2.840.10045.4.3.2"),
    ];
    let known = rustls_rustcrypto::provider().signature_verification_algorithms;
    let own = OWN
        .iter()
        .map(|one| one as &dyn SignatureVerificationAlgorithm);
    known.all.iter().copied().chain(own).collect()
}

/// Whether what is signed is what the signer says. Without separate data it does not say.
pub fn content_matches(signer: &Signer, content: &[u8]) -> Result<bool> {
    const DIGEST: &str = "1.2.840.113549.1.9.4";
    let (_, number) = hash_of(&text(signer.hash.id)).ok_or(error::BAD_ALGORITHM)?;
    if signer.signed_whole.is_none() {
        return Ok(true);
    }
    let attribute = signer.signed.iter().find(|one| text(one.id) == DIGEST);
    let value = attribute.and_then(|one| Reader(one.values.first()?).expect(der::OCTET_STRING));
    let value = value.ok_or(error::NO_ATTRIBUTES)?;
    Ok(hash::of(number, &[content]) == value.content)
}

/// The signer signs its data or, if there is none, the content.
pub fn verify_signer(signer: &Signer, content: &[u8], key: &Pair) -> Result {
    if !content_matches(signer, content)? {
        return Err(error::BAD_HASH);
    }
    let algorithm = text(signer.hash.id);
    match signer.signed_whole {
        // They are signed as a set, not as the optional field they are.
        Some(whole) => verify(
            key,
            &algorithm,
            &[&[der::SET], &whole[1..]],
            signer.signature,
        ),
        None => verify(key, &algorithm, &[content], signer.signature),
    }
}

/// A certificate or a list of revoked ones: what is signed, with what, and the signature.
pub fn verify_encoded(encoded: &[u8], key: &Pair) -> Result {
    let read = || {
        let mut outer = Reader(Reader(encoded).expect(der::SEQUENCE)?.content);
        let body = outer.expect(der::SEQUENCE)?.whole;
        let algorithm = Parsed::parse(outer.expect(der::SEQUENCE)?.content)?;
        let (_, signature) = outer.expect(der::BIT_STRING)?.content.split_first()?;
        Some((body, algorithm, signature))
    };
    let (body, algorithm, signature) = read().ok_or(error::BAD_TAG)?;
    verify(key, &text(algorithm.id), &[body], signature)
}

/// With a hash that no longer protects: two different contents can be made with the same one.
pub fn is_weak(algorithm: &[u8]) -> bool {
    !matches!(
        hash_of(&text(algorithm)),
        Some((Kind::Sha256 | Kind::Sha384 | Kind::Sha512, _))
    )
}

pub fn is_signed_by(certificate: &Data, issuer: &Data) -> bool {
    of(issuer).is_ok_and(|key| verify_encoded(&certificate.der(), &key).is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyCertificateSignatureEx(
    _provider: u64,
    _encoding: u32,
    subject_kind: u32,
    subject: *const u8,
    issuer_kind: u32,
    issuer: *const u8,
    _flags: u32,
    _extra: u64,
) -> Bool {
    const BLOB: u32 = 1;
    // SAFETY: the caller guarantees it.
    unsafe {
        if subject.is_null() {
            return finish(Err(error::INVALID_ARGUMENT));
        }
        let certificate;
        let encoded = match subject_kind {
            BLOB => subject.cast::<Blob>().read_unaligned().bytes(),
            CERTIFICATE => {
                certificate = (*subject.cast::<Certificate>()).data.der();
                &*certificate
            }
            _ => return finish(Err(error::NOT_SUPPORTED)),
        };
        finish(signer(issuer_kind, issuer).and_then(|key| verify_encoded(encoded, &key)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyCertificateSignature(
    provider: u64,
    encoding: u32,
    encoded: *const u8,
    size: u32,
    key: *const PublicKey,
) -> Bool {
    let blob = Blob {
        size,
        data: encoded,
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        CryptVerifyCertificateSignatureEx(
            provider,
            encoding,
            1,
            (&raw const blob).cast(),
            PUBLIC_KEY,
            key.cast(),
            0,
            0,
        )
    }
}

// --- Llevarlas a otro sitio ---

/// Gives a `bcrypt` key.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptImportPublicKeyInfoEx2(
    _encoding: u32,
    info: *const PublicKey,
    flags: u32,
    _extra: u64,
    key: *mut u64,
) -> Bool {
    /// It is wanted for key agreement, not for signing.
    const FOR_AGREEMENT: u32 = 0x4000_0000;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(info) = info.as_ref().filter(|_| !key.is_null()) else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let exported = match parts(&info.algorithm, &info.key) {
            Ok(exported) => exported,
            Err(error) => return finish(Err(error)),
        };
        let with_nul = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
        let import = |algorithm: &str, blob: &[u8]| {
            let mut provider = 0;
            let algorithm = with_nul(algorithm);
            let status = bcrypt::BCryptOpenAlgorithmProvider(
                &mut provider,
                algorithm.as_ptr(),
                [0].as_ptr(),
                0,
            );
            if status.0 != 0 {
                return false;
            }
            let kind = with_nul(exported.kind);
            let size = blob.len() as u32;
            let status = bcrypt::BCryptImportKeyPair(
                provider,
                0,
                kind.as_ptr(),
                key,
                blob.as_ptr(),
                size,
                0,
            );
            bcrypt::BCryptCloseAlgorithmProvider(provider, 0);
            status.0 == 0
        };
        let mut done = false;
        if flags & FOR_AGREEMENT != 0 && exported.algorithm != "RSA" {
            let mut blob = exported.blob.clone();
            blob[2] = b'K';
            done = import(&exported.algorithm.replace("DSA", "DH"), &blob);
        }
        done = done || import(exported.algorithm, &exported.blob);
        finish(done.then_some(()).ok_or(error::BAD_TAG))
    }
}

/// The old providers do not store keys here.
macro_rules! no_containers {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            finish(Err(error::KEY_NOT_SUPPORTED))
        }
    )* };
}

no_containers! { CryptImportPublicKeyInfo CryptImportPublicKeyInfoEx }

/// In bits. Zero if it is not understood.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetPublicKeyLength(
    _encoding: u32,
    info: *const PublicKey,
) -> u32 {
    // SAFETY: the caller guarantees it.
    let exported = unsafe {
        let info = info.as_ref().ok_or(error::INVALID_ARGUMENT);
        info.and_then(|info| parts(&info.algorithm, &info.key))
    };
    match exported {
        Ok(exported) => exported.bits,
        Err(error) => {
            finish(Err(error));
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertComparePublicKeyInfo(
    _encoding: u32,
    first: *const PublicKey,
    second: *const PublicKey,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { ((*first).key.data.bytes() == (*second).key.data.bytes()) as Bool }
}

// --- Hashes ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashCertificate(
    _provider: u64,
    algorithm: u32,
    _flags: u32,
    data: *const u8,
    size: u32,
    target: *mut u8,
    target_size: *mut u32,
) -> Bool {
    let algorithm = if algorithm == 0 {
        hash::SHA1
    } else {
        algorithm
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let digest = hash::of(algorithm, &[Blob { size, data }.bytes()]);
        match digest.is_empty() {
            true => finish(Err(error::BAD_ALGORITHM)),
            false => finish(give(&digest, target, target_size)),
        }
    }
}

/// The algorithm, by its name: `SHA256`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashCertificate2(
    algorithm: *const u16,
    _flags: u32,
    _reserved: u64,
    data: *const u8,
    size: u32,
    target: *mut u8,
    target_size: *mut u32,
) -> Bool {
    const BLOB: u32 = 0x8000;
    // SAFETY: the caller guarantees it.
    unsafe {
        let length = (0..).take_while(|&at| *algorithm.add(at) != 0).count();
        let name = core::slice::from_raw_parts(algorithm, length);
        let number = match Kind::named(name) {
            Some(Kind::Md5) => 3,
            Some(Kind::Sha1) => 4,
            Some(Kind::Sha256) => 12,
            Some(Kind::Sha384) => 13,
            Some(Kind::Sha512) => 14,
            None => return finish(Err(error::BAD_ALGORITHM)),
        };
        CryptHashCertificate(0, BLOB | number, 0, data, size, target, target_size)
    }
}

/// The one of the key with its algorithm, exactly as written in the certificate.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashPublicKeyInfo(
    provider: u64,
    algorithm: u32,
    flags: u32,
    _encoding: u32,
    info: *const PublicKey,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    const MD5_BY_DEFAULT: u32 = hash::MD5;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(encoded) = info.as_ref().and_then(|info| encode(info)) else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let algorithm = if algorithm == 0 {
            MD5_BY_DEFAULT
        } else {
            algorithm
        };
        let length = encoded.len() as u32;
        CryptHashCertificate(
            provider,
            algorithm,
            flags,
            encoded.as_ptr(),
            length,
            target,
            size,
        )
    }
}

/// `SubjectPublicKeyInfo`.
pub unsafe fn encode(info: &PublicKey) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let algorithm = crate::encode::algorithm(&info.algorithm)?;
        let key = crate::encode::bits(&info.key);
        Some(der::item(der::SEQUENCE, &[&algorithm, &key]))
    }
}

/// Two `CERT_INFO` of the same certificate.
pub unsafe fn is_same_certificate(first: &Info, second: &Info) -> bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        first.issuer.bytes() == second.issuer.bytes()
            && first.serial.bytes() == second.serial.bytes()
    }
}
