//! `sspi_rs.dll` of windrost: signing in with NTLM, Kerberos and Negotiate, which chooses between the
//! two. The protocols are those of `sspi-rs`; here they are only joined to `secur32.dll`, which
//! loads this DLL the first time a program asks for one of them. It is separate because it brings
//! Rust's standard library and many others, and almost no program needs it.
//!
//! These functions are not those of Windows: only `secur32.dll` calls them.

#![allow(clippy::missing_safety_doc)]
// A copy of the pieces of a message is only made while the message is in use.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

mod buffers;
mod context;
mod identity;
mod network;
mod server;

use buffers::Buffers;
use context::Context;
use identity::Credential;
use sspi::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, Once, PoisonError};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
}

/// What a function returns: the number that Windows gives (`SEC_E_*` and `SEC_I_*`).
type Outcome = Result<u32, sspi::Error>;

/// Which protocol a credential is for. The numbers are those that `secur32.dll` uses.
#[derive(Clone, Copy, PartialEq)]
pub enum Protocol {
    Ntlm,
    Kerberos,
    Negotiate,
}

impl Protocol {
    fn from_number(number: u32) -> Option<Self> {
        [Self::Ntlm, Self::Kerberos, Self::Negotiate]
            .into_iter()
            .find(|&protocol| protocol as u32 == number)
    }
}

fn error(kind: ErrorKind, what: &str) -> sspi::Error {
    sspi::Error::new(kind, what)
}

/// Nothing that goes wrong here may end the program, nor write in its console.
fn guard(work: impl FnOnce() -> Outcome) -> u32 {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| std::panic::set_hook(Box::new(|_| {})));
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => error.error_type as u32,
        Err(_) => ErrorKind::InternalError as u32,
    }
}

/// A copy that the program frees with `FreeContextBuffer`, which is `LocalFree`.
fn allocate(data: &[u8]) -> Result<*mut u8, sspi::Error> {
    // SAFETY: exactly what is copied is allocated.
    unsafe {
        let block = LocalAlloc(0, data.len());
        if block.is_null() {
            return Err(error(ErrorKind::InsufficientMemory, "no memory left"));
        }
        block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        Ok(block)
    }
}

/// A credential for a protocol. `uses` and `identity` are those of `AcquireCredentialsHandle`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_acquire(
    protocol: u32,
    uses: u32,
    identity: *const u8,
    target: *mut *mut Credential,
) -> u32 {
    guard(|| {
        let protocol = Protocol::from_number(protocol)
            .ok_or_else(|| error(ErrorKind::SecurityPackageNotFound, "unknown protocol"))?;
        // SAFETY: the caller guarantees it.
        unsafe {
            let credential = Credential::new(protocol, uses, identity)?;
            *target = Box::into_raw(Box::new(credential));
        }
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_release(credential: *mut Credential) {
    // SAFETY: it is one of `sign_in_acquire`, and it is not used again.
    guard(|| {
        drop(unsafe { Box::from_raw(credential) });
        Ok(0)
    });
}

/// A step of the conversation, of who signs in or, with `is_server`, of who lets in. The first
/// time `context` points to a null, and there the new one is left.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_step(
    credential: *const Credential,
    context: *mut *mut Mutex<Context>,
    target: *const u16,
    is_server: bool,
    wanted: u32,
    input: *mut Buffers,
    output: *mut Buffers,
    given: *mut u32,
) -> u32 {
    guard(|| {
        // SAFETY: the caller guarantees it.
        unsafe {
            let (status, attributes) = match (*context).as_ref() {
                Some(context) => lock(context).step(target, wanted, input, output)?,
                None => {
                    let credential = credential
                        .as_ref()
                        .ok_or_else(|| error(ErrorKind::InvalidHandle, "no credential"))?;
                    let mut made = Context::new(credential, is_server)?;
                    let step = made.step(target, wanted, input, output)?;
                    *context = Box::into_raw(Box::new(Mutex::new(made)));
                    step
                }
            };
            if !given.is_null() {
                *given = attributes;
            }
            Ok(status)
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_forget(context: *mut Mutex<Context>) {
    // SAFETY: it is one of `sign_in_step`, and it is not used again.
    guard(|| {
        drop(unsafe { Box::from_raw(context) });
        Ok(0)
    });
}

fn lock(context: &Mutex<Context>) -> std::sync::MutexGuard<'_, Context> {
    context.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is done with a message once both sides know each other. The numbers are those that
/// `secur32.dll` uses.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_message(
    context: *const Mutex<Context>,
    action: u32,
    quality: u32,
    message: *mut Buffers,
) -> u32 {
    const SEAL: u32 = 0;
    const OPEN: u32 = 1;
    const SIGN: u32 = 2;
    const VERIFY: u32 = 3;
    guard(|| {
        // SAFETY: the caller guarantees it.
        unsafe {
            let mut context = lock(&*context);
            match action {
                SEAL => context.seal(quality, message),
                OPEN => context.open(message),
                SIGN => context.sign(message),
                VERIFY => context.verify(message),
                _ => Err(error(ErrorKind::UnsupportedFunction, "unknown action")),
            }
        }
    })
}

/// The four sizes of `SecPkgContext_Sizes`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_sizes(
    context: *const Mutex<Context>,
    target: *mut [u32; 4],
) -> u32 {
    guard(|| {
        // SAFETY: the caller guarantees it.
        unsafe { target.write_unaligned(lock(&*context).sizes()?) };
        Ok(0)
    })
}

/// Who has signed in, as `DOMAIN\user` or `user@domain`, in a block that is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_name(
    context: *const Mutex<Context>,
    target: *mut *mut u16,
) -> u32 {
    guard(|| {
        // SAFETY: the caller guarantees it.
        unsafe {
            let name = lock(&*context).name()?;
            let units = name.encode_utf16().chain([0]);
            let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
            *target = allocate(&bytes)?.cast();
        }
        Ok(0)
    })
}

/// The key that only both sides know, in a block that is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_key(
    context: *const Mutex<Context>,
    size: *mut u32,
    target: *mut *mut u8,
) -> u32 {
    guard(|| {
        // SAFETY: the caller guarantees it.
        unsafe {
            let key = lock(&*context).key()?;
            *target = allocate(&key)?;
            *size = key.len() as u32;
        }
        Ok(0)
    })
}

/// Which protocol is being used, and whether both sides already know each other.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_protocol(
    context: *const Mutex<Context>,
    is_complete: *mut bool,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let context = lock(&*context);
        *is_complete = context.is_complete;
        context.protocol() as u32
    }
}

/// The credentials of whoever has been let in, which are still of the conversation.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sign_in_token(
    context: *const Mutex<Context>,
    target: *mut u64,
) -> u32 {
    guard(|| {
        // SAFETY: the caller guarantees it.
        unsafe { *target = lock(&*context).token()? };
        Ok(0)
    })
}
