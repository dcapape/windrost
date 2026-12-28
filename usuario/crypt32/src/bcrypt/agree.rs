//! New keys and key agreements (ECDH), which algorithms there are, and the configuration, which
//! here is not changed.

use super::derive::Parameters;
use super::digest::{Kind, keyed};
use super::{
    ALGORITHMS, Algorithm, BUFFER_TOO_SMALL, INVALID_PARAMETER, NOT_FOUND, NOT_SUPPORTED, Object,
    Pair, Result, deliver, give, hash, object, status, wide, with_provider,
};
use crate::ansi_wide::same;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ptr;

/// Creates the key right away: finishing it later has nothing to do.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptGenerateKeyPair(
    algorithm: u64,
    result: *mut u64,
    bits: u32,
    _flags: u32,
) -> Status {
    if result.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    status(unsafe {
        let pair = with_provider(algorithm, |provider| match provider.algorithm {
            Algorithm::Rsa { can_encrypt } => Pair::new_rsa(bits, can_encrypt),
            Algorithm::Curve(size) => Pair::new_curve(size, bits, false),
            Algorithm::Exchange(size) => Pair::new_curve(size, bits, true),
            _ => Err(NOT_SUPPORTED),
        });
        pair.map(|pair| *result = give(Object::Pair(pair)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptFinalizeKeyPair(key: u64, _flags: u32) -> Status {
    // SAFETY: the caller guarantees it.
    match unsafe { object(key) } {
        Ok(Object::Pair(_)) => Status::SUCCESS,
        _ => Status::INVALID_HANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptSecretAgreement(
    private: u64,
    public: u64,
    result: *mut u64,
    _flags: u32,
) -> Status {
    // SAFETY: the caller guarantees it.
    let agree = || unsafe {
        let (Object::Pair(own), Object::Pair(other)) = (object(private)?, object(public)?) else {
            return Err(Status::INVALID_HANDLE);
        };
        *result = give(Object::Agreed(own.agree(other)?));
        Ok(())
    };
    status(agree())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDestroySecret(secret: u64) -> Status {
    // SAFETY: the caller guarantees it.
    unsafe {
        match object(secret) {
            Ok(Object::Agreed(_)) => drop(Box::from_raw(secret as *mut Object)),
            _ => return Status::INVALID_HANDLE,
        }
    }
    Status::SUCCESS
}

const USE_SECRET_AS_KEY: u32 = 1;

/// A key from what was agreed: `kind` says how.
unsafe fn derive(
    secret: u64,
    kind: &[u16],
    parameters: Option<&Parameters>,
    room: Option<usize>,
    flags: u32,
) -> Result<Vec<u8>> {
    const HASH: u32 = 0;
    const PREPEND: u32 = 1;
    const APPEND: u32 = 2;
    const KEY: u32 = 3;
    // What NIST SP 800-56A says: the algorithm, the two parties and whatever they want to add.
    const DETAILS: core::ops::RangeInclusive<u32> = 8..=12;
    // SAFETY: the caller guarantees it.
    let Object::Agreed(secret) = (unsafe { object(secret)? }) else {
        return Err(Status::INVALID_HANDLE);
    };
    // SAFETY: igual.
    let find = |kind| parameters.and_then(|parameters| unsafe { parameters.find(kind) });
    let part = |kind| find(kind).unwrap_or_default();
    let named = || match find(HASH) {
        None => Ok(Kind::Sha1),
        Some(name) => super::derive::hash_named(name),
    };
    if same(kind, "HASH") {
        let mut hash = super::Hash::new(named()?, None, false);
        for part in [part(PREPEND), secret, part(APPEND)] {
            hash.update(part)?;
        }
        return hash.finish();
    }
    if same(kind, "HMAC") {
        let key = match flags & USE_SECRET_AS_KEY {
            0 => find(KEY).ok_or(INVALID_PARAMETER)?,
            _ => secret,
        };
        return Ok(keyed(named()?, key, &[part(PREPEND), secret, part(APPEND)]));
    }
    if same(kind, "TRUNCATE") {
        // As is, with the lowest byte first.
        return Ok(secret.iter().rev().copied().collect());
    }
    if same(kind, "SP800_56A_CONCAT") {
        let kind = named()?;
        let mut derived = Vec::new();
        let wanted = room.unwrap_or(kind.size());
        for number in 1u32.. {
            let mut hash = super::Hash::new(kind, None, false);
            hash.update(&number.to_be_bytes())?;
            hash.update(secret)?;
            for detail in DETAILS {
                hash.update(part(detail))?;
            }
            derived.extend(hash.finish()?);
            if derived.len() >= wanted {
                break;
            }
        }
        return Ok(derived);
    }
    Err(NOT_SUPPORTED)
}

/// Gives as much as fits: whoever wants fewer bytes asks for fewer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDeriveKey(
    secret: u64,
    kind: *const u16,
    parameters: *const Parameters,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Status {
    if kind.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    status(unsafe {
        let wanted = (!target.is_null()).then_some(room as usize);
        let derived = derive(secret, wide(kind), parameters.as_ref(), wanted, flags);
        derived.and_then(|mut derived| {
            if let Some(wanted) = wanted {
                derived.truncate(wanted);
            }
            deliver(&derived, target, room, size)
        })
    })
}

/// Like `CryptDeriveKey`: the hash, or two hashes of it if more is needed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptDeriveKeyCapi(
    source: u64,
    _algorithm: u64,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> Status {
    const BLOCK: usize = 64;
    // SAFETY: the caller guarantees it.
    let derive = || unsafe {
        let hash = hash(source)?;
        let kind = hash.kind;
        let first = hash.finish()?;
        let mut derived = first.clone();
        if size as usize > first.len() {
            derived.clear();
            for fill in [0x36, 0x5C] {
                let mut block = [fill; BLOCK];
                for (byte, value) in block.iter_mut().zip(&first) {
                    *byte ^= value;
                }
                let mut hash = super::Hash::new(kind, None, false);
                hash.update(&block)?;
                derived.extend(hash.finish()?);
            }
        }
        derived.truncate(size as usize);
        if derived.len() < size as usize || target.is_null() {
            return Err(INVALID_PARAMETER);
        }
        deliver(&derived, target, size, ptr::null_mut())
    };
    status(derive())
}

// --- What there is ---

/// `BCRYPT_ALGORITHM_IDENTIFIER`.
#[repr(C)]
struct Identifier {
    name: *const u16,
    class: u32,
    flags: u32,
}

const CIPHER: u32 = 1;
const HASH: u32 = 2;
const ENCRYPTION: u32 = 3;
const AGREEMENT: u32 = 4;
const SIGNATURE: u32 = 5;
const RANDOM: u32 = 6;
const DERIVATION: u32 = 7;

fn class_of(algorithm: Algorithm) -> u32 {
    match algorithm {
        Algorithm::Hash(_) => HASH,
        Algorithm::Aes => CIPHER,
        Algorithm::Rsa { can_encrypt: true } => ENCRYPTION,
        Algorithm::Rsa { can_encrypt: false } | Algorithm::Curve(_) => SIGNATURE,
        Algorithm::Exchange(_) => AGREEMENT,
        Algorithm::Random => RANDOM,
        Algorithm::Pbkdf2 | Algorithm::Counter | Algorithm::Hkdf => DERIVATION,
    }
}

/// A block that is freed with `BCryptFreeBuffer`: the beginning, zeroed, and the texts after it.
/// Also returns where each text ends up.
unsafe fn block(start: usize, texts: &[&str]) -> Option<(*mut u8, Vec<*const u16>)> {
    let texts = texts.iter().map(|text| super::text(text));
    let texts: Vec<Vec<u8>> = texts.collect();
    let mut data = alloc::vec![0; start];
    data.extend(texts.iter().flatten());
    let block = crate::memory::local(&data);
    if block.is_null() {
        return None;
    }
    let mut at = start;
    let places = texts.iter().map(|text| {
        let place = block.wrapping_add(at).cast::<u16>().cast_const();
        at += text.len();
        place
    });
    let places = places.collect();
    Some((block, places))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEnumAlgorithms(
    wanted: u32,
    count: *mut u32,
    result: *mut *mut u8,
    _flags: u32,
) -> Status {
    if count.is_null() || result.is_null() {
        return INVALID_PARAMETER;
    }
    let is_wanted = |algorithm| wanted == 0 || wanted >> (class_of(algorithm) - 1) & 1 != 0;
    let found = ALGORITHMS
        .iter()
        .filter(|(_, algorithm)| is_wanted(*algorithm));
    let found: Vec<_> = found.collect();
    let names: Vec<&str> = found.iter().map(|(name, _)| *name).collect();
    // SAFETY: the block starts with space for all of them.
    unsafe {
        let Some((block, places)) = block(found.len() * size_of::<Identifier>(), &names) else {
            return Status::NO_MEMORY;
        };
        for (at, ((_, algorithm), name)) in found.iter().zip(places).enumerate() {
            block.cast::<Identifier>().add(at).write(Identifier {
                name,
                class: class_of(*algorithm),
                flags: 0,
            });
        }
        (*count, *result) = (found.len() as u32, block);
    }
    Status::SUCCESS
}

const PROVIDER: &str = "Microsoft Primitive Provider";

/// Who provides an algorithm: always the same one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEnumProviders(
    name: *const u16,
    count: *mut u32,
    result: *mut *mut u8,
    _flags: u32,
) -> Status {
    if name.is_null() || count.is_null() || result.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it; the block starts with space for the pointer.
    unsafe {
        let name = wide(name);
        if !ALGORITHMS.iter().any(|(known, _)| same(name, known)) {
            return NOT_FOUND;
        }
        let Some((block, places)) = block(8, &[PROVIDER]) else {
            return Status::NO_MEMORY;
        };
        block.cast::<*const u16>().write(places[0]);
        (*count, *result) = (1, block);
    }
    Status::SUCCESS
}

/// What has been given in a block, and with its size (`CRYPT_PROVIDERS`: how many and which).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptEnumRegisteredProviders(
    size: *mut u32,
    result: *mut *mut u8,
) -> Status {
    /// How many and a pointer to the list, which goes after it.
    const START: usize = 24;
    if size.is_null() || result.is_null() {
        return INVALID_PARAMETER;
    }
    let needed = (START + (PROVIDER.len() + 1) * 2) as u32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = size.replace(needed);
        let is_given = !(*result).is_null();
        if is_given && room < needed {
            return BUFFER_TOO_SMALL;
        }
        let Some((block, places)) = block(START, &[PROVIDER]) else {
            return Status::NO_MEMORY;
        };
        let target = if is_given { *result } else { block };
        let name = target.wrapping_add(places[0] as usize - block as usize);
        if is_given {
            target.copy_from_nonoverlapping(block, needed as usize);
            super::BCryptFreeBuffer(block);
        }
        target.cast::<u32>().write(1);
        target.add(8).cast::<*mut u8>().write(target.add(16));
        target.add(16).cast::<*mut u8>().write(name);
        *result = target;
    }
    Status::SUCCESS
}

// --- The configuration ---

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Status {
            $answer
        }
    )*)* };
}

answers! {
    NOT_FOUND => {
        BCryptEnumContexts BCryptEnumContextFunctions BCryptEnumContextFunctionProviders
        BCryptQueryContextConfiguration BCryptQueryContextFunctionConfiguration
        BCryptQueryContextFunctionProperty BCryptQueryProviderRegistration
    }
    Status::ACCESS_DENIED => {
        BCryptAddContextFunction BCryptAddContextFunctionProvider BCryptConfigureContext
        BCryptConfigureContextFunction BCryptCreateContext BCryptDeleteContext
        BCryptRegisterProvider BCryptUnregisterProvider BCryptRemoveContextFunction
        BCryptRemoveContextFunctionProvider BCryptSetContextFunctionProperty
    }
    // Several hashes at once: whoever uses them asks first whether they are available.
    NOT_SUPPORTED => {
        BCryptCreateMultiHash BCryptProcessMultiOperations BCryptRegisterConfigChangeNotify
        BCryptUnregisterConfigChangeNotify
    }
}
