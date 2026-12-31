//! windrost `crypt32.dll`: certificates, in-memory stores and chain verification. Signatures, dates,
//! usages and names are handled by `webpki`, the same library that `rustls` uses in the `gestor`,
//! and the roots are Mozilla's.
//!
//! It also translates from their format to structures and back, and protects secrets with a key
//! that stays on the machine.
//!
//! It also opens signed content, such as program signatures, and acts as `wintrust.dll`.
//!
//! It also acts as `bcrypt.dll`, which is what programs use for encryption, and as `ncrypt.dll`,
//! which keeps their private keys.
//!
//! Whether a certificate has been revoked is looked up in the list of whoever issued it, if the
//! program asks for it.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod ansi_wide;
mod bcrypt;
mod catalog;
mod certificate;
mod chain;
mod compose;
mod decode;
mod der;
mod dialogs;
mod encode;
mod envelope;
mod fields;
mod file;
mod functions;
mod hash;
mod keys;
mod layout;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod memory;
mod message;
mod more;
mod names;
mod oids;
mod personal;
mod pfx;
mod property;
mod protect;
mod publisher;
mod revoked;
mod sign;
mod signed;
mod store;
mod system;
mod text;
mod trust;

use alloc::sync::Arc;

comun::runtime!();

type Bool = i32;
type Result<T = ()> = core::result::Result<T, u32>;

/// The ones `GetLastError` gives.
mod error {
    pub const INVALID_DATA: u32 = 13;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const MORE_DATA: u32 = 234;
    pub const ACCESS_DENIED: u32 = 0x8007_0005;
    pub const INVALID_ARGUMENT: u32 = 0x8007_0057;
    pub const NOT_FOUND: u32 = 0x8009_2004;
    pub const EXISTS: u32 = 0x8009_2005;
    pub const PENDING_CLOSE: u32 = 0x8009_200F;
    pub const UNEXPECTED_ENCODING: u32 = 0x8009_1005;
    pub const INVALID_MESSAGE_TYPE: u32 = 0x8009_1004;
    pub const INVALID_INDEX: u32 = 0x8009_1008;
    /// It is also used for certificates.
    pub const NO_ATTRIBUTES: u32 = 0x8009_100F;
    pub const NO_MATCH: u32 = 0x8009_2009;
    pub const BAD_TAG: u32 = 0x8009_310B;
    pub const NO_KEY: u32 = 0x8009_200B;
    pub const SELF_SIGNED: u32 = 0x8009_2007;
    pub const BAD_HASH: u32 = 0x8009_1007;
    pub const NO_SIGNER: u32 = 0x8009_200E;
    pub const SIGNER_NOT_FOUND: u32 = 0x8009_100E;
    pub const NO_RECIPIENT: u32 = 0x8009_100B;
    pub const NOT_DECRYPTED: u32 = 0x8009_100A;
    pub const ALREADY_DECRYPTED: u32 = 0x8009_1009;
    /// What is encrypted cannot be opened.
    pub const BAD_ENCRYPTED: u32 = 0x8009_0005;
    pub const BAD_SIGNATURE: u32 = 0x8009_0006;
    pub const BAD_ALGORITHM: u32 = 0x8009_0008;
    pub const KEY_NOT_SUPPORTED: u32 = 0x8009_0029;
    pub const INVALID_NAME: u32 = 0x8009_2023;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn SetLastError(error: u32);
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_crypt32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// The part of `rustls-rustcrypto` that encrypts asks for it, and it is not used here: verifying a
/// signature needs no random numbers.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    _target: *mut u8,
    _size: usize,
) -> core::result::Result<(), getrandom::Error> {
    Err(getrandom::Error::UNSUPPORTED)
}

/// How almost all the functions of this DLL report errors.
fn finish(result: Result) -> Bool {
    if let Err(error) = result {
        // SAFETY: it only changes the thread's error.
        unsafe { SetLastError(error) };
    }
    result.is_ok() as Bool
}

/// `CRYPT_DATA_BLOB` and its many names.
#[repr(C)]
#[derive(Clone, Copy)]
struct Blob {
    size: u32,
    data: *const u8,
}

impl Blob {
    /// Points to data that must last as long as it does.
    fn new(data: &[u8]) -> Self {
        Self {
            size: data.len() as u32,
            data: data.as_ptr(),
        }
    }

    /// The data of one given by the program.
    unsafe fn bytes<'a>(self) -> &'a [u8] {
        match self.data.is_null() {
            true => &[],
            // SAFETY: the caller guarantees it.
            false => unsafe { core::slice::from_raw_parts(self.data, self.size as usize) },
        }
    }
}

/// The objects given to the program are pointers to an `Arc`: duplicating and releasing them is
/// changing the reference count.
unsafe fn duplicate<T>(object: *const T) -> *const T {
    if !object.is_null() {
        // SAFETY: the caller gives an object that came from `Arc::into_raw`.
        unsafe { Arc::increment_strong_count(object) };
    }
    object
}

unsafe fn release<T>(object: *const T) {
    if !object.is_null() {
        // SAFETY: same as above, and the caller gives up its reference.
        unsafe { Arc::decrement_strong_count(object) };
    }
}

/// Text that ends in a null. The ones passed to this DLL are short.
unsafe fn ansi<'a>(text: *const u8) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    unsafe { core::ffi::CStr::from_ptr(text.cast()).to_bytes() }
}
