//! `secur32.dll` of windrost: the security protocols of Windows. It has the TLS of `Schannel`, for
//! programs that do not bring their own. `NTLM`, `Kerberos` and `Negotiate`, with which one signs in
//! with a password, are in `sspi_rs.dll`.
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
mod sign_in;
mod tls;
mod trust;

use alloc::string::String;
use alloc::vec::Vec;
use core::slice;
use schannel::{Buffers, Handle};
use sign_in::Action;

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
    pub const REVOKED: u32 = 0x8009_2010;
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
const TLS_NAMES: [&str; 2] = ["Microsoft Unified Security Protocol Provider", "Schannel"];

/// In the order of Windows.
const PACKAGES: [&str; 5] = [
    sign_in::NAMES[2],
    sign_in::NAMES[1],
    sign_in::NAMES[0],
    TLS_NAMES[0],
    TLS_NAMES[1],
];

/// Who takes care of each protocol.
enum Package {
    Tls,
    SignIn(u32),
}

fn package(name: &str) -> Option<Package> {
    /// The one that chooses for the program. Without a domain, it can only be this one.
    const DEFAULT: &str = "Default TLS SSP";
    let mut names = TLS_NAMES.iter().chain([&DEFAULT]);
    match names.any(|own| own.eq_ignore_ascii_case(name)) {
        true => Some(Package::Tls),
        false => sign_in::number(name).map(Package::SignIn),
    }
}

/// What it can do, its number in remote calls, its largest message and its comment. Of what those
/// of Windows can do, acting as the user who signs in is missing.
fn details(name: &str) -> (u32, u32, u32, &'static str) {
    match sign_in::number(name) {
        Some(0) => (0x0A37, 10, 2888, "NTLM Security Package"),
        // Only for who signs in.
        Some(1) => (0x1_1A57, 16, 48_000, "Microsoft Kerberos V1.0"),
        Some(_) => (0x1A33, 9, 48_256, "Microsoft Package Negotiator"),
        // Connection-oriented, with a stream and with more than one step.
        None => (0x1_07B3, 14, 0x6000, "Schannel Security Package"),
    }
}

