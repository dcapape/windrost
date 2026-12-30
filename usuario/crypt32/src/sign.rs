//! Signing with the keys of `ncrypt.dll`: certificates, requests and lists of revoked ones. The
//! messages are in `compose`.

use crate::bcrypt::{self, Kind, Padding, Pair, ncrypt, random};
use crate::certificate::{Algorithm, Certificate, Data, Extension, Info};
use crate::decode::kind;
use crate::der::{self, item};
use crate::encode::{self, List, Revoked};
use crate::keys::{PublicKey, hash_of};
use crate::layout::{Layout, give};
use crate::memory::{self, Name};
use crate::property::{OwnKey, Provider};
use crate::{Blob, Bool, Result, ansi, error, finish, hash};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SystemTimeToFileTime(time: *const [u16; 8], target: *mut i64) -> i32;
}

const RSA_SHA256: &str = "1.2.840.113549.1.1.11";

/// The key that signs, already open.
pub struct Signing {
    handle: u64,
    pub public: Pair,
}

impl Signing {
    /// # Safety
    /// The handle has to stay open.
    pub unsafe fn with(handle: u64) -> Result<Self> {
        // SAFETY: the caller guarantees it.
        let public = unsafe { ncrypt::public_of(handle) };
        let public = public.map_err(|code| code as u32)?;
        Ok(Self { handle, public })
    }

    /// The usual algorithm for this key: with a hash as strong as it is.
    pub fn usual(&self) -> &'static str {
        match self.public.curve_size() {
            None => RSA_SHA256,
            Some(32) => "1.2.840.10045.4.3.2",
            Some(48) => "1.2.840.10045.4.3.3",
            Some(_) => "1.2.840.10045.4.3.4",
        }
    }

    /// The one that signs with that hash.
    pub fn algorithm(&self, kind: Kind) -> Result<&'static str> {
        let (rsa, curve) = match kind {
            Kind::Md5 => ("1.2.840.113549.1.1.4", None),
            Kind::Sha1 => ("1.2.840.113549.1.1.5", Some("1.2.840.10045.4.1")),
            Kind::Sha256 => (RSA_SHA256, Some("1.2.840.10045.4.3.2")),
            Kind::Sha384 => ("1.2.840.113549.1.1.12", Some("1.2.840.10045.4.3.3")),
            Kind::Sha512 => ("1.2.840.113549.1.1.13", Some("1.2.840.10045.4.3.4")),
        };
        match self.public.curve_size() {
            None => Ok(rsa),
            Some(_) => curve.ok_or(error::BAD_ALGORITHM),
        }
    }

    /// As long as a signature with this key can be: the ones of the curves change in size.
    pub fn longest(&self) -> usize {
        match self.public.curve_size() {
            None => self.public.empty().len(),
            Some(size) => {
                let number = item(der::INTEGER, &[&alloc::vec![1; size + 1]]);
                item(der::SEQUENCE, &[&number, &number]).len()
            }
        }
    }

    /// The signature of some data, as certificates and messages carry it.
    pub fn sign(&self, algorithm: &str, data: &[&[u8]], flags: u32) -> Result<Vec<u8>> {
        const OF_RSA: &str = "1.2.840.113549.1.1.";
        const OF_CURVES: &str = "1.2.840.10045.4.";
        let is_curve = self.public.curve_size().is_some();
        let is_wrong = algorithm.starts_with(if is_curve { OF_RSA } else { OF_CURVES });
        let known = hash_of(algorithm).filter(|_| !is_wrong);
        let (kind, number) = known.ok_or(error::BAD_ALGORITHM)?;
        let digest = hash::of(number, data);
        let padding = Padding::Pkcs1(Some(kind));
        // SAFETY: whoever made this keeps it open.
        let signature = unsafe { ncrypt::sign_with(self.handle, &digest, &padding, flags) };
        let signature = signature.map_err(|code| code as u32)?;
        Ok(match self.public.curve_size() {
            None => signature,
            Some(size) => {
                let (first, second) = signature.split_at(size);
                let (first, second) = (der::unsigned(first), der::unsigned(second));
                item(der::SEQUENCE, &[&first, &second])
            }
        })
    }
}

