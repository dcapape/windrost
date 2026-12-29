//! Network test with `ws2_32.dll` and `iphlpapi.dll`: names, TCP, UDP, errors and network cards.

#![no_std]
#![no_main]

use core::ptr;
use programas::say;

programas::comun::crt!();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCurrentProcessId() -> u32;
}

#[repr(C)]
struct Information {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    length: usize,
    canonical_name: *const u8,
    address: *const Address,
    next: *const Information,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Address {
    family: u16,
    port: [u8; 2],
    address: [u8; 4],
    zero: [u8; 8],
}

#[repr(C)]
struct Set {
    count: u32,
    sockets: [u64; 64],
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u64) -> i32;
    fn WSAGetLastError() -> i32;
    fn getaddrinfo(
        name: *const u8,
        service: *const u8,
        hints: *const Information,
        result: *mut *const Information,
    ) -> i32;
    fn freeaddrinfo(information: *const Information);
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn connect(socket: u64, address: *const Address, length: i32) -> i32;
    fn bind(socket: u64, address: *const Address, length: i32) -> i32;
    fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32;
    fn ioctlsocket(socket: u64, command: i32, argument: *mut u32) -> i32;
    fn select(
        count: i32,
        read: *mut Set,
        write: *mut Set,
        failed: *mut Set,
        time: *const [i32; 2],
    ) -> i32;
    fn shutdown(socket: u64, how: i32) -> i32;
    fn closesocket(socket: u64) -> i32;
    fn WSADuplicateSocketW(socket: u64, process: u32, information: *mut [u32; 157]) -> i32;
    fn WSASocketW(
        family: i32,
        kind: i32,
        protocol: i32,
        information: *const [u32; 157],
        group: u32,
        flags: u32,
    ) -> u64;
}

/// Beginning of `IP_ADAPTER_ADDRESSES_LH`, with what is looked at here.
#[repr(C)]
struct Adapter {
    length: u32,
    index: u32,
    next: *const Adapter,
    name: *const u8,
    unicast: *const Unicast,
    others: [u64; 6],
    physical_address: [u8; 8],
    physical_length: u32,
    flags: u32,
    mtu: u32,
    kind: u32,
    status: u32,
    index_v6: u32,
    zones: [u32; 16],
    prefix: u64,
    speeds: [u64; 2],
    wins: u64,
    gateway: *const Unicast,
    metrics: [u32; 2],
    luid: u64,
}

/// Common beginning of a card's addresses and its gateways.
#[repr(C)]
struct Unicast {
    length: u32,
    flags: u32,
    next: *const Unicast,
    address: *const Address,
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetAdaptersAddresses(
        family: u32,
        flags: u32,
        reserved: u64,
        target: *mut Adapter,
        size: *mut u32,
    ) -> u32;
    fn ConvertInterfaceLuidToIndex(luid: *const u64, index: *mut u32) -> u32;
    fn ConvertLengthToIpv4Mask(length: u32, mask: *mut [u8; 4]) -> u32;
}

const INET: i32 = 2;
const STREAM: i32 = 1;
const DATAGRAM: i32 = 2;
const SIZE: i32 = size_of::<Address>() as i32;
const HOST: &str = "github.com\0";

fn check(name: &str, passed: bool) {
    // SAFETY: it has no requirements.
    let error = unsafe { WSAGetLastError() };
    say!("{name}: {}", if passed { "sí" } else { "NO" });
    if !passed {
        say!("[fallo] red, error {error}");
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(1) }
    }
}

fn address(address: [u8; 4], port: u16) -> Address {
    Address {
        family: INET as u16,
        port: port.to_be_bytes(),
        address,
        zero: [0; 8],
    }
}

/// Requests a page over HTTP and checks the whole response.
unsafe fn exchange(server: &Address) {
    unsafe {
        let stream = socket(INET, STREAM, 0);
        check("conecta", connect(stream, server, SIZE) == 0);
        let request = "HEAD / HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n";
        let sent = send(stream, request.as_ptr(), request.len() as i32, 0);
        check("envía", sent == request.len() as i32);
        check("no enviará más", shutdown(stream, 1) == 0);
        let mut answer = [0; 4096];
        let mut length = 0;
        loop {
            let received = recv(
                stream,
                answer.as_mut_ptr().add(length),
                (4096 - length) as i32,
                0,
            );
            check("recibe", received >= 0);
            length += received as usize;
            if received == 0 || length == 4096 {
                break;
            }
        }
        check("es HTTP", answer[..length].starts_with(b"HTTP/1.1 "));
        check("cierra", closesocket(stream) == 0);
        check("no se cierra dos veces", closesocket(stream) != 0);
    }
}

const NON_BLOCKING: u32 = 0x8004_667E;
const WOULD_BLOCK: i32 = 10035;
const IN_USE: i32 = 10048;

/// Non-blocking connection: `connect` returns immediately and `select` notifies.
unsafe fn without_waiting(server: &Address) {
    unsafe {
        let stream = socket(INET, STREAM, 6);
        let done = ioctlsocket(stream, NON_BLOCKING as i32, &mut 1);
        check("sin espera", done == 0);
        let pending = connect(stream, server, SIZE) != 0 && WSAGetLastError() == WOULD_BLOCK;
        check("conexión en curso", pending);
        let mut writable = Set {
            count: 1,
            sockets: [stream; 64],
        };
        let ready = select(0, ptr::null_mut(), &mut writable, ptr::null_mut(), &[10, 0]);
        check("select avisa", ready == 1 && writable.count == 1);
        let empty = recv(stream, [0; 8].as_mut_ptr(), 8, 0) < 0;
        check("nada que leer", empty && WSAGetLastError() == WOULD_BLOCK);
        closesocket(stream);
    }
}

