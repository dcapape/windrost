//! Nombres y direcciones: consultas DNS (RFC 1035) y conversiones de texto.

use crate::native::{self, milliseconds};
use crate::socket::Address;
use crate::{AF_INET, AF_INET6, AF_UNSPEC, Result, WSASetLastError, check, error, finish};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Endpoint, NetworkInformation, Status, network};
use comun::random;
use core::net::Ipv4Addr;
use core::ptr;

const DNS_PORT: u16 = 53;
const TYPE_ADDRESS: u16 = 1;
const CLASS_INTERNET: u16 = 1;

struct Handle(u64);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: el identificador es nuestro.
        unsafe { native::NtClose(self.0) };
    }
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

/// Pregunta con un solo nombre. `None` si el nombre no es válido.
fn question(id: u16, name: &str) -> Option<Vec<u8>> {
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.is_empty() || name.len() > 253 || !name.is_ascii() {
        return None;
    }
    let mut message = Vec::with_capacity(name.len() + 18);
    message.extend(id.to_be_bytes());
    // Consulta normal, que el servidor la resuelva entera, y una pregunta.
    message.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        message.push(label.len() as u8);
        message.extend(label.bytes());
    }
    message.push(0);
    message.extend(TYPE_ADDRESS.to_be_bytes());
    message.extend(CLASS_INTERNET.to_be_bytes());
    Some(message)
}

/// Posición tras un nombre, que puede acabar en una referencia a otro.
fn skip_name(data: &[u8], mut at: usize) -> Option<usize> {
    loop {
        match *data.get(at)? {
            0 => return Some(at + 1),
            length if length & 0xC0 == 0xC0 => return Some(at + 2),
            length => at += 1 + length as usize,
        }
    }
}

/// Direcciones de una respuesta. `None` si no contesta a esta pregunta.
fn answers(data: &[u8], question: &[u8]) -> Option<Result<Vec<Ipv4Addr>>> {
    const RESPONSE: u8 = 0x80;
    const NAME_ERROR: u8 = 3;
    let same = data.len() >= question.len()
        && data[..2] == question[..2]
        && data[2] & RESPONSE != 0
        && data[12..question.len()].eq_ignore_ascii_case(&question[12..]);
    if !same {
        return None;
    }
    match data[3] & 0xF {
        0 => {}
        NAME_ERROR => return Some(Err(error::HOST_NOT_FOUND)),
        _ => return Some(Err(error::TRY_AGAIN)),
    }
    let mut found = Vec::new();
    let mut at = question.len();
    // Las respuestas incluyen los alias por los que se ha pasado: se ignoran.
    for _ in 0..u16_at(data, 6)? {
        at = skip_name(data, at)?;
        let (kind, class) = (u16_at(data, at)?, u16_at(data, at + 2)?);
        let length = u16_at(data, at + 8)? as usize;
        let value = data.get(at + 10..at + 10 + length)?;
        if let (TYPE_ADDRESS, CLASS_INTERNET, &[a, b, c, d]) = (kind, class, value) {
            found.push(Ipv4Addr::new(a, b, c, d));
        }
        at += 10 + length;
    }
    Some(match found.is_empty() {
        true => Err(error::NO_DATA),
        false => Ok(found),
    })
}

/// Pregunta al servidor DNS que haya dado la red.
fn resolve(name: &str) -> Result<Vec<Ipv4Addr>> {
    const NETWORK_LIMIT: u32 = 15_000;
    const ATTEMPTS: u32 = 4;
    const ANSWER_LIMIT: u32 = 2_000;
    let question = question(random::next() as u16, name).ok_or(error::HOST_NOT_FOUND)?;
    let mut information = NetworkInformation::default();
    let mut socket = 0;
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        check(native::NtQueryNetwork(
            &mut information,
            &milliseconds(NETWORK_LIMIT),
        ))
        .map_err(|_| error::TRY_AGAIN)?;
        check(native::NtCreateSocket(&mut socket, network::UDP, 0))?;
    }
    let socket = Handle(socket);
    let server = Endpoint {
        address: information.dns,
        port: DNS_PORT,
        reserved: 0,
    };
    let limit = milliseconds(ANSWER_LIMIT);
    // SAFETY: igual que arriba.
    unsafe {
        check(native::NtConnectSocket(socket.0, &server, &limit))
            .map_err(|_| error::NO_RECOVERY)?;
        for _ in 0..ATTEMPTS {
            let (data, size) = (question.as_ptr(), question.len() as u32);
            let mut sent = 0;
            check(native::NtSendSocket(
                socket.0,
                data,
                size,
                ptr::null(),
                &mut sent,
                &limit,
            ))?;
            let mut answer = [0; 1500];
            let mut received = 0;
            while native::NtReceiveSocket(
                socket.0,
                answer.as_mut_ptr(),
                answer.len() as u32,
                0,
                ptr::null_mut(),
                &mut received,
                &limit,
            ) == Status::SUCCESS
            {
                if let Some(result) = answers(&answer[..received as usize], &question) {
                    return result;
                }
            }
        }
    }
    Err(error::TRY_AGAIN)
}