/// The options that these functions share with `ncrypt.dll`: not asking the user anything.
pub const SILENT: u32 = 0x40;

/// Gives `whole`, or only how much it can take up if there is nowhere to leave it: `estimate` says
/// it without using the key.
pub unsafe fn give_signed(
    target: *mut u8,
    size: *mut u32,
    estimate: impl FnOnce() -> Result<usize>,
    whole: impl FnOnce() -> Result<Vec<u8>>,
) -> Result {
    if size.is_null() {
        return Err(error::INVALID_ARGUMENT);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if target.is_null() {
            *size = estimate()? as u32;
            return Ok(());
        }
        give(&whole()?, target, size)
    }
}

unsafe fn text<'a>(id: *const u8) -> &'a str {
    if id.is_null() {
        return "";
    }
    // SAFETY: the caller guarantees it.
    str::from_utf8(unsafe { ansi(id) }).unwrap_or_default()
}

/// The signature goes from its last byte to its first, as `CERT_SIGNED_CONTENT_INFO` wants it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSignCertificate(
    key: u64,
    _which: u32,
    _encoding: u32,
    content: *const u8,
    content_size: u32,
    algorithm: *const Algorithm,
    _auxiliary: u64,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    if algorithm.is_null() {
        return finish(Err(error::INVALID_ARGUMENT));
    }
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        let content = Blob {
            size: content_size,
            data: content,
        };
        Signing::with(key).and_then(|key| {
            let whole = || {
                let mut signature = key.sign(text((*algorithm).id), &[content.bytes()], 0)?;
                signature.reverse();
                Ok(signature)
            };
            give_signed(target, size, || Ok(key.longest()), whole)
        })
    })
}

/// What is signed, with the algorithm that it is going to be signed with.
unsafe fn content(kind: u32, source: *const u8, algorithm: &Algorithm) -> Result<Vec<u8>> {
    // SAFETY: the caller guarantees it, and the copies are not released.
    let done = unsafe {
        let own = ptr::read(algorithm);
        match kind {
            kind::CERTIFICATE => {
                let mut info = source.cast::<Info>().read_unaligned();
                info.signature = own;
                encode::encode(kind, (&raw const info).cast())
            }
            kind::REVOKED => {
                let mut info = source.cast::<Revoked>().read_unaligned();
                info.signature = own;
                encode::encode(kind, (&raw const info).cast())
            }
            kind::REQUEST => encode::encode(kind, source),
            _ => return Err(error::FILE_NOT_FOUND),
        }
    };
    done?.ok_or(error::INVALID_ARGUMENT)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSignAndEncodeCertificate(
    key: u64,
    _which: u32,
    _encoding: u32,
    kind: *const u8,
    source: *const u8,
    algorithm: *const Algorithm,
    _auxiliary: u64,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    if source.is_null() || algorithm.is_null() {
        return finish(Err(error::INVALID_ARGUMENT));
    }
    // SAFETY: the caller guarantees it.
    finish(unsafe {
        let run = || {
            let Name::Number(kind) = memory::name(kind) else {
                return Err(error::FILE_NOT_FOUND);
            };
            let key = Signing::with(key)?;
            let content = content(kind, source, &*algorithm)?;
            let encoded = encode::algorithm(&*algorithm).ok_or(error::INVALID_ARGUMENT)?;
            let estimate = || {
                let signature = alloc::vec![0; key.longest()];
                Ok(encode::signed(&content, &encoded, &signature).len())
            };
            let whole = || {
                let signature = key.sign(text((*algorithm).id), &[&content], 0)?;
                Ok(encode::signed(&content, &encoded, &signature))
            };
            give_signed(target, size, estimate, whole)
        };
        run()
    })
}

/// A certificate that says itself who it is of. With no key, a new one is made and kept.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateSelfSignCertificate(
    key: u64,
    name: *const Blob,
    flags: u32,
    place: *const Provider,
    algorithm: *const Algorithm,
    start: *const [u16; 8],
    end: *const [u16; 8],
    extensions: *const List<Extension>,
) -> *const Certificate {
    // SAFETY: the caller guarantees it.
    let made = unsafe {
        let Some(name) = name.as_ref() else {
            finish(Err(error::INVALID_ARGUMENT));
            return ptr::null();
        };
        let place = place.as_ref().map(|place| place.read());
        let start = start.as_ref();
        let request = Request {
            name: name.bytes(),
            flags,
            algorithm: algorithm.as_ref(),
            dates: [start, end.as_ref()],
            extensions: extensions.as_ref(),
        };
        self_signed(key, place, &request)
    };
    match made {
        Ok(data) => Arc::into_raw(Certificate::new(data, None)),
        Err(error) => {
            finish(Err(error));
            ptr::null()
        }
    }
}

