//! `bcrypt.dll`: hashes, AES, RSA and elliptic curves, with the RustCrypto libraries, which are the
//! same ones used to check certificates.

mod agree;
mod asymmetric;
mod derive;
mod digest;
mod guard;
pub mod keeper;
pub mod ncrypt;
pub mod pkcs8;
mod saved;
mod symmetric;

use crate::ansi_wide::same;
use alloc::boxed::Box;
use alloc::vec::Vec;
pub use asymmetric::{Padding, Pair};
use comun::nt::Status;
use core::sync::atomic::{AtomicU8, Ordering};
use core::{ptr, slice};
pub use derive::pbkdf2;
use digest::Hash;
pub use digest::{Kind, keyed, plain};
pub use symmetric::{Mode, Secret};

type Result<T = ()> = core::result::Result<T, Status>;

const NOT_FOUND: Status = Status(0xC000_0225);
const NOT_SUPPORTED: Status = Status(0xC000_00BB);
const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);
const INVALID_BUFFER_SIZE: Status = Status(0xC000_0206);
const INVALID_SIGNATURE: Status = Status(0xC000_A000);
const TAG_MISMATCH: Status = Status(0xC000_A002);
const BAD_DATA: Status = Status(0xC000_003E);
const INVALID_PARAMETER: Status = Status::INVALID_PARAMETER;

fn status(result: Result) -> Status {
    result.err().unwrap_or(Status::SUCCESS)
}

#[derive(Clone, Copy, PartialEq)]
enum Algorithm {
    Hash(Kind),
    Aes,
    Rsa {
        can_encrypt: bool,
    },
    /// The bytes of each coordinate; zero if the key says it.
    Curve(u32),
    /// The same, for agreeing on a key instead of signing.
    Exchange(u32),
    Random,
    Pbkdf2,
    Counter,
    Hkdf,
}

const ALGORITHMS: [(&str, Algorithm); 22] = [
    ("MD5", Algorithm::Hash(Kind::Md5)),
    ("SHA1", Algorithm::Hash(Kind::Sha1)),
    ("SHA256", Algorithm::Hash(Kind::Sha256)),
    ("SHA384", Algorithm::Hash(Kind::Sha384)),
    ("SHA512", Algorithm::Hash(Kind::Sha512)),
    ("AES", Algorithm::Aes),
    ("RSA", Algorithm::Rsa { can_encrypt: true }),
    ("RSA_SIGN", Algorithm::Rsa { can_encrypt: false }),
    ("ECDSA_P256", Algorithm::Curve(32)),
    ("ECDSA_P384", Algorithm::Curve(48)),
    ("ECDSA_P521", Algorithm::Curve(66)),
    ("ECDSA", Algorithm::Curve(0)),
    ("ECDH_P256", Algorithm::Exchange(32)),
    ("ECDH_P384", Algorithm::Exchange(48)),
    ("ECDH_P521", Algorithm::Exchange(66)),
    ("ECDH", Algorithm::Exchange(0)),
    ("RNG", Algorithm::Random),
    ("FIPS186DSARNG", Algorithm::Random),
    ("DUALECRNG", Algorithm::Random),
    ("PBKDF2", Algorithm::Pbkdf2),
    ("SP800_108_CTR_HMAC", Algorithm::Counter),
    ("HKDF", Algorithm::Hkdf),
];

/// The bits of a curve whose coordinates take up that many bytes.
pub fn curve_bits(size: u32) -> u32 {
    match size {
        66 => 521,
        size => size * 8,
    }
}

/// What is behind a `BCRYPT_ALG_HANDLE`.
struct Provider {
    algorithm: Algorithm,
    /// Its hashes have a key.
    is_keyed: bool,
    is_reusable: bool,
    mode: AtomicU8,
}

struct Key {
    secret: Secret,
    mode: AtomicU8,
}

/// All objects are given as a pointer to one of these: the size does not matter, because they
/// always go in their own block.
#[allow(clippy::large_enum_variant)]
enum Object {
    Provider(Provider),
    Hash(Hash),
    Key(Key),
    Pair(Pair),
    /// What is given to derive keys, and with which algorithm.
    Seed(derive::Seed),
    /// What was agreed between two keys.
    Agreed(Vec<u8>),
}