unsafe fn failures() {
    const REFUSED: i32 = 10061;
    const NOT_FOUND: i32 = 11001;
    unsafe {
        let stream = socket(INET, STREAM, 0);
        let refused = connect(stream, &address([127, 0, 0, 1], 9), SIZE) != 0;
        check(
            "conexión rechazada",
            refused && WSAGetLastError() == REFUSED,
        );
        closesocket(stream);

        let (one, two) = (socket(INET, DATAGRAM, 0), socket(INET, DATAGRAM, 0));
        let own = address([0; 4], 50_123);
        check("elige puerto", bind(one, &own, SIZE) == 0);
        let used = bind(two, &own, SIZE) != 0 && WSAGetLastError() == IN_USE;
        check("puerto ocupado", used);
        closesocket(one);
        check("puerto libre otra vez", bind(two, &own, SIZE) == 0);
        closesocket(two);

        let mut list = ptr::null();
        let name = c"no-existe.invalid".as_ptr().cast();
        let code = getaddrinfo(name, ptr::null(), ptr::null(), &mut list);
        check("nombre inexistente", code == NOT_FOUND);
    }
}

/// Two handles for the same socket, as `try_clone` does in Rust.
unsafe fn duplicates() {
    /// `FROM_PROTOCOL_INFO`: whatever the information says.
    const KNOWN: i32 = -1;
    unsafe {
        let (one, other) = (socket(INET, DATAGRAM, 0), socket(INET, DATAGRAM, 0));
        let own = address([0; 4], 50_124);
        check("puerto del original", bind(one, &own, SIZE) == 0);
        let mut information = [0; 157];
        let done = WSADuplicateSocketW(one, GetCurrentProcessId(), &mut information);
        check("prepara el duplicado", done == 0);
        let two = WSASocketW(KNOWN, KNOWN, KNOWN, &information, 0, 0);
        check("recoge el duplicado", two != u64::MAX && two != one);
        let again = WSASocketW(KNOWN, KNOWN, KNOWN, &information, 0, 0);
        check("solo se recoge una vez", again == u64::MAX);
        let done = ioctlsocket(one, NON_BLOCKING as i32, &mut 1);
        check("original sin espera", done == 0);
        let empty = recv(two, [0; 8].as_mut_ptr(), 8, 0) < 0;
        let shared = empty && WSAGetLastError() == WOULD_BLOCK;
        check("el duplicado tampoco espera", shared);
        closesocket(one);
        let used = bind(other, &own, SIZE) != 0 && WSAGetLastError() == IN_USE;
        check("sigue abierto sin el original", used);
        closesocket(two);
        check("se cierra con el último", bind(other, &own, SIZE) == 0);
        closesocket(other);
    }
}

/// There must be a card with an address and a way out, and the one of the machine itself.
unsafe fn adapters() {
    const INCLUDE_GATEWAYS: u32 = 0x80;
    const BUFFER_OVERFLOW: u32 = 111;
    const LOOPBACK: u32 = 24;
    const UP: u32 = 1;
    static mut SPACE: [u64; 8192] = [0; 8192];
    unsafe {
        let target = (&raw mut SPACE).cast::<Adapter>();
        let mut size = 0;
        let list = |target, size| GetAdaptersAddresses(2, INCLUDE_GATEWAYS, 0, target, size);
        let small = list(ptr::null_mut(), &mut size) == BUFFER_OVERFLOW;
        check("dice cuánto ocupan las tarjetas", small && size > 0);
        size = size_of::<[u64; 8192]>() as u32;
        check("da las tarjetas", list(target, &mut size) == 0);
        let (mut loopback, mut outside) = (false, false);
        let mut next = target.cast_const();
        while let Some(adapter) = next.as_ref() {
            next = adapter.next;
            let mut index = 0;
            let known = ConvertInterfaceLuidToIndex(&adapter.luid, &mut index) == 0;
            check("reconoce la tarjeta", known && index == adapter.index);
            let Some(unicast) = adapter.unicast.as_ref() else {
                continue;
            };
            let address = (*unicast.address).address;
            loopback |= adapter.kind == LOOPBACK && address == [127, 0, 0, 1];
            outside |= adapter.kind != LOOPBACK
                && adapter.status == UP
                && adapter.physical_length == 6
                && !adapter.gateway.is_null()
                && (*(*adapter.gateway).address).address != [0; 4];
        }
        check("está la del propio equipo", loopback);
        check("hay una con salida", outside);
        let mut mask = [0; 4];
        let made = ConvertLengthToIpv4Mask(20, &mut mask) == 0;
        check("máscara de red", made && mask == [255, 255, 240, 0]);
    }
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let mut data = [0; 64];
        check("empieza", WSAStartup(0x0202, data.as_mut_ptr()) == 0);
        let mut list = ptr::null();
        let code = getaddrinfo(HOST.as_ptr(), c"80".as_ptr().cast(), ptr::null(), &mut list);
        check("resuelve el nombre", code == 0 && !list.is_null());
        let server = *(*list).address;
        freeaddrinfo(list);
        exchange(&server);
        without_waiting(&server);
        failures();
        duplicates();
        adapters();
        say!("[ok] red");
        ExitProcess(0)
    }
}
