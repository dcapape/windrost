//! Socket options, datagrams that are large or do not arrive, and sending files. All within the
//! machine itself.

use crate::hex;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::windows::io::{AsRawHandle, AsRawSocket};
use std::ptr;
use std::time::Duration;

#[repr(C)]
struct Buffer {
    size: u32,
    data: *mut u8,
}

/// `WSAMSG`.
#[repr(C)]
struct Message {
    address: *mut u8,
    size: i32,
    buffers: *mut Buffer,
    count: u32,
    control: Buffer,
    flags: u32,
}

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    status: u64,
    count: u64,
    offset: u64,
    event: u64,
}

#[repr(C)]
struct Around {
    head: *const u8,
    head_size: u32,
    tail: *const u8,
    tail_size: u32,
}

#[repr(C)]
struct Element {
    flags: u32,
    size: u32,
    data: u64,
    file: u64,
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAGetLastError() -> i32;
    fn getsockopt(socket: u64, level: i32, name: i32, value: *mut u8, size: *mut i32) -> i32;
    fn setsockopt(socket: u64, level: i32, name: i32, value: *const u8, size: i32) -> i32;
    fn ioctlsocket(socket: u64, command: i32, value: *mut u32) -> i32;
    fn WSAIoctl(
        socket: u64,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        done: *mut u32,
        overlapped: *mut Overlapped,
        routine: u64,
    ) -> i32;
    fn WSAGetOverlappedResult(
        socket: u64,
        overlapped: *const Overlapped,
        count: *mut u32,
        wait: i32,
        flags: *mut u32,
    ) -> i32;
    fn WSACreateEvent() -> u64;
    fn WSACloseEvent(event: u64) -> i32;
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn closesocket(socket: u64) -> i32;
}

#[link(name = "mswsock", kind = "raw-dylib")]
unsafe extern "system" {
    fn TransmitFile(
        socket: u64,
        file: u64,
        size: u32,
        each: u32,
        overlapped: *mut Overlapped,
        around: *const Around,
        flags: u32,
    ) -> i32;
    fn WSARecvEx(socket: u64, data: *mut u8, size: i32, flags: *mut i32) -> i32;
}

type TransmitPackets =
    unsafe extern "system" fn(u64, *const Element, u32, u32, *mut Overlapped, u32) -> i32;
type ReceiveMessage =
    unsafe extern "system" fn(u64, *mut Message, *mut u32, *mut Overlapped, u64) -> i32;
type Disconnect = unsafe extern "system" fn(u64, *mut Overlapped, u32, u32) -> i32;

type Connect = unsafe extern "system" fn(
    u64,
    *const [u8; 16],
    i32,
    *const u8,
    u32,
    *mut u32,
    *mut Overlapped,
) -> i32;

const SOCKET: i32 = 0xFFFF;
const SHORT: i32 = 0;
const LONG: i32 = 41;
const TCP: i32 = 6;

fn result(value: i32) -> String {
    match value {
        0 => "bien".into(),
        _ => format!("error {}", unsafe { WSAGetLastError() }),
    }
}

fn get(socket: u64, level: i32, name: i32) -> String {
    let (mut value, mut size) = ([0; 8], 8);
    match unsafe { getsockopt(socket, level, name, value.as_mut_ptr(), &mut size) } {
        0 => hex(&value[..size as usize]),
        _ => result(1),
    }
}

fn set(socket: u64, level: i32, name: i32, value: u32) -> String {
    let value = value.to_ne_bytes();
    result(unsafe { setsockopt(socket, level, name, value.as_ptr(), 4) })
}

fn control(socket: u64, code: u32, input: &[u8]) -> String {
    let (data, size, mut done) = (input.as_ptr().cast(), input.len() as u32, 0);
    let nothing = ptr::null_mut();
    result(unsafe {
        let overlapped = ptr::null_mut();
        WSAIoctl(
            socket, code, data, size, nothing, 0, &mut done, overlapped, 0,
        )
    })
}

