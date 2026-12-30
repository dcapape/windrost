//! The verification of a certificate: the chain up to a known root, with the signatures, the dates
//! and the usages, and then the name of the server.
//!
//! It is done by `webpki`, which stops at the first failure. Windows reports them all, and lets the
//! program forgive some: that is why, after a failure that can be forgiven, it is repeated without
//! looking at that, until it is known whether there was anything else.

use crate::certificate::{Certificate, Data};
use crate::revoked::{self, Answer, Search};
use crate::store::{self, Store};
use crate::{
    Bool, GetSystemTimeAsFileTime, Result, ansi, der, duplicate, error, finish, keys, release,
};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::date::UNITS_PER_SECOND;
use core::ptr;
use core::slice;
use core::time::Duration;
use rustls::pki_types::{CertificateDer, ServerName, TrustAnchor, UnixTime};
use webpki::{
    EndEntityCert, Error, ExtendedKeyUsageValidator, KeyPurposeId, KeyPurposeIdIter, KeyUsage,
    RequiredEkuNotFoundContext, VerifiedPath, anchor_from_trusted_cert,
};

/// What can go wrong: `CERT_TRUST_*`.
mod trust {
    pub const NOT_TIME_VALID: u32 = 0x1;
    pub const NOT_SIGNATURE_VALID: u32 = 0x8;
    pub const REVOKED: u32 = 0x4;
    pub const NOT_VALID_FOR_USAGE: u32 = 0x10;
    pub const UNTRUSTED_ROOT: u32 = 0x20;
    pub const REVOCATION_UNKNOWN: u32 = 0x40;
    pub const INVALID_EXTENSION: u32 = 0x100;
    pub const INVALID_BASIC_CONSTRAINTS: u32 = 0x400;
    pub const INVALID_NAME_CONSTRAINTS: u32 = 0x800;
    pub const PARTIAL_CHAIN: u32 = 0x1_0000;
    pub const OFFLINE_REVOCATION: u32 = 0x100_0000;
    pub const EXPLICIT_DISTRUST: u32 = 0x400_0000;
}

/// A failure, the code it gives when checking only the chain and when doing it for TLS, and with
/// which options a program forgives it: those of `CERT_CHAIN_POLICY_PARA` and those of TLS.
struct Policy {
    failure: u32,
    code: u32,
    tls_code: u32,
    forgiven_by: u32,
    forgiven_by_tls: u32,
}

const fn policy(failure: u32, codes: [u32; 2], forgiven_by: [u32; 2]) -> Policy {
    Policy {
        failure,
        code: codes[0],
        tls_code: codes[1],
        forgiven_by: forgiven_by[0],
        forgiven_by_tls: forgiven_by[1],
    }
}

/// In order of importance. Only the failures after which the rest has still been checked can be
/// forgiven.
const POLICIES: [Policy; 12] = [
    policy(trust::EXPLICIT_DISTRUST, [0x800B_0111; 2], [0, 0]),
    policy(trust::NOT_SIGNATURE_VALID, [0x8009_6004; 2], [0, 0]),
    // In TLS, whoever does not want to know about revocation does not want to know about this either.
    policy(trust::REVOKED, [0x8009_2010; 2], [0, 0x80]),
    policy(trust::UNTRUSTED_ROOT, [0x800B_0109; 2], [0x10, 0x100]),
    policy(trust::PARTIAL_CHAIN, [0x800B_010A, 0x800B_0109], [0, 0]),
    policy(
        trust::INVALID_BASIC_CONSTRAINTS,
        [0x8009_6019, 0x800B_0103],
        [0, 0],
    ),
    policy(trust::INVALID_EXTENSION, [0x800B_0105; 2], [0, 0]),
    policy(trust::INVALID_NAME_CONSTRAINTS, [0x800B_0114; 2], [0, 0]),
    policy(trust::NOT_VALID_FOR_USAGE, [0x800B_0110; 2], [0x20, 0x200]),
    policy(trust::NOT_TIME_VALID, [0x800B_0101; 2], [0x1, 0x2000]),
    // The options that forgive it depend on what was requested to be looked at.
    policy(trust::OFFLINE_REVOCATION, [0x8009_2013; 2], [0, 0x80]),
    policy(trust::REVOCATION_UNKNOWN, [0x8009_2012; 2], [0, 0x80]),
];
/// The certificate is not that server's, and the TLS option that forgives it.
const NAME_MISMATCH: (u32, u32) = (0x800B_010F, 0x1000);