struct Request<'a> {
    name: &'a [u8],
    flags: u32,
    algorithm: Option<&'a Algorithm>,
    dates: [Option<&'a [u16; 8]>; 2],
    extensions: Option<&'a List<Extension>>,
}

fn time(date: &[u16; 8]) -> Result<i64> {
    let mut units = 0;
    // SAFETY: both are its own.
    match unsafe { SystemTimeToFileTime(date, &mut units) } {
        0 => Err(error::INVALID_ARGUMENT),
        _ => Ok(units),
    }
}

/// The key it is asked for: the one that is kept there or, if there is none, a new one.
fn kept(name: &str, of_machine: bool) -> Result<Arc<OwnKey>> {
    const NO_KEY_SET: u32 = 0x8009_0016;
    let opened = match ncrypt::open_saved(name, of_machine) {
        Err(code) if code as u32 == NO_KEY_SET => ncrypt::make_rsa(name, of_machine),
        opened => opened,
    };
    opened.map(OwnKey::new).map_err(|code| code as u32)
}

unsafe fn self_signed(
    handle: u64,
    place: Option<(String, u32, bool)>,
    request: &Request,
) -> Result<Arc<Data>> {
    const DO_NOT_SIGN: u32 = 1;
    const DO_NOT_SAY_WHERE: u32 = 2;
    const YEAR: i64 = 365 * 24 * 60 * 60 * 10_000_000;
    const SERIAL: usize = 16;
    const VERSION_3: u8 = 2;
    let own = match (handle, &place) {
        (0, Some((_, 1.., _))) => return Err(error::KEY_NOT_SUPPORTED),
        (0, Some((name, _, of_machine))) => Some(kept(name, *of_machine)?),
        (0, None) => Some(kept(&crate::personal::new_name(), false)?),
        _ => None,
    };
    let handle = own.as_ref().map_or(handle, |own| own.handle());
    // SAFETY: the caller keeps his open, and `own`, the new one.
    unsafe {
        let key = Signing::with(handle)?;
        // Windows still chooses SHA-1 if nobody says anything, and nobody accepts it any more.
        let (id, encoded) = match request.algorithm {
            Some(algorithm) => (text(algorithm.id), encode::algorithm(algorithm)),
            None => (key.usual(), algorithm_item(key.usual())),
        };
        let encoded = encoded.ok_or(error::INVALID_ARGUMENT)?;
        let mut now = 0;
        crate::GetSystemTimeAsFileTime(&mut now);
        let start = request.dates[0].map_or(Ok(now as i64), time)?;
        let end = request.dates[1].map_or(Ok(start + YEAR), time)?;
        let mut serial = [0; SERIAL];
        random(&mut serial);
        // Neither negative nor shorter.
        serial[0] = serial[0] & 0x7F | 0x40;
        let extensions = match request.extensions {
            Some(list) if list.count != 0 => {
                let list = encode::encode(kind::EXTENSIONS, (&raw const *list).cast())?;
                item(der::EXTENSIONS, &[&list.ok_or(error::INVALID_ARGUMENT)?])
            }
            _ => Vec::new(),
        };
        let dates = [der::write_time(start), der::write_time(end)];
        let body = item(
            der::SEQUENCE,
            &[
                &item(der::VERSION, &[&der::unsigned(&[VERSION_3])]),
                &der::unsigned(&serial),
                &encoded,
                request.name,
                &item(der::SEQUENCE, &[&dates[0], &dates[1]]),
                request.name,
                &public_item(&key.public)?,
                &extensions,
            ],
        );
        let signature = match request.flags & DO_NOT_SIGN {
            0 => key.sign(id, &[&body], 0)?,
            _ => Vec::new(),
        };
        let whole = encode::signed(&body, &encoded, &signature);
        let data = Data::parse(&whole).ok_or(error::INVALID_ARGUMENT)?;
        if request.flags & DO_NOT_SAY_WHERE == 0
            && let Some((name, of_machine)) = ncrypt::place(handle)
        {
            data.properties.put_place(&name, of_machine);
        }
        Ok(data)
    }
}

