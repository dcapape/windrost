//! Sockets: connecting, listening, sending, receiving and waiting.

use crate::events::{self, ACCEPT, READ, WRITE};
use crate::native::{self, milliseconds};
use crate::overlapped;
use crate::settings::{self, Values};
use crate::{
    AF_INET, AF_INET6, Result, SOCKET_ERROR, WSASetLastError, check, count, error, finish,
};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{
    Arrival, CURRENT_PROCESS, ClientId, Endpoint, ObjectAttributes, SocketInformation, Status,
    network, object,
};
use comun::user::Lock;
use core::ptr;

const INVALID_SOCKET: u64 = u64::MAX;
const STREAM: i32 = 1;
const DATAGRAM: i32 = 2;
const RAW: i32 = 3;
const PROTOCOL_TCP: i32 = 6;
const PROTOCOL_UDP: i32 = 17;

/// What `ws2_32` remembers about each socket; the kernel knows the rest.
#[derive(Clone, Copy)]
pub struct Options {
    pub family: i32,
    /// `SOCK_STREAM`, `SOCK_DGRAM` or `SOCK_RAW`, and what it carries.
    pub kind: i32,
    pub protocol: i32,
    pub stream: bool,
    pub blocking: bool,
    /// Timeouts in milliseconds; zero, no timeout.
    pub receive_timeout: u32,
    pub send_timeout: u32,
    receive_closed: bool,
    /// Whether it has started to connect without waiting.
    connecting: bool,
    pub listening: bool,
    /// It has an address, even if it has no port.
    bound: bool,
    /// What has been changed with `setsockopt`.
    pub values: Values,
}

impl Options {
    fn new(family: i32, kind: i32, protocol: i32) -> Self {
        Self {
            family,
            kind,
            protocol,
            stream: kind == STREAM,
            blocking: true,
            receive_timeout: 0,
            send_timeout: 0,
            receive_closed: false,
            connecting: false,
            listening: false,
            bound: false,
            values: settings::defaults(),
        }
    }
}

/// The duplicates of a socket share its options.
type Shared = Arc<Lock<Options>>;

static SOCKETS: Lock<BTreeMap<u64, Shared>> = Lock::new(BTreeMap::new());
/// Those `WSADuplicateSocketW` has prepared and `WSASocketW` has not picked up yet.
static DUPLICATES: Lock<BTreeMap<u64, Shared>> = Lock::new(BTreeMap::new());

impl Options {
    /// Timeout for the kernel, if any.
    fn limit(self, timeout: u32) -> Option<i64> {
        match (self.blocking, timeout) {
            (false, _) => Some(0),
            (true, 0) => None,
            (true, timeout) => Some(milliseconds(timeout)),
        }
    }

    /// An expired timeout is `TIMED_OUT` if the socket blocks, and otherwise `WOULD_BLOCK`.
    fn check(self, status: Status) -> Result {
        match status {
            Status::TIMEOUT if self.blocking => Err(error::TIMED_OUT),
            status => check(status),
        }
    }
}

fn shared(socket: u64) -> Result<Shared> {
    let known = SOCKETS.lock().get(&socket).cloned();
    known.ok_or(error::NOT_SOCKET)
}

pub fn options(socket: u64) -> Result<Options> {
    Ok(*shared(socket)?.lock())
}

pub fn change(socket: u64, action: impl FnOnce(&mut Options)) -> Result {
    action(&mut shared(socket)?.lock());
    Ok(())
}

/// Is it a socket?
pub fn check_socket(socket: u64) -> Result {
    shared(socket).map(drop)
}

/// From now on it no longer blocks, because it is notified. Says whether it was connecting.
pub fn stop_blocking(socket: u64) -> Result<bool> {
    let mut connecting = false;
    change(socket, |options| {
        options.blocking = false;
        connecting = core::mem::take(&mut options.connecting);
    })?;
    Ok(connecting)
}

fn pointer(limit: &Option<i64>) -> *const i64 {
    limit.as_ref().map_or(ptr::null(), ptr::from_ref)
}

/// `sockaddr_in` or `sockaddr_in6`, which is longer: of the other one only the beginning counts.
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct Address {
    family: u16,
    port: [u8; 2],
    rest: [u8; 24],
}

const SHORT_SIZE: i32 = 16;
const LONG_SIZE: i32 = 28;
const _: () = assert!(size_of::<Address>() == LONG_SIZE as usize);

/// What the addresses of a family take up.
pub fn size_of_family(family: i32) -> i32 {
    match family {
        AF_INET6 => LONG_SIZE,
        _ => SHORT_SIZE,
    }
}

/// What those of a socket take up.
pub fn address_size(socket: u64) -> Result<i32> {
    Ok(size_of_family(options(socket)?.family))
}

impl Address {
    pub fn new(from: Endpoint) -> Self {
        let mut rest = [0; 24];
        if from.family == Endpoint::V6 {
            rest[4..20].copy_from_slice(&from.address);
            rest[20..].copy_from_slice(&from.scope.to_ne_bytes());
        } else {
            rest[..4].copy_from_slice(&from.address[..4]);
        }
        Self {
            family: from.family,
            port: from.port.to_be_bytes(),
            rest,
        }
    }

    pub fn size(&self) -> i32 {
        size_of_family(self.family as i32)
    }

    /// As it goes in memory, without what is left over in the short ones.
    pub fn bytes(&self) -> Vec<u8> {
        let port_and_rest = self.port.iter().chain(&self.rest).copied();
        let all = self.family.to_ne_bytes().into_iter().chain(port_and_rest);
        all.take(self.size() as usize).collect()
    }