/// `SecPkgInfo`, one after another, and then their texts.
fn package_info(names: &[&str], wide: bool) -> *mut u8 {
    const SIZE: usize = 32;
    const VERSION: u32 = 1;
    let start = names.len() * SIZE;
    let mut data = alloc::vec![0u8; start];
    let mut places = Vec::new();
    for (at, name) in names.iter().enumerate() {
        let (capabilities, remote, largest, comment) = details(name);
        let numbers = [capabilities, VERSION | remote << 16, largest];
        for (field, number) in numbers.iter().enumerate() {
            let place = at * SIZE + field * 4;
            data[place..place + 4].copy_from_slice(&number.to_le_bytes());
        }
        for (field, text) in [(16, *name), (24, comment)] {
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
    if package(name).is_none() {
        return status::PACKAGE_NOT_FOUND;
    }
    // As it is written, however it has been asked for.
    let own = PACKAGES.iter().find(|own| own.eq_ignore_ascii_case(name));
    let name = own.unwrap_or(&name);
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

unsafe fn acquire(
    name: &str,
    uses: u32,
    data: *const u8,
    target: *mut Handle,
    expires: *mut u64,
) -> u32 {
    unsafe {
        match package(name) {
            Some(Package::Tls) => schannel::acquire(uses, data, target, expires),
            Some(Package::SignIn(number)) => sign_in::acquire(number, uses, data, target, expires),
            None => status::PACKAGE_NOT_FOUND,
        }
    }
}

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
    unsafe { acquire(&text(package), uses, data, target, expires) }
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
    unsafe { acquire(&narrow(package), uses, data, target, expires) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeCredentialsHandle(handle: *mut Handle) -> u32 {
    unsafe {
        match sign_in::credential(handle) {
            Some(credential) => sign_in::free_credential(handle, credential),
            None => schannel::free_credential(handle),
        }
    }
}

// --- The conversation ---

/// Whether a step belongs to the protocols of `sspi_rs.dll`: the first time only the credential
/// says it, and later some programs do not give it.
unsafe fn is_sign_in(credential: *const Handle, old: *const Handle) -> bool {
    unsafe {
        sign_in::context(old)
            .or(sign_in::credential(credential))
            .is_some()
    }
}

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
        if is_sign_in(credential, old) {
            let step = sign_in::Step {
                credential,
                old,
                target: name,
                is_server: false,
                wanted,
                input,
                new,
                output,
                attributes,
                expires,
            };
            return step.take();
        }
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
        if is_sign_in(credential, old) {
            let wide: Vec<u16> = narrow(name).encode_utf16().chain([0]).collect();
            let step = sign_in::Step {
                credential,
                old,
                target: wide.as_ptr(),
                is_server: false,
                wanted,
                input,
                new,
                output,
                attributes,
                expires,
            };
            return step.take();
        }
        let name = schannel::server(&narrow(name));
        schannel::initialize(
            credential, old, &name, wanted, input, new, output, attributes, expires,
        )
    }
}

/// The side that lets in. That of TLS is missing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AcceptSecurityContext(
    credential: *const Handle,
    old: *mut Handle,
    input: *mut Buffers,
    wanted: u32,
    _representation: u32,
    new: *mut Handle,
    output: *mut Buffers,
    attributes: *mut u32,
    expires: *mut u64,
) -> u32 {
    unsafe {
        if !is_sign_in(credential, old) {
            return status::UNSUPPORTED;
        }
        let step = sign_in::Step {
            credential,
            old,
            target: core::ptr::null(),
            is_server: true,
            wanted,
            input,
            new,
            output,
            attributes,
            expires,
        };
        step.take()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ApplyControlToken(handle: *const Handle, input: *mut Buffers) -> u32 {
    unsafe { schannel::control(handle, input) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteSecurityContext(handle: *mut Handle) -> u32 {
    unsafe {
        match sign_in::context(handle) {
            Some(context) => sign_in::free_context(handle, context),
            None => schannel::free_context(handle),
        }
    }
}

/// Nothing to finish: no step asks for it.
#[unsafe(no_mangle)]
pub extern "system" fn CompleteAuthToken(_handle: *const Handle, _token: *mut Buffers) -> u32 {
    status::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EncryptMessage(
    handle: *const Handle,
    quality: u32,
    message: *mut Buffers,
    _number: u32,
) -> u32 {
    unsafe {
        match sign_in::context(handle) {
            Some(context) => sign_in::message(context, Action::Seal, quality, message),
            None => schannel::encrypt(handle, message),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DecryptMessage(
    handle: *const Handle,
    message: *mut Buffers,
    _number: u32,
    quality: *mut u32,
) -> u32 {
    unsafe {
        let Some(context) = sign_in::context(handle) else {
            return schannel::decrypt(handle, message);
        };
        if !quality.is_null() {
            *quality = 0;
        }
        sign_in::message(context, Action::Open, 0, message)
    }
}

/// Each protocol keeps its own count of the messages: the number of the program is only for those
/// that can arrive out of order.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeSignature(
    handle: *const Handle,
    quality: u32,
    message: *mut Buffers,
    _number: u32,
) -> u32 {
    unsafe {
        match sign_in::context(handle) {
            Some(context) => sign_in::message(context, Action::Sign, quality, message),
            None => status::UNSUPPORTED,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifySignature(
    handle: *const Handle,
    message: *mut Buffers,
    _number: u32,
    quality: *mut u32,
) -> u32 {
    unsafe {
        let Some(context) = sign_in::context(handle) else {
            return status::UNSUPPORTED;
        };
        if !quality.is_null() {
            *quality = 0;
        }
        sign_in::message(context, Action::Verify, 0, message)
    }
}

unsafe fn query(handle: *const Handle, attribute: u32, target: *mut u8, wide: bool) -> u32 {
    unsafe {
        match sign_in::context(handle) {
            Some(context) => sign_in::query(context, attribute, target, wide),
            None => schannel::query(handle, attribute, target, wide),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryContextAttributesW(
    handle: *const Handle,
    attribute: u32,
    target: *mut u8,
) -> u32 {
    unsafe { query(handle, attribute, target, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryContextAttributesA(
    handle: *const Handle,
    attribute: u32,
    target: *mut u8,
) -> u32 {
    unsafe { query(handle, attribute, target, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryContextAttributesExW(
    handle: *const Handle,
    attribute: u32,
    target: *mut u8,
    _size: u32,
) -> u32 {
    unsafe { query(handle, attribute, target, true) }
}

/// What is missing.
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
    AddCredentialsA AddCredentialsW ChangeAccountPasswordA
    ChangeAccountPasswordW ExportSecurityContext ImpersonateSecurityContext
    ImportSecurityContextA ImportSecurityContextW QueryCredentialsAttributesA
    QueryCredentialsAttributesExW QueryCredentialsAttributesW QuerySecurityContextToken
    RevertSecurityContext SetContextAttributesA SetContextAttributesW SetCredentialsAttributesA
    SetCredentialsAttributesW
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

/// The logon sessions: none, because in windrost nobody identifies themselves on entering.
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
