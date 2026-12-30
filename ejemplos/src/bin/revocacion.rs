//! Whether `crypt32.dll` finds out that a certificate has been revoked, and which signed programs
//! `wintrust.dll` trusts.
//!
//! The certificates and the lists come from `certificados/revocacion/generar.sh`, and this program
//! serves the lists itself. `microsoft.bin` is `System.Runtime.CompilerServices.Unsafe.dll` 6.1.2,
//! from .NET (MIT license), as Microsoft signed it.

use std::ffi::{c_char, c_void};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::ptr;
use std::sync::Mutex;

type Handle = usize;

macro_rules! data {
    ($name:literal) => {
        include_bytes!(concat!("../../certificados/revocacion/", $name))
    };
}

const SERVER: &str = "127.0.0.1:18099";
const LISTS: [(&str, &[u8]); 5] = [
    ("/raiz.crl", data!("raiz.crl")),
    ("/intermedio.crl", data!("intermedio.crl")),
    ("/falsa.crl", data!("falsa.crl")),
    ("/vieja.crl", data!("vieja.crl")),
    // The same one in both places, and it says that it is of the first.
    ("/parte.crl", data!("parte.crl")),
];
const PROGRAM: &[u8] = include_bytes!("../../certificados/microsoft.bin");

/// What has been requested since it was last looked at.
static REQUESTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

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

/// `CERT_CHAIN_CONTEXT`, as far as it is looked at.
#[repr(C)]
struct Chain {
    size: u32,
    errors: u32,
}

#[repr(C)]
struct PolicyParameters {
    size: u32,
    flags: u32,
    extra: usize,
}

#[repr(C)]
struct File {
    size: u32,
    path: *const u16,
    handle: Handle,
    subject: Handle,
}

/// `WINTRUST_DATA`.
#[repr(C)]
struct Trust {
    size: u32,
    policy: Handle,
    subject: Handle,
    window: u32,
    revocation: u32,
    kind: u32,
    file: *const File,
    action: u32,
    state: Handle,
    url: Handle,
    flags: u32,
    context: u32,
    settings: Handle,
}

#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CertAddEncodedCertificateToStore(
        store: Handle,
        encoding: u32,
        der: *const u8,
        size: u32,
        disposition: u32,
        added: *mut Handle,
    ) -> i32;
    fn CertCreateCertificateChainEngine(config: *const EngineConfig, engine: *mut Handle) -> i32;
    fn CertCreateCertificateContext(encoding: u32, der: *const u8, size: u32) -> Handle;
    fn CertGetCertificateChain(
        engine: Handle,
        certificate: Handle,
        time: *const u64,
        additional: Handle,
        parameters: *const c_void,
        flags: u32,
        reserved: usize,
        chain: *mut *const Chain,
    ) -> i32;
    fn CertOpenStore(
        provider: usize,
        encoding: u32,
        cryptography: usize,
        flags: u32,
        parameter: usize,
    ) -> Handle;
    fn CertVerifyCertificateChainPolicy(
        policy: *const c_char,
        chain: *const Chain,
        parameters: *const PolicyParameters,
        status: *mut [u32; 6],
    ) -> i32;
    fn CertVerifyRevocation(
        encoding: u32,
        kind: u32,
        count: u32,
        contexts: *const Handle,
        flags: u32,
        parameters: *const c_void,
        status: *mut [u32; 6],
    ) -> i32;
}

#[link(name = "wintrust", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinVerifyTrust(window: isize, action: *const [u8; 16], data: *mut Trust) -> u32;
}

const X509: u32 = 1;
const CHECK_END: u32 = 0x1000_0000;
const CHECK_CHAIN: u32 = 0x4000_0000;
const ONLY_STORED: u32 = 0x8000_0000;
const IS_SIGNATURE: u32 = 0x200;

