//! IPv6 within the machine itself: connections, datagrams, one that also works for IPv4, names,
//! echoes and the tables of `iphlpapi`.

use std::io::{Read, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, TcpListener, TcpStream, UdpSocket,
};
use std::os::windows::io::AsRawSocket;
use std::ptr::null_mut;
use std::time::Duration;

/// `sockaddr_in` o `sockaddr_in6`.
#[repr(C, align(8))]
#[derive(Clone, Copy, Default, PartialEq)]
struct Address {
    bytes: [u8; 28],
}

#[repr(C)]
struct Information {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    length: usize,
    canonical_name: u64,
    address: *const Address,
    next: *const Information,
}

#[repr(C)]
struct Buffer {
    size: u32,
    data: *mut u8,
}

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    status: u64,
    count: u64,
    offset: u64,
    event: u64,
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn bind(socket: u64, address: *const Address, size: i32) -> i32;
    fn listen(socket: u64, most: i32) -> i32;
    fn accept(socket: u64, address: *mut Address, size: *mut i32) -> u64;
    fn connect(socket: u64, address: *const Address, size: i32) -> i32;
    fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn sendto(
        socket: u64,
        data: *const u8,
        size: i32,
        flags: i32,
        address: *const Address,
        length: i32,
    ) -> i32;
    fn closesocket(socket: u64) -> i32;
    fn getsockname(socket: u64, address: *mut Address, size: *mut i32) -> i32;
    fn getpeername(socket: u64, address: *mut Address, size: *mut i32) -> i32;
    fn getsockopt(socket: u64, level: i32, name: i32, value: *mut u32, size: *mut i32) -> i32;
    fn setsockopt(socket: u64, level: i32, name: i32, value: *const u32, size: i32) -> i32;
    fn getaddrinfo(
        name: *const u8,
        service: *const u8,
        hints: *const Information,
        result: *mut *const Information,
    ) -> i32;
    fn freeaddrinfo(information: *const Information);
    fn getnameinfo(
        address: *const Address,
        size: i32,
        host: *mut u8,
        host_size: u32,
        service: *mut u8,
        service_size: u32,
        flags: i32,
    ) -> i32;
    fn inet_pton(family: i32, text: *const u8, target: *mut u8) -> i32;
    fn inet_ntop(family: i32, address: *const u8, target: *mut u8, size: usize) -> *const i8;
    fn WSACreateEvent() -> u64;
    fn WSACloseEvent(event: u64) -> i32;
    fn WSAGetLastError() -> i32;
    fn WSAGetOverlappedResult(
        socket: u64,
        overlapped: *const Overlapped,
        count: *mut u32,
        wait: i32,
        flags: *mut u32,
    ) -> i32;
    fn WSAIoctl(
        socket: u64,
        code: u32,
        input: *const [u32; 4],
        input_size: u32,
        output: *mut u64,
        output_size: u32,
        written: *mut u32,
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
        overlapped: *mut Overlapped,
        routine: u64,
    ) -> i32;
}

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn FreeMibTable(table: *const u8);
    fn GetAdaptersAddresses(
        family: u32,
        flags: u32,
        reserved: u64,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn GetBestInterfaceEx(to: *const Address, index: *mut u32) -> u32;
    fn GetBestRoute2(
        id: u64,
        index: u32,
        from: u64,
        to: *const Address,
        options: u32,
        route: *mut [u64; 13],
        source: *mut Address,
    ) -> u32;
    fn GetExtendedTcpTable(
        target: *mut u8,
        size: *mut u32,
        sorted: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        target: *mut u8,
        size: *mut u32,
        sorted: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetTcp6Table(target: *mut u8, size: *mut u32, sorted: i32) -> u32;
    fn GetUnicastIpAddressTable(family: u16, target: *mut *const u8) -> u32;
    fn Icmp6CreateFile() -> u64;
    fn Icmp6ParseReplies(reply: *const u8, size: u32) -> u32;
    fn Icmp6SendEcho2(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        from: *const Address,
        to: *const Address,
        data: *const u8,
        size: u16,
        options: u64,
        reply: *mut u8,
        room: u32,
        timeout: u32,
    ) -> u32;
    fn IcmpCloseHandle(file: u64) -> i32;
}

const LONG: i32 = 23;
const LONG_LEVEL: i32 = 41;
const ONLY_LONG: i32 = 27;

impl Address {
    fn new(from: SocketAddr) -> Self {
        let mut bytes = [0; 28];
        bytes[2..4].copy_from_slice(&from.port().to_be_bytes());
        match from {
            SocketAddr::V4(from) => {
                bytes[0] = 2;
                bytes[4..8].copy_from_slice(&from.ip().octets());
            }
            SocketAddr::V6(from) => {
                bytes[0] = LONG as u8;
                bytes[8..24].copy_from_slice(&from.ip().octets());
                bytes[24..].copy_from_slice(&from.scope_id().to_le_bytes());
            }
        }
        Self { bytes }
    }

    fn read(&self) -> SocketAddr {
        let b = &self.bytes;
        let port = u16::from_be_bytes([b[2], b[3]]);
        match b[0] as i32 {
            LONG => {
                let ip: [u8; 16] = b[8..24].try_into().unwrap();
                let scope = u32::from_le_bytes(b[24..].try_into().unwrap());
                SocketAddrV6::new(ip.into(), port, 0, scope).into()
            }
            _ => SocketAddr::new(Ipv4Addr::new(b[4], b[5], b[6], b[7]).into(), port),
        }
    }

    fn size(&self) -> i32 {
        if self.bytes[0] as i32 == LONG { 28 } else { 16 }
    }
}

fn here(port: u16) -> Address {
    Address::new(SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port))
}