const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";

/// `CERT_TRUST_STATUS`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Status {
    errors: u32,
    information: u32,
}

/// `CERT_CHAIN_ELEMENT`.
#[repr(C)]
struct Element {
    size: u32,
    certificate: *const Certificate,
    status: Status,
    revocation: u64,
    issuance_usage: u64,
    application_usage: u64,
    extended_error: u64,
}

/// `CERT_SIMPLE_CHAIN`.
#[repr(C)]
struct SimpleChain {
    size: u32,
    status: Status,
    count: u32,
    elements: *const *const Element,
    trust_list: u64,
    has_freshness: Bool,
    freshness: u32,
}

/// `CERT_CHAIN_CONTEXT`.
#[repr(C)]
struct Context {
    size: u32,
    status: Status,
    count: u32,
    chains: *const *const SimpleChain,
    lower_count: u32,
    lower: u64,
    has_freshness: Bool,
    freshness: u32,
    flags: u32,
    id: [u32; 4],
}

const _: () = assert!(
    size_of::<Element>() == 56 && size_of::<SimpleChain>() == 40 && size_of::<Context>() == 72
);

/// What is given to the program is `context`, which points to the other fields.
#[repr(C)]
pub struct Chain {
    context: Context,
    simple: SimpleChain,
    simple_pointer: *const SimpleChain,
    elements: Vec<Element>,
    element_pointers: Vec<*const Element>,
    _certificates: Vec<Arc<Certificate>>,
    /// What decides the verdict, where the program does not change it.
    certificate: Arc<Data>,
    errors: u32,
    /// With which options not knowing whether it has been revoked is forgiven.
    revocation_flags: u32,
}

/// The roots of a custom engine. Without them Mozilla's are used.
pub struct Engine {
    roots: Option<Arc<Store>>,
    /// Any certificate in `roots` is valid as a root, even if signed by another.
    any_root: bool,
    additional: Vec<Arc<Store>>,
}

/// Engines 0, 1 and 2 are the system's.
unsafe fn engine<'a>(engine: *const Engine) -> Option<&'a Engine> {
    // SAFETY: the caller gives one of those or the pointer from `Arc::into_raw`.
    (engine.addr() > 2).then(|| unsafe { &*engine })
}

/// The usages the certificate must have: all of them, or one is enough.
pub struct Usages {
    wanted: Vec<Vec<u8>>,
    any: bool,
}

/// How to find out whether they have been revoked.
#[derive(Clone, Copy)]
pub struct Revocation {
    pub search: Search,
    /// Also those in between, not only the first.
    pub whole: bool,
    /// When it was signed, if someone vouches for it: what was revoked later was still valid.
    pub signed: Option<i64>,
}

impl Usages {
    pub fn one(usage: &str) -> Self {
        Self {
            wanted: der::oid_from_text(usage).into_iter().collect(),
            any: false,
        }
    }

    /// Mozilla only vouches for its roots for TLS servers.
    fn only_servers(&self) -> bool {
        let server = der::oid_from_text(SERVER_AUTH);
        let is_server = |usage: &Vec<u8>| Some(usage) == server.as_ref();
        match self.any && !self.wanted.is_empty() {
            true => self.wanted.iter().any(is_server),
            false => self.wanted.iter().all(is_server),
        }
    }
}

impl ExtendedKeyUsageValidator for &Usages {
    fn validate(&self, present: KeyPurposeIdIter<'_, '_>) -> core::result::Result<(), Error> {
        let mut found = Vec::new();
        for usage in present {
            found.push(usage?);
        }
        let has = |usage: &Vec<u8>| found.contains(&KeyPurposeId::new(usage));
        let enough = match self.any {
            true => self.wanted.iter().any(has),
            false => self.wanted.iter().all(has),
        };
        // A certificate that does not state its usages is valid for all of them.
        if found.is_empty() || self.wanted.is_empty() || enough {
            return Ok(());
        }
        // The details, which nobody is going to read, are mandatory.
        let context = RequiredEkuNotFoundContext {
            required: KeyUsage::server_auth(),
            present: Vec::new(),
        };
        Err(Error::RequiredEkuNotFoundContext(context))
    }
}

