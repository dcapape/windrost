//! The part of `certutil` that works with certificates: showing them, checking them, and the stores
//! of the system. What reads them and keeps them is `crypt32.dll`.

use super::certutil::{from_base64, hex_line, not_read, to_hex, wrong};
use ordenes::line::{function, wide};
use ordenes::{Result, say};
use std::ffi::{CStr, c_void};
use std::{fs, ptr, slice};

mod keys;

/// `CRYPT_DATA_BLOB`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Blob {
    size: u32,
    data: *const u8,
}

/// `CRYPT_ALGORITHM_IDENTIFIER`.
#[repr(C)]
struct Algorithm {
    id: *const u8,
    parameters: Blob,
}

/// `CRYPT_BIT_BLOB`.
#[repr(C)]
struct Bits {
    data: Blob,
    unused: u32,
}

/// `CERT_EXTENSION`.
#[repr(C)]
struct Extension {
    id: *const u8,
    critical: i32,
    value: Blob,
}

/// `CERT_INFO`.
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
    issuer_id: Bits,
    subject_id: Bits,
    extension_count: u32,
    extensions: *const Extension,
}

/// `CERT_CONTEXT`.
#[repr(C)]
struct Context {
    encoding: u32,
    der: Encoded,
    info: *const Info,
    store: usize,
}

/// Like `Blob`, with the address first.
#[repr(C)]
#[derive(Clone, Copy)]
struct Encoded {
    data: *const u8,
    size: u32,
}

/// `CERT_CHAIN_ELEMENT`, as far as it is looked at.
#[repr(C)]
struct Element {
    size: u32,
    certificate: *const Context,
    errors: u32,
}

/// `CERT_SIMPLE_CHAIN`, likewise.
#[repr(C)]
struct SimpleChain {
    size: u32,
    errors: u32,
    information: u32,
    count: u32,
    elements: *const *const Element,
}

/// `CERT_CHAIN_CONTEXT`, likewise.
#[repr(C)]
struct Chain {
    size: u32,
    errors: u32,
    information: u32,
    count: u32,
    chains: *const *const SimpleChain,
}

/// `CERT_CHAIN_POLICY_PARA`.
#[repr(C)]
struct PolicyParameters {
    size: u32,
    flags: u32,
    extra: usize,
}

/// `CERT_CHAIN_POLICY_STATUS`.
#[repr(C)]
#[derive(Default)]
struct PolicyStatus {
    size: u32,
    error: u32,
    chain: i32,
    element: i32,
    extra: usize,
}

/// `CRYPT_OID_INFO`, as far as it is looked at.
#[repr(C)]
struct KnownId {
    size: u32,
    id: *const u8,
    name: *const u16,
}

const _: () = {
    assert!(size_of::<Info>() == 208 && size_of::<Context>() == 40);
    assert!(size_of::<SimpleChain>() == 24 && size_of::<Chain>() == 24);
};

macro_rules! library {
    ($($library:literal { $(
        $field:ident: $name:literal = fn($($argument:ty),*) -> $result:ty;
    )* })*) => {
        /// The functions of these libraries, which are only loaded for this.
        struct Library { $($($field: unsafe extern "system" fn($($argument),*) -> $result,)*)* }

        impl Library {
            fn load() -> Option<Self> {
                // SAFETY: they are the signatures of those functions.
                Some(Self { $($($field: unsafe {
                    let found = function($library, $name)?;
                    std::mem::transmute::<
                        *const c_void,
                        unsafe extern "system" fn($($argument),*) -> $result,
                    >(found)
                },)*)* })
            }
        }
    };
}

library! {
c"crypt32.dll" {
    open: c"CertOpenStore" = fn(usize, u32, usize, u32, *const c_void) -> usize;
    each: c"CertEnumCertificatesInStore" = fn(usize, *const Context) -> *const Context;
    create: c"CertCreateCertificateContext" = fn(u32, *const u8, u32) -> *const Context;
    copy: c"CertDuplicateCertificateContext" = fn(*const Context) -> *const Context;
    add: c"CertAddCertificateContextToStore" =
        fn(usize, *const Context, u32, *mut *const Context) -> i32;
    delete: c"CertDeleteCertificateFromStore" = fn(*const Context) -> i32;
    name: c"CertNameToStrW" = fn(u32, *const Blob, u32, *mut u16, u32) -> u32;
    simple_name: c"CertGetNameStringW" =
        fn(*const Context, u32, u32, *const u8, *mut u16, u32) -> u32;
    property: c"CertGetCertificateContextProperty" =
        fn(*const Context, u32, *mut u8, *mut u32) -> i32;
    key_length: c"CertGetPublicKeyLength" = fn(u32, *const KeyInfo) -> u32;
    verify: c"CryptVerifyCertificateSignatureEx" =
        fn(usize, u32, u32, *const Context, u32, *const Context, u32, usize) -> i32;
    chain: c"CertGetCertificateChain" = fn(
        usize, *const Context, *const u64, usize, *const [usize; 4], u32, usize, *mut *const Chain
    ) -> i32;
    judge: c"CertVerifyCertificateChainPolicy" =
        fn(usize, *const Chain, *const PolicyParameters, *mut PolicyStatus) -> i32;
    find_id: c"CryptFindOIDInfo" = fn(u32, *const u8, u32) -> *const KnownId;
    stores: c"CertEnumSystemStore" = fn(u32, usize, *mut Vec<String>, OnStore) -> i32;
    key_of: c"CryptAcquireCertificatePrivateKey" =
        fn(*const Context, u32, usize, *mut usize, *mut u32, *mut i32) -> i32;
    find_key: c"CryptFindCertificateKeyProvInfo" = fn(*const Context, u32, usize) -> i32;
    public: c"CryptImportPublicKeyInfoEx2" =
        fn(u32, *const KeyInfo, u32, usize, *mut usize) -> i32;
    is_pfx: c"PFXIsPFXBlob" = fn(*const Blob) -> i32;
    unlocks: c"PFXVerifyPassword" = fn(*const Blob, *const u16, u32) -> i32;
    import: c"PFXImportCertStore" = fn(*const Blob, *const u16, u32) -> usize;
    export: c"PFXExportCertStoreEx" = fn(usize, *mut Blob, *const u16, usize, u32) -> i32;
}
c"ncrypt.dll" {
    open_provider: c"NCryptOpenStorageProvider" = fn(*mut usize, *const u16, u32) -> i32;
    open_key: c"NCryptOpenKey" = fn(usize, *mut usize, *const u16, u32, u32) -> i32;
    each_key: c"NCryptEnumKeys" = fn(
        usize, *const u16, *mut *const keys::KeyName, *mut *mut c_void, u32
    ) -> i32;
    delete_key: c"NCryptDeleteKey" = fn(usize, u32) -> i32;
    key_property: c"NCryptGetProperty" =
        fn(usize, *const u16, *mut u8, u32, *mut u32, u32) -> i32;
    sign: c"NCryptSignHash" = fn(
        usize, *const *const u16, *const u8, u32, *mut u8, u32, *mut u32, u32
    ) -> i32;
    free: c"NCryptFreeObject" = fn(usize) -> i32;
    free_buffer: c"NCryptFreeBuffer" = fn(*mut c_void) -> i32;
}
c"bcrypt.dll" {
    check: c"BCryptVerifySignature" = fn(
        usize, *const *const u16, *const u8, u32, *const u8, u32, u32
    ) -> i32;
    free_public: c"BCryptDestroyKey" = fn(usize) -> i32;
}
}