fn give(object: Object) -> u64 {
    Box::into_raw(Box::new(object)) as u64
}

/// The fixed numbers that name an algorithm without opening it.
fn fixed(handle: u64) -> Option<Provider> {
    const KEYED: u64 = 0x80;
    let (algorithm, is_keyed, mode) = match handle {
        0x21 | 0x31 | 0x41 | 0x51 | 0x61 | 0x91 | 0xA1 | 0xB1 | 0xC1 | 0xD1 => {
            let is_keyed = handle & KEYED != 0;
            // They go in the same order, and the keyed ones, seven places later.
            let index = (handle >> 4) as usize - if is_keyed { 9 } else { 2 };
            (ALGORITHMS[index].1, is_keyed, Mode::Cbc)
        }
        0x81 => (Algorithm::Random, false, Mode::Cbc),
        0xE1 => (Algorithm::Rsa { can_encrypt: true }, false, Mode::Cbc),
        0xF1 => (Algorithm::Curve(0), false, Mode::Cbc),
        0x1A1 => (Algorithm::Aes, false, Mode::Cbc),
        0x1B1 => (Algorithm::Aes, false, Mode::Ecb),
        0x1E1 => (Algorithm::Aes, false, Mode::Gcm),
        0x291 => (Algorithm::Exchange(0), false, Mode::Cbc),
        0x2A1 => (Algorithm::Exchange(32), false, Mode::Cbc),
        0x2B1 => (Algorithm::Exchange(48), false, Mode::Cbc),
        0x2C1 => (Algorithm::Exchange(66), false, Mode::Cbc),
        0x2E1 => (Algorithm::Curve(32), false, Mode::Cbc),
        0x2F1 => (Algorithm::Curve(48), false, Mode::Cbc),
        0x301 => (Algorithm::Curve(66), false, Mode::Cbc),
        0x311 => (Algorithm::Rsa { can_encrypt: false }, false, Mode::Cbc),
        0x331 => (Algorithm::Pbkdf2, false, Mode::Cbc),
        0x341 => (Algorithm::Counter, false, Mode::Cbc),
        0x391 => (Algorithm::Hkdf, false, Mode::Cbc),
        _ => return None,
    };
    Some(Provider {
        algorithm,
        is_keyed,
        is_reusable: false,
        mode: AtomicU8::new(mode as u8),
    })
}

/// Does something with an algorithm, either opened or one of the fixed ones.
unsafe fn with_provider<T>(handle: u64, action: impl FnOnce(&Provider) -> Result<T>) -> Result<T> {
    const LAST_FIXED: u64 = 0x1000;
    if handle < LAST_FIXED {
        return action(&fixed(handle).ok_or(Status::INVALID_HANDLE)?);
    }
    match unsafe { &*(handle as *const Object) } {
        Object::Provider(provider) => action(provider),
        _ => Err(Status::INVALID_HANDLE),
    }
}

/// Cualquier otro objeto.
unsafe fn object<'a>(handle: u64) -> Result<&'a Object> {
    // A pointer is always even; the fixed algorithms, odd.
    if handle == 0 || handle & 1 != 0 {
        return Err(Status::INVALID_HANDLE);
    }
    Ok(unsafe { &*(handle as *const Object) })
}

/// The key of a program, without its private part.
pub unsafe fn pair_of(handle: u64) -> Result<Pair> {
    // SAFETY: the caller guarantees it.
    match unsafe { object(handle)? } {
        Object::Pair(pair) => Ok(pair.public()),
        _ => Err(Status::INVALID_HANDLE),
    }
}

/// A hash, which a program does not use from two threads at once.
unsafe fn hash<'a>(handle: u64) -> Result<&'a mut Hash> {
    unsafe { object(handle)? };
    match unsafe { &mut *(handle as *mut Object) } {
        Object::Hash(hash) => Ok(hash),
        _ => Err(Status::INVALID_HANDLE),
    }
}

/// Where the guardian keeps its things.
pub fn keeper_folder() -> alloc::string::String {
    saved::folder("")
}