/// What is needed to verify a certificate.
pub struct Request {
    pub certificate: Arc<Data>,
    /// Those that may be in between, in any order and even if there are extra ones.
    pub others: Vec<Arc<Data>>,
    /// If they are not Mozilla's.
    pub roots: Option<Vec<Arc<Data>>>,
    pub time: i64,
    pub revocation: Option<Revocation>,
}

/// The failures, and the certificates from the verified one to the root.
pub struct Outcome {
    pub errors: u32,
    pub path: Vec<Arc<Data>>,
}

impl Outcome {
    /// The code of the most important failure, or zero. Not knowing whether it has been revoked is
    /// not one.
    pub fn code(&self) -> u32 {
        const UNKNOWN: u32 = trust::REVOCATION_UNKNOWN | trust::OFFLINE_REVOCATION;
        let errors = self.errors & !UNKNOWN;
        let found = POLICIES.iter().find(|policy| errors & policy.failure != 0);
        found.map_or(0, |policy| policy.code)
    }
}

fn unix_time(units: i64) -> UnixTime {
    const TO_1970: i64 = 11_644_473_600;
    let seconds = units.div_euclid(UNITS_PER_SECOND) - TO_1970;
    UnixTime::since_unix_epoch(Duration::from_secs(seconds.max(0) as u64))
}

