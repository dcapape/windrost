//! The connection to the server: a socket and, if it is HTTPS, the encryption from `secur32.dll`.

use super::{Result, error};
use crate::text::wide;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

crate::lazy::lazy! { c"ws2_32.dll":
    fn WSAStartup(version: u16, data: *mut u8) -> i32;
    fn WSAGetLastError() -> i32;
    fn GetAddrInfoW(name: *const u16, service: *const u16, hints: *const Address, target: *mut *mut Address) -> i32;
    fn FreeAddrInfoW(list: *mut Address);
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn connect(socket: u64, address: *const u8, size: i32) -> i32;
    fn setsockopt(socket: u64, level: i32, option: i32, value: *const u8, size: i32) -> i32;
    fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn recv(socket: u64, target: *mut u8, size: i32, flags: i32) -> i32;
    fn closesocket(socket: u64) -> i32;
}

crate::lazy::lazy! { c"secur32.dll":
    fn AcquireCredentialsHandleW(who: *const u16, package: *const u16, uses: u32, logon: u64, data: *const Wanted, get_key: u64, argument: u64, target: *mut Handle, expires: *mut u64) -> u32;
    fn FreeCredentialsHandle(handle: *mut Handle) -> u32;
    fn InitializeSecurityContextW(credential: *const Handle, old: *const Handle, name: *const u16, wanted: u32, reserved: u32, representation: u32, input: *const Buffers, more: u32, new: *mut Handle, output: *mut Buffers, attributes: *mut u32, expires: *mut u64) -> u32;
    fn DeleteSecurityContext(handle: *mut Handle) -> u32;
    fn EncryptMessage(handle: *const Handle, quality: u32, message: *mut Buffers, number: u32) -> u32;
    fn DecryptMessage(handle: *const Handle, message: *mut Buffers, number: u32, quality: *mut u32) -> u32;
    fn FreeContextBuffer(block: *mut u8) -> u32;
    fn QueryContextAttributesW(handle: *const Handle, attribute: u32, target: *mut u8) -> u32;
}

/// `ADDRINFOW`.
#[repr(C)]
#[derive(Default)]
pub struct Address {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    size: usize,
    name: u64,
    address: u64,
    next: u64,
}

/// `CredHandle` and `CtxtHandle`.
#[repr(C)]
#[derive(Default)]
pub struct Handle([u64; 2]);

/// `SCHANNEL_CRED`.
#[repr(C)]
#[derive(Default)]
pub struct Wanted {
    version: u32,
    others: [u64; 6],
    protocols: u32,
    strengths: [u32; 3],
    flags: u32,
    format: u32,
}

/// `SecBuffer`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Buffer {
    size: u32,
    kind: u32,
    data: *mut u8,
}

/// `SecBufferDesc`.
#[repr(C)]
pub struct Buffers {
    version: u32,
    count: u32,
    list: *mut Buffer,
}

impl Buffers {
    fn new(list: &mut [Buffer]) -> Self {
        Self {
            version: 0,
            count: list.len() as u32,
            list: list.as_mut_ptr(),
        }
    }
}

const EMPTY: u32 = 0;
const DATA: u32 = 1;
const TOKEN: u32 = 2;
const EXTRA: u32 = 5;
const TRAILER: u32 = 6;
const HEADER: u32 = 7;
const INCOMPLETE_MESSAGE: u32 = 0x8009_0318;
const CONTINUE_NEEDED: u32 = 0x0009_0312;
const CONTEXT_EXPIRED: u32 = 0x0009_0317;

struct Socket(u64);

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { closesocket(self.0) };
    }
}

fn network_error() -> u32 {
    const TIMED_OUT: i32 = 10060;
    // SAFETY: it has no requirements.
    match unsafe { WSAGetLastError() } {
        TIMED_OUT => error::TIMEOUT,
        _ => error::CONNECTION_ABORTED,
    }
}

