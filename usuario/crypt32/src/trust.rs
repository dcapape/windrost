//! `WinVerifyTrust`, de `wintrust.dll`: si un programa está firmado y no se ha tocado
//! después. mi-os no tiene las raíces de quienes certifican a los fabricantes de
//! programas, así que ninguna firma llega a darse por buena.

use crate::certificate::{Certificate, Data as Known, Info};
use crate::der::{self, Reader};
use crate::layout::Layout;
use crate::message::{put_signer, reversed};
use crate::signed::{Algorithm, Signed, embedded};
use crate::{Bool, GetSystemTimeAsFileTime, SetLastError, error, file, finish, hash, keys};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;

const OK: u32 = 0;
const UNKNOWN_PROVIDER: u32 = 0x800B_0001;
const UNKNOWN_FORM: u32 = 0x800B_0003;
const NO_SIGNATURE: u32 = 0x800B_0100;
const UNTRUSTED_ROOT: u32 = 0x800B_0109;
const BAD_DIGEST: u32 = 0x8009_6010;
const FILE_ERROR: u32 = 0x8009_2003;
const INVALID_ARGUMENT: u32 = 0x8007_0057;

/// `WINTRUST_FILE_INFO`.
#[repr(C)]
struct File {
    size: u32,
    path: *const u16,
}

/// `WINTRUST_DATA`, hasta donde se mira.
#[repr(C)]
pub struct Data {
    size: u32,
    policy: u64,
    subject: u64,
    window_choice: u32,
    revocation: u32,
    kind: u32,
    file: *const File,
    action: u32,
    /// Lo que se ha encontrado, para preguntarlo después.
    state: *mut State,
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
    /// De aquí en adelante, lo que es solo de esta DLL.
    own: Own,
}

/// Lo que señalan las demás.
struct Own {
    signature: Option<Box<Signature>>,
    _chain: Vec<Link>,
    _certificates: Vec<Arc<Certificate>>,
    _signer: Vec<u64>,
}

const _: () = {
    assert!(size_of::<Link>() == 88 && size_of::<Signature>() == 64);
    assert!(core::mem::offset_of!(State, own) == 240);
    assert!(core::mem::offset_of!(Data, state) == 56);
};