fn extension(socket: u64, id: [u32; 4]) -> u64 {
    const GET: u32 = 0xC800_0006;
    let (mut found, mut done) = (0u64, 0);
    let (id, target) = (id.as_ptr().cast(), (&raw mut found).cast());
    unsafe {
        let overlapped = ptr::null_mut();
        WSAIoctl(socket, GET, id, 16, target, 8, &mut done, overlapped, 0);
    }
    found
}

pub fn run() {
    // The Rust library starts up the sockets when the first one is used.
    drop(pair());
    values();
    datagrams();
    details();
    files();
    again();
    raw();
}

/// Their values when untouched, and whether they can be changed.
fn values() {
    let options = [
        ("SO_REUSEADDR", SOCKET, 4),
        ("SO_KEEPALIVE", SOCKET, 8),
        ("SO_BROADCAST", SOCKET, 0x20),
        ("SO_LINGER", SOCKET, 0x80),
        ("SO_DONTLINGER", SOCKET, !0x80),
        ("SO_OOBINLINE", SOCKET, 0x100),
        ("SO_TYPE", SOCKET, 0x1008),
        ("SO_ACCEPTCONN", SOCKET, 2),
        ("SO_ERROR", SOCKET, 0x1007),
        ("SO_MAX_MSG_SIZE", SOCKET, 0x2003),
        ("SO_EXCLUSIVEADDRUSE", SOCKET, !4),
        ("TCP_NODELAY", TCP, 1),
        ("TCP_KEEPIDLE", TCP, 3),
        ("TCP_KEEPINTVL", TCP, 17),
        ("TCP_KEEPCNT", TCP, 16),
        ("IP_HDRINCL", SHORT, 2),
        ("IP_TOS", SHORT, 3),
        ("IP_TTL", SHORT, 4),
        ("IP_MULTICAST_TTL", SHORT, 10),
        ("IP_MULTICAST_LOOP", SHORT, 11),
        ("IP_DONTFRAGMENT", SHORT, 14),
        ("IP_PKTINFO", SHORT, 19),
        ("IP_MTU_DISCOVER", SHORT, 71),
        ("IPV6_UNICAST_HOPS", LONG, 4),
        ("IPV6_V6ONLY", LONG, 27),
        ("una que no hay", SOCKET, 0x7777),
    ];
    // For TCP and UDP, with each version of IP.
    for (family, kind) in [(2, 1), (2, 2), (23, 1), (23, 2)] {
        println!("socket {family} {kind}");
        let one = unsafe { socket(family, kind, 0) };
        for (name, level, option) in options {
            // Windows replies differently to those that do not belong to that version.
            if family == 23 && level == SHORT || family == 2 && level == LONG {
                continue;
            }
            println!("  {name}: {}", get(one, level, option));
        }
        let (level, hops) = if family == 23 { (LONG, 4) } else { (SHORT, 4) };
        println!("  saltos: {}", set(one, level, hops, 33));
        println!("  saltos: {}", get(one, level, hops));
        println!("  demasiados: {}", set(one, level, hops, 300));
        println!("  reutilizar: {}", set(one, SOCKET, 4, 1));
        println!("  reutilizar: {}", get(one, SOCKET, 4));
        println!("  desconocida: {}", set(one, SOCKET, 0x7777, 1));
        unsafe { closesocket(one) };
    }
}

fn pair() -> (UdpSocket, UdpSocket) {
    let one = UdpSocket::bind("127.0.0.1:0").unwrap();
    let two = UdpSocket::bind("127.0.0.1:0").unwrap();
    for socket in [&one, &two] {
        let limit = Some(Duration::from_secs(5));
        socket.set_read_timeout(limit).unwrap();
    }
    (one, two)
}

