//! `ncrypt.dll`: the keys that Windows keeps for programs. The ones that only last as long as the
//! program are real, with the same algorithms as `bcrypt.dll`. None is kept: there is nowhere safe
//! to do it, neither a TPM nor a smart card.

use super::derive::Parameters;
use super::*;
use crate::memory::{LocalAlloc, LocalFree};

/// `SECURITY_STATUS`.
type Code = i32;

const OK: Code = 0;
/// The errors of `winerror.h` (`NTE_*`).
mod error {
    pub const BAD_SIGNATURE: i32 = 0x8009_0006_u32 as i32;
    pub const BAD_KEY_STATE: i32 = 0x8009_000B_u32 as i32;
    pub const NOT_FOUND: i32 = 0x8009_0011_u32 as i32;
    pub const NO_KEY_SET: i32 = 0x8009_0016_u32 as i32;
    pub const NO_PROVIDER: i32 = 0x8009_0013_u32 as i32;
    pub const PERMISSION: i32 = 0x8009_0010_u32 as i32;
    pub const BAD_DATA: i32 = 0x8009_0005_u32 as i32;
    pub const FAILED: i32 = 0x8009_0020_u32 as i32;
    pub const INVALID_HANDLE: i32 = 0x8009_0026_u32 as i32;
    pub const INVALID_PARAMETER: i32 = 0x8009_0027_u32 as i32;
    pub const BUFFER_TOO_SMALL: i32 = 0x8009_0028_u32 as i32;
    pub const NOT_SUPPORTED: i32 = 0x8009_0029_u32 as i32;
    pub const NO_MORE_ITEMS: i32 = 0x8009_002A_u32 as i32;
    pub const DEVICE_NOT_READY: i32 = 0x8009_0030_u32 as i32;
}

fn code(status: Status) -> Code {
    match status {
        Status::SUCCESS => OK,
        Status::INVALID_HANDLE => error::INVALID_HANDLE,
        super::INVALID_PARAMETER => error::INVALID_PARAMETER,
        super::BUFFER_TOO_SMALL => error::BUFFER_TOO_SMALL,
        super::NOT_SUPPORTED => error::NOT_SUPPORTED,
        super::INVALID_SIGNATURE => error::BAD_SIGNATURE,
        super::BAD_DATA => error::BAD_DATA,
        super::NOT_FOUND => error::NOT_FOUND,
        _ => error::FAILED,
    }
}

fn answer(result: core::result::Result<(), Code>) -> Code {
    result.err().unwrap_or(OK)
}

const PROVIDER: &str = "Microsoft Software Key Storage Provider";
/// The ones that Windows also has and that need a device.
const WITH_DEVICE: [&str; 2] = [
    "Microsoft Platform Crypto Provider",
    "Microsoft Smart Card Key Storage Provider",
];

/// Until it is finished, the size and the rest can be changed.
struct Stored {
    algorithm: Algorithm,
    name: &'static str,
    bits: u32,
    /// `NCRYPT_ALLOW_*`: whether the private part can be taken out.
    exports: u32,
    uses: u32,
    pair: Option<Pair>,
}

enum Thing {
    Provider,
    Key(Stored),
    /// What two keys agreed on, which `bcrypt` keeps.
    Secret(u64),
}

/// What is behind an `NCRYPT_HANDLE`. The mark tells it apart from those of `bcrypt.dll` and from
/// those already released.
struct Handle {
    mark: u64,
    thing: Thing,
}

const MARK: u64 = u64::from_le_bytes(*b"mios-ncr");

fn hand_over(thing: Thing) -> u64 {
    Box::into_raw(Box::new(Handle { mark: MARK, thing })) as u64
}

unsafe fn find<'a>(handle: u64) -> core::result::Result<&'a mut Thing, Code> {
    if handle == 0 || !handle.is_multiple_of(8) {
        return Err(error::INVALID_HANDLE);
    }
    // SAFETY: the caller guarantees that it is one of those given here.
    let handle = unsafe { &mut *(handle as *mut Handle) };
    match handle.mark {
        MARK => Ok(&mut handle.thing),
        _ => Err(error::INVALID_HANDLE),
    }
}

unsafe fn provider(handle: u64) -> core::result::Result<(), Code> {
    // SAFETY: the caller guarantees it.
    match unsafe { find(handle)? } {
        Thing::Provider => Ok(()),
        _ => Err(error::INVALID_HANDLE),
    }
}

