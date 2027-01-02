//! `NTLM`, `Kerberos` and `Negotiate`: signing in with a user and a password. The protocols are in
//! `sspi_rs.dll`, which is only loaded when a program asks for one of them.

use crate::schannel::{Buffers, Handle};
use crate::{LocalFree, allocate, lazy, status, text};
use alloc::vec::Vec;
use core::ptr;

lazy::lazy! { c"sspi_rs.dll":
    fn sign_in_acquire(protocol: u32, uses: u32, identity: *const u8, target: *mut u64) -> u32;
    fn sign_in_release(credential: u64);
    fn sign_in_step(credential: u64, context: *mut u64, target: *const u16, is_server: bool, wanted: u32, input: *mut Buffers, output: *mut Buffers, given: *mut u32) -> u32;
    fn sign_in_forget(context: u64);
    fn sign_in_message(context: u64, action: u32, quality: u32, message: *mut Buffers) -> u32;
    fn sign_in_sizes(context: u64, target: *mut [u32; 4]) -> u32;
    fn sign_in_name(context: u64, target: *mut *mut u16) -> u32;
    fn sign_in_key(context: u64, size: *mut u32, target: *mut *mut u8) -> u32;
    fn sign_in_token(context: u64, target: *mut u64) -> u32;
    fn sign_in_protocol(context: u64, is_complete: *mut bool) -> u32;
}

/// In the order of their numbers in `sspi_rs.dll`.
pub const NAMES: [&str; 3] = ["NTLM", "Kerberos", "Negotiate"];

/// The number of the protocol with that name.
pub fn number(name: &str) -> Option<u32> {
    let is_it = |own: &&str| own.eq_ignore_ascii_case(name);
    NAMES.iter().position(|own| is_it(&own)).map(|at| at as u32)
}

/// Tells these from those of `Schannel`, in `high`.
const CREDENTIAL: u64 = 0x5349_4352;
const CONTEXT: u64 = 0x5349_4354;

unsafe fn inside(handle: *const Handle, kind: u64) -> Option<u64> {
    // SAFETY: the caller guarantees it.
    let handle = unsafe { handle.as_ref()? };
    (handle.high == kind).then_some(handle.low)
}

pub unsafe fn credential(handle: *const Handle) -> Option<u64> {
    // SAFETY: the caller guarantees it.
    unsafe { inside(handle, CREDENTIAL) }
}

pub unsafe fn context(handle: *const Handle) -> Option<u64> {
    // SAFETY: the caller guarantees it.
    unsafe { inside(handle, CONTEXT) }
}

unsafe fn never(expires: *mut u64) {
    if !expires.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *expires = i64::MAX as u64 };
    }
}

pub unsafe fn acquire(
    protocol: u32,
    uses: u32,
    identity: *const u8,
    target: *mut Handle,
    expires: *mut u64,
) -> u32 {
    if target.is_null() {
        return status::INVALID_HANDLE;
    }
    let mut made = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        let result = sign_in_acquire(protocol, uses, identity, &mut made);
        if result == status::OK {
            (*target).low = made;
            (*target).high = CREDENTIAL;
            never(expires);
        }
        result
    }
}

pub unsafe fn free_credential(handle: *mut Handle, credential: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        sign_in_release(credential);
        (*handle).high = 0;
    }
    status::OK
}

pub unsafe fn free_context(handle: *mut Handle, context: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        sign_in_forget(context);
        (*handle).high = 0;
    }
    status::OK
}

/// What a step of the conversation needs, on either side.
pub struct Step {
    pub credential: *const Handle,
    pub old: *mut Handle,
    /// Who is being talked to, which only who signs in says.
    pub target: *const u16,
    pub is_server: bool,
    pub wanted: u32,
    pub input: *mut Buffers,
    pub new: *mut Handle,
    pub output: *mut Buffers,
    pub attributes: *mut u32,
    pub expires: *mut u64,
}

