//! `wsock32.dll` of windrost: the sockets of the oldest programs. They are the ones of `ws2_32.dll`
//! with other numbers, except for the options, some of which changed value between the two.

#![no_std]
#![allow(clippy::missing_safety_doc)]

comun::runtime!();

mod theirs {
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        pub fn getsockopt(
            socket: u64,
            level: i32,
            name: i32,
            value: *mut u8,
            size: *mut i32,
        ) -> i32;
        pub fn setsockopt(socket: u64, level: i32, name: i32, value: *const u8, size: i32) -> i32;
        pub fn WSARecv(
            socket: u64,
            buffers: *const Buffer,
            count: u32,
            done: *mut u32,
            flags: *mut u32,
            overlapped: u64,
            routine: u64,
        ) -> i32;
    }

    /// `WSABUF`.
    #[repr(C)]
    pub struct Buffer {
        pub size: u32,
        pub data: *mut u8,
    }
}

comun::forwarded! { "ws2_32":
    accept = 1;
    bind = 2;
    closesocket = 3;
    connect = 4;
    getpeername = 5;
    getsockname = 6;
    htonl = 8;
    htons = 9;
    inet_addr = 10;
    inet_ntoa = 11;
    ioctlsocket = 12;
    listen = 13;
    ntohl = 14;
    ntohs = 15;
    recv = 16;
    recvfrom = 17;
    select = 18;
    send = 19;
    sendto = 20;
    shutdown = 22;
    socket = 23;
    gethostbyaddr = 51;
    gethostbyname = 52;
    getprotobyname = 53;
    getprotobynumber = 54;
    getservbyname = 55;
    getservbyport = 56;
    gethostname = 57;
    WSAAsyncSelect = 101;
    WSAAsyncGetHostByAddr = 102;
    WSAAsyncGetHostByName = 103;
    WSAAsyncGetProtoByNumber = 104;
    WSAAsyncGetProtoByName = 105;
    WSAAsyncGetServByPort = 106;
    WSAAsyncGetServByName = 107;
    WSACancelAsyncRequest = 108;
    WSASetBlockingHook = 109;
    WSAUnhookBlockingHook = 110;
    WSAGetLastError = 111;
    WSASetLastError = 112;
    WSACancelBlockingCall = 113;
    WSAIsBlocking = 114;
    WSAStartup = 115;
    WSACleanup = 116;
    __WSAFDIsSet = 151;
    TransmitFile = 1140;
    AcceptEx = 1141;
    GetAcceptExSockaddrs = 1142;
}

comun::numbered! {
    getsockopt: own_getsockopt = 7;
    setsockopt: own_setsockopt = 21;
    WSARecvEx: receive = 1107;
}
comun::numbers_above!("1200");

const SHORT: i32 = 0;

/// The IPv4 options of `winsock.h`, with the number they have in `ws2tcpip.h`.
fn translate(level: i32, name: i32) -> i32 {
    match name {
        _ if level != SHORT => name,
        2 => 9,  // IP_MULTICAST_IF
        3 => 10, // IP_MULTICAST_TTL
        4 => 11, // IP_MULTICAST_LOOP
        5 => 12, // IP_ADD_MEMBERSHIP
        6 => 13, // IP_DROP_MEMBERSHIP
        7 => 4,  // IP_TTL
        8 => 3,  // IP_TOS
        9 => 14, // IP_DONTFRAGMENT
        _ => name,
    }
}

unsafe extern "system" fn own_getsockopt(
    socket: u64,
    level: i32,
    name: i32,
    value: *mut u8,
    size: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { theirs::getsockopt(socket, level, translate(level, name), value, size) }
}

unsafe extern "system" fn own_setsockopt(
    socket: u64,
    level: i32,
    name: i32,
    value: *const u8,
    size: i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { theirs::setsockopt(socket, level, translate(level, name), value, size) }
}

/// `recv`, but it also says in the flags whether the message was longer than what fits.
unsafe extern "system" fn receive(socket: u64, data: *mut u8, size: i32, flags: *mut i32) -> i32 {
    let buffer = theirs::Buffer {
        size: size.max(0) as u32,
        data,
    };
    let mut done = 0;
    // SAFETY: the caller guarantees it.
    let result = unsafe { theirs::WSARecv(socket, &buffer, 1, &mut done, flags.cast(), 0, 0) };
    if result == 0 { done as i32 } else { result }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_wsock32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
