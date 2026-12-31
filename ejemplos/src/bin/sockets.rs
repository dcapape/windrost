//! Waits on sockets asking the `\Device\Afd` driver for them, as `mio` does and, with it,
//! everything that uses `tokio`. It must give the same on Windows and on windrost.
//!
//! It talks to a server that is this same program: `sockets.exe server` writes its port and waits
//! until its input is closed.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::windows::io::{AsRawSocket, FromRawSocket};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;
use std::{ptr, thread};

type Handle = usize;

const RECEIVE: u32 = 0x1;
const SEND: u32 = 0x4;
const DISCONNECT: u32 = 0x8;
const ABORT: u32 = 0x10;
const LOCAL_CLOSE: u32 = 0x20;
const ACCEPT: u32 = 0x80;
const CONNECT_FAIL: u32 = 0x100;
const EVENTS: [(u32, &str); 9] = [
    (RECEIVE, "leer"),
    (0x2, "urgente"),
    (SEND, "enviar"),
    (DISCONNECT, "despedida"),
    (ABORT, "corte"),
    (LOCAL_CLOSE, "cerrado"),
    (0x40, "conectado"),
    (ACCEPT, "aceptar"),
    (CONNECT_FAIL, "sin conexión"),
];
/// What `mio` asks for to read and to write.
const READABLE: u32 = RECEIVE | DISCONNECT | ACCEPT | ABORT | CONNECT_FAIL | LOCAL_CLOSE;
const WRITABLE: u32 = SEND | ABORT | CONNECT_FAIL | LOCAL_CLOSE;

const IOCTL_AFD_POLL: u32 = 0x12024;
const PENDING: u32 = 0x103;
const KEY: usize = 6;
const NEVER: i64 = i64::MAX;

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: Handle,
    name: *const UnicodeString,
    attributes: u32,
    security: [usize; 2],
}

#[repr(C)]
#[derive(Default)]
struct IoStatus {
    status: usize,
    information: usize,
}

/// `AFD_POLL_INFO` with a single socket.
#[repr(C)]
#[derive(Default)]
struct PollInfo {
    timeout: i64,
    count: u32,
    exclusive: u32,
    socket: Handle,
    events: u32,
    status: u32,
}

#[repr(C)]
#[derive(Default)]
struct Entry {
    key: usize,
    context: usize,
    internal: usize,
    transferred: u32,
}

#[repr(C)]
struct Address {
    family: u16,
    port: [u8; 2],
    address: [u8; 4],
    zero: [u8; 8],
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut Handle,
        access: u32,
        attributes: *const ObjectAttributes,
        io: *mut IoStatus,
        allocation: usize,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        extended: usize,
        extended_length: u32,
    ) -> u32;
    fn NtDeviceIoControlFile(
        file: Handle,
        event: Handle,
        routine: usize,
        context: usize,
        io: *mut IoStatus,
        code: u32,
        input: *const PollInfo,
        input_size: u32,
        output: *mut PollInfo,
        output_size: u32,
    ) -> u32;
    fn NtCancelIoFileEx(file: Handle, operation: *const IoStatus, io: *mut IoStatus) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: usize, manual: i32, signaled: i32, name: usize) -> Handle;
    fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
    fn GetQueuedCompletionStatusEx(
        port: Handle,
        entries: *mut Entry,
        count: u32,
        removed: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
    fn SetFileCompletionNotificationModes(file: Handle, flags: u8) -> i32;
    fn WaitForSingleObject(object: Handle, ms: u32) -> u32;
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAGetLastError() -> i32;
    fn WSASocketW(
        family: i32,
        kind: i32,
        protocol: i32,
        information: usize,
        group: u32,
        flags: u32,
    ) -> usize;
    fn WSAIoctl(
        socket: usize,
        code: u32,
        input: usize,
        input_size: u32,
        output: *mut usize,
        output_size: u32,
        written: *mut u32,
        overlapped: usize,
        routine: usize,
    ) -> i32;
    fn connect(socket: usize, address: *const Address, length: i32) -> i32;
}

