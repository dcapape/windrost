//! Signing and encrypting messages with the keys of some certificates, and making new certificates,
//! with `crypt32.dll`. What OpenSSL wrote (`certificados/mensajes.sh`) has to open here too.
//!
//! With `show` it writes in hexadecimal everything it makes, to look at it with another program. It
//! keeps nothing: neither certificates nor keys.

use std::cell::Cell;
use std::ffi::{CString, c_char};
use std::fmt::Debug;
use std::ptr::{null, null_mut};

macro_rules! data {
    ($name:literal) => {
        include_bytes!(concat!("../../certificados/", $name))
    };
}

/// Each file with its password: RSA, P-256 with its authority, and P-521.
const FILES: [(&str, &[u8], &str); 3] = [
    ("RSA", data!("antiguo.pfx"), "clave"),
    ("P-256", data!("moderno.pfx"), "clave ñ"),
    ("P-521", data!("p521.pfx"), "clave"),
];
const OPENSSL_TEXT: &[u8] = b"Lo ha escrito OpenSSL.";
const TEXT: &[u8] = "Un mensaje con su firma: ñ, €.".as_bytes();

const ENCODING: u32 = 0x1_0001;
const SHA1: &str = "1.3.14.3.2.26";
const SHA256: &str = "2.16.840.1.101.3.4.2.1";
const SHA384: &str = "2.16.840.1.101.3.4.2.2";
const SHA512: &str = "2.16.840.1.101.3.4.2.3";
const AES256: &str = "2.16.840.1.101.3.4.1.42";
const TRIPLE_DES: &str = "1.2.840.113549.3.7";

const BAD_SIGNATURE: u32 = 0x8009_0006;
const BAD_HASH: u32 = 0x8009_1007;
const NO_RECIPIENT: u32 = 0x8009_100B;
const UNTRUSTED_ROOT: u32 = 0x20;

