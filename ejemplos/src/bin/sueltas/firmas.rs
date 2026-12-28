//! Certificates, signed programs and names, from `crypt32.dll` and `wintrust.dll`.

use crate::{error, hex, wide};
use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::ptr;

type Handle = usize;

#[repr(C)]
#[derive(Clone, Copy)]
struct Blob {
    size: u32,
    data: *const u8,
}

impl Blob {
    fn of(data: &[u8]) -> Self {
        Self {
            size: data.len() as u32,
            data: data.as_ptr(),
        }
    }

    unsafe fn bytes(&self) -> &[u8] {
        match self.data.is_null() {
            true => &[],
            false => unsafe { std::slice::from_raw_parts(self.data, self.size as usize) },
        }
    }
}

#[repr(C)]
struct Algorithm {
    id: *const c_char,
    parameters: Blob,
}

#[repr(C)]
struct Attributes {
    count: u32,
    list: *const Attribute,
}

#[repr(C)]
struct Attribute {
    id: *const c_char,
    count: u32,
    values: *const Blob,
}

/// `CMSG_SIGNER_INFO`.
#[repr(C)]
struct Signer {
    version: u32,
    issuer: Blob,
    serial: Blob,
    hash: Algorithm,
    encryption: Algorithm,
    signature: Blob,
    signed: Attributes,
    unsigned: Attributes,
}