/// The open driver and the port it notifies on.
struct Afd {
    handle: Handle,
    port: Handle,
}

/// A wait. The kernel writes to it until it finishes.
#[derive(Default)]
struct Poll {
    io: IoStatus,
    info: PollInfo,
}

fn names(events: u32) -> String {
    let names = EVENTS.iter().filter(|(bit, _)| events & bit != 0);
    let names: Vec<_> = names.map(|(_, name)| *name).collect();
    match names.is_empty() {
        true => "nada".into(),
        false => names.join(" y "),
    }
}

impl Afd {
    fn open(name: &str) -> Result<Self, u32> {
        let name: Vec<u16> = name.encode_utf16().collect();
        let length = 2 * name.len() as u16;
        let name = UnicodeString {
            length,
            maximum: length,
            buffer: name.as_ptr(),
        };
        let attributes = ObjectAttributes {
            length: size_of::<ObjectAttributes>() as u32,
            root: 0,
            name: &name,
            attributes: 0,
            security: [0; 2],
        };
        const SYNCHRONIZE: u32 = 0x10_0000;
        const SHARE: u32 = 3;
        const OPEN: u32 = 1;
        let (mut handle, mut io) = (0, IoStatus::default());
        // SAFETY: the pointers are valid during each call.
        unsafe {
            let status = NtCreateFile(
                &mut handle,
                SYNCHRONIZE,
                &attributes,
                &mut io,
                0,
                0,
                SHARE,
                OPEN,
                0,
                0,
                0,
            );
            if status != 0 {
                return Err(status);
            }
            let port = CreateIoCompletionPort(usize::MAX, 0, 0, 0);
            let bound = CreateIoCompletionPort(handle, port, KEY, 0) == port;
            let modes = SetFileCompletionNotificationModes(handle, 2);
            println!("abierto: unido {bound}, modos {modes}");
            Ok(Self { handle, port })
        }
    }

    /// Requests the wait. It gives an error only if it is neither in progress nor already finished.
    fn start(&self, poll: &mut Poll, socket: Handle, events: u32, timeout: i64) -> Result<(), u32> {
        poll.info = PollInfo {
            timeout,
            count: 1,
            exclusive: 0,
            socket,
            events,
            status: 0,
        };
        self.control(poll, IOCTL_AFD_POLL, size_of::<PollInfo>())
    }

    fn control(&self, poll: &mut Poll, code: u32, size: usize) -> Result<(), u32> {
        poll.io.status = PENDING as usize;
        let info = &raw mut poll.info;
        // SAFETY: the caller does not release the wait until its notification is collected.
        let status = unsafe {
            NtDeviceIoControlFile(
                self.handle,
                0,
                0,
                &raw const *poll as usize,
                &mut poll.io,
                code,
                info,
                size as u32,
                info,
                size as u32,
            )
        };
        match status {
            0 | PENDING => Ok(()),
            error => Err(error),
        }
    }

    /// What the next notification brings, if it arrives in time.
    fn next(&self, poll: &Poll, ms: u32) -> String {
        let (mut entry, mut removed) = (Entry::default(), 0);
        // SAFETY: the pointers are valid during the call.
        let any =
            unsafe { GetQueuedCompletionStatusEx(self.port, &mut entry, 1, &mut removed, ms, 0) };
        if any == 0 {
            return "ningún aviso".into();
        }
        if entry.key != KEY || entry.context != &raw const *poll as usize {
            return "un aviso que no es suyo".into();
        }
        // SAFETY: the kernel has finished with it, but the compiler does not know that.
        let Poll { io, info } = unsafe { ptr::from_ref(poll).read_volatile() };
        if io.status != 0 {
            return format!("estado {:#x}", io.status as u32);
        }
        let events = match info.count {
            0 => "ninguno".into(),
            _ => names(info.events),
        };
        format!("{events}, {:#x}, {} bytes", info.status, io.information)
    }