/// `CERT_PUBLIC_KEY_INFO`, which starts with it and is inside `Info`.
type KeyInfo = Algorithm;
type OnStore =
    unsafe extern "system" fn(*const u16, u32, *const u8, *const u8, *mut Vec<String>) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToLocalFileTime(time: *const [u32; 2], local: *mut [u32; 2]) -> i32;
    fn FileTimeToSystemTime(time: *const [u32; 2], parts: *mut [u16; 8]) -> i32;
}

const X509: u32 = 1;
const PKCS7: u32 = 0x1_0000;
const SHA1: u32 = 3;
const MD5: u32 = 4;
const KEY_ID: u32 = 20;
const SHA256: u32 = 107;

const NOT_FOUND: u32 = 0x8009_0011;
const EXISTS: u32 = 0x8009_2005;

/// What `certutil` is asked for besides the files.
#[derive(Default)]
pub struct Options {
    pub force: bool,
    pub user: bool,
    pub verbose: bool,
    /// That of a `.pfx`. If it is needed and it is not here, it is asked for.
    pub password: Option<String>,
}

const STORES: [(&str, &str); 8] = [
    ("My", "Personal"),
    ("Root", "Trusted Root Certification Authorities"),
    ("Trust", "Enterprise Trust"),
    ("CA", "Intermediate Certification Authorities"),
    ("TrustedPublisher", "Trusted Publishers"),
    ("Disallowed", "Untrusted Certificates"),
    ("AuthRoot", "Third-Party Root Certification Authorities"),
    ("TrustedPeople", "Trusted People"),
];

/// The name of a store and, between quotes, what it is called for people.
fn title(name: &str) -> String {
    let known = STORES.iter().find(|one| one.0.eq_ignore_ascii_case(name));
    match known {
        Some((name, title)) => format!("{name} \"{title}\""),
        None => name.to_owned(),
    }
}

fn last_error() -> u32 {
    match std::io::Error::last_os_error().raw_os_error() {
        // The usual ones are said as one of the others.
        Some(code @ 1..=0xFFFF) => 0x8007_0000 | code as u32,
        Some(code) => code as u32,
        None => 0x8000_4005,
    }
}

unsafe fn bytes<'a>(blob: Blob) -> &'a [u8] {
    match blob.data.is_null() {
        true => &[],
        // SAFETY: the caller gives one of `crypt32.dll`.
        false => unsafe { slice::from_raw_parts(blob.data, blob.size as usize) },
    }
}

unsafe fn ascii<'a>(text: *const u8) -> &'a str {
    // SAFETY: the caller gives one that ends in a null.
    unsafe { CStr::from_ptr(text.cast()) }
        .to_str()
        .unwrap_or("")
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// `12/31/2026 5:30 PM`, in the time zone of the computer.
fn date(time: [u32; 2]) -> String {
    let (mut local, mut parts) = ([0; 2], [0; 8]);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        FileTimeToLocalFileTime(&time, &mut local);
        FileTimeToSystemTime(&local, &mut parts);
    }
    let [year, month, _, day, hour, minute, ..] = parts;
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = (hour + 11) % 12 + 1;
    format!("{month}/{day}/{year} {hour}:{minute:02} {half}")
}

/// A certificate, which is released at the end.
struct Certificate<'a>(&'a Library, *const Context);