fn error() -> i32 {
    unsafe { WSAGetLastError() }
}

/// Whether it went well, or why not.
fn outcome(status: i32) -> String {
    match status {
        0 => "bien".into(),
        _ => format!("error {}", error()),
    }
}

/// What one of the two says about an endpoint, without the port, which changes every time.
fn place(
    function: unsafe extern "system" fn(u64, *mut Address, *mut i32) -> i32,
    socket: u64,
) -> (String, i32, u16) {
    let (mut address, mut size) = (Address::default(), 28);
    match unsafe { function(socket, &mut address, &mut size) } {
        0 => (address.read().ip().to_string(), size, address.read().port()),
        _ => (outcome(-1), 0, 0),
    }
}

fn connections() {
    let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    let there = listener.local_addr().unwrap();
    println!("atiende en {} {}", there.ip(), there.port() != 0);
    let mut caller = TcpStream::connect(there).unwrap();
    let (mut answerer, peer) = listener.accept().unwrap();
    println!(
        "llama {} {}",
        peer.ip(),
        peer == caller.local_addr().unwrap()
    );
    let data: Vec<u8> = (0..300_000_u32).map(|at| (at / 7) as u8).collect();
    let copy = data.clone();
    let sender = std::thread::spawn(move || {
        caller.write_all(&copy).unwrap();
        caller.shutdown(std::net::Shutdown::Write).unwrap();
        let mut answer = String::new();
        caller.read_to_string(&mut answer).unwrap();
        answer
    });
    let mut received = Vec::new();
    answerer.read_to_end(&mut received).unwrap();
    answerer.write_all(b"recibido").unwrap();
    drop(answerer);
    println!("{} {}", received == data, sender.join().unwrap());

    let one = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    let two = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    one.send_to(b"hola", two.local_addr().unwrap()).unwrap();
    let mut data = [0; 100];
    let (count, from) = two.recv_from(&mut data).unwrap();
    println!("datagrama: {count} {}", from == one.local_addr().unwrap());
    // Each version has its own ports.
    let port = two.local_addr().unwrap().port();
    let short = UdpSocket::bind((Ipv4Addr::LOCALHOST, port));
    println!("mismo puerto en la 4: {}", short.is_ok());
    let again = UdpSocket::bind((Ipv6Addr::LOCALHOST, port));
    println!(
        "otra vez en la 6: {:?}",
        again.err().map(|error| error.kind())
    );
}