/// `ADDRINFOA` o `ADDRINFOW`, según el tipo de los caracteres.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information<C> {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    length: usize,
    canonical_name: *mut C,
    address: *mut Address,
    next: *mut Information<C>,
}

/// Cada elemento de la lista, con lo que señala.
#[repr(C)]
struct Node<C> {
    information: Information<C>,
    address: Address,
    name: Vec<C>,
}

fn look_up<C: Copy>(
    name: Option<&str>,
    service: Option<&str>,
    hints: Option<&Information<C>>,
    encode: impl Fn(&str) -> Vec<C>,
) -> Result<*mut Information<C>> {
    const PASSIVE: i32 = 1;
    const CANONICAL_NAME: i32 = 2;
    const NUMERIC_HOST: i32 = 4;
    let (flags, family, kind, protocol) = hints.map_or((0, 0, 0, 0), |hints| {
        (hints.flags, hints.family, hints.kind, hints.protocol)
    });
    match family {
        AF_UNSPEC | AF_INET => {}
        AF_INET6 => return Err(error::NO_DATA),
        _ => return Err(error::NO_SUCH_FAMILY),
    }
    let port = match service {
        None | Some("") => 0,
        Some("http") => 80,
        Some("https") => 443,
        Some(number) => number.parse().map_err(|_| error::TYPE_NOT_FOUND)?,
    };
    let addresses = match name {
        None | Some("") if service.is_none() => return Err(error::HOST_NOT_FOUND),
        None | Some("") if flags & PASSIVE != 0 => [Ipv4Addr::UNSPECIFIED].into(),
        None | Some("") => [Ipv4Addr::LOCALHOST].into(),
        Some(name) => match name.parse() {
            Ok(address) => [address].into(),
            Err(_) if flags & NUMERIC_HOST != 0 => return Err(error::HOST_NOT_FOUND),
            Err(_) if name.eq_ignore_ascii_case("localhost") => [Ipv4Addr::LOCALHOST].into(),
            Err(_) => resolve(name)?,
        },
    };
    let mut next = ptr::null_mut();
    for (index, address) in addresses.iter().enumerate().rev() {
        // El nombre solo va en el primero.
        let canonical = match name {
            Some(name) if flags & CANONICAL_NAME != 0 && index == 0 => encode(name),
            _ => Vec::new(),
        };
        let node = Box::leak(Box::new(Node {
            information: Information {
                flags: 0,
                family: AF_INET,
                kind,
                protocol,
                length: Address::SIZE as usize,
                canonical_name: ptr::null_mut(),
                address: ptr::null_mut(),
                next,
            },
            address: Address::new(address.octets(), port),
            name: canonical,
        }));
        node.information.address = &mut node.address;
        if !node.name.is_empty() {
            node.information.canonical_name = node.name.as_mut_ptr();
        }
        next = ptr::from_mut(node).cast();
    }
    Ok(next)
}

unsafe fn free<C>(mut information: *mut Information<C>) {
    while !information.is_null() {
        // SAFETY: cada elemento salió de `look_up`, dentro de un `Node`.
        let node = unsafe { Box::from_raw(information.cast::<Node<C>>()) };
        information = node.information.next;
    }
}

unsafe fn narrow(text: *const u8) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: lo garantiza quien llama.
    let text = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    Some(text.to_string_lossy().into_owned())
}

unsafe fn wide(text: *const u16) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: lo garantiza quien llama.
    let units = unsafe {
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        core::slice::from_raw_parts(text, length)
    };
    Some(String::from_utf16_lossy(units))
}