unsafe fn bytes<'a>(data: *const u8, size: u32) -> &'a [u8] {
    if data.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(data, size as usize) }
}

unsafe fn wide<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    let length = (0..)
        .take_while(|&at| unsafe { *text.add(at) } != 0)
        .count();
    unsafe { slice::from_raw_parts(text, length) }
}

/// Copies a result, if it fits. With no space it says how much is needed.
unsafe fn deliver(data: &[u8], target: *mut u8, room: u32, size: *mut u32) -> Result {
    unsafe {
        if !size.is_null() {
            *size = data.len() as u32;
        }
        if target.is_null() {
            return Ok(());
        }
        if (room as usize) < data.len() {
            return Err(BUFFER_TOO_SMALL);
        }
        // The output may be written where the input was.
        target.copy_from(data.as_ptr(), data.len());
    }
    Ok(())
}

// --- Algoritmos ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptOpenAlgorithmProvider(
    result: *mut u64,
    name: *const u16,
    _implementation: *const u16,
    flags: u32,
) -> Status {
    const KEYED: u32 = 8;
    const REUSABLE: u32 = 0x20;
    if result.is_null() || name.is_null() {
        return INVALID_PARAMETER;
    }
    let name = unsafe { wide(name) };
    let Some((_, algorithm)) = ALGORITHMS.iter().find(|(known, _)| same(name, known)) else {
        return NOT_FOUND;
    };
    let provider = Provider {
        algorithm: *algorithm,
        is_keyed: flags & KEYED != 0,
        is_reusable: flags & REUSABLE != 0,
        mode: AtomicU8::new(Mode::Cbc as u8),
    };
    unsafe { *result = give(Object::Provider(provider)) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptCloseAlgorithmProvider(handle: u64, _flags: u32) -> Status {
    if fixed(handle).is_some() {
        return Status::SUCCESS;
    }
    match unsafe { object(handle) } {
        Ok(Object::Provider(_)) => {
            drop(unsafe { Box::from_raw(handle as *mut Object) });
            Status::SUCCESS
        }
        _ => Status::INVALID_HANDLE,
    }
}

/// Here there is only one encryption library, and it is not chosen.
#[unsafe(no_mangle)]
pub extern "system" fn BCryptResolveProviders(
    _context: u64,
    _interface: u32,
    _function: u64,
    _provider: u64,
    _mode: u32,
    _flags: u32,
    _size: u64,
    _result: u64,
) -> Status {
    NOT_FOUND
}

/// What the functions that make lists give.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptFreeBuffer(buffer: *mut u8) {
    unsafe { crate::memory::CryptMemFree(buffer) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGetFipsAlgorithmMode(is_enabled: *mut u8) -> Status {
    unsafe { *is_enabled = 0 };
    Status::SUCCESS
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ProcessPrng(target: *mut u8, size: usize) -> i32;
}

pub fn random(target: &mut [u8]) {
    // SAFETY: the size is its own. It does not fail.
    unsafe { ProcessPrng(target.as_mut_ptr(), target.len()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenRandom(
    _algorithm: u64,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> Status {
    if target.is_null() && size != 0 {
        return INVALID_PARAMETER;
    }
    unsafe { ProcessPrng(target, size as usize) };
    Status::SUCCESS
}

// --- Propiedades ---

/// The space objects take up in Windows. Here they go separately, but some programs reserve the
/// space.
const HASH_OBJECT: u32 = 0x200;
const KEY_OBJECT: u32 = 0x400;

fn numbers(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn text(value: &str) -> Vec<u8> {
    let units = value.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn mode_of(mode: &AtomicU8) -> Mode {
    Mode::from_number(mode.load(Ordering::Relaxed))
}

fn algorithm_name(algorithm: Algorithm) -> Vec<u8> {
    let known = ALGORITHMS.iter().find(|(_, known)| *known == algorithm);
    text(known.map_or("", |(name, _)| name))
}

fn provider_property(provider: &Provider, name: &[u16]) -> Option<Vec<u8>> {
    if same(name, "AlgorithmName") {
        return Some(algorithm_name(provider.algorithm));
    }
    Some(match provider.algorithm {
        Algorithm::Hash(kind) => hash_property(kind, name)?,
        Algorithm::Aes if same(name, "KeyLengths") => numbers(&[128, 256, 64]),
        Algorithm::Aes => key_property(mode_of(&provider.mode), None, name)?,
        Algorithm::Rsa { .. } if same(name, "KeyLengths") => numbers(&[512, 16384, 64]),
        Algorithm::Rsa { .. } if same(name, "PaddingSchemes") => numbers(&[0xF]),
        Algorithm::Curve(size @ 1..) | Algorithm::Exchange(size @ 1..)
            if same(name, "KeyLengths") =>
        {
            numbers(&[curve_bits(size), curve_bits(size), 0])
        }
        _ => return None,
    })
}

fn hash_property(kind: Kind, name: &[u16]) -> Option<Vec<u8>> {
    Some(match () {
        _ if same(name, "ObjectLength") => numbers(&[HASH_OBJECT]),
        _ if same(name, "HashDigestLength") => numbers(&[kind.size() as u32]),
        _ if same(name, "HashBlockLength") => numbers(&[kind.block() as u32]),
        _ if same(name, "AlgorithmName") => algorithm_name(Algorithm::Hash(kind)),
        _ => return None,
    })
}

fn key_property(mode: Mode, secret: Option<&Secret>, name: &[u16]) -> Option<Vec<u8>> {
    const BLOCK: u32 = 16;
    Some(match () {
        _ if same(name, "ObjectLength") => numbers(&[KEY_OBJECT]),
        _ if same(name, "BlockLength") => numbers(&[BLOCK]),
        _ if same(name, "BlockSizeList") => numbers(&[BLOCK]),
        _ if same(name, "ChainingMode") => text(mode.name()),
        _ if same(name, "AuthTagLength") && mode == Mode::Gcm => numbers(&[12, 16, 1]),
        _ if same(name, "KeyLength") || same(name, "KeyStrength") => {
            numbers(&[secret?.bytes().len() as u32 * 8])
        }
        _ if same(name, "AlgorithmName") => algorithm_name(Algorithm::Aes),
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGetProperty(
    handle: u64,
    name: *const u16,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    _flags: u32,
) -> Status {
    if name.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    let name = unsafe { wide(name) };
    let value = match unsafe { object(handle) } {
        Ok(Object::Hash(hash)) => hash_property(hash.kind, name),
        Ok(Object::Key(key)) => key_property(mode_of(&key.mode), Some(&key.secret), name),
        Ok(Object::Pair(pair)) => pair.property(name),
        Ok(Object::Seed(_) | Object::Agreed(_)) => None,
        _ => match unsafe { with_provider(handle, |found| Ok(provider_property(found, name))) } {
            Ok(value) => value,
            Err(error) => return error,
        },
    };
    let Some(value) = value else {
        return NOT_SUPPORTED;
    };
    status(unsafe { deliver(&value, target, room, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptSetProperty(
    handle: u64,
    name: *const u16,
    value: *const u8,
    size: u32,
    _flags: u32,
) -> Status {
    if name.is_null() {
        return INVALID_PARAMETER;
    }
    let name = unsafe { wide(name) };
    let value = unsafe { bytes(value, size) };
    let set_mode = |mode: &AtomicU8| {
        if !same(name, "ChainingMode") {
            return Err(NOT_SUPPORTED);
        }
        let (units, _) = value.as_chunks();
        let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
        let end = units.iter().position(|&unit| unit == 0);
        let wanted = &units[..end.unwrap_or(units.len())];
        let modes = [Mode::Cbc, Mode::Ecb, Mode::Gcm];
        let found = modes.into_iter().find(|mode| same(wanted, mode.name()));
        mode.store(found.ok_or(NOT_SUPPORTED)? as u8, Ordering::Relaxed);
        Ok(())
    };
    status(match unsafe { object(handle) } {
        Ok(Object::Key(key)) if same(name, "IV") => key.secret.set_start(value),
        Ok(Object::Key(key)) => set_mode(&key.mode),
        Ok(Object::Seed(seed)) => seed.set(name, value),
        Ok(Object::Provider(provider)) if provider.algorithm == Algorithm::Aes => {
            set_mode(&provider.mode)
        }
        Ok(_) => Err(NOT_SUPPORTED),
        Err(error) => Err(error),
    })
}

// --- Hashes ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptCreateHash(
    algorithm: u64,
    result: *mut u64,
    _place: *mut u8,
    _place_size: u32,
    secret: *const u8,
    secret_size: u32,
    flags: u32,
) -> Status {
    const REUSABLE: u32 = 0x20;
    if result.is_null() {
        return INVALID_PARAMETER;
    }
    let created = unsafe {
        with_provider(algorithm, |provider| {
            let Algorithm::Hash(kind) = provider.algorithm else {
                return Err(NOT_SUPPORTED);
            };
            let secret = provider.is_keyed.then(|| bytes(secret, secret_size));
            let is_reusable = provider.is_reusable || flags & REUSABLE != 0;
            Ok(Hash::new(kind, secret, is_reusable))
        })
    };
    status(created.map(|hash| unsafe { *result = give(Object::Hash(hash)) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptHashData(
    handle: u64,
    data: *const u8,
    size: u32,
    _flags: u32,
) -> Status {
    status(unsafe { hash(handle).and_then(|hash| hash.update(bytes(data, size))) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptFinishHash(
    handle: u64,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> Status {
    let finish = || {
        let hash = unsafe { hash(handle)? };
        if size as usize != hash.kind.size() || target.is_null() {
            return Err(INVALID_PARAMETER);
        }
        unsafe { deliver(&hash.finish()?, target, size, ptr::null_mut()) }
    };
    status(finish())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDuplicateHash(
    handle: u64,
    result: *mut u64,
    _place: *mut u8,
    _place_size: u32,
    _flags: u32,
) -> Status {
    status(unsafe { hash(handle).map(|hash| *result = give(Object::Hash(hash.clone()))) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDestroyHash(handle: u64) -> Status {
    match unsafe { hash(handle) } {
        Ok(_) => {
            drop(unsafe { Box::from_raw(handle as *mut Object) });
            Status::SUCCESS
        }
        Err(error) => error,
    }
}

/// Everything in one go.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptHash(
    algorithm: u64,
    secret: *const u8,
    secret_size: u32,
    data: *const u8,
    size: u32,
    target: *mut u8,
    room: u32,
) -> Status {
    let mut handle = 0;
    unsafe {
        let place = ptr::null_mut();
        let made = BCryptCreateHash(algorithm, &mut handle, place, 0, secret, secret_size, 0);
        if made != Status::SUCCESS {
            return made;
        }
        let mut result = BCryptHashData(handle, data, size, 0);
        if result == Status::SUCCESS {
            result = BCryptFinishHash(handle, target, room, 0);
        }
        BCryptDestroyHash(handle);
        result
    }
}

// --- Claves ---

/// `BCRYPT_KEY_DATA_BLOB_HEADER`: "KDBM", the version and the size.
const KEY_BLOB: [u32; 2] = [0x4D42_444B, 1];

fn new_key(provider: &Provider, secret: &[u8]) -> Result<Object> {
    let seed = |kind| Ok(Object::Seed(derive::Seed::new(kind, secret)));
    match provider.algorithm {
        Algorithm::Aes => Ok(Object::Key(Key {
            secret: Secret::new(secret).ok_or(INVALID_PARAMETER)?,
            mode: AtomicU8::new(provider.mode.load(Ordering::Relaxed)),
        })),
        Algorithm::Pbkdf2 => seed(derive::Kind::Pbkdf2),
        Algorithm::Counter => seed(derive::Kind::Counter),
        Algorithm::Hkdf => seed(derive::Kind::Hkdf),
        _ => Err(NOT_SUPPORTED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenerateSymmetricKey(
    algorithm: u64,
    result: *mut u64,
    _place: *mut u8,
    _place_size: u32,
    secret: *const u8,
    size: u32,
    _flags: u32,
) -> Status {
    let key = unsafe { with_provider(algorithm, |found| new_key(found, bytes(secret, size))) };
    status(key.map(|key| unsafe { *result = give(key) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptImportKey(
    algorithm: u64,
    _import_key: u64,
    kind: *const u16,
    result: *mut u64,
    _place: *mut u8,
    _place_size: u32,
    blob: *const u8,
    size: u32,
    _flags: u32,
) -> Status {
    let (kind, blob) = unsafe { (wide(kind), bytes(blob, size)) };
    if !same(kind, "KeyDataBlob") {
        return NOT_SUPPORTED;
    }
    let secret = blob.split_at_checked(12).filter(|(head, secret)| {
        let head = head.as_chunks().0;
        head[..2] == KEY_BLOB.map(u32::to_le_bytes)
            && u32::from_le_bytes(head[2]) as usize <= secret.len()
    });
    let Some((head, secret)) = secret else {
        return INVALID_PARAMETER;
    };
    let secret = &secret[..head[8] as usize];
    let key = unsafe { with_provider(algorithm, |found| new_key(found, secret)) };
    status(key.map(|key| unsafe { *result = give(key) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptImportKeyPair(
    algorithm: u64,
    _import_key: u64,
    kind: *const u16,
    result: *mut u64,
    blob: *const u8,
    size: u32,
    _flags: u32,
) -> Status {
    let (kind, blob) = unsafe { (wide(kind), bytes(blob, size)) };
    let pair = unsafe {
        with_provider(algorithm, |provider| match provider.algorithm {
            Algorithm::Rsa { can_encrypt } => Pair::import_rsa(kind, blob, can_encrypt),
            Algorithm::Curve(size) => Pair::import_curve(kind, blob, size, false),
            Algorithm::Exchange(size) => Pair::import_curve(kind, blob, size, true),
            _ => Err(NOT_SUPPORTED),
        })
    };
    status(pair.map(|pair| unsafe { *result = give(Object::Pair(pair)) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptExportKey(
    key: u64,
    _export_key: u64,
    kind: *const u16,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    _flags: u32,
) -> Status {
    let kind = unsafe { wide(kind) };
    let blob = match unsafe { object(key) } {
        Ok(Object::Key(key)) if same(kind, "KeyDataBlob") => {
            let secret = key.secret.bytes();
            let [magic, version] = KEY_BLOB;
            Ok([&numbers(&[magic, version, secret.len() as u32]), secret].concat())
        }
        Ok(Object::Pair(pair)) => pair.export(kind),
        Ok(_) => Err(NOT_SUPPORTED),
        Err(error) => Err(error),
    };
    status(blob.and_then(|blob| unsafe { deliver(&blob, target, room, size) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDuplicateKey(
    key: u64,
    result: *mut u64,
    _place: *mut u8,
    _place_size: u32,
    _flags: u32,
) -> Status {
    let copy = match unsafe { object(key) } {
        Ok(Object::Key(key)) => Object::Key(Key {
            secret: key.secret.clone(),
            mode: AtomicU8::new(key.mode.load(Ordering::Relaxed)),
        }),
        Ok(Object::Seed(seed)) => Object::Seed(seed.clone()),
        Ok(Object::Pair(pair)) => Object::Pair(pair.clone()),
        _ => return Status::INVALID_HANDLE,
    };
    unsafe { *result = give(copy) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDestroyKey(key: u64) -> Status {
    match unsafe { object(key) } {
        Ok(Object::Key(_) | Object::Pair(_) | Object::Seed(_)) => {
            drop(unsafe { Box::from_raw(key as *mut Object) });
            Status::SUCCESS
        }
        _ => Status::INVALID_HANDLE,
    }
}

// --- Cifrar ---

const BLOCK_PADDING: u32 = 1;

/// Where and with what it is encrypted: the arguments shared by the two functions.
struct Call {
    key: u64,
    padding: *const u8,
    start: *mut u8,
    start_size: u32,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
}

impl Call {
    unsafe fn run(&self, data: &[u8], encrypts: bool) -> Result {
        let key = match unsafe { object(self.key)? } {
            Object::Key(key) => key,
            Object::Pair(pair) => {
                if encrypts && self.target.is_null() {
                    return unsafe { deliver(&pair.empty(), self.target, self.room, self.size) };
                }
                let padding = unsafe { asymmetric::Padding::read(self.padding, self.flags)? };
                let result = pair.crypt(data, &padding, encrypts)?;
                return unsafe { deliver(&result, self.target, self.room, self.size) };
            }
            _ => return Err(NOT_SUPPORTED),
        };
        let mode = mode_of(&key.mode);
        let has_padding = self.flags & BLOCK_PADDING != 0 && mode != Mode::Gcm;
        let whole = data.len()
            + if has_padding && encrypts {
                16 - data.len() % 16
            } else {
                0
            };
        if self.target.is_null() {
            unsafe { *self.size = whole as u32 };
            return Ok(());
        }
        if encrypts && (self.room as usize) < whole {
            unsafe { *self.size = whole as u32 };
            return Err(BUFFER_TOO_SMALL);
        }
        let mut data = data.to_vec();
        if mode == Mode::Gcm {
            unsafe {
                let info = &mut *self.padding.cast_mut().cast::<symmetric::Authenticated>();
                let has_room = data.len() <= self.room as usize;
                if self.padding.is_null() || !has_room {
                    return Err(INVALID_PARAMETER);
                }
                key.secret.authenticated(info, &mut data, encrypts)?;
                return deliver(&data, self.target, self.room, self.size);
            }
        }
        if has_padding && encrypts {
            data.resize(whole, (whole - data.len()) as u8);
        }
        if !data.len().is_multiple_of(16) {
            return Err(INVALID_BUFFER_SIZE);
        }
        let mut start = [0; 16];
        if mode == Mode::Cbc {
            start = key.secret.start();
            if !self.start.is_null() {
                let given = unsafe { bytes(self.start, self.start_size) };
                start = given.try_into().map_err(|_| INVALID_PARAMETER)?;
            }
        }
        key.secret.blocks(mode, &mut start, &mut data, encrypts);
        // Whoever continues from where it was gives the same place in the next call.
        if mode == Mode::Cbc && !self.start.is_null() {
            unsafe { self.start.copy_from_nonoverlapping(start.as_ptr(), 16) };
        }
        if has_padding && !encrypts {
            let count = *data.last().ok_or(BAD_DATA)? as usize;
            let is_right = (1..=16).contains(&count)
                && data[data.len() - count..]
                    .iter()
                    .all(|&c| c as usize == count);
            if !is_right {
                return Err(BAD_DATA);
            }
            data.truncate(data.len() - count);
        }
        unsafe { deliver(&data, self.target, self.room, self.size) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEncrypt(
    key: u64,
    data: *const u8,
    data_size: u32,
    padding: *const u8,
    start: *mut u8,
    start_size: u32,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Status {
    let call = Call {
        key,
        padding,
        start,
        start_size,
        target,
        room,
        size,
        flags,
    };
    status(unsafe { call.run(bytes(data, data_size), true) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDecrypt(
    key: u64,
    data: *const u8,
    data_size: u32,
    padding: *const u8,
    start: *mut u8,
    start_size: u32,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Status {
    let call = Call {
        key,
        padding,
        start,
        start_size,
        target,
        room,
        size,
        flags,
    };
    status(unsafe { call.run(bytes(data, data_size), false) })
}

// --- Firmar ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptVerifySignature(
    key: u64,
    padding: *const u8,
    hash: *const u8,
    hash_size: u32,
    signature: *const u8,
    size: u32,
    flags: u32,
) -> Status {
    let verify = || unsafe {
        let Object::Pair(pair) = object(key)? else {
            return Err(NOT_SUPPORTED);
        };
        let padding = asymmetric::Padding::read(padding, flags)?;
        pair.verify(bytes(hash, hash_size), bytes(signature, size), &padding)
    };
    status(verify())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptSignHash(
    key: u64,
    padding: *const u8,
    hash: *const u8,
    hash_size: u32,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Status {
    let sign = || unsafe {
        let Object::Pair(pair) = object(key)? else {
            return Err(NOT_SUPPORTED);
        };
        if target.is_null() {
            return deliver(&pair.empty(), target, room, size);
        }
        let padding = asymmetric::Padding::read(padding, flags)?;
        let signature = pair.sign(bytes(hash, hash_size), &padding)?;
        deliver(&signature, target, room, size)
    };
    status(sign())
}