unsafe fn key<'a>(handle: u64) -> core::result::Result<&'a mut Stored, Code> {
    // SAFETY: the caller guarantees it.
    match unsafe { find(handle)? } {
        Thing::Key(key) => Ok(key),
        _ => Err(error::INVALID_HANDLE),
    }
}

/// One that is already finished.
unsafe fn pair<'a>(handle: u64) -> core::result::Result<&'a Pair, Code> {
    // SAFETY: the caller guarantees it.
    let key = unsafe { key(handle)? };
    key.pair.as_ref().ok_or(error::BAD_KEY_STATE)
}

unsafe fn give_bytes(
    data: &[u8],
    target: *mut u8,
    room: u32,
    size: *mut u32,
) -> core::result::Result<(), Code> {
    if size.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { deliver(data, target, room, size) }.map_err(code)
}

/// The algorithms that are for keys of two parts.
fn algorithms() -> impl Iterator<Item = (&'static str, Algorithm)> {
    let all = ALGORITHMS.into_iter();
    all.filter(|(name, algorithm)| match algorithm {
        Algorithm::Rsa { .. } => *name == "RSA",
        Algorithm::Curve(size) | Algorithm::Exchange(size) => *size != 0,
        _ => false,
    })
}

fn algorithm_named(name: &[u16]) -> Option<(&'static str, Algorithm)> {
    algorithms().find(|(known, _)| same(name, known))
}

// --- Providers ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptOpenStorageProvider(
    target: *mut u64,
    name: *const u16,
    _flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let name = wide(name);
        if WITH_DEVICE.iter().any(|known| same(name, known)) {
            return error::DEVICE_NOT_READY;
        }
        if !name.is_empty() && !same(name, PROVIDER) {
            return error::NO_PROVIDER;
        }
        *target = hand_over(Thing::Provider);
    }
    OK
}