impl Certificate<'_> {
    fn info(&self) -> &Info {
        // SAFETY: a context always has one, which lasts as long as it does.
        unsafe { &*(*self.1).info }
    }

    fn der(&self) -> &[u8] {
        // SAFETY: likewise.
        unsafe {
            let der = (*self.1).der;
            slice::from_raw_parts(der.data, der.size as usize)
        }
    }

    fn property(&self, id: u32) -> String {
        let mut data = [0; 64];
        let mut size = data.len() as u32;
        // SAFETY: the size is that of the buffer.
        match unsafe { (self.0.property)(self.1, id, data.as_mut_ptr(), &mut size) } {
            0 => String::new(),
            _ => to_hex(&data[..size as usize]),
        }
    }

    /// From the most significant byte.
    fn serial(&self) -> String {
        // SAFETY: it is of the context.
        let mut serial = unsafe { bytes(self.info().serial) }.to_vec();
        serial.reverse();
        to_hex(&serial)
    }

    /// The parts of a name, from the first to the last or the other way round.
    fn name(&self, name: &Blob, separator: &str) -> String {
        const OID_NAMES: u32 = 3;
        const NO_QUOTES: u32 = 0x1000_0000;
        const ONE_PER_LINE: u32 = 0x0800_0000;
        const REVERSED: u32 = 0x0200_0000;
        let kind = OID_NAMES
            | REVERSED
            | if separator == ", " {
                0
            } else {
                ONE_PER_LINE | NO_QUOTES
            };
        // SAFETY: first the size is asked for, and then it has that size.
        let name = unsafe {
            let size = (self.0.name)(X509, name, kind, ptr::null_mut(), 0);
            let mut units = vec![0; size as usize];
            (self.0.name)(X509, name, kind, units.as_mut_ptr(), size);
            text(&units)
        };
        match separator {
            ", " => name,
            _ => name.replace("\r\n", separator),
        }
    }

    /// The most readable one.
    fn title(&self) -> String {
        const DISPLAY: u32 = 4;
        let mut units = [0; 256];
        // SAFETY: the size is that of the buffer.
        unsafe {
            let size = units.len() as u32;
            (self.0.simple_name)(self.1, DISPLAY, 0, ptr::null(), units.as_mut_ptr(), size);
        }
        text(&units)
    }

    fn is_root(&self) -> bool {
        let info = self.info();
        // SAFETY: they are of the context.
        unsafe { bytes(info.issuer) == bytes(info.subject) }
    }

    fn signs_itself(&self) -> bool {
        const CERTIFICATE: u32 = 2;
        // SAFETY: the context is valid.
        unsafe { (self.0.verify)(0, X509, CERTIFICATE, self.1, CERTIFICATE, self.1, 0, 0) != 0 }
    }

    fn extensions(&self) -> &[Extension] {
        let info = self.info();
        match info.extension_count {
            0 => &[],
            // SAFETY: they are of the context.
            count => unsafe { slice::from_raw_parts(info.extensions, count as usize) },
        }
    }

    fn is_authority(&self) -> bool {
        // SAFETY: they are of the context.
        let found = self
            .extensions()
            .iter()
            .find(|one| unsafe { ascii(one.id) } == "2.5.29.19");
        // SAFETY: likewise.
        found.is_some_and(|one| der::authority(unsafe { bytes(one.value) }).0)
    }

    /// Whether it is the one that the user asks for: by its place, its hash, its serial number, the
    /// identifier of its key or its name.
    fn is(&self, wanted: &str, place: usize) -> bool {
        let plain = wanted.replace([' ', ':'], "").to_lowercase();
        if plain.len() < 8 && plain.bytes().all(|byte| byte.is_ascii_digit()) {
            return plain.parse() == Ok(place);
        }
        self.property(SHA1) == plain
            || self.serial() == plain
            || self.property(KEY_ID) == plain
            || self.title().to_lowercase() == wanted.to_lowercase()
    }

    fn show_short(&self) {
        let info = self.info();
        say!("Serial Number: {}", self.serial());
        say!("Issuer: {}", self.name(&info.issuer, ", "));
        say!(" NotBefore: {}", date(info.not_before));
        say!(" NotAfter: {}", date(info.not_after));
        say!("Subject: {}", self.name(&info.subject, ", "));
        self.show_root();
        say!("Cert Hash(sha1): {}", self.property(SHA1));
    }

    fn show_root(&self) {
        if !self.is_root() {
            say!("Non-root Certificate");
        } else if self.signs_itself() {
            say!("Signature matches Public Key");
            say!("Root Certificate: Subject matches Issuer");
        } else {
            say!("Signature does NOT match Public Key");
        }
    }

    fn show_algorithm(&self, algorithm: &Algorithm) {
        // SAFETY: they are of the context.
        let (id, parameters) = unsafe { (ascii(algorithm.id), bytes(algorithm.parameters)) };
        say!("    Algorithm ObjectId: {id}{}", self.0.name_of(id));
        if !parameters.is_empty() {
            say!("    Algorithm Parameters:");
            say!("    {}", spaced(parameters));
        }
    }

    fn show_whole(&self) {
        let info = self.info();
        say!("X509 Certificate:");
        say!("Version: {}", info.version + 1);
        say!("Serial Number: {}", self.serial());
        say!("Signature Algorithm:");
        self.show_algorithm(&info.signature);
        say!("Issuer:");
        say!("    {}", self.name(&info.issuer, "\r\n    "));
        say!("");
        say!(" NotBefore: {}", date(info.not_before));
        say!(" NotAfter: {}", date(info.not_after));
        say!("");
        say!("Subject:");
        say!("    {}", self.name(&info.subject, "\r\n    "));
        say!("");
        say!("Public Key Algorithm:");
        self.show_algorithm(&info.key_algorithm);
        // SAFETY: the key goes right after its algorithm, as that function wants it.
        let length = unsafe { (self.0.key_length)(X509, &info.key_algorithm) };
        say!("Public Key Length: {length} bits");
        say!("Public Key: UnusedBits = {}", info.key.unused);
        // SAFETY: it is of the context.
        show_bytes(unsafe { bytes(info.key.data) });
        let extensions = self.extensions();
        if !extensions.is_empty() {
            say!("Certificate Extensions: {}", extensions.len());
        }
        for one in extensions {
            // SAFETY: likewise.
            let (id, value) = unsafe { (ascii(one.id), bytes(one.value)) };
            let (critical, mark) = match one.critical {
                0 => (0, ""),
                _ => (1, "(Critical)"),
            };
            let size = value.len();
            say!("    {id}: Flags = {critical}{mark}, Length = {size:x}");
            say!("    {}", self.0.name_of(id).trim_start());
            match der::extension(id, value, &|id| self.0.name_of(id)) {
                Some(lines) => {
                    for line in lines {
                        say!("        {line}");
                    }
                }
                None => show_bytes(value),
            }
            say!("");
        }
        self.show_root();
        say!("Key Id Hash(rfc-sha1): {}", self.property(KEY_ID));
        say!("Cert Hash(md5): {}", self.property(MD5));
        say!("Cert Hash(sha1): {}", self.property(SHA1));
        say!("Cert Hash(sha256): {}", self.property(SHA256));
    }

    fn show(&self, options: &Options) {
        match options.verbose {
            true => self.show_whole(),
            false => self.show_short(),
        }
    }
}

