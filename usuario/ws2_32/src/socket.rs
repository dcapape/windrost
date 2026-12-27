//! Sockets: conexión, envío, recepción y espera.

use crate::events::{self, READ, WRITE};
use crate::native::{self, milliseconds};
use crate::{AF_INET, Result, SOCKET_ERROR, WSASetLastError, check, code, count, error, finish};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, Endpoint, SocketInformation, Status, network, object};
use comun::user::Lock;
use core::ptr;

const INVALID_SOCKET: u64 = u64::MAX;
const STREAM: i32 = 1;
const DATAGRAM: i32 = 2;
const PROTOCOL_TCP: i32 = 6;
const PROTOCOL_UDP: i32 = 17;

/// Lo que `ws2_32` recuerda de cada socket; lo demás lo sabe el núcleo.
#[derive(Clone, Copy)]
struct Options {
    stream: bool,
    blocking: bool,
    /// Plazos en milisegundos; cero, sin plazo.
    receive_timeout: u32,
    send_timeout: u32,
    receive_closed: bool,
    /// Si se ha empezado a conectar sin esperar.
    connecting: bool,
}

/// Los duplicados de un socket comparten sus opciones.
type Shared = Arc<Lock<Options>>;

static SOCKETS: Lock<BTreeMap<u64, Shared>> = Lock::new(BTreeMap::new());
/// Los que ha preparado `WSADuplicateSocketW` y aún no ha recogido `WSASocketW`.
static DUPLICATES: Lock<BTreeMap<u64, Shared>> = Lock::new(BTreeMap::new());

impl Options {
    /// Plazo para el núcleo, si lo hay.
    fn limit(self, timeout: u32) -> Option<i64> {
        match (self.blocking, timeout) {
            (false, _) => Some(0),
            (true, 0) => None,
            (true, timeout) => Some(milliseconds(timeout)),
        }
    }

    /// Un plazo vencido es `TIMED_OUT` si el socket espera, y si no, `WOULD_BLOCK`.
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

fn options(socket: u64) -> Result<Options> {
    Ok(*shared(socket)?.lock())
}

fn change(socket: u64, action: impl FnOnce(&mut Options)) -> Result {
    action(&mut shared(socket)?.lock());
    Ok(())
}

/// ¿Es un socket?
pub fn check_socket(socket: u64) -> Result {
    shared(socket).map(drop)
}

/// Desde ahora ya no espera, porque le avisan. Dice si estaba conectándose.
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

/// `sockaddr_in`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Address {
    family: u16,
    port: [u8; 2],
    address: [u8; 4],
    zero: [u8; 8],
}

impl Address {
    pub const SIZE: i32 = size_of::<Self>() as i32;

    pub fn new(address: [u8; 4], port: u16) -> Self {
        Self {
            family: AF_INET as u16,
            port: port.to_be_bytes(),
            address,
            zero: [0; 8],
        }
    }

    pub unsafe fn read(pointer: *const Self, length: i32) -> Result<Endpoint> {
        if pointer.is_null() || length < Self::SIZE {
            return Err(error::FAULT);
        }
        // SAFETY: lo garantiza quien llama.
        let address = unsafe { pointer.read_unaligned() };
        if address.family as i32 != AF_INET {
            return Err(error::NO_SUCH_FAMILY);
        }
        Ok(Endpoint {
            address: address.address,
            port: u16::from_be_bytes(address.port),
            reserved: 0,
        })
    }

    pub unsafe fn write(self, target: *mut Self, length: *mut i32) -> Result {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            if target.is_null() || length.is_null() || *length < Self::SIZE {
                return Err(error::FAULT);
            }
            target.write_unaligned(self);
            *length = Self::SIZE;
        }
        Ok(())
    }
}

