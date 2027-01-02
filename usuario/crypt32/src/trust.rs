//! `WinVerifyTrust`, from `wintrust.dll`: whether a program is signed, has not been touched since
//! and whoever signed it is to be trusted, which `publisher.rs` decides.

use crate::certificate::{Certificate, Data as Known, Info};
use crate::chain::Revocation;
use crate::der::{self, Reader};
use crate::layout::Layout;
use crate::message::{put_signer, reversed};
use crate::publisher::{self, FOR_DRIVERS, FOR_PROGRAMS, Verdict};
use crate::revoked::Search;
use crate::signed::{Algorithm, Signed, embedded, unsigned_parts};
use crate::{Bool, GetSystemTimeAsFileTime, SetLastError, error, file, finish, hash};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;

const OK: u32 = 0;
const UNKNOWN_PROVIDER: u32 = 0x800B_0001;
const UNKNOWN_FORM: u32 = 0x800B_0003;
const NO_SIGNATURE: u32 = 0x800B_0100;
const NOT_TRUSTED: u32 = 0x800B_0004;
const BAD_DIGEST: u32 = 0x8009_6010;
const FILE_ERROR: u32 = 0x8009_2003;
const INVALID_ARGUMENT: u32 = 0x8007_0057;

/// `WINTRUST_FILE_INFO`.
#[repr(C)]
struct File {
    size: u32,
    path: *const u16,
}

/// `WINTRUST_CATALOG_INFO`: a file that is not signed itself, but is in a signed list.
#[repr(C)]
struct Listed {
    size: u32,
    version: u32,
    catalog: *const u16,
    tag: *const u16,
    path: *const u16,
}

/// `WINTRUST_DATA`, as far as it is looked at.
#[repr(C)]
pub struct Data {
    size: u32,
    policy: u64,
    subject: u64,
    window_choice: u32,
    revocation: u32,
    kind: u32,
    /// What it points to depends on `kind`.
    file: *const File,
    action: u32,
    /// What has been found, for asking about it later.
    state: *mut State,
    url: u64,
    flags: u32,
}

/// `CRYPT_PROVIDER_CERT`.
#[repr(C)]
pub struct Link {
    size: u32,
    certificate: *const Certificate,
    commercial: Bool,
    trusted_root: Bool,
    self_signed: Bool,
    test: Bool,
    revoked: u32,
    confidence: u32,
    error: u32,
    trust_list: u64,
    is_list_signer: Bool,
    list: u64,
    list_error: u32,
    is_cyclic: Bool,
    element: u64,
}

/// `CRYPT_PROVIDER_SGNR`.
#[repr(C)]
pub struct Signature {
    size: u32,
    when: [u32; 2],
    count: u32,
    chain: *const Link,
    kind: u32,
    signer: *const u8,
    error: u32,
    counter_count: u32,
    counters: u64,
    context: u64,
}

/// `CRYPT_PROVIDER_DATA`.
#[repr(C)]
pub struct State {
    size: u32,
    data: u64,
    opened: Bool,
    window: u64,
    action: u64,
    provider: u64,
    error: u32,
    settings: [u32; 2],
    functions: u64,
    step_count: u32,
    steps: u64,
    store_count: u32,
    stores: u64,
    encoding: u32,
    message: u64,
    signer_count: u32,
    signers: *const Signature,
    private_count: u32,
    private: u64,
    subject_kind: u32,
    subject: u64,
    usage: u64,
    recall: Bool,
    system_time: [u32; 2],
    list_usage: u64,
    flags: u32,
    final_error: u32,
    requested: u64,
    publisher_settings: u32,
    window_flags: u32,
    signature_state: u64,
    signature_settings: u64,
    /// From here on, what is only for this DLL.
    own: Own,
}

/// What the others point to.
struct Own {
    signature: Option<Box<Signature>>,
    _chain: Vec<Link>,
    _certificates: Vec<Arc<Certificate>>,
    _signer: Vec<u64>,
}

const _: () = {
    assert!(size_of::<Link>() == 88 && size_of::<Signature>() == 64);
    assert!(core::mem::offset_of!(State, own) == 240);
    assert!(core::mem::offset_of!(Data, state) == 56 && core::mem::offset_of!(Data, flags) == 72);
};