fn datagrams() {
    println!("datagramas");
    let (one, two) = pair();
    let to = two.local_addr().unwrap();
    let long: Vec<u8> = (0..65507u32).map(|at| (at * 5 / 3) as u8).collect();
    println!("  envía: {:?}", one.send_to(&long, to));
    let mut available = 0;
    // It gives the size without reading it.
    std::thread::sleep(Duration::from_millis(100));
    let answer = unsafe { ioctlsocket(two.as_raw_socket(), 0x4004_667F, &mut available) };
    println!("  por leer: {} {available}", result(answer));
    let mut read = vec![0; 70000];
    let (count, _) = two.recv_from(&mut read).unwrap();
    println!("  recibe: {count} {}", read[..count] == long[..]);
    let error = |result: std::io::Result<usize>| result.map_err(|e| e.raw_os_error());
    let more = one.send_to(&[0; 65508], to);
    println!("  uno de más: {:?}", error(more));
    one.send_to(b"cortado", to).unwrap();
    let mut flags = 0;
    let count = unsafe { WSARecvEx(two.as_raw_socket(), read.as_mut_ptr(), 3, &mut flags) };
    println!("  no cabe: {count} {flags:#x}");

    // Where nobody is listening any more.
    let (one, two) = pair();
    let to = two.local_addr().unwrap();
    drop(two);
    let mut read = [0; 10];
    one.send_to(b"nadie", to).unwrap();
    let answer = one.recv_from(&mut read).map(|(count, _)| count);
    println!("  nadie: {:?}", error(answer));
    const NOBODY_FAILS: u32 = 0x9800_000C;
    let socket = one.as_raw_socket();
    println!("  sin saberlo: {}", control(socket, NOBODY_FAILS, &[0; 4]));
    one.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    one.send_to(b"nadie", to).unwrap();
    let answer = one.recv_from(&mut read).map(|(count, _)| count);
    println!("  nadie: {:?}", error(answer));
}

/// What can be known about each datagram.
fn details() {
    const RECEIVE_MESSAGE: [u32; 4] = [0xF689_D7C8, 0x436B_6F1F, 0x4FE5_538A, 0x22C3_51E3];
    println!("detalles");
    let (one, two) = pair();
    let socket = two.as_raw_socket();
    println!("  dónde: {}", set(socket, SHORT, 19, 1));
    println!("  saltos: {}", set(socket, SHORT, 21, 1));
    println!("  con: {}", set(one.as_raw_socket(), SHORT, 4, 77));
    let found = extension(socket, RECEIVE_MESSAGE);
    let receive: ReceiveMessage = unsafe { std::mem::transmute(found) };
    for (is_late, room) in [(false, 100), (true, 100), (false, 20)] {
        if !is_late {
            one.send_to(b"detalles", two.local_addr().unwrap()).unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
        let (mut data, mut details, mut address) = ([0; 50], [0u8; 100], [0; 32]);
        let mut buffer = Buffer {
            size: 50,
            data: data.as_mut_ptr(),
        };
        let mut message = Message {
            address: address.as_mut_ptr(),
            size: 32,
            buffers: &mut buffer,
            count: 1,
            control: Buffer {
                size: room,
                data: details.as_mut_ptr(),
            },
            flags: 0,
        };
        let (mut count, mut flags) = (0, 0);
        let mut overlapped = Overlapped {
            event: unsafe { WSACreateEvent() },
            ..Overlapped::default()
        };
        let answer = unsafe {
            if is_late {
                let answer = receive(socket, &mut message, ptr::null_mut(), &mut overlapped, 0);
                println!("  empieza: {}", result(answer));
                one.send_to(b"detalles", two.local_addr().unwrap()).unwrap();
                match WSAGetOverlappedResult(socket, &overlapped, &mut count, 1, &mut flags) {
                    0 => -1,
                    _ => 0,
                }
            } else {
                receive(socket, &mut message, &mut count, ptr::null_mut(), 0)
            }
        };
        println!("  recibe: {} {count} {:#x}", result(answer), message.flags);
        unsafe { WSACloseEvent(overlapped.event) };
        if room < 100 {
            continue;
        }
        // Each detail: its size, which level it belongs to, which one it is and what it carries.
        let (mut at, mut all) = (0, Vec::new());
        while at + 16 <= message.control.size as usize {
            let number = |at: usize| i32::from_ne_bytes(details[at..at + 4].try_into().unwrap());
            let size = number(at) as usize;
            let (level, kind) = (number(at + 8), number(at + 12));
            // Of an address, without the number of the network card.
            let end = if kind == 19 { at + 20 } else { at + size };
            all.push((kind, level, size, hex(&details[at + 16..end])));
            at += size.next_multiple_of(8);
        }
        all.sort();
        println!("  {} {all:?}", message.control.size);
    }
}

fn connected() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let one = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    (one, listener.accept().unwrap().0)
}