/// An `AlgorithmIdentifier` of those that sign or make hashes.
pub fn algorithm_item(id: &str) -> Option<Vec<u8>> {
    let id = id.as_bytes().iter().copied().chain([0]);
    let id: Vec<u8> = id.collect();
    let algorithm = Algorithm {
        id: id.as_ptr(),
        parameters: Blob::new(&[]),
    };
    // SAFETY: the text ends in a null.
    unsafe { encode::algorithm(&algorithm) }
}

/// `SubjectPublicKeyInfo`.
pub fn public_item(key: &Pair) -> Result<Vec<u8>> {
    let known = key.public_info().map_err(|_| error::KEY_NOT_SUPPORTED)?;
    let (id, parameters, bits) = known;
    let algorithm = item(der::SEQUENCE, &[&bcrypt::pkcs8::oid(id), &parameters]);
    let key = item(der::BIT_STRING, &[&bits]);
    Ok(item(der::SEQUENCE, &[&algorithm, &key]))
}

// --- Giving the public part, for a certificate that someone else signs ---

unsafe fn export(key: Result<Pair>, target: *mut u8, size: *mut u32) -> Bool {
    let layout = key.and_then(|key| {
        let known = key.public_info().map_err(|_| error::KEY_NOT_SUPPORTED)?;
        let (id, parameters, bits) = known;
        let mut layout = Layout::default();
        let at = layout.reserve(size_of::<PublicKey>());
        layout.text(at, &(String::from(id) + "\0"));
        layout.blob(at + 8, &parameters);
        layout.bits(at + 24, &bits);
        Ok(layout)
    });
    match layout {
        // SAFETY: the caller guarantees it.
        Ok(layout) => unsafe { layout.give(target, size) },
        Err(error) => finish(Err(error)),
    }
}

unsafe fn public_of(key: u64) -> Result<Pair> {
    // SAFETY: the caller guarantees it.
    unsafe { ncrypt::public_of(key) }.map_err(|code| code as u32)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptExportPublicKeyInfo(
    key: u64,
    _which: u32,
    _encoding: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { export(public_of(key), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptExportPublicKeyInfoEx(
    key: u64,
    _which: u32,
    _encoding: u32,
    _algorithm: *const u8,
    _flags: u32,
    _auxiliary: u64,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { export(public_of(key), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptExportPublicKeyInfoFromBCryptKeyHandle(
    key: u64,
    _encoding: u32,
    _algorithm: *const u8,
    _flags: u32,
    _auxiliary: u64,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let key = bcrypt::pair_of(key).map_err(|_| error::INVALID_ARGUMENT);
        export(key, target, size)
    }
}
