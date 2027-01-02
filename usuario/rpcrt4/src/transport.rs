//! How the messages get to the other side: pipes, for other programs and for other computers, and
//! TCP. In Windows those of the same computer go through an ALPC port; here, through a pipe whose
//! name starts with `RPC Control`, as the folder of those ports.

use crate::error;
use crate::system::{CloseHandle, GetLastError, Result, function, wide};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::mem::transmute;
use rpc::pdu::{HEADER, Header};
use rpc::tower::Protocol;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        flags: u32,
        like: u64,
    ) -> u64;
    fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn WaitNamedPipeW(name: *const u16, ms: u32) -> i32;
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        most: u32,
        outgoing: u32,
        incoming: u32,
        timeout: u32,
        security: u64,
    ) -> u64;
    fn ConnectNamedPipe(pipe: u64, overlapped: u64) -> i32;
    fn GetNamedPipeClientProcessId(pipe: u64, id: *mut u32) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ImpersonateNamedPipeClient(pipe: u64) -> i32;
}

const INVALID: u64 = u64::MAX;

/// The functions of `ws2_32.dll`, which is only loaded if somebody uses TCP.
pub struct Sockets {
    socket: unsafe extern "system" fn(i32, i32, i32) -> u64,
    connect: unsafe extern "system" fn(u64, *const Address, i32) -> i32,
    bind: unsafe extern "system" fn(u64, *const Address, i32) -> i32,
    listen: unsafe extern "system" fn(u64, i32) -> i32,
    accept: unsafe extern "system" fn(u64, u64, u64) -> u64,
    name: unsafe extern "system" fn(u64, *mut Address, *mut i32) -> i32,
    send: unsafe extern "system" fn(u64, *const u8, i32, i32) -> i32,
    receive: unsafe extern "system" fn(u64, *mut u8, i32, i32) -> i32,
    close: unsafe extern "system" fn(u64) -> i32,
    option: unsafe extern "system" fn(u64, i32, i32, *const u32, i32) -> i32,
    find: unsafe extern "system" fn(*const u16, *const u16, *const Info, *mut *mut Info) -> i32,
    free: unsafe extern "system" fn(*mut Info),
}

/// `SOCKADDR_IN`
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Address {
    family: u16,
    port: [u8; 2],
    address: [u8; 4],
    rest: [u8; 8],
}

/// `ADDRINFOW`
#[repr(C)]
struct Info {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    size: usize,
    name: u64,
    address: *const Address,
    next: *mut Info,
}

const IPV4: u16 = 2;
const STREAM: i32 = 1;
const TCP: i32 = 6;

fn sockets() -> Result<&'static Sockets> {
    static KNOWN: Lock<Option<&'static Sockets>> = Lock::new(None);
    let mut known = KNOWN.lock();
    if let Some(known) = *known {
        return Ok(known);
    }
    let find = |name: &str| function("ws2_32.dll\0", name).ok_or(error::PROTSEQ_NOT_SUPPORTED);
    // SAFETY: each one is of the type that it says, and `start` has room for its answer.
    let all = unsafe {
        type Start = unsafe extern "system" fn(u16, *mut [u64; 64]) -> i32;
        let start: Start = transmute(find("WSAStartup\0")?);
        if start(0x202, &mut [0; 64]) != 0 {
            return Err(error::PROTSEQ_NOT_SUPPORTED);
        }
        Sockets {
            socket: transmute::<u64, _>(find("socket\0")?),
            connect: transmute::<u64, _>(find("connect\0")?),
            bind: transmute::<u64, _>(find("bind\0")?),
            listen: transmute::<u64, _>(find("listen\0")?),
            accept: transmute::<u64, _>(find("accept\0")?),
            name: transmute::<u64, _>(find("getsockname\0")?),
            send: transmute::<u64, _>(find("send\0")?),
            receive: transmute::<u64, _>(find("recv\0")?),
            close: transmute::<u64, _>(find("closesocket\0")?),
            option: transmute::<u64, _>(find("setsockopt\0")?),
            find: transmute::<u64, _>(find("GetAddrInfoW\0")?),
            free: transmute::<u64, _>(find("FreeAddrInfoW\0")?),
        }
    };
    let all = alloc::boxed::Box::leak(alloc::boxed::Box::new(all));
    *known = Some(all);
    Ok(all)
}

/// A connection, which is closed when nobody has it.
pub enum Stream {
    Pipe(u64),
    Tcp(&'static Sockets, u64),
}

// SAFETY: what it has can be used from any thread.
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe {
            match self {
                Self::Pipe(pipe) => _ = CloseHandle(*pipe),
                Self::Tcp(sockets, socket) => _ = (sockets.close)(*socket),
            }
        }
    }
}

/// An empty name, and those of this computer.
pub fn is_here(machine: &str) -> bool {
    let machine = machine.trim_start_matches('\\');
    ["", ".", "localhost", "127.0.0.1"].contains(&machine)
        || machine.eq_ignore_ascii_case(comun::COMPUTER)
}