impl Drop for Certificate<'_> {
    fn drop(&mut self) {
        if let Some(free) = function(c"crypt32.dll", c"CertFreeCertificateContext") {
            // SAFETY: it is its signature, and nobody uses the certificate afterwards.
            unsafe {
                let free = std::mem::transmute::<
                    *const c_void,
                    unsafe extern "system" fn(*const Context) -> i32,
                >(free);
                free(self.1);
            }
        }
    }
}

fn spaced(data: &[u8]) -> String {
    let data: Vec<String> = data.iter().map(|byte| format!("{byte:02x}")).collect();
    data.join(" ")
}

fn show_bytes(data: &[u8]) {
    for (index, line) in data.chunks(16).enumerate() {
        say!("    {}", hex_line(index * 16, line).trim_end());
    }
}

/// How the rest of the certificate is written: each thing with its kind and its size before.
mod der {
    pub struct Reader<'a>(pub &'a [u8]);

    impl<'a> Iterator for Reader<'a> {
        type Item = (u8, &'a [u8]);

        fn next(&mut self) -> Option<Self::Item> {
            let (&[tag, first], rest) = self.0.split_first_chunk::<2>()?;
            let (size, rest) = match first {
                0..=0x7F => (first as usize, rest),
                0x81..=0x84 => {
                    let (size, rest) = rest.split_at_checked(first as usize & 0xF)?;
                    let size = size.iter().fold(0, |all, &byte| all << 8 | byte as usize);
                    (size, rest)
                }
                _ => return None,
            };
            let (content, rest) = rest.split_at_checked(size)?;
            self.0 = rest;
            Some((tag, content))
        }
    }

    const SEQUENCE: u8 = 0x30;
    const BOOLEAN: u8 = 1;
    const INTEGER: u8 = 2;
    const BITS: u8 = 3;
    const OCTETS: u8 = 4;
    const ID: u8 = 6;

    fn inside(data: &[u8], tag: u8) -> Option<Reader<'_>> {
        let (found, content) = Reader(data).next()?;
        (found == tag).then_some(Reader(content))
    }

    /// Whether it can sign others, and how many authorities can go below.
    pub fn authority(data: &[u8]) -> (bool, Option<usize>) {
        let mut result = (false, None);
        for (tag, content) in inside(data, SEQUENCE).into_iter().flatten() {
            match tag {
                BOOLEAN => result.0 = content != [0],
                INTEGER => {
                    let number = content.iter();
                    result.1 = Some(number.fold(0, |all, &byte| all << 8 | byte as usize));
                }
                _ => {}
            }
        }
        result
    }

    pub fn id(data: &[u8]) -> String {
        let mut numbers = Vec::new();
        let mut number = 0_u64;
        for &byte in data {
            number = number << 7 | (byte & 0x7F) as u64;
            if byte & 0x80 == 0 {
                if numbers.is_empty() {
                    let first = (number / 40).min(2);
                    numbers.push(first.to_string());
                    number -= first * 40;
                }
                numbers.push(number.to_string());
                number = 0;
            }
        }
        numbers.join(".")
    }

    /// A name of a server, an address and the like.
    fn other_name(tag: u8, content: &[u8]) -> String {
        let text = String::from_utf8_lossy(content);
        match (tag, content.len()) {
            (0x81, _) => format!("RFC822 Name={text}"),
            (0x82, _) => format!("DNS Name={text}"),
            (0x86, _) => format!("URL={text}"),
            (0x87, 4) => {
                let bytes: [u8; 4] = content.try_into().unwrap_or_default();
                format!("IP Address={}", std::net::Ipv4Addr::from(bytes))
            }
            (0x87, 16) => {
                let bytes: [u8; 16] = content.try_into().unwrap_or_default();
                format!("IP Address={}", std::net::Ipv6Addr::from(bytes))
            }
            _ => format!("Other Name={}", super::spaced(content)),
        }
    }

    /// The addresses that are somewhere inside.
    fn addresses(data: &[u8], found: &mut Vec<String>) {
        for (tag, content) in Reader(data) {
            match tag {
                0x86 => found.push(format!("    {}", other_name(tag, content))),
                // What has other things inside.
                _ if tag & 0x20 != 0 => addresses(content, found),
                _ => {}
            }
        }
    }

    /// The usual ones, in words. `None` for the rest.
    pub fn extension(
        id: &str,
        data: &[u8],
        name_of: &dyn Fn(&str) -> String,
    ) -> Option<Vec<String>> {
        const USAGES: [&str; 9] = [
            "Digital Signature",
            "Non-Repudiation",
            "Key Encipherment",
            "Data Encipherment",
            "Key Agreement",
            "Certificate Signing",
            "CRL Signing",
            "Encipher Only",
            "Decipher Only",
        ];
        let named = |content: &[u8]| {
            let id = self::id(content);
            let name = name_of(&id);
            match name.trim_start() {
                "" => id,
                name => format!("{name} ({id})"),
            }
        };
        Some(match id {
            "2.5.29.19" => {
                let (is_authority, longest) = authority(data);
                let kind = if is_authority { "CA" } else { "End Entity" };
                let longest = longest.map_or("None".into(), |longest| longest.to_string());
                vec![
                    format!("Subject Type={kind}"),
                    format!("Path Length Constraint={longest}"),
                ]
            }
            "2.5.29.15" => {
                // The first byte is how many bits are left over at the end.
                let bits = inside(data, BITS)?.0.get(1..)?;
                let has = |at: usize| bits.get(at / 8).is_some_and(|b| b & 0x80 >> (at % 8) != 0);
                let names = USAGES.iter().enumerate().filter(|(at, _)| has(*at));
                let names: Vec<&str> = names.map(|(_, name)| *name).collect();
                vec![format!("{} ({})", names.join(", "), super::spaced(bits))]
            }
            "2.5.29.37" => inside(data, SEQUENCE)?.map(|(_, id)| named(id)).collect(),
            "2.5.29.14" => vec![super::to_hex(inside(data, OCTETS)?.0)],
            "2.5.29.35" => {
                let key = inside(data, SEQUENCE)?.find(|(tag, _)| *tag == 0x80)?;
                vec![format!("KeyID={}", super::to_hex(key.1))]
            }
            "2.5.29.17" | "2.5.29.18" => inside(data, SEQUENCE)?
                .map(|(tag, content)| other_name(tag, content))
                .collect(),
            "2.5.29.31" | "1.3.6.1.5.5.7.1.1" => {
                let mut lines = Vec::new();
                for (index, (_, one)) in inside(data, SEQUENCE)?.enumerate() {
                    let number = index + 1;
                    let method = Reader(one).next().filter(|(tag, _)| *tag == ID);
                    lines.push(match method {
                        Some((_, id)) => format!("[{number}]{}", named(id)),
                        None => format!("[{number}]CRL Distribution Point"),
                    });
                    addresses(one, &mut lines);
                }
                lines
            }
            "2.5.29.32" => {
                let policies = inside(data, SEQUENCE)?;
                let ids = policies.filter_map(|(_, one)| Reader(one).next());
                ids.enumerate()
                    .map(|(index, id)| {
                        format!("[{}]Policy Identifier={}", index + 1, self::id(id.1))
                    })
                    .collect()
            }
            _ => return None,
        })
    }
}