impl Socket {
    fn open(host: &str, port: u16, timeouts: [u32; 3]) -> Result<Self> {
        const VERSION: u16 = 0x202;
        const STREAM: i32 = 1;
        const TCP: i32 = 6;
        const OPTIONS: i32 = 0xFFFF;
        const SEND_TIMEOUT: i32 = 0x1005;
        const RECEIVE_TIMEOUT: i32 = 0x1006;
        // Version 6 addresses go in brackets only in texts.
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let name: Vec<u16> = host.encode_utf16().chain([0]).collect();
        let service: Vec<u16> = alloc::format!("{port}\0").encode_utf16().collect();
        let hints = Address {
            kind: STREAM,
            protocol: TCP,
            ..Address::default()
        };
        // SAFETY: the texts end in a null, and the list is freed when finished.
        unsafe {
            let mut data = [0u8; 512];
            WSAStartup(VERSION, data.as_mut_ptr());
            let mut list = ptr::null_mut();
            if GetAddrInfoW(name.as_ptr(), service.as_ptr(), &hints, &mut list) != 0 {
                return Err(error::NAME_NOT_RESOLVED);
            }
            let mut result = Err(error::CANNOT_CONNECT);
            let mut next: *const Address = list;
            while let Some(address) = next.as_ref() {
                next = address.next as *const Address;
                let made = socket(address.family, STREAM, TCP);
                if made == u64::MAX {
                    continue;
                }
                let made = Self(made);
                for (option, timeout) in [(SEND_TIMEOUT, 1), (RECEIVE_TIMEOUT, 2)] {
                    let timeout = &raw const timeouts[timeout];
                    setsockopt(made.0, OPTIONS, option, timeout.cast(), 4);
                }
                if connect(made.0, address.address as *const u8, address.size as i32) == 0 {
                    result = Ok(made);
                    break;
                }
            }
            FreeAddrInfoW(list);
            result
        }
    }

    fn send(&self, mut data: &[u8]) -> Result {
        while !data.is_empty() {
            let size = data.len().min(1 << 20) as i32;
            // SAFETY: it is told how much it measures.
            match unsafe { send(self.0, data.as_ptr(), size, 0) } {
                ..=0 => return Err(network_error()),
                sent => data = &data[sent as usize..],
            }
        }
        Ok(())
    }

    /// Appends whatever arrives. `false` if nothing more is going to arrive.
    fn receive(&self, target: &mut Vec<u8>) -> Result<bool> {
        const PIECE: usize = 16 * 1024;
        let start = target.len();
        target.resize(start + PIECE, 0);
        // SAFETY: the available room is stated.
        let count = unsafe { recv(self.0, target[start..].as_mut_ptr(), PIECE as i32, 0) };
        target.truncate(start + count.max(0) as usize);
        match count {
            ..0 => Err(network_error()),
            count => Ok(count > 0),
        }
    }
}

struct Secure {
    credential: Handle,
    context: Handle,
    /// What has arrived, still encrypted.
    incoming: Vec<u8>,
}

impl Drop for Secure {
    fn drop(&mut self) {
        // SAFETY: they are its own. Those that never got opened are simply rejected.
        unsafe {
            DeleteSecurityContext(&mut self.context);
            FreeCredentialsHandle(&mut self.credential);
        }
    }
}

pub struct Channel {
    socket: Socket,
    secure: Option<Secure>,
}

/// The certificate error the way this DLL reports it.
fn certificate_error(status: u32) -> u32 {
    match status {
        0x800B_0101 => error::CERTIFICATE_DATE,
        0x800B_010F => error::CERTIFICATE_NAME,
        0x8009_2010 => error::CERTIFICATE_REVOKED,
        _ => error::CERTIFICATE_AUTHORITY,
    }
}

impl Channel {
    /// Not encrypted yet.
    pub fn open(host: &str, port: u16, timeouts: [u32; 3]) -> Result<Self> {
        Ok(Self {
            socket: Socket::open(host, port, timeouts)?,
            secure: None,
        })
    }