    fn poll(&self, socket: &impl AsRawSocket, events: u32, timeout: i64) -> String {
        let mut poll = Poll::default();
        let socket = socket.as_raw_socket() as Handle;
        match self.start(&mut poll, socket, events, timeout) {
            Ok(()) => self.next(&poll, 20_000),
            Err(error) => format!("error {error:#x}"),
        }
    }

    fn cancel(&self, poll: &Poll) -> u32 {
        let mut io = IoStatus::default();
        // SAFETY: the kernel only compares the address of the wait.
        unsafe { NtCancelIoFileEx(self.handle, &poll.io, &mut io) }
    }
}

/// Starts connecting without waiting, like `mio`, and says what `connect` has answered.
fn start_connecting(to: SocketAddrV4) -> (TcpStream, i32) {
    const FLAGS: u32 = 0x81;
    let address = Address {
        family: 2,
        port: to.port().to_be_bytes(),
        address: to.ip().octets(),
        zero: [0; 8],
    };
    let length = size_of::<Address>() as i32;
    // SAFETY: the socket is new and the pointers are valid during each call.
    unsafe {
        let stream = TcpStream::from_raw_socket(WSASocketW(2, 1, 0, 0, 0, FLAGS) as u64);
        stream.set_nonblocking(true).unwrap();
        let result = connect(stream.as_raw_socket() as usize, &address, length);
        let error = if result == 0 { 0 } else { WSAGetLastError() };
        (stream, error)
    }
}

/// Connects and asks the server to do something.
fn ask(afd: &Afd, server: SocketAddrV4, order: &[u8]) -> TcpStream {
    let (mut stream, _) = start_connecting(server);
    afd.poll(&stream, WRITABLE, NEVER);
    stream.write_all(order).unwrap();
    stream
}

fn outcome(result: std::io::Result<usize>) -> String {
    match result {
        Ok(count) => format!("{count} bytes"),
        Err(error) => format!("error {}", error.raw_os_error().unwrap_or_default()),
    }
}

fn datagrams(afd: &Afd, server: SocketAddrV4) {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    socket.set_nonblocking(true).unwrap();
    println!("UDP: {}", afd.poll(&socket, READABLE | WRITABLE, NEVER));
    println!("sin plazo: {}", afd.poll(&socket, READABLE, 0));
    println!("con plazo: {}", afd.poll(&socket, READABLE, -300_000));
    let mut poll = Poll::default();
    let handle = socket.as_raw_socket() as Handle;
    afd.start(&mut poll, handle, READABLE, NEVER).unwrap();
    println!("sin mensajes: {}", afd.next(&poll, 50));
    println!("enviado: {}", outcome(socket.send_to(b"hola", server)));
    println!("un mensaje: {}", afd.next(&poll, 20_000));
    let mut buffer = [0; 16];
    println!("leído: {}", outcome(socket.recv(&mut buffer)));
    println!("otro: {}", outcome(socket.recv(&mut buffer)));
}

