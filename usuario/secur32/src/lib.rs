//! `secur32.dll` of mi-os: the security protocols of Windows. It has the TLS of `Schannel`, for
//! programs that do not bring their own. Those of domains, such as `Kerberos` and `NTLM`, are not
//! there: whoever asks for one receives the error that it is missing.
//!
//! It also acts as `sspicli.dll`.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod accounts;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod schannel;
mod tls;
mod trust;

use alloc::string::String;
use alloc::vec::Vec;
use core::slice;
use schannel::{Buffers, Handle};

comun::runtime!();

/// The ones these functions give (`SEC_E_*` and `SEC_I_*`).
mod status {
    pub const OK: u32 = 0;
    pub const CONTINUE_NEEDED: u32 = 0x0009_0312;
    pub const CONTEXT_EXPIRED: u32 = 0x0009_0317;
    pub const INSUFFICIENT_MEMORY: u32 = 0x8009_0300;
    pub const INVALID_HANDLE: u32 = 0x8009_0301;
    pub const UNSUPPORTED: u32 = 0x8009_0302;
    pub const TARGET_UNKNOWN: u32 = 0x8009_0303;
    pub const INTERNAL_ERROR: u32 = 0x8009_0304;
    pub const PACKAGE_NOT_FOUND: u32 = 0x8009_0305;
    pub const INVALID_TOKEN: u32 = 0x8009_0308;
    pub const UNKNOWN_CREDENTIALS: u32 = 0x8009_030D;
    pub const NO_CREDENTIALS: u32 = 0x8009_030E;
    pub const INCOMPLETE_MESSAGE: u32 = 0x8009_0318;
    pub const BUFFER_TOO_SMALL: u32 = 0x8009_0321;
    pub const WRONG_PRINCIPAL: u32 = 0x8009_0322;
    pub const UNTRUSTED_ROOT: u32 = 0x8009_0325;
    pub const ILLEGAL_MESSAGE: u32 = 0x8009_0326;
    pub const CERTIFICATE_UNKNOWN: u32 = 0x8009_0327;
    pub const CERTIFICATE_EXPIRED: u32 = 0x8009_0328;
    pub const ENCRYPT_FAILURE: u32 = 0x8009_0329;
    pub const DECRYPT_FAILURE: u32 = 0x8009_0330;
    pub const ALGORITHM_MISMATCH: u32 = 0x8009_0331;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn LocalFree(block: *mut u8) -> *mut u8;
    fn lstrlenW(text: *const u16) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_secur32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// The text without its null. A null pointer counts as an empty one.
unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, lstrlenW(text) as usize) }
}

unsafe fn text(text: *const u16) -> String {
    String::from_utf16_lossy(unsafe { units(text) })
}

unsafe fn narrow(text: *const u8) -> String {
    if text.is_null() {
        return String::new();
    }
    let bytes = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    bytes.to_string_lossy().into_owned()
}

/// Copy for the program, which frees it with `FreeContextBuffer`.
fn allocate(data: &[u8]) -> *mut u8 {
    // SAFETY: exactly what is copied is allocated.
    unsafe {
        let block = LocalAlloc(0, data.len());
        if !block.is_null() {
            block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        block
    }
}

// --- Which protocols there are ---

/// It is the same one with its two names.
const PACKAGES: [&str; 2] = ["Microsoft Unified Security Protocol Provider", "Schannel"];

fn is_known(name: &str) -> bool {
    /// The one that chooses for the program. Without a domain, it can only be this one.
    const DEFAULT: &str = "Default TLS SSP";
    PACKAGES.iter().any(|own| own.eq_ignore_ascii_case(name)) || name.eq_ignore_ascii_case(DEFAULT)
}

/// `SecPkgInfo`, one after another, and then their texts.
fn package_info(names: &[&str], wide: bool) -> *mut u8 {
    const SIZE: usize = 32;
    const COMMENT: &str = "Schannel Security Package";
    /// Connection-oriented, with a stream and with more than one step.
    const CAPABILITIES: u32 = 0x1_07B3;
    const VERSION: u32 = 1;
    /// `UNISP_RPC_ID`.
    const REMOTE_ID: u32 = 14;
    const LARGEST_TOKEN: u32 = 0x6000;
    let start = names.len() * SIZE;
    let mut data = alloc::vec![0u8; start];
    let mut places = Vec::new();
    for (at, name) in names.iter().enumerate() {
        let numbers = [CAPABILITIES, VERSION | REMOTE_ID << 16, LARGEST_TOKEN];
        for (field, number) in numbers.iter().enumerate() {
            let place = at * SIZE + field * 4;
            data[place..place + 4].copy_from_slice(&number.to_le_bytes());
        }
        for (field, text) in [(16, *name), (24, COMMENT)] {
            places.push((at * SIZE + field, data.len()));
            match wide {
                true => data.extend(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)),
                false => {
                    data.extend(text.bytes().chain([0]));
                    // Wide ones need to go at even positions, and this way it works for both.
                    data.resize(data.len().next_multiple_of(2), 0);
                }
            }
        }
    }
    let block = allocate(&data);
    if !block.is_null() {
        for (field, text) in places {
            // SAFETY: both are inside the block.
            unsafe {
                let address = block.add(text) as u64;
                block.add(field).cast::<u64>().write_unaligned(address);
            }
        }
    }
    block
}