/// An IPv6 socket that talks to an IPv4 one.
unsafe fn both() {
    unsafe {
        let one = socket(LONG, 1, 6);
        let (mut value, mut size) = (7, 4);
        let status = getsockopt(one, LONG_LEVEL, ONLY_LONG, &mut value, &mut size);
        println!("solo la 6: {status} {value} {size}");
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped();
        let to = Address::new(SocketAddr::new(mapped.into(), 0));
        println!("con las dos, sin decirlo: {}", outcome(bind(one, &to, 28)));
        println!("cambia: {}", setsockopt(one, LONG_LEVEL, ONLY_LONG, &0, 4));
        getsockopt(one, LONG_LEVEL, ONLY_LONG, &mut value, &mut size);
        println!("ya no: {value}");
        println!("con las dos: {}", outcome(bind(one, &to, 28)));
        println!("escucha: {}", outcome(listen(one, 5)));
        let (ip, size, port) = place(getsockname, one);
        println!("está en {ip} {size}");

        let short = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let (mut from, mut size) = (Address::default(), 28);
        let accepted = accept(one, &mut from, &mut size);
        println!("viene de {} {size}", from.read().ip());
        let own = short.local_addr().unwrap().port();
        println!("su puerto: {}", from.read().port() == own);
        println!("para él: {:?}", place(getpeername, accepted).0);
        println!("y aquí: {:?}", place(getsockname, accepted).0);
        closesocket(accepted);
        closesocket(one);

        // Addresses that are not of its family, or that do not fit.
        let two = socket(LONG, 1, 6);
        let short = Address::new(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 9));
        println!("bind corta: {}", outcome(bind(two, &here(0), 16)));
        println!("bind de la 4: {}", outcome(bind(two, &short, 16)));
        println!("connect corta: {}", outcome(connect(two, &here(9), 16)));
        println!("connect de la 4: {}", outcome(connect(two, &short, 28)));
        println!("sin puerto: {:?}", place(getsockname, two));
        closesocket(two);
        let three = socket(2, 1, 6);
        println!("bind de la 6: {}", outcome(bind(three, &here(0), 28)));
        println!("connect de la 6: {}", outcome(connect(three, &here(9), 28)));
        closesocket(three);

        let four = socket(LONG, 2, 17);
        let (data, none) = (
            b"a".as_ptr(),
            Address::new(SocketAddr::new(mapped.into(), 9)),
        );
        let status = sendto(four, data, 1, 0, &none, 28);
        println!("a la 4 desde uno solo de la 6: {status}");
        closesocket(four);

        let answer = TcpStream::connect_timeout(&here(1).read(), Duration::from_secs(10));
        println!("nadie: {:?}", answer.err().map(|error| error.kind()));
    }
}

unsafe fn look_up(name: Option<&str>, service: &str, family: i32, flags: i32) {
    unsafe {
        let hints = Information {
            flags,
            family,
            kind: 1,
            protocol: 0,
            length: 0,
            canonical_name: 0,
            address: null_mut(),
            next: null_mut(),
        };
        let end = |text: &str| -> Vec<u8> { text.bytes().chain([0]).collect() };
        let (text, service) = (name.map(end), end(service));
        let text = text
            .as_ref()
            .map_or(null_mut(), |text| text.as_ptr().cast_mut());
        let mut list = null_mut::<Information>().cast_const();
        let status = getaddrinfo(text, service.as_ptr(), &hints, &mut list);
        let mut found = Vec::new();
        let mut at = list;
        while let Some(one) = at.as_ref() {
            let mut address = Address::default();
            address.bytes[..one.length].copy_from_slice(&(&(*one.address).bytes)[..one.length]);
            found.push(format!("{} {} {}", one.family, one.length, address.read()));
            at = one.next;
        }
        println!("{name:?} {family} {flags:#x}: {status} {found:?}");
        if !list.is_null() {
            freeaddrinfo(list);
        }
    }
}