/// Reads until the other one says goodbye.
fn rest(mut stream: TcpStream) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = stream.read_to_end(&mut all);
        all
    })
}

fn files() {
    const TRANSMIT_PACKETS: [u32; 4] = [0xD968_9DA0, 0x11D3_1F90, 0xC000_7199, 0x76C8_684F];
    const DISCONNECT: u32 = 1;
    println!("archivos");
    let data: Vec<u8> = (0..200_000u32).map(|at| (at * 11 / 7) as u8).collect();
    let path = std::env::temp_dir().join("mi-os-enviar.bin");
    std::fs::File::create(&path)
        .unwrap()
        .write_all(&data)
        .unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let handle = file.as_raw_handle() as u64;
    let around = Around {
        head: b"antes".as_ptr(),
        head_size: 5,
        tail: b"luego".as_ptr(),
        tail_size: 5,
    };
    let (one, two) = connected();
    let (socket, reader) = (one.as_raw_socket(), rest(two));
    let sent = |value: i32| if value != 0 { "bien".into() } else { result(1) };
    let nothing = ptr::null_mut();
    let answer = unsafe { TransmitFile(socket, handle, 0, 0, nothing, &around, DISCONNECT) };
    println!("  entero: {}", sent(answer));
    let read = reader.join().unwrap();
    let is_same = read == [b"antes", &data[..], b"luego"].concat();
    println!("  recibe: {} {is_same}", read.len());

    // A part, without waiting.
    let (one, two) = connected();
    let (socket, reader) = (one.as_raw_socket(), rest(two));
    let mut overlapped = Overlapped {
        offset: 1000,
        event: unsafe { WSACreateEvent() },
        ..Overlapped::default()
    };
    let none = ptr::null();
    let (mut count, mut flags) = (0, 0);
    unsafe {
        let ok = TransmitFile(socket, handle, 5000, 0, &mut overlapped, none, DISCONNECT);
        println!("  empieza: {}", ok != 0 || WSAGetLastError() == 997);
        let ok = WSAGetOverlappedResult(socket, &overlapped, &mut count, 1, &mut flags);
        println!("  acaba: {} {count}", sent(ok));
        WSACloseEvent(overlapped.event);
    }
    let read = reader.join().unwrap();
    println!("  recibe: {} {}", read.len(), read == data[1000..6000]);

    // Pieces of memory and of a file.
    let (one, two) = connected();
    let (socket, reader) = (one.as_raw_socket(), rest(two));
    let found = extension(socket, TRANSMIT_PACKETS);
    let transmit: TransmitPackets = unsafe { std::mem::transmute(found) };
    let memory = |text: &'static [u8]| Element {
        flags: 1,
        size: text.len() as u32,
        data: text.as_ptr() as u64,
        file: 0,
    };
    let part = Element {
        flags: 2,
        size: 10,
        data: 300,
        file: handle,
    };
    let elements = [memory(b"uno "), part, memory(b" dos")];
    let answer = unsafe { transmit(socket, elements.as_ptr(), 3, 0, nothing, DISCONNECT) };
    println!("  trozos: {}", sent(answer));
    println!("  recibe: {}", hex(&reader.join().unwrap()));
    let (one, unconnected) = (none, unsafe { self::socket(2, 1, 0) });
    let answer = unsafe { TransmitFile(unconnected, handle, 0, 0, nothing, one, 0) };
    println!("  sin conexión: {}", sent(answer));
    unsafe { closesocket(unconnected) };
    drop(file);
    std::fs::remove_file(path).unwrap();
}

