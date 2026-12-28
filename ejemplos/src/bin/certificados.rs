//! Checks certificates with `crypt32.dll`, as programs that use the Windows ones do. It must give
//! the same on Windows and on mi-os.
//!
//! The certificates are in `ejemplos/certificados`, and are always checked at a fixed date: that
//! way the result does not change over the years.

use std::ffi::{CStr, c_char};
use std::io::{self, Read, Write};
use std::ptr;

type Handle = usize;

macro_rules! certificate {
    ($name:literal) => {
        include_bytes!(concat!("../../certificados/", $name, ".der"))
    };
}

const ROOT: &[u8] = certificate!("raiz");
const MIDDLE: &[u8] = certificate!("intermedio");
const GOOD: &[u8] = certificate!("bueno");
const EXPIRED: &[u8] = certificate!("caducado");
const CLIENT: &[u8] = certificate!("cliente");
const NOT_ALLOWED: &[u8] = certificate!("sin-permiso");
const SELF_SIGNED: &[u8] = certificate!("propio");
const SELF_SIGNED_CA: &[u8] = certificate!("propio-ca");
const WEB: &[u8] = certificate!("web-servidor");
const WEB_MIDDLE: &[u8] = certificate!("web-intermedio");
const WEB_CROSS: &[u8] = certificate!("web-cruzado");

/// Segundos desde 1970.
const YEAR_2019: u64 = 1_550_000_000;
const DECEMBER_2026: u64 = 1_797_700_000;
const YEAR_2028: u64 = 1_830_000_000;

const X509: u32 = 1;
const SERVER_AUTH: &CStr = c"1.3.6.1.5.5.7.3.1";
const CLIENT_AUTH: &CStr = c"1.3.6.1.5.5.7.3.2";

/// So that Windows does not look on the Internet for what is missing.
const CACHE_ONLY: u32 = 0x4;
const CHECK_REVOKED: u32 = 0x9000_0000;

const UNTRUSTED_ROOT: u32 = 0x20;
const INVALID_BASIC_CONSTRAINTS: u32 = 0x400;

const IGNORE_TIME: u32 = 0x1;
const ALLOW_UNKNOWN_CA: u32 = 0x10;
const IGNORE_USAGE: u32 = 0x20;
const IGNORE_REVOCATION: u32 = 0xF00;
const TLS_IGNORE_NAME: u32 = 0x1000;

#[repr(C)]
struct Blob {
    size: u32,
    data: *const u8,
}

#[repr(C)]
struct Algorithm {
    id: *const c_char,
    parameters: Blob,
}

#[repr(C)]
struct Bits {
    data: Blob,
    unused: u32,
}

#[repr(C)]
struct Extension {
    id: *const c_char,
    critical: i32,
    value: Blob,
}

#[repr(C)]
struct Info {
    version: u32,
    serial: Blob,
    signature: Algorithm,
    issuer: Blob,
    not_before: [u32; 2],
    not_after: [u32; 2],
    subject: Blob,
    key_algorithm: Algorithm,
    key: Bits,
    ids: [Bits; 2],
    extension_count: u32,
    extensions: *const Extension,
}

#[repr(C)]
struct Context {
    encoding: u32,
    der: Blob2,
    info: *const Info,
    store: Handle,
}

/// Like `Blob`, with the fields the other way round.
#[repr(C)]
struct Blob2 {
    data: *const u8,
    size: u32,
}

#[repr(C)]
#[derive(Default)]
struct EngineConfig {
    size: u32,
    restricted: [Handle; 3],
    additional: [Handle; 2],
    options: [u32; 4],
    exclusive_root: Handle,
    exclusive_people: Handle,
    exclusive_flags: u32,
}

/// The usages go in a separate structure, aligned to 8.
#[repr(C)]
struct ChainParameters {
    size: u32,
    kind: u64,
    count: u64,
    usages: *const *const c_char,
}