unsafe fn names() {
    const PASSIVE: i32 = 1;
    const NUMERIC: i32 = 4;
    const MAPPED: i32 = 0x800;
    unsafe {
        look_up(Some("::1"), "80", 0, 0);
        look_up(Some("::1"), "80", 2, 0);
        look_up(Some("1.2.3.4"), "80", LONG, 0);
        look_up(Some("1.2.3.4"), "80", LONG, MAPPED);
        look_up(Some("fe80::1%7"), "80", 0, NUMERIC);
        look_up(Some("localhost"), "80", 0, NUMERIC);
        for family in [0, 2, LONG] {
            look_up(Some("localhost"), "80", family, 0);
            look_up(None, "80", family, 0);
            look_up(None, "80", family, PASSIVE);
        }

        let near: Ipv6Addr = "fe80::12:3".parse().unwrap();
        for address in [
            here(443).read(),
            SocketAddrV6::new(near, 0, 0, 3).into(),
            SocketAddr::new(Ipv4Addr::new(1, 2, 3, 4).to_ipv6_mapped().into(), 80),
        ] {
            let (mut host, mut service) = ([0; 70], [0; 10]);
            let place = Address::new(address);
            let (a, b) = (host.as_mut_ptr(), service.as_mut_ptr());
            let status = getnameinfo(&place, place.size(), a, 70, b, 10, 2 | 8);
            let text = |bytes: &[u8]| {
                let end = bytes.iter().position(|byte| *byte == 0).unwrap();
                String::from_utf8_lossy(&bytes[..end]).to_string()
            };
            println!("{address}: {status} {} {}", text(&host), text(&service));
        }

        for source in [
            "::1",
            "1:2::3:4",
            "::ffff:1.2.3.4",
            "[::1]",
            "fe80::1%2",
            "1.2.3.4",
            "",
        ] {
            let mut target = [0xEE; 16];
            let given: Vec<u8> = source.bytes().chain([0]).collect();
            let status = inet_pton(LONG, given.as_ptr(), target.as_mut_ptr());
            print!("{source:?}: {status}");
            if status == 1 {
                for size in [46, 4] {
                    let mut text = [0; 46];
                    let back = inet_ntop(LONG, target.as_ptr(), text.as_mut_ptr(), size);
                    match back.is_null() {
                        true => print!(" error {}", error()),
                        false => print!(" {}", std::ffi::CStr::from_ptr(back).to_string_lossy()),
                    }
                }
            }
            println!();
        }
    }
}

/// What is left pending: accepting and receiving a datagram.
unsafe fn pending() {
    const EXTENSION: u32 = 0xC800_0006;
    const ACCEPT_EX: [u32; 4] = [0xB536_7DF1, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F];
    const ADDRESSES: [u32; 4] = [0xB536_7DF2, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F];
    type AcceptEx = unsafe extern "system" fn(
        u64,
        u64,
        *mut u8,
        u32,
        u32,
        u32,
        *mut u32,
        *mut Overlapped,
    ) -> i32;
    type Addresses = unsafe extern "system" fn(
        *const u8,
        u32,
        u32,
        u32,
        *mut *const Address,
        *mut i32,
        *mut *const Address,
        *mut i32,
    );
    unsafe {
        let listener = socket(LONG, 1, 6);
        bind(listener, &here(0), 28);
        listen(listener, 5);
        let find = |id: [u32; 4]| {
            let (mut found, mut size) = (0, 0);
            WSAIoctl(listener, EXTENSION, &id, 16, &mut found, 8, &mut size, 0, 0);
            found
        };
        let accept_ex: AcceptEx = std::mem::transmute(find(ACCEPT_EX));
        let addresses: Addresses = std::mem::transmute(find(ADDRESSES));
        let port = place(getsockname, listener).2;
        let event = WSACreateEvent();
        let mut overlapped = Overlapped {
            event,
            ..Overlapped::default()
        };
        let accepted = socket(LONG, 1, 6);
        let (mut data, mut count, mut flags) = ([0u8; 200], 0, 0);
        let status = accept_ex(
            listener,
            accepted,
            data.as_mut_ptr(),
            8,
            44,
            44,
            &mut count,
            &mut overlapped,
        );
        println!("pendiente: {status} {}", error());
        let caller = TcpStream::connect(here(port).read()).unwrap();
        send(caller.as_raw_socket(), b"buenas".as_ptr(), 6, 0);
        let status = WSAGetOverlappedResult(listener, &overlapped, &mut count, 1, &mut flags);
        println!("llega: {status} {count} {:?}", &data[..count as usize]);
        let (mut own, mut own_size) = (null_mut::<Address>().cast_const(), 0);
        let (mut peer, mut peer_size) = (null_mut::<Address>().cast_const(), 0);
        addresses(
            data.as_ptr(),
            8,
            44,
            44,
            &mut own,
            &mut own_size,
            &mut peer,
            &mut peer_size,
        );
        let (own, peer) = (own.read_unaligned().read(), peer.read_unaligned().read());
        println!("{own_size} {} {peer_size} {}", own.ip(), peer.ip());
        println!(
            "{}",
            own.port() == port && peer == caller.local_addr().unwrap()
        );
        closesocket(accepted);
        closesocket(listener);

        let one = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let handle = one.as_raw_socket();
        let mut overlapped = Overlapped {
            event,
            ..Overlapped::default()
        };
        let buffer = Buffer {
            size: 50,
            data: data.as_mut_ptr(),
        };
        let (mut from, mut size) = (Address::default(), 28);
        let status = WSARecvFrom(
            handle,
            &buffer,
            1,
            &mut count,
            &mut flags,
            &mut from,
            &mut size,
            &mut overlapped,
            0,
        );
        println!("espera un datagrama: {status} {}", error());
        let two = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        two.send_to(b"toma", one.local_addr().unwrap()).unwrap();
        let status = WSAGetOverlappedResult(handle, &overlapped, &mut count, 1, &mut flags);
        let is_two = from.read() == two.local_addr().unwrap();
        println!("llega: {status} {count} {size} {is_two}");
        WSACloseEvent(event);
    }
}

