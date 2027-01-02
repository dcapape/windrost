//! `ws2_32.dll` of windrost: Winsock 2 for programs that connect to other computers or wait for others
//! to connect, with notifications of what happens in each connection and operations that stay
//! pending.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod events;
mod names;
mod native;
mod old;
mod overlapped;
mod providers;
mod queries;
mod records;
mod settings;
mod socket;
mod transmit;

use comun::nt::Status;

const SOCKET_ERROR: i32 = -1;
const AF_UNSPEC: i32 = 0;
const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;

/// `WSAGetLastError` codes.
mod error {
    pub const OPERATION_ABORTED: i32 = 995;
    pub const INCOMPLETE: i32 = 996;
    pub const PENDING: i32 = 997;
    pub const ACCESS_DENIED: i32 = 10013;
    pub const FAULT: i32 = 10014;
    pub const INVALID: i32 = 10022;
    pub const WOULD_BLOCK: i32 = 10035;
    pub const NOT_SOCKET: i32 = 10038;
    pub const MESSAGE_SIZE: i32 = 10040;
    pub const NO_SUCH_OPTION: i32 = 10042;
    pub const NO_SUCH_PROTOCOL: i32 = 10043;
    pub const NO_SUCH_KIND: i32 = 10044;
    pub const NOT_SUPPORTED: i32 = 10045;
    pub const NO_SUCH_FAMILY: i32 = 10047;
    pub const ADDRESS_IN_USE: i32 = 10048;
    pub const ADDRESS_NOT_AVAILABLE: i32 = 10049;
    pub const NETWORK_UNREACHABLE: i32 = 10051;
    pub const NET_RESET: i32 = 10052;
    pub const ABORTED: i32 = 10053;
    pub const RESET: i32 = 10054;
    pub const NO_BUFFERS: i32 = 10055;
    pub const IS_CONNECTED: i32 = 10056;
    pub const NOT_CONNECTED: i32 = 10057;
    pub const SHUT_DOWN: i32 = 10058;
    pub const TIMED_OUT: i32 = 10060;
    pub const REFUSED: i32 = 10061;
    pub const HOST_NOT_FOUND: i32 = 11001;
    pub const TRY_AGAIN: i32 = 11002;
    pub const NO_RECOVERY: i32 = 11003;
    pub const NO_DATA: i32 = 11004;
    pub const TYPE_NOT_FOUND: i32 = 10109;
}

type Result<T = ()> = core::result::Result<T, i32>;

comun::runtime!();
comun::numbers_above!(1000);

comun::numbered! {
    accept: socket::accept = 1;
    bind: socket::bind = 2;
    closesocket: socket::closesocket = 3;
    connect: socket::connect = 4;
    getpeername: socket::getpeername = 5;
    getsockname: socket::getsockname = 6;
    getsockopt: settings::getsockopt = 7;
    htonl: htonl = 8;
    htons: htons = 9;
    ioctlsocket: settings::ioctlsocket = 10;
    inet_addr: names::inet_addr = 11;
    inet_ntoa: records::inet_ntoa = 12;
    listen: socket::listen = 13;
    ntohl: ntohl = 14;
    ntohs: ntohs = 15;
    recv: socket::recv = 16;
    recvfrom: socket::recvfrom = 17;
    select: socket::select = 18;
    send: socket::send = 19;
    sendto: socket::sendto = 20;
    setsockopt: settings::setsockopt = 21;
    shutdown: socket::shutdown = 22;
    socket: socket::socket = 23;
    gethostbyaddr: records::gethostbyaddr = 51;
    gethostbyname: records::gethostbyname = 52;
    getprotobyname: records::getprotobyname = 53;
    getprotobynumber: records::getprotobynumber = 54;
    getservbyname: records::getservbyname = 55;
    getservbyport: records::getservbyport = 56;
    gethostname: names::gethostname = 57;
    WSAEnumNetworkEvents: events::WSAEnumNetworkEvents = 64;
    WSAEnumProtocolsA: socket::WSAEnumProtocolsA = 65;
    WSAEnumProtocolsW: socket::WSAEnumProtocolsW = 66;
    WSAEventSelect: events::WSAEventSelect = 67;
    WSAGetOverlappedResult: overlapped::WSAGetOverlappedResult = 68;
    WSARecvFrom: socket::WSARecvFrom = 93;
    WSAResetEvent: events::WSAResetEvent = 95;
    WSASendTo: socket::WSASendTo = 99;
    WSASetEvent: events::WSASetEvent = 100;
    WSAAsyncSelect: events::WSAAsyncSelect = 101;
    WSAAsyncGetHostByAddr: old::WSAAsyncGetHostByAddr = 102;
    WSAAsyncGetHostByName: old::WSAAsyncGetHostByName = 103;
    WSAAsyncGetProtoByNumber: old::WSAAsyncGetProtoByNumber = 104;
    WSAAsyncGetProtoByName: old::WSAAsyncGetProtoByName = 105;
    WSAAsyncGetServByPort: old::WSAAsyncGetServByPort = 106;
    WSAAsyncGetServByName: old::WSAAsyncGetServByName = 107;
    WSACancelAsyncRequest: old::WSACancelAsyncRequest = 108;
    WSASetBlockingHook: old::WSASetBlockingHook = 109;
    WSAUnhookBlockingHook: old::WSAUnhookBlockingHook = 110;
    WSACancelBlockingCall: old::WSACancelBlockingCall = 113;
    WSAIsBlocking: old::WSAIsBlocking = 114;
    WSAGetLastError: WSAGetLastError = 111;
    WSASetLastError: WSASetLastError = 112;
    WSAStartup: WSAStartup = 115;
    WSACleanup: WSACleanup = 116;
    WSAStringToAddressA: records::WSAStringToAddressA = 121;
    WSAStringToAddressW: records::WSAStringToAddressW = 122;
    WSAWaitForMultipleEvents: events::WSAWaitForMultipleEvents = 124;
    __WSAFDIsSet: socket::__WSAFDIsSet = 151;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_ws2_32(_module: u64, reason: u32, _reserved: u64) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    const THREAD_DETACH: u32 = 3;
    match reason {
        PROCESS_ATTACH => records::start(),
        THREAD_DETACH => records::finish_thread(),
        _ => {}
    }
    1
}

