//! `ws2_32`: waiting for sockets with events or messages, several parts at once, and converting
//! addresses and names to text and back.

use crate::{read, wide};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::windows::io::AsRawSocket;
use std::ptr::null_mut;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Address {
    family: u16,
    port: u16,
    address: [u8; 4],
    zero: [u8; 8],
}

#[repr(C)]
struct Buffer {
    size: u32,
    data: *mut u8,
}

#[repr(C)]
#[derive(Default)]
struct Events {
    happened: u32,
    errors: [i32; 10],
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn connect(socket: u64, address: *const Address, size: i32) -> i32;
    fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32;
    fn closesocket(socket: u64) -> i32;
    fn shutdown(socket: u64, how: i32) -> i32;
    fn WSAGetLastError() -> i32;
    fn WSACreateEvent() -> u64;
    fn WSACloseEvent(event: u64) -> i32;
    fn WSAEventSelect(socket: u64, event: u64, wanted: u32) -> i32;
    fn WSAEnumNetworkEvents(socket: u64, event: u64, target: *mut Events) -> i32;
    fn WSAWaitForMultipleEvents(
        count: u32,
        events: *const u64,
        all: i32,
        ms: u32,
        alertable: i32,
    ) -> u32;
    fn WSAAsyncSelect(socket: u64, window: u64, message: u32, wanted: u32) -> i32;
    fn WSAConnect(
        socket: u64,
        address: *const Address,
        size: i32,
        given: u64,
        received: u64,
        quality: u64,
        group: u64,
    ) -> i32;
    fn WSASend(
        socket: u64,
        buffers: *const Buffer,
        count: u32,
        done: *mut u32,
        flags: u32,
        overlapped: u64,
        routine: u64,
    ) -> i32;
    fn WSASendTo(
        socket: u64,
        buffers: *const Buffer,
        count: u32,
        done: *mut u32,
        flags: u32,
        address: *const Address,
        size: i32,
        overlapped: u64,
        routine: u64,
    ) -> i32;
    fn WSARecvFrom(
        socket: u64,
        buffers: *const Buffer,
        count: u32,
        done: *mut u32,
        flags: *mut u32,
        address: *mut Address,
        size: *mut i32,
        overlapped: u64,
        routine: u64,
    ) -> i32;
    fn inet_ntoa(address: u32) -> *const i8;
    fn gethostbyname(name: *const u8) -> *const Host;
    fn getservbyname(name: *const u8, protocol: *const u8) -> *const Service;
    fn getservbyport(port: i32, protocol: *const u8) -> *const Service;
    fn getprotobyname(name: *const u8) -> *const Protocol;
    fn getprotobynumber(number: i32) -> *const Protocol;
    fn getnameinfo(
        address: *const Address,
        size: i32,
        host: *mut u8,
        host_size: u32,
        service: *mut u8,
        service_size: u32,
        flags: i32,
    ) -> i32;
    fn WSAAddressToStringW(
        address: *const u8,
        size: u32,
        protocol: u64,
        text: *mut u16,
        length: *mut u32,
    ) -> i32;
    fn WSAStringToAddressW(
        text: *const u16,
        family: i32,
        protocol: u64,
        address: *mut u8,
        size: *mut i32,
    ) -> i32;
    fn WSAHtonl(socket: u64, value: u32, target: *mut u32) -> i32;
    fn WSANtohs(socket: u64, value: u16, target: *mut u16) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        module: u64,
        parameter: u64,
    ) -> u64;
    fn DestroyWindow(window: u64) -> i32;
    fn PeekMessageW(message: *mut Message, window: u64, first: u32, last: u32, how: u32) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct Message {
    window: u64,
    message: u32,
    first: u64,
    second: u64,
    time: u32,
    point: [i32; 2],
}

#[repr(C)]
struct Host {
    name: *const i8,
    aliases: u64,
    family: i16,
    length: i16,
    addresses: *const *const [u8; 4],
}

/// On 64-bit Windows, the protocol goes before the port.
#[repr(C)]
struct Service {
    name: *const i8,
    aliases: *const *const i8,
    protocol: *const i8,
    port: u16,
}

#[repr(C)]
struct Protocol {
    name: *const i8,
    aliases: *const *const i8,
    number: i16,
}

const READ: u32 = 1;
const WRITE: u32 = 2;
const CONNECT: u32 = 0x10;
const CLOSE: u32 = 0x20;

fn address(place: SocketAddrV4) -> Address {
    Address {
        family: 2,
        port: place.port().to_be(),
        address: place.ip().octets(),
        zero: [0; 8],
    }
}

fn error() -> i32 {
    unsafe { WSAGetLastError() }
}

unsafe fn text(text: *const i8) -> String {
    match text.is_null() {
        true => "(nulo)".into(),
        false => unsafe { CStr::from_ptr(text) }.to_string_lossy().into(),
    }
}