/// Those that are not understood do not serve as a root.
fn anchors<'a>(certificates: &'a [CertificateDer<'a>]) -> Vec<TrustAnchor<'a>> {
    let anchors = certificates.iter();
    anchors
        .filter_map(|der| anchor_from_trusted_cert(der).ok())
        .collect()
}

fn classify(error: &Error) -> u32 {
    match error {
        Error::CertExpired { .. } | Error::CertNotValidYet { .. } => trust::NOT_TIME_VALID,
        Error::RequiredEkuNotFoundContext(_) => trust::NOT_VALID_FOR_USAGE,
        Error::CertDistrusted => trust::EXPLICIT_DISTRUST,
        Error::InvalidSignatureForPublicKey
        | Error::SignatureAlgorithmMismatch
        | Error::UnsupportedSignatureAlgorithmContext(_)
        | Error::UnsupportedSignatureAlgorithmForPublicKeyContext(_) => trust::NOT_SIGNATURE_VALID,
        Error::CaUsedAsEndEntity | Error::EndEntityUsedAsCa | Error::PathLenConstraintViolated => {
            trust::INVALID_BASIC_CONSTRAINTS
        }
        Error::NameConstraintViolation | Error::MalformedNameConstraint => {
            trust::INVALID_NAME_CONSTRAINTS
        }
        Error::UnknownIssuer => trust::PARTIAL_CHAIN,
        // Formats it does not understand, including critical extensions. They cannot be forgiven:
        // `webpki` stops at them without having looked at the signatures.
        _ => trust::INVALID_EXTENSION,
    }
}

impl Request {
    /// Without failures only if the first check, the real one, goes well: repeating it with fewer
    /// requirements always leaves a record of why.
    pub fn check(&self, usages: &Usages) -> Outcome {
        let mut outcome = self.verify(usages);
        if outcome.path.is_empty() {
            outcome.path.push(self.certificate.clone());
            // Without a path it is not known who to ask.
            if self.revocation.is_some() {
                outcome.errors |= trust::REVOCATION_UNKNOWN;
            }
        }
        outcome
    }

    /// Without a path if none has been found.
    fn verify(&self, usages: &Usages) -> Outcome {
        let alone = |errors| Outcome {
            errors,
            path: Vec::new(),
        };
        let der = self.certificate.der();
        let certificate = match EndEntityCert::try_from(&der) {
            Ok(certificate) => certificate,
            Err(error) => return alone(classify(&error)),
        };
        let others: Vec<_> = self.others.iter().map(|other| other.der()).collect();
        let own: Option<Vec<_>> = self
            .roots
            .as_ref()
            .map(|roots| roots.iter().map(|root| root.der()).collect());
        let own = own.as_deref().map(anchors);
        let everything = || core::iter::once(&self.certificate).chain(&self.others);
        // Signed by themselves: they would be the root, but nobody vouches for them.
        let unknown: Vec<_> = everything()
            .filter(|data| data.is_self_issued())
            .map(|data| data.der())
            .collect();
        let unknown = anchors(&unknown);

        let algorithms = rustls_rustcrypto::provider().signature_verification_algorithms;
        let mut errors = 0;
        if own.is_none() && !usages.only_servers() {
            errors |= trust::NOT_VALID_FOR_USAGE;
        }
        let mut roots = own.as_deref().unwrap_or(webpki_roots::TLS_SERVER_ROOTS);
        let mut time = self.time;
        let mut other_times = everything().map(|data| data.not_before());
        let no_usages = Usages {
            wanted: Vec::new(),
            any: false,
        };
        let mut wanted = usages;
        loop {
            let result = certificate.verify_for_usage(
                algorithms.all,
                roots,
                &others,
                unix_time(time),
                wanted,
                None,
                None,
            );
            let error = match result {
                Ok(path) => {
                    errors |= self.revocation(&path, errors);
                    let path = self.path(&path);
                    return Outcome { errors, path };
                }
                // `webpki` does not go past here with an authority that is its own root.
                Err(Error::CaUsedAsEndEntity) if self.certificate.is_self_issued() => {
                    let root = self.roots.iter().flatten().any(|root| root.der() == der);
                    let unknown = if root { 0 } else { trust::UNTRUSTED_ROOT };
                    return alone(errors | trust::INVALID_BASIC_CONSTRAINTS | unknown);
                }
                Err(error) => classify(&error),
            };
            match error {
                trust::NOT_TIME_VALID => match other_times.next() {
                    // If they were ever all valid at once, it was at the start of one of them.
                    Some(other) => time = other,
                    None => return alone(errors | error | trust::PARTIAL_CHAIN),
                },
                trust::NOT_VALID_FOR_USAGE if !ptr::eq(wanted, &no_usages) => wanted = &no_usages,
                trust::PARTIAL_CHAIN if errors & trust::UNTRUSTED_ROOT == 0 => {
                    errors |= trust::UNTRUSTED_ROOT;
                    roots = &unknown;
                    continue;
                }
                trust::PARTIAL_CHAIN => return alone(errors & !trust::UNTRUSTED_ROOT | error),
                _ => return alone(errors | error),
            }
            errors |= error;
        }
    }

    /// Whether any of those that lead to the root has been revoked. The root is not looked at:
    /// nobody is above it to say so.
    fn revocation(&self, path: &VerifiedPath, errors: u32) -> u32 {
        let Some(Revocation {
            search,
            whole,
            signed,
        }) = self.revocation
        else {
            return 0;
        };
        // The addresses are not to be trusted if it is not known who has written them.
        if errors & trust::UNTRUSTED_ROOT != 0 {
            return trust::REVOCATION_UNKNOWN;
        }
        let mut path_data = Vec::from([self.certificate.clone()]);
        for certificate in path.intermediate_certificates() {
            let der = certificate.der();
            let Some(data) = self.others.iter().find(|data| data.der() == der) else {
                return trust::REVOCATION_UNKNOWN;
            };
            path_data.push(data.clone());
        }
        let count = if whole { path_data.len() } else { 1 };
        let mut found = 0;
        for (index, data) in path_data.iter().enumerate().take(count) {
            let key = match path_data.get(index + 1) {
                Some(issuer) if !revoked::signs_lists(issuer) => Err(0),
                Some(issuer) => keys::of(issuer),
                None => keys::of_anchor(&path.anchor().subject_public_key_info),
            };
            let answer = match key {
                Ok(key) => revoked::ask(data, &key, index > 0, &search),
                Err(_) => Answer::Unknown,
            };
            found |= match answer {
                Answer::Good => 0,
                Answer::Revoked(since, _) if signed.is_some_and(|signed| signed < since) => 0,
                Answer::Revoked(..) => trust::REVOKED,
                Answer::Unknown => trust::REVOCATION_UNKNOWN,
                Answer::Offline => trust::REVOCATION_UNKNOWN | trust::OFFLINE_REVOCATION,
            };
        }
        found
    }

    /// The root is only there if someone has it: there is no certificate for Mozilla's.
    fn path(&self, path: &VerifiedPath) -> Vec<Arc<Data>> {
        let known = || self.others.iter().chain(self.roots.iter().flatten());
        let mut found = Vec::from([self.certificate.clone()]);
        for certificate in path.intermediate_certificates() {
            found.extend(
                known()
                    .find(|data| data.der() == certificate.der())
                    .cloned(),
            );
        }
        let anchor = path.anchor();
        let root = known().find(|data| {
            anchor_from_trusted_cert(&data.der()).is_ok_and(|root| {
                root.subject == anchor.subject
                    && root.subject_public_key_info == anchor.subject_public_key_info
            })
        });
        // A certificate that signs itself is the whole chain.
        let root = root.filter(|root| root.der() != self.certificate.der());
        found.extend(root.cloned());
        found
    }
}

// SAFETY: the pointers point to its own memory, which nobody changes once created.
unsafe impl Send for Chain {}
unsafe impl Sync for Chain {}

impl Chain {
    /// The first one, which is the one being asked about.
    pub fn certificate(&self) -> &Data {
        &self.certificate
    }

    fn new(request: Request, usages: &Usages, revocation_flags: u32) -> Arc<Self> {
        const SELF_SIGNED: u32 = 0x8;
        let outcome = request.check(usages);
        let status = |errors| Status {
            errors,
            information: 0,
        };
        let certificates: Vec<_> = outcome
            .path
            .into_iter()
            .map(|data| Certificate::new(data, None))
            .collect();
        let element = |(index, certificate): (usize, &Arc<Certificate>)| Element {
            size: size_of::<Element>() as u32,
            certificate: Arc::as_ptr(certificate),
            // It is not known which one each failure belongs to: they are all recorded on the
            // first.
            status: Status {
                errors: if index == 0 { outcome.errors } else { 0 },
                information: match certificate.data.is_self_issued() {
                    true => SELF_SIGNED,
                    false => 0,
                },
            },
            revocation: 0,
            issuance_usage: 0,
            application_usage: 0,
            extended_error: 0,
        };
        let elements: Vec<_> = certificates.iter().enumerate().map(element).collect();
        let element_pointers: Vec<_> = elements.iter().map(ptr::from_ref).collect();
        let mut chain = Arc::new(Self {
            context: Context {
                size: size_of::<Context>() as u32,
                status: status(outcome.errors),
                count: 1,
                chains: ptr::null(),
                lower_count: 0,
                lower: 0,
                has_freshness: 0,
                freshness: 0,
                flags: 0,
                id: [0; 4],
            },
            simple: SimpleChain {
                size: size_of::<SimpleChain>() as u32,
                status: status(outcome.errors),
                count: elements.len() as u32,
                elements: element_pointers.as_ptr(),
                trust_list: 0,
                has_freshness: 0,
                freshness: 0,
            },
            simple_pointer: ptr::null(),
            elements,
            element_pointers,
            _certificates: certificates,
            certificate: request.certificate,
            errors: outcome.errors,
            revocation_flags,
        });
        // It no longer moves: it can point to itself.
        if let Some(chain) = Arc::get_mut(&mut chain) {
            chain.simple_pointer = &chain.simple;
            chain.context.chains = &chain.simple_pointer;
        }
        chain
    }

    /// The code Windows gives, or zero if everything is fine.
    fn verdict(&self, flags: u32, tls: Option<&Tls>) -> u32 {
        let tls_flags = tls.map_or(0, |tls| tls.flags);
        for policy in POLICIES {
            let forgiven_by = match policy.failure {
                trust::REVOCATION_UNKNOWN | trust::OFFLINE_REVOCATION => self.revocation_flags,
                _ => policy.forgiven_by,
            };
            let forgiven = forgiven_by != 0 && flags & forgiven_by == forgiven_by
                || tls_flags & policy.forgiven_by_tls != 0;
            if self.errors & policy.failure != 0 && !forgiven {
                return match tls {
                    Some(_) => policy.tls_code,
                    None => policy.code,
                };
            }
        }
        let (code, forgiven_by) = NAME_MISMATCH;
        match tls {
            Some(tls) if tls_flags & forgiven_by == 0 && !self.is_for(tls) => code,
            _ => 0,
        }
    }

    fn is_for(&self, tls: &Tls) -> bool {
        // A client has no name to check, and the program may not give it.
        let Some(server) = tls.server.as_ref().filter(|_| !tls.is_client) else {
            return true;
        };
        let der = self.certificate.der();
        let (Ok(server), Ok(certificate)) = (
            ServerName::try_from(server.as_str()),
            EndEntityCert::try_from(&der),
        ) else {
            return false;
        };
        certificate
            .verify_is_valid_for_subject_name(&server)
            .is_ok()
    }
}

/// `SSL_EXTRA_CERT_CHAIN_POLICY_PARA`, already read.
struct Tls {
    is_client: bool,
    flags: u32,
    server: Option<String>,
}

/// The structure just as the program gives it.
#[repr(C)]
#[derive(Clone, Copy)]
struct TlsParameters {
    size: u32,
    kind: u32,
    flags: u32,
    server: *const u16,
}

impl Tls {
    unsafe fn read(parameters: *const TlsParameters) -> Self {
        const CLIENT: u32 = 1;
        if parameters.is_null() {
            return Self {
                is_client: false,
                flags: 0,
                server: None,
            };
        }
        // SAFETY: the caller guarantees it.
        let (parameters, server) = unsafe {
            let parameters = parameters.read_unaligned();
            let units = (0..).map(|i| parameters.server.add(i).read_unaligned());
            let units = units.take_while(|&unit| unit != 0);
            let server = (!parameters.server.is_null()).then(|| {
                char::decode_utf16(units)
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect()
            });
            (parameters, server)
        };
        Self {
            is_client: parameters.kind == CLIENT,
            flags: parameters.flags,
            server,
        }
    }
}

/// `CERT_CHAIN_POLICY_PARA`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PolicyParameters {
    size: u32,
    flags: u32,
    extra: *const TlsParameters,
}