/// Guarda la lista. Estas funciones devuelven el error, además de anotarlo.
unsafe fn deliver<C>(found: Result<*mut Information<C>>, result: *mut *mut Information<C>) -> i32 {
    let (list, error) = match found {
        Ok(list) => (list, 0),
        Err(error) => (ptr::null_mut(), error),
    };
    // SAFETY: lo garantiza quien llama.
    unsafe { *result = list };
    WSASetLastError(error);
    error
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn getaddrinfo(
    name: *const u8,
    service: *const u8,
    hints: *const Information<u8>,
    result: *mut *mut Information<u8>,
) -> i32 {
    unsafe {
        let (name, service) = (narrow(name), narrow(service));
        let encode = |name: &str| name.bytes().chain([0]).collect();
        let found = look_up(name.as_deref(), service.as_deref(), hints.as_ref(), encode);
        deliver(found, result)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAddrInfoW(
    name: *const u16,
    service: *const u16,
    hints: *const Information<u16>,
    result: *mut *mut Information<u16>,
) -> i32 {
    unsafe {
        let (name, service) = (wide(name), wide(service));
        let encode = |name: &str| name.encode_utf16().chain([0]).collect();
        let found = look_up(name.as_deref(), service.as_deref(), hints.as_ref(), encode);
        deliver(found, result)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn freeaddrinfo(information: *mut Information<u8>) {
    unsafe { free(information) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeAddrInfoW(information: *mut Information<u16>) {
    unsafe { free(information) };
}

/// El mismo nombre que da `GetComputerName`.
const HOST_NAME: &str = "mi-os";

/// Escribe un texto y su nulo final, si caben.
unsafe fn copy<C: Copy>(text: &[C], end: C, target: *mut C, size: i32) -> Result {
    if target.is_null() || size as i64 <= text.len() as i64 {
        return Err(error::FAULT);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        target.add(text.len()).write(end);
    }
    Ok(())
}

pub unsafe extern "system" fn gethostname(target: *mut u8, size: i32) -> i32 {
    finish(unsafe { copy(HOST_NAME.as_bytes(), 0, target, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHostNameW(target: *mut u16, size: i32) -> i32 {
    let name: Vec<u16> = HOST_NAME.encode_utf16().collect();
    finish(unsafe { copy(&name, 0, target, size) })
}

pub unsafe extern "system" fn inet_addr(text: *const u8) -> u32 {
    let address = unsafe { narrow(text) }.and_then(|text| text.parse::<Ipv4Addr>().ok());
    address.map_or(u32::MAX, |address| u32::from_ne_bytes(address.octets()))
}

pub extern "system" fn inet_ntoa(address: u32) -> *const u8 {
    /// En Windows hay uno por hilo; quien lo use desde varios debe copiarlo.
    static mut TEXT: [u8; 16] = [0; 16];
    let text = alloc::format!("{}", Ipv4Addr::from_octets(address.to_ne_bytes()));
    let target = (&raw mut TEXT).cast::<u8>();
    // SAFETY: el texto más largo, con su nulo, ocupa 16 bytes.
    let _ = unsafe { copy(text.as_bytes(), 0, target, 16) };
    target
}

/// Devuelve uno si es una dirección, cero si no, y -1 si la familia no vale.
fn parse_address(family: i32, text: Option<String>, target: *mut [u8; 4]) -> i32 {
    if family != AF_INET {
        return finish(Err(error::NO_SUCH_FAMILY));
    }
    match text.and_then(|text| text.parse::<Ipv4Addr>().ok()) {
        Some(address) => {
            // SAFETY: lo garantiza quien llama a la función exportada.
            unsafe { target.write_unaligned(address.octets()) };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_pton(family: i32, text: *const u8, target: *mut [u8; 4]) -> i32 {
    parse_address(family, unsafe { narrow(text) }, target)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InetPtonW(
    family: i32,
    text: *const u16,
    target: *mut [u8; 4],
) -> i32 {
    parse_address(family, unsafe { wide(text) }, target)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_ntop(
    family: i32,
    address: *const [u8; 4],
    target: *mut u8,
    size: usize,
) -> *const u8 {
    if family != AF_INET {
        WSASetLastError(error::NO_SUCH_FAMILY);
        return ptr::null();
    }
    unsafe {
        let text = alloc::format!("{}", Ipv4Addr::from_octets(address.read_unaligned()));
        match copy(text.as_bytes(), 0, target, size.min(64) as i32) {
            Ok(()) => target,
            Err(error) => {
                WSASetLastError(error);
                ptr::null()
            }
        }
    }
}