impl Library {
    /// What an identifier is called, with a blank before.
    fn name_of(&self, id: &str) -> String {
        const BY_ID: u32 = 1;
        // Those that `crypt32.dll` may not know.
        let known = match id {
            "2.5.29.14" => "Subject Key Identifier",
            "2.5.29.15" => "Key Usage",
            "2.5.29.17" => "Subject Alternative Name",
            "2.5.29.18" => "Issuer Alternative Name",
            "2.5.29.19" => "Basic Constraints",
            "2.5.29.30" => "Name Constraints",
            "2.5.29.31" => "CRL Distribution Points",
            "2.5.29.32" => "Certificate Policies",
            "2.5.29.35" => "Authority Key Identifier",
            "2.5.29.37" => "Enhanced Key Usage",
            "1.3.6.1.5.5.7.1.1" => "Authority Information Access",
            "1.3.6.1.5.5.7.48.1" => "On-line Certificate Status Protocol",
            "1.3.6.1.5.5.7.48.2" => "Certification Authority Issuer",
            "1.3.6.1.4.1.11129.2.4.2" => "SCT List",
            "1.3.6.1.5.5.7.3.1" => "Server Authentication",
            "1.3.6.1.5.5.7.3.2" => "Client Authentication",
            "1.3.6.1.5.5.7.3.3" => "Code Signing",
            "1.3.6.1.5.5.7.3.4" => "Secure Email",
            "1.3.6.1.5.5.7.3.8" => "Time Stamping",
            "1.3.6.1.5.5.7.3.9" => "OCSP Signing",
            _ => "",
        };
        if !known.is_empty() {
            return format!(" {known}");
        }
        let id: Vec<u8> = id.bytes().chain([0]).collect();
        // SAFETY: the text ends in a null, and what it returns is never released.
        unsafe {
            let found = (self.find_id)(BY_ID, id.as_ptr(), 0);
            if found.is_null() || (*found).name.is_null() {
                return String::new();
            }
            let units = (0..256).map(|at| *(*found).name.add(at));
            let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
            format!(" {}", String::from_utf16_lossy(&units))
        }
    }

    /// `None` if there is no such store.
    fn open_store(&self, name: &str, options: &Options, flags: u32) -> usize {
        const SYSTEM: usize = 10;
        let place = if options.user { 0x1_0000 } else { 0x2_0000 };
        // SAFETY: the name ends in a null.
        unsafe { (self.open)(SYSTEM, 0, 0, place | flags, wide(name).as_ptr().cast()) }
    }