fn connections(afd: &Afd, server: SocketAddrV4) {
    let (mut stream, error) = start_connecting(server);
    println!("conectar: {error}");
    println!("conectado: {}", afd.poll(&stream, WRITABLE, NEVER));
    println!("error: {:?}", stream.take_error().unwrap());
    println!(
        "con quién: {}",
        stream.peer_addr().unwrap() == server.into()
    );
    let mut buffer = [0; 16];
    println!("sin datos: {}", outcome(stream.read(&mut buffer)));

    let handle = stream.as_raw_socket() as Handle;
    let mut base = 0;
    // SAFETY: the pointers are valid during the call.
    let result = unsafe {
        const SIO_BASE_HANDLE: u32 = 0x4800_0022;
        WSAIoctl(handle, SIO_BASE_HANDLE, 0, 0, &mut base, 8, &mut 0, 0, 0)
    };
    println!("socket de base: {result} {}", base == handle);

    let mut poll = Poll::default();
    afd.start(&mut poll, handle, READABLE, NEVER).unwrap();
    println!("esperando: {}", afd.next(&poll, 50));
    stream.write_all(b"eco").unwrap();
    println!("contesta: {}", afd.next(&poll, 20_000));
    // Without reading it, it notifies again.
    println!("otra vez: {}", afd.poll(&stream, READABLE, NEVER));
    println!("las dos: {}", afd.poll(&stream, READABLE | WRITABLE, NEVER));
    println!("leído: {}", outcome(stream.read(&mut buffer)));

    // `mio` cancels the wait to change what it asks for.
    afd.start(&mut poll, handle, READABLE, NEVER).unwrap();
    println!("anular: {:#x}", afd.cancel(&poll));
    println!("anulada: {}", afd.next(&poll, 20_000));
    println!("ya no está: {:#x}", afd.cancel(&poll));
    println!("ni avisa: {}", afd.next(&poll, 50));

    // Closes the socket with the wait in progress.
    afd.start(&mut poll, handle, READABLE, NEVER).unwrap();
    drop(stream);
    println!("cerrar: {}", afd.next(&poll, 20_000));
    let result = afd.start(&mut poll, handle, READABLE, NEVER);
    println!("ya cerrado: {result:x?}");
}

fn endings(afd: &Afd, server: SocketAddrV4) {
    let mut buffer = [0; 16];
    let mut stream = ask(afd, server, b"acaba");
    println!("se despide: {}", afd.poll(&stream, DISCONNECT, NEVER));
    println!("y queda: {}", afd.poll(&stream, READABLE | WRITABLE, NEVER));
    println!("fin: {}", outcome(stream.read(&mut buffer)));

    let mut stream = ask(afd, server, b"corta");
    println!("corta: {}", afd.poll(&stream, READABLE, NEVER));
    println!("fin: {}", outcome(stream.read(&mut buffer)));

    // Nobody listens on port 1.
    let (stream, error) = start_connecting(SocketAddrV4::new(*server.ip(), 1));
    println!("a nadie: {error}");
    println!("rechazo: {}", afd.poll(&stream, WRITABLE, NEVER));
    let error = stream.take_error().unwrap();
    println!("error: {:?}", error.and_then(|error| error.raw_os_error()));
}

/// Fills what fits without the other side reading.
fn full(afd: &Afd, server: SocketAddrV4) {
    let mut stream = ask(afd, server, b"para");
    let data = vec![7; 64 * 1024];
    let mut poll = Poll::default();
    let handle = stream.as_raw_socket() as Handle;
    loop {
        match stream.write(&data) {
            Ok(_) => continue,
            Err(error) => assert_eq!(error.kind(), ErrorKind::WouldBlock),
        }
        afd.start(&mut poll, handle, WRITABLE, NEVER).unwrap();
        // Really full when a while goes by without room.
        if afd.next(&poll, 500) == "ningún aviso" {
            break;
        }
    }
    println!("lleno: {}", afd.poll_state(&poll));
    ask(afd, server, b"sigue");
    println!("con sitio: {}", afd.next(&poll, 20_000));
}

impl Afd {
    fn poll_state(&self, poll: &Poll) -> &'static str {
        // SAFETY: the kernel can change it at any time.
        match unsafe { (&raw const poll.io.status).read_volatile() } as u32 {
            PENDING => "en marcha",
            _ => "terminada",
        }
    }
}

