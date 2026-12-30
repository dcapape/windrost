//! Checks the certificate of a server with `crypt32.dll`, which is the one that knows who is
//! trusted.
//!
//! It is used by `secur32` and the `wininet` of `shell32`.

use alloc::vec::Vec;
use core::ptr;

crate::lazy::lazy! { c"crypt32.dll":
    fn CertAddEncodedCertificateToStore(store: u64, encoding: u32, der: *const u8, size: u32, how: u32, added: *mut u64) -> i32;
    fn CertCloseStore(store: u64, flags: u32) -> i32;
    fn CertFreeCertificateChain(chain: u64);
    fn CertFreeCertificateContext(certificate: u64) -> i32;
    fn CertGetCertificateChain(engine: u64, certificate: u64, time: *const u64, more: u64, wanted: *const Wanted, flags: u32, reserved: u64, chain: *mut u64) -> i32;
    fn CertOpenStore(provider: usize, encoding: u32, reserved: u64, flags: u32, parameter: u64) -> u64;
    fn CertVerifyCertificateChainPolicy(policy: usize, chain: u64, parameters: *const Parameters, status: *mut Status) -> i32;
}

/// `CERT_CHAIN_PARA`, without asking for any usage.
#[repr(C)]
#[derive(Default)]
pub struct Wanted {
    size: u32,
    usage: [u64; 3],
    issuance: [u64; 3],
    /// How long asking about revocation may take, in milliseconds.
    timeout: u32,
    freshness: [u32; 2],
    cache_time: u64,
}

const _: () = assert!(size_of::<Wanted>() == 80);

/// `CERT_CHAIN_POLICY_PARA`.
#[repr(C)]
pub struct Parameters {
    size: u32,
    flags: u32,
    extra: *const Tls,
}

/// `HTTPSPolicyCallbackData`.
#[repr(C)]
struct Tls {
    size: u32,
    kind: u32,
    ignored: u32,
    name: *const u16,
}

/// `CERT_CHAIN_POLICY_STATUS`.
#[repr(C)]
#[derive(Default)]
pub struct Status {
    size: u32,
    error: u32,
    chain: i32,
    element: i32,
    extra: u64,
}

const X509: u32 = 1;

/// Puts the certificates in a new store. Gives the server's one, which is the first, and both have
/// to be released.
pub fn open(chain: &[Vec<u8>]) -> Option<(u64, u64)> {
    const MEMORY: usize = 2;
    const ALWAYS: u32 = 4;
    let mut server = 0;
    // SAFETY: the size of each one is given.
    unsafe {
        let store = CertOpenStore(MEMORY, 0, 0, 0, 0);
        for (at, der) in chain.iter().enumerate() {
            let (data, size) = (der.as_ptr(), der.len() as u32);
            let target = if at == 0 {
                &raw mut server
            } else {
                ptr::null_mut()
            };
            CertAddEncodedCertificateToStore(store, X509, data, size, ALWAYS, target);
        }
        if server == 0 {
            CertCloseStore(store, 0);
            return None;
        }
        Some((store, server))
    }
}

/// Zero if it is valid for that server. `ignored` are the failures that are forgiven
/// (`SECURITY_FLAG_IGNORE_*`), and `revocation` is what is looked at to know whether they have been
/// revoked (`CERT_CHAIN_REVOCATION_CHECK_*`). If it cannot be known, they are accepted, as browsers
/// do: many certificates only say how to ask in a way that `crypt32` does not use.
pub fn check(chain: &[Vec<u8>], name: &str, ignored: u32, revocation: u32) -> u32 {
    const PATIENCE: u32 = 5_000;
    const UNKNOWN_REVOCATION: u32 = 0xF00;
    const TLS_POLICY: usize = 4;
    const SERVER: u32 = 2;
    const NO_CERTIFICATE: u32 = 0x800B_010A;
    let Some((store, server)) = open(chain) else {
        return NO_CERTIFICATE;
    };
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let wanted = Wanted {
        size: size_of::<Wanted>() as u32,
        timeout: PATIENCE,
        ..Wanted::default()
    };
    let tls = Tls {
        size: size_of::<Tls>() as u32,
        kind: SERVER,
        ignored,
        name: name.as_ptr(),
    };
    let parameters = Parameters {
        size: size_of::<Parameters>() as u32,
        flags: UNKNOWN_REVOCATION,
        extra: &tls,
    };
    let mut status = Status {
        size: size_of::<Status>() as u32,
        error: NO_CERTIFICATE,
        ..Status::default()
    };
    // SAFETY: everything lasts until the end, and what was opened is released.
    unsafe {
        let mut found = 0;
        let now = ptr::null();
        if CertGetCertificateChain(0, server, now, store, &wanted, revocation, 0, &mut found) != 0 {
            CertVerifyCertificateChainPolicy(TLS_POLICY, found, &parameters, &mut status);
            CertFreeCertificateChain(found);
        }
        CertFreeCertificateContext(server);
        CertCloseStore(store, 0);
    }
    status.error
}