    pub fn family(&self) -> i32 {
        self.family as i32
    }

    pub unsafe fn read(pointer: *const Self, length: i32) -> Result<Endpoint> {
        if pointer.is_null() || length < SHORT_SIZE {
            return Err(error::FAULT);
        }
        // SAFETY: the caller guarantees it. No more is read than what its family takes up.
        let read = unsafe {
            let family = pointer.cast::<u16>().read_unaligned() as i32;
            if family != AF_INET && family != AF_INET6 {
                return Err(error::NO_SUCH_FAMILY);
            }
            let size = size_of_family(family);
            if length < size {
                return Err(error::FAULT);
            }
            let mut read = Self::new(Endpoint::default());
            ptr::from_mut(&mut read)
                .cast::<u8>()
                .copy_from_nonoverlapping(pointer.cast(), size as usize);
            read
        };
        let mut endpoint = Endpoint {
            port: u16::from_be_bytes(read.port),
            family: read.family,
            ..Endpoint::default()
        };
        if read.family() == AF_INET6 {
            endpoint.address.copy_from_slice(&read.rest[4..20]);
            let scope = read.rest[20..].first_chunk().expect("quedan cuatro bytes");
            endpoint.scope = u32::from_ne_bytes(*scope);
        } else {
            endpoint.address[..4].copy_from_slice(&read.rest[..4]);
        }
        Ok(endpoint)
    }

    pub unsafe fn write(self, target: *mut Self, length: *mut i32) -> Result {
        let size = self.size();
        // SAFETY: the caller guarantees it.
        unsafe {
            if target.is_null() || length.is_null() || *length < size {
                return Err(error::FAULT);
            }
            target
                .cast::<u8>()
                .copy_from_nonoverlapping(ptr::from_ref(&self).cast(), size as usize);
            *length = size;
        }
        Ok(())
    }
}

/// Reads an address for a socket, which only accepts those of its family.
pub unsafe fn read_address(socket: u64, pointer: *const Address, length: i32) -> Result<Endpoint> {
    let family = options(socket)?.family;
    if length < size_of_family(family) {
        return Err(error::FAULT);
    }
    // SAFETY: the caller guarantees it.
    let endpoint = unsafe { Address::read(pointer, length)? };
    match endpoint.family as i32 == family {
        true => Ok(endpoint),
        false => Err(error::NO_SUCH_FAMILY),
    }
}

fn open(family: i32, kind: i32, protocol: i32, inherit: bool) -> u64 {
    let result = (|| {
        let version = match family {
            AF_INET => 0,
            AF_INET6 => network::LONG,
            _ => return Err(error::NO_SUCH_FAMILY),
        };
        let native_kind = match (kind, protocol) {
            (STREAM, 0 | PROTOCOL_TCP) => network::TCP | version,
            (DATAGRAM, 0 | PROTOCOL_UDP) => network::UDP | version,
            (RAW, protocol @ 0..=255) => {
                network::RAW | version | (protocol as u32) << network::PROTOCOL_SHIFT
            }
            (STREAM | DATAGRAM | RAW, _) => return Err(error::NO_SUCH_PROTOCOL),
            _ => return Err(error::NO_SUCH_KIND),
        };
        let mut socket = 0;
        // SAFETY: the pointer is valid during the call.
        check(unsafe { native::NtCreateSocket(&mut socket, native_kind, inherit as u32) })?;
        let protocol = match (kind, protocol) {
            (STREAM, _) => PROTOCOL_TCP,
            (DATAGRAM, _) => PROTOCOL_UDP,
            (_, protocol) => protocol,
        };
        let options = Options::new(family, kind, protocol);
        SOCKETS.lock().insert(socket, Arc::new(Lock::new(options)));
        Ok(socket)
    })();
    or_invalid(result)
}

/// Result of the functions that return a socket or `INVALID_SOCKET`.
fn or_invalid(result: Result<u64>) -> u64 {
    result.unwrap_or_else(|error| {
        WSASetLastError(error);
        INVALID_SOCKET
    })
}

pub extern "system" fn socket(family: i32, kind: i32, protocol: i32) -> u64 {
    open(family, kind, protocol, true)
}

/// `WSAPROTOCOL_INFOW`. The one of the functions ending in `A` only differs in the name.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProtocolInformation {
    service_flags: [u32; 4],
    provider_flags: u32,
    provider: [u32; 4],
    catalog_entry: u32,
    chain: [u32; 8],
    version: i32,
    pub family: i32,
    maximum_address: i32,
    minimum_address: i32,
    pub kind: i32,
    protocol: i32,
    protocol_maximum_offset: i32,
    network_byte_order: i32,
    security_scheme: i32,
    message_size: u32,
    /// Reserved for whoever provides the protocol: here, the duplicate that is waiting.
    reserved: u32,
    name: [u16; 256],
}

impl ProtocolInformation {
    /// The identifier of whoever provides them.
    pub const PROVIDER: [u32; 4] = [0xE70F_1AA0, 0x11CF_AB8B, 0x8000_A38C, 0x92A1_485F];

    /// As it goes in memory, with the name in two-byte or one-byte letters.
    pub fn bytes(&self, is_wide: bool) -> Vec<u8> {
        // SAFETY: they are consecutive numbers, without gaps between them.
        let whole = unsafe {
            core::slice::from_raw_parts(ptr::from_ref(self).cast::<u8>(), size_of::<Self>())
        };
        if is_wide {
            return whole.to_vec();
        }
        let name = self.name.iter().map(|unit| *unit as u8);
        whole[..NAME].iter().copied().chain(name).collect()
    }
}