/// The path of the pipe of an endpoint.
fn pipe_path(protocol: Protocol, machine: &str, endpoint: &str) -> Vec<u16> {
    wide(&match protocol {
        Protocol::Local => format!(r"\\.\pipe\RPC Control\{endpoint}"),
        _ => {
            let lower = endpoint.to_ascii_lowercase();
            let name = match lower.starts_with(r"\pipe\") {
                true => &endpoint[6..],
                false => endpoint,
            };
            let machine = match is_here(machine) {
                true => ".",
                false => machine.trim_start_matches('\\'),
            };
            format!(r"\\{machine}\pipe\{name}")
        }
    })
}

impl Stream {
    pub fn connect(protocol: Protocol, machine: &str, endpoint: &str) -> Result<Self> {
        match protocol {
            Protocol::Tcp => Self::connect_tcp(machine, endpoint),
            _ => Self::connect_pipe(&pipe_path(protocol, machine, endpoint)),
        }
    }

    fn connect_pipe(path: &[u16]) -> Result<Self> {
        const READ_WRITE: u32 = 0xC000_0000;
        const OPEN_EXISTING: u32 = 3;
        /// The server can find out who it is and act for them, as in Windows with these calls.
        const IMPERSONATION: u32 = 0x0012_0000;
        const BUSY: u32 = 231;
        const ACCESS_DENIED: u32 = 5;
        const PATIENCE: u32 = 20_000;
        loop {
            // SAFETY: the path ends in a null.
            unsafe {
                let path = path.as_ptr();
                let pipe = CreateFileW(path, READ_WRITE, 0, 0, OPEN_EXISTING, IMPERSONATION, 0);
                if pipe != INVALID {
                    return Ok(Self::Pipe(pipe));
                }
                match GetLastError() {
                    ACCESS_DENIED => return Err(error::ACCESS_DENIED),
                    // The server is between one and the next.
                    BUSY if WaitNamedPipeW(path, PATIENCE) != 0 => {}
                    BUSY => return Err(error::SERVER_TOO_BUSY),
                    _ => return Err(error::SERVER_UNAVAILABLE),
                }
            }
        }
    }

    fn connect_tcp(machine: &str, endpoint: &str) -> Result<Self> {
        let sockets = sockets()?;
        let machine = if machine.is_empty() {
            "127.0.0.1"
        } else {
            machine
        };
        let (machine, port) = (wide(machine), wide(endpoint));
        // SAFETY: they only have numbers and pointers that may be null.
        let mut wanted: Info = unsafe { core::mem::zeroed() };
        (wanted.family, wanted.kind) = (IPV4.into(), STREAM);
        let mut found = core::ptr::null_mut();
        // SAFETY: the texts end in a null, and the list lasts until it is freed.
        unsafe {
            if (sockets.find)(machine.as_ptr(), port.as_ptr(), &wanted, &mut found) != 0 {
                return Err(error::SERVER_UNAVAILABLE);
            }
            let mut result = Err(error::SERVER_UNAVAILABLE);
            let mut at = found.cast_const();
            while let Some(one) = at.as_ref() {
                let stream = Self::socket(sockets)?;
                let Self::Tcp(_, socket) = stream else { break };
                if (sockets.connect)(socket, one.address, one.size as i32) == 0 {
                    result = Ok(stream);
                    break;
                }
                at = one.next;
            }
            (sockets.free)(found);
            result
        }
    }

    fn socket(sockets: &'static Sockets) -> Result<Self> {
        const NO_DELAY: i32 = 1;
        // SAFETY: it has no requirements.
        let socket = unsafe { (sockets.socket)(IPV4.into(), STREAM, TCP) };
        if socket == INVALID {
            return Err(error::OUT_OF_RESOURCES);
        }
        // Each message is waited for.
        // SAFETY: it is a number of four bytes.
        unsafe { (sockets.option)(socket, TCP, NO_DELAY, &1, 4) };
        Ok(Self::Tcp(sockets, socket))
    }

    /// Without saying why it cannot be: it means something else to each one.
    pub fn write(&self, mut data: &[u8]) -> Option<()> {
        while !data.is_empty() {
            let mut done = 0;
            let size = data.len().min(1 << 20) as u32;
            // SAFETY: that is the size of the data.
            unsafe {
                match self {
                    Self::Pipe(pipe) => {
                        if WriteFile(*pipe, data.as_ptr(), size, &mut done, 0) == 0 {
                            return None;
                        }
                    }
                    Self::Tcp(sockets, socket) => {
                        let sent = (sockets.send)(*socket, data.as_ptr(), size as i32, 0);
                        done = u32::try_from(sent).ok()?;
                    }
                }
            }
            data = data.get(done as usize..).filter(|_| done != 0)?;
        }
        Some(())
    }

