//! Certificates with their private key. There is nowhere here to store private keys (`ncrypt.dll`),
//! so they are neither imported nor signed with: it says so.

use crate::bcrypt::{Kind, keyed};
use crate::certificate::Certificate;
use crate::der::{self, Reader};
use crate::store::Store;
use crate::{Blob, Bool, error, finish, hash};
use alloc::vec::Vec;
use core::ptr;

const DATA: &str = "1.2.840.113549.1.7.1\0";

/// A `.pfx` file (PKCS #12): what it carries, and what the password is checked with.
struct Package<'a> {
    content: &'a [u8],
    algorithm: u32,
    kind: Kind,
    digest: &'a [u8],
    salt: &'a [u8],
    rounds: u32,
}

fn parse(data: &[u8]) -> Option<Package<'_>> {
    const VERSION: &[u8] = &[3];
    let mut outer = Reader(Reader(data).expect(der::SEQUENCE)?.content);
    if outer.expect(der::INTEGER)?.content != VERSION {
        return None;
    }
    let mut content = Reader(outer.expect(der::SEQUENCE)?.content);
    if der::oid_to_text(content.expect(der::OID)?.content)? != DATA {
        return None;
    }
    let content = Reader(content.next()?.content).expect(der::OCTET_STRING)?;
    let mut check = Reader(outer.expect(der::SEQUENCE)?.content);
    let mut digest = Reader(check.expect(der::SEQUENCE)?.content);
    let algorithm = Reader(digest.expect(der::SEQUENCE)?.content).expect(der::OID)?;
    let algorithm = hash::from_oid(&der::oid_to_text(algorithm.content)?)?;
    let kind = match algorithm {
        hash::SHA1 => Kind::Sha1,
        hash::SHA256 => Kind::Sha256,
        _ => return None,
    };
    let salt = check.expect(der::OCTET_STRING)?.content;
    let rounds = check
        .optional(der::INTEGER)
        .map_or(&[1][..], |item| item.content);
    Some(Package {
        content: content.content,
        algorithm,
        kind,
        digest: digest.expect(der::OCTET_STRING)?.content,
        salt,
        rounds: rounds.iter().fold(0, |all, &byte| all << 8 | byte as u32),
    })
}

impl Package<'_> {
    /// With the key derived from the password (RFC 7292, appendix B). With these hashes it comes
    /// out in one go.
    fn accepts(&self, password: &[u8]) -> bool {
        const FOR_CHECKING: u8 = 3;
        const BLOCK: usize = 64;
        let fill = |data: &[u8]| -> Vec<u8> {
            let size = data.len().next_multiple_of(BLOCK);
            data.iter().cycle().take(size).copied().collect()
        };
        let blocks = [fill(self.salt), fill(password)].concat();
        let mut key = hash::of(self.algorithm, &[&[FOR_CHECKING; BLOCK], &blocks]);
        for _ in 1..self.rounds {
            key = hash::of(self.algorithm, &[&key]);
        }
        keyed(self.kind, &key, &[self.content]) == self.digest
    }
}

/// The password goes in two-byte letters, the most significant first, and with its null.
unsafe fn password(text: *const u16) -> Vec<u8> {
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: it ends in a null.
    let units = (0..).map(|at| unsafe { text.add(at).read_unaligned() });
    let units = units.take_while(|&unit| unit != 0).chain([0]);
    units.flat_map(u16::to_be_bytes).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXIsPFXBlob(package: *const Blob) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { package.as_ref() }.is_some_and(|blob| parse(unsafe { blob.bytes() }).is_some()) as Bool
}

unsafe fn is_right(package: *const Blob, text: *const u16) -> crate::Result {
    const WRONG_PASSWORD: u32 = 86;
    // SAFETY: the caller guarantees it.
    unsafe {
        let blob = package.as_ref().ok_or(error::INVALID_PARAMETER)?;
        let package = parse(blob.bytes()).ok_or(error::BAD_TAG)?;
        // Without a password, the empty one is also valid.
        let empty = [0, 0];
        let given = password(text);
        let accepted = package.accepts(&given)
            || matches!(given[..], [] | [0, 0])
                && [&[][..], &empty].iter().any(|p| package.accepts(p));
        accepted.then_some(()).ok_or(WRONG_PASSWORD)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXVerifyPassword(
    package: *const Blob,
    password: *const u16,
    _flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe { is_right(package, password) })
}

/// Checks that it is right and that the password is that one, and says that it cannot be done.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PFXImportCertStore(
    package: *const Blob,
    password: *const u16,
    _flags: u32,
) -> *const Store {
    // SAFETY: the caller guarantees it.
    let checked = unsafe { is_right(package, password) };
    finish(checked.and(Err(error::KEY_NOT_SUPPORTED)));
    ptr::null()
}

macro_rules! no_private_keys {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err(error::KEY_NOT_SUPPORTED));
            0
        }
    )* };
}

no_private_keys! { PFXExportCertStore PFXExportCertStoreEx CertCreateSelfSignCertificate
CryptSignAndEncodeCertificate CryptSignCertificate CryptSignMessage CryptMsgOpenToEncode
CryptEncryptMessage CryptDecryptMessage }

/// Dates signed by others are neither requested nor verified.
#[unsafe(no_mangle)]
pub extern "system" fn CryptRetrieveTimeStamp() -> Bool {
    finish(Err(error::NOT_SUPPORTED))
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptVerifyTimeStampSignature() -> Bool {
    finish(Err(error::NOT_SUPPORTED))
}

/// The chains of the certificates one could present oneself with.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSelectCertificateChains(
    _context: u64,
    _flags: u32,
    _parameters: u64,
    _count: u32,
    _criteria: u64,
    _store: u64,
    count: *mut u32,
    list: *mut *const Certificate,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = 0;
        *list = ptr::null();
    }
    finish(Ok(()))
}

/// There is never a list to free.
#[unsafe(no_mangle)]
pub extern "system" fn CertFreeCertificateChainList(_list: u64) {}