/// Waits until that happens. Returns its error.
unsafe fn wait_for(socket: u64, event: u64, wanted: u32) -> Option<i32> {
    loop {
        let mut found = Events::default();
        unsafe {
            if WSAWaitForMultipleEvents(1, &event, 0, 10_000, 0) != 0 {
                return None;
            }
            WSAEnumNetworkEvents(socket, event, &mut found);
        }
        if found.happened & wanted != 0 {
            return Some(found.errors[wanted.trailing_zeros() as usize]);
        }
    }
}

/// Everything there is, without waiting.
unsafe fn receive(socket: u64) -> String {
    let mut data = [0; 64];
    match unsafe { recv(socket, data.as_mut_ptr(), 64, 0) } {
        -1 => format!("error {}", error()),
        count => String::from_utf8_lossy(&data[..count as usize]).into(),
    }
}

unsafe fn with_events(server: SocketAddrV4) {
    let server = address(server);
    unsafe {
        let event = WSACreateEvent();
        println!("nada: {:#x}", WSAWaitForMultipleEvents(1, &event, 0, 10, 0));
        let one = socket(2, 1, 6);
        let status = WSAEventSelect(one, event, READ | WRITE | CONNECT | CLOSE);
        println!("vigilado: {status}");
        let status = connect(one, &server, 16);
        println!("conecta: {status} {}", error());
        println!("conectado: {:?}", wait_for(one, event, CONNECT));
        println!("pide: {}", send(one, b"e".as_ptr(), 1, 0));
        println!("llega: {:?}", wait_for(one, event, READ));
        println!("dice: {}", receive(one));
        println!("no hay más: {}", receive(one));
        println!(
            "tranquilo: {:#x}",
            WSAWaitForMultipleEvents(1, &event, 0, 50, 0)
        );
        shutdown(one, 1);
        println!("cierra: {:?}", wait_for(one, event, CLOSE));
        println!("fin: {:?}", receive(one));
        closesocket(one);

        // The server says goodbye after 200 ms.
        let two = socket(2, 1, 6);
        println!("WSAConnect: {}", WSAConnect(two, &server, 16, 0, 0, 0, 0));
        send(two, b"a".as_ptr(), 1, 0);
        WSAEventSelect(two, event, CLOSE);
        println!("se despide: {:?}", wait_for(two, event, CLOSE));
        println!("sin vigilar: {}", WSAEventSelect(two, 0, 0));
        closesocket(two);
        println!(
            "no es un socket: {} {}",
            WSAEventSelect(12, event, READ),
            error()
        );
        println!("suelto: {}", WSACloseEvent(event));
    }
}

unsafe fn with_messages(server: SocketAddrV4) {
    const MESSAGE: u32 = 0x8001;
    const MESSAGE_ONLY: u64 = -3_i64 as u64;
    unsafe {
        let class = wide("STATIC");
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            MESSAGE_ONLY,
            0,
            0,
            0,
        );
        println!("ventana: {}", window != 0);
        let one = socket(2, 1, 6);
        let status = WSAAsyncSelect(one, window, MESSAGE, READ | CONNECT | CLOSE);
        println!("vigilado: {status}");
        connect(one, &address(server), 16);
        let mut seen = Vec::new();
        let start = std::time::Instant::now();
        while seen.len() < 3 && start.elapsed().as_secs() < 10 {
            let mut message = Message::default();
            if PeekMessageW(&mut message, window, MESSAGE, MESSAGE, 1) == 0 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            }
            let (what, error) = (message.second as u16 as u32, message.second >> 16);
            seen.push((message.first == one, what, error));
            match what {
                CONNECT => drop(send(one, b"e".as_ptr(), 1, 0)),
                READ => {
                    println!("dice: {}", receive(one));
                    shutdown(one, 1);
                }
                _ => {}
            }
        }
        println!("mensajes: {seen:?}");
        closesocket(one);
        DestroyWindow(window);
    }
}

unsafe fn in_parts(server: SocketAddrV4) {
    let parts = |parts: &[&mut [u8]]| -> Vec<Buffer> {
        let part = |part: &&mut [u8]| Buffer {
            size: part.len() as u32,
            data: part.as_ptr().cast_mut(),
        };
        parts.iter().map(part).collect()
    };
    unsafe {
        // A single datagram, which comes back in two pieces.
        let datagrams = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let handle = datagrams.as_raw_socket();
        let (mut a, mut b, mut count, mut flags) = (*b"uno", *b"dos", 0, 0);
        let given = parts(&[&mut a, &mut b]);
        let to = address(server);
        let status = WSASendTo(handle, given.as_ptr(), 2, &mut count, 0, &to, 16, 0, 0);
        println!("datagrama: {status} {count}");
        let (mut a, mut b, mut from, mut size) = ([0; 4], [0; 9], Address::default(), 16);
        let room = parts(&[&mut a, &mut b]);
        let status = WSARecvFrom(
            handle,
            room.as_ptr(),
            2,
            &mut count,
            &mut flags,
            &mut from,
            &mut size,
            0,
            0,
        );
        println!(
            "vuelve: {status} {count} {:?} {:?} {}",
            String::from_utf8_lossy(&a),
            String::from_utf8_lossy(&b[..2]),
            from.port == to.port
        );

        // The command and something else, which the server does not look at.
        let caller = socket(2, 1, 6);
        println!("llama: {}", WSAConnect(caller, &to, 16, 0, 0, 0, 0));
        let (mut a, mut b) = (*b"e", *b"partes");
        let given = parts(&[&mut a, &mut b]);
        let status = WSASend(caller, given.as_ptr(), 2, &mut count, 0, 0, 0);
        println!("manda: {status} {count}");
        shutdown(caller, 1);
        let mut all = String::new();
        loop {
            match receive(caller) {
                part if part.is_empty() => break,
                part => all += &part,
            }
        }
        println!("recibe: {all:?}");
        closesocket(caller);
    }
}

