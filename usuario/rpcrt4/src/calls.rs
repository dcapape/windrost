//! Offering a service, and the errors of the calls.

use crate::access::Descriptor;
use crate::server::{self, Interface, Security, Specification};
use crate::system::Result;
use crate::uuid::Uuid;
use crate::{Letter, binding, error, management, read};
use core::ptr::null;
use rpc::tower::Protocol;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const u64);
    fn FormatMessageW(
        flags: u32,
        source: u64,
        code: u32,
        language: u32,
        target: *mut u16,
        room: u32,
        arguments: u64,
    ) -> u32;
}

/// Errors in calls are raised as exceptions, which is how programs expect them.
#[unsafe(no_mangle)]
pub extern "system" fn RpcRaiseException(code: i32) {
    // SAFETY: it has no requirements.
    unsafe { RaiseException(code as u32, 0, 0, core::ptr::null()) };
}

fn status(result: Result) -> i32 {
    result.err().unwrap_or(error::OK)
}

// --- Offering an interface ---

unsafe fn register(
    specification: *const Specification,
    kind: *const Uuid,
    entries: *const u64,
    flags: u32,
    most: u32,
    security: Option<Security>,
    descriptor: *const u8,
) -> i32 {
    // SAFETY: the caller guarantees everything.
    unsafe {
        if specification.is_null() {
            return error::INVALID_ARGUMENT;
        }
        let Some(descriptor) = Descriptor::read(descriptor) else {
            return error::INVALID_ARGUMENT;
        };
        let kind = kind.as_ref().map(Uuid::bytes).unwrap_or_default();
        let new = Interface::new(specification, kind, entries, flags, most, security);
        status(server::register(new.with(descriptor)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerRegisterIf(
    specification: *const Specification,
    kind: *const Uuid,
    entries: *const u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { register(specification, kind, entries, 0, u32::MAX, None, null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerRegisterIfEx(
    specification: *const Specification,
    kind: *const Uuid,
    entries: *const u64,
    flags: u32,
    _most_calls: u32,
    security: Option<Security>,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        register(
            specification,
            kind,
            entries,
            flags,
            u32::MAX,
            security,
            null(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerRegisterIf2(
    specification: *const Specification,
    kind: *const Uuid,
    entries: *const u64,
    flags: u32,
    _most_calls: u32,
    most: u32,
    security: Option<Security>,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { register(specification, kind, entries, flags, most, security, null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerRegisterIf3(
    specification: *const Specification,
    kind: *const Uuid,
    entries: *const u64,
    flags: u32,
    _most_calls: u32,
    most: u32,
    security: Option<Security>,
    descriptor: *const u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        register(
            specification,
            kind,
            entries,
            flags,
            most,
            security,
            descriptor,
        )
    }
}

unsafe fn unregister(specification: *const Specification, kind: *const Uuid, waits: bool) -> i32 {
    // SAFETY: the caller guarantees both, or they are null.
    unsafe {
        let wanted = specification.as_ref().map(|one| &one.id);
        let kind = kind.as_ref().map(Uuid::bytes);
        status(server::unregister(wanted.map(|id| (id, kind)), waits))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerUnregisterIf(
    specification: *const Specification,
    kind: *const Uuid,
    waits: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { unregister(specification, kind, waits != 0) }
}

/// With the contexts of its clients, which here are always closed when they leave.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerUnregisterIfEx(
    specification: *const Specification,
    kind: *const Uuid,
    _closes: i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { unregister(specification, kind, true) }
}

// --- Where it is attended ---

unsafe fn open<T: Letter>(
    protocol: *const T,
    endpoint: Option<&str>,
    descriptor: *const u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(protocol) = Protocol::of(&read(protocol)) else {
            return error::PROTSEQ_NOT_SUPPORTED;
        };
        let Some(descriptor) = Descriptor::read(descriptor) else {
            return error::INVALID_ARGUMENT;
        };
        status(server::open(protocol, endpoint, descriptor))
    }
}

/// In the endpoints that the interface always has.
unsafe fn open_known<T: Letter>(
    protocol: Option<*const T>,
    specification: *const Specification,
    descriptor: *const u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(specification) = specification.as_ref() else {
            return error::INVALID_ARGUMENT;
        };
        let wanted = protocol.map(|text| read(text));
        let mut is_some = false;
        for at in 0..specification.endpoint_count as usize {
            let one = &*specification.endpoints.add(at);
            let name = read(one.protocol);
            if wanted.as_ref().is_some_and(|wanted| *wanted != name) {
                continue;
            }
            let endpoint = read(one.endpoint);
            match open(one.protocol, Some(&endpoint), descriptor) {
                error::OK => is_some = true,
                // Those that there are not here are left out if all of them were asked for.
                error::PROTSEQ_NOT_SUPPORTED if wanted.is_none() => {}
                error => return error,
            }
        }
        match is_some {
            true => error::OK,
            false => error::PROTSEQ_NOT_FOUND,
        }
    }
}

macro_rules! endpoints {
    ($letter:ty: $any:ident $any_more:ident $one:ident $one_more:ident $known:ident
        $known_more:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $any(
            protocol: *const $letter,
            _most: u32,
            descriptor: *const u8,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { open(protocol, None, descriptor) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $any_more(
            protocol: *const $letter,
            _most: u32,
            descriptor: *const u8,
            _policy: u64,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { open(protocol, None, descriptor) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $one(
            protocol: *const $letter,
            _most: u32,
            endpoint: *const $letter,
            descriptor: *const u8,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { open(protocol, Some(&read(endpoint)), descriptor) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $one_more(
            protocol: *const $letter,
            _most: u32,
            endpoint: *const $letter,
            descriptor: *const u8,
            _policy: u64,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { open(protocol, Some(&read(endpoint)), descriptor) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $known(
            protocol: *const $letter,
            _most: u32,
            specification: *const Specification,
            descriptor: *const u8,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { open_known(Some(protocol), specification, descriptor) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $known_more(
            protocol: *const $letter,
            _most: u32,
            specification: *const Specification,
            descriptor: *const u8,
            _policy: u64,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { open_known(Some(protocol), specification, descriptor) }
        }
    };
}

endpoints!(u16: RpcServerUseProtseqW RpcServerUseProtseqExW RpcServerUseProtseqEpW
    RpcServerUseProtseqEpExW RpcServerUseProtseqIfW RpcServerUseProtseqIfExW);
endpoints!(u8: RpcServerUseProtseqA RpcServerUseProtseqExA RpcServerUseProtseqEpA
    RpcServerUseProtseqEpExA RpcServerUseProtseqIfA RpcServerUseProtseqIfExA);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerUseAllProtseqs(_most: u32, descriptor: *const u8) -> i32 {
    let mut result = error::OK;
    for protocol in Protocol::ALL {
        // SAFETY: the caller guarantees it.
        let Some(descriptor) = (unsafe { Descriptor::read(descriptor) }) else {
            return error::INVALID_ARGUMENT;
        };
        if let Err(error) = server::open(protocol, None, descriptor) {
            result = error;
        }
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerUseAllProtseqsIf(
    _most: u32,
    specification: *const Specification,
    descriptor: *const u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { open_known::<u8>(None, specification, descriptor) }
}

// --- Attending ---

#[unsafe(no_mangle)]
pub extern "system" fn RpcServerListen(_least: u32, most: u32, does_not_wait: u32) -> i32 {
    const MAX_CALLS_TOO_SMALL: i32 = 1742;
    match most {
        0 => MAX_CALLS_TOO_SMALL,
        _ => status(server::listen(does_not_wait != 0)),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RpcMgmtWaitServerListen() -> i32 {
    status(server::wait())
}

/// Nobody can stop the server of another program.
#[unsafe(no_mangle)]
pub extern "system" fn RpcMgmtStopServerListening(handle: u64) -> i32 {
    match handle {
        0 => status(server::stop()),
        _ => error::ACCESS_DENIED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcMgmtIsServerListening(handle: u64) -> i32 {
    if handle == 0 {
        return match server::is_listening() {
            true => error::OK,
            false => error::NOT_LISTENING,
        };
    }
    // SAFETY: the caller guarantees it.
    let result = unsafe { binding::association(handle, null()) }.and_then(|(server, _)| {
        server.call(
            &management::INTERFACE,
            None,
            management::IS_LISTENING,
            &[],
            false,
        )
    });
    match result {
        Ok(answer) if answer.get(4..8).is_some_and(|all| all != [0; 4]) => error::OK,
        Ok(_) => error::NOT_LISTENING,
        Err(error) => error,
    }
}

/// Of which kind an object is, which says which functions attend it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcObjectSetType(object: *const Uuid, kind: *const Uuid) -> i32 {
    // SAFETY: the caller guarantees both, or they are null.
    let (object, kind) = unsafe { (object.as_ref(), kind.as_ref()) };
    let Some(object) = object.map(Uuid::bytes) else {
        return error::INVALID_ARGUMENT;
    };
    let mut state = server::STATE.lock();
    let known = state.objects.iter().position(|one| one.0 == object);
    match (kind.map(Uuid::bytes).filter(|kind| *kind != [0; 16]), known) {
        (Some(_), Some(_)) => return error::ALREADY_REGISTERED,
        (Some(kind), None) => state.objects.push((object, kind)),
        (None, Some(at)) => _ = state.objects.swap_remove(at),
        (None, None) => {}
    }
    error::OK
}

macro_rules! answers {
    ($($answer:ident => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            error::$answer
        }
    )*)* };
}

answers! {
    // It is only written down: nobody can prove yet who they are through the network.
    OK => {
        RpcServerRegisterAuthInfoW RpcServerRegisterAuthInfoA RpcMgmtSetServerStackSize
        RpcSsContextLockExclusive RpcSsContextLockShared RpcSmEnableAllocate RpcSmDisableAllocate
    }
    // Nobody has cancelled the call that is being attended.
    OK => { RpcServerTestCancel RpcTestCancel MesHandleFree }
    // Writing any structure (`Mes*`), and the calls that a server makes to its client.
    CANNOT_SUPPORT => {
        RpcCancelThread RpcCancelThreadEx RpcServerSubscribeForNotification
        RpcServerUnsubscribeForNotification MesEncodeIncrementalHandleCreate
        MesDecodeIncrementalHandleCreate MesEncodeFixedBufferHandleCreate
        MesEncodeDynBufferHandleCreate MesDecodeBufferHandleCreate MesIncrementalHandleReset
        MesBufferHandleReset MesInqProcEncodingId
    }
    ACCESS_DENIED => { RpcMgmtSetAuthorizationFn }
}

// --- The memory of the calls ---

#[unsafe(no_mangle)]
pub extern "system" fn RpcSsAllocate(size: usize) -> *mut u8 {
    let block = crate::I_RpcAllocate(size.try_into().unwrap_or(u32::MAX));
    if block.is_null() {
        RpcRaiseException(error::OUT_OF_MEMORY);
    }
    block
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcSmAllocate(size: usize, error: *mut i32) -> *mut u8 {
    let block = crate::I_RpcAllocate(size.try_into().unwrap_or(u32::MAX));
    // SAFETY: the caller guarantees it, or it is null.
    unsafe {
        if let Some(error) = error.as_mut() {
            *error = if block.is_null() {
                error::OUT_OF_MEMORY
            } else {
                error::OK
            };
        }
    }
    block
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcSsFree(block: *mut u8) {
    // SAFETY: the caller guarantees it.
    unsafe { crate::I_RpcFree(block) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcSmFree(block: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { crate::I_RpcFree(block) };
    error::OK
}

/// That memory is always there.
#[unsafe(no_mangle)]
pub extern "system" fn RpcSsEnableAllocate() {}

#[unsafe(no_mangle)]
pub extern "system" fn RpcSsDisableAllocate() {}

/// The calls of a DCOM client go through its own library.
macro_rules! of_objects {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            RpcRaiseException(error::CANNOT_SUPPORT);
            0
        }
    )* };
}

of_objects! { NdrAsyncClientCall2 Ndr64DcomAsyncClientCall NdrDcomAsyncClientCall
NdrServerCallNdr64 NdrStubCall2 NdrStubCall3 }

/// Is it one of the errors of a call? The rest are failures of the program, which are not to be
/// hidden.
#[unsafe(no_mangle)]
pub extern "system" fn I_RpcExceptionFilter(code: u32) -> i32 {
    const HANDLE: i32 = 1;
    const SEARCH: i32 = 0;
    match code {
        // Access violation, alignment, breakpoint, step, instruction, privilege, page and stack.
        0xC000_0005 | 0x8000_0002 | 0x8000_0003 | 0x8000_0004 | 0xC000_001D | 0xC000_0096
        | 0xC000_0006 | 0xC000_00FD => SEARCH,
        _ => HANDLE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RpcExceptionFilter(code: u32) -> i32 {
    I_RpcExceptionFilter(code)
}

/// They already are Windows errors.
#[unsafe(no_mangle)]
pub extern "system" fn I_RpcMapWin32Status(status: i32) -> i32 {
    status
}

/// The size of the text is fixed: `DCE_C_ERROR_STRING_LEN`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DceErrorInqTextW(code: i32, target: *mut u16) -> i32 {
    const FROM_SYSTEM: u32 = 0x1000;
    const AS_IS: u32 = 0x200;
    const ROOM: u32 = 256;
    // SAFETY: the caller guarantees it.
    match unsafe { FormatMessageW(FROM_SYSTEM | AS_IS, 0, code as u32, 0, target, ROOM, 0) } {
        0 => error::INVALID_ARGUMENT,
        _ => error::OK,
    }
}