#[repr(C)]
struct ChainContext {
    size: u32,
    errors: u32,
    information: u32,
    count: u32,
    chains: *const *const SimpleChain,
}

#[repr(C)]
struct SimpleChain {
    size: u32,
    errors: u32,
    information: u32,
    count: u32,
    elements: *const *const Element,
}

#[repr(C)]
struct Element {
    size: u32,
    certificate: *const Context,
}

#[repr(C)]
struct PolicyParameters {
    size: u32,
    flags: u32,
    extra: *const TlsParameters,
}

#[repr(C)]
struct TlsParameters {
    size: u32,
    kind: u32,
    flags: u32,
    server: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct PolicyStatus {
    size: u32,
    error: u32,
    place: [i32; 2],
    extra: usize,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CertAddCertificateContextToStore(
        store: Handle,
        certificate: *const Context,
        disposition: u32,
        added: *mut *const Context,
    ) -> i32;
    fn CertAddEncodedCertificateToStore(
        store: Handle,
        encoding: u32,
        der: *const u8,
        size: u32,
        disposition: u32,
        added: *mut *const Context,
    ) -> i32;
    fn CertCloseStore(store: Handle, flags: u32) -> i32;
    fn CertCreateCertificateChainEngine(config: *const EngineConfig, engine: *mut Handle) -> i32;
    fn CertCreateCertificateContext(encoding: u32, der: *const u8, size: u32) -> *const Context;
    fn CertDuplicateCertificateChain(chain: *const ChainContext) -> *const ChainContext;
    fn CertDuplicateCertificateContext(certificate: *const Context) -> *const Context;
    fn CertDuplicateStore(store: Handle) -> Handle;
    fn CertEnumCertificatesInStore(store: Handle, previous: *const Context) -> *const Context;
    fn CertFreeCertificateChain(chain: *const ChainContext);
    fn CertFreeCertificateChainEngine(engine: Handle);
    fn CertFreeCertificateContext(certificate: *const Context) -> i32;
    fn CertGetCertificateChain(
        engine: Handle,
        certificate: *const Context,
        time: *const u64,
        additional: Handle,
        parameters: *const ChainParameters,
        flags: u32,
        reserved: usize,
        chain: *mut *const ChainContext,
    ) -> i32;
    fn CertOpenStore(
        provider: usize,
        encoding: u32,
        cryptography: usize,
        flags: u32,
        parameter: usize,
    ) -> Handle;
    fn CertSetCertificateContextProperty(
        certificate: *const Context,
        property: u32,
        flags: u32,
        value: *const Blob,
    ) -> i32;
    fn CertVerifyCertificateChainPolicy(
        policy: usize,
        chain: *const ChainContext,
        parameters: *const PolicyParameters,
        status: *mut PolicyStatus,
    ) -> i32;
    fn CryptStringToBinaryA(
        text: *const u8,
        length: u32,
        format: u32,
        target: *mut u8,
        size: *mut u32,
        skipped: *mut u32,
        found: *mut u32,
    ) -> i32;
}

const MEMORY: usize = 2;
const NEW: u32 = 1;
const USE_EXISTING: u32 = 2;
const ALWAYS: u32 = 4;
const BASE_POLICY: usize = 1;
const TLS_POLICY: usize = 4;

fn last_error() -> u32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

unsafe fn memory_store(certificates: &[&[u8]]) -> Handle {
    unsafe {
        let store = CertOpenStore(MEMORY, 0, 0, 0, 0);
        for der in certificates {
            let size = der.len() as u32;
            let der = der.as_ptr();
            let added = ptr::null_mut();
            assert!(CertAddEncodedCertificateToStore(store, X509, der, size, ALWAYS, added) != 0);
        }
        store
    }
}

/// A check. What is not specified is what a browser would do.
struct Case<'a> {
    text: &'a str,
    certificate: &'a [u8],
    others: &'a [&'a [u8]],
    /// `None`: the system roots.
    root: Option<&'a [u8]>,
    server: &'a str,
    time: u64,
    usage: Option<&'a CStr>,
    is_client: bool,
    chain_flags: u32,
    policy_flags: u32,
    tls_flags: u32,
}

