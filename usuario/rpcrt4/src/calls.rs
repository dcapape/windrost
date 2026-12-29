//! Calling a service and offering one.

use crate::error;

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

macro_rules! calls {
    ($($name:ident)*) => { $(
        /// If the program goes on after the exception, there is no result.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            RpcRaiseException(error::SERVER_UNAVAILABLE);
            0
        }
    )* };
}

calls! { NdrClientCall2 NdrClientCall3 Ndr64AsyncClientCall NdrAsyncClientCall
NdrAsyncClientCall2 Ndr64DcomAsyncClientCall NdrDcomAsyncClientCall }

macro_rules! answers {
    ($($answer:ident => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            error::$answer
        }
    )*)* };
}

answers! {
    // Nobody could reach it from outside, neither by network nor from another program.
    PROTSEQ_NOT_SUPPORTED => {
        RpcServerUseProtseqW RpcServerUseProtseqA RpcServerUseProtseqExW RpcServerUseProtseqExA
        RpcServerUseProtseqEpW RpcServerUseProtseqEpA RpcServerUseProtseqEpExW
        RpcServerUseProtseqEpExA RpcServerUseProtseqIfW RpcServerUseProtseqIfA
        RpcServerUseAllProtseqs RpcServerUseAllProtseqsIf
    }
    // It is only written down, and it is already here.
    OK => {
        RpcServerRegisterIf RpcServerRegisterIf2 RpcServerRegisterIf3 RpcServerRegisterIfEx
        RpcServerUnregisterIf RpcServerUnregisterIfEx RpcServerRegisterAuthInfoW
        RpcServerRegisterAuthInfoA RpcMgmtSetServerStackSize
    }
    NO_PROTSEQS_REGISTERED => { RpcServerListen }
    NOT_LISTENING => { RpcMgmtStopServerListening RpcMgmtWaitServerListen RpcMgmtIsServerListening }
    NO_BINDINGS => { RpcEpRegisterW RpcEpRegisterA RpcEpRegisterNoReplaceW RpcEpRegisterNoReplaceA }
    NOT_REGISTERED => { RpcEpUnregister }
    // What can only be asked from inside a call that has come in.
    NO_CALL_ACTIVE => {
        RpcServerInqCallAttributesW RpcServerInqCallAttributesA RpcImpersonateClient
        RpcRevertToSelf RpcRevertToSelfEx RpcBindingInqAuthClientW RpcBindingInqAuthClientA
        RpcBindingInqAuthClientExW RpcBindingInqAuthClientExA I_RpcBindingInqLocalClientPID
        RpcServerTestCancel RpcBindingServerFromClient RpcServerSubscribeForNotification
        RpcServerUnsubscribeForNotification I_RpcBindingInqTransportType
    }
    // Calls that end later, and writing any structure (`Mes*`).
    CANNOT_SUPPORT => {
        RpcAsyncInitializeHandle RpcAsyncGetCallStatus RpcAsyncCompleteCall RpcAsyncAbortCall
        RpcAsyncCancelCall RpcAsyncRegisterInfo RpcCancelThread RpcCancelThreadEx RpcTestCancel
        MesEncodeIncrementalHandleCreate MesDecodeIncrementalHandleCreate
        MesEncodeFixedBufferHandleCreate MesEncodeDynBufferHandleCreate
        MesDecodeBufferHandleCreate MesIncrementalHandleReset MesBufferHandleReset
        MesInqProcEncodingId
    }
    ACCESS_DENIED => { RpcMgmtSetAuthorizationFn }
    OK => { MesHandleFree }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerInqBindings(list: *mut u64) -> i32 {
    if !list.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *list = 0 };
    }
    error::NO_BINDINGS
}

/// What the stubs of an own service call when a call comes in, which never happens.
macro_rules! incoming {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            RpcRaiseException(error::CANNOT_SUPPORT);
            0
        }
    )* };
}

incoming! { NdrServerCall2 NdrServerCallAll NdrServerCallNdr64 NdrAsyncServerCall
Ndr64AsyncServerCall64 Ndr64AsyncServerCallAll NdrStubCall2 NdrStubCall3 }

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