unsafe fn names() {
    unsafe {
        println!("{}", text(inet_ntoa(u32::from_ne_bytes([10, 0, 200, 7]))));
        for name in [c"127.0.0.1", c"localhost"] {
            let host = gethostbyname(name.as_ptr().cast());
            match host.as_ref() {
                Some(host) => println!(
                    "{name:?}: {} {:?} {}",
                    host.family, **host.addresses, host.length
                ),
                None => println!("{name:?}: {}", error()),
            }
        }
        for (name, protocol) in [(c"http", c"tcp"), (c"domain", c"udp"), (c"nada", c"tcp")] {
            let service = getservbyname(name.as_ptr().cast(), protocol.as_ptr().cast());
            match service.as_ref() {
                Some(s) => println!(
                    "{}: {} {}",
                    text(s.name),
                    u16::from_be(s.port),
                    text(s.protocol)
                ),
                None => println!("{name:?}: {}", error()),
            }
        }
        let service = getservbyport(443_u16.to_be() as i32, c"tcp".as_ptr().cast()).as_ref();
        println!("443: {:?}", service.map(|s| text(s.name)));
        // Each reply overwrites the previous one.
        for number in [-1, 17, 250] {
            let protocol = match number {
                -1 => getprotobyname(c"tcp".as_ptr().cast()),
                number => getprotobynumber(number),
            };
            match protocol.as_ref() {
                Some(p) => println!("{}: {} {}", text(p.name), p.number, text(*p.aliases)),
                None => println!("sin protocolo: {}", error()),
            }
        }
        const NUMERIC: i32 = 2 | 8;
        let place = address(SocketAddrV4::new(Ipv4Addr::new(1, 2, 3, 4), 80));
        let (mut host, mut service) = ([0u8; 40], [0u8; 40]);
        for size in [40, 4] {
            let status = getnameinfo(
                &place,
                16,
                host.as_mut_ptr(),
                size,
                service.as_mut_ptr(),
                40,
                NUMERIC,
            );
            let (host, service) = (host.as_ptr().cast(), service.as_ptr().cast());
            match status {
                0 => println!("números: {} {}", text(host), text(service)),
                _ => println!("no cabe: {status}"),
            }
        }
    }
}

unsafe fn addresses() {
    let texts: BTreeMap<i32, &[&str]> = BTreeMap::from([
        (
            2,
            &[
                "1.2.3.4",
                "1.2.3.4:80",
                "1.2.3",
                "1.2.3.4:",
                "hola",
                "1.2.3.4:70000",
            ][..],
        ),
        (
            23,
            &["::1", "[fe80::1%5]:443", "1:2::3:4", "[::1]", "::1:2:3:g"][..],
        ),
    ]);
    for (family, texts) in texts {
        for source in texts {
            let (mut place, mut size) = ([0_u8; 28], 28);
            unsafe {
                let given = wide(source);
                let status =
                    WSAStringToAddressW(given.as_ptr(), family, 0, place.as_mut_ptr(), &mut size);
                if status != 0 {
                    println!("{source}: {}", error());
                    continue;
                }
                let (mut back, mut length) = ([0; 80], 80);
                let status = WSAAddressToStringW(
                    place.as_ptr(),
                    size as u32,
                    0,
                    back.as_mut_ptr(),
                    &mut length,
                );
                println!("{source}: {size} {status} {} {length}", read(back.as_ptr()));
                length = 3;
                let status = WSAAddressToStringW(
                    place.as_ptr(),
                    size as u32,
                    0,
                    back.as_mut_ptr(),
                    &mut length,
                );
                println!("  corto: {status} {} {length}", error());
            }
        }
    }
    unsafe {
        let one = socket(2, 1, 6);
        let (mut long, mut short) = (0, 0);
        let first = WSAHtonl(one, 0x0102_0304, &mut long);
        let second = WSANtohs(one, 0x0102, &mut short);
        println!("al revés: {first} {long:#x} {second} {short:#x}");
        println!("sin sitio: {} {}", WSAHtonl(one, 1, null_mut()), error());
        closesocket(one);
    }
}

pub fn run(server: SocketAddrV4) {
    // When one is created, the Rust library starts up the sockets.
    let _started = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    unsafe {
        with_events(server);
        with_messages(server);
        in_parts(server);
        names();
        addresses();
    }
}