const USUAL: Case = Case {
    text: "",
    certificate: GOOD,
    others: &[MIDDLE],
    root: Some(ROOT),
    server: "bueno.example",
    time: DECEMBER_2026,
    usage: Some(SERVER_AUTH),
    is_client: false,
    chain_flags: 0,
    policy_flags: 0,
    tls_flags: 0,
};

impl Case<'_> {
    unsafe fn run(&self) {
        unsafe {
            let mut engine = 0;
            if let Some(root) = self.root {
                let roots = memory_store(&[root]);
                let config = EngineConfig {
                    size: size_of::<EngineConfig>() as u32,
                    exclusive_root: roots,
                    ..Default::default()
                };
                assert!(CertCreateCertificateChainEngine(&config, &mut engine) != 0);
                CertCloseStore(roots, 0);
            }
            let others = memory_store(self.others);
            let size = self.certificate.len() as u32;
            let certificate = CertCreateCertificateContext(X509, self.certificate.as_ptr(), size);
            assert!(!certificate.is_null());

            let usages = self.usage.map_or(ptr::null(), CStr::as_ptr);
            let parameters = ChainParameters {
                size: size_of::<ChainParameters>() as u32,
                kind: 0,
                count: self.usage.is_some() as u64,
                usages: &usages,
            };
            let time = (self.time + 11_644_473_600) * 10_000_000;
            let mut chain = ptr::null();
            let result = CertGetCertificateChain(
                engine,
                certificate,
                &time,
                others,
                &parameters,
                self.chain_flags | CACHE_ONLY,
                0,
                &mut chain,
            );
            // The chain is self-sufficient.
            CertFreeCertificateContext(certificate);
            CertCloseStore(others, 0);
            CertFreeCertificateChainEngine(engine);
            if result == 0 {
                println!("{}: sin cadena, error {:#x}", self.text, last_error());
                return;
            }
            let copy = CertDuplicateCertificateChain(chain);
            CertFreeCertificateChain(chain);
            self.judge(copy);
            CertFreeCertificateChain(copy);
        }
    }

    unsafe fn judge(&self, chain: *const ChainContext) {
        unsafe {
            let server: Vec<u16> = self.server.encode_utf16().chain([0]).collect();
            let tls = TlsParameters {
                size: size_of::<TlsParameters>() as u32,
                kind: if self.is_client { 1 } else { 2 },
                flags: self.tls_flags,
                server: server.as_ptr(),
            };
            let verify = |policy, extra| {
                let parameters = PolicyParameters {
                    size: size_of::<PolicyParameters>() as u32,
                    flags: self.policy_flags,
                    extra,
                };
                let mut status = PolicyStatus {
                    size: size_of::<PolicyStatus>() as u32,
                    ..Default::default()
                };
                assert!(
                    CertVerifyCertificateChainPolicy(policy, chain, &parameters, &mut status) != 0
                );
                status.error
            };
            let base = verify(BASE_POLICY, ptr::null());
            let error = verify(TLS_POLICY, &tls);
            let verdict = match error {
                0 => "vale",
                _ => "NO vale",
            };
            // In an authority that signs itself, mi-os also sees that it cannot be a server.
            let mut errors = (*chain).errors;
            if errors & UNTRUSTED_ROOT != 0 {
                errors &= !INVALID_BASIC_CONSTRAINTS;
            }
            println!(
                "{}: {verdict} {error:#x}, sin nombre {base:#x}, cadena {errors:#x}",
                self.text,
            );
            // Up to the root, if all of it is known.
            if error == 0 && self.root.is_some() {
                let chain = &**(*chain).chains;
                let elements = std::slice::from_raw_parts(chain.elements, chain.count as usize);
                let sizes: Vec<u32> = elements
                    .iter()
                    .map(|&element| (*(*element).certificate).der.size)
                    .collect();
                println!("  cadena de {} certificados: {sizes:?}", sizes.len());
            }
        }
    }
}