    fn all(&self, store: usize) -> Vec<Certificate<'_>> {
        let mut all = Vec::new();
        let mut last = ptr::null();
        loop {
            // SAFETY: each one is released when asking for the next, and that is why it is copied.
            unsafe {
                last = (self.each)(store, last);
                if last.is_null() {
                    return all;
                }
                all.push(Certificate(self, (self.copy)(last)));
            }
        }
    }

    /// Those of a file, whatever its kind: one, several one after another as text, or a message
    /// that only carries them.
    fn read(&self, order: &str, path: &str) -> Result<Vec<Certificate<'_>>> {
        const MESSAGE: usize = 5;
        let data = fs::read(path).map_err(|error| not_read(order, error))?;
        let mut parts = Vec::new();
        if let Ok(text) = std::str::from_utf8(&data) {
            let mut rest = text;
            while let Some(start) = rest.find("-----BEGIN ") {
                rest = &rest[start..];
                let (Some(line), Some(end)) = (rest.find('\n'), rest.find("-----END ")) else {
                    break;
                };
                if line < end {
                    let kind = &rest[11..line];
                    if kind.contains("CERTIFICATE-") || kind.contains("PKCS7") {
                        parts.extend(from_base64(&rest[line..end]));
                    }
                }
                rest = &rest[end + 9..];
            }
            if parts.is_empty() {
                parts.extend(from_base64(text));
            }
        }
        if parts.is_empty() {
            parts.push(data);
        }
        let mut found = Vec::new();
        for part in parts {
            let size = part.len() as u32;
            // SAFETY: the sizes are those of the data, which last during the calls.
            unsafe {
                let one = (self.create)(X509, part.as_ptr(), size);
                if !one.is_null() {
                    found.push(Certificate(self, one));
                    continue;
                }
                let blob = Blob {
                    size,
                    data: part.as_ptr(),
                };
                let store = (self.open)(MESSAGE, X509 | PKCS7, 0, 0, (&raw const blob).cast());
                if store != 0 {
                    found.extend(self.all(store));
                }
            }
        }
        match found.is_empty() {
            true => Err(wrong(order, 0x8009_2009, "")),
            false => Ok(found),
        }
    }

    /// Checks one, whose others may be in between. In detail, it also asks whoever issued them
    /// whether they have been revoked.
    fn check(&self, one: &Certificate, others: &[Certificate], in_detail: bool) -> u32 {
        const REVOCATION_EXCEPT_ROOT: u32 = 0x4000_0000;
        /// Not knowing whether they have been revoked is said, but is not a failure.
        const IGNORE_UNKNOWN: u32 = 0xF00;
        const MEMORY: usize = 2;
        const BASE: usize = 1;
        const ALWAYS: u32 = 4;
        // SAFETY: the sizes are those of each structure, and the certificates are valid.
        unsafe {
            let store = (self.open)(MEMORY, 0, 0, 0, ptr::null());
            for other in others {
                (self.add)(store, other.1, ALWAYS, ptr::null_mut());
            }
            let mut chain = ptr::null();
            // Without asking for any usage.
            let parameters = [size_of::<[usize; 4]>(), 0, 0, 0];
            let now = ptr::null();
            let flags = if in_detail { REVOCATION_EXCEPT_ROOT } else { 0 };
            if (self.chain)(0, one.1, now, store, &parameters, flags, 0, &mut chain) == 0 {
                return last_error();
            }
            let parameters = PolicyParameters {
                size: size_of::<PolicyParameters>() as u32,
                flags: IGNORE_UNKNOWN,
                extra: 0,
            };
            let mut status = PolicyStatus {
                size: size_of::<PolicyStatus>() as u32,
                ..PolicyStatus::default()
            };
            if (self.judge)(BASE, chain, &parameters, &mut status) == 0 {
                return last_error();
            }
            if in_detail {
                self.show_chain(&*chain);
            }
            status.error
        }
    }

    /// Those above one, without what is kept with them, such as their own keys.
    fn issuers(&self, one: &Certificate, without_root: bool) -> Vec<Certificate<'_>> {
        let parameters = [size_of::<[usize; 4]>(), 0, 0, 0];
        let mut chain = ptr::null();
        // SAFETY: the certificate is valid, and a chain always has the first one.
        unsafe {
            if (self.chain)(0, one.1, ptr::null(), 0, &parameters, 0, 0, &mut chain) == 0 {
                return Vec::new();
            }
            let simple = &**(*chain).chains;
            let elements = slice::from_raw_parts(simple.elements, simple.count as usize);
            let copies = elements.iter().skip(1).map(|&element| {
                let der = (*(*element).certificate).der;
                Certificate(self, (self.create)(X509, der.data, der.size))
            });
            let copies = copies.filter(|one| !(without_root && one.is_root()));
            copies.collect()
        }
    }

    unsafe fn show_chain(&self, chain: &Chain) {
        const REVOKED: u32 = 0x4;
        const UNKNOWN: u32 = 0x40;
        const OFFLINE: u32 = 0x100_0000;
        const NAMES: [(u32, &str); 12] = [
            (0x1, "CERT_TRUST_IS_NOT_TIME_VALID"),
            (REVOKED, "CERT_TRUST_IS_REVOKED"),
            (0x8, "CERT_TRUST_IS_NOT_SIGNATURE_VALID"),
            (0x10, "CERT_TRUST_IS_NOT_VALID_FOR_USAGE"),
            (0x20, "CERT_TRUST_IS_UNTRUSTED_ROOT"),
            (UNKNOWN, "CERT_TRUST_REVOCATION_STATUS_UNKNOWN"),
            (0x100, "CERT_TRUST_INVALID_EXTENSION"),
            (0x400, "CERT_TRUST_INVALID_BASIC_CONSTRAINTS"),
            (0x800, "CERT_TRUST_INVALID_NAME_CONSTRAINTS"),
            (0x1_0000, "CERT_TRUST_IS_PARTIAL_CHAIN"),
            (OFFLINE, "CERT_TRUST_IS_OFFLINE_REVOCATION"),
            (0x400_0000, "CERT_TRUST_IS_EXPLICIT_DISTRUST"),
        ];
        say!("ChainContext.dwErrorStatus = {:#x}", chain.errors);
        for (bit, name) in NAMES {
            if chain.errors & bit != 0 {
                say!("    {name} ({bit:#x})");
            }
        }
        // SAFETY: the caller gives one of `crypt32.dll`, and it always has the first one.
        unsafe {
            let simple = &**chain.chains;
            let elements = slice::from_raw_parts(simple.elements, simple.count as usize);
            for (index, &element) in elements.iter().enumerate() {
                let one = Certificate(self, (self.copy)((*element).certificate));
                let info = one.info();
                say!("");
                say!("CertContext[0][{index}]:");
                say!("  Issuer: {}", one.name(&info.issuer, ", "));
                say!("  NotBefore: {}", date(info.not_before));
                say!("  NotAfter: {}", date(info.not_after));
                say!("  Subject: {}", one.name(&info.subject, ", "));
                say!("  Serial: {}", one.serial());
                say!("  Cert: {}", one.property(SHA1));
            }
        }
        say!("");
        say!(
            "{}",
            match chain.errors {
                errors if errors & REVOKED != 0 => "Revocation check: REVOKED",
                errors if errors & OFFLINE != 0 =>
                    "Revocation check skipped -- the server that knows it does not answer",
                errors if errors & UNKNOWN != 0 =>
                    "Revocation check skipped -- the certificate does not say who knows it",
                _ => "Revocation check passed",
            }
        );
    }
}