#[repr(C)]
#[derive(Clone, Copy)]
struct Blob {
    size: u32,
    data: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Algorithm {
    id: *const c_char,
    parameters: Blob,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Bits {
    data: Blob,
    unused: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PublicKey {
    algorithm: Algorithm,
    key: Bits,
}

#[repr(C)]
struct Info {
    version: u32,
    serial: Blob,
    signature: Algorithm,
    issuer: Blob,
    dates: [[u32; 2]; 2],
    subject: Blob,
    key: PublicKey,
    ids: [Bits; 2],
    extension_count: u32,
    extensions: *const Extension,
}

#[repr(C)]
struct Extension {
    id: *const c_char,
    critical: i32,
    value: Blob,
}

#[repr(C)]
struct Context {
    encoding: u32,
    data: *const u8,
    size: u32,
    info: *const Info,
    store: usize,
}

#[repr(C)]
struct List<T> {
    count: u32,
    items: *const T,
}

impl<T> List<T> {
    fn new(items: &[T]) -> Self {
        Self {
            count: items.len() as u32,
            items: items.as_ptr(),
        }
    }
}

#[repr(C)]
struct Attribute {
    id: *const c_char,
    values: List<Blob>,
}

/// `CRYPT_SIGN_MESSAGE_PARA`.
#[repr(C)]
struct SignWith {
    size: u32,
    encoding: u32,
    signer: *const Context,
    hash: Algorithm,
    auxiliary: usize,
    certificates: List<*const Context>,
    lists: List<usize>,
    signed: List<Attribute>,
    unsigned: List<Attribute>,
    flags: u32,
    inner: u32,
}

/// `CRYPT_VERIFY_MESSAGE_PARA`.
#[repr(C)]
struct VerifyWith {
    size: u32,
    encoding: u32,
    provider: usize,
    find: usize,
    argument: usize,
}

/// `CRYPT_ENCRYPT_MESSAGE_PARA`.
#[repr(C)]
struct EncryptWith {
    size: u32,
    encoding: u32,
    provider: usize,
    algorithm: Algorithm,
    auxiliary: usize,
    flags: u32,
    inner: u32,
}

/// `CRYPT_DECRYPT_MESSAGE_PARA`.
#[repr(C)]
struct DecryptWith {
    size: u32,
    encoding: u32,
    stores: List<usize>,
}

/// `CMSG_SIGNER_ENCODE_INFO`, without the fields of the new messages.
#[repr(C)]
struct SignerInfo {
    size: u32,
    certificate: *const Info,
    key: usize,
    which: u32,
    hash: Algorithm,
    auxiliary: usize,
    signed: List<Attribute>,
    unsigned: List<Attribute>,
}

/// `CMSG_SIGNED_ENCODE_INFO`.
#[repr(C)]
struct SignedInfo {
    size: u32,
    signer_count: u32,
    signers: *const SignerInfo,
    certificates: List<Blob>,
    lists: List<Blob>,
}

/// `CMSG_CTRL_DECRYPT_PARA`.
#[repr(C)]
struct DecryptOne {
    size: u32,
    key: usize,
    which: u32,
    index: u32,
}

/// `CERT_CHAIN_PARA`, the short one.
#[repr(C)]
struct ChainWith {
    size: u32,
    /// Aligned like what goes with it.
    kind: usize,
    usages: List<usize>,
}

/// `CERT_CHAIN_CONTEXT`, as far as it is looked at.
#[repr(C)]
struct Chain {
    size: u32,
    errors: u32,
}

/// `CERT_REQUEST_INFO`.
#[repr(C)]
struct Request {
    version: u32,
    subject: Blob,
    key: PublicKey,
    attributes: List<Attribute>,
}

#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PFXImportCertStore(file: *const Blob, password: *const u16, flags: u32) -> usize;
    fn CertEnumCertificatesInStore(store: usize, previous: *const Context) -> *const Context;
    fn CertFreeCertificateContext(context: *const Context) -> i32;
    fn CertOpenStore(
        kind: usize,
        encoding: u32,
        provider: usize,
        flags: u32,
        parameter: usize,
    ) -> usize;
    fn CertAddCertificateContextToStore(
        store: usize,
        context: *const Context,
        disposition: u32,
        added: *mut *const Context,
    ) -> i32;
    fn CertCloseStore(store: usize, flags: u32) -> i32;
    fn CertCreateCertificateContext(encoding: u32, data: *const u8, size: u32) -> *const Context;
    fn CryptAcquireCertificatePrivateKey(
        context: *const Context,
        flags: u32,
        window: usize,
        key: *mut usize,
        which: *mut u32,
        is_mine: *mut i32,
    ) -> i32;
    fn CryptSignMessage(
        with: *const SignWith,
        is_detached: i32,
        count: u32,
        data: *const *const u8,
        sizes: *const u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptVerifyMessageSignature(
        with: *const VerifyWith,
        index: u32,
        data: *const u8,
        size: u32,
        target: *mut u8,
        target_size: *mut u32,
        signer: *mut *const Context,
    ) -> i32;
    fn CryptVerifyDetachedMessageSignature(
        with: *const VerifyWith,
        index: u32,
        signature: *const u8,
        signature_size: u32,
        count: u32,
        data: *const *const u8,
        sizes: *const u32,
        signer: *mut *const Context,
    ) -> i32;
    fn CryptEncryptMessage(
        with: *const EncryptWith,
        count: u32,
        targets: *const *const Context,
        data: *const u8,
        data_size: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptDecryptMessage(
        with: *const DecryptWith,
        data: *const u8,
        data_size: u32,
        target: *mut u8,
        size: *mut u32,
        recipient: *mut *const Context,
    ) -> i32;
    fn CryptSignAndEncryptMessage(
        sign: *const SignWith,
        with: *const EncryptWith,
        count: u32,
        targets: *const *const Context,
        data: *const u8,
        data_size: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptDecryptAndVerifyMessageSignature(
        with: *const DecryptWith,
        verify: *const VerifyWith,
        index: u32,
        data: *const u8,
        data_size: u32,
        target: *mut u8,
        size: *mut u32,
        recipient: *mut *const Context,
        signer: *mut *const Context,
    ) -> i32;
    fn CryptMsgOpenToEncode(
        encoding: u32,
        flags: u32,
        kind: u32,
        info: *const u8,
        inner: *const c_char,
        stream: usize,
    ) -> usize;
    fn CryptMsgCalculateEncodedLength(
        encoding: u32,
        flags: u32,
        kind: u32,
        info: *const u8,
        inner: *const c_char,
        size: u32,
    ) -> u32;
    fn CryptMsgOpenToDecode(
        encoding: u32,
        flags: u32,
        kind: u32,
        provider: usize,
        recipient: usize,
        stream: usize,
    ) -> usize;
    fn CryptMsgUpdate(message: usize, data: *const u8, size: u32, is_last: i32) -> i32;
    fn CryptMsgGetParam(
        message: usize,
        kind: u32,
        index: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptMsgControl(message: usize, flags: u32, kind: u32, with: *const DecryptOne) -> i32;
    fn CryptMsgClose(message: usize) -> i32;
    fn CertCreateSelfSignCertificate(
        key: usize,
        name: *const Blob,
        flags: u32,
        place: usize,
        algorithm: *const Algorithm,
        start: usize,
        end: usize,
        extensions: *const List<Extension>,
    ) -> *const Context;
    fn CertStrToNameW(
        encoding: u32,
        text: *const u16,
        kind: u32,
        reserved: usize,
        target: *mut u8,
        size: *mut u32,
        wrong: usize,
    ) -> i32;
    fn CryptVerifyCertificateSignatureEx(
        provider: usize,
        encoding: u32,
        kind: u32,
        subject: *const u8,
        issuer_kind: u32,
        issuer: *const Context,
        flags: u32,
        extra: usize,
    ) -> i32;
    fn CryptExportPublicKeyInfo(
        key: usize,
        which: u32,
        encoding: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptSignAndEncodeCertificate(
        key: usize,
        which: u32,
        encoding: u32,
        kind: usize,
        source: *const u8,
        algorithm: *const Algorithm,
        auxiliary: usize,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptSignCertificate(
        key: usize,
        which: u32,
        encoding: u32,
        content: *const u8,
        content_size: u32,
        algorithm: *const Algorithm,
        auxiliary: usize,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptEncodeObject(
        encoding: u32,
        kind: usize,
        source: *const u8,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CertGetCertificateChain(
        engine: usize,
        context: *const Context,
        time: usize,
        store: usize,
        with: *const ChainWith,
        flags: u32,
        reserved: usize,
        chain: *mut *const Chain,
    ) -> i32;
    fn CertFreeCertificateChain(chain: *const Chain);
}

#[link(name = "ncrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn NCryptOpenStorageProvider(target: *mut usize, name: *const u16, flags: u32) -> i32;
    fn NCryptCreatePersistedKey(
        provider: usize,
        target: *mut usize,
        algorithm: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn NCryptFinalizeKey(key: usize, flags: u32) -> i32;
    fn NCryptFreeObject(handle: usize) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

thread_local! {
    static WRONG: Cell<u32> = const { Cell::new(0) };
    static SHOWS: Cell<bool> = const { Cell::new(false) };
}

fn check<T: PartialEq + Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: bien");
    } else {
        println!("{what}: MAL, da {found:x?} y se esperaba {expected:x?}");
        WRONG.set(WRONG.get() + 1);
    }
}

fn show(name: &str, data: &[u8]) {
    if SHOWS.get() {
        let text: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
        println!("SHOW {} {text}", name.replace(' ', "_"));
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What a function that says how much it needs gives, or its error. What it needs can be more than
/// what it uses in the end.
fn give(mut call: impl FnMut(*mut u8, *mut u32) -> i32) -> Result<Vec<u8>, u32> {
    let mut size = 0;
    let error = || unsafe { GetLastError() };
    if call(null_mut(), &mut size) == 0 {
        return Err(error());
    }
    // Aligned: some give structures.
    let mut room = vec![0u64; size as usize / 8 + 1];
    let needed = size;
    if call(room.as_mut_ptr().cast(), &mut size) == 0 {
        return Err(error());
    }
    assert!(size <= needed, "needs {size} and said {needed}");
    let bytes = unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>(), size as usize) };
    Ok(bytes.to_vec())
}

fn blob(data: &[u8]) -> Blob {
    Blob {
        size: data.len() as u32,
        data: data.as_ptr(),
    }
}

/// An identifier, which has to last as long as whoever uses it.
fn id(text: &str) -> CString {
    CString::new(text).unwrap()
}

fn algorithm(id: &CString) -> Algorithm {
    Algorithm {
        id: id.as_ptr(),
        parameters: blob(&[]),
    }
}

impl Context {
    fn der(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.data, self.size as usize) }
    }

    fn info(&self) -> &Info {
        unsafe { &*self.info }
    }

    /// The key, and it does not need releasing: it is of the certificate.
    fn key(&self) -> usize {
        const ONLY_NEW: u32 = 0x4_0000;
        let (mut key, mut which, mut is_mine) = (0, 0, 0);
        let given = unsafe {
            CryptAcquireCertificatePrivateKey(self, ONLY_NEW, 0, &mut key, &mut which, &mut is_mine)
        };
        if given == 0 { 0 } else { key }
    }
}

/// Someone who can sign and open messages.
struct Person {
    name: &'static str,
    store: usize,
    context: *const Context,
}

impl Person {
    fn open(name: &'static str, file: &[u8], password: &str) -> Self {
        const EXPORTABLE: u32 = 1;
        const DO_NOT_KEEP: u32 = 0x8000;
        let password = wide(password);
        unsafe {
            let flags = EXPORTABLE | DO_NOT_KEEP;
            let store = PFXImportCertStore(&blob(file), password.as_ptr(), flags);
            assert!(store != 0, "{name}: {:#x}", GetLastError());
            let mut context = null();
            loop {
                context = CertEnumCertificatesInStore(store, context);
                assert!(!context.is_null(), "{name}: no key");
                if (*context).key() != 0 {
                    break;
                }
            }
            Self {
                name,
                store,
                context,
            }
        }
    }

    fn context(&self) -> &Context {
        unsafe { &*self.context }
    }
}

const VERIFY: VerifyWith = VerifyWith {
    size: size_of::<VerifyWith>() as u32,
    encoding: ENCODING,
    provider: 0,
    find: 0,
    argument: 0,
};

fn sign(person: &Person, hash: &str, is_detached: bool, flags: u32) -> Result<Vec<u8>, u32> {
    let hash = id(hash);
    let time = id("1.2.840.113549.1.9.5");
    let when = b"\x17\x0D261230120000Z";
    let values = [blob(when)];
    let signed = [Attribute {
        id: time.as_ptr(),
        values: List::new(&values),
    }];
    let certificates = [person.context];
    let with = SignWith {
        size: size_of::<SignWith>() as u32,
        encoding: ENCODING,
        signer: person.context,
        hash: algorithm(&hash),
        auxiliary: 0,
        certificates: List::new(&certificates),
        lists: List::new(&[]),
        // With something else signed or with only the content: they are written in another way.
        signed: List::new(if is_detached { &[] } else { &signed }),
        unsigned: List::new(&[]),
        flags,
        inner: 0,
    };
    // In two pieces, as if it were in two places.
    let (first, second) = TEXT.split_at(10);
    let (parts, sizes) = (
        [first.as_ptr(), second.as_ptr()],
        [first.len() as u32, second.len() as u32],
    );
    give(|target, size| unsafe {
        CryptSignMessage(
            &with,
            is_detached as i32,
            2,
            parts.as_ptr(),
            sizes.as_ptr(),
            target,
            size,
        )
    })
}

/// What a signed message says, if its signature is right.
fn verify(message: &[u8]) -> Result<Vec<u8>, u32> {
    give(|target, size| unsafe {
        let length = message.len() as u32;
        CryptVerifyMessageSignature(
            &VERIFY,
            0,
            message.as_ptr(),
            length,
            target,
            size,
            null_mut(),
        )
    })
}

fn verify_apart(signature: &[u8], text: &[u8]) -> Result<(), u32> {
    let (parts, sizes) = ([text.as_ptr()], [text.len() as u32]);
    let mut signer = null();
    unsafe {
        let done = CryptVerifyDetachedMessageSignature(
            &VERIFY,
            0,
            signature.as_ptr(),
            signature.len() as u32,
            1,
            parts.as_ptr(),
            sizes.as_ptr(),
            &mut signer,
        );
        if done == 0 {
            return Err(GetLastError());
        }
        CertFreeCertificateContext(signer);
    }
    Ok(())
}

fn signing(people: &[Person]) {
    const BY_KEY: u32 = 4;
    for person in people {
        for (hash, name) in [
            (SHA1, "SHA-1"),
            (SHA256, "SHA-256"),
            (SHA384, "SHA-384"),
            (SHA512, "SHA-512"),
        ] {
            let what = format!("{} con {name}", person.name);
            let message = sign(person, hash, false, 0).unwrap_or_default();
            show(&format!("signed {what}"), &message);
            check(
                &format!("{what}, firmado"),
                verify(&message),
                Ok(TEXT.to_vec()),
            );
            let apart = sign(person, hash, true, 0).unwrap_or_default();
            show(&format!("apart {what}"), &apart);
            check(
                &format!("{what}, aparte"),
                verify_apart(&apart, TEXT),
                Ok(()),
            );
            // Without anything else signed, only the signature can say it.
            check(
                &format!("{what}, aparte y cambiado"),
                verify_apart(&apart, b"Otra cosa"),
                Err(BAD_SIGNATURE),
            );
        }
        let mut message = sign(person, SHA256, false, 0).unwrap_or_default();
        if let Some(at) = message.windows(10).position(|part| part == &TEXT[..10]) {
            message[at] ^= 1;
        }
        let what = format!("{}, firmado y cambiado", person.name);
        check(&what, verify(&message), Err(BAD_HASH));
        let message = sign(person, SHA256, false, BY_KEY).unwrap_or_default();
        let what = format!("{}, firmado, por su clave", person.name);
        check(&what, verify(&message), Ok(TEXT.to_vec()));
        show(&format!("signed {} by key", person.name), &message);
    }
    let message = data!("mensajes/firmado.p7m");
    check(
        "Firmado por OpenSSL",
        verify(message),
        Ok(OPENSSL_TEXT.to_vec()),
    );
}

fn encrypt(targets: &[*const Context], cipher: &str) -> Result<Vec<u8>, u32> {
    let cipher = id(cipher);
    let with = encrypt_with(&cipher);
    give(|target, size| unsafe {
        let (count, length) = (targets.len() as u32, TEXT.len() as u32);
        let targets = targets.as_ptr();
        CryptEncryptMessage(&with, count, targets, TEXT.as_ptr(), length, target, size)
    })
}

fn encrypt_with(cipher: &CString) -> EncryptWith {
    EncryptWith {
        size: size_of::<EncryptWith>() as u32,
        encoding: ENCODING,
        provider: 0,
        algorithm: algorithm(cipher),
        auxiliary: 0,
        flags: 0,
        inner: 0,
    }
}

fn decrypt(person: &Person, message: &[u8]) -> Result<Vec<u8>, u32> {
    let stores = [person.store];
    let with = DecryptWith {
        size: size_of::<DecryptWith>() as u32,
        encoding: ENCODING,
        stores: List::new(&stores),
    };
    give(|target, size| unsafe {
        let length = message.len() as u32;
        CryptDecryptMessage(&with, message.as_ptr(), length, target, size, null_mut())
    })
}

fn encrypting(people: &[Person]) {
    let [rsa, p256, p521] = people else {
        unreachable!()
    };
    for (cipher, name) in [(AES256, "AES-256"), (TRIPLE_DES, "3DES")] {
        for person in people {
            let message = encrypt(&[person.context], cipher).unwrap_or_default();
            show(&format!("encrypted {} {name}", person.name), &message);
            let what = format!("{} con {name}, cifrado", person.name);
            check(&what, decrypt(person, &message), Ok(TEXT.to_vec()));
        }
    }
    let both = encrypt(&[rsa.context, p256.context], AES256).unwrap_or_default();
    show("encrypted for two", &both);
    check(
        "Para dos, el primero",
        decrypt(rsa, &both),
        Ok(TEXT.to_vec()),
    );
    check(
        "Para dos, el segundo",
        decrypt(p256, &both),
        Ok(TEXT.to_vec()),
    );
    check("Para dos, otro", decrypt(p521, &both), Err(NO_RECIPIENT));
    let written = |message: &[u8], person| decrypt(person, message);
    for (name, message, person) in [
        ("RSA", &data!("mensajes/rsa.p7m")[..], rsa),
        ("RSA por partes", data!("mensajes/rsa-por-partes.p7m"), rsa),
        ("RSA con OAEP", data!("mensajes/rsa-oaep.p7m"), rsa),
        ("P-256", data!("mensajes/p256.p7m"), p256),
        ("P-521, por su clave", data!("mensajes/dos.p7m"), p521),
    ] {
        let what = format!("Cifrado por OpenSSL para {name}");
        check(&what, written(message, person), Ok(OPENSSL_TEXT.to_vec()));
    }
}

/// Signed by one and encrypted for another.
fn both(signer: &Person, target: &Person) {
    let (hash, cipher) = (id(SHA256), id(AES256));
    let certificates = [signer.context];
    let sign = SignWith {
        size: size_of::<SignWith>() as u32,
        encoding: ENCODING,
        signer: signer.context,
        hash: algorithm(&hash),
        auxiliary: 0,
        certificates: List::new(&certificates),
        lists: List::new(&[]),
        signed: List::new(&[]),
        unsigned: List::new(&[]),
        flags: 0,
        inner: 0,
    };
    let encrypt = encrypt_with(&cipher);
    let message = give(|to, size| unsafe {
        let length = TEXT.len() as u32;
        let targets = &target.context;
        CryptSignAndEncryptMessage(&sign, &encrypt, 1, targets, TEXT.as_ptr(), length, to, size)
    });
    let message = message.unwrap_or_default();
    let stores = [target.store];
    let decrypt = DecryptWith {
        size: size_of::<DecryptWith>() as u32,
        encoding: ENCODING,
        stores: List::new(&stores),
    };
    let mut who = null();
    let text = give(|to, size| unsafe {
        CryptDecryptAndVerifyMessageSignature(
            &decrypt,
            &VERIFY,
            0,
            message.as_ptr(),
            message.len() as u32,
            to,
            size,
            null_mut(),
            &mut who,
        )
    });
    check("Firmado y cifrado", text, Ok(TEXT.to_vec()));
    let is_signer = unsafe { who.as_ref() }.is_some_and(|who| who.der() == signer.context().der());
    check("Firmado y cifrado, quién", is_signer, true);
}

const SIGNED: u32 = 2;
const CONTENT: u32 = 2;

fn parameter(message: usize, kind: u32) -> Result<Vec<u8>, u32> {
    give(|target, size| unsafe { CryptMsgGetParam(message, kind, 0, target, size) })
}

/// With the functions that work in pieces, and with two that sign.
fn in_pieces(people: &[Person]) {
    const NEW_KEY: u32 = u32::MAX;
    const DETACHED: u32 = 4;
    const DECRYPT: u32 = 2;
    let hash = id(SHA256);
    let signers: Vec<_> = people
        .iter()
        .map(|person| SignerInfo {
            size: size_of::<SignerInfo>() as u32,
            certificate: person.context().info,
            key: person.context().key(),
            which: NEW_KEY,
            hash: algorithm(&hash),
            auxiliary: 0,
            signed: List::new(&[]),
            unsigned: List::new(&[]),
        })
        .collect();
    let certificates: Vec<_> = people.iter().map(|one| blob(one.context().der())).collect();
    let info = SignedInfo {
        size: size_of::<SignedInfo>() as u32,
        signer_count: signers.len() as u32,
        signers: signers.as_ptr(),
        certificates: List::new(&certificates),
        lists: List::new(&[]),
    };
    let info = (&raw const info).cast();
    for (flags, name) in [(0, "dentro"), (DETACHED, "aparte")] {
        unsafe {
            let length = TEXT.len() as u32;
            let longest =
                CryptMsgCalculateEncodedLength(ENCODING, flags, SIGNED, info, null(), length);
            let message = CryptMsgOpenToEncode(ENCODING, flags, SIGNED, info, null(), 0);
            let (first, second) = TEXT.split_at(7);
            CryptMsgUpdate(message, first.as_ptr(), 7, 0);
            let done = CryptMsgUpdate(message, second.as_ptr(), length - 7, 1);
            check(&format!("Por partes, {name}"), done, 1);
            let whole = parameter(message, CONTENT).unwrap_or_default();
            CryptMsgClose(message);
            show(&format!("pieces {name}"), &whole);
            let fits = !whole.is_empty() && whole.len() <= longest as usize;
            check(&format!("Por partes, {name}, cabe"), fits, true);
            let right = match flags {
                0 => verify(&whole),
                _ => verify_apart(&whole, TEXT).map(|()| TEXT.to_vec()),
            };
            check(
                &format!("Por partes, {name}, la firma"),
                right,
                Ok(TEXT.to_vec()),
            );
        }
    }
    // Opening one that way too.
    let encrypted = encrypt(&[people[0].context], AES256).unwrap_or_default();
    unsafe {
        let message = CryptMsgOpenToDecode(ENCODING, 0, 0, 0, 0, 0);
        CryptMsgUpdate(message, encrypted.as_ptr(), encrypted.len() as u32, 1);
        let with = DecryptOne {
            size: size_of::<DecryptOne>() as u32,
            key: people[0].context().key(),
            which: NEW_KEY,
            index: 0,
        };
        check(
            "Por partes, abrir",
            CryptMsgControl(message, 0, DECRYPT, &with),
            1,
        );
        let text = parameter(message, CONTENT);
        check("Por partes, lo abierto", text, Ok(TEXT.to_vec()));
        CryptMsgClose(message);
    }
}

fn name(text: &str) -> Vec<u8> {
    const WITH_LETTERS: u32 = 3;
    let text = wide(text);
    let name = give(|target, size| unsafe {
        CertStrToNameW(ENCODING, text.as_ptr(), WITH_LETTERS, 0, target, size, 0)
    });
    name.unwrap_or_default()
}

/// Whether one has been signed by another.
fn is_signed_by(certificate: &[u8], issuer: *const Context) -> bool {
    const DATA: u32 = 1;
    const CERTIFICATE: u32 = 2;
    unsafe {
        let subject = blob(certificate);
        let subject = (&raw const subject).cast();
        CryptVerifyCertificateSignatureEx(0, 1, DATA, subject, CERTIFICATE, issuer, 0, 0) != 0
    }
}

/// With whoever issued it at hand.
fn chain_errors(context: *const Context, store: usize) -> u32 {
    let with = ChainWith {
        size: size_of::<ChainWith>() as u32,
        kind: 0,
        usages: List::new(&[]),
    };
    let mut chain = null();
    unsafe {
        if CertGetCertificateChain(0, context, 0, store, &with, 0, 0, &mut chain) == 0 {
            return u32::MAX;
        }
        let errors = (*chain).errors;
        CertFreeCertificateChain(chain);
        errors
    }
}

/// New certificates: one that signs itself, another one that it signs, and a request.
fn certificates() {
    const DO_NOT_SAY_WHERE: u32 = 2;
    const CERTIFICATE: usize = 2;
    const REQUEST: usize = 4;
    let mut provider = 0;
    unsafe { NCryptOpenStorageProvider(&mut provider, null(), 0) };
    for (kind, signature, title) in [
        ("RSA", "1.2.840.113549.1.1.12", "RSA"),
        ("ECDSA_P256", "1.2.840.10045.4.3.2", "P-256"),
        ("ECDSA_P384", "1.2.840.10045.4.3.3", "P-384"),
        ("ECDSA_P521", "1.2.840.10045.4.3.4", "P-521"),
    ] {
        let make = || unsafe {
            let mut key = 0;
            NCryptCreatePersistedKey(provider, &mut key, wide(kind).as_ptr(), null(), 0, 0);
            NCryptFinalizeKey(key, 0);
            key
        };
        let (key, other) = (make(), make());
        let own_name = name("CN=Una entidad, O=mi-os");
        let limits = id("2.5.29.19");
        let extensions = [Extension {
            id: limits.as_ptr(),
            critical: 1,
            value: blob(&[0x30, 3, 1, 1, 0xFF]),
        }];
        unsafe {
            let extensions = List::new(&extensions);
            let authority = CertCreateSelfSignCertificate(
                key,
                &blob(&own_name),
                DO_NOT_SAY_WHERE,
                0,
                null(),
                0,
                0,
                &extensions,
            );
            check(
                &format!("{title}, su certificado"),
                authority.is_null(),
                false,
            );
            let Some(own) = authority.as_ref() else {
                continue;
            };
            show(&format!("authority {title}"), own.der());
            check(
                &format!("{title}, se firma a sí mismo"),
                is_signed_by(own.der(), authority),
                true,
            );
            check(
                &format!("{title}, su cadena"),
                chain_errors(authority, 0),
                UNTRUSTED_ROOT,
            );
            let public =
                give(|target, size| CryptExportPublicKeyInfo(other, 0, ENCODING, target, size));
            // It points inside itself: it has to be asked for where it is going to stay.
            let mut size = public.map_or(0, |public| public.len() as u32);
            let mut public = vec![0u64; size as usize / 8 + 1];
            CryptExportPublicKeyInfo(other, 0, ENCODING, public.as_mut_ptr().cast(), &mut size);
            let public = *public.as_ptr().cast::<PublicKey>();
            let (subject, signature) = (name("CN=Otro"), id(signature));
            let signature = algorithm(&signature);
            let none = Bits {
                data: blob(&[]),
                unused: 0,
            };
            let info = Info {
                version: 2,
                serial: blob(&[5, 4, 3, 2, 1]),
                signature,
                issuer: blob(&own_name),
                dates: own.info().dates,
                subject: blob(&subject),
                key: public,
                ids: [none; 2],
                extension_count: 0,
                extensions: null(),
            };
            let info = (&raw const info).cast();
            let issued = give(|target, size| {
                CryptSignAndEncodeCertificate(
                    key,
                    0,
                    ENCODING,
                    CERTIFICATE,
                    info,
                    &signature,
                    0,
                    target,
                    size,
                )
            });
            let issued = issued.unwrap_or_default();
            show(&format!("issued {title}"), &issued);
            let what = format!("{title}, emitido");
            check(&what, is_signed_by(&issued, authority), true);
            let what = format!("{title}, emitido, su cadena");
            check(&what, chain_of(&issued, authority), UNTRUSTED_ROOT);
            in_two_steps(key, info, &signature, authority, title);

            let request = Request {
                version: 0,
                subject: blob(&subject),
                key: public,
                attributes: List::new(&[]),
            };
            let request = give(|target, size| {
                let request = (&raw const request).cast();
                let signature = &signature;
                CryptSignAndEncodeCertificate(
                    other, 0, ENCODING, REQUEST, request, signature, 0, target, size,
                )
            });
            check(&format!("{title}, petición"), request.is_ok(), true);
            show(&format!("request {title}"), &request.unwrap_or_default());
            CertFreeCertificateContext(authority);
            NCryptFreeObject(key);
            NCryptFreeObject(other);
        }
    }
    unsafe { NCryptFreeObject(provider) };
}

fn chain_of(certificate: &[u8], issuer: *const Context) -> u32 {
    const IN_MEMORY: usize = 2;
    const ALWAYS: u32 = 4;
    unsafe {
        let size = certificate.len() as u32;
        let context = CertCreateCertificateContext(ENCODING, certificate.as_ptr(), size);
        let store = CertOpenStore(IN_MEMORY, 0, 0, 0, 0);
        CertAddCertificateContextToStore(store, issuer, ALWAYS, null_mut());
        let errors = chain_errors(context, store);
        CertCloseStore(store, 0);
        CertFreeCertificateContext(context);
        errors
    }
}

/// The signature on one side, and putting it together later.
fn in_two_steps(
    key: usize,
    info: *const u8,
    signature: &Algorithm,
    issuer: *const Context,
    title: &str,
) {
    const SIGNED: usize = 1;
    const CERTIFICATE: usize = 2;
    /// `CERT_SIGNED_CONTENT_INFO`.
    #[repr(C)]
    struct Whole {
        content: Blob,
        algorithm: Algorithm,
        signature: Bits,
    }
    let encode = |kind, source| {
        give(|target, size| unsafe { CryptEncodeObject(ENCODING, kind, source, target, size) })
    };
    let content = encode(CERTIFICATE, info).unwrap_or_default();
    let bits = give(|target, size| unsafe {
        let length = content.len() as u32;
        let content = content.as_ptr();
        CryptSignCertificate(
            key, 0, ENCODING, content, length, signature, 0, target, size,
        )
    });
    let bits = bits.unwrap_or_default();
    let whole = Whole {
        content: blob(&content),
        algorithm: *signature,
        signature: Bits {
            data: blob(&bits),
            unused: 0,
        },
    };
    let whole = encode(SIGNED, (&raw const whole).cast()).unwrap_or_default();
    let what = format!("{title}, en dos pasos");
    check(&what, is_signed_by(&whole, issuer), true);
}

fn main() {
    SHOWS.set(std::env::args().nth(1).as_deref() == Some("show"));
    let people = FILES.map(|(name, file, password)| Person::open(name, file, password));
    for person in &people {
        show(
            &format!("certificate {}", person.name),
            person.context().der(),
        );
    }
    signing(&people);
    encrypting(&people);
    both(&people[1], &people[0]);
    both(&people[0], &people[2]);
    in_pieces(&people);
    certificates();
    for person in people {
        unsafe {
            CertFreeCertificateContext(person.context);
            CertCloseStore(person.store, 0);
        }
    }
    if WRONG.get() != 0 {
        println!("{} mal", WRONG.get());
        std::process::exit(1);
    }
    println!("mensajes firmados: todo bien");
}