fn chains() {
    // The signature is at the end.
    let mut altered = GOOD.to_vec();
    *altered.last_mut().unwrap() ^= 1;
    let web = Case {
        certificate: WEB,
        others: &[WEB_MIDDLE, WEB_CROSS],
        root: None,
        server: "www.rust-lang.org",
        ..USUAL
    };
    let everything = IGNORE_TIME | ALLOW_UNKNOWN_CA | IGNORE_USAGE | IGNORE_REVOCATION;
    let cases = [
        Case {
            text: "bueno",
            ..USUAL
        },
        Case {
            text: "comodín",
            server: "www.comodin.example",
            ..USUAL
        },
        Case {
            text: "comodín, dos niveles",
            server: "a.b.comodin.example",
            ..USUAL
        },
        Case {
            text: "mayúsculas",
            server: "BUENO.Example",
            ..USUAL
        },
        Case {
            text: "otro nombre",
            server: "malo.example",
            ..USUAL
        },
        Case {
            text: "final parecido",
            server: "nobueno.example",
            ..USUAL
        },
        Case {
            text: "otro nombre, perdonado",
            server: "malo.example",
            tls_flags: TLS_IGNORE_NAME,
            ..USUAL
        },
        Case {
            text: "caducado",
            certificate: EXPIRED,
            ..USUAL
        },
        Case {
            text: "caducado y otro nombre",
            certificate: EXPIRED,
            server: "malo.example",
            ..USUAL
        },
        Case {
            text: "caducado, perdonado",
            certificate: EXPIRED,
            policy_flags: IGNORE_TIME,
            ..USUAL
        },
        Case {
            text: "aún no vale",
            time: YEAR_2019,
            ..USUAL
        },
        Case {
            text: "de cliente",
            certificate: CLIENT,
            ..USUAL
        },
        Case {
            text: "de cliente, sin decir el uso",
            certificate: CLIENT,
            usage: None,
            ..USUAL
        },
        Case {
            text: "de cliente, para cliente",
            certificate: CLIENT,
            usage: Some(CLIENT_AUTH),
            is_client: true,
            ..USUAL
        },
        Case {
            text: "falta el intermedio",
            others: &[],
            ..USUAL
        },
        Case {
            text: "raíz desconocida",
            others: &[MIDDLE, ROOT],
            root: None,
            ..USUAL
        },
        Case {
            text: "raíz desconocida y caducado",
            certificate: EXPIRED,
            others: &[MIDDLE, ROOT],
            root: None,
            ..USUAL
        },
        Case {
            text: "raíz desconocida, perdonada",
            others: &[MIDDLE, ROOT],
            root: None,
            policy_flags: ALLOW_UNKNOWN_CA,
            ..USUAL
        },
        Case {
            text: "raíz que no está",
            root: None,
            ..USUAL
        },
        Case {
            text: "otra raíz",
            root: Some(SELF_SIGNED_CA),
            others: &[MIDDLE, ROOT],
            ..USUAL
        },
        Case {
            text: "firmado por sí mismo",
            certificate: SELF_SIGNED,
            others: &[],
            root: None,
            ..USUAL
        },
        Case {
            text: "firmado por sí mismo, conocido",
            certificate: SELF_SIGNED,
            others: &[],
            root: Some(SELF_SIGNED),
            ..USUAL
        },
        Case {
            text: "autoridad firmada por sí misma",
            certificate: SELF_SIGNED_CA,
            others: &[],
            root: None,
            ..USUAL
        },
        Case {
            text: "firmado por quien no puede",
            certificate: NOT_ALLOWED,
            others: &[GOOD, MIDDLE],
            ..USUAL
        },
        Case {
            text: "alterado",
            certificate: &altered,
            ..USUAL
        },
        Case {
            text: "alterado, perdonando todo",
            certificate: &altered,
            policy_flags: everything,
            ..USUAL
        },
        Case {
            text: "revocación sin saber",
            chain_flags: CHECK_REVOKED,
            ..USUAL
        },
        Case {
            text: "revocación sin saber, perdonada",
            chain_flags: CHECK_REVOKED,
            policy_flags: IGNORE_REVOCATION,
            ..USUAL
        },
        Case { text: "web", ..web },
        Case {
            text: "web, otro nombre",
            server: "www.example.com",
            ..web
        },
        Case {
            text: "web, caducado",
            time: YEAR_2028,
            ..web
        },
        Case {
            text: "web, falta el intermedio",
            others: &[],
            ..web
        },
    ];
    for case in &cases {
        // SAFETY: the structures are the Windows ones and last as long as each call.
        unsafe { case.run() };
    }
}