/// What each failure of a check is called, and what it is.
pub fn explained(code: u32) -> Option<(&'static str, &'static str)> {
    Some(match code {
        0x8007_0005 => ("WIN32: 5 ERROR_ACCESS_DENIED", "Access is denied."),
        NOT_FOUND => ("-2146893807 NTE_NOT_FOUND", "Object was not found."),
        0x8009_2009 => (
            "-2146885623 CRYPT_E_NO_MATCH",
            "Cannot find the requested object.",
        ),
        0x8007_0056 => (
            "WIN32: 86 ERROR_INVALID_PASSWORD",
            "The specified network password is not correct.",
        ),
        0x8007_04c7 => (
            "WIN32: 1223 ERROR_CANCELLED",
            "The operation was canceled by the user.",
        ),
        0x8009_000b => (
            "-2146893813 NTE_BAD_KEY_STATE",
            "Key not valid for use in specified state.",
        ),
        0x8009_0016 => ("-2146893802 NTE_BAD_KEYSET", "Keyset does not exist"),
        0x8009_0029 => (
            "-2146893783 NTE_NOT_SUPPORTED",
            "The requested operation is not supported.",
        ),
        0x8009_200b => (
            "-2146885621 CRYPT_E_NO_KEY_PROPERTY",
            "Cannot find the certificate and private key for decryption.",
        ),
        0x8009_310b => ("-2146881269 CRYPT_E_ASN1_BADTAG", "ASN1 bad tag value met."),
        0x8009_2010 => ("-2146885616 CRYPT_E_REVOKED", "The certificate is revoked."),
        0x8009_6004 => (
            "-2146869244 TRUST_E_CERT_SIGNATURE",
            "The signature of the certificate cannot be verified.",
        ),
        0x8009_6019 => (
            "-2146869223 TRUST_E_BASIC_CONSTRAINTS",
            "A certificate's basic constraint extension has not been observed.",
        ),
        0x800b_0101 => (
            "-2146762495 CERT_E_EXPIRED",
            "A required certificate is not within its validity period when verifying against the \
             current system clock or the timestamp in the signed file.",
        ),
        0x800b_0105 => (
            "-2146762491 CERT_E_CRITICAL",
            "A certificate contains an unknown extension that is marked 'critical'.",
        ),
        0x800b_0109 => (
            "-2146762487 CERT_E_UNTRUSTEDROOT",
            "A certificate chain processed, but terminated in a root certificate which is not \
             trusted by the trust provider.",
        ),
        0x800b_010a => (
            "-2146762486 CERT_E_CHAINING",
            "A certificate chain could not be built to a trusted root authority.",
        ),
        0x800b_0110 => (
            "-2146762480 CERT_E_WRONG_USAGE",
            "The certificate is not valid for the requested usage.",
        ),
        0x800b_0111 => (
            "-2146762479 TRUST_E_EXPLICIT_DISTRUST",
            "A certificate was explicitly marked as untrusted by the user.",
        ),
        0x800b_0114 => (
            "-2146762476 CERT_E_INVALID_NAME",
            "The certificate has an invalid name. The name is not included in the permitted list \
             or is explicitly excluded.",
        ),
        _ => return None,
    })
}

/// `None` if it is not one of these.
pub fn run(order: &str, arguments: &[String], options: &Options) -> Option<Result> {
    let (least, most) = match order {
        "dump" | "verify" => (1, 8),
        "store" => (0, 3),
        "verifystore" => (1, 2),
        "addstore" | "delstore" => (2, 2),
        "enumstore" => (0, 0),
        "importpfx" => (1, 3),
        "exportpfx" => (2, 4),
        "key" => (0, 1),
        "delkey" => (1, 1),
        "repairstore" => (2, 2),
        _ => return None,
    };
    let count = arguments.len();
    if !(least..=most).contains(&count) {
        let text = format!("Expected {least} args, received {count}");
        return Some(Err(wrong(order, 0x8007_0057, &text)));
    }
    let Some(library) = Library::load() else {
        return Some(Err(wrong(order, 0x8007_007e, "crypt32.dll is missing.")));
    };
    Some(library.run(order, arguments, options))
}