/// `CERT_CONTEXT`.
#[repr(C)]
struct Context {
    encoding: u32,
    der: *const u8,
    size: u32,
    info: *const u8,
    store: Handle,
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
    fn CryptQueryObject(
        object_kind: u32,
        object: *const c_void,
        kinds: u32,
        formats: u32,
        flags: u32,
        encoding: *mut u32,
        kind: *mut u32,
        format: *mut u32,
        store: *mut Handle,
        message: *mut Handle,
        context: *mut *const Context,
    ) -> i32;
    fn CryptMsgGetParam(
        message: Handle,
        kind: u32,
        index: u32,
        target: *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn CryptMsgClose(message: Handle) -> i32;
    fn CertCloseStore(store: Handle, flags: u32) -> i32;
    fn CertFindCertificateInStore(
        store: Handle,
        encoding: u32,
        flags: u32,
        kind: u32,
        wanted: *const c_void,
        previous: *const Context,
    ) -> *const Context;
    fn CertFreeCertificateContext(context: *const Context) -> i32;
    fn CertGetCertificateContextProperty(
        context: *const Context,
        property: u32,
        target: *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn CertGetNameStringW(
        context: *const Context,
        kind: u32,
        flags: u32,
        parameter: *const c_void,
        target: *mut u16,
        size: u32,
    ) -> u32;
    fn CertNameToStrW(
        encoding: u32,
        name: *const Blob,
        kind: u32,
        target: *mut u16,
        size: u32,
    ) -> u32;
}

#[link(name = "wintrust", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinVerifyTrust(window: isize, action: *const [u8; 16], data: *mut Trust) -> u32;
}

const X509_AND_PKCS7: u32 = 0x1_0001;
const SIGNED: &[u8] = include_bytes!("../../../certificados/firmado.bin");
const PLAIN: &[u8] = include_bytes!("../../../certificados/bueno.der");
const ALL_KINDS: u32 = 0x3FFE;
const ALL_FORMATS: u32 = 0xE;

struct Opened {
    store: Handle,
    message: Handle,
    context: *const Context,
}

impl Drop for Opened {
    fn drop(&mut self) {
        unsafe {
            if self.store != 0 {
                CertCloseStore(self.store, 0);
            }
            if self.message != 0 {
                CryptMsgClose(self.message);
            }
            if !self.context.is_null() {
                CertFreeCertificateContext(self.context);
            }
        }
    }
}

fn open(what: &str, kind: u32, object: *const c_void, kinds: u32) -> Opened {
    let mut opened = Opened {
        store: 0,
        message: 0,
        context: ptr::null(),
    };
    let (mut encoding, mut found, mut format) = (9, 9, 9);
    let done = unsafe {
        CryptQueryObject(
            kind,
            object,
            kinds,
            ALL_FORMATS,
            0,
            &mut encoding,
            &mut found,
            &mut format,
            &mut opened.store,
            &mut opened.message,
            &mut opened.context,
        )
    };
    let error = if done == 0 { error() } else { 0 };
    println!(
        "{what}: {done} {error:#x}, codificación {encoding:#x}, contenido {found}, formato {format}, {} {} {}",
        opened.store != 0,
        opened.message != 0,
        !opened.context.is_null()
    );
    opened
}

/// The block, aligned to 8 as the structures require.
fn parameter(message: Handle, kind: u32, index: u32) -> Result<(Vec<u64>, usize), u32> {
    let mut size = 0;
    unsafe {
        if CryptMsgGetParam(message, kind, index, ptr::null_mut(), &mut size) == 0 {
            return Err(error());
        }
        let mut block = vec![0u64; (size as usize).div_ceil(8)];
        let target = block.as_mut_ptr().cast();
        match CryptMsgGetParam(message, kind, index, target, &mut size) {
            0 => Err(error()),
            _ => Ok((block, size as usize)),
        }
    }
}

fn text(id: *const c_char) -> String {
    unsafe { CStr::from_ptr(id) }.to_string_lossy().into_owned()
}

fn message(message: Handle) {
    for kind in [1, 5, 11] {
        let value = parameter(message, kind, 0).map(|(block, size)| (block[0] as u32, size));
        println!("parámetro {kind}: {value:?}");
    }
    let (inner, size) = parameter(message, 4, 0).unwrap();
    println!("contenido: {} ({size})", text(inner.as_ptr().cast()));
    for (kind, index) in [
        (3, 0),
        (6, 1),
        (10, 0),
        (12, 1),
        (12, 0),
        (27, 0),
        (2, 0),
        (29, 0),
    ] {
        let size = parameter(message, kind, index).map(|(_, size)| size);
        println!("parámetro {kind}, {index}: {size:x?}");
    }
    let (block, _) = parameter(message, 6, 0).unwrap();
    let signer = unsafe { &*block.as_ptr().cast::<Signer>() };
    unsafe {
        println!(
            "firmante: versión {}, emisor de {} bytes, serie {}, firma de {} bytes {}",
            signer.version,
            signer.issuer.size,
            hex(signer.serial.bytes()),
            signer.signature.size,
            hex(&signer.signature.bytes()[..8])
        );
        for algorithm in [&signer.hash, &signer.encryption] {
            let parameters = hex(algorithm.parameters.bytes());
            println!("algoritmo {} [{parameters}]", text(algorithm.id));
        }
        for attributes in [&signer.signed, &signer.unsigned] {
            println!("atributos: {}", attributes.count);
            for index in 0..attributes.count as usize {
                let attribute = &*attributes.list.add(index);
                let first = &*attribute.values;
                let start = &first.bytes()[..first.size.min(12) as usize];
                println!(
                    "  {} {} {}",
                    text(attribute.id),
                    attribute.count,
                    hex(start)
                );
            }
        }
    }
    let mut size = 5;
    let mut small = [0u64; 1];
    let done = unsafe { CryptMsgGetParam(message, 6, 0, small.as_mut_ptr().cast(), &mut size) };
    println!(
        "sin sitio: {done} {}, hace falta más: {}",
        error(),
        size > 136
    );
}

fn name(context: *const Context, kind: u32, flags: u32, parameter: *const c_void) -> String {
    let mut target = [0u16; 300];
    unsafe {
        let needed = CertGetNameStringW(context, kind, flags, parameter, ptr::null_mut(), 0);
        let size = target.len() as u32;
        let given = CertGetNameStringW(context, kind, flags, parameter, target.as_mut_ptr(), size);
        let text = String::from_utf16_lossy(&target[..given as usize - 1]);
        format!("{needed} {given} {text:?}")
    }
}

fn certificate(store: Handle, context: *const Context) {
    for kind in 1..=8 {
        println!("nombre {kind}: {}", name(context, kind, 0, ptr::null()));
    }
    println!("del emisor: {}", name(context, 4, 1, ptr::null()));
    for id in [c"2.5.4.10", c"2.5.4.6", c"1.2.3"] {
        println!("{id:?}: {}", name(context, 3, 0, id.as_ptr().cast()));
    }
    let kind = 0x0200_0003u32;
    println!(
        "al revés: {}",
        name(context, 2, 0, (&raw const kind).cast())
    );
    let mut short = [0u16; 5];
    let given = unsafe { CertGetNameStringW(context, 4, 0, ptr::null(), short.as_mut_ptr(), 5) };
    println!("corto: {given} {:?}", String::from_utf16_lossy(&short[..4]));

    let mut digest = Vec::new();
    for property in [3, 4, 20, 107, 2] {
        let mut value = [0u8; 64];
        let mut size = 64;
        let target = value.as_mut_ptr().cast();
        let done =
            unsafe { CertGetCertificateContextProperty(context, property, target, &mut size) };
        match done {
            0 => println!("propiedad {property}: {:#x}", error()),
            _ => println!("propiedad {property}: {}", hex(&value[..size as usize])),
        }
        if property == 3 {
            digest = value[..size as usize].to_vec();
        }
    }

    let find = |what: &str, kind: u32, wanted: *const c_void| unsafe {
        let found = CertFindCertificateInStore(store, X509_AND_PKCS7, 0, kind, wanted, ptr::null());
        match found.is_null() {
            true => println!("buscar {what}: {:#x}", error()),
            false => println!("buscar {what}: sí"),
        }
        CertFreeCertificateContext(found);
    };
    let (yes, no) = (wide("DE MI-OS"), wide("nadie"));
    find("cualquiera", 0, ptr::null());
    find(
        "resumen",
        0x1_0000,
        ptr::from_ref(&Blob::of(&digest)).cast(),
    );
    digest[0] ^= 1;
    find(
        "otro resumen",
        0x1_0000,
        ptr::from_ref(&Blob::of(&digest)).cast(),
    );
    find("nombre", 0x8_0007, yes.as_ptr().cast());
    find("nombre del emisor", 0x8_0004, yes.as_ptr().cast());
    find("nombre que no está", 0x8_0007, no.as_ptr().cast());
    find("el mismo", 0xD_0000, context.cast());
    find("su emisor", 0xC_0000, context.cast());
}

/// The names are built here to test all the kinds of text.
fn names() {
    fn item(tag: u8, content: &[u8]) -> Vec<u8> {
        assert!(content.len() < 128);
        [&[tag, content.len() as u8][..], content].concat()
    }
    let part =
        |id: &[u8], tag: u8, value: &[u8]| item(0x30, &[item(6, id), item(tag, value)].concat());
    let group = |parts: &[Vec<u8>]| item(0x31, &parts.concat());
    let one = |last: u8, value: &str| group(&[part(&[0x55, 4, last], 0x0C, value.as_bytes())]);
    let cases: [Vec<Vec<u8>>; 5] = [
        vec![
            one(6, "ES"),
            one(10, "Uno, S.A."),
            one(3, "a \"b\" c"),
            one(8, "a;b"),
        ],
        vec![
            one(11, " esp "),
            one(7, "a+b"),
            one(5, "#1"),
            one(9, "calle=1"),
            one(12, "t"),
        ],
        vec![
            one(42, "g"),
            one(4, "s"),
            one(17, "p"),
            one(13, "d"),
            one(3, ""),
            one(3, "<a>"),
        ],
        vec![
            group(&[
                part(&[0x55, 4, 3], 0x0C, b"uno"),
                part(&[0x55, 4, 11], 0x13, b"dos"),
            ]),
            group(&[part(&[0x55, 4, 3], 0x1E, &[0, b'x', 0, b'y'])]),
            group(&[part(&[0x2A, 3, 4], 0x0C, b"raro")]),
        ],
        vec![],
    ];
    for case in &cases {
        let name = item(0x30, &case.concat());
        let blob = Blob::of(&name);
        for kind in [
            1,
            2,
            3,
            0x4000_0003,
            0x0800_0003,
            0x1000_0003,
            0x2000_0003,
            0x0200_0003,
        ] {
            let mut target = [0u16; 200];
            let given = unsafe { CertNameToStrW(1, &blob, kind, target.as_mut_ptr(), 200) };
            let text = String::from_utf16_lossy(&target[..given as usize - 1]);
            println!("{kind:#x}: {given} {text:?}");
        }
    }
}

pub fn trust(path: &Path) -> String {
    /// `WINTRUST_ACTION_GENERIC_VERIFY_V2`.
    const GENERIC: [u8; 16] = [
        0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95,
        0xEE,
    ];
    const NO_WINDOW: u32 = 2;
    const CACHE_ONLY: u32 = 0x1000;
    const VERIFY: u32 = 1;
    const CLOSE: u32 = 2;
    let path = wide(path.to_str().unwrap());
    let file = File {
        size: size_of::<File>() as u32,
        path: path.as_ptr(),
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
        action: VERIFY,
        state: 0,
        url: 0,
        flags: CACHE_ONLY,
        context: 0,
        settings: 0,
    };
    unsafe {
        let result = WinVerifyTrust(-1, &GENERIC, &mut data);
        let error = error();
        data.action = CLOSE;
        let closed = WinVerifyTrust(-1, &GENERIC, &mut data);
        format!("{result:#x} {error:#x}, al cerrar {closed}")
    }
}

pub fn run(folder: &Path) {
    let write = |name: &str, data: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, data).unwrap();
        path
    };
    let signed = write("firmado.exe", SIGNED);
    // The hash changes with any byte that is not part of the signature.
    let mut changed = SIGNED.to_vec();
    changed[0x400] ^= 1;
    let changed = write("cambiado.exe", &changed);
    // Without the entry that says where the signature is, and without the signature.
    let start = u32::from_le_bytes(SIGNED[0x3C..0x40].try_into().unwrap()) as usize;
    let entry = start + 24 + 112 + 4 * 8;
    let table = u32::from_le_bytes(SIGNED[entry..entry + 4].try_into().unwrap()) as usize;
    let mut plain = SIGNED[..table].to_vec();
    plain[entry..entry + 8].fill(0);
    let plain = write("sin-firma.exe", &plain);
    let text = write("texto.txt", b"hola");
    let missing = folder.join("no-esta.exe");
    let files = [&signed, &changed, &plain, &text, &missing];

    for path in files {
        let name = path.file_name().unwrap().to_str().unwrap();
        println!("confianza de {name}: {}", trust(path));
    }
    for path in files {
        let name = path.file_name().unwrap().to_str().unwrap();
        let path = wide(path.to_str().unwrap());
        open(name, 1, path.as_ptr().cast(), 1 << 10);
    }

    let loose = &SIGNED[table + 8..];
    drop(open(
        "certificado",
        2,
        ptr::from_ref(&Blob::of(PLAIN)).cast(),
        ALL_KINDS,
    ));
    drop(open(
        "firma suelta",
        2,
        ptr::from_ref(&Blob::of(loose)).cast(),
        ALL_KINDS,
    ));
    drop(open(
        "nada",
        2,
        ptr::from_ref(&Blob::of(b"hola")).cast(),
        ALL_KINDS,
    ));

    let path = wide(signed.to_str().unwrap());
    let opened = open("firmado", 1, path.as_ptr().cast(), 1 << 10);
    message(opened.message);
    let (identity, _) = parameter(opened.message, 7, 0).unwrap();
    let found = unsafe {
        let wanted = identity.as_ptr().cast();
        CertFindCertificateInStore(
            opened.store,
            X509_AND_PKCS7,
            0,
            0xB_0000,
            wanted,
            ptr::null(),
        )
    };
    assert!(!found.is_null(), "no está el certificado de quien firma");
    println!("certificado de {} bytes", unsafe { (*found).size });
    certificate(opened.store, found);
    unsafe { CertFreeCertificateContext(found) };
    names();
    println!("cerrar nada: {}", unsafe { CryptMsgClose(0) });
}
