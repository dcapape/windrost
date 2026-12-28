//! `ws2_32` from the other side: waiting for connections and serving them, and operations that are
//! left pending. All within the machine itself, over `127.0.0.1`.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream, UdpSocket};
use std::os::windows::io::{AsRawSocket, FromRawSocket, IntoRawSocket};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::thread;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Address {
    family: u16,
    port: u16,
    address: [u8; 4],
    zero: [u8; 8],
}

impl Address {
    fn new(address: [u8; 4], port: u16) -> Self {
        Self {
            family: 2,
            port: port.to_be(),
            address,
            zero: [0; 8],
        }
    }
}

const SIZE: i32 = size_of::<Address>() as i32;
const NONE: u64 = u64::MAX;

#[repr(C)]
struct Buffer {
    size: u32,
    data: *mut u8,
}

impl Buffer {
    fn new(data: &mut [u8]) -> Self {
        Self {
            size: data.len() as u32,
            data: data.as_mut_ptr(),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    internal: u64,
    transferred: u64,
    offset: u64,
    event: u64,
}

#[repr(C)]
struct Poll {
    socket: u64,
    events: i16,
    result: i16,
}

#[repr(C)]
#[derive(Default)]
struct Events {
    happened: u32,
    errors: [i32; 10],
}

type Condition = unsafe extern "system" fn(
    *const Buffer,
    *const Buffer,
    u64,
    u64,
    *const Buffer,
    *const Buffer,
    *mut u32,
    u64,
) -> i32;
type Completed = unsafe extern "system" fn(u32, u32, *mut Overlapped, u32);

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn bind(socket: u64, address: *const Address, size: i32) -> i32;
    fn listen(socket: u64, backlog: i32) -> i32;
    fn accept(socket: u64, address: *mut Address, size: *mut i32) -> u64;
    fn closesocket(socket: u64) -> i32;
    fn getsockopt(socket: u64, level: i32, name: i32, value: *mut i32, size: *mut i32) -> i32;
    fn getpeername(socket: u64, address: *mut Address, size: *mut i32) -> i32;
    fn WSAGetLastError() -> i32;
    fn WSAPoll(polls: *mut Poll, count: u32, ms: i32) -> i32;
    fn WSAEventSelect(socket: u64, event: u64, wanted: u32) -> i32;
    fn WSAEnumNetworkEvents(socket: u64, event: u64, target: *mut Events) -> i32;
    fn WSAAccept(
        socket: u64,
        address: *mut Address,
        size: *mut i32,
        condition: Option<Condition>,
        data: u64,
    ) -> u64;
    fn WSAIoctl(
        socket: u64,
        code: u32,
        input: *const [u32; 4],
        input_size: u32,
        output: *mut u64,
        output_size: u32,
        done: *mut u32,
        overlapped: *mut Overlapped,
        routine: u64,
    ) -> i32;
    fn WSARecv(
        socket: u64,
        buffers: *const Buffer,
        count: u32,
        done: *mut u32,
        flags: *mut u32,
        overlapped: *mut Overlapped,
        routine: Option<Completed>,
    ) -> i32;
    fn WSARecvFrom(
        socket: u64,
        buffers: *const Buffer,
        count: u32,
        done: *mut u32,
        flags: *mut u32,
        from: *mut Address,
        size: *mut i32,
        overlapped: *mut Overlapped,
        routine: Option<Completed>,
    ) -> i32;
    fn WSASend(
        socket: u64,
        buffers: *const Buffer,
        count: u32,
        done: *mut u32,
        flags: u32,
        overlapped: *mut Overlapped,
        routine: Option<Completed>,
    ) -> i32;
    fn WSAGetOverlappedResult(
        socket: u64,
        overlapped: *const Overlapped,
        done: *mut u32,
        wait: i32,
        flags: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CancelIoEx(file: u64, overlapped: *const Overlapped) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, signaled: i32, name: u64) -> u64;
    fn CreateIoCompletionPort(file: u64, port: u64, key: u64, threads: u32) -> u64;
    fn GetLastError() -> u32;
    fn GetQueuedCompletionStatus(
        port: u64,
        count: *mut u32,
        key: *mut u64,
        overlapped: *mut *mut Overlapped,
        ms: u32,
    ) -> i32;
    fn ReadFile(
        file: u64,
        data: *mut u8,
        size: u32,
        done: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn SleepEx(ms: u32, alertable: i32) -> u32;
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
    fn WriteFile(
        file: u64,
        data: *const u8,
        size: u32,
        done: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
}

/// Zero, or the Winsock error.
fn code(result: i32) -> i32 {
    match result {
        0 => 0,
        _ => unsafe { WSAGetLastError() },
    }
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// Dos extremos conectados.
fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind((HERE, 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, peer) = listener.accept().unwrap();
    assert_eq!(peer, client.local_addr().unwrap());
    (client, server)
}

pub fn compare() {
    plain();
    bulk();
    messages();
    unsafe {
        mistakes();
        conditions();
        watched();
        by_event();
        by_routine();
        by_port();
        as_file();
    }
}

/// The usual: listen, accept and reply to each one in its own thread.
fn plain() {
    let listener = TcpListener::bind((HERE, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let early = listener.accept().map(drop).map_err(|error| error.kind());
    println!("sin nadie: {early:?}");
    listener.set_nonblocking(false).unwrap();
    let clients: Vec<_> = (0..4)
        .map(|number| {
            thread::spawn(move || {
                let mut stream = TcpStream::connect(address).unwrap();
                write!(stream, "hola {number}").unwrap();
                stream.shutdown(Shutdown::Write).unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).unwrap();
                answer
            })
        })
        .collect();
    let servers: Vec<_> = (0..4)
        .map(|_| {
            let (mut stream, peer) = listener.accept().unwrap();
            assert_eq!(peer, stream.peer_addr().unwrap());
            assert_eq!(address, stream.local_addr().unwrap());
            thread::spawn(move || {
                let mut question = String::new();
                stream.read_to_string(&mut question).unwrap();
                write!(stream, "{question} y adiós").unwrap();
            })
        })
        .collect();
    for client in clients {
        println!("cliente: {}", client.join().unwrap());
    }
    for server in servers {
        server.join().unwrap();
    }
    // Whoever has not been accepted is left without a connection.
    let mut left = TcpStream::connect(address).unwrap();
    drop(listener);
    let ended = left.read(&mut [0; 8]).map_err(|error| error.kind());
    println!("sin aceptar: {ended:?}");
    let refused = TcpStream::connect(address)
        .map(drop)
        .map_err(|error| error.kind());
    println!("ya no escucha: {refused:?}");
    // The port becomes free.
    println!("otra vez: {}", TcpListener::bind(address).is_ok());
}

/// A lot of data in both directions at once.
fn bulk() {
    const COUNT: usize = 3 << 20;
    fn sum(data: &[u8]) -> u64 {
        data.iter().fold(7, |sum, &byte| {
            sum.wrapping_mul(31).wrapping_add(byte.into())
        })
    }
    let (client, server) = pair();
    let ends = [(client, 1u8), (server, 3u8)].map(|(stream, step)| {
        thread::spawn(move || {
            let mut reader = stream.try_clone().unwrap();
            let mut writer = stream;
            let data: Vec<u8> = (0..COUNT)
                .map(|at| (at as u8).wrapping_mul(step) ^ (at >> 11) as u8)
                .collect();
            let sending = thread::spawn(move || {
                writer.write_all(&data).unwrap();
                writer.shutdown(Shutdown::Write).unwrap();
            });
            let mut received = Vec::new();
            reader.read_to_end(&mut received).unwrap();
            sending.join().unwrap();
            (received.len(), sum(&received))
        })
    });
    println!("mucho: {:?}", ends.map(|end| end.join().unwrap()));
}

/// Datagramas.
fn messages() {
    let one = UdpSocket::bind((HERE, 0)).unwrap();
    let other = UdpSocket::bind((HERE, 0)).unwrap();
    let (from, to) = (one.local_addr().unwrap(), other.local_addr().unwrap());
    let mut data = [0; 32];
    one.send_to(b"primero", to).unwrap();
    let (count, peer) = other.recv_from(&mut data).unwrap();
    println!("mensaje: {} {}", text(&data[..count]), peer == from);
    one.connect(to).unwrap();
    one.send(b"demasiado largo").unwrap();
    // `std` counts the truncation as if it fitted.
    let mut few = [0; 4];
    println!(
        "recorte: {:?} {}",
        other.recv(&mut few).map_err(|error| error.kind()),
        text(&few)
    );
    // TCP and UDP ports do not get in each other's way.
    println!("mismo número: {}", TcpListener::bind(to).is_ok());
    let taken = UdpSocket::bind(to).map(drop).map_err(|error| error.kind());
    println!("ocupado: {taken:?}");
}

unsafe fn mistakes() {
    unsafe {
        const LISTENING: i32 = 2;
        let is_listening = |socket| {
            let (mut value, mut size) = (-1, 4);
            let result = code(getsockopt(socket, 0xFFFF, LISTENING, &mut value, &mut size));
            (result, value != 0)
        };
        let one = socket(2, 1, 6);
        println!("escuchar sin puerto: {}", code(listen(one, 5)));
        let away = Address::new([192, 0, 2, 1], 0);
        println!("dirección ajena: {}", code(bind(one, &away, SIZE)));
        let here = Address::new([127, 0, 0, 1], 0);
        println!("dirección propia: {}", code(bind(one, &here, SIZE)));
        println!("otra vez: {}", code(bind(one, &here, SIZE)));
        println!("aún no: {:?}", is_listening(one));
        let nobody = accept(one, null_mut(), null_mut());
        println!("aceptar: {} {}", nobody == NONE, WSAGetLastError());
        println!("escuchar: {}", code(listen(one, 5)));
        println!("ya sí: {:?}", is_listening(one));
        let mut peer = Address::default();
        let mut size = SIZE;
        let result = code(getpeername(one, &mut peer, &mut size));
        println!("con quién: {result}");
        let datagram = socket(2, 2, 17);
        bind(datagram, &here, SIZE);
        println!("en UDP: {}", code(listen(datagram, 5)));
        let nobody = accept(datagram, null_mut(), null_mut());
        println!("aceptar en UDP: {} {}", nobody == NONE, WSAGetLastError());
        println!("cerrar: {} {}", closesocket(one), closesocket(datagram));
        let nobody = accept(one, null_mut(), null_mut());
        println!("cerrado: {} {}", nobody == NONE, WSAGetLastError());
    }
}

/// Decides whether to accept: the data is the answer.
unsafe extern "system" fn decide(
    caller: *const Buffer,
    _: *const Buffer,
    _: u64,
    _: u64,
    called: *const Buffer,
    _: *const Buffer,
    _: *mut u32,
    data: u64,
) -> i32 {
    unsafe {
        let [from, to] = [caller, called].map(|buffer| *(*buffer).data.cast::<Address>());
        println!("  llaman: {:?} {:?}", from.address, to.address);
    }
    data as i32
}

unsafe fn conditions() {
    unsafe {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let own = listener.as_raw_socket();
        for answer in [0, 1] {
            let client = TcpStream::connect(address).unwrap();
            let (mut peer, mut size) = (Address::default(), SIZE);
            let accepted = WSAAccept(own, &mut peer, &mut size, Some(decide), answer);
            if accepted == NONE {
                println!("rechazada: {}", WSAGetLastError());
                continue;
            }
            let is_same = u16::from_be(peer.port) == client.local_addr().unwrap().port();
            println!("aceptada: {is_same} {size}");
            closesocket(accepted);
        }
    }
}

/// The notifications of the listener, and that the accepting one inherits them.
unsafe fn watched() {
    unsafe {
        const READ: u32 = 1;
        const ACCEPT: u32 = 8;
        const CLOSE: u32 = 0x20;
        const POLL_READ: i16 = 0x100;
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let own = listener.as_raw_socket();
        let mut polls = [Poll {
            socket: own,
            events: POLL_READ,
            result: 0,
        }];
        println!("nadie: {}", WSAPoll(polls.as_mut_ptr(), 1, 0));
        let mut first = TcpStream::connect(address).unwrap();
        let ready = WSAPoll(polls.as_mut_ptr(), 1, 5000);
        println!("alguien: {ready} {}", polls[0].result & POLL_READ != 0);

        let event = CreateEventW(0, 1, 0, 0);
        let selected = code(WSAEventSelect(own, event, ACCEPT | READ | CLOSE));
        let mut seen = Events::default();
        let waited = WaitForSingleObject(event, 5000);
        WSAEnumNetworkEvents(own, event, &mut seen);
        println!(
            "avisa: {selected} {waited} {:#x} {}",
            seen.happened, seen.errors[3]
        );
        let accepted = accept(own, null_mut(), null_mut());
        first.write_all(b"algo").unwrap();
        let waited = WaitForSingleObject(event, 5000);
        WSAEnumNetworkEvents(accepted, event, &mut seen);
        println!("heredado: {waited} {:#x}", seen.happened);
        let nobody = accept(own, null_mut(), null_mut());
        println!("no espera: {} {}", nobody == NONE, WSAGetLastError());
        let _second = TcpStream::connect(address).unwrap();
        let waited = WaitForSingleObject(event, 5000);
        WSAEnumNetworkEvents(own, event, &mut seen);
        println!("otro: {waited} {:#x}", seen.happened);
        closesocket(accepted);
        drop(listener);
        CloseHandle(event);
    }
}

/// How an operation has ended.
unsafe fn result(socket: u64, operation: *const Overlapped, wait: i32) -> (i32, u32, u32) {
    unsafe {
        let (mut count, mut flags) = (0, 0);
        let ok = WSAGetOverlappedResult(socket, operation, &mut count, wait, &mut flags);
        let error = if ok == 0 { WSAGetLastError() } else { 0 };
        (error, if ok == 0 { 0 } else { count }, flags)
    }
}

unsafe fn by_event() {
    unsafe {
        let (mut client, server) = pair();
        let own = server.as_raw_socket();
        let event = CreateEventW(0, 1, 0, 0);
        let (mut a, mut b) = ([0; 3], [0; 8]);
        let buffers = [Buffer::new(&mut a), Buffer::new(&mut b)];
        let mut operation = Overlapped {
            event,
            ..Overlapped::default()
        };
        let mut flags = 0;
        let read = |operation: &mut Overlapped, flags: &mut u32| {
            code(WSARecv(
                own,
                buffers.as_ptr(),
                2,
                null_mut(),
                flags,
                operation,
                None,
            ))
        };
        println!("recibir: {}", read(&mut operation, &mut flags));
        println!("aún no: {:?}", result(own, &operation, 0));
        println!("suceso: {:#x}", WaitForSingleObject(event, 0));
        client.write_all(b"repartido").unwrap();
        println!("suceso: {:#x}", WaitForSingleObject(event, 5000));
        println!("recibido: {:?}", result(own, &operation, 0));
        println!("partes: {} {}", text(&a), text(&b[..6]));

        // With no room, it notifies that there is something without taking it.
        let mut nothing = Overlapped::default();
        let empty = Buffer {
            size: 0,
            data: null_mut(),
        };
        let started = code(WSARecv(
            own,
            &empty,
            1,
            null_mut(),
            &mut flags,
            &mut nothing,
            None,
        ));
        client.write_all(b"queda").unwrap();
        println!("sin sitio: {started} {:?}", result(own, &nothing, 1));
        let mut rest = [0; 5];
        (&server).read_exact(&mut rest).unwrap();
        println!("sigue: {}", text(&rest));

        // Anularla.
        println!("recibir: {}", read(&mut operation, &mut flags));
        println!("anular: {}", CancelIoEx(own, &operation));
        println!("anulada: {:?}", result(own, &operation, 1));
        let again = CancelIoEx(own, &operation);
        println!("nada que anular: {again} {}", GetLastError());

        // The goodbye is receiving zero bytes.
        println!("recibir: {}", read(&mut operation, &mut flags));
        client.shutdown(Shutdown::Write).unwrap();
        println!("despedida: {:?}", result(own, &operation, 1));

        // And a message, with who sends it.
        let one = UdpSocket::bind((HERE, 0)).unwrap();
        let other = UdpSocket::bind((HERE, 0)).unwrap();
        let raw = other.as_raw_socket();
        let mut from = Address::default();
        let mut size = SIZE;
        let mut data = [0; 6];
        let buffer = Buffer::new(&mut data);
        for message in ["corto", "alargado"] {
            let started = code(WSARecvFrom(
                raw,
                &buffer,
                1,
                null_mut(),
                &mut flags,
                &mut from,
                &mut size,
                &mut operation,
                None,
            ));
            one.send_to(message.as_bytes(), other.local_addr().unwrap())
                .unwrap();
            let (error, count, _) = result(raw, &operation, 1);
            let is_same = u16::from_be(from.port) == one.local_addr().unwrap().port();
            println!(
                "mensaje: {started} {error} {count} {is_same} {size} {}",
                text(&data)
            );
        }
        CloseHandle(event);
    }
}

/// The ones that have finished: event, error, bytes and options.
static ENDED: Mutex<Vec<(u64, u32, u32, u32)>> = Mutex::new(Vec::new());

unsafe extern "system" fn ended(error: u32, count: u32, operation: *mut Overlapped, flags: u32) {
    let event = unsafe { (*operation).event };
    ENDED.lock().unwrap().push((event, error, count, flags));
}

unsafe fn by_routine() {
    unsafe {
        let (client, server) = pair();
        let (from, to) = (client.as_raw_socket(), server.as_raw_socket());
        let mut data = [0; 16];
        let mut sent = *b"con llamada";
        // With a function, the event belongs to the program.
        let [mut receiving, mut sending] = [71, 72].map(|event| Overlapped {
            event,
            ..Overlapped::default()
        });
        let buffer = Buffer::new(&mut data);
        let mut flags = 0;
        let routine = Some(ended as Completed);
        let started = WSARecv(
            to,
            &buffer,
            1,
            null_mut(),
            &mut flags,
            &mut receiving,
            routine,
        );
        println!("con función: {}", code(started));
        println!("sin atender: {}", SleepEx(20, 0));
        let buffer = Buffer::new(&mut sent);
        WSASend(from, &buffer, 1, null_mut(), 0, &mut sending, routine);
        while ENDED.lock().unwrap().len() < 2 {
            SleepEx(5000, 1);
        }
        // Either of the two can finish first.
        let mut ended = ENDED.lock().unwrap().clone();
        ended.sort();
        println!("acaban: {ended:?}");
        println!("datos: {}", text(&data[..11]));
    }
}

type AcceptEx =
    unsafe extern "system" fn(u64, u64, *mut u8, u32, u32, u32, *mut u32, *mut Overlapped) -> i32;
type AcceptAddresses = unsafe extern "system" fn(
    *mut u8,
    u32,
    u32,
    u32,
    *mut *const Address,
    *mut i32,
    *mut *const Address,
    *mut i32,
);
type ConnectEx = unsafe extern "system" fn(
    u64,
    *const Address,
    i32,
    *const u8,
    u32,
    *mut u32,
    *mut Overlapped,
) -> i32;
type DisconnectEx = unsafe extern "system" fn(u64, *mut Overlapped, u32, u32) -> i32;

const ACCEPT_EX: [u32; 4] = [0xB536_7DF1, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F];
const ADDRESSES: [u32; 4] = [0xB536_7DF2, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F];
const CONNECT_EX: [u32; 4] = [0x25A2_07B9, 0x4660_DDF3, 0xE576_E98E, 0x3E06_748C];
const DISCONNECT_EX: [u32; 4] = [0x7FDA_2E11, 0x436F_8630, 0x36F5_31A0, 0x57C1_EEA6];
const RECEIVE_MESSAGE: [u32; 4] = [0xF689_D7C8, 0x436B_6F1F, 0x4FE5_538A, 0x22C3_51E3];
const SEND_MESSAGE: [u32; 4] = [0xA441_E712, 0x43CA_754F, 0xEE0D_A784, 0x6D60_CF44];

/// One of the functions that `ws2_32` does not export, or the error.
unsafe fn extension(socket: u64, id: [u32; 4]) -> Result<u64, i32> {
    const GET: u32 = 0xC800_0006;
    let (mut address, mut size) = (0, 0);
    let nothing = null_mut();
    let result = unsafe { WSAIoctl(socket, GET, &id, 16, &mut address, 8, &mut size, nothing, 0) };
    match code(result) {
        0 => Ok(address),
        error => Err(error),
    }
}

/// The next notification: error, bytes, key and which operation.
unsafe fn next(port: u64, operations: &[*const Overlapped]) -> (u32, u32, u64, Option<usize>) {
    unsafe {
        let (mut count, mut key, mut operation) = (0, 0, null_mut());
        let ok = GetQueuedCompletionStatus(port, &mut count, &mut key, &mut operation, 5000);
        let error = if ok == 0 { GetLastError() } else { 0 };
        let which = operations
            .iter()
            .position(|&other| other == operation.cast_const());
        (error, count, key, which)
    }
}

/// A server and a client with a port, like those that serve many at once.
unsafe fn by_port() {
    unsafe {
        const ROOM: u32 = SIZE as u32 + 16;
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let address = Address::new([127, 0, 0, 1], listener.local_addr().unwrap().port());
        let own = listener.as_raw_socket();
        for id in [RECEIVE_MESSAGE, SEND_MESSAGE] {
            println!(
                "mensajes: {:?}",
                extension(own, id).map(|function| function != 0)
            );
        }
        println!("no existe: {:?}", extension(own, [1, 2, 3, 4]));
        let accept_ex: AcceptEx = std::mem::transmute(extension(own, ACCEPT_EX).unwrap());
        let addresses: AcceptAddresses = std::mem::transmute(extension(own, ADDRESSES).unwrap());
        let connect_ex: ConnectEx = std::mem::transmute(extension(own, CONNECT_EX).unwrap());
        let disconnect: DisconnectEx = std::mem::transmute(extension(own, DISCONNECT_EX).unwrap());

        let port = CreateIoCompletionPort(NONE, 0, 0, 0);
        CreateIoCompletionPort(own, port, 1, 0);
        let (server, client) = (socket(2, 1, 6), socket(2, 1, 6));
        CreateIoCompletionPort(server, port, 2, 0);
        CreateIoCompletionPort(client, port, 3, 0);
        let mut accepting = Overlapped::default();
        let mut connecting = Overlapped::default();
        let mut output = [0u8; 96];
        let mut count = 0;
        let ok = accept_ex(
            own,
            server,
            output.as_mut_ptr(),
            8,
            ROOM,
            ROOM,
            &mut count,
            &mut accepting,
        );
        println!("aceptar: {ok} {}", WSAGetLastError());
        let hello = b"saludo";
        let ok = connect_ex(
            client,
            &address,
            SIZE,
            hello.as_ptr(),
            6,
            null_mut(),
            &mut connecting,
        );
        println!("sin puerto propio: {ok} {}", WSAGetLastError());
        bind(client, &Address::new([127, 0, 0, 1], 0), SIZE);
        let ok = connect_ex(
            client,
            &address,
            SIZE,
            hello.as_ptr(),
            6,
            null_mut(),
            &mut connecting,
        );
        println!("conectar: {ok} {}", WSAGetLastError());
        let operations = [&raw const accepting, &raw const connecting];
        let mut seen = [next(port, &operations), next(port, &operations)];
        seen.sort_by_key(|one| one.2);
        println!("avisos: {seen:?}");
        println!("con los datos: {}", text(&output[..6]));
        let (mut local, mut remote) = (null(), null());
        let (mut one, mut other) = (0, 0);
        addresses(
            output.as_mut_ptr(),
            8,
            ROOM,
            ROOM,
            &mut local,
            &mut one,
            &mut remote,
            &mut other,
        );
        println!(
            "direcciones: {} {:?} {one} {other}",
            (*local).port == address.port,
            (*remote).address
        );

        // Receive and reply.
        let mut data = [0; 16];
        let mut receiving = Overlapped::default();
        let mut sending = Overlapped::default();
        let mut flags = 0;
        let into = Buffer::new(&mut data);
        let result = WSARecv(
            client,
            &into,
            1,
            null_mut(),
            &mut flags,
            &mut receiving,
            None,
        );
        println!("recibir: {}", code(result));
        let mut answer = *b"respuesta";
        let from = Buffer::new(&mut answer);
        WSASend(server, &from, 1, null_mut(), 0, &mut sending, None);
        let operations = [&raw const receiving, &raw const sending];
        let mut seen = [next(port, &operations), next(port, &operations)];
        seen.sort_by_key(|one| one.2);
        println!("avisos: {seen:?} {}", text(&data[..9]));

        // One says goodbye, and the other notices.
        let result = WSARecv(
            client,
            &into,
            1,
            null_mut(),
            &mut flags,
            &mut receiving,
            None,
        );
        println!("recibir: {}", code(result));
        println!("despedirse: {}", disconnect(server, null_mut(), 0, 0));
        println!("aviso: {:?}", next(port, &operations));
        // With the extra bit, the port is not notified.
        let event = CreateEventW(0, 1, 0, 0);
        sending.event = event | 1;
        WSASend(client, &from, 1, null_mut(), 0, &mut sending, None);
        println!("solo el suceso: {}", WaitForSingleObject(event, 5000));
        let mut nothing = (0, 0, null_mut());
        let ok =
            GetQueuedCompletionStatus(port, &mut nothing.0, &mut nothing.1, &mut nothing.2, 50);
        println!("nada en el puerto: {ok} {}", GetLastError());

        // Closing it cancels whatever is pending.
        let spare = socket(2, 1, 6);
        accepting = Overlapped::default();
        accept_ex(
            own,
            spare,
            output.as_mut_ptr(),
            0,
            ROOM,
            ROOM,
            &mut count,
            &mut accepting,
        );
        closesocket(listener.into_raw_socket());
        println!("al cerrar: {:?}", next(port, &[&raw const accepting]));

        // Nobody is listening there any more.
        let lost = socket(2, 1, 6);
        bind(lost, &Address::new([127, 0, 0, 1], 0), SIZE);
        CreateIoCompletionPort(lost, port, 4, 0);
        connect_ex(lost, &address, SIZE, null(), 0, null_mut(), &mut connecting);
        println!("sin nadie: {:?}", next(port, &[&raw const connecting]));
        for socket in [server, client, spare, lost] {
            closesocket(socket);
        }
        CloseHandle(event);
        CloseHandle(port);
    }
}

/// A socket is also a file.
unsafe fn as_file() {
    unsafe {
        let (client, server) = pair();
        let event = CreateEventW(0, 1, 0, 0);
        let mut data = [0; 16];
        let mut reading = Overlapped {
            event,
            ..Overlapped::default()
        };
        let own = server.as_raw_socket();
        let ok = ReadFile(own, data.as_mut_ptr(), 16, null_mut(), &mut reading);
        println!("leer: {ok} {}", GetLastError());
        let mut writing = Overlapped::default();
        WriteFile(
            client.as_raw_socket(),
            b"archivo".as_ptr(),
            7,
            null_mut(),
            &mut writing,
        );
        println!("escrito: {:?}", result(client.as_raw_socket(), &writing, 1));
        println!("leído: {:?} {}", result(own, &reading, 1), text(&data[..7]));
        CloseHandle(event);
        // `std` recoge uno hecho a mano.
        let raw = server.into_raw_socket();
        let mut server = TcpStream::from_raw_socket(raw);
        drop(client);
        let last = server.read(&mut data).map_err(|error| error.kind());
        println!(
            "final: {last:?} {}",
            last == Err(ErrorKind::ConnectionReset)
        );
    }
}