impl Step {
    pub unsafe fn take(self) -> u32 {
        // SAFETY: the caller guarantees it.
        unsafe {
            let old = context(self.old);
            let credential = credential(self.credential);
            if old.is_none() && (credential.is_none() || self.new.is_null()) {
                return status::INVALID_HANDLE;
            }
            let mut context = old.unwrap_or(0);
            let result = sign_in_step(
                credential.unwrap_or(0),
                &mut context,
                self.target,
                self.is_server,
                self.wanted,
                self.input,
                self.output,
                self.attributes,
            );
            if result & 0x8000_0000 == 0 {
                if !self.new.is_null() {
                    self.new.write(Handle {
                        low: context,
                        high: CONTEXT,
                    });
                }
                never(self.expires);
            }
            result
        }
    }
}

/// What can be done with a message, with the number it has in `sspi_rs.dll`.
#[derive(Clone, Copy)]
pub enum Action {
    Seal,
    Open,
    Sign,
    Verify,
}

pub unsafe fn message(context: u64, action: Action, quality: u32, message: *mut Buffers) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { sign_in_message(context, action as u32, quality, message) }
}

/// The credentials of whoever has been let in, which are still of the conversation.
pub unsafe fn token(context: u64) -> Result<u64, u32> {
    let mut token = 0;
    // SAFETY: the caller guarantees it.
    match unsafe { sign_in_token(context, &mut token) } {
        status::OK => Ok(token),
        failed => Err(failed),
    }
}

/// A text for the program, from one that is freed.
unsafe fn given(name: *mut u16, wide: bool) -> *mut u8 {
    if wide {
        return name.cast();
    }
    // SAFETY: it ends with a null, and it comes from `LocalAlloc`.
    unsafe {
        let narrow: Vec<u8> = text(name).bytes().chain([0]).collect();
        LocalFree(name.cast());
        allocate(&narrow)
    }
}

pub unsafe fn query(context: u64, attribute: u32, target: *mut u8, wide: bool) -> u32 {
    const SIZES: u32 = 0;
    const NAME: u32 = 1;
    const LIFESPAN: u32 = 2;
    const SESSION_KEY: u32 = 9;
    const PACKAGE_INFO: u32 = 10;
    const NEGOTIATION_INFO: u32 = 12;
    const ACCESS_TOKEN: u32 = 18;
    if target.is_null() {
        return status::INVALID_TOKEN;
    }
    // SAFETY: the caller guarantees that there is room for what it asks for.
    unsafe {
        match attribute {
            SIZES => return sign_in_sizes(context, target.cast()),
            NAME => {
                let mut name = ptr::null_mut();
                let result = sign_in_name(context, &mut name);
                if result != status::OK {
                    return result;
                }
                target.cast::<*mut u8>().write_unaligned(given(name, wide));
            }
            LIFESPAN => target
                .cast::<[u64; 2]>()
                .write_unaligned([0, i64::MAX as u64]),
            SESSION_KEY => {
                let (mut size, mut key) = (0, ptr::null_mut());
                let result = sign_in_key(context, &mut size, &mut key);
                if result != status::OK {
                    return result;
                }
                target.cast::<u32>().write_unaligned(size);
                target.add(8).cast::<*mut u8>().write_unaligned(key);
            }
            PACKAGE_INFO | NEGOTIATION_INFO => {
                const COMPLETE: u32 = 0;
                const IN_PROGRESS: u32 = 2;
                let mut is_complete = false;
                let protocol = sign_in_protocol(context, &mut is_complete);
                let info = crate::package_info(&[NAMES[protocol as usize]], wide);
                target.cast::<*mut u8>().write_unaligned(info);
                if attribute == NEGOTIATION_INFO {
                    let state = if is_complete { COMPLETE } else { IN_PROGRESS };
                    target.add(8).cast::<u32>().write_unaligned(state);
                }
            }
            ACCESS_TOKEN => match token(context) {
                Ok(token) => target.cast::<u64>().write_unaligned(token),
                Err(failed) => return failed,
            },
            _ => return status::UNSUPPORTED,
        }
    }
    status::OK
}