/// One of the tables that say how much they need.
fn table(give: impl Fn(*mut u8, &mut u32) -> u32) -> Vec<u8> {
    let mut size = 0;
    let mut data = Vec::new();
    loop {
        match give(data.as_mut_ptr(), &mut size) {
            0 => return data,
            // `ERROR_BUFFER_OVERFLOW` o `ERROR_INSUFFICIENT_BUFFER`.
            111 | 122 => data = vec![0; size as usize],
            error => {
                println!("no hay tabla: {error}");
                return Vec::new();
            }
        }
    }
}

fn number(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

unsafe fn tables() {
    const OWNERS: u32 = 5;
    const OWN_LISTENERS: u32 = 3;
    let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    let datagrams = UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port().to_be() as u32;
    let udp_port = datagrams.local_addr().unwrap().port().to_be() as u32;
    let local = Ipv6Addr::LOCALHOST.octets();
    let me = std::process::id();
    unsafe {
        // Address, network card and port of each side, state and owner.
        for class in [OWNERS, OWN_LISTENERS] {
            let data = table(|to, size| GetExtendedTcpTable(to, size, 1, LONG as u32, class, 0));
            let mut rows = data[4..]
                .as_chunks::<56>()
                .0
                .iter()
                .take(number(&data, 0) as usize);
            let found = rows.find(|row| number(&row[..], 20) == port).unwrap();
            println!(
                "escucha: {} {} {} {} {}",
                found[..16] == local,
                number(found, 16),
                number(found, 44),
                number(found, 48),
                number(found, 52) == me
            );
        }
        let data = table(|to, size| GetTcp6Table(to, size, 1));
        let mut rows = data[4..]
            .as_chunks::<52>()
            .0
            .iter()
            .take(number(&data, 0) as usize);
        let found = rows.find(|row| number(&row[..], 24) == port).unwrap();
        println!("sin dueño: {} {}", number(found, 0), found[4..20] == local);
        let data = table(|to, size| GetExtendedUdpTable(to, size, 1, LONG as u32, 1, 0));
        let mut rows = data[4..]
            .as_chunks::<28>()
            .0
            .iter()
            .take(number(&data, 0) as usize);
        let found = rows.find(|row| number(&row[..], 20) == udp_port).unwrap();
        println!("UDP: {} {}", found[..16] == local, number(found, 24) == me);

        // The own address of each machine.
        let mut index = 0;
        let status = GetBestInterfaceEx(&here(0), &mut index);
        println!("por la tarjeta {index}: {status}");
        let (mut route, mut source) = ([0; 13], Address::default());
        let status = GetBestRoute2(0, 0, 0, &here(0), 0, &mut route, &mut source);
        println!("{status} desde {}", source.read().ip());
        let mut rows = std::ptr::null();
        println!("direcciones: {}", GetUnicastIpAddressTable(23, &mut rows));
        let count = rows.cast::<u32>().read() as usize;
        let data = std::slice::from_raw_parts(rows.add(8), count * 80);
        let mut all = data.as_chunks::<80>().0.iter();
        let found = all.find(|row| row[8..24] == local).unwrap();
        println!("{} {} {}", number(found, 40), found[60], number(found, 64));
        FreeMibTable(rows);

        let data = table(|to, size| GetAdaptersAddresses(23, 0, 0, to, size));
        let mut adapter = data.as_ptr();
        while !adapter.is_null() {
            let read = |at: usize| adapter.add(at).cast::<u64>().read_unaligned();
            let mut unicast = read(24) as *const u8;
            while !unicast.is_null() {
                let read = |at: usize| unicast.add(at).cast::<u64>().read_unaligned();
                let address = (read(16) as *const [u8; 28]).read_unaligned();
                if address[8..24] == local {
                    println!("tarjeta: {} {}", read(24) as u32, *unicast.add(56));
                }
                unicast = read(8) as *const u8;
            }
            adapter = read(8) as *const u8;
        }

        let file = Icmp6CreateFile();
        let from = Address::new(SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), 0));
        let mut reply = [0u8; 200];
        let count = Icmp6SendEcho2(
            file,
            0,
            0,
            0,
            &from,
            &here(0),
            b"eco".as_ptr(),
            3,
            0,
            reply.as_mut_ptr(),
            200,
            2000,
        );
        println!(
            "eco: {count} {} {}",
            reply[6..22] == local,
            number(&reply, 28)
        );
        println!("trae {:?}", &reply[36..39]);
        println!("{}", Icmp6ParseReplies(reply.as_ptr(), 200));
        IcmpCloseHandle(file);
    }
}