    fn read(&self, mut target: &mut [u8]) -> Option<()> {
        while !target.is_empty() {
            let mut done = 0;
            let size = target.len() as u32;
            // SAFETY: that is the size of the target.
            unsafe {
                match self {
                    Self::Pipe(pipe) => {
                        if ReadFile(*pipe, target.as_mut_ptr(), size, &mut done, 0) == 0 {
                            return None;
                        }
                    }
                    Self::Tcp(sockets, socket) => {
                        let got = (sockets.receive)(*socket, target.as_mut_ptr(), size as i32, 0);
                        done = u32::try_from(got).ok()?;
                    }
                }
            }
            if done == 0 {
                return None;
            }
            target = target.get_mut(done as usize..)?;
        }
        Some(())
    }

    /// A whole message, without its header.
    pub fn receive(&self) -> Option<(Header, Vec<u8>)> {
        let mut header = [0; HEADER];
        self.read(&mut header)?;
        let header = Header::read(&header).ok()?;
        let mut body = alloc::vec![0; usize::from(header.size) - HEADER];
        self.read(&mut body)?;
        Some((header, body))
    }

    /// The program at the other side, if it can be known.
    pub fn client_process(&self) -> Option<u32> {
        let Self::Pipe(pipe) = self else {
            return None;
        };
        let mut id = 0;
        // SAFETY: it is a pipe.
        (unsafe { GetNamedPipeClientProcessId(*pipe, &mut id) } != 0).then_some(id)
    }

    pub fn impersonate(&self) -> bool {
        match self {
            // SAFETY: it is the end of the server.
            Self::Pipe(pipe) => unsafe { ImpersonateNamedPipeClient(*pipe) != 0 },
            Self::Tcp(..) => false,
        }
    }
}

/// Where a server waits for its clients.
pub enum Listener {
    Pipe(Vec<u16>, Lock<Option<Stream>>),
    Tcp(Stream),
}

const DUPLEX: u32 = 3;
const FIRST: u32 = 0x8_0000;

fn create_pipe(path: &[u16], is_first: bool, security: u64) -> Option<Stream> {
    const REJECT_REMOTE: u32 = 8;
    const UNLIMITED: u32 = 255;
    const ROOM: u32 = 64 * 1024;
    let open = DUPLEX | if is_first { FIRST } else { 0 };
    // SAFETY: the path ends in a null, and the security is what the program has given.
    let pipe = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            open,
            REJECT_REMOTE,
            UNLIMITED,
            ROOM,
            ROOM,
            0,
            security,
        )
    };
    (pipe != INVALID).then_some(Stream::Pipe(pipe))
}

impl Listener {
    /// And its endpoint, which may have been chosen here.
    pub fn open(protocol: Protocol, endpoint: &str) -> Result<(Self, String)> {
        if protocol == Protocol::Tcp {
            return Self::open_tcp(endpoint);
        }
        let path = pipe_path(protocol, "", endpoint);
        // If somebody else has that name, it is not shared with them.
        let first = create_pipe(&path, true, 0).ok_or(error::DUPLICATE_ENDPOINT)?;
        let listener = Self::Pipe(path, Lock::new(Some(first)));
        Ok((listener, endpoint.into()))
    }

    fn open_tcp(endpoint: &str) -> Result<(Self, String)> {
        let port: u16 = match endpoint {
            "" => 0,
            text => text.parse().map_err(|_| error::INVALID_ENDPOINT)?,
        };
        let sockets = sockets()?;
        let stream = Stream::socket(sockets)?;
        let Stream::Tcp(_, socket) = stream else {
            return Err(error::PROTSEQ_NOT_SUPPORTED);
        };
        let mut address = Address {
            family: IPV4,
            port: port.to_be_bytes(),
            ..Address::default()
        };
        let mut size = size_of::<Address>() as i32;
        // SAFETY: those are the sizes.
        unsafe {
            if (sockets.bind)(socket, &address, size) != 0 {
                return Err(error::DUPLICATE_ENDPOINT);
            }
            if (sockets.listen)(socket, i32::MAX) != 0
                || (sockets.name)(socket, &mut address, &mut size) != 0
            {
                return Err(error::CANT_CREATE_ENDPOINT);
            }
        }
        let port = u16::from_be_bytes(address.port);
        Ok((Self::Tcp(stream), format!("{port}")))
    }

    /// Waits for the next client.
    pub fn accept(&self) -> Option<Stream> {
        const ALREADY: u32 = 535;
        match self {
            Self::Tcp(stream) => {
                let Stream::Tcp(sockets, socket) = stream else {
                    return None;
                };
                // SAFETY: where it comes from is not asked.
                let client = unsafe { (sockets.accept)(*socket, 0, 0) };
                (client != INVALID).then_some(Stream::Tcp(sockets, client))
            }
            Self::Pipe(path, ready) => {
                let waiting = ready.lock().take();
                let waiting = waiting.or_else(|| create_pipe(path, false, 0))?;
                let Stream::Pipe(pipe) = waiting else {
                    return None;
                };
                // SAFETY: it is a pipe of a server.
                let is_good =
                    unsafe { ConnectNamedPipe(pipe, 0) != 0 || GetLastError() == ALREADY };
                // There is always one, so that the name is never of somebody else.
                *ready.lock() = create_pipe(path, false, 0);
                is_good.then_some(waiting)
            }
        }
    }
}