/// `CERT_CHAIN_POLICY_STATUS`.
#[repr(C)]
pub struct PolicyStatus {
    size: u32,
    error: u32,
    chain: i32,
    element: i32,
    extra: u64,
}

/// `CERT_ENHKEY_USAGE`.
#[repr(C)]
#[derive(Clone, Copy)]
struct UsageList {
    count: u32,
    usages: *const *const u8,
}

/// `CERT_USAGE_MATCH`.
#[repr(C)]
#[derive(Clone, Copy)]
struct UsageMatch {
    kind: u32,
    list: UsageList,
}

/// `CERT_CHAIN_PARA`, without what is not used.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChainParameters {
    size: u32,
    usage: UsageMatch,
    issuance: UsageMatch,
    timeout: u32,
    check_freshness: Bool,
    freshness: u32,
    cache_time: u64,
}

/// `CERT_CHAIN_ENGINE_CONFIG`. Old versions end before `exclusive_root`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EngineConfig {
    size: u32,
    restricted: [*const Store; 3],
    additional_count: u32,
    additional: *const *const Store,
    flags: u32,
    timeout: u32,
    cached: u32,
    cycle: u32,
    exclusive_root: *const Store,
    exclusive_people: *const Store,
    exclusive_flags: u32,
}

const _: () = {
    assert!(size_of::<EngineConfig>() == 88 && size_of::<ChainParameters>() == 80);
    assert!(size_of::<TlsParameters>() == 24 && size_of::<PolicyStatus>() == 24);
};

