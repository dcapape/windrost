//! Who is calling, for the functions of a server.

use crate::server::{self, Call};
use crate::system::Result;
use crate::uuid::Uuid;
use crate::{error, give};
use rpc::tower::Protocol;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RevertToSelf() -> i32;
}

/// A call through a pipe of this computer is always of somebody known: the system says it.
fn is_known(call: &Call) -> bool {
    call.protocol != Protocol::Tcp
}

fn status(result: Result) -> i32 {
    result.err().unwrap_or(error::OK)
}

/// The function does what the client could do.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcImpersonateClient(handle: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    status(unsafe { server::current(handle) }.and_then(|call| {
        if !is_known(call) {
            return Err(error::CANNOT_SUPPORT);
        }
        match call.stream.impersonate() {
            true => Ok(()),
            false => Err(error::ACCESS_DENIED),
        }
    }))
}

pub fn revert(handle: u64) {
    // SAFETY: the call is still there.
    if unsafe { server::current(handle) }.is_ok_and(|call| is_known(call)) {
        // SAFETY: it has no requirements.
        unsafe { RevertToSelf() };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcRevertToSelfEx(handle: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    status(unsafe { server::current(handle) }.map(|_| {
        // SAFETY: it has no requirements.
        unsafe { RevertToSelf() };
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcRevertToSelf() -> i32 {
    // SAFETY: that of this thread.
    unsafe { RpcRevertToSelfEx(0) }
}

/// The program that calls, in this computer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcBindingInqLocalClientPID(handle: u64, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        status(server::current(handle).and_then(|call| {
            *target = call.process.ok_or(error::CANNOT_SUPPORT)?;
            Ok(())
        }))
    }
}

/// How the client has come.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcBindingInqTransportType(handle: u64, target: *mut u32) -> i32 {
    const CONNECTED: u32 = 1;
    const LOCAL: u32 = 4;
    // SAFETY: the caller guarantees it.
    unsafe {
        status(server::current(handle).map(|call| {
            *target = match call.protocol {
                Protocol::Local => LOCAL,
                _ => CONNECTED,
            };
        }))
    }
}

/// The handle that `RpcBindingServerFromClient` gives is of the client: its address and nothing
/// else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingServerFromClient(handle: u64, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        status(server::current(handle).map(|call| {
            *target = crate::binding::of_client(call);
        }))
    }
}

/// What can be known of a client without asking it anything.
mod who {
    /// `RPC_C_AUTHN_WINNT`
    pub const SERVICE: u32 = 10;
    /// Everything is private: it does not leave the computer.
    pub const PRIVACY: u32 = 6;
}

macro_rules! clients {
    ($letter:ty: $name:ident $more:ident) => {
        /// The name of the client is not given: whoever needs it uses `RpcImpersonateClient`.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $more(
            handle: u64,
            privileges: *mut u64,
            principal: *mut *mut $letter,
            level: *mut u32,
            service: *mut u32,
            authorization: *mut u32,
            _flags: u32,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                status(server::current(handle).and_then(|call| {
                    if !is_known(call) {
                        return Err(error::BINDING_HAS_NO_AUTH);
                    }
                    if !privileges.is_null() {
                        *privileges = 0;
                    }
                    if !principal.is_null() {
                        *principal = give("");
                    }
                    for (target, value) in [
                        (level, who::PRIVACY),
                        (service, who::SERVICE),
                        (authorization, 0),
                    ] {
                        if !target.is_null() {
                            *target = value;
                        }
                    }
                    Ok(())
                }))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            handle: u64,
            privileges: *mut u64,
            principal: *mut *mut $letter,
            level: *mut u32,
            service: *mut u32,
            authorization: *mut u32,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                $more(
                    handle,
                    privileges,
                    principal,
                    level,
                    service,
                    authorization,
                    0,
                )
            }
        }
    };
}

clients!(u16: RpcBindingInqAuthClientW RpcBindingInqAuthClientExW);
clients!(u8: RpcBindingInqAuthClientA RpcBindingInqAuthClientExA);

/// `RPC_CALL_ATTRIBUTES_V1` and the two that followed, which add fields at the end.
#[repr(C)]
struct Attributes {
    version: u32,
    flags: u32,
    server_size: u32,
    server: u64,
    client_size: u32,
    client: u64,
    level: u32,
    service: u32,
    is_null: i32,
    // From here, the second version.
    is_mutual: i32,
    kind: u32,
    protocol: u32,
    is_local: u32,
    process: u64,
    call: u32,
    call_kind: u32,
    number: u32,
    interface: Uuid,
}

unsafe fn attributes(handle: u64, target: *mut Attributes) -> i32 {
    // SAFETY: the caller guarantees it, and only what its version has is written.
    unsafe {
        status(server::current(handle).and_then(|call| {
            let target = &mut *target;
            if !(1..=3).contains(&target.version) {
                return Err(error::INVALID_ARGUMENT);
            }
            let is_known = is_known(call);
            target.level = if is_known { who::PRIVACY } else { 1 };
            target.service = if is_known { who::SERVICE } else { 0 };
            target.is_null = (!is_known).into();
            (target.server_size, target.client_size) = (0, 0);
            if target.version >= 2 {
                target.is_mutual = 0;
                // A usual call, and not one that the server makes to its client.
                (target.kind, target.call_kind) = (0, 1);
                target.protocol = match call.protocol {
                    Protocol::Tcp => 1,
                    Protocol::Pipe => 2,
                    Protocol::Local => 3,
                };
                target.is_local = if is_known { 1 } else { 2 };
                target.process = call.process.unwrap_or(0).into();
                (target.call, target.number) = (0, call.number);
                target.interface = Uuid::from_bytes(&call.interface.id.id);
            }
            Ok(())
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerInqCallAttributesW(handle: u64, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { attributes(handle, target.cast()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerInqCallAttributesA(handle: u64, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { attributes(handle, target.cast()) }
}

/// Opens the program that calls, if whoever asks could do it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcOpenClientProcess(
    handle: u64,
    access: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        status(server::current(handle).and_then(|call| {
            *target = server::open_client(call, access).ok_or(error::ACCESS_DENIED)?;
            Ok(())
        }))
    }
}