impl State {
    /// With the signer and the certificates that lead to whoever vouches for it.
    fn new(message: Option<&[u8]>, verdict: &Verdict) -> Box<Self> {
        let error = verdict.error;
        let found = message.and_then(|message| Self::signer(message, verdict));
        let (signature, chain, certificates, signer) = match found {
            Some((signature, chain, certificates, signer)) => {
                (Some(signature), chain, certificates, signer)
            }
            None => (None, Vec::new(), Vec::new(), Vec::new()),
        };
        let own = Own {
            signature,
            _chain: chain,
            _certificates: certificates,
            _signer: signer,
        };
        Box::new(Self {
            size: core::mem::offset_of!(Self, own) as u32,
            data: 0,
            opened: 0,
            window: 0,
            action: 0,
            provider: 0,
            error,
            settings: [0; 2],
            functions: 0,
            step_count: 0,
            steps: 0,
            store_count: 0,
            stores: 0,
            encoding: 0x1_0001,
            message: 0,
            signer_count: own.signature.is_some() as u32,
            signers: own.signature.as_deref().map_or(ptr::null(), ptr::from_ref),
            private_count: 0,
            private: 0,
            subject_kind: 1,
            subject: 0,
            usage: 0,
            recall: 0,
            system_time: [0; 2],
            list_usage: 0,
            flags: 0,
            final_error: error,
            requested: 0,
            publisher_settings: 0,
            window_flags: 0,
            signature_state: 0,
            signature_settings: 0,
            own,
        })
    }