const _: () = assert!(size_of::<ProtocolInformation>() == 628);

/// Where the name is, which is the last thing.
const NAME: usize = core::mem::offset_of!(ProtocolInformation, name);

/// Makes a new handle for the same socket, in this process or in another one.
fn copy(socket: u64, target: u64, inherit: bool, options: u32) -> Result<u64> {
    let attributes = if inherit { object::INHERIT } else { 0 };
    let process = CURRENT_PROCESS;
    let mut copy = 0;
    // SAFETY: the pointer is valid during the call.
    check(unsafe {
        native::NtDuplicateObject(process, socket, target, &mut copy, 0, attributes, options)
    })?;
    Ok(copy)
}

/// The same in the process with that identifier.
fn copy_to(socket: u64, process: u32) -> Result<u64> {
    const DUPLICATE_HANDLES: u32 = 0x40;
    let who = ClientId {
        process: process as u64,
        thread: 0,
    };
    // SAFETY: all zeros is a valid value, and the pointers are valid during the calls.
    unsafe {
        let attributes = ObjectAttributes {
            length: size_of::<ObjectAttributes>() as u32,
            ..core::mem::zeroed()
        };
        let mut target = 0;
        check(native::NtOpenProcess(
            &mut target,
            DUPLICATE_HANDLES,
            &attributes,
            &who,
        ))?;
        let copied = copy(socket, target, false, SAME_ACCESS);
        native::NtClose(target);
        copied
    }
}

/// What another process has to know about a socket that it is given. It goes where the information has
/// the chain of protocols, which is not used.
///
/// shortcut: a copy, without what `setsockopt` has changed, so each process then has its own. Sharing
/// it needs the kernel to keep the options.
impl Options {
    fn pack(&self, process: u32) -> [u32; 8] {
        let flags = [
            self.blocking,
            self.receive_closed,
            self.connecting,
            self.listening,
            self.bound,
        ];
        let bits = flags.iter().rev().fold(0, |all, &is| all << 1 | is as u32);
        let (receive, send) = (self.receive_timeout, self.send_timeout);
        [0, process, bits, receive, send, 0, 0, 0]
    }

    fn unpack(information: &ProtocolInformation) -> Self {
        let [_, _, bits, receive_timeout, send_timeout, ..] = information.chain;
        let is = |bit: u32| bits >> bit & 1 != 0;
        Self {
            blocking: is(0),
            receive_closed: is(1),
            connecting: is(2),
            listening: is(3),
            bound: is(4),
            receive_timeout,
            send_timeout,
            ..Self::new(information.family, information.kind, information.protocol)
        }
    }
}

const SAME_ACCESS: u32 = 2;
const CLOSE_SOURCE: u32 = 1;

/// Prepares a duplicate of the socket, which that process picks up with `WSASocketW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSADuplicateSocketW(
    socket: u64,
    process: u32,
    information: *mut ProtocolInformation,
) -> i32 {
    finish((|| {
        let shared = shared(socket)?;
        if information.is_null() {
            return Err(error::FAULT);
        }
        let options = *shared.lock();
        let Options {
            family,
            kind,
            protocol,
            ..
        } = options;
        let (copy, chain) = if process == native::process_id() {
            let copy = copy(socket, CURRENT_PROCESS, false, SAME_ACCESS)?;
            DUPLICATES.lock().insert(copy, shared);
            (copy, [0; 8])
        } else {
            (copy_to(socket, process)?, options.pack(process))
        };
        // SAFETY: the caller guarantees it. All zeros is a valid value.
        unsafe {
            information.write_unaligned(ProtocolInformation {
                version: 2,
                family,
                maximum_address: size_of_family(family),
                minimum_address: size_of_family(family),
                kind,
                protocol,
                chain,
                reserved: copy as u32,
                ..core::mem::zeroed()
            });
        }
        Ok(())
    })())
}

/// The same: only the name of the protocol changes, which is empty.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSADuplicateSocketA(
    socket: u64,
    process: u32,
    information: *mut u8,
) -> i32 {
    if information.is_null() {
        return finish(Err(error::FAULT));
    }
    // SAFETY: all zeros is a valid value, and the caller guarantees the rest.
    unsafe {
        let mut wide: ProtocolInformation = core::mem::zeroed();
        let result = WSADuplicateSocketW(socket, process, &mut wide);
        if result == 0 {
            information.write_bytes(0, NAME + 256);
            information.copy_from_nonoverlapping((&raw const wide).cast(), NAME);
        }
        result
    }
}

/// Picks up a duplicate. Each one works only once.
fn take_duplicate(information: &ProtocolInformation, inherit: bool) -> Result<u64> {
    let prepared = information.reserved as u64;
    let own = DUPLICATES.lock().remove(&prepared);
    let shared = match own {
        Some(shared) => shared,
        None => {
            let is_for_this = information.chain[1] == native::process_id();
            if !is_for_this || SOCKETS.lock().contains_key(&prepared) {
                return Err(error::INVALID);
            }
            let mut state = SocketInformation::default();
            // Whoever gives it could have put any other handle there.
            // SAFETY: the pointer is valid during the call.
            check(unsafe { native::NtQuerySocket(prepared, &mut state) })?;
            Arc::new(Lock::new(Options::unpack(information)))
        }
    };
    let socket = copy(
        prepared,
        CURRENT_PROCESS,
        inherit,
        SAME_ACCESS | CLOSE_SOURCE,
    )?;
    SOCKETS.lock().insert(socket, shared);
    Ok(socket)
}