/// A single block, which is released with `NCryptFreeBuffer`.
fn block(data: &[u8]) -> *mut u8 {
    // SAFETY: the block has the size of the data.
    unsafe {
        let block = LocalAlloc(0, data.len()) as *mut u8;
        if !block.is_null() {
            block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        block
    }
}

/// `NCryptAlgorithmName` and `NCryptProviderName`: a text and up to three numbers.
struct Named {
    name: &'static str,
    numbers: [u32; 3],
}

/// `count` is how many of the numbers there are.
fn block_of(names: &[Named], count: usize) -> *mut u8 {
    // A null comment goes where the numbers do, if there are none.
    let size = 8 + (count * 4).next_multiple_of(8);
    let mut data = alloc::vec![0; names.len() * size];
    let mut places = Vec::new();
    for (at, named) in names.iter().enumerate() {
        places.push((at * size, data.len()));
        data.extend(text(named.name));
        let numbers = numbers(&named.numbers[..count]);
        data[at * size + 8..][..numbers.len()].copy_from_slice(&numbers);
    }
    let start = block(&data);
    if !start.is_null() {
        for (from, to) in places {
            // SAFETY: both places are inside the block.
            unsafe {
                start
                    .add(from)
                    .cast::<*mut u8>()
                    .write_unaligned(start.add(to))
            };
        }
    }
    start
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumStorageProviders(
    count: *mut u32,
    target: *mut *mut u8,
    _flags: u32,
) -> Code {
    if count.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let only = Named {
        name: PROVIDER,
        numbers: [0; 3],
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = 1;
        *target = block_of(&[only], 2);
    }
    OK
}

/// `NCRYPT_*_OPERATION` of each algorithm.
fn operations(algorithm: Algorithm) -> (u32, u32) {
    const ENCRYPT: u32 = 4;
    const AGREE: u32 = 8;
    const SIGN: u32 = 16;
    // And its class, which is the number of the interface.
    match algorithm {
        Algorithm::Rsa { .. } => (3, ENCRYPT | SIGN),
        Algorithm::Exchange(_) => (4, AGREE),
        _ => (5, SIGN),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumAlgorithms(
    handle: u64,
    wanted: u32,
    count: *mut u32,
    target: *mut *mut u8,
    _flags: u32,
) -> Code {
    if count.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if let Err(error) = provider(handle) {
            return error;
        }
        let found: Vec<Named> = algorithms()
            .map(|(name, algorithm)| (name, operations(algorithm)))
            .filter(|(_, (_, operations))| wanted == 0 || operations & wanted != 0)
            .map(|(name, (class, operations))| Named {
                name,
                numbers: [class, operations, 0],
            })
            .collect();
        *count = found.len() as u32;
        *target = block_of(&found, 3);
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptIsAlgSupported(
    handle: u64,
    name: *const u16,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        match provider(handle) {
            Ok(()) if algorithm_named(wide(name)).is_some() => OK,
            Ok(()) => error::NOT_SUPPORTED,
            Err(error) => error,
        }
    }
}

/// None is kept.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumKeys(
    handle: u64,
    _scope: *const u16,
    target: *mut *mut u8,
    _place: *mut *mut u8,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        if let Err(error) = provider(handle) {
            return error;
        }
        if !target.is_null() {
            *target = ptr::null_mut();
        }
    }
    error::NO_MORE_ITEMS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptFreeBuffer(buffer: *mut u8) -> Code {
    // SAFETY: the caller guarantees that it is from `block`, or null.
    unsafe { LocalFree(buffer.cast()) };
    OK
}

unsafe fn free(handle: u64) -> Code {
    // SAFETY: the caller guarantees that nobody else is using it.
    unsafe {
        if let Err(error) = find(handle) {
            return error;
        }
        let mut handle = Box::from_raw(handle as *mut Handle);
        handle.mark = 0;
        if let Thing::Secret(secret) = handle.thing {
            agree::BCryptDestroySecret(secret);
        }
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptFreeObject(handle: u64) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe { free(handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptIsKeyHandle(handle: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { key(handle) }.is_ok() as i32
}

// --- Keys ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptOpenKey(
    handle: u64,
    target: *mut u64,
    _name: *const u16,
    _kind: u32,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        if target.is_null() {
            return error::INVALID_PARAMETER;
        }
        *target = 0;
        provider(handle).err().unwrap_or(error::NO_KEY_SET)
    }
}

/// With a name it would have to be there the next time, and it would not.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptCreatePersistedKey(
    handle: u64,
    target: *mut u64,
    algorithm: *const u16,
    name: *const u16,
    _kind: u32,
    _flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if let Err(error) = provider(handle) {
            return error;
        }
        let Some((known, algorithm)) = algorithm_named(wide(algorithm)) else {
            return error::NOT_SUPPORTED;
        };
        if !wide(name).is_empty() {
            return error::NOT_SUPPORTED;
        }
        let bits = match algorithm {
            Algorithm::Curve(size) | Algorithm::Exchange(size) => size * 8,
            _ => 2048,
        };
        *target = hand_over(Thing::Key(Stored {
            algorithm,
            name: known,
            bits,
            exports: 0,
            uses: ALL_USES,
            pair: None,
        }));
    }
    OK
}

const ALL_USES: u32 = 0x00FF_FFFF;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptFinalizeKey(handle: u64, _flags: u32) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe { key(handle) }.and_then(|key| {
        if key.pair.is_some() {
            return Err(error::BAD_KEY_STATE);
        }
        let made = match key.algorithm {
            Algorithm::Rsa { can_encrypt } => Pair::new_rsa(key.bits, can_encrypt),
            Algorithm::Exchange(size) => Pair::new_curve(size, 0, true),
            Algorithm::Curve(size) => Pair::new_curve(size, 0, false),
            _ => Err(super::NOT_SUPPORTED),
        };
        key.pair = Some(made.map_err(code)?);
        Ok(())
    }))
}

/// It is not kept anywhere else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptDeleteKey(handle: u64, _flags: u32) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        match key(handle) {
            Ok(_) => free(handle),
            Err(error) => error,
        }
    }
}

const ALLOW_EXPORT: u32 = 1;
const ALLOW_PLAIN_EXPORT: u32 = 2;

