//! The known identifiers: what they are called and what they are.

use crate::memory::{self, Name};
use crate::{Blob, Bool};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering::AcqRel, Ordering::Acquire};

/// `CRYPT_OID_INFO`.
#[repr(C)]
pub struct Info {
    size: u32,
    id: *const u8,
    name: *const u16,
    group: u32,
    /// An algorithm number, or a minimum length.
    algorithm: u32,
    extra: Blob,
    modern_name: *const u16,
    modern_extra: *const u16,
}

const _: () = assert!(size_of::<Info>() == 64);

// SAFETY: the pointers point to texts that are never freed.
unsafe impl Send for Info {}
unsafe impl Sync for Info {}

const HASH: u32 = 1;
const PUBLIC_KEY: u32 = 3;
const SIGNATURE: u32 = 4;
const NAME_PART: u32 = 5;
const EXTENSION: u32 = 6;
const USAGE: u32 = 7;

const RSA_SIGN: u32 = 0x2400;
const RSA_EXCHANGE: u32 = 0xA400;
const CURVE_SIGN: u32 = 0x2203;

/// Identifier, name, group, algorithm, that of the key if it is a signature, and its modern names.
type Row = (
    &'static str,
    &'static str,
    u32,
    u32,
    u32,
    &'static str,
    &'static str,
);