unsafe fn contexts() {
    unsafe {
        let text = |id: *const c_char| CStr::from_ptr(id).to_string_lossy().into_owned();
        for der in [GOOD, WEB] {
            let context = CertCreateCertificateContext(X509, der.as_ptr(), der.len() as u32);
            let info = &*(*context).info;
            println!(
                "versión {}, serie {:02x?}",
                info.version,
                std::slice::from_raw_parts(info.serial.data, info.serial.size as usize)
            );
            println!(
                "firma {} {}, clave {} {}, de {} bytes y {} bits",
                text(info.signature.id),
                info.signature.parameters.size,
                text(info.key_algorithm.id),
                info.key_algorithm.parameters.size,
                info.key.data.size,
                info.key.unused,
            );
            println!(
                "emisor {}, sujeto {}, desde {:x?} hasta {:x?}, id {} {}",
                info.issuer.size,
                info.subject.size,
                info.not_before,
                info.not_after,
                info.ids[0].data.size,
                info.ids[1].data.size,
            );
            for index in 0..info.extension_count as usize {
                let extension = &*info.extensions.add(index);
                println!(
                    "  {} {} {}",
                    text(extension.id),
                    extension.critical,
                    extension.value.size
                );
            }
            let note = Blob {
                size: 3,
                data: b"abc".as_ptr(),
            };
            // The server's OCSP response.
            println!(
                "propiedad: {}",
                CertSetCertificateContextProperty(context, 70, 0, &note)
            );
            CertFreeCertificateContext(context);
        }
        for (name, der) in [
            ("cortado", &GOOD[..200]),
            ("vacío", &[]),
            ("basura", b"hola"),
        ] {
            let context = CertCreateCertificateContext(X509, der.as_ptr(), der.len() as u32);
            println!("{name}: {}", context.is_null());
        }
    }
}

unsafe fn stores() {
    unsafe {
        let store = memory_store(&[GOOD, MIDDLE]);
        let add = |der: &[u8], disposition| {
            let mut added = ptr::null();
            let (data, size) = (der.as_ptr(), der.len() as u32);
            let result =
                CertAddEncodedCertificateToStore(store, X509, data, size, disposition, &mut added);
            let error = if result == 0 { last_error() } else { 0 };
            println!("añadir: {result} {error:#x} {}", added.is_null());
            if !added.is_null() {
                println!("  en el almacén: {}", (*added).store == store);
                CertFreeCertificateContext(added);
            }
        };
        add(GOOD, NEW);
        add(GOOD, USE_EXISTING);
        add(EXPIRED, NEW);
        add(b"hola", ALWAYS);

        let context = CertCreateCertificateContext(X509, ROOT.as_ptr(), ROOT.len() as u32);
        let result = CertAddCertificateContextToStore(store, context, ALWAYS, ptr::null_mut());
        println!("añadir un contexto: {result}");
        CertFreeCertificateContext(context);

        let copy = CertDuplicateStore(store);
        CertCloseStore(store, 0);
        let mut sizes = Vec::new();
        let mut current = ptr::null();
        let mut kept = ptr::null();
        loop {
            current = CertEnumCertificatesInStore(copy, current);
            if current.is_null() {
                break;
            }
            sizes.push((*current).der.size);
            if sizes.len() == 1 {
                kept = CertDuplicateCertificateContext(current);
            }
        }
        // The order in which Windows gives them is not written anywhere.
        println!("final: {:#x}", last_error());
        sizes.sort();
        println!("hay {sizes:?}");
        println!("cerrar: {}", CertCloseStore(copy, 0));
        println!("sigue: {:x}", *(*kept).der.data);
        println!("soltar: {}", CertFreeCertificateContext(kept));

        let name: Vec<u16> = "MY\0".encode_utf16().collect();
        let mine = CertOpenStore(10, 0, 0, 0x1_0000, name.as_ptr().addr());
        println!("almacén personal: {}", mine != 0);
        CertCloseStore(mine, 0);
        println!("nada: {}", CertCloseStore(0, 0));
    }
}