/// A socket that says goodbye and is kept for another connection.
fn again() {
    const FIND: [u32; 4] = [0x7FDA_2E11, 0x436F_8630, 0x36F5_31A0, 0x57C1_EEA6];
    const REUSE: u32 = 2;
    println!("otra vez");
    let (one, two) = connected();
    let reader = rest(two);
    let socket = one.as_raw_socket();
    let found = extension(socket, FIND);
    let disconnect: Disconnect = unsafe { std::mem::transmute(found) };
    let answer = unsafe { disconnect(socket, ptr::null_mut(), REUSE, 0) };
    println!("  se despide: {}", answer != 0);
    println!("  recibe: {:?}", reader.join().unwrap());
    // It is still on the same port.
    const CONNECT: [u32; 4] = [0x25A2_07B9, 0x4660_DDF3, 0xE576_E98E, 0x3E06_748C];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_be_bytes();
    let to = [2, 0, port[0], port[1], 127, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut overlapped = Overlapped {
        event: unsafe { WSACreateEvent() },
        ..Overlapped::default()
    };
    let (mut count, mut flags) = (0, 0);
    unsafe {
        let connect: Connect = std::mem::transmute(extension(socket, CONNECT));
        let nothing = ptr::null_mut();
        let ok = connect(socket, &to, 16, ptr::null(), 0, nothing, &mut overlapped);
        println!("  empieza: {}", ok != 0 || WSAGetLastError() == 997);
        let ok = WSAGetOverlappedResult(socket, &overlapped, &mut count, 1, &mut flags);
        println!("  conecta: {}", result((ok == 0) as i32));
        WSACloseEvent(overlapped.event);
    }
    let mut two = listener.accept().unwrap().0;
    let mut one = one;
    println!(
        "  envía: {:?}",
        one.write(b"otra vez").map_err(|e| e.raw_os_error())
    );
    let mut read = [0; 8];
    two.read_exact(&mut read).unwrap();
    println!("  recibe: {}", String::from_utf8_lossy(&read));
}

/// Only whoever administers the machine can use whole packets, so on Windows it only looks at what
/// is replied with a protocol that does not exist.
fn raw() {
    println!("otros");
    for (family, kind, protocol) in [(2, 1, 17), (2, 2, 6), (2, 9, 0), (99, 1, 0)] {
        let one = unsafe { socket(family, kind, protocol) };
        println!(
            "  {family} {kind} {protocol}: {}",
            result((one == u64::MAX) as i32)
        );
    }
}

/// What is only tested on windrost: whole packets.
pub fn own() {
    const HEADER: usize = 20;
    println!("paquetes enteros");
    let icmp = unsafe { socket(2, 3, 1) };
    println!("  abre: {}", icmp != u64::MAX);
    let echo = [8, 0, 0xF7, 0xFF, 0, 0, 0, 0];
    #[repr(C)]
    struct Address(u16, u16, [u8; 12]);
    let to = Address(2, 0, [127, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    #[link(name = "ws2_32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32;
        fn sendto(
            socket: u64,
            data: *const u8,
            size: i32,
            flags: i32,
            to: *const Address,
            to_size: i32,
        ) -> i32;
    }
    let limit = 3000u32.to_ne_bytes();
    unsafe { setsockopt(icmp, SOCKET, 0x1006, limit.as_ptr(), 4) };
    let sent = unsafe { sendto(icmp, echo.as_ptr(), 8, 0, &to, 16) };
    println!("  envía: {sent}");
    // The request and the reply are seen, with their headers.
    let mut kinds = Vec::new();
    while kinds.last() != Some(&0) && kinds.len() < 4 {
        let mut data = [0; 100];
        let count = unsafe { recv(icmp, data.as_mut_ptr(), 100, 0) };
        if count < 0 {
            println!("  {}", result(count));
            break;
        }
        assert_eq!((count as usize, data[0], data[9]), (HEADER + 8, 0x45, 1));
        kinds.push(data[HEADER]);
    }
    assert!(kinds.ends_with(&[0]), "no contesta: {kinds:?}");
    unsafe { closesocket(icmp) };
    println!("  bien");
}