/// Winsock code for a kernel error.
fn code(status: Status) -> i32 {
    match status {
        Status::TIMEOUT => error::WOULD_BLOCK,
        Status::IO_TIMEOUT => error::TIMED_OUT,
        Status::INVALID_HANDLE | Status::OBJECT_TYPE_MISMATCH => error::NOT_SOCKET,
        // The firewall does not let it through.
        Status::ACCESS_DENIED => error::ACCESS_DENIED,
        Status::ACCESS_VIOLATION => error::FAULT,
        Status::INVALID_BUFFER_SIZE | Status::BUFFER_OVERFLOW => error::MESSAGE_SIZE,
        Status::INVALID_ADDRESS_COMPONENT => error::ADDRESS_NOT_AVAILABLE,
        Status::CANCELLED => error::OPERATION_ABORTED,
        Status::PENDING => error::PENDING,
        Status::ADDRESS_ALREADY_EXISTS => error::ADDRESS_IN_USE,
        Status::NETWORK_UNREACHABLE => error::NETWORK_UNREACHABLE,
        Status::CONNECTION_ABORTED => error::ABORTED,
        Status::HOPLIMIT_EXCEEDED => error::NET_RESET,
        // From an earlier datagram, which arrived where nobody is listening.
        Status::CONNECTION_RESET | Status::PORT_UNREACHABLE => error::RESET,
        Status::CONNECTION_REFUSED => error::REFUSED,
        Status::CONNECTION_ACTIVE => error::IS_CONNECTED,
        Status::CONNECTION_INVALID => error::NOT_CONNECTED,
        Status::CONNECTION_DISCONNECTED => error::SHUT_DOWN,
        Status::NO_MEMORY => error::NO_BUFFERS,
        _ => error::INVALID,
    }
}

/// Like `Status::ok`, but an expired timeout is also an error.
fn check(status: Status) -> Result {
    match status {
        Status::SUCCESS => Ok(()),
        status => Err(code(status)),
    }
}

/// Result of the functions that return zero or `SOCKET_ERROR`.
fn finish(result: Result) -> i32 {
    count(result.map(|()| 0))
}

/// Result of those that return an amount or `SOCKET_ERROR`.
fn count(result: Result<u32>) -> i32 {
    match result {
        Ok(count) => count as i32,
        Err(error) => {
            WSASetLastError(error);
            SOCKET_ERROR
        }
    }
}

pub extern "system" fn WSAGetLastError() -> i32 {
    // SAFETY: it has no requirements. It is the same value as that of `GetLastError`.
    unsafe { native::RtlGetLastWin32Error() as i32 }
}

pub extern "system" fn WSASetLastError(error: i32) {
    // SAFETY: it has no requirements.
    unsafe { native::RtlSetLastWin32Error(error as u32) };
}

/// 64-bit `WSADATA`.
#[repr(C)]
pub struct StartupData {
    version: u16,
    highest: u16,
    max_sockets: u16,
    max_datagram: u16,
    vendor: *const u8,
    description: [u8; 257],
    status: [u8; 129],
}

pub unsafe extern "system" fn WSAStartup(version: u16, data: *mut StartupData) -> i32 {
    const VERSION_2_2: u16 = 0x0202;
    if data.is_null() {
        return error::FAULT;
    }
    let mut result = StartupData {
        // The low byte is the major number.
        version: if version as u8 >= 2 {
            VERSION_2_2
        } else {
            version
        },
        highest: VERSION_2_2,
        max_sockets: 0,
        max_datagram: 0,
        vendor: core::ptr::null(),
        description: [0; 257],
        status: [0; 129],
    };
    let description = b"WinSock 2.0";
    result.description[..description.len()].copy_from_slice(description);
    let status = b"Running";
    result.status[..status.len()].copy_from_slice(status);
    // SAFETY: the caller guarantees it.
    unsafe { data.write(result) };
    0
}

pub extern "system" fn WSACleanup() -> i32 {
    0
}

pub extern "system" fn htons(value: u16) -> u16 {
    value.to_be()
}

pub extern "system" fn ntohs(value: u16) -> u16 {
    value.to_be()
}

pub extern "system" fn htonl(value: u32) -> u32 {
    value.to_be()
}

pub extern "system" fn ntohl(value: u32) -> u32 {
    value.to_be()
}
