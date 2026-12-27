//! La comprobación de un certificado: la cadena hasta una raíz conocida, con las
//! firmas, las fechas y los usos, y después el nombre del servidor.
//!
//! La hace `webpki`, que se para en el primer fallo. Windows los cuenta todos, y deja
//! que el programa perdone algunos: por eso, tras un fallo que se puede perdonar, se
//! repite sin mirar eso, hasta saber si había algo más.

use crate::certificate::{Certificate, Data};
use crate::store::{self, Store};
use crate::{Bool, GetSystemTimeAsFileTime, Result, ansi, der, duplicate, error, finish, release};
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

/// Lo que puede ir mal: `CERT_TRUST_*`.
mod trust {
    pub const NOT_TIME_VALID: u32 = 0x1;
    pub const NOT_SIGNATURE_VALID: u32 = 0x8;
    pub const NOT_VALID_FOR_USAGE: u32 = 0x10;
    pub const UNTRUSTED_ROOT: u32 = 0x20;
    pub const REVOCATION_UNKNOWN: u32 = 0x40;
    pub const INVALID_EXTENSION: u32 = 0x100;
    pub const INVALID_BASIC_CONSTRAINTS: u32 = 0x400;
    pub const INVALID_NAME_CONSTRAINTS: u32 = 0x800;
    pub const PARTIAL_CHAIN: u32 = 0x1_0000;
    pub const EXPLICIT_DISTRUST: u32 = 0x400_0000;
}

/// Un fallo, el código que da al comprobar solo la cadena y al hacerlo para TLS, y con
/// qué opciones lo perdona un programa: las de `CERT_CHAIN_POLICY_PARA` y las de TLS.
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

/// Por orden de importancia. Solo se pueden perdonar los fallos tras los que se ha
/// seguido comprobando lo demás.
const POLICIES: [Policy; 10] = [
    policy(trust::EXPLICIT_DISTRUST, [0x800B_0111; 2], [0, 0]),
    policy(trust::NOT_SIGNATURE_VALID, [0x8009_6004; 2], [0, 0]),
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
    // Las opciones que lo perdonan dependen de lo que se pidiera mirar.
    policy(trust::REVOCATION_UNKNOWN, [0x8009_2012; 2], [0, 0x80]),
];
/// El certificado no es de ese servidor, y la opción de TLS que lo perdona.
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

/// Lo que se da al programa es `context`, que señala a los demás campos.
#[repr(C)]
pub struct Chain {
    context: Context,
    simple: SimpleChain,
    simple_pointer: *const SimpleChain,
    elements: Vec<Element>,
    element_pointers: Vec<*const Element>,
    _certificates: Vec<Arc<Certificate>>,
    /// Lo que decide el veredicto, donde el programa no lo cambia.
    certificate: Arc<Data>,
    errors: u32,
    /// Con qué opciones se perdona no saber si se ha revocado.
    revocation_flags: u32,
}

/// Las raíces de un motor propio. Sin ellas se usan las de Mozilla.
pub struct Engine {
    roots: Option<Arc<Store>>,
    /// Vale como raíz cualquier certificado de `roots`, aunque lo firme otro.
    any_root: bool,
    additional: Vec<Arc<Store>>,
}

/// Los motores 0, 1 y 2 son los del sistema.
unsafe fn engine<'a>(engine: *const Engine) -> Option<&'a Engine> {
    // SAFETY: quien llama da uno de esos o el puntero de `Arc::into_raw`.
    (engine.addr() > 2).then(|| unsafe { &*engine })
}

/// Los usos que debe tener el certificado: todos, o con uno basta.
struct Usages {
    wanted: Vec<Vec<u8>>,
    any: bool,
}

impl Usages {
    /// Mozilla solo responde de sus raíces para los servidores de TLS.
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
        // Un certificado que no dice sus usos vale para todos.
        if found.is_empty() || self.wanted.is_empty() || enough {
            return Ok(());
        }
        // Los detalles, que nadie va a leer, son obligatorios.
        let context = RequiredEkuNotFoundContext {
            required: KeyUsage::server_auth(),
            present: Vec::new(),
        };
        Err(Error::RequiredEkuNotFoundContext(context))
    }
}

/// Lo que hace falta para comprobar un certificado.
struct Request {
    certificate: Arc<Data>,
    /// Los que puede haber en medio, en cualquier orden y aunque sobren.
    others: Vec<Arc<Data>>,
    /// Si no son las de Mozilla.
    roots: Option<Vec<Arc<Data>>>,
    time: i64,
}

/// Los fallos, y los certificados desde el comprobado hasta la raíz.
struct Outcome {
    errors: u32,
    path: Vec<Arc<Data>>,
}

fn unix_time(units: i64) -> UnixTime {
    const TO_1970: i64 = 11_644_473_600;
    let seconds = units.div_euclid(UNITS_PER_SECOND) - TO_1970;
    UnixTime::since_unix_epoch(Duration::from_secs(seconds.max(0) as u64))
}

/// Los que no se entiendan no sirven de raíz.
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
        // Formatos que no entiende, incluidas las extensiones críticas. No se pueden
        // perdonar: `webpki` se para en ellos sin haber mirado las firmas.
        _ => trust::INVALID_EXTENSION,
    }
}