impl State {
    /// Con quien firma y los certificados que llevan hasta quien lo avala.
    fn new(message: Option<&[u8]>, error: u32) -> Box<Self> {
        let found = message.and_then(|message| Self::signer(message, error));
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
        error: u32,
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
        let first = known.iter().find(|one| one.is_of(signer.issuer, &serial))?;
        let mut path = Vec::from([first.clone()]);
        while let Some(last) = path.last().filter(|last| !last.is_self_issued())
            && path.len() < LONGEST
            && let Some(next) = known.iter().find(|one| one.subject() == last.issuer())
        {
            path.push(next.clone());
        }
        let certificates: Vec<_> = path
            .into_iter()
            .map(|data| Certificate::new(data, None))
            .collect();
        let links = certificates.iter().map(|certificate| Link {
            size: size_of::<Link>() as u32,
            certificate: Arc::as_ptr(certificate),
            commercial: 0,
            trusted_root: 0,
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
        // `CMSG_SIGNER_INFO`, en un bloque alineado que no se mueve.
        let mut layout = Layout::default();
        put_signer(&mut layout, signer);
        let mut block = alloc::vec![0u64; layout.size().div_ceil(8)];
        let bytes = layout.place(block.as_mut_ptr().cast());
        // SAFETY: el bloque mide al menos lo mismo.
        unsafe {
            let target: *mut u8 = block.as_mut_ptr().cast();
            target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
        let mut now = 0;
        // SAFETY: escribe un número.
        unsafe { GetSystemTimeAsFileTime(&mut now) };
        let signature = Box::new(Signature {
            size: size_of::<Signature>() as u32,
            when: [now as u32, (now >> 32) as u32],
            count: links.len() as u32,
            chain: links.as_ptr(),
            kind: 0,
            signer: block.as_ptr().cast(),
            error,
            counter_count: 0,
            counters: 0,
            context: 0,
        });
        Some((signature, links, certificates, block))
    }
}

/// Lo que dice la firma que hay que comparar: `SpcIndirectDataContent` acaba con el
/// algoritmo y el resumen del archivo.
fn expected(content: &[u8]) -> Option<(u32, &[u8])> {
    let mut fields = Reader(Reader(content).expect(der::SEQUENCE)?.content);
    fields.expect(der::SEQUENCE)?;
    let mut digest = Reader(fields.expect(der::SEQUENCE)?.content);
    let algorithm = Algorithm::parse(digest.expect(der::SEQUENCE)?.content)?;
    let algorithm = hash::from_oid(&der::oid_to_text(algorithm.id)?)?;
    Some((algorithm, digest.expect(der::OCTET_STRING)?.content))
}

/// El resultado y, si hay firma, el mensaje.
fn check(file: &[u8]) -> (u32, Option<&[u8]>) {
    let Some(program) = embedded(file) else {
        return (UNKNOWN_FORM, None);
    };
    let Some(program) = program else {
        return (NO_SIGNATURE, None);
    };
    let message = Signed::parse(program.message).filter(|message| !message.signers.is_empty());
    let Some(message) = message else {
        return (NO_SIGNATURE, None);
    };
    let Some((algorithm, digest)) = expected(message.payload()) else {
        return (NO_SIGNATURE, None);
    };
    let whole = Some(program.message);
    if hash::of(algorithm, &program.hashed) != digest || !is_signed(&message) {
        return (BAD_DIGEST, whole);
    }
    (UNTRUSTED_ROOT, whole)
}

/// Si lo ha firmado de verdad quien dice. De un algoritmo que no se conoce no se sabe, y se
/// deja pasar: nunca se da por buena.
fn is_signed(message: &Signed) -> bool {
    let signer = &message.signers[0];
    let serial = reversed(signer.serial);
    let mut known = message
        .certificates
        .iter()
        .filter_map(|der| Known::parse(der));
    let Some(own) = known.find(|one| one.is_of(signer.issuer, &serial)) else {
        return false;
    };
    let checked =
        keys::of(&own).and_then(|key| keys::verify_signer(signer, message.hashed(), &key));
    matches!(checked, Ok(()) | Err(error::BAD_ALGORITHM))
}

/// `WINTRUST_ACTION_GENERIC_VERIFY_V2`.
const GENERIC: [u8; 16] = [
    0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE,
];

/// No pregunta nada al usuario, aunque el programa lo permita.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinVerifyTrust(
    _window: u64,
    action: *const [u8; 16],
    data: *mut Data,
) -> u32 {
    const FILE: u32 = 1;
    /// Guarda lo que se encuentre, y lo suelta.
    const VERIFY: u32 = 1;
    const CLOSE: u32 = 2;
    // SAFETY: lo garantiza quien llama.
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
            (Some(&action), _) if action != GENERIC => UNKNOWN_PROVIDER,
            (_, Some(data)) if data.kind != FILE => UNKNOWN_FORM,
            (_, Some(data)) => match data.file.as_ref() {
                Some(description) => {
                    let file = file::read(description.path);
                    let (result, message) = file.as_deref().map_or((FILE_ERROR, None), check);
                    if data.action == VERIFY {
                        data.state = Box::into_raw(State::new(message, result));
                    }
                    result
                }
                None => INVALID_ARGUMENT,
            },
        }
    };
    // SAFETY: solo cambia el error del hilo.
    unsafe { SetLastError(result) };
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinVerifyTrustEx(
    window: u64,
    action: *const [u8; 16],
    data: *mut Data,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { WinVerifyTrust(window, action, data) }
}

// --- Preguntar por lo encontrado ---

/// El identificador ya es el puntero.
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
    // SAFETY: lo garantiza quien llama.
    match unsafe { state.as_ref() } {
        // La firma de quien pone la fecha no se separa.
        Some(state) if is_counter == 0 && index < state.signer_count => state.signers,
        _ => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTHelperGetProvCertFromChain(
    signature: *const Signature,
    index: u32,
) -> *const Link {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        match signature.as_ref() {
            Some(signature) if index < signature.count => signature.chain.add(index as usize),
            _ => ptr::null(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTHelperCertIsSelfSigned(_encoding: u32, info: *const Info) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { ((*info).issuer.bytes() == (*info).subject.bytes()) as Bool }
}

/// Quien añade sus propias comprobaciones: no se usarían.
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