    #[allow(clippy::type_complexity)]
    fn signer(
        message: &[u8],
        verdict: &Verdict,
    ) -> Option<(Box<Signature>, Vec<Link>, Vec<Arc<Certificate>>, Vec<u64>)> {
        const LONGEST: usize = 10;
        let signed = Signed::parse(message)?;
        let signer = signed.signers.first()?;
        let known = signed
            .certificates
            .iter()
            .filter_map(|der| Known::parse(der));
        let known: Vec<Arc<Known>> = known.collect();
        let serial = reversed(signer.serial);
        let first = known
            .iter()
            .find(|one| one.is_of(&signer.issuer, &serial))?;
        let mut path = Vec::from([first.clone()]);
        while let Some(last) = path.last().filter(|last| !last.is_self_issued())
            && path.len() < LONGEST
            && let Some(next) = known.iter().find(|one| one.subject() == last.issuer())
        {
            path.push(next.clone());
        }
        // The real one, if it has been found.
        if verdict.path.len() > 1 {
            path.clone_from(&verdict.path);
        }
        let last = path.len() - 1;
        let certificates: Vec<_> = path
            .into_iter()
            .map(|data| Certificate::new(data, None))
            .collect();
        let links = certificates
            .iter()
            .enumerate()
            .map(|(index, certificate)| Link {
                size: size_of::<Link>() as u32,
                certificate: Arc::as_ptr(certificate),
                commercial: 0,
                trusted_root: (verdict.error == OK && index == last) as Bool,
                self_signed: certificate.data.is_self_issued() as Bool,
                test: 0,
                revoked: 0,
                confidence: 0,
                error: 0,
                trust_list: 0,
                is_list_signer: 0,
                list: 0,
                list_error: 0,
                is_cyclic: 0,
                element: 0,
            });
        let links: Vec<Link> = links.collect();
        // `CMSG_SIGNER_INFO`, in an aligned block that does not move.
        let mut layout = Layout::default();
        put_signer(&mut layout, signer);
        let mut block = alloc::vec![0u64; layout.size().div_ceil(8)];
        let bytes = layout.place(block.as_mut_ptr().cast());
        // SAFETY: the block is at least as long.
        unsafe {
            let target: *mut u8 = block.as_mut_ptr().cast();
            target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
        let mut now = 0;
        // SAFETY: it writes a number.
        unsafe { GetSystemTimeAsFileTime(&mut now) };
        let now = verdict.signed.map_or(now, |signed| signed as u64);
        let signature = Box::new(Signature {
            size: size_of::<Signature>() as u32,
            when: [now as u32, (now >> 32) as u32],
            count: links.len() as u32,
            chain: links.as_ptr(),
            kind: 0,
            signer: block.as_ptr().cast(),
            error: verdict.error,
            counter_count: 0,
            counters: 0,
            context: 0,
        });
        Some((signature, links, certificates, block))
    }
}

/// What the signature says has to be compared: `SpcIndirectDataContent` ends with the algorithm and
/// the hash of the file.
fn expected(content: &[u8]) -> Option<(u32, &[u8])> {
    let mut fields = Reader(Reader(content).expect(der::SEQUENCE)?.content);
    fields.expect(der::SEQUENCE)?;
    let mut digest = Reader(fields.expect(der::SEQUENCE)?.content);
    let algorithm = Algorithm::parse(digest.expect(der::SEQUENCE)?.content)?;
    let algorithm = hash::from_oid(&der::oid_to_text(algorithm.id)?)?;
    Some((algorithm, digest.expect(der::OCTET_STRING)?.content))
}

/// How the program wants it to be checked.
struct Wishes {
    revocation: Option<Revocation>,
    /// The date of the signature does not extend the life of the certificate.
    expires: bool,
    /// Which roots count, as `publisher` names them.
    uses: u8,
}

impl Wishes {
    unsafe fn read(data: *const Data, uses: u8) -> Self {
        const WHOLE_CHAIN: u32 = 1;
        const CHECK_NONE: u32 = 0x10;
        const CHECK_END: u32 = 0x20;
        const CHECK_CHAIN: u32 = 0x40 | 0x80;
        const LIFETIME_SIGNING: u32 = 0x800;
        const ONLY_STORED: u32 = 0x1000;
        // SAFETY: the caller guarantees it. Old versions end before the flags.
        let (choice, flags) = unsafe {
            let is_long = (*data).size as usize >= core::mem::offset_of!(Data, flags) + 4;
            let flags = if is_long { (*data).flags } else { 0 };
            ((*data).revocation, flags)
        };
        let whole = choice == WHOLE_CHAIN || flags & CHECK_CHAIN != 0;
        let wanted = flags & CHECK_NONE == 0 && (whole || flags & CHECK_END != 0);
        Self {
            revocation: wanted.then(|| Revocation {
                search: Search::new(flags & ONLY_STORED != 0, 0),
                whole,
                signed: None,
            }),
            expires: flags & LIFETIME_SIGNING != 0,
            uses,
        }
    }
}

/// The verdict and, if there is a signature, the message it is about.
fn check<'a>(file: &'a [u8], wishes: &Wishes) -> (Verdict, Option<&'a [u8]>) {
    let alone = |error| Verdict {
        error,
        path: Vec::new(),
        signed: None,
    };
    let Some(program) = embedded(file) else {
        return (alone(UNKNOWN_FORM), None);
    };
    let Some(program) = program else {
        return (alone(NO_SIGNATURE), None);
    };
    let Some(message) = Signed::parse(program.message) else {
        return (alone(NO_SIGNATURE), None);
    };
    let first = check_message(&message, &program.hashed, wishes);
    if first.error == OK {
        return (first, Some(program.message));
    }
    // The others, which are usually there because the first one is for old Windows.
    for other in nested(&message) {
        if let Some(message) = Signed::parse(other) {
            let verdict = check_message(&message, &program.hashed, wishes);
            if verdict.error == OK {
                return (verdict, Some(other));
            }
        }
    }
    let whole = (first.error != NO_SIGNATURE).then_some(program.message);
    (first, whole)
}

/// The signatures that go inside another one, outside what it signs.
fn nested<'a>(message: &Signed<'a>) -> Vec<&'a [u8]> {
    const NESTED: &str = "1.3.6.1.4.1.311.2.4.1\0";
    let Some(signer) = message.signers.first() else {
        return Vec::new();
    };
    let ours = |id: &[u8]| der::oid_to_text(id).as_deref() == Some(NESTED);
    let lists = signer.unsigned.iter().filter(|one| ours(one.id));
    lists.flat_map(|one| one.values.iter().copied()).collect()
}