fn serve(listener: TcpListener) {
    for connection in listener.incoming() {
        let Ok(mut connection) = connection else {
            continue;
        };
        let (mut request, mut piece) = (Vec::new(), [0; 1024]);
        while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            match connection.read(&mut piece) {
                Ok(read @ 1..) => request.extend(&piece[..read]),
                _ => break,
            }
        }
        let request = String::from_utf8_lossy(&request).into_owned();
        let path = request.split(' ').nth(1).unwrap_or_default().to_string();
        let looked = match path.as_str() {
            "/parte-de-otro.crl" => "/parte.crl",
            path => path,
        };
        let list = LISTS.iter().find(|(name, _)| *name == looked);
        let (status, list) = match list {
            Some((_, list)) => ("200 OK", *list),
            None => ("404 Not Found", &b"no"[..]),
        };
        REQUESTED.lock().unwrap().push(path);
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            list.len()
        );
        // If the other one has left, the check already says so.
        let _ = connection.write_all(&[head.as_bytes(), list].concat());
    }
}

fn requested() -> String {
    std::mem::take(&mut *REQUESTED.lock().unwrap()).join(" ")
}

unsafe fn memory_store(certificates: &[&[u8]]) -> Handle {
    const MEMORY: usize = 2;
    const ALWAYS: u32 = 4;
    unsafe {
        let store = CertOpenStore(MEMORY, 0, 0, 0, 0);
        for der in certificates {
            let (data, size) = (der.as_ptr(), der.len() as u32);
            let added = ptr::null_mut();
            assert!(CertAddEncodedCertificateToStore(store, X509, data, size, ALWAYS, added) != 0);
        }
        store
    }
}

fn context(der: &[u8]) -> Handle {
    // SAFETY: the size is its own.
    unsafe { CertCreateCertificateContext(X509, der.as_ptr(), der.len() as u32) }
}

fn chains() {
    const IGNORE_UNKNOWN: u32 = 0xF00;
    /// The first of January 2026, before any was revoked.
    const BEFORE: u64 = (1_767_225_600 + 11_644_473_600) * 10_000_000;
    let mut engine = 0;
    // SAFETY: the structures are the Windows ones and last as long as each call.
    let others = unsafe {
        let config = EngineConfig {
            size: size_of::<EngineConfig>() as u32,
            exclusive_root: memory_store(&[data!("raiz.der")]),
            ..Default::default()
        };
        assert!(CertCreateCertificateChainEngine(&config, &mut engine) != 0);
        memory_store(&[data!("intermedio.der"), data!("retirado.der")])
    };
    let check = |text: &str, der: &[u8], flags: u32, time: Option<u64>| {
        let mut chain = ptr::null();
        let time = time.as_ref().map_or(ptr::null(), ptr::from_ref);
        // SAFETY: same as above.
        unsafe {
            let (certificate, none) = (context(der), ptr::null());
            let found = &mut chain;
            let done =
                CertGetCertificateChain(engine, certificate, time, others, none, flags, 0, found);
            assert!(done != 0, "sin cadena");
            let verdict = |flags| {
                let parameters = PolicyParameters {
                    size: 16,
                    flags,
                    extra: 0,
                };
                let mut status = [24, 0, 0, 0, 0, 0];
                let base = ptr::without_provenance(1);
                CertVerifyCertificateChainPolicy(base, chain, &parameters, &mut status);
                status[1]
            };
            let errors = (*chain).errors;
            let (strict, lenient) = (verdict(0), verdict(IGNORE_UNKNOWN));
            println!(
                "{text}: cadena {errors:#x}, {strict:#x}, sin exigir saberlo {lenient:#x} [{}]",
                requested()
            );
        }
    };
    let good = data!("bueno.der");
    let revoked = data!("revocado.der");
    check("sin preguntar", revoked, 0, None);
    check("bueno, sin red", good, CHECK_END | ONLY_STORED, None);
    check("bueno", good, CHECK_END, None);
    check("bueno, toda la cadena", good, CHECK_CHAIN, None);
    check(
        "bueno, otra vez sin red",
        good,
        CHECK_CHAIN | ONLY_STORED,
        None,
    );
    check("revocado", revoked, CHECK_END, None);
    let signature = CHECK_END | IS_SIGNATURE;
    check("revocado, firmado antes", revoked, signature, Some(BEFORE));
    check("sin lista", data!("sin-lista.der"), CHECK_END, None);
    check("lista falsa", data!("lista-falsa.der"), CHECK_END, None);
    check("lista vieja", data!("lista-vieja.der"), CHECK_END, None);
    check("lista perdida", data!("lista-perdida.der"), CHECK_END, None);
    check(
        "lista perdida, enseguida",
        data!("lista-perdida.der"),
        CHECK_END,
        None,
    );
    check("sin servidor", data!("sin-servidor.der"), CHECK_END, None);
    check("lista de una parte", data!("parte.der"), CHECK_END, None);
    check(
        "lista de otra parte",
        data!("otra-parte.der"),
        CHECK_END,
        None,
    );
    let of_revoked = data!("de-retirado.der");
    check("de una autoridad retirada", of_revoked, CHECK_CHAIN, None);
    // Without its root, its addresses are not asked.
    engine_less(good, others);
}