/// What on Windows would make the firewall ask something: serving anyone who calls, and groups.
pub fn everywhere() {
    unsafe {
        let one = socket(LONG, 1, 6);
        setsockopt(one, LONG_LEVEL, ONLY_LONG, &0, 4);
        let any = Address::new(SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), 0));
        println!("en todas partes: {}", outcome(bind(one, &any, 28)));
        listen(one, 5);
        let port = place(getsockname, one).2;
        let own: [IpAddr; 2] = [Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()];
        for ip in own {
            let _caller = TcpStream::connect((ip, port)).unwrap();
            let (mut from, mut size) = (Address::default(), 28);
            closesocket(accept(one, &mut from, &mut size));
            println!("{ip} llega como {}", from.read().ip());
        }
        println!(
            "ocupado: {}",
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_err()
        );
        closesocket(one);
    }
    let group = Ipv4Addr::new(239, 1, 2, 3);
    let member = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let stranger = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    member
        .join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED)
        .unwrap();
    println!(
        "dos veces: {}",
        member
            .join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED)
            .is_err()
    );
    let wait = Some(Duration::from_millis(300));
    for one in [&member, &stranger] {
        one.set_read_timeout(wait).unwrap();
        let to = one.local_addr().unwrap().port();
        stranger.send_to(b"a todos", (group, to)).unwrap();
        println!("del grupo: {}", one.recv_from(&mut [0; 20]).is_ok());
    }
    member
        .leave_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED)
        .unwrap();
    let to = member.local_addr().unwrap().port();
    stranger.send_to(b"a todos", (group, to)).unwrap();
    println!("ya no: {}", member.recv_from(&mut [0; 20]).is_err());
}

pub fn run() {
    connections();
    unsafe {
        both();
        names();
        pending();
        tables();
    }
}