fn open(family: i32, kind: i32, protocol: i32, inherit: bool) -> u64 {
    let result = (|| {
        if family != AF_INET {
            return Err(error::NO_SUCH_FAMILY);
        }
        let native_kind = match (kind, protocol) {
            (STREAM, 0 | PROTOCOL_TCP) => network::TCP,
            (DATAGRAM, 0 | PROTOCOL_UDP) => network::UDP,
            _ => return Err(error::NO_SUCH_PROTOCOL),
        };
        let mut socket = 0;
        // SAFETY: el puntero es válido durante la llamada.
        check(unsafe { native::NtCreateSocket(&mut socket, native_kind, inherit as u32) })?;
        let options = Options {
            stream: kind == STREAM,
            blocking: true,
            receive_timeout: 0,
            send_timeout: 0,
            receive_closed: false,
            connecting: false,
        };
        SOCKETS.lock().insert(socket, Arc::new(Lock::new(options)));
        Ok(socket)
    })();
    or_invalid(result)
}

/// Resultado de las funciones que devuelven un socket o `INVALID_SOCKET`.
fn or_invalid(result: Result<u64>) -> u64 {
    result.unwrap_or_else(|error| {
        WSASetLastError(error);
        INVALID_SOCKET
    })
}

pub extern "system" fn socket(family: i32, kind: i32, protocol: i32) -> u64 {
    open(family, kind, protocol, true)
}

/// `WSAPROTOCOL_INFOW`. La de las funciones acabadas en `A` solo cambia en el nombre.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProtocolInformation {
    service_flags: [u32; 4],
    provider_flags: u32,
    provider: [u32; 4],
    catalog_entry: u32,
    chain: [u32; 8],
    version: i32,
    family: i32,
    maximum_address: i32,
    minimum_address: i32,
    kind: i32,
    protocol: i32,
    protocol_maximum_offset: i32,
    network_byte_order: i32,
    security_scheme: i32,
    message_size: u32,
    /// Reservado para quien da el protocolo: aquí, el duplicado que espera.
    reserved: u32,
    name: [u16; 256],
}

impl ProtocolInformation {
    /// El identificador de quien los da.
    pub const PROVIDER: [u32; 4] = [0xE70F_1AA0, 0x11CF_AB8B, 0x8000_A38C, 0x92A1_485F];
}

const _: () = assert!(size_of::<ProtocolInformation>() == 628);

/// Dónde está el nombre, que es lo último.
const NAME: usize = core::mem::offset_of!(ProtocolInformation, name);

/// Hace un identificador nuevo para el mismo socket.
fn copy(socket: u64, inherit: bool, options: u32) -> Result<u64> {
    let attributes = if inherit { object::INHERIT } else { 0 };
    let process = CURRENT_PROCESS;
    let mut copy = 0;
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe {
        native::NtDuplicateObject(process, socket, process, &mut copy, 0, attributes, options)
    })?;
    Ok(copy)
}

const SAME_ACCESS: u32 = 2;
const CLOSE_SOURCE: u32 = 1;

/// Prepara un duplicado del socket, que se recoge con `WSASocketW`. Solo para este
/// mismo proceso: otro no conocería sus opciones.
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
        if process != native::process_id() {
            return Err(error::NOT_SUPPORTED);
        }
        let stream = shared.lock().stream;
        let copy = copy(socket, false, SAME_ACCESS)?;
        DUPLICATES.lock().insert(copy, shared);
        // SAFETY: lo garantiza quien llama. Todo ceros es un valor válido.
        unsafe {
            information.write_unaligned(ProtocolInformation {
                version: 2,
                family: AF_INET,
                maximum_address: Address::SIZE,
                minimum_address: Address::SIZE,
                kind: if stream { STREAM } else { DATAGRAM },
                protocol: if stream { PROTOCOL_TCP } else { PROTOCOL_UDP },
                reserved: copy as u32,
                ..core::mem::zeroed()
            });
        }
        Ok(())
    })())
}