/// Imported keys say in their first bytes whether they are for signing or for agreeing.
fn import(kind: &[u16], blob: &[u8]) -> Result<Pair> {
    if same(kind, "ECCPUBLICBLOB") || same(kind, "ECCPRIVATEBLOB") {
        let exchanges = blob.starts_with(b"ECK");
        return Pair::import_curve(kind, blob, 0, exchanges);
    }
    Pair::import_rsa(kind, blob, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptImportKey(
    handle: u64,
    import_key: u64,
    kind: *const u16,
    parameters: *const Parameters,
    target: *mut u64,
    blob: *const u8,
    size: u32,
    _flags: u32,
) -> Code {
    /// `NCRYPTBUFFER_PKCS_KEY_NAME`: under what name to keep it.
    const NAME: u32 = 45;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if let Err(error) = provider(handle) {
            return error;
        }
        let has_name = parameters
            .as_ref()
            .is_some_and(|parameters| parameters.find(NAME).is_some());
        // Encrypted with another key.
        if import_key != 0 || has_name {
            return error::NOT_SUPPORTED;
        }
        let pair = match import(wide(kind), bytes(blob, size)) {
            Ok(pair) => pair,
            Err(status) => return code(status),
        };
        let own = |name: &str| pair.property(&name.encode_utf16().collect::<Vec<_>>());
        let name = own("AlgorithmName").unwrap_or_default();
        let known = algorithms().find(|(known, _)| text(known) == name);
        let Some((name, algorithm)) = known else {
            return error::NOT_SUPPORTED;
        };
        let bits = own("KeyLength").and_then(|bits| bits.try_into().ok());
        *target = hand_over(Thing::Key(Stored {
            algorithm,
            name,
            bits: bits.map_or(0, u32::from_le_bytes),
            exports: 0,
            uses: ALL_USES,
            pair: Some(pair),
        }));
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptExportKey(
    handle: u64,
    export_key: u64,
    kind: *const u16,
    _parameters: *const Parameters,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        key(handle).and_then(|key| {
            let pair = key.pair.as_ref().ok_or(error::BAD_KEY_STATE)?;
            let kind = wide(kind);
            let is_private = ["RSAPRIVATEBLOB", "RSAFULLPRIVATEBLOB", "ECCPRIVATEBLOB"]
                .iter()
                .any(|known| same(kind, known));
            if is_private && key.exports & ALLOW_PLAIN_EXPORT == 0 {
                return Err(error::PERMISSION);
            }
            if export_key != 0 {
                return Err(error::NOT_SUPPORTED);
            }
            let blob = pair.export(kind).map_err(code)?;
            give_bytes(&blob, target, room, size)
        })
    })
}

// --- Properties ---

fn property(thing: &Thing, name: &[u16]) -> Option<Vec<u8>> {
    const IN_SOFTWARE: u32 = 2;
    let is = |known: &str| same(name, known);
    if is("Impl Type") {
        return Some(numbers(&[IN_SOFTWARE]));
    }
    match thing {
        Thing::Provider if is("Name") => Some(text(PROVIDER)),
        Thing::Provider if is("Version") => Some(numbers(&[0x1_0000])),
        Thing::Key(key) => Some(match () {
            _ if is("Algorithm Name") => text(key.name),
            _ if is("Algorithm Group") => text(match key.algorithm {
                Algorithm::Rsa { .. } => "RSA",
                Algorithm::Exchange(_) => "ECDH",
                _ => "ECDSA",
            }),
            _ if is("Length") => numbers(&[key.bits]),
            _ if is("Export Policy") => numbers(&[key.exports]),
            _ if is("Key Usage") => numbers(&[key.uses]),
            _ if is("Key Type") => numbers(&[0]),
            _ if is("Block Length") => numbers(&[key.bits.div_ceil(8)]),
            _ if is("SignatureLength") => numbers(&[key.pair.as_ref()?.empty().len() as u32]),
            // For whoever does not know it yet.
            _ if is("Provider Handle") => hand_over(Thing::Provider).to_le_bytes().to_vec(),
            _ => return None,
        }),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptGetProperty(
    handle: u64,
    name: *const u16,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        find(handle).and_then(|thing| {
            let name = wide(name);
            // It gives a new handle: only if it is going to be picked up.
            if same(name, "Provider Handle") && (target.is_null() || room < 8) {
                return match thing {
                    Thing::Key(_) => give_bytes(&[0; 8], target, room, size),
                    _ => Err(error::NOT_SUPPORTED),
                };
            }
            let value = property(thing, name).ok_or(error::NOT_SUPPORTED)?;
            give_bytes(&value, target, room, size)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptSetProperty(
    handle: u64,
    name: *const u16,
    value: *const u8,
    size: u32,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        key(handle).and_then(|key| {
            let name = wide(name);
            let number = bytes(value, size).first_chunk().copied();
            let number = number.map(u32::from_le_bytes);
            let number = number.ok_or(error::INVALID_PARAMETER)?;
            let is_new = key.pair.is_none();
            match () {
                _ if same(name, "Length") && is_new => {
                    // Curves have only one.
                    let accepts = match key.algorithm {
                        Algorithm::Rsa { .. } => {
                            (512..=16384).contains(&number) && number.is_multiple_of(64)
                        }
                        _ => number == key.bits,
                    };
                    if !accepts {
                        return Err(error::NOT_SUPPORTED);
                    }
                    key.bits = number;
                }
                // An imported one can also be made so that it comes out; one made here, before.
                _ if same(name, "Export Policy") && (is_new || number == 0) => {
                    key.exports = number & (ALLOW_EXPORT | ALLOW_PLAIN_EXPORT);
                }
                _ if same(name, "Key Usage") && is_new => key.uses = number,
                _ if same(name, "Length") || same(name, "Export Policy") => {
                    return Err(error::BAD_KEY_STATE);
                }
                _ => return Err(error::NOT_SUPPORTED),
            }
            Ok(())
        })
    })
}

// --- Using them ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptSignHash(
    handle: u64,
    padding: *const u8,
    hash: *const u8,
    hash_size: u32,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        pair(handle).and_then(|pair| {
            if target.is_null() {
                return give_bytes(&pair.empty(), target, room, size);
            }
            let padding = Padding::read(padding, flags).map_err(code)?;
            let signature = pair.sign(bytes(hash, hash_size), &padding).map_err(code)?;
            give_bytes(&signature, target, room, size)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptVerifySignature(
    handle: u64,
    padding: *const u8,
    hash: *const u8,
    hash_size: u32,
    signature: *const u8,
    size: u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        pair(handle).and_then(|pair| {
            let padding = Padding::read(padding, flags).map_err(code)?;
            let (hash, signature) = (bytes(hash, hash_size), bytes(signature, size));
            pair.verify(hash, signature, &padding).map_err(code)
        })
    })
}

unsafe fn crypt(
    handle: u64,
    data: &[u8],
    padding: *const u8,
    (target, room, size): (*mut u8, u32, *mut u32),
    flags: u32,
    encrypts: bool,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        pair(handle).and_then(|pair| {
            if encrypts && target.is_null() {
                return give_bytes(&pair.empty(), target, room, size);
            }
            let padding = Padding::read(padding, flags).map_err(code)?;
            let result = pair.crypt(data, &padding, encrypts).map_err(code)?;
            give_bytes(&result, target, room, size)
        })
    })
}

macro_rules! crypts {
    ($($name:ident: $encrypts:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            handle: u64,
            data: *const u8,
            data_size: u32,
            padding: *const u8,
            target: *mut u8,
            room: u32,
            size: *mut u32,
            flags: u32,
        ) -> Code {
            // SAFETY: the caller guarantees it.
            unsafe {
                let output = (target, room, size);
                crypt(handle, bytes(data, data_size), padding, output, flags, $encrypts)
            }
        }
    )* };
}

crypts! {
    NCryptEncrypt: true;
    NCryptDecrypt: false;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptSecretAgreement(
    private: u64,
    public: u64,
    target: *mut u64,
    _flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        *target = 0;
        pair(private).and_then(|own| {
            let agreed = own.agree(pair(public)?).map_err(code)?;
            *target = hand_over(Thing::Secret(give(Object::Agreed(agreed))));
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptDeriveKey(
    secret: u64,
    kind: *const u16,
    parameters: *const Parameters,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        match find(secret) {
            Ok(Thing::Secret(secret)) => code(agree::BCryptDeriveKey(
                *secret, kind, parameters, target, room, size, flags,
            )),
            Ok(_) => error::INVALID_HANDLE,
            Err(error) => error,
        }
    }
}

/// From the keys of the older functions (`CryptAcquireContext`), or proving that one comes from a
/// TPM.
macro_rules! not_supported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Code {
            error::NOT_SUPPORTED
        }
    )* };
}

not_supported! { NCryptTranslateHandle NCryptCreateClaim NCryptVerifyClaim
NCryptNotifyChangeKey NCryptKeyDerivation }