    /// Asks the proxy it is connected to, with `request`, to pass on what is sent from now on. If
    /// it does not want to, returns what it has answered.
    pub fn tunnel(&mut self, request: &str) -> Result<Option<Vec<u8>>> {
        const LONGEST: usize = 64 * 1024;
        self.socket.send(request.as_bytes())?;
        let mut answer = Vec::new();
        while !answer.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            if answer.len() > LONGEST || !self.socket.receive(&mut answer)? {
                return Err(error::INVALID_RESPONSE);
            }
        }
        // `HTTP/1.1 200 …`
        let mut words = answer.split(|&byte| byte == b' ');
        let is_open = words.nth(1).is_some_and(|code| code.starts_with(b"2"));
        Ok((!is_open).then_some(answer))
    }

    /// From now on, what is sent is encrypted for that server. `ignored` are the certificate errors
    /// that are forgiven.
    pub fn encrypt(&mut self, host: &str, ignored: u32, checks_revocation: bool) -> Result {
        const OUTGOING: u32 = 2;
        const VERSION: u32 = 4;
        /// The certificate is checked here, where it is known what is forgiven.
        const MANUAL: u32 = 8;
        const ALLOCATE: u32 = 0x100;
        const STREAM: u32 = 0x8000;
        const FAILED: u32 = 0x8000_0000;
        let package: Vec<u16> = "Schannel\0".encode_utf16().collect();
        let name = [&wide(host)[..], &[0]].concat();
        let wanted = Wanted {
            version: VERSION,
            flags: MANUAL,
            ..Wanted::default()
        };
        let mut secure = Secure {
            credential: Handle::default(),
            context: Handle::default(),
            incoming: Vec::new(),
        };
        let mut expires = 0;
        // SAFETY: everything lasts until the end of each call.
        unsafe {
            let status = AcquireCredentialsHandleW(
                ptr::null(),
                package.as_ptr(),
                OUTGOING,
                0,
                &wanted,
                0,
                0,
                &mut secure.credential,
                &mut expires,
            );
            if status != 0 {
                return Err(error::SECURITY_CHANNEL);
            }
            let mut is_first = true;
            loop {
                let mut given = [
                    Buffer {
                        size: secure.incoming.len() as u32,
                        kind: TOKEN,
                        data: secure.incoming.as_mut_ptr(),
                    },
                    Buffer {
                        size: 0,
                        kind: EMPTY,
                        data: ptr::null_mut(),
                    },
                ];
                let mut answer = [Buffer {
                    size: 0,
                    kind: TOKEN,
                    data: ptr::null_mut(),
                }];
                let input = Buffers::new(&mut given);
                let mut output = Buffers::new(&mut answer);
                let mut attributes = 0;
                let old: *const Handle = if is_first {
                    ptr::null()
                } else {
                    &secure.context
                };
                let new: *mut Handle = if is_first {
                    &mut secure.context
                } else {
                    ptr::null_mut()
                };
                let status = InitializeSecurityContextW(
                    &secure.credential,
                    old,
                    name.as_ptr(),
                    ALLOCATE | STREAM,
                    0,
                    0,
                    if is_first { ptr::null() } else { &input },
                    0,
                    new,
                    &mut output,
                    &mut attributes,
                    &mut expires,
                );
                if status & FAILED != 0 && status != INCOMPLETE_MESSAGE {
                    return Err(error::SECURITY_CHANNEL);
                }
                is_first = false;
                if !answer[0].data.is_null() {
                    let data = core::slice::from_raw_parts(answer[0].data, answer[0].size as usize);
                    let sent = self.socket.send(data);
                    FreeContextBuffer(answer[0].data);
                    sent?;
                }
                if status != INCOMPLETE_MESSAGE {
                    let left = match given[1].kind {
                        EXTRA => given[1].size as usize,
                        _ => 0,
                    };
                    secure.incoming.drain(..secure.incoming.len() - left);
                }
                match status {
                    0 => break,
                    CONTINUE_NEEDED if !secure.incoming.is_empty() => {}
                    _ => {
                        if !self.socket.receive(&mut secure.incoming)? {
                            return Err(error::SECURITY_CHANNEL);
                        }
                    }
                }
            }
        }
        let problem = certificate_problem(&secure.context, &name, ignored, checks_revocation);
        if problem != 0 {
            return Err(certificate_error(problem));
        }
        self.secure = Some(secure);
        Ok(())
    }

    pub fn send(&mut self, data: &[u8]) -> Result {
        const LARGEST: usize = 16384;
        const BEFORE: usize = 13;
        const AFTER: usize = 64;
        let Some(secure) = &self.secure else {
            return self.socket.send(data);
        };
        for piece in data.chunks(LARGEST) {
            let mut message = alloc::vec![0u8; BEFORE + piece.len() + AFTER];
            message[BEFORE..BEFORE + piece.len()].copy_from_slice(piece);
            let start = message.as_mut_ptr();
            let part = |kind, at: usize, size: usize| Buffer {
                size: size as u32,
                kind,
                data: start.wrapping_add(at),
            };
            let mut parts = [
                part(HEADER, 0, BEFORE),
                part(DATA, BEFORE, piece.len()),
                part(TRAILER, BEFORE + piece.len(), AFTER),
                part(EMPTY, 0, 0),
            ];
            let mut buffers = Buffers::new(&mut parts);
            // SAFETY: the three slots are inside `message`.
            if unsafe { EncryptMessage(&secure.context, 0, &mut buffers, 0) } != 0 {
                return Err(error::SECURITY_CHANNEL);
            }
            let size: u32 = parts[..3].iter().map(|part| part.size).sum();
            self.socket.send(&message[..size as usize])?;
        }
        Ok(())
    }

    /// Appends whatever arrives. `false` if nothing more is going to arrive.
    pub fn receive(&mut self, target: &mut Vec<u8>) -> Result<bool> {
        let Some(secure) = &mut self.secure else {
            return self.socket.receive(target);
        };
        loop {
            let none = Buffer {
                size: 0,
                kind: EMPTY,
                data: ptr::null_mut(),
            };
            let whole = Buffer {
                size: secure.incoming.len() as u32,
                kind: DATA,
                data: secure.incoming.as_mut_ptr(),
            };
            let mut parts = [whole, none, none, none];
            let mut buffers = Buffers::new(&mut parts);
            // SAFETY: it is decrypted in place.
            let status =
                unsafe { DecryptMessage(&secure.context, &mut buffers, 0, ptr::null_mut()) };
            match status {
                0 => {}
                CONTEXT_EXPIRED => return Ok(false),
                INCOMPLETE_MESSAGE => {
                    if !self.socket.receive(&mut secure.incoming)? {
                        // It was cut off without saying goodbye: whoever checks the size knows.
                        return Ok(false);
                    }
                    continue;
                }
                _ => return Err(error::SECURITY_CHANNEL),
            }
            let before = target.len();
            let mut left = 0;
            for part in &parts {
                match part.kind {
                    // SAFETY: it is inside `incoming`.
                    DATA => target.extend_from_slice(unsafe {
                        core::slice::from_raw_parts(part.data, part.size as usize)
                    }),
                    EXTRA => left = part.size as usize,
                    _ => {}
                }
            }
            secure.incoming.drain(..secure.incoming.len() - left);
            if target.len() > before {
                return Ok(true);
            }
        }
    }
}