/// Copies a structure of which the program says how much it has filled in; the rest, zeros.
pub unsafe fn read_sized<T: Copy>(source: *const T) -> T {
    // SAFETY: the caller guarantees the size, which goes at the beginning, and that `T` allows
    // zeros in all its fields.
    unsafe {
        let mut value = core::mem::MaybeUninit::<T>::zeroed();
        let size = source.cast::<u32>().read_unaligned() as usize;
        let size = size.min(size_of::<T>());
        ptr::copy_nonoverlapping(source.cast::<u8>(), value.as_mut_ptr().cast(), size);
        value.assume_init()
    }
}

unsafe fn read_usages(parameters: *const ChainParameters) -> Result<Usages> {
    const OR: u32 = 1;
    let mut usages = Usages {
        wanted: Vec::new(),
        any: false,
    };
    if parameters.is_null() {
        return Ok(usages);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let ChainParameters {
            usage, issuance, ..
        } = read_sized(parameters);
        // The policies it was issued with are not checked, and keeping quiet about it is not
        // acceptable.
        if issuance.list.count > 0 {
            return Err(error::NOT_SUPPORTED);
        }
        usages.any = usage.kind == OR;
        if usage.list.count > 0 {
            for &text in slice::from_raw_parts(usage.list.usages, usage.list.count as usize) {
                let text = core::str::from_utf8(ansi(text)).ok();
                let oid = text.and_then(der::oid_from_text);
                usages.wanted.push(oid.ok_or(error::INVALID_ARGUMENT)?);
            }
        }
    }
    Ok(usages)
}