unsafe fn texts() {
    const HEADER: u32 = 0;
    const PLAIN: u32 = 1;
    const EITHER: u32 = 6;
    let pem = "antes\n-----BEGIN CERTIFICATE-----\r\naG9s\r\nYQ==\r\n-----END CERTIFICATE-----\n";
    for (text, format) in [
        (pem, HEADER),
        (pem, EITHER),
        (pem, PLAIN),
        ("aG9sYQ==", HEADER),
        ("aG9sYQ==", PLAIN),
        ("aG9s YWE=\n", PLAIN),
        ("aG9sYQ==", EITHER),
        ("aG9sYW1p", EITHER),
        ("aG9*YQ==", PLAIN),
    ] {
        let mut target = [0; 64];
        let (mut needed, mut size) = (0, target.len() as u32);
        let (mut skipped, mut found) = (0, 0);
        let (data, length) = (text.as_ptr(), text.len() as u32);
        // SAFETY: same as in the chains.
        unsafe {
            let none = ptr::null_mut();
            let result = CryptStringToBinaryA(
                data,
                length,
                format,
                none,
                &mut needed,
                none.cast(),
                none.cast(),
            );
            if result == 0 {
                println!("texto: error {}", last_error());
                continue;
            }
            CryptStringToBinaryA(
                data,
                length,
                format,
                target.as_mut_ptr(),
                &mut size,
                &mut skipped,
                &mut found,
            );
            let mut little = 1;
            let fits = CryptStringToBinaryA(
                data,
                length,
                format,
                target[32..].as_mut_ptr(),
                &mut little,
                none.cast(),
                none.cast(),
            );
            println!(
                "texto: {:?} {needed} {skipped} {found}, en un byte {fits}",
                String::from_utf8_lossy(&target[..size as usize]),
            );
        }
    }
}

/// Someone who listens and does not reply.
struct Silent(Vec<u8>);

impl Read for Silent {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl Write for Silent {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Starts an encrypted connection with Schannel, like the Rust programs that use it.
fn greeting() {
    use schannel::schannel_cred::{Direction, SchannelCred};
    use schannel::tls_stream::{Builder, HandshakeError};
    let credential = SchannelCred::builder().acquire(Direction::Outbound);
    let mut builder = Builder::new();
    let stream = builder.domain("prueba.example");
    match stream.connect(credential.unwrap(), Silent(Vec::new())) {
        Err(HandshakeError::Interrupted(waiting)) => {
            let sent = &waiting.get_ref().0;
            let named = sent.windows(14).any(|part| part == b"prueba.example");
            println!("saludo de TLS: {:?} con nombre: {named}", &sent[..2]);
        }
        Err(HandshakeError::Failure(error)) => println!("saludo de TLS: {error}"),
        Ok(_) => println!("saludo de TLS: conectado"),
    }
}

fn main() {
    // SAFETY: same as in the chains.
    unsafe {
        contexts();
        stores();
        texts();
    }
    chains();
    greeting();
}