const NO_HANDLE_INHERIT: u32 = 0x80;
/// `FROM_PROTOCOL_INFO`.
const FROM_INFORMATION: i32 = -1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASocketW(
    family: i32,
    kind: i32,
    protocol: i32,
    information: *const ProtocolInformation,
    _group: u32,
    flags: u32,
) -> u64 {
    let inherit = flags & NO_HANDLE_INHERIT == 0;
    if information.is_null() {
        return open(family, kind, protocol, inherit);
    }
    // SAFETY: the caller guarantees it.
    let information = unsafe { information.read_unaligned() };
    if information.reserved != 0 {
        return or_invalid(take_duplicate(&information, inherit));
    }
    // It only describes a protocol, as those of `getsockopt` do. What the program leaves to it is taken
    // from there.
    let or_its = |given, its| match given {
        FROM_INFORMATION => its,
        _ => given,
    };
    open(
        or_its(family, information.family),
        or_its(kind, information.kind),
        or_its(protocol, information.protocol),
        inherit,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASocketA(
    family: i32,
    kind: i32,
    protocol: i32,
    information: *const ProtocolInformation,
    group: u32,
    flags: u32,
) -> u64 {
    // SAFETY: the caller guarantees it. The name is never looked at.
    unsafe { WSASocketW(family, kind, protocol, information, group, flags) }
}

pub extern "system" fn closesocket(socket: u64) -> i32 {
    let known = SOCKETS.lock().remove(&socket);
    finish(known.ok_or(error::NOT_SOCKET).and_then(|_| {
        events::forget(socket);
        // SAFETY: the handle is ours and nobody will find it any more.
        check(unsafe { native::NtClose(socket) })
    }))
}

pub unsafe extern "system" fn bind(socket: u64, address: *const Address, length: i32) -> i32 {
    finish(options(socket).and_then(|_| unsafe {
        let endpoint = read_address(socket, address, length)?;
        check(native::NtBindSocket(socket, &endpoint))?;
        change(socket, |options| options.bound = true)
    }))
}

pub unsafe extern "system" fn connect(socket: u64, address: *const Address, length: i32) -> i32 {
    finish(options(socket).and_then(|options| unsafe {
        let endpoint = read_address(socket, address, length)?;
        let limit = options.limit(0);
        let result = options.check(native::NtConnectSocket(socket, &endpoint, pointer(&limit)));
        let started = matches!(result, Ok(()) | Err(error::WOULD_BLOCK));
        if options.stream && !options.blocking && started {
            match events::is_watched(socket) {
                true => events::connecting(socket),
                false => change(socket, |options| options.connecting = true)?,
            }
        }
        result
    }))
}

pub extern "system" fn listen(socket: u64, backlog: i32) -> i32 {
    finish(options(socket).and_then(|options| {
        if !options.stream {
            return Err(error::NOT_SUPPORTED);
        }
        // `SOMAXCONN_HINT` gives the number as a negative.
        let most = backlog.unsigned_abs().max(1);
        // SAFETY: it has no requirements.
        check(unsafe { native::NtListenSocket(socket, most) })?;
        change(socket, |options| options.listening = true)
    }))
}

/// Waits for a connection. The new one starts with the options of the one listening.
fn accept_one(socket: u64) -> Result<(u64, Address)> {
    let options = options(socket)?;
    if !options.stream {
        return Err(error::NOT_SUPPORTED);
    }
    if !options.listening {
        return Err(error::INVALID);
    }
    let limit = options.limit(0);
    let (mut accepted, mut peer) = (0, Endpoint::default());
    // SAFETY: the pointers are valid during the call.
    let result = options.check(unsafe {
        native::NtAcceptSocket(socket, &mut accepted, 1, &mut peer, pointer(&limit))
    });
    events::again(socket, ACCEPT);
    result?;
    let options = Options {
        listening: false,
        ..options
    };
    SOCKETS
        .lock()
        .insert(accepted, Arc::new(Lock::new(options)));
    // Also who is notified.
    events::inherit(socket, accepted);
    Ok((accepted, Address::new(peer)))
}

pub unsafe extern "system" fn accept(socket: u64, address: *mut Address, length: *mut i32) -> u64 {
    unsafe { WSAAccept(socket, address, length, None, 0) }
}

/// For `AcceptEx` and `ConnectEx` it is enough that it is an unused connection.
pub fn check_stream(socket: u64) -> Result {
    match options(socket)?.stream {
        true => Ok(()),
        false => Err(error::NOT_SUPPORTED),
    }
}

/// It no longer has a connection, and can make another.
pub fn renew(socket: u64) -> Result {
    options(socket)?;
    // SAFETY: no lleva punteros.
    check(unsafe { native::NtSetSocket(socket, network::REUSE, 0) })?;
    change(socket, |options| {
        options.connecting = false;
        options.receive_closed = false;
    })
}

/// It has stopped receiving.
pub fn is_receive_closed(socket: u64) -> Result<bool> {
    Ok(options(socket)?.receive_closed)
}

unsafe fn send_to(socket: u64, data: *const u8, size: u32, to: Option<Endpoint>) -> Result<u32> {
    let result = unsafe { send_now(socket, data, size, to) };
    // What did not fit will have to be sent again when there is space.
    if result == Err(error::WOULD_BLOCK) || result.is_ok_and(|sent| sent < size) {
        events::again(socket, WRITE);
    }
    result
}

unsafe fn send_now(socket: u64, data: *const u8, size: u32, to: Option<Endpoint>) -> Result<u32> {
    let options = options(socket)?;
    let limit = options.limit(options.send_timeout);
    let to = to.as_ref().map_or(ptr::null(), ptr::from_ref);
    let mut total = 0;
    loop {
        let mut sent = 0;
        // SAFETY: the caller guarantees it.
        let result = options.check(unsafe {
            let (data, left) = (data.add(total as usize), size - total);
            native::NtSendSocket(socket, data, left, to, &mut sent, pointer(&limit))
        });
        match result {
            Ok(()) => total += sent,
            // What has already gone out counts.
            Err(_) if total > 0 => return Ok(total),
            Err(error) => return Err(error),
        }
        // A blocking socket does not return until it has sent everything.
        if total >= size || !options.stream || !options.blocking {
            return Ok(total);
        }
    }
}

unsafe fn receive_from(
    socket: u64,
    data: *mut u8,
    size: u32,
    flags: i32,
    from: *mut Arrival,
) -> Result<u32> {
    let result = unsafe { receive_now(socket, data, size, flags, from) };
    events::again(socket, READ);
    result
}

/// `MSG_PUSH_IMMEDIATE`: what has arrived must not wait for more, and here it never does.
pub const PUSH_IMMEDIATE: u32 = 0x20;

unsafe fn receive_now(
    socket: u64,
    data: *mut u8,
    size: u32,
    flags: i32,
    from: *mut Arrival,
) -> Result<u32> {
    const PEEK: i32 = 2;
    const WAIT_ALL: i32 = 8;
    if flags & !(PEEK | WAIT_ALL | PUSH_IMMEDIATE as i32) != 0 {
        return Err(error::NOT_SUPPORTED);
    }
    let options = options(socket)?;
    if options.receive_closed {
        return Err(error::SHUT_DOWN);
    }
    let limit = options.limit(options.receive_timeout);
    let native_flags = network::DETAILS | if flags & PEEK != 0 { network::PEEK } else { 0 };
    let wait_all = flags & WAIT_ALL != 0 && flags & PEEK == 0 && options.stream;
    let mut total = 0;
    loop {
        let mut received = 0;
        // SAFETY: the caller guarantees it.
        let result = options.check(unsafe {
            let (data, left) = (data.add(total as usize), size - total);
            let limit = pointer(&limit);
            native::NtReceiveSocket(socket, data, left, native_flags, from, &mut received, limit)
        });
        match result {
            Ok(()) => total += received,
            Err(_) if total > 0 => return Ok(total),
            Err(error) => return Err(error),
        }
        if !wait_all || total >= size || received == 0 {
            return Ok(total);
        }
    }
}

pub unsafe extern "system" fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32 {
    if flags != 0 || size < 0 {
        return finish(Err(error::NOT_SUPPORTED));
    }
    count(unsafe { send_to(socket, data, size as u32, None) })
}

pub unsafe extern "system" fn sendto(
    socket: u64,
    data: *const u8,
    size: i32,
    flags: i32,
    to: *const Address,
    length: i32,
) -> i32 {
    if to.is_null() {
        return unsafe { send(socket, data, size, flags) };
    }
    if flags != 0 || size < 0 {
        return finish(Err(error::NOT_SUPPORTED));
    }
    count(unsafe {
        read_address(socket, to, length).and_then(|to| send_to(socket, data, size as u32, Some(to)))
    })
}

pub unsafe extern "system" fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32 {
    if size < 0 {
        return finish(Err(error::FAULT));
    }
    count(unsafe { receive_from(socket, data, size as u32, flags, &mut Arrival::default()) })
}

pub unsafe extern "system" fn recvfrom(
    socket: u64,
    data: *mut u8,
    size: i32,
    flags: i32,
    from: *mut Address,
    length: *mut i32,
) -> i32 {
    if size < 0 {
        return finish(Err(error::FAULT));
    }
    let mut arrival = Arrival::default();
    count(unsafe {
        receive_from(socket, data, size as u32, flags, &mut arrival).and_then(|received| {
            if !from.is_null() {
                Address::new(arrival.from).write(from, length)?;
            }
            Ok(received)
        })
    })
}

/// `WSABUF`.
#[repr(C)]
pub struct Buffer {
    length: u32,
    data: *mut u8,
}

impl Buffer {
    pub fn new(data: *mut u8, length: u32) -> Self {
        Self { length, data }
    }

    /// Leaves some data in it, and how much there is. If it does not fit, leaves none.
    pub unsafe fn fill(&mut self, data: &[u8]) -> bool {
        let fits = data.len() <= self.length as usize;
        self.length = if fits { data.len() as u32 } else { 0 };
        if self.length > 0 {
            // SAFETY: the caller guarantees it.
            unsafe {
                self.data
                    .copy_from_nonoverlapping(data.as_ptr(), data.len())
            };
        }
        fits
    }
}

/// Sends several parts in a row. In a datagram they all go in the same one.
unsafe fn send_parts(socket: u64, parts: &[Buffer], to: Option<Endpoint>) -> Result<u32> {
    if !options(socket)?.stream && parts.len() != 1 {
        let mut whole = Vec::new();
        for part in parts.iter().filter(|part| part.length > 0) {
            // SAFETY: the caller guarantees it.
            let part = unsafe { core::slice::from_raw_parts(part.data, part.length as usize) };
            whole.extend_from_slice(part);
        }
        // SAFETY: it is exactly what has been gathered.
        return unsafe { send_to(socket, whole.as_ptr(), whole.len() as u32, to) };
    }
    let mut total = 0;
    for part in parts {
        // SAFETY: same as above.
        match unsafe { send_to(socket, part.data, part.length, to) } {
            Ok(sent) => {
                total += sent;
                if sent < part.length {
                    break;
                }
            }
            // What has already gone out counts.
            Err(_) if total > 0 => break,
            Err(error) => return Err(error),
        }
    }
    Ok(total)
}

pub unsafe extern "system" fn WSASendTo(
    socket: u64,
    buffers: *const Buffer,
    count: u32,
    sent: *mut u32,
    flags: u32,
    to: *const Address,
    length: i32,
    overlapped: u64,
    routine: u64,
) -> i32 {
    if flags != 0 {
        return finish(Err(error::NOT_SUPPORTED));
    }
    if buffers.is_null() && count > 0 {
        return finish(Err(error::FAULT));
    }
    if overlapped != 0 {
        return finish(unsafe {
            overlapped::send(
                socket, buffers, count, sent, to, length, overlapped, routine,
            )
        });
    }
    // SAFETY: the caller guarantees it.
    finish((|| unsafe {
        let to = match to.is_null() {
            true => None,
            false => Some(read_address(socket, to, length)?),
        };
        let parts = match count {
            0 => &[],
            count => core::slice::from_raw_parts(buffers, count as usize),
        };
        let total = send_parts(socket, parts, to)?;
        if !sent.is_null() {
            *sent = total;
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASend(
    socket: u64,
    buffers: *const Buffer,
    count: u32,
    sent: *mut u32,
    flags: u32,
    overlapped: u64,
    routine: u64,
) -> i32 {
    let nobody = ptr::null();
    unsafe {
        WSASendTo(
            socket, buffers, count, sent, flags, nobody, 0, overlapped, routine,
        )
    }
}

/// Receives in several parts: each one continues where the previous one is filled.
pub unsafe fn receive_parts(
    socket: u64,
    parts: &[Buffer],
    flags: i32,
    from: &mut Arrival,
) -> Result<u32> {
    /// From a connection less than what fits can be given, and a datagram is shorter.
    const LIMIT: usize = 1 << 20;
    if let [only] = parts {
        return unsafe { receive_from(socket, only.data, only.length, flags, from) };
    }
    let room: usize = parts.iter().map(|part| part.length as usize).sum();
    let mut all = alloc::vec![0; room.min(LIMIT)];
    let (data, size) = (all.as_mut_ptr(), all.len() as u32);
    let total = unsafe { receive_from(socket, data, size, flags, from)? };
    let mut rest = &all[..total as usize];
    for part in parts {
        let (now, after) = rest.split_at(rest.len().min(part.length as usize));
        // SAFETY: it fits in that part.
        unsafe { part.data.copy_from_nonoverlapping(now.as_ptr(), now.len()) };
        rest = after;
    }
    Ok(total)
}

pub unsafe extern "system" fn WSARecvFrom(
    socket: u64,
    buffers: *const Buffer,
    count: u32,
    received: *mut u32,
    flags: *mut u32,
    from: *mut Address,
    length: *mut i32,
    overlapped: u64,
    routine: u64,
) -> i32 {
    if buffers.is_null() && count > 0 {
        return finish(Err(error::FAULT));
    }
    if overlapped != 0 {
        let (from, routine) = ((from, length), routine);
        return finish(unsafe {
            overlapped::receive(
                socket, buffers, count, received, flags, from, 0, overlapped, routine,
            )
        });
    }
    // SAFETY: the caller guarantees it.
    finish((|| unsafe {
        let parts = match count {
            0 => &[],
            count => core::slice::from_raw_parts(buffers, count as usize),
        };
        let options = if flags.is_null() { 0 } else { *flags as i32 };
        let mut arrival = Arrival::default();
        let total = receive_parts(socket, parts, options, &mut arrival)?;
        if !from.is_null() {
            Address::new(arrival.from).write(from, length)?;
        }
        if !received.is_null() {
            *received = total;
        }
        if !flags.is_null() {
            *flags = 0;
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecv(
    socket: u64,
    buffers: *const Buffer,
    count: u32,
    received: *mut u32,
    flags: *mut u32,
    overlapped: u64,
    routine: u64,
) -> i32 {
    let (from, length) = (ptr::null_mut(), ptr::null_mut());
    unsafe {
        WSARecvFrom(
            socket, buffers, count, received, flags, from, length, overlapped, routine,
        )
    }
}

/// TCP does not use the data that would be sent when connecting or the requested quality.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAConnect(
    socket: u64,
    address: *const Address,
    length: i32,
    _to_send: u64,
    _to_receive: u64,
    _quality: u64,
    _group_quality: u64,
) -> i32 {
    unsafe { connect(socket, address, length) }
}

/// The function that decides whether each connection is accepted.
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

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAccept(
    socket: u64,
    address: *mut Address,
    length: *mut i32,
    condition: Option<Condition>,
    data: u64,
) -> u64 {
    const REJECT: i32 = 1;
    or_invalid((|| unsafe {
        let has_room = address.is_null() || !length.is_null() && *length >= address_size(socket)?;
        if !has_room {
            return Err(error::FAULT);
        }
        let (accepted, mut peer) = accept_one(socket)?;
        if let Some(condition) = condition {
            let (mut own, mut size) = (peer, LONG_SIZE);
            getsockname(accepted, &mut own, &mut size);
            let all = peer.size() as u32;
            let caller = Buffer::new((&raw mut peer).cast(), all);
            let called = Buffer::new((&raw mut own).cast(), all);
            let (nothing, mut group) = (Buffer::new(ptr::null_mut(), 0), 0);
            let answer = condition(&caller, &nothing, 0, 0, &called, &nothing, &mut group, data);
            if answer != 0 {
                closesocket(accepted);
                return Err(match answer {
                    REJECT => error::REFUSED,
                    _ => error::TRY_AGAIN,
                });
            }
        }
        if !address.is_null() {
            peer.write(address, length)?;
        }
        Ok(accepted)
    })())
}

pub extern "system" fn shutdown(socket: u64, how: i32) -> i32 {
    const RECEIVE: i32 = 0;
    const SEND: i32 = 1;
    const BOTH: i32 = 2;
    finish((|| {
        let options = options(socket)?;
        if !(RECEIVE..=BOTH).contains(&how) {
            return Err(error::INVALID);
        }
        if how != RECEIVE && options.stream {
            // SAFETY: it has no requirements.
            check(unsafe { native::NtFinishSocket(socket) })?;
        }
        if how != SEND {
            change(socket, |options| options.receive_closed = true)?;
        }
        Ok(())
    })())
}

pub fn query(socket: u64) -> Result<SocketInformation> {
    options(socket)?;
    let mut information = SocketInformation::default();
    // SAFETY: the pointer is valid during the call.
    check(unsafe { native::NtQuerySocket(socket, &mut information) })?;
    Ok(information)
}

pub unsafe extern "system" fn getsockname(
    socket: u64,
    address: *mut Address,
    length: *mut i32,
) -> i32 {
    finish(query(socket).and_then(|information| {
        if information.local.port == 0 && !options(socket)?.bound {
            return Err(error::INVALID);
        }
        let own = Address::new(information.local);
        unsafe { own.write(address, length) }
    }))
}

pub unsafe extern "system" fn getpeername(
    socket: u64,
    address: *mut Address,
    length: *mut i32,
) -> i32 {
    finish(query(socket).and_then(|information| {
        let is_nobody = information.peer.port == 0 && options(socket)?.kind != RAW;
        if is_nobody || information.peer.ip().is_unspecified() || information.error != 0 {
            return Err(error::NOT_CONNECTED);
        }
        let peer = Address::new(information.peer);
        unsafe { peer.write(address, length) }
    }))
}

/// Repeats the check until it gives something other than zero or those milliseconds pass; without a
/// limit, forever.
fn wait_until(limit: Option<u32>, mut attempt: impl FnMut() -> Result<u32>) -> Result<u32> {
    let now = || {
        let mut time = 0;
        // SAFETY: the pointer is valid during the call.
        unsafe { native::NtQuerySystemTime(&mut time) };
        time
    };
    let end = limit.map(|limit| now() - milliseconds(limit));
    loop {
        let ready = attempt()?;
        if ready > 0 || end.is_some_and(|end| now() >= end) {
            return Ok(ready);
        }
        // SAFETY: same as above.
        unsafe { native::NtDelayExecution(0, &milliseconds(1)) };
    }
}

/// `fd_set`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Set {
    count: u32,
    sockets: [u64; 64],
}

impl Set {
    const EMPTY: Self = Self {
        count: 0,
        sockets: [0; 64],
    };

    fn sockets(&self) -> &[u64] {
        &self.sockets[..(self.count as usize).min(64)]
    }

    fn add(&mut self, socket: u64) {
        self.sockets[self.count as usize] = socket;
        self.count += 1;
    }
}

#[repr(C)]
pub struct TimeValue {
    seconds: i32,
    microseconds: i32,
}

pub unsafe extern "system" fn select(
    _count: i32,
    readable: *mut Set,
    writable: *mut Set,
    failed: *mut Set,
    timeout: *const TimeValue,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let (limit, wanted) = unsafe {
        let limit = timeout.as_ref().map(|time| {
            let rest = time.microseconds.max(0) as u32;
            (time.seconds.max(0) as u32).saturating_mul(1000) + rest.div_ceil(1000)
        });
        let copy = |set: *mut Set| set.as_ref().copied().unwrap_or(Set::EMPTY);
        (limit, [copy(readable), copy(writable), copy(failed)])
    };
    if wanted.iter().all(|set| set.count == 0) {
        return finish(Err(error::INVALID));
    }
    let mut ready = [Set::EMPTY; 3];
    let total = wait_until(limit, || {
        let mut total = 0;
        for (index, (wanted, ready)) in wanted.iter().zip(&mut ready).enumerate() {
            *ready = Set::EMPTY;
            for &socket in wanted.sockets() {
                let information = query(socket)?;
                let chosen = match index {
                    0 => information.state & network::READABLE != 0,
                    1 => information.state & network::WRITABLE != 0 && information.error == 0,
                    _ => information.error != 0,
                };
                if chosen {
                    ready.add(socket);
                    total += 1;
                }
            }
        }
        Ok(total)
    });
    if total.is_ok() {
        for (target, ready) in [readable, writable, failed].into_iter().zip(ready) {
            if !target.is_null() {
                // SAFETY: same as above.
                unsafe { target.write(ready) };
            }
        }
    }
    count(total)
}

pub unsafe extern "system" fn __WSAFDIsSet(socket: u64, set: *const Set) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { (*set).sockets().contains(&socket) as i32 }
}

/// `WSAPOLLFD`.
#[repr(C)]
pub struct Poll {
    socket: u64,
    events: i16,
    result: i16,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAPoll(polls: *mut Poll, count: u32, timeout: i32) -> i32 {
    const ERROR: i16 = 1;
    const HANG_UP: i16 = 2;
    const INVALID: i16 = 4;
    const WRITE: i16 = 0x10;
    const READ: i16 = 0x100;
    if polls.is_null() || count == 0 {
        return finish(Err(error::INVALID));
    }
    // SAFETY: the caller guarantees it.
    let polls = unsafe { core::slice::from_raw_parts_mut(polls, count as usize) };
    let ready = wait_until(u32::try_from(timeout).ok(), || {
        for poll in polls.iter_mut() {
            // With the sign bit set, Windows does not look at it.
            if poll.socket as i64 == -1 {
                poll.result = 0;
                continue;
            }
            let Ok(information) = query(poll.socket) else {
                poll.result = INVALID;
                continue;
            };
            let mut state = 0;
            if information.state & network::READABLE != 0 {
                state |= READ;
            }
            if information.state & network::WRITABLE != 0 {
                state |= WRITE;
            }
            poll.result = state & poll.events;
            if information.error != 0 {
                poll.result |= ERROR | HANG_UP;
            }
        }
        Ok(polls.iter().filter(|poll| poll.result != 0).count() as u32)
    });
    ready.map_or(SOCKET_ERROR, |ready| ready as i32)
}

// --- Protocolos ---

/// Those there are: TCP, UDP and raw packets, with each version of IP, or only the requested ones.
pub fn protocols(wanted: Option<&[i32]>) -> Vec<ProtocolInformation> {
    let is_wanted = |protocol: i32| wanted.is_none_or(|wanted| wanted.contains(&protocol));
    // What each one can do (`XP1_*`).
    const TCP_FLAGS: u32 = 0x2_0066;
    const UDP_FLAGS: u32 = 0x2_0609;
    const RAW_FLAGS: u32 = 0x2_0609;
    const ANY: i32 = 0;
    const LARGEST_DATAGRAM: u32 = 65_507;
    let all = [
        (AF_INET, PROTOCOL_TCP, "MSAFD Tcpip [TCP/IP]"),
        (AF_INET, PROTOCOL_UDP, "MSAFD Tcpip [UDP/IP]"),
        (AF_INET, ANY, "MSAFD Tcpip [RAW/IP]"),
        (AF_INET6, PROTOCOL_TCP, "MSAFD Tcpip [TCP/IPv6]"),
        (AF_INET6, PROTOCOL_UDP, "MSAFD Tcpip [UDP/IPv6]"),
        (AF_INET6, ANY, "MSAFD Tcpip [RAW/IPv6]"),
    ];
    let mut found = Vec::new();
    for (at, (family, protocol, text)) in all.into_iter().enumerate() {
        if !is_wanted(protocol) {
            continue;
        }
        let (kind, flags, message_size) = match protocol {
            PROTOCOL_TCP => (STREAM, TCP_FLAGS, 0),
            ANY => (RAW, RAW_FLAGS, 32768),
            _ => (DATAGRAM, UDP_FLAGS, LARGEST_DATAGRAM),
        };
        let mut name = [0; 256];
        for (unit, letter) in name.iter_mut().zip(text.bytes()) {
            *unit = letter as u16;
        }
        let mut chain = [0; 8];
        chain[0] = 1;
        found.push(ProtocolInformation {
            service_flags: [flags, 0, 0, 0],
            provider_flags: 8,
            provider: ProtocolInformation::PROVIDER,
            catalog_entry: 1001 + at as u32,
            chain,
            version: 2,
            family,
            maximum_address: size_of_family(family),
            minimum_address: size_of_family(family),
            kind,
            protocol,
            protocol_maximum_offset: if kind == RAW { 255 } else { 0 },
            network_byte_order: 0,
            security_scheme: 0,
            message_size,
            reserved: 0,
            name,
        });
    }
    found
}

/// Writes the protocols, each in `size` bytes.
unsafe fn give_protocols(
    wanted: *const i32,
    target: *mut u8,
    space: *mut u32,
    size: usize,
    put: impl Fn(&ProtocolInformation, *mut u8),
) -> i32 {
    if space.is_null() {
        return finish(Err(error::FAULT));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        // The list ends in zero.
        let wanted = (!wanted.is_null()).then(|| {
            let count = (0..).take_while(|&at| *wanted.add(at) != 0).count();
            core::slice::from_raw_parts(wanted, count)
        });
        let found = protocols(wanted);
        let needed = (found.len() * size) as u32;
        if *space < needed || target.is_null() {
            *space = needed;
            return finish(Err(error::NO_BUFFERS));
        }
        for (at, information) in found.iter().enumerate() {
            put(information, target.add(at * size));
        }
        found.len() as i32
    }
}

pub unsafe extern "system" fn WSAEnumProtocolsW(
    wanted: *const i32,
    target: *mut u8,
    space: *mut u32,
) -> i32 {
    let size = size_of::<ProtocolInformation>();
    // SAFETY: `give_protocols` has checked that it fits.
    let put = |information: &ProtocolInformation, target: *mut u8| unsafe {
        target
            .cast::<ProtocolInformation>()
            .write_unaligned(*information);
    };
    unsafe { give_protocols(wanted, target, space, size, put) }
}

/// The same, with the name in single-byte characters.
pub unsafe extern "system" fn WSAEnumProtocolsA(
    wanted: *const i32,
    target: *mut u8,
    space: *mut u32,
) -> i32 {
    // SAFETY: same as above.
    let put = |information: &ProtocolInformation, target: *mut u8| unsafe {
        target.copy_from_nonoverlapping(ptr::from_ref(information).cast(), NAME);
        for (at, unit) in information.name.iter().enumerate() {
            target.add(NAME + at).write(*unit as u8);
        }
    };
    unsafe { give_protocols(wanted, target, space, NAME + 256, put) }
}