impl Request {
    /// Sin fallos solo si la primera comprobación, la de verdad, sale bien: repetirla
    /// con menos exigencias deja siempre apuntado por qué.
    fn check(&self, usages: &Usages) -> Outcome {
        let alone = |errors| Outcome {
            errors,
            path: [self.certificate.clone()].into(),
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
        // Firmados por ellos mismos: serían la raíz, pero nadie responde de ellos.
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
                    let path = self.path(&path);
                    return Outcome { errors, path };
                }
                // `webpki` no pasa de aquí con una autoridad que es su propia raíz.
                Err(Error::CaUsedAsEndEntity) if self.certificate.is_self_issued() => {
                    let root = self.roots.iter().flatten().any(|root| root.der() == der);
                    let unknown = if root { 0 } else { trust::UNTRUSTED_ROOT };
                    return alone(errors | trust::INVALID_BASIC_CONSTRAINTS | unknown);
                }
                Err(error) => classify(&error),
            };
            match error {
                trust::NOT_TIME_VALID => match other_times.next() {
                    // Si alguna vez valieron todos a la vez, fue al empezar uno de ellos.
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

    /// La raíz solo está si la tiene alguien: de las de Mozilla no hay certificado.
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
        // Un certificado que se firma a sí mismo es toda la cadena.
        let root = root.filter(|root| root.der() != self.certificate.der());
        found.extend(root.cloned());
        found
    }
}

// SAFETY: los punteros señalan a memoria suya, que nadie cambia una vez creada.
unsafe impl Send for Chain {}
unsafe impl Sync for Chain {}

impl Chain {
    /// El primero, que es del que se pregunta.
    pub fn certificate(&self) -> &Data {
        &self.certificate
    }

    fn new(request: Request, usages: &Usages, revocation_flags: u32) -> Arc<Self> {
        const SELF_SIGNED: u32 = 0x8;
        let mut outcome = request.check(usages);
        if revocation_flags != 0 {
            outcome.errors |= trust::REVOCATION_UNKNOWN;
        }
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
            // No se sabe de cuál es cada fallo: se apuntan todos al primero.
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
        // Ya no se mueve: puede señalarse a sí misma.
        if let Some(chain) = Arc::get_mut(&mut chain) {
            chain.simple_pointer = &chain.simple;
            chain.context.chains = &chain.simple_pointer;
        }
        chain
    }

    /// El código que da Windows, o cero si todo está bien.
    fn verdict(&self, flags: u32, tls: Option<&Tls>) -> u32 {
        let tls_flags = tls.map_or(0, |tls| tls.flags);
        for policy in POLICIES {
            let forgiven_by = match policy.failure {
                trust::REVOCATION_UNKNOWN => self.revocation_flags,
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
        // Un cliente no tiene nombre que comprobar, y el programa puede no darlo.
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

/// `SSL_EXTRA_CERT_CHAIN_POLICY_PARA`, ya leída.
struct Tls {
    is_client: bool,
    flags: u32,
    server: Option<String>,
}

/// La estructura tal como la da el programa.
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
        // SAFETY: lo garantiza quien llama.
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

/// `CERT_CHAIN_PARA`, sin lo que no se usa.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChainParameters {
    size: u32,
    usage: UsageMatch,
    issuance: UsageMatch,
}

/// `CERT_CHAIN_ENGINE_CONFIG`. Las versiones antiguas acaban antes de `exclusive_root`.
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
    assert!(size_of::<EngineConfig>() == 88 && size_of::<ChainParameters>() == 56);
    assert!(size_of::<TlsParameters>() == 24 && size_of::<PolicyStatus>() == 24);
};

/// Copia una estructura de la que el programa dice cuánto ha rellenado; lo demás, ceros.
unsafe fn read_sized<T: Copy>(source: *const T) -> T {
    // SAFETY: quien llama garantiza el tamaño, que va al principio, y que `T` admite
    // ceros en todos sus campos.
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
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let ChainParameters {
            usage, issuance, ..
        } = read_sized(parameters);
        // Las políticas con las que se emitió no se comprueban, y no vale callárselo.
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

/// Qué opciones perdonan no saber si se ha revocado, según lo que se pidió mirar.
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
    // SAFETY: lo garantiza quien llama.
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
        read_usages(parameters).map(|usages| {
            let request = Request {
                certificate: certificate.data.clone(),
                others,
                roots,
                time: now as i64,
            };
            let chain = Chain::new(request, &usages, revocation_flags(flags));
            target.write(Arc::into_raw(chain));
        })
    };
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateCertificateChain(chain: *const Chain) -> *const Chain {
    // SAFETY: lo garantiza quien llama.
    unsafe { duplicate(chain) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateChain(chain: *const Chain) {
    // SAFETY: lo garantiza quien llama.
    unsafe { release(chain) }
}

/// Decide si la cadena vale para algo en concreto. Solo falla si no sabe decidirlo.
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
    // SAFETY: lo garantiza quien llama.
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
        // A qué certificado se debe no se sabe.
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
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let config = read_sized(config);
        // Restringir las raíces del sistema no se sabe, y no vale callárselo.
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
    // SAFETY: lo garantiza quien llama. Los del sistema no se sueltan.
    unsafe {
        if engine(handle).is_some() {
            release(handle);
        }
    }
}

/// `CERT_CHAIN_FIND_BY_ISSUER_PARA`, hasta donde se mira.
#[repr(C)]
pub struct ByIssuer {
    size: u32,
    usage: *const u8,
    key: u32,
    flags: u32,
    count: u32,
    issuers: *const crate::Blob,
}

/// Las cadenas de los certificados con clave que avala alguna de esas autoridades: con lo
/// que un programa se puede presentar a un servidor.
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
    // SAFETY: lo garantiza quien llama.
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