/// Igual: solo cambia el nombre del protocolo, que va vacío.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSADuplicateSocketA(
    socket: u64,
    process: u32,
    information: *mut u8,
) -> i32 {
    if information.is_null() {
        return finish(Err(error::FAULT));
    }
    // SAFETY: todo ceros es un valor válido, y lo demás lo garantiza quien llama.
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

/// Recoge un duplicado. Cada uno sirve una sola vez.
fn take_duplicate(prepared: u64, inherit: bool) -> Result<u64> {
    let shared = DUPLICATES.lock().remove(&prepared);
    let shared = shared.ok_or(error::INVALID)?;
    let socket = copy(prepared, inherit, SAME_ACCESS | CLOSE_SOURCE)?;
    SOCKETS.lock().insert(socket, shared);
    Ok(socket)
}

const NO_HANDLE_INHERIT: u32 = 0x80;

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
    // SAFETY: lo garantiza quien llama.
    let prepared = unsafe { (&raw const (*information).reserved).read_unaligned() };
    or_invalid(take_duplicate(prepared as u64, inherit))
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
    // SAFETY: lo garantiza quien llama. No se llega a mirar el nombre.
    unsafe { WSASocketW(family, kind, protocol, information, group, flags) }
}

pub extern "system" fn closesocket(socket: u64) -> i32 {
    let known = SOCKETS.lock().remove(&socket);
    finish(known.ok_or(error::NOT_SOCKET).and_then(|_| {
        events::forget(socket);
        // SAFETY: el identificador es nuestro y ya nadie lo encontrará.
        check(unsafe { native::NtClose(socket) })
    }))
}

pub unsafe extern "system" fn bind(socket: u64, address: *const Address, length: i32) -> i32 {
    finish(options(socket).and_then(|_| unsafe {
        let endpoint = Address::read(address, length)?;
        check(native::NtBindSocket(socket, endpoint.port))
    }))
}

