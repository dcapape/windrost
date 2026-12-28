//! The rest of the old encryption library (`Crypt*`): the provider and the keys. There are no keys
//! and none can be made, and that is the answer.

use crate::text::copy_text;
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;

/// `NTE_BAD_KEY`, `NTE_BAD_ALGID`, `NTE_BAD_TYPE` and `NTE_NO_KEY`.
const BAD_KEY: u32 = 0x8009_0003;
const BAD_ALGORITHM: u32 = 0x8009_0008;
const BAD_KIND: u32 = 0x8009_000A;
const NO_KEY: u32 = 0x8009_000D;
const NO_MORE_ITEMS: u32 = 259;

/// `PROV_RSA_AES`.
const KIND: u32 = 24;
const NAME: &str = "Microsoft Enhanced RSA and AES Cryptographic Provider";

macro_rules! fails {
    ($($name:ident: $error:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail($error)
        }
    )* };
}

fails! {
    // There is never a key: whatever is passed is not one.
    CryptDecrypt: BAD_KEY;
    CryptDestroyKey: BAD_KEY;
    CryptDuplicateKey: BAD_KEY;
    CryptEncrypt: BAD_KEY;
    CryptExportKey: BAD_KEY;
    CryptGetKeyParam: BAD_KEY;
    CryptSetKeyParam: BAD_KEY;
    CryptVerifySignatureA: BAD_KEY;
    CryptVerifySignatureW: BAD_KEY;
    // Ni hacerla.
    CryptDeriveKey: BAD_ALGORITHM;
    CryptGenKey: BAD_ALGORITHM;
    CryptImportKey: BAD_ALGORITHM;
    // Ni hay ninguna guardada.
    CryptGetUserKey: NO_KEY;
    CryptSignHashA: NO_KEY;
    CryptSignHashW: NO_KEY;
    CryptSetProvParam: BAD_KIND;
}

/// Copies some data with the size in `size`, which comes in and goes out. Without room, only the
/// size.
unsafe fn give(data: &[u8], target: *mut u8, size: *mut u32) -> Bool {
    if size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        let room = size.replace(data.len() as u32);
        if target.is_null() {
            return TRUE;
        }
        if (room as usize) < data.len() {
            return fail(error::MORE_DATA);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetProvParam(
    _provider: u64,
    parameter: u32,
    target: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> Bool {
    // The first two are requested one by one, and there are none.
    const ALGORITHMS: u32 = 1;
    const CONTAINERS: u32 = 2;
    const TITLE: u32 = 4;
    const VERSION: u32 = 5;
    const ALGORITHMS_TOO: u32 = 22;
    const PROVIDER_KIND: u32 = 16;
    let name = || [NAME.as_bytes(), &[0]].concat();
    match parameter {
        ALGORITHMS | ALGORITHMS_TOO | CONTAINERS => fail(NO_MORE_ITEMS),
        TITLE => unsafe { give(&name(), target, size) },
        VERSION => unsafe { give(&0x200u32.to_le_bytes(), target, size) },
        PROVIDER_KIND => unsafe { give(&KIND.to_le_bytes(), target, size) },
        _ => fail(BAD_KIND),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEnumProvidersW(
    index: u32,
    reserved: *const u32,
    flags: u32,
    kind: *mut u32,
    name: *mut u16,
    size: *mut u32,
) -> Bool {
    if !reserved.is_null() || flags != 0 || kind.is_null() || size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if index > 0 {
        return fail(NO_MORE_ITEMS);
    }
    let text: Vec<u16> = NAME.encode_utf16().collect();
    let needed = (text.len() as u32 + 1) * 2;
    unsafe {
        *kind = KIND;
        let room = size.replace(needed);
        if name.is_null() {
            return TRUE;
        }
        if room < needed {
            return fail(error::MORE_DATA);
        }
        copy_text(&text, name, needed / 2);
    }
    TRUE
}

/// The provider is always the same: there is no need to count who uses it.
#[unsafe(no_mangle)]
pub extern "system" fn CryptContextAddRef(
    provider: u64,
    _reserved: *const u32,
    _flags: u32,
) -> Bool {
    match provider {
        0 => fail(error::INVALID_PARAMETER),
        _ => TRUE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptGetDefaultProviderW(
    kind: u32,
    _reserved: *const u32,
    _flags: u32,
    name: *mut u16,
    size: *mut u32,
) -> Bool {
    /// `NTE_PROV_TYPE_NOT_DEF`.
    const UNKNOWN_KIND: u32 = 0x8009_0017;
    if kind != KIND {
        return fail(UNKNOWN_KIND);
    }
    let text = NAME.encode_utf16().chain([0]);
    let text: Vec<u8> = text.flat_map(u16::to_le_bytes).collect();
    unsafe { give(&text, name.cast(), size) }
}