crate::lazy::lazy! { c"crypt32.dll":
    fn CertFreeCertificateChain(chain: u64);
    fn CertFreeCertificateContext(certificate: u64) -> i32;
    fn CertGetCertificateChain(engine: u64, certificate: u64, time: u64, more: u64, wanted: *const [u64; 10], flags: u32, reserved: u64, chain: *mut u64) -> i32;
    fn CertVerifyCertificateChainPolicy(policy: usize, chain: u64, parameters: *const [u64; 2], status: *mut [u32; 6]) -> i32;
}

/// Zero if the server's certificate is valid, leaving aside what is forgiven. Not knowing whether it
/// has been revoked always is, as in browsers.
fn certificate_problem(
    context: &Handle,
    name: &[u16],
    ignored: u32,
    checks_revocation: bool,
) -> u32 {
    const CHAIN_EXCEPT_ROOT: u32 = 0x4000_0000;
    const UNKNOWN_REVOCATION: u64 = 0xF00;
    /// How long asking may take, in milliseconds, and where it goes in `CERT_CHAIN_PARA`.
    const PATIENCE: u64 = 5_000;
    const TIMEOUT: usize = 7;
    const REMOTE_CERTIFICATE: u32 = 0x53;
    const TLS_POLICY: usize = 4;
    const NOT_TRUSTED: u32 = 0x800B_010A;
    /// `CERT_CONTEXT`, up to the store it is in.
    const STORE: usize = 32;
    /// `HTTPSPolicyCallbackData`.
    #[repr(C)]
    struct Tls {
        size: u32,
        kind: u32,
        ignored: u32,
        name: *const u16,
    }
    const SERVER: u32 = 2;
    let tls = Tls {
        size: size_of::<Tls>() as u32,
        kind: SERVER,
        ignored,
        name: name.as_ptr(),
    };
    // The structures start with their size; the rest stays at zero.
    let mut wanted = [0u64; 10];
    wanted[0] = size_of_val(&wanted) as u64;
    wanted[TIMEOUT] = PATIENCE;
    let flags = if checks_revocation {
        CHAIN_EXCEPT_ROOT
    } else {
        0
    };
    let parameters = [16 | UNKNOWN_REVOCATION << 32, &raw const tls as u64];
    let mut status = [24u32, NOT_TRUSTED, 0, 0, 0, 0];
    // SAFETY: everything lasts until the end, and what has been requested is freed.
    unsafe {
        let (mut certificate, mut chain) = (0u64, 0u64);
        let target = (&raw mut certificate).cast();
        if QueryContextAttributesW(context, REMOTE_CERTIFICATE, target) != 0 {
            return NOT_TRUSTED;
        }
        let store = ((certificate as *const u8).add(STORE).cast::<u64>()).read_unaligned();
        if CertGetCertificateChain(0, certificate, 0, store, &wanted, flags, 0, &mut chain) != 0 {
            CertVerifyCertificateChainPolicy(TLS_POLICY, chain, &parameters, &mut status);
            CertFreeCertificateChain(chain);
        }
        CertFreeCertificateContext(certificate);
    }
    status[1]
}

/// The server as written in the `Host` header.
pub fn host_header(host: &str, port: u16, secure: bool) -> String {
    let usual = if secure { 443 } else { 80 };
    match port == usual {
        true => host.into(),
        false => alloc::format!("{host}:{port}"),
    }
}