/// Which options forgive not knowing whether it has been revoked, depending on what was requested
/// to be looked at.
fn revocation_flags(flags: u32) -> u32 {
    const END_CERTIFICATE: u32 = 0x1000_0000;
    const CHAIN: u32 = 0x2000_0000;
    const CHAIN_EXCEPT_ROOT: u32 = 0x4000_0000;
    const IGNORE_END: u32 = 0x100;
    const IGNORE_AUTHORITIES: u32 = 0x400;
    const IGNORE_ROOT: u32 = 0x800;
    match flags {
        _ if flags & CHAIN != 0 => IGNORE_END | IGNORE_AUTHORITIES | IGNORE_ROOT,
        _ if flags & CHAIN_EXCEPT_ROOT != 0 => IGNORE_END | IGNORE_AUTHORITIES,
        _ if flags & END_CERTIFICATE != 0 => IGNORE_END,
        _ => 0,
    }
}

/// Whether to look at it, and how.
fn revocation(flags: u32, timeout: u32, time: i64) -> Option<Revocation> {
    const ONLY_END: u32 = 0x100;
    const ONLY_STORED: u32 = 0x8000_0000;
    /// The date given is the one on which it was signed.
    const IS_SIGNATURE: u32 = 0x200;
    let asked = revocation_flags(flags);
    (asked != 0).then(|| Revocation {
        search: Search::new(flags & ONLY_STORED != 0, timeout),
        whole: asked != ONLY_END,
        signed: (flags & IS_SIGNATURE != 0).then_some(time),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetCertificateChain(
    engine_handle: *const Engine,
    certificate: *const Certificate,
    time: *const i64,
    additional: *const Store,
    parameters: *const ChainParameters,
    flags: u32,
    _reserved: u64,
    target: *mut *const Chain,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let result = unsafe {
        let Some(certificate) = certificate.as_ref().filter(|_| !target.is_null()) else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        target.write(ptr::null());
        let mut now = 0;
        match time.is_null() {
            true => GetSystemTimeAsFileTime(&mut now),
            false => now = time.read_unaligned() as u64,
        }
        let engine = engine(engine_handle);
        let mut others = Vec::new();
        if let Some(store) = store::borrow(additional) {
            others = store.certificates();
        }
        for store in engine.iter().flat_map(|engine| &engine.additional) {
            others.extend(store.certificates());
        }
        let roots = engine.and_then(|engine| {
            let mut roots = engine.roots.as_ref()?.certificates();
            roots.retain(|root| engine.any_root || root.is_self_issued());
            Some(roots)
        });
        let timeout = match parameters.is_null() {
            true => 0,
            false => read_sized(parameters).timeout,
        };
        read_usages(parameters).map(|usages| {
            let request = Request {
                certificate: certificate.data.clone(),
                others,
                roots,
                time: now as i64,
                revocation: revocation(flags, timeout, now as i64),
            };
            let chain = Chain::new(request, &usages, revocation_flags(flags));
            target.write(Arc::into_raw(chain));
        })
    };
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateCertificateChain(chain: *const Chain) -> *const Chain {
    // SAFETY: the caller guarantees it.
    unsafe { duplicate(chain) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateChain(chain: *const Chain) {
    // SAFETY: the caller guarantees it.
    unsafe { release(chain) }
}

/// Decides whether the chain is valid for something in particular. It only fails if it does not
/// know how to decide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyCertificateChainPolicy(
    policy: *const u8,
    chain: *const Chain,
    parameters: *const PolicyParameters,
    status: *mut PolicyStatus,
) -> Bool {
    const BASE: usize = 1;
    const TLS: usize = 4;
    let kind = policy.addr();
    if !matches!(kind, BASE | TLS) {
        return finish(Err(error::FILE_NOT_FOUND));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let (Some(chain), Some(status)) = (chain.as_ref(), status.as_mut()) else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let (flags, extra) = match parameters.is_null() {
            true => (0, ptr::null()),
            false => {
                let parameters = read_sized(parameters);
                (parameters.flags, parameters.extra)
            }
        };
        let tls = (kind == TLS).then(|| Tls::read(extra));
        status.error = chain.verdict(flags, tls.as_ref());
        // Which certificate is to blame is not known.
        (status.chain, status.element) = match status.error {
            0 => (0, 0),
            _ => (-1, -1),
        };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateCertificateChainEngine(
    config: *const EngineConfig,
    target: *mut *const Engine,
) -> Bool {
    const ENABLE_CA: u32 = 1;
    if config.is_null() || target.is_null() {
        return finish(Err(error::INVALID_ARGUMENT));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let config = read_sized(config);
        // Restricting the system's roots is not supported, and keeping quiet about it is not
        // acceptable.
        if config.restricted.iter().any(|store| !store.is_null()) {
            return finish(Err(error::NOT_SUPPORTED));
        }
        let keep = |store| store::borrow(store).map(|store| (*store).clone());
        let additional = match config.additional_count {
            0 => &[],
            count => slice::from_raw_parts(config.additional, count as usize),
        };
        let engine = Engine {
            roots: keep(config.exclusive_root),
            any_root: config.exclusive_flags & ENABLE_CA != 0,
            additional: additional.iter().filter_map(|&store| keep(store)).collect(),
        };
        target.write(Arc::into_raw(Arc::new(engine)));
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateChainEngine(handle: *const Engine) {
    // SAFETY: the caller guarantees it. The system's are not freed.
    unsafe {
        if engine(handle).is_some() {
            release(handle);
        }
    }
}

/// `CERT_CHAIN_FIND_BY_ISSUER_PARA`, as far as it is looked at.
#[repr(C)]
pub struct ByIssuer {
    size: u32,
    usage: *const u8,
    key: u32,
    flags: u32,
    count: u32,
    issuers: *const crate::Blob,
}

/// The chains of the certificates with a key that one of those authorities vouches for: what a
/// program can present itself to a server with.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindChainInStore(
    store: *const Store,
    _encoding: u32,
    _flags: u32,
    kind: u32,
    wanted: *const ByIssuer,
    previous: *const Chain,
) -> *const Chain {
    const BY_ISSUER: u32 = 1;
    // SAFETY: the caller guarantees it.
    unsafe {
        let last = previous.as_ref().map(|chain| chain.certificate.clone());
        crate::release(previous);
        let (Some(store), BY_ISSUER) = (store::borrow(store), kind) else {
            finish(Err(error::INVALID_ARGUMENT));
            return ptr::null();
        };
        let mut list = store.certificates();
        if let Some(last) = last
            && let Some(at) = list.iter().position(|one| Arc::ptr_eq(one, &last))
        {
            list.drain(..=at);
        }
        let issuers = match wanted.as_ref() {
            Some(wanted) => crate::fields::names(wanted.count, wanted.issuers),
            None => Vec::new(),
        };
        for data in list {
            if !crate::property::has_key(&data) {
                continue;
            }
            let one = Certificate::new(data, None);
            let mut chain = ptr::null();
            let given = Arc::as_ptr(&one);
            CertGetCertificateChain(
                ptr::null(),
                given,
                ptr::null(),
                &**store,
                ptr::null(),
                0,
                0,
                &mut chain,
            );
            let Some(found) = chain.as_ref() else {
                continue;
            };
            let known = found
                .elements
                .iter()
                .map(|element| &(*element.certificate).data);
            let avowed = |data: &Arc<Data>| issuers.iter().any(|name| name == data.issuer());
            if issuers.is_empty() || known.into_iter().any(avowed) {
                return chain;
            }
            crate::release(chain);
        }
    }
    finish(Err(error::NOT_FOUND));
    ptr::null()
}