unsafe fn enumerate(count: *mut u32, list: *mut *mut u8, wide: bool) -> u32 {
    unsafe {
        *list = package_info(&PACKAGES, wide);
        *count = PACKAGES.len() as u32;
    }
    status::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateSecurityPackagesW(
    count: *mut u32,
    list: *mut *mut u8,
) -> u32 {
    unsafe { enumerate(count, list, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateSecurityPackagesA(
    count: *mut u32,
    list: *mut *mut u8,
) -> u32 {
    unsafe { enumerate(count, list, false) }
}

unsafe fn describe(name: &str, target: *mut *mut u8, wide: bool) -> u32 {
    if !is_known(name) {
        return status::PACKAGE_NOT_FOUND;
    }
    unsafe { *target = package_info(&[name], wide) };
    status::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QuerySecurityPackageInfoW(
    name: *const u16,
    target: *mut *mut u8,
) -> u32 {
    unsafe { describe(&text(name), target, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QuerySecurityPackageInfoA(
    name: *const u8,
    target: *mut *mut u8,
) -> u32 {
    unsafe { describe(&narrow(name), target, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeContextBuffer(block: *mut u8) -> u32 {
    unsafe { LocalFree(block) };
    status::OK
}

// --- Credenciales ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AcquireCredentialsHandleW(
    _who: *const u16,
    package: *const u16,
    uses: u32,
    _logon: *const u8,
    data: *const u8,
    _get_key: u64,
    _argument: u64,
    target: *mut Handle,
    expires: *mut u64,
) -> u32 {
    unsafe {
        match is_known(&text(package)) {
            true => schannel::acquire(uses, data, target, expires),
            false => status::PACKAGE_NOT_FOUND,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AcquireCredentialsHandleA(
    _who: *const u8,
    package: *const u8,
    uses: u32,
    _logon: *const u8,
    data: *const u8,
    _get_key: u64,
    _argument: u64,
    target: *mut Handle,
    expires: *mut u64,
) -> u32 {
    unsafe {
        match is_known(&narrow(package)) {
            true => schannel::acquire(uses, data, target, expires),
            false => status::PACKAGE_NOT_FOUND,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeCredentialsHandle(handle: *mut Handle) -> u32 {
    unsafe { schannel::free_credential(handle) }
}

// --- The conversation ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSecurityContextW(
    credential: *const Handle,
    old: *mut Handle,
    name: *const u16,
    wanted: u32,
    _reserved: u32,
    _representation: u32,
    input: *mut Buffers,
    _reserved_too: u32,
    new: *mut Handle,
    output: *mut Buffers,
    attributes: *mut u32,
    expires: *mut u64,
) -> u32 {
    unsafe {
        let name = schannel::server(&text(name));
        schannel::initialize(
            credential, old, &name, wanted, input, new, output, attributes, expires,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSecurityContextA(
    credential: *const Handle,
    old: *mut Handle,
    name: *const u8,
    wanted: u32,
    _reserved: u32,
    _representation: u32,
    input: *mut Buffers,
    _reserved_too: u32,
    new: *mut Handle,
    output: *mut Buffers,
    attributes: *mut u32,
    expires: *mut u64,
) -> u32 {
    unsafe {
        let name = schannel::server(&narrow(name));
        schannel::initialize(
            credential, old, &name, wanted, input, new, output, attributes, expires,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ApplyControlToken(handle: *const Handle, input: *mut Buffers) -> u32 {
    unsafe { schannel::control(handle, input) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteSecurityContext(handle: *mut Handle) -> u32 {
    unsafe { schannel::free_context(handle) }
}

/// Nothing to finish: only other protocols ask for it.
#[unsafe(no_mangle)]
pub extern "system" fn CompleteAuthToken(_handle: *const Handle, _token: *mut Buffers) -> u32 {
    status::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EncryptMessage(
    handle: *const Handle,
    _quality: u32,
    message: *mut Buffers,
    _number: u32,
) -> u32 {
    unsafe { schannel::encrypt(handle, message) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DecryptMessage(
    handle: *const Handle,
    message: *mut Buffers,
    _number: u32,
    _quality: *mut u32,
) -> u32 {
    unsafe { schannel::decrypt(handle, message) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryContextAttributesW(
    handle: *const Handle,
    attribute: u32,
    target: *mut u8,
) -> u32 {
    unsafe { schannel::query(handle, attribute, target, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryContextAttributesA(
    handle: *const Handle,
    attribute: u32,
    target: *mut u8,
) -> u32 {
    unsafe { schannel::query(handle, attribute, target, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryContextAttributesExW(
    handle: *const Handle,
    attribute: u32,
    target: *mut u8,
    _size: u32,
) -> u32 {
    unsafe { schannel::query(handle, attribute, target, true) }
}

/// What only other protocols have, or the server side.
macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            status::UNSUPPORTED
        }
    )* };
}

unsupported! {
    AddSecurityPackageA AddSecurityPackageW DeleteSecurityPackageA DeleteSecurityPackageW
    SaslAcceptSecurityContext SaslEnumerateProfilesA SaslEnumerateProfilesW SaslGetContextOption
    SaslGetProfilePackageA SaslGetProfilePackageW SaslIdentifyPackageA SaslIdentifyPackageW
    SaslInitializeSecurityContextA SaslInitializeSecurityContextW SaslSetContextOption
    SspiDecryptAuthIdentity SspiEncryptAuthIdentity SspiExcludePackage SspiGetTargetHostName
    SspiPrepareForCredRead SspiValidateAuthIdentity CredMarshalTargetInfo
    CredUnmarshalTargetInfo
    AcceptSecurityContext AddCredentialsA AddCredentialsW ChangeAccountPasswordA
    ChangeAccountPasswordW ExportSecurityContext ImpersonateSecurityContext
    ImportSecurityContextA ImportSecurityContextW MakeSignature QueryCredentialsAttributesA
    QueryCredentialsAttributesExW QueryCredentialsAttributesW QuerySecurityContextToken
    RevertSecurityContext SetContextAttributesA SetContextAttributesW SetCredentialsAttributesA
    SetCredentialsAttributesW VerifySignature
}

// --- The table ---

type Function = *const ();

/// `SecurityFunctionTable`: the version and pointers to the functions of this DLL.
#[repr(C)]
pub struct Functions {
    version: u32,
    list: [Function; 31],
}

// SAFETY: no cambia nunca.
unsafe impl Sync for Functions {}

macro_rules! table {
    ($($name:ident)*) => {
        Functions {
            version: 5,
            list: [$($name as *const ()),*],
        }
    };
}

/// The reserved slots.
extern "system" fn nothing() -> u32 {
    status::UNSUPPORTED
}

static WIDE: Functions = table! {
    EnumerateSecurityPackagesW QueryCredentialsAttributesW AcquireCredentialsHandleW
    FreeCredentialsHandle nothing InitializeSecurityContextW AcceptSecurityContext
    CompleteAuthToken DeleteSecurityContext ApplyControlToken QueryContextAttributesW
    ImpersonateSecurityContext RevertSecurityContext MakeSignature VerifySignature
    FreeContextBuffer QuerySecurityPackageInfoW nothing nothing ExportSecurityContext
    ImportSecurityContextW AddCredentialsW nothing QuerySecurityContextToken EncryptMessage
    DecryptMessage SetContextAttributesW SetCredentialsAttributesW ChangeAccountPasswordW
    QueryContextAttributesExW QueryCredentialsAttributesExW
};

static NARROW: Functions = table! {
    EnumerateSecurityPackagesA QueryCredentialsAttributesA AcquireCredentialsHandleA
    FreeCredentialsHandle nothing InitializeSecurityContextA AcceptSecurityContext
    CompleteAuthToken DeleteSecurityContext ApplyControlToken QueryContextAttributesA
    ImpersonateSecurityContext RevertSecurityContext MakeSignature VerifySignature
    FreeContextBuffer QuerySecurityPackageInfoA nothing nothing ExportSecurityContext
    ImportSecurityContextA AddCredentialsA nothing QuerySecurityContextToken EncryptMessage
    DecryptMessage SetContextAttributesA SetCredentialsAttributesA ChangeAccountPasswordA
    nothing nothing
};

#[unsafe(no_mangle)]
pub extern "system" fn InitSecurityInterfaceW() -> *const Functions {
    &WIDE
}

#[unsafe(no_mangle)]
pub extern "system" fn InitSecurityInterfaceA() -> *const Functions {
    &NARROW
}

// --- Sesiones ---

/// The logon sessions: none, because in mi-os nobody identifies themselves on entering.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaEnumerateLogonSessions(count: *mut u32, list: *mut u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = 0;
        *list = 0;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaGetLogonSessionData(_session: u64, _data: u64) -> u32 {
    const NO_SUCH_LOGON_SESSION: u32 = 0xC000_005F;
    NO_SUCH_LOGON_SESSION
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaFreeReturnBuffer(_buffer: u64) -> u32 {
    0
}

/// None comes out of here encrypted.
#[unsafe(no_mangle)]
pub extern "system" fn SspiIsAuthIdentityEncrypted(_identity: u64) -> u8 {
    0
}