pub unsafe extern "system" fn connect(socket: u64, address: *const Address, length: i32) -> i32 {
    finish(options(socket).and_then(|options| unsafe {
        let endpoint = Address::read(address, length)?;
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

/// En mi-os no hay servidores todavía.
pub extern "system" fn listen(_socket: u64, _backlog: i32) -> i32 {
    finish(Err(error::NOT_SUPPORTED))
}

pub extern "system" fn accept(_socket: u64, _address: u64, _length: u64) -> u64 {
    WSASetLastError(error::NOT_SUPPORTED);
    INVALID_SOCKET
}

unsafe fn send_to(socket: u64, data: *const u8, size: u32, to: Option<Endpoint>) -> Result<u32> {
    let result = unsafe { send_now(socket, data, size, to) };
    // Lo que no cabía tendrá que volver a enviarlo cuando haya sitio.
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
        // SAFETY: lo garantiza quien llama.
        let result = options.check(unsafe {
            let (data, left) = (data.add(total as usize), size - total);
            native::NtSendSocket(socket, data, left, to, &mut sent, pointer(&limit))
        });
        match result {
            Ok(()) => total += sent,
            // Lo que ya ha salido cuenta.
            Err(_) if total > 0 => return Ok(total),
            Err(error) => return Err(error),
        }
        // Un socket que espera no vuelve hasta enviarlo todo.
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
    from: *mut Endpoint,
) -> Result<u32> {
    let result = unsafe { receive_now(socket, data, size, flags, from) };
    events::again(socket, READ);
    result
}

unsafe fn receive_now(
    socket: u64,
    data: *mut u8,
    size: u32,
    flags: i32,
    from: *mut Endpoint,
) -> Result<u32> {
    const PEEK: i32 = 2;
    const WAIT_ALL: i32 = 8;
    if flags & !(PEEK | WAIT_ALL) != 0 {
        return Err(error::NOT_SUPPORTED);
    }
    let options = options(socket)?;
    if options.receive_closed {
        return Err(error::SHUT_DOWN);
    }
    let limit = options.limit(options.receive_timeout);
    let native_flags = if flags & PEEK != 0 { network::PEEK } else { 0 };
    let wait_all = flags & WAIT_ALL != 0 && flags & PEEK == 0 && options.stream;
    let mut total = 0;
    loop {
        let mut received = 0;
        // SAFETY: lo garantiza quien llama.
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
        Address::read(to, length).and_then(|to| send_to(socket, data, size as u32, Some(to)))
    })
}

pub unsafe extern "system" fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32 {
    if size < 0 {
        return finish(Err(error::FAULT));
    }
    count(unsafe { receive_from(socket, data, size as u32, flags, ptr::null_mut()) })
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
    let mut endpoint = Endpoint::default();
    count(unsafe {
        receive_from(socket, data, size as u32, flags, &mut endpoint).and_then(|received| {
            if !from.is_null() {
                Address::new(endpoint.address, endpoint.port).write(from, length)?;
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

/// Envía varias partes seguidas. En un datagrama van todas en el mismo.
unsafe fn send_parts(socket: u64, parts: &[Buffer], to: Option<Endpoint>) -> Result<u32> {
    if !options(socket)?.stream && parts.len() != 1 {
        let mut whole = Vec::new();
        for part in parts.iter().filter(|part| part.length > 0) {
            // SAFETY: lo garantiza quien llama.
            let part = unsafe { core::slice::from_raw_parts(part.data, part.length as usize) };
            whole.extend_from_slice(part);
        }
        // SAFETY: es justo lo que se ha juntado.
        return unsafe { send_to(socket, whole.as_ptr(), whole.len() as u32, to) };
    }
    let mut total = 0;
    for part in parts {
        // SAFETY: igual que arriba.
        match unsafe { send_to(socket, part.data, part.length, to) } {
            Ok(sent) => {
                total += sent;
                if sent < part.length {
                    break;
                }
            }
            // Lo que ya ha salido cuenta.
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
    if overlapped != 0 || routine != 0 || flags != 0 {
        return finish(Err(error::NOT_SUPPORTED));
    }
    if buffers.is_null() && count > 0 {
        return finish(Err(error::FAULT));
    }
    // SAFETY: lo garantiza quien llama.
    finish((|| unsafe {
        let to = match to.is_null() {
            true => None,
            false => Some(Address::read(to, length)?),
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

/// Recibe en varias partes: cada una sigue donde se llena la anterior.
unsafe fn receive_parts(
    socket: u64,
    parts: &[Buffer],
    flags: i32,
    from: &mut Endpoint,
) -> Result<u32> {
    /// De una conexión se puede dar menos de lo que quepa, y un datagrama es más corto.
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
        // SAFETY: cabe en esa parte.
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
    if overlapped != 0 || routine != 0 {
        return finish(Err(error::NOT_SUPPORTED));
    }
    if buffers.is_null() && count > 0 {
        return finish(Err(error::FAULT));
    }
    // SAFETY: lo garantiza quien llama.
    finish((|| unsafe {
        let parts = match count {
            0 => &[],
            count => core::slice::from_raw_parts(buffers, count as usize),
        };
        let options = if flags.is_null() { 0 } else { *flags as i32 };
        let mut endpoint = Endpoint::default();
        let total = receive_parts(socket, parts, options, &mut endpoint)?;
        if !from.is_null() {
            Address::new(endpoint.address, endpoint.port).write(from, length)?;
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

/// Los datos que se mandarían al conectar y la calidad pedida no los usa TCP.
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

#[unsafe(no_mangle)]
pub extern "system" fn WSAAccept(
    socket: u64,
    address: u64,
    length: u64,
    _condition: u64,
    _data: u64,
) -> u64 {
    accept(socket, address, length)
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
            // SAFETY: no tiene requisitos.
            check(unsafe { native::NtFinishSocket(socket) })?;
        }
        if how != SEND {
            change(socket, |options| options.receive_closed = true)?;
        }
        Ok(())
    })())
}

fn query(socket: u64) -> Result<SocketInformation> {
    options(socket)?;
    let mut information = SocketInformation::default();
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe { native::NtQuerySocket(socket, &mut information) })?;
    Ok(information)
}

pub unsafe extern "system" fn getsockname(
    socket: u64,
    address: *mut Address,
    length: *mut i32,
) -> i32 {
    finish(query(socket).and_then(|information| {
        if information.port == 0 {
            return Err(error::INVALID);
        }
        let own = Address::new(information.address, information.port);
        unsafe { own.write(address, length) }
    }))
}

pub unsafe extern "system" fn getpeername(
    socket: u64,
    address: *mut Address,
    length: *mut i32,
) -> i32 {
    finish(query(socket).and_then(|information| {
        if information.peer_port == 0 || information.error != 0 {
            return Err(error::NOT_CONNECTED);
        }
        let peer = Address::new(information.peer_address, information.peer_port);
        unsafe { peer.write(address, length) }
    }))
}

const SOCKET_LEVEL: i32 = 0xFFFF;
const SEND_TIMEOUT: i32 = 0x1005;
const RECEIVE_TIMEOUT: i32 = 0x1006;
const PENDING_ERROR: i32 = 0x1007;
const SOCKET_TYPE: i32 = 0x1008;

pub unsafe extern "system" fn setsockopt(
    socket: u64,
    level: i32,
    name: i32,
    value: *const u8,
    length: i32,
) -> i32 {
    if value.is_null() || length < 1 {
        return finish(Err(error::FAULT));
    }
    finish(change(socket, |options| {
        let timeout = match (level, name) {
            (SOCKET_LEVEL, SEND_TIMEOUT) => &mut options.send_timeout,
            (SOCKET_LEVEL, RECEIVE_TIMEOUT) => &mut options.receive_timeout,
            // Las demás ajustan el rendimiento o los servidores: aquí no cambian
            // nada, y fallar solo impediría funcionar a los programas.
            _ => return,
        };
        if length >= 4 {
            // SAFETY: lo garantiza quien llama.
            *timeout = unsafe { value.cast::<u32>().read_unaligned() };
        }
    }))
}

pub unsafe extern "system" fn getsockopt(
    socket: u64,
    level: i32,
    name: i32,
    value: *mut u8,
    length: *mut i32,
) -> i32 {
    finish((|| {
        let options = options(socket)?;
        let result = match (level, name) {
            (SOCKET_LEVEL, SEND_TIMEOUT) => options.send_timeout,
            (SOCKET_LEVEL, RECEIVE_TIMEOUT) => options.receive_timeout,
            (SOCKET_LEVEL, SOCKET_TYPE) if options.stream => STREAM as u32,
            (SOCKET_LEVEL, SOCKET_TYPE) => DATAGRAM as u32,
            (SOCKET_LEVEL, PENDING_ERROR) => match query(socket)?.error {
                0 => 0,
                error => code(Status(error)) as u32,
            },
            _ => return Err(error::NO_SUCH_OPTION),
        };
        // SAFETY: lo garantiza quien llama.
        unsafe {
            if value.is_null() || length.is_null() || *length < 4 {
                return Err(error::FAULT);
            }
            value.cast::<u32>().write_unaligned(result);
            *length = 4;
        }
        Ok(())
    })())
}

pub unsafe extern "system" fn ioctlsocket(socket: u64, command: i32, argument: *mut u32) -> i32 {
    const NON_BLOCKING: u32 = 0x8004_667E;
    if command as u32 != NON_BLOCKING {
        return finish(Err(error::NOT_SUPPORTED));
    }
    if argument.is_null() {
        return finish(Err(error::FAULT));
    }
    // SAFETY: lo garantiza quien llama.
    let blocking = unsafe { *argument } == 0;
    // Mientras le avisen, no puede volver a esperar.
    if blocking && events::is_watched(socket) {
        return finish(Err(error::INVALID));
    }
    finish(change(socket, |options| options.blocking = blocking))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAIoctl(
    socket: u64,
    code: u32,
    _input: u64,
    _input_size: u32,
    output: *mut u64,
    output_size: u32,
    written: *mut u32,
    _overlapped: u64,
    _routine: u64,
) -> i32 {
    /// Pide el socket del núcleo que hay debajo de las capas que se le añadan.
    const BASE_HANDLE: u32 = 0x4800_0022;
    /// Cada cuánto preguntar si el otro lado sigue ahí. Como en `setsockopt`, aquí no
    /// cambia nada.
    const KEEP_ALIVE: u32 = 0x9800_0004;
    const SIZE: u32 = size_of::<u64>() as u32;
    finish(options(socket).and_then(|_| {
        match code {
            BASE_HANDLE => {}
            KEEP_ALIVE => return Ok(()),
            _ => return Err(error::NOT_SUPPORTED),
        }
        if output.is_null() || output_size < SIZE || written.is_null() {
            return Err(error::FAULT);
        }
        // SAFETY: lo garantiza quien llama. Aquí no hay capas: es el mismo.
        unsafe {
            output.write_unaligned(socket);
            *written = SIZE;
        }
        Ok(())
    }))
}

/// Repite la comprobación hasta que dé algo distinto de cero o pasen esos
/// milisegundos; sin límite, para siempre.
fn wait_until(limit: Option<u32>, mut attempt: impl FnMut() -> Result<u32>) -> Result<u32> {
    let now = || {
        let mut time = 0;
        // SAFETY: el puntero es válido durante la llamada.
        unsafe { native::NtQuerySystemTime(&mut time) };
        time
    };
    let end = limit.map(|limit| now() - milliseconds(limit));
    loop {
        let ready = attempt()?;
        if ready > 0 || end.is_some_and(|end| now() >= end) {
            return Ok(ready);
        }
        // SAFETY: igual que arriba.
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
    // SAFETY: lo garantiza quien llama.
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
                // SAFETY: igual que arriba.
                unsafe { target.write(ready) };
            }
        }
    }
    count(total)
}

pub unsafe extern "system" fn __WSAFDIsSet(socket: u64, set: *const Set) -> i32 {
    // SAFETY: lo garantiza quien llama.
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
    // SAFETY: lo garantiza quien llama.
    let polls = unsafe { core::slice::from_raw_parts_mut(polls, count as usize) };
    let ready = wait_until(u32::try_from(timeout).ok(), || {
        for poll in polls.iter_mut() {
            // Con el bit de signo, Windows no lo mira.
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

/// Los que hay: TCP y UDP, o solo los pedidos.
unsafe fn protocols(wanted: *const i32) -> Vec<ProtocolInformation> {
    let is_wanted = |protocol: i32| {
        if wanted.is_null() {
            return true;
        }
        // La lista acaba en cero.
        // SAFETY: lo garantiza quien llama a la función exportada.
        let mut list = (0..).map(|at| unsafe { *wanted.add(at) });
        let found = list.find(|&other| other == protocol || other == 0);
        found == Some(protocol)
    };
    // Lo que sabe hacer cada uno (`XP1_*`).
    const TCP_FLAGS: u32 = 0x2_0066;
    const UDP_FLAGS: u32 = 0x2_0609;
    const LARGEST_DATAGRAM: u32 = 65_507;
    let all = [
        (STREAM, PROTOCOL_TCP, TCP_FLAGS, 0, "MSAFD Tcpip [TCP/IP]"),
        (
            DATAGRAM,
            PROTOCOL_UDP,
            UDP_FLAGS,
            LARGEST_DATAGRAM,
            "MSAFD Tcpip [UDP/IP]",
        ),
    ];
    let mut found = Vec::new();
    for (at, (kind, protocol, flags, message_size, text)) in all.into_iter().enumerate() {
        if !is_wanted(protocol) {
            continue;
        }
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
            family: AF_INET,
            maximum_address: Address::SIZE,
            minimum_address: Address::SIZE,
            kind,
            protocol,
            protocol_maximum_offset: 0,
            network_byte_order: 0,
            security_scheme: 0,
            message_size,
            reserved: 0,
            name,
        });
    }
    found
}

/// Escribe los protocolos, cada uno en `size` bytes.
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
    // SAFETY: lo garantiza quien llama.
    unsafe {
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
    // SAFETY: `give_protocols` ha comprobado que cabe.
    let put = |information: &ProtocolInformation, target: *mut u8| unsafe {
        target
            .cast::<ProtocolInformation>()
            .write_unaligned(*information);
    };
    unsafe { give_protocols(wanted, target, space, size, put) }
}

/// Igual, con el nombre en letras de un byte.
pub unsafe extern "system" fn WSAEnumProtocolsA(
    wanted: *const i32,
    target: *mut u8,
    space: *mut u32,
) -> i32 {
    // SAFETY: igual que arriba.
    let put = |information: &ProtocolInformation, target: *mut u8| unsafe {
        target.copy_from_nonoverlapping(ptr::from_ref(information).cast(), NAME);
        for (at, unit) in information.name.iter().enumerate() {
            target.add(NAME + at).write(*unit as u8);
        }
    };
    unsafe { give_protocols(wanted, target, space, NAME + 256, put) }
}