const ROWS: [Row; 51] = [
    ("1.3.14.3.2.26", "sha1", HASH, 0x8004, 0, "SHA1", ""),
    ("1.2.840.113549.2.5", "md5", HASH, 0x8003, 0, "MD5", ""),
    (
        "2.16.840.1.101.3.4.2.1",
        "sha256",
        HASH,
        0x800C,
        0,
        "SHA256",
        "",
    ),
    (
        "2.16.840.1.101.3.4.2.2",
        "sha384",
        HASH,
        0x800D,
        0,
        "SHA384",
        "",
    ),
    (
        "2.16.840.1.101.3.4.2.3",
        "sha512",
        HASH,
        0x800E,
        0,
        "SHA512",
        "",
    ),
    (
        "1.2.840.113549.1.1.1",
        "RSA",
        PUBLIC_KEY,
        RSA_EXCHANGE,
        0,
        "RSA",
        "",
    ),
    (
        "1.2.840.10045.2.1",
        "ECC",
        PUBLIC_KEY,
        0xFFFF_FFFF,
        0,
        "CryptOIDInfoECCParameters",
        "",
    ),
    (
        "1.2.840.10045.3.1.7",
        "ECDSA_P256",
        PUBLIC_KEY,
        0xFFFF_FFFF,
        0,
        "ECDSA_P256",
        "ECDH_P256",
    ),
    (
        "1.3.132.0.34",
        "ECDSA_P384",
        PUBLIC_KEY,
        0xFFFF_FFFF,
        0,
        "ECDSA_P384",
        "ECDH_P384",
    ),
    (
        "1.3.132.0.35",
        "ECDSA_P521",
        PUBLIC_KEY,
        0xFFFF_FFFF,
        0,
        "ECDSA_P521",
        "ECDH_P521",
    ),
    (
        "1.2.840.113549.1.1.4",
        "md5RSA",
        SIGNATURE,
        0x8003,
        RSA_SIGN,
        "MD5",
        "RSA",
    ),
    (
        "1.2.840.113549.1.1.5",
        "sha1RSA",
        SIGNATURE,
        0x8004,
        RSA_SIGN,
        "SHA1",
        "RSA",
    ),
    (
        "1.2.840.113549.1.1.11",
        "sha256RSA",
        SIGNATURE,
        0x800C,
        RSA_SIGN,
        "SHA256",
        "RSA",
    ),
    (
        "1.2.840.113549.1.1.12",
        "sha384RSA",
        SIGNATURE,
        0x800D,
        RSA_SIGN,
        "SHA384",
        "RSA",
    ),
    (
        "1.2.840.113549.1.1.13",
        "sha512RSA",
        SIGNATURE,
        0x800E,
        RSA_SIGN,
        "SHA512",
        "RSA",
    ),
    (
        "1.2.840.10045.4.1",
        "sha1ECDSA",
        SIGNATURE,
        0x8004,
        CURVE_SIGN,
        "SHA1",
        "ECDSA",
    ),
    (
        "1.2.840.10045.4.3.2",
        "sha256ECDSA",
        SIGNATURE,
        0x800C,
        CURVE_SIGN,
        "SHA256",
        "ECDSA",
    ),
    (
        "1.2.840.10045.4.3.3",
        "sha384ECDSA",
        SIGNATURE,
        0x800D,
        CURVE_SIGN,
        "SHA384",
        "ECDSA",
    ),
    (
        "1.2.840.10045.4.3.4",
        "sha512ECDSA",
        SIGNATURE,
        0x800E,
        CURVE_SIGN,
        "SHA512",
        "ECDSA",
    ),
    ("2.5.4.3", "CN", NAME_PART, 0, 0, "", ""),
    ("2.5.4.7", "L", NAME_PART, 0, 0, "", ""),
    ("2.5.4.10", "O", NAME_PART, 0, 0, "", ""),
    ("2.5.4.11", "OU", NAME_PART, 0, 0, "", ""),
    ("1.2.840.113549.1.9.1", "E", NAME_PART, 0, 0, "", ""),
    ("2.5.4.6", "C", NAME_PART, 0, 0, "", ""),
    ("2.5.4.8", "S", NAME_PART, 0, 0, "", ""),
    ("2.5.4.9", "STREET", NAME_PART, 0, 0, "", ""),
    ("2.5.4.12", "T", NAME_PART, 0, 0, "", ""),
    ("2.5.4.42", "G", NAME_PART, 0, 0, "", ""),
    ("2.5.4.43", "I", NAME_PART, 0, 0, "", ""),
    ("2.5.4.4", "SN", NAME_PART, 0, 0, "", ""),
    ("0.9.2342.19200300.100.1.25", "DC", NAME_PART, 0, 0, "", ""),
    ("2.5.4.5", "SERIALNUMBER", NAME_PART, 0, 0, "", ""),
    (
        "2.5.29.35",
        "Authority Key Identifier",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    (
        "2.5.29.14",
        "Subject Key Identifier",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    ("2.5.29.15", "Key Usage", EXTENSION, 0, 0, "", ""),
    (
        "2.5.29.17",
        "Subject Alternative Name",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    (
        "2.5.29.18",
        "Issuer Alternative Name",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    ("2.5.29.19", "Basic Constraints", EXTENSION, 0, 0, "", ""),
    (
        "2.5.29.31",
        "CRL Distribution Points",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    ("2.5.29.32", "Certificate Policies", EXTENSION, 0, 0, "", ""),
    ("2.5.29.37", "Enhanced Key Usage", EXTENSION, 0, 0, "", ""),
    (
        "1.3.6.1.5.5.7.1.1",
        "Authority Information Access",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    (
        "1.3.6.1.4.1.11129.2.4.2",
        "SCT List",
        EXTENSION,
        0,
        0,
        "",
        "",
    ),
    (
        "1.3.6.1.5.5.7.3.1",
        "Server Authentication",
        USAGE,
        0,
        0,
        "",
        "",
    ),
    (
        "1.3.6.1.5.5.7.3.2",
        "Client Authentication",
        USAGE,
        0,
        0,
        "",
        "",
    ),
    ("1.3.6.1.5.5.7.3.3", "Code Signing", USAGE, 0, 0, "", ""),
    ("1.3.6.1.5.5.7.3.4", "Secure Email", USAGE, 0, 0, "", ""),
    ("1.3.6.1.5.5.7.3.8", "Time Stamping", USAGE, 0, 0, "", ""),
    ("1.3.6.1.5.5.7.3.9", "OCSP Signing", USAGE, 0, 0, "", ""),
    (
        "1.3.6.1.4.1.311.20.2.2",
        "Smart Card Logon",
        USAGE,
        0,
        0,
        "",
        "",
    ),
];

/// The table with the texts the way programs want them. It is built once.
fn table() -> &'static [Info] {
    static MADE: AtomicPtr<Vec<Info>> = AtomicPtr::new(ptr::null_mut());
    let made = MADE.load(Acquire);
    if !made.is_null() {
        // SAFETY: once set, it is not freed.
        return unsafe { &*made };
    }
    let narrow =
        |text: &str| Box::leak((alloc::string::String::from(text) + "\0").into_boxed_str());
    let wide = |text: &str| -> *const u16 {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        units.leak().as_ptr()
    };
    let rows = ROWS
        .iter()
        .map(|&(id, name, group, algorithm, key, modern, extra)| {
            let more: &'static [u8] = match key {
                0 => &[],
                key => key.to_le_bytes().to_vec().leak(),
            };
            Info {
                size: size_of::<Info>() as u32,
                id: narrow(id).as_ptr(),
                name: wide(name),
                group,
                algorithm,
                extra: Blob::new(more),
                modern_name: wide(modern),
                modern_extra: wide(extra),
            }
        });
    let new = Box::into_raw(Box::new(rows.collect()));
    match MADE.compare_exchange(ptr::null_mut(), new, AcqRel, Acquire) {
        // SAFETY: same as above.
        Ok(_) => unsafe { &*new },
        // Another thread got there first.
        Err(other) => unsafe {
            drop(Box::from_raw(new));
            &*other
        },
    }
}

fn units(text: &str) -> impl Iterator<Item = u16> {
    text.encode_utf16()
}

unsafe fn wide<'a>(text: *const u16) -> &'a [u16] {
    // SAFETY: it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptFindOIDInfo(
    kind: u32,
    key: *const u8,
    group: u32,
) -> *const Info {
    const BY_ID: u32 = 1;
    const BY_NAME: u32 = 2;
    const BY_ALGORITHM: u32 = 3;
    const BY_SIGNATURE: u32 = 4;
    const BY_MODERN_NAME: u32 = 5;
    /// Some options go in the upper half.
    const GROUP: u32 = 0xFFFF;
    if key.is_null() {
        return ptr::null();
    }
    let rows = ROWS.iter().zip(table());
    let mut rows = rows.filter(|(row, _)| group & GROUP == 0 || row.2 == group & GROUP);
    // SAFETY: the caller gives what each kind of search asks for.
    let found = rows.find(|((id, name, _, algorithm, signer, modern, _), _)| unsafe {
        match kind & 0xFF {
            BY_ID => match memory::name(key) {
                Name::Text(wanted) => wanted == *id,
                Name::Number(_) => false,
            },
            BY_NAME => crate::ansi_wide::same(wide(key.cast()), name),
            BY_ALGORITHM => *algorithm != 0 && *signer == 0 && *key.cast::<u32>() == *algorithm,
            BY_SIGNATURE => {
                let [hash, own] = *key.cast::<[u32; 2]>();
                *signer != 0 && hash == *algorithm && (own == *signer || own == RSA_EXCHANGE)
            }
            BY_MODERN_NAME => {
                !modern.is_empty()
                    && *signer == 0
                    && units(modern).eq(wide(key.cast()).iter().copied())
            }
            _ => false,
        }
    });
    found.map_or(ptr::null(), |(_, info)| ptr::from_ref(info))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEnumOIDInfo(
    group: u32,
    _flags: u32,
    argument: u64,
    callback: Option<unsafe extern "system" fn(*const Info, u64) -> Bool>,
) -> Bool {
    let Some(callback) = callback else {
        return 0;
    };
    let wanted = table()
        .iter()
        .filter(|info| group == 0 || info.group == group);
    for info in wanted {
        // SAFETY: the caller guarantees it.
        if unsafe { callback(info, argument) } == 0 {
            return 0;
        }
    }
    1
}

/// Zero if it is not known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOIDToAlgId(id: *const u8) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let found = CryptFindOIDInfo(1, id, 0).as_ref();
        found.map_or(0, |info| match info.group {
            HASH | PUBLIC_KEY | SIGNATURE => info.algorithm,
            _ => 0,
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAlgIdToOID(algorithm: u32) -> *const u8 {
    // SAFETY: the number lasts as long as the call.
    unsafe {
        let found = CryptFindOIDInfo(3, (&raw const algorithm).cast(), 0).as_ref();
        found.map_or(ptr::null(), |info| info.id)
    }
}

/// Is the hash this key would sign with strong? All the ones used here for signing are: SHA-256 and
/// up.
#[unsafe(no_mangle)]
pub extern "system" fn CertIsStrongHashToSign(
    _rules: u64,
    hash: *const u16,
    _certificate: u64,
) -> Bool {
    const STRONG: [&str; 3] = ["SHA256", "SHA384", "SHA512"];
    if hash.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let is = |name: &&str| unsafe {
        let mut at = 0;
        name.bytes().chain([0]).all(|byte| {
            let unit = hash.add(at).read();
            at += 1;
            unit == byte as u16
        })
    };
    let is_strong = STRONG.iter().any(is);
    crate::finish(if is_strong {
        Ok(())
    } else {
        Err(BAD_ALGORITHM)
    })
}

/// `NTE_BAD_ALGID`.
const BAD_ALGORITHM: u32 = 0x8009_0008;