impl Library {
    fn run(&self, order: &str, arguments: &[String], options: &Options) -> Result {
        const OPEN_EXISTING: u32 = 0x4000;
        const READ_ONLY: u32 = 0x8000;
        let argument = |at: usize| arguments.get(at).map(String::as_str);
        let failed = |code| Err(wrong(order, code, ""));
        let name = argument(0).unwrap_or("CA");
        match order {
            "dump" => {
                for path in arguments {
                    let data = fs::read(path).map_err(|error| not_read(order, error))?;
                    if let Some(result) = self.dump_pfx(order, &data, options) {
                        result?;
                        continue;
                    }
                    let all = self.read(order, path)?;
                    for (index, one) in all.iter().enumerate() {
                        if all.len() > 1 {
                            say!("================ Certificate {index} ================");
                        }
                        one.show_whole();
                    }
                }
            }
            "verify" => {
                let mut all = Vec::new();
                for path in arguments {
                    all.extend(self.read(order, path)?);
                }
                let one = all.remove(0);
                one.show_short();
                say!("");
                let code = self.check(&one, &all, true);
                match one.is_authority() {
                    true => say!("Cert is a CA certificate"),
                    false => say!("Cert is an End Entity certificate"),
                }
                if code != 0 {
                    return failed(code);
                }
            }
            "importpfx" => self.import_pfx(arguments, options)?,
            "exportpfx" => self.export_pfx(arguments, options)?,
            "key" | "delkey" => self.list_keys(order, argument(0))?,
            "enumstore" => {
                let place = if options.user { 0x1_0000 } else { 0x2_0000 };
                let mut names = Vec::new();
                // SAFETY: `keep` is what it asks for, and `names` lasts during the call.
                if unsafe { (self.stores)(place, 0, &mut names, keep) } == 0 {
                    return failed(last_error());
                }
                let place = ["LocalMachine", "CurrentUser"][options.user as usize];
                say!("{place}");
                for name in names {
                    say!("  {}", title(&name));
                }
            }
            "addstore" => {
                let all = self.read(order, argument(1).unwrap_or_default())?;
                let store = self.open_store(name, options, 0);
                if store == 0 {
                    return failed(last_error());
                }
                say!("{}", title(name));
                for one in &all {
                    self.add_to(store, name, one, options).or_else(failed)?;
                }
            }
            _ => {
                let changes = matches!(order, "delstore" | "repairstore");
                let read_only = if changes { 0 } else { READ_ONLY };
                let store = self.open_store(name, options, OPEN_EXISTING | read_only);
                if store == 0 {
                    return failed(last_error());
                }
                say!("{}", title(name));
                let all = self.all(store);
                let wanted = argument(1);
                let found = all.into_iter().enumerate();
                let found = found.filter(|(at, one)| wanted.is_none_or(|text| one.is(text, *at)));
                let found: Vec<_> = found.collect();
                if found.is_empty() && wanted.is_some() {
                    return failed(NOT_FOUND);
                }
                let mut code = 0;
                for (at, one) in &found {
                    if order == "repairstore" {
                        say!("================ Certificate {at} ================");
                        one.show_short();
                        self.repair(order, one)?;
                        continue;
                    }
                    if changes {
                        say!("Deleting Certificate {at}");
                        // SAFETY: it releases what it is given, which is a copy.
                        if unsafe { (self.delete)((self.copy)(one.1)) } == 0 {
                            return failed(last_error());
                        }
                        continue;
                    }
                    say!("================ Certificate {at} ================");
                    one.show(options);
                    one.show_key();
                    if order == "verifystore" {
                        match self.check(one, &[], false) {
                            0 => say!("Certificate is valid"),
                            error => {
                                let reason = explained(error).map_or("", |(_, text)| text);
                                say!("Certificate is NOT valid: {error:#x} {reason}");
                                code = error;
                            }
                        }
                    }
                    say!("");
                }
                if let (Some(path), Some((_, one))) = (argument(2), found.first()) {
                    if fs::exists(path).unwrap_or(false) && !options.force {
                        return Err(wrong(order, 0x8007_0050, "The file exists."));
                    }
                    fs::write(path, one.der()).map_err(|error| not_read(order, error))?;
                }
                if code != 0 {
                    return failed(code);
                }
            }
        }
        Ok(())
    }

    fn add_to(
        &self,
        store: usize,
        name: &str,
        one: &Certificate,
        options: &Options,
    ) -> std::result::Result<(), u32> {
        const NEW: u32 = 1;
        const REPLACE: u32 = 3;
        if one.is_root() {
            one.show_root();
        } else if name.eq_ignore_ascii_case("root") {
            say!("Non-root Certificate: nothing will be trusted because of it");
        }
        let title = one.title();
        // SAFETY: the certificate and the store are valid.
        let add = |how| unsafe { (self.add)(store, one.1, how, ptr::null_mut()) != 0 };
        if add(NEW) {
            say!("Certificate \"{title}\" added to store.");
            return Ok(());
        }
        match last_error() {
            EXISTS if !options.force => {
                say!("Certificate \"{title}\" already in store.");
                Ok(())
            }
            EXISTS if add(REPLACE) => {
                say!("Certificate \"{title}\" replaced in store.");
                Ok(())
            }
            EXISTS => Err(last_error()),
            code => Err(code),
        }
    }
}

unsafe extern "system" fn keep(
    name: *const u16,
    _flags: u32,
    _information: *const u8,
    _reserved: *const u8,
    names: *mut Vec<String>,
) -> i32 {
    // SAFETY: the name ends in a null, and `names` is what was given.
    unsafe {
        let units = (0..).map(|at| *name.add(at)).take_while(|&unit| unit != 0);
        (*names).push(String::from_utf16_lossy(&units.collect::<Vec<_>>()));
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_in_words() {
        let words = |id, data| der::extension(id, data, &|_| String::new());
        let expected = |lines: &[&str]| Some(lines.iter().map(|line| line.to_string()).collect());
        assert_eq!(
            words("2.5.29.19", &[0x30, 6, 1, 1, 0xFF, 2, 1, 2]),
            expected(&["Subject Type=CA", "Path Length Constraint=2"])
        );
        assert_eq!(
            words("2.5.29.15", &[3, 2, 1, 6]),
            expected(&["Certificate Signing, CRL Signing (06)"])
        );
        assert_eq!(
            words("2.5.29.17", b"\x30\x0A\x82\x02ab\x87\x04\x7f\0\0\x01"),
            expected(&["DNS Name=ab", "IP Address=127.0.0.1"])
        );
        assert_eq!(
            words("2.5.29.37", &[0x30, 4, 6, 2, 0x2A, 3]),
            expected(&["1.2.3"])
        );
        assert_eq!(words("2.5.29.15", &[3, 9, 1]), None);
        assert_eq!(words("1.2.3", &[5, 0]), None);
    }

    #[test]
    fn long_sizes_and_cut_data() {
        assert_eq!(
            der::Reader(&[4, 0x81, 2, 7, 8, 5, 0]).collect::<Vec<_>>(),
            [(4, &[7, 8][..]), (5, &[][..])]
        );
        assert_eq!(der::Reader(&[4, 0x84, 255, 255, 255, 255]).next(), None);
        assert_eq!(der::id(&[0x2B, 6, 1, 4, 1, 0x82, 0x37]), "1.3.6.1.4.1.311");
    }
}