fn mistakes(afd: &Afd) {
    let mut poll = Poll::default();
    println!(
        "sin socket: {:x?}",
        afd.start(&mut poll, 0x7FF0, READABLE, NEVER)
    );
    // SAFETY: with no name or permissions, everything is optional.
    let event = unsafe { CreateEventW(0, 1, 0, 0) };
    println!(
        "un suceso: {:x?}",
        afd.start(&mut poll, event, READABLE, NEVER)
    );
    let result = afd.control(&mut poll, IOCTL_AFD_POLL, 8);
    println!("incompleta: {result:x?}");
    let missing = Afd::open(r"\Device\NoExiste").map(|_| ());
    println!("otro controlador: {missing:x?}");

    // It also signals an event.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    poll.info = PollInfo {
        timeout: NEVER,
        count: 1,
        exclusive: 0,
        socket: socket.as_raw_socket() as Handle,
        events: SEND,
        status: 0,
    };
    let info = &raw mut poll.info;
    let size = size_of::<PollInfo>() as u32;
    // SAFETY: it is waited for before being released.
    unsafe {
        let io = &mut poll.io;
        NtDeviceIoControlFile(
            afd.handle,
            event,
            0,
            0,
            io,
            IOCTL_AFD_POLL,
            info,
            size,
            info,
            size,
        );
        println!("con suceso: {}", WaitForSingleObject(event, 5000));
        println!("y sin aviso: {}", afd.next(&poll, 50));
        CloseHandle(event);
    }
}

fn client(server: SocketAddrV4) {
    let afd = Afd::open(r"\Device\Afd\Prueba").unwrap();
    datagrams(&afd, server);
    connections(&afd, server);
    endings(&afd, server);
    full(&afd, server);
    mistakes(&afd);

    // Closes the driver with a wait in progress.
    let stream = ask(&afd, server, b"");
    let mut poll = Poll::default();
    let handle = stream.as_raw_socket() as Handle;
    afd.start(&mut poll, handle, READABLE, NEVER).unwrap();
    // SAFETY: nobody else uses it.
    unsafe { CloseHandle(afd.handle) };
    println!("sin controlador: {}", afd.next(&poll, 20_000));

    // And the process ends with another.
    let afd = Afd::open(r"\Device\Afd").unwrap();
    let poll = Box::leak(Box::default());
    afd.start(poll, handle, READABLE, NEVER).unwrap();
    println!("fin");
    std::process::exit(3);
}

static RESUMED: AtomicBool = AtomicBool::new(false);

/// Does what it is asked over a connection.
fn serve(mut stream: TcpStream) -> std::io::Result<()> {
    let mut order = [0; 1];
    if stream.read(&mut order)? == 0 {
        return Ok(());
    }
    match order[0] {
        b'e' => {
            stream.write_all(b"eco")?;
            std::io::copy(&mut stream, &mut std::io::sink())?;
        }
        b'a' => {
            // Anything left unread would turn the goodbye into a reset.
            stream.set_read_timeout(Some(Duration::from_millis(200)))?;
            let _ = std::io::copy(&mut stream, &mut std::io::sink());
        }
        b'c' => thread::sleep(Duration::from_millis(200)),
        b'p' => {
            while !RESUMED.load(SeqCst) {
                thread::sleep(Duration::from_millis(10));
            }
            std::io::copy(&mut stream, &mut std::io::sink())?;
        }
        _ => {
            RESUMED.store(true, SeqCst);
            thread::sleep(Duration::from_millis(500));
            RESUMED.store(false, SeqCst);
        }
    }
    Ok(())
}

fn server() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let datagrams = UdpSocket::bind(address).unwrap();
    println!("{}", address.port());
    thread::spawn(move || {
        let mut buffer = [0; 64];
        loop {
            if let Ok((count, from)) = datagrams.recv_from(&mut buffer) {
                let _ = datagrams.send_to(&buffer[..count], from);
            }
        }
    });
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(|| serve(stream));
        }
    });
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("server") => server(),
        Some(address) => client(address.parse().expect("dirección y puerto")),
        None => println!("Uso: sockets.exe server | <dirección>:<puerto del servidor>"),
    }
}
