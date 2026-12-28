//! The functions that programs add for their own kinds of certificates, and the ones that know how
//! to sign each kind of file.

use crate::memory::{self, Name};
use crate::{Bool, ansi, error, file, finish};
use alloc::string::String;
use alloc::string::ToString;
use alloc::vec::Vec;
use comun::user::Lock;

/// A function, for which kind and with which identifier.
struct Added {
    function: Vec<u8>,
    id: String,
    address: u64,
}

static ADDED: Lock<Vec<Added>> = Lock::new(Vec::new());
/// The names of the open sets: the handle is their position plus one.
static SETS: Lock<Vec<Vec<u8>>> = Lock::new(Vec::new());

/// `CRYPT_OID_FUNC_ENTRY`.
#[repr(C)]
pub struct Entry {
    id: *const u8,
    address: u64,
}

/// Those that are a number are written like this.
unsafe fn id(name: *const u8) -> String {
    // SAFETY: the caller guarantees it.
    match unsafe { memory::name(name) } {
        Name::Number(number) => alloc::format!("#{number}"),
        Name::Text(text) => text.to_string(),
    }
}

/// They stay valid for as long as the program lasts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptInstallOIDFunctionAddress(
    _module: u64,
    _encoding: u32,
    function: *const u8,
    count: u32,
    entries: *const Entry,
    flags: u32,
) -> Bool {
    const BEFORE: u32 = 1;
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut added = ADDED.lock();
        for at in 0..count as usize {
            let entry = &*entries.add(at);
            let new = Added {
                function: ansi(function).to_vec(),
                id: id(entry.id),
                address: entry.address,
            };
            match flags & BEFORE {
                0 => added.push(new),
                _ => added.insert(0, new),
            }
        }
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptInitOIDFunctionSet(function: *const u8, _flags: u32) -> usize {
    // SAFETY: the caller guarantees it.
    let name = unsafe { ansi(function) };
    let mut sets = SETS.lock();
    let at = sets.iter().position(|set| set == name);
    at.unwrap_or_else(|| {
        sets.push(name.to_vec());
        sets.len() - 1
    }) + 1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetOIDFunctionAddress(
    set: usize,
    _encoding: u32,
    name: *const u8,
    _flags: u32,
    address: *mut u64,
    handle: *mut u64,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let wanted = unsafe { id(name) };
    let function = SETS.lock().get(set.wrapping_sub(1)).cloned();
    let added = ADDED.lock();
    let found = function.and_then(|function| {
        let mut added = added.iter();
        added.find(|one| one.function == function && one.id == wanted)
    });
    // SAFETY: same as above.
    unsafe {
        *address = found.map_or(0, |found| found.address);
        *handle = 0;
    }
    finish(found.map(|_| ()).ok_or(error::FILE_NOT_FOUND))
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptFreeOIDFunctionAddress(_handle: u64, _flags: u32) -> Bool {
    1
}

/// They cannot be added for all programs: they would not be looked up here.
macro_rules! not_for_everyone {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            finish(Err(error::ACCESS_DENIED))
        }
    )* };
}

not_for_everyone! { CryptRegisterOIDFunction CryptRegisterDefaultOIDFunction CryptRegisterOIDInfo
CryptSIPAddProvider CryptSetOIDFunctionValue }

/// None is registered.
macro_rules! none_registered {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            finish(Err(error::FILE_NOT_FOUND))
        }
    )* };
}

none_registered! { CryptUnregisterOIDFunction CryptUnregisterDefaultOIDFunction
CryptUnregisterOIDInfo CryptGetOIDFunctionValue CryptGetDefaultOIDFunctionAddress
CryptSIPRemoveProvider }

// --- What kind of file it is, for its signature ---

const UNKNOWN_FORM: u32 = 0x800B_0003;

type Guid = [u8; 16];

/// `{C689AAB8-8E78-11D0-8C47-00C04FC295EE}`: programs.
const PROGRAM: Guid = [
    0xB8, 0xAA, 0x89, 0xC6, 0x78, 0x8E, 0xD0, 0x11, 0x8C, 0x47, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE,
];

/// Only programs are recognized.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSIPRetrieveSubjectGuid(
    name: *const u16,
    handle: u64,
    target: *mut Guid,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = match (name.is_null(), handle) {
            (false, _) => file::read(name),
            (true, 0) => return finish(Err(error::INVALID_PARAMETER)),
            (true, handle) => file::read_open(handle),
        };
        match data {
            None => finish(Err(error::FILE_NOT_FOUND)),
            Some(data) if crate::signed::embedded(&data).is_some() => {
                *target = PROGRAM;
                finish(Ok(()))
            }
            Some(_) => finish(Err(UNKNOWN_FORM)),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptSIPRetrieveSubjectGuidForCatalogFile(
    name: *const u16,
    handle: u64,
    target: *mut Guid,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { CryptSIPRetrieveSubjectGuid(name, handle, target) }
}

/// The signing functions are not here.
macro_rules! cannot_sign {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            finish(Err(UNKNOWN_FORM))
        }
    )* };
}

cannot_sign! { CryptSIPLoad CryptSIPGetCaps CryptSIPGetSealedDigest CryptSIPGetSignedDataMsg
CryptSIPPutSignedDataMsg CryptSIPCreateIndirectData CryptSIPVerifyIndirectData
CryptSIPRemoveSignedDataMsg }