/// Each file of a catalog, with what it is hashed with. It is a `CertificateTrustList`, and the hash is
/// among the attributes of each one, as that of a program that signs itself.
fn listed<'a>(catalog: &'a [u8]) -> Option<Vec<(u32, &'a [u8])>> {
    const HASH: &str = "1.3.6.1.4.1.311.2.1.4\0";
    let mut fields = Reader(Reader(catalog).expect(der::SEQUENCE)?.content);
    fields.optional(der::INTEGER);
    // What it is for, its name, its number, its dates, and what its names are made with.
    fields.expect(der::SEQUENCE)?;
    fields.optional(der::OCTET_STRING);
    fields.optional(der::INTEGER);
    for _ in 0..2 {
        fields.optional(der::UTC_TIME);
        fields.optional(der::GENERALIZED_TIME);
    }
    fields.expect(der::SEQUENCE)?;
    let files = der::elements(fields.expect(der::SEQUENCE)?.content);
    let hash = |file: der::Item<'a>| {
        let mut file = Reader(file.content);
        file.expect(der::OCTET_STRING)?;
        der::elements(file.expect(der::SET)?.content).find_map(|one| {
            let mut one = Reader(one.content);
            let name = der::oid_to_text(one.expect(der::OID)?.content)?;
            (name == HASH).then(|| expected(one.expect(der::SET)?.content))?
        })
    };
    Some(files.filter_map(hash).collect())
}

/// The same as `check`, for a file that is in a catalog.
fn check_listed<'a>(
    file: &[u8],
    catalog: &'a [u8],
    wishes: &Wishes,
) -> (Verdict, Option<&'a [u8]>) {
    const LIST: &str = "1.3.6.1.4.1.311.10.1\0";
    let refused = |error| Verdict {
        error,
        path: Vec::new(),
        signed: None,
    };
    let list = || {
        let message = Signed::parse(catalog)?;
        let is_list = der::oid_to_text(message.kind).as_deref() == Some(LIST);
        let files = listed(message.payload()).filter(|_| is_list)?;
        Some((message, files))
    };
    let Some((message, files)) = list() else {
        return (refused(NO_SIGNATURE), None);
    };
    let program = embedded(file);
    let parts: Vec<&[u8]> = match &program {
        Some(Some(program)) => program.hashed.to_vec(),
        Some(None) => unsigned_parts(file).to_vec(),
        None => Vec::from([file]),
    };
    // Those of MD5 and SHA-1 could be those of another file.
    let is_safe = |algorithm| !matches!(algorithm, hash::MD5 | hash::SHA1);
    let mut safe = files.iter().filter(|one| is_safe(one.0));
    let mut known: Vec<(u32, Vec<u8>)> = Vec::new();
    let is_there = safe.any(|&(algorithm, digest)| {
        if !known.iter().any(|one| one.0 == algorithm) {
            known.push((algorithm, hash::of(algorithm, &parts)));
        }
        known
            .iter()
            .any(|one| one.0 == algorithm && one.1 == digest)
    });
    if !is_there {
        return (refused(NO_SIGNATURE), None);
    }
    let verdict = publisher::check(&message, wishes.revocation, wishes.expires, wishes.uses);
    (verdict, Some(catalog))
}

fn check_message(message: &Signed, parts: &[&[u8]], wishes: &Wishes) -> Verdict {
    /// `SpcIndirectDataContent`: the hash of a program.
    const PROGRAM: &str = "1.3.6.1.4.1.311.2.1.4\0";
    let alone = |error| Verdict {
        error,
        path: Vec::new(),
        signed: None,
    };
    if message.signers.is_empty() || der::oid_to_text(message.kind).as_deref() != Some(PROGRAM) {
        return alone(NO_SIGNATURE);
    }
    let Some((algorithm, digest)) = expected(message.payload()) else {
        return alone(NO_SIGNATURE);
    };
    if hash::of(algorithm, parts) != digest {
        return alone(BAD_DIGEST);
    }
    let verdict = publisher::check(message, wishes.revocation, wishes.expires, wishes.uses);
    // With MD5 or SHA-1, another program could have the same hash.
    match verdict.error {
        OK if !matches!(algorithm, hash::MD5 | hash::SHA1) => verdict,
        OK => Verdict {
            error: NOT_TRUSTED,
            ..verdict
        },
        _ => verdict,
    }
}

/// `WINTRUST_ACTION_GENERIC_VERIFY_V2`.
const GENERIC: [u8; 16] = [
    0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE,
];

/// `DRIVER_ACTION_VERIFY`. Any company that is trusted for programs will do, not only Microsoft, and
/// windrost itself.
const OF_DRIVER: [u8; 16] = [
    0xC3, 0xE6, 0x50, 0xF7, 0xEE, 0x38, 0xD1, 0x11, 0x85, 0xE5, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE,
];