fn engine_less(der: &[u8], others: Handle) {
    let mut chain: *const Chain = ptr::null();
    // SAFETY: same as above.
    unsafe {
        let (time, none) = (ptr::null(), ptr::null());
        let found = &mut chain;
        CertGetCertificateChain(0, context(der), time, others, none, CHECK_END, 0, found);
        println!(
            "sin su raíz: cadena {:#x} [{}]",
            (*chain).errors,
            requested()
        );
    }
}

fn directly() {
    const CERTIFICATES: u32 = 1;
    const ARE_CHAIN: u32 = 1;
    let (middle, root) = (context(data!("intermedio.der")), context(data!("raiz.der")));
    let withdrawn = context(data!("retirado.der"));
    let good = context(data!("bueno.der"));
    let revoked = context(data!("revocado.der"));
    for (text, list, flags) in [
        ("bueno", &[good, middle][..], ARE_CHAIN),
        ("revocado", &[revoked, middle], ARE_CHAIN),
        ("retirado", &[withdrawn, root], ARE_CHAIN),
        ("sin quien lo firma", &[good], 0),
    ] {
        let mut status = [24, 9, 9, 9, 9, 9];
        let count = list.len() as u32;
        // SAFETY: same as above.
        let done = unsafe {
            let list = list.as_ptr();
            CertVerifyRevocation(
                X509,
                CERTIFICATES,
                count,
                list,
                flags,
                ptr::null(),
                &mut status,
            )
        };
        println!(
            "preguntar por {text}: {done}, el {}, {:#x}, motivo {}",
            status[1], status[2], status[3]
        );
    }
}

fn trust(name: &str, program: &[u8]) {
    const GENERIC: [u8; 16] = [
        0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95,
        0xEE,
    ];
    const NO_WINDOW: u32 = 2;
    const IGNORE: u32 = 0;
    let path = std::env::temp_dir().join("firmado.dll");
    std::fs::write(&path, program).unwrap();
    let wide: Vec<u16> = path.to_str().unwrap().encode_utf16().chain([0]).collect();
    let file = File {
        size: size_of::<File>() as u32,
        path: wide.as_ptr(),
        handle: 0,
        subject: 0,
    };
    let mut data = Trust {
        size: size_of::<Trust>() as u32,
        policy: 0,
        subject: 0,
        window: NO_WINDOW,
        revocation: 0,
        kind: 1,
        file: &file,
        action: IGNORE,
        state: 0,
        url: 0,
        flags: 0,
        context: 0,
        settings: 0,
    };
    // SAFETY: same as above.
    let result = unsafe { WinVerifyTrust(-1, &GENERIC, &mut data) };
    println!("confianza de {name}: {result:#x}");
    std::fs::remove_file(path).unwrap();
}

fn programs() {
    // Other programs, given as arguments.
    let others: Vec<String> = std::env::args().skip(1).collect();
    for path in &others {
        trust(path, &std::fs::read(path).unwrap());
    }
    trust("lo de Microsoft", PROGRAM);
    let mut changed = PROGRAM.to_vec();
    changed[0x400] ^= 1;
    trust("lo cambiado", &changed);
    // The date is at the end: without it, the certificate has already expired.
    let mut undated = PROGRAM.to_vec();
    let last = undated.iter().rposition(|&byte| byte != 0).unwrap();
    undated[last] ^= 1;
    trust("lo que no tiene fecha", &undated);
    trust(
        "lo de una raíz desconocida",
        include_bytes!("../../certificados/firmado.bin"),
    );
}

fn main() {
    let listener = TcpListener::bind(SERVER).unwrap();
    std::thread::spawn(|| serve(listener));
    chains();
    directly();
    programs();
}