/// Only the drivers of windrost: {5D0C9B1E-6A37-4C52-9E0B-77696E64726F}. Windows does not have it.
const OF_OWN_DRIVER: [u8; 16] = [
    0x1E, 0x9B, 0x0C, 0x5D, 0x37, 0x6A, 0x52, 0x4C, 0x9E, 0x0B, 0x77, 0x69, 0x6E, 0x64, 0x72, 0x6F,
];

/// The roots that count for each thing that can be asked.
fn uses_of(action: &[u8; 16]) -> Option<u8> {
    match *action {
        GENERIC => Some(FOR_PROGRAMS),
        OF_DRIVER => Some(FOR_PROGRAMS | FOR_DRIVERS),
        OF_OWN_DRIVER => Some(FOR_DRIVERS),
        _ => None,
    }
}

/// It asks the user nothing, even if the program allows it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinVerifyTrust(
    _window: u64,
    action: *const [u8; 16],
    data: *mut Data,
) -> u32 {
    const FILE: u32 = 1;
    const CATALOG: u32 = 2;
    /// Stores what is found, and releases it.
    const VERIFY: u32 = 1;
    const CLOSE: u32 = 2;
    // SAFETY: the caller guarantees it.
    let result = unsafe {
        match (action.as_ref(), data.as_mut()) {
            (None, _) | (_, None) => INVALID_ARGUMENT,
            (_, Some(data)) if data.action == CLOSE => {
                let state = core::mem::replace(&mut data.state, ptr::null_mut());
                if !state.is_null() {
                    drop(Box::from_raw(state));
                }
                OK
            }
            (Some(action), _) if uses_of(action).is_none() => UNKNOWN_PROVIDER,
            (_, Some(data)) if ![FILE, CATALOG].contains(&data.kind) => UNKNOWN_FORM,
            (Some(action), Some(data)) => match data.file.as_ref() {
                Some(description) => {
                    let (path, catalog) = match data.kind {
                        CATALOG => {
                            let listed = &*data.file.cast::<Listed>();
                            (listed.path, Some(file::read(listed.catalog)))
                        }
                        _ => (description.path, None),
                    };
                    let file = file::read(path);
                    let wishes = Wishes::read(data, uses_of(action).unwrap_or(0));
                    let unread = Verdict {
                        error: FILE_ERROR,
                        path: Vec::new(),
                        signed: None,
                    };
                    let (verdict, message) = match (&file, &catalog) {
                        (Some(file), None) => check(file, &wishes),
                        (Some(file), Some(Some(catalog))) => check_listed(file, catalog, &wishes),
                        _ => (unread, None),
                    };
                    if data.action == VERIFY {
                        data.state = Box::into_raw(State::new(message, &verdict));
                    }
                    verdict.error
                }
                None => INVALID_ARGUMENT,
            },
        }
    };
    // SAFETY: it only changes the thread's error.
    unsafe { SetLastError(result) };
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinVerifyTrustEx(
    window: u64,
    action: *const [u8; 16],
    data: *mut Data,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { WinVerifyTrust(window, action, data) }
}

// --- Asking about what was found ---

/// The handle already is the pointer.
#[unsafe(no_mangle)]
pub extern "system" fn WTHelperProvDataFromStateData(state: *mut State) -> *mut State {
    state
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTHelperGetProvSignerFromChain(
    state: *const State,
    index: u32,
    is_counter: Bool,
    _counter: u32,
) -> *const Signature {
    // SAFETY: the caller guarantees it.
    match unsafe { state.as_ref() } {
        // The signature of whoever sets the date is not separated out.
        Some(state) if is_counter == 0 && index < state.signer_count => state.signers,
        _ => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTHelperGetProvCertFromChain(
    signature: *const Signature,
    index: u32,
) -> *const Link {
    // SAFETY: the caller guarantees it.
    unsafe {
        match signature.as_ref() {
            Some(signature) if index < signature.count => signature.chain.add(index as usize),
            _ => ptr::null(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTHelperCertIsSelfSigned(_encoding: u32, info: *const Info) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { ((*info).issuer.bytes() == (*info).subject.bytes()) as Bool }
}

/// For those who add their own checks: they would not be used.
macro_rules! no_providers {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            finish(Err(error::NOT_SUPPORTED))
        }
    )* };
}

no_providers! { WintrustAddActionID WintrustRemoveActionID WintrustGetDefaultForUsage
WintrustLoadFunctionPointers WTHelperGetFileHash }
