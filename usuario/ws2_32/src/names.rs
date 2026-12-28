//! Nombres y direcciones: consultas DNS (RFC 1035) y conversiones de texto.

use crate::native::{self, milliseconds};
use crate::records;
use crate::socket::Address;
use crate::{AF_INET, AF_INET6, AF_UNSPEC, Result, WSASetLastError, check, error, finish};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Endpoint, NetworkInformation, Status, network};
use comun::random;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use core::ptr;

const DNS_PORT: u16 = 53;
const TYPE_ADDRESS: u16 = 1;
const TYPE_LONG_ADDRESS: u16 = 28;
/// El nombre de una dirección.
const TYPE_POINTER: u16 = 12;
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

/// Pregunta por un solo nombre. `None` si el nombre no es válido.
fn question(id: u16, name: &str, kind: u16) -> Option<Vec<u8>> {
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
    message.extend(kind.to_be_bytes());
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

/// El nombre que hay en un sitio, siguiendo las referencias.
fn read_name(data: &[u8], mut at: usize) -> Option<String> {
    /// Más saltos solo los da un mensaje mal hecho.
    const JUMPS: usize = 16;
    let (mut name, mut jumps) = (String::new(), 0);
    loop {
        let length = *data.get(at)? as usize;
        if length & 0xC0 == 0xC0 {
            jumps += 1;
            if jumps > JUMPS {
                return None;
            }
            at = u16_at(data, at)? as usize & 0x3FFF;
            continue;
        }
        if length == 0 {
            return (!name.is_empty()).then_some(name);
        }
        let label = data.get(at + 1..at + 1 + length)?;
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(core::str::from_utf8(label).ok()?);
        at += 1 + length;
    }
}

/// Lo que se lee de un registro: el mensaje entero, dónde está el dato y cuánto ocupa.
type Read<T> = fn(&[u8], usize, usize) -> Option<T>;

fn read_address(data: &[u8], at: usize, length: usize) -> Option<Ipv4Addr> {
    let octets: [u8; 4] = data.get(at..at + length)?.try_into().ok()?;
    Some(Ipv4Addr::from_octets(octets))
}

fn read_long_address(data: &[u8], at: usize, length: usize) -> Option<Ipv6Addr> {
    let octets: [u8; 16] = data.get(at..at + length)?.try_into().ok()?;
    Some(Ipv6Addr::from(octets))
}

/// Lo que trae una respuesta. `None` si no contesta a esta pregunta.
fn answers<T>(data: &[u8], question: &[u8], wanted: u16, read: Read<T>) -> Option<Result<Vec<T>>> {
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
        if kind == wanted && class == CLASS_INTERNET {
            found.extend(read(data, at + 10, length));
        }
        at += 10 + length;
    }
    Some(match found.is_empty() {
        true => Err(error::NO_DATA),
        false => Ok(found),
    })
}

/// Pregunta al servidor DNS que haya dado la red.
fn ask<T>(name: &str, kind: u16, read: Read<T>) -> Result<Vec<T>> {
    const NETWORK_LIMIT: u32 = 15_000;
    const ATTEMPTS: u32 = 4;
    const ANSWER_LIMIT: u32 = 2_000;
    let question = question(random::next() as u16, name, kind).ok_or(error::HOST_NOT_FOUND)?;
    let mut information = NetworkInformation::default();
    let mut socket = 0;
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        check(native::NtQueryNetwork(
            &mut information,
            &milliseconds(NETWORK_LIMIT),
        ))
        .map_err(|_| error::TRY_AGAIN)?;
    }
    // Los dos servidores saben lo mismo: el de IPv6 solo hace falta si no hay otro.
    let (server, kind_of_socket) = match information.dns {
        [0, 0, 0, 0] if information.long.dns != [0; 16] => {
            let server = Ipv6Addr::from(information.long.dns);
            (IpAddr::from(server), network::UDP | network::LONG)
        }
        server => (IpAddr::from(server), network::UDP),
    };
    let server = Endpoint::from(SocketAddr::new(server, DNS_PORT));
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe { native::NtCreateSocket(&mut socket, kind_of_socket, 0) })?;
    let socket = Handle(socket);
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
                let answer = &answer[..received as usize];
                if let Some(result) = answers(answer, &question, kind, read) {
                    return result;
                }
            }
        }
    }
    Err(error::TRY_AGAIN)
}

/// Lo que se sabe ya de la red, sin esperar.
fn network_now() -> NetworkInformation {
    let mut information = NetworkInformation::default();
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { native::NtQueryNetwork(&mut information, &0) };
    information
}

/// Las direcciones que tiene este equipo o, sin red, la de él mismo.
fn own_addresses(version: Version) -> Vec<Endpoint> {
    let information = network_now();
    let mut found = Vec::new();
    if version != Version::Short {
        let long = &information.long;
        let all = long.addresses.iter().map(|one| one.address);
        let all = core::iter::once(long.local).chain(all);
        let real = all.filter(|address| *address != [0; 16]);
        found.extend(real.map(|address| long_endpoint(address.into())));
    }
    if version != Version::Long && information.address != [0; 4] {
        found.push(short_endpoint(information.address.into()));
    }
    if found.is_empty() {
        found = version.pick(Ipv6Addr::LOCALHOST, Ipv4Addr::LOCALHOST);
    }
    found
}

fn short_endpoint(address: Ipv4Addr) -> Endpoint {
    SocketAddr::new(address.into(), 0).into()
}

/// Las que solo valen en una red llevan el número de la tarjeta.
fn long_endpoint(address: Ipv6Addr) -> Endpoint {
    let scope = match address.is_unicast_link_local() {
        true => network::CARD,
        false => 0,
    };
    SocketAddr::V6(SocketAddrV6::new(address, 0, 0, scope)).into()
}

/// Qué direcciones se buscan.
#[derive(Clone, Copy, PartialEq)]
pub enum Version {
    Short,
    Long,
    Both,
}

impl Version {
    /// La de cada versión que se busque. Como en Windows, primero la de IPv6.
    fn pick(self, long: Ipv6Addr, short: Ipv4Addr) -> Vec<Endpoint> {
        let long = (self != Self::Short).then(|| long_endpoint(long));
        let short = (self != Self::Long).then(|| short_endpoint(short));
        long.into_iter().chain(short).collect()
    }

    fn admits(self, address: &Endpoint) -> bool {
        match self {
            Self::Both => true,
            Self::Short => address.family == Endpoint::V4,
            Self::Long => address.family == Endpoint::V6,
        }
    }
}

/// Una dirección escrita. Las de IPv6 pueden decir de qué tarjeta: `fe80::1%2`.
fn written(name: &str) -> Option<Endpoint> {
    if let Ok(address) = name.parse() {
        return Some(short_endpoint(address));
    }
    let (address, scope) = match name.split_once('%') {
        Some((address, scope)) => (address, scope.parse().ok()?),
        None => (name, 0),
    };
    let address = SocketAddrV6::new(address.parse().ok()?, 0, 0, scope);
    Some(SocketAddr::V6(address).into())
}

/// Las direcciones de un nombre, que también puede ser una dirección escrita.
pub fn addresses(name: &str, version: Version) -> Result<Vec<Endpoint>> {
    if let Some(address) = written(name) {
        return match version.admits(&address) {
            true => Ok([address].into()),
            false => Err(error::HOST_NOT_FOUND),
        };
    }
    if name.eq_ignore_ascii_case("localhost") {
        return Ok(version.pick(Ipv6Addr::LOCALHOST, Ipv4Addr::LOCALHOST));
    }
    if name.eq_ignore_ascii_case(HOST_NAME) {
        return Ok(own_addresses(version));
    }
    // Sin una dirección de IPv6 con la que salir, las de los demás no sirven de nada.
    let long = match version {
        Version::Short => None,
        Version::Both if network_now().long.addresses[0].length == 0 => None,
        _ => Some(ask(name, TYPE_LONG_ADDRESS, read_long_address)),
    };
    let short = match version {
        Version::Long => None,
        _ => Some(ask(name, TYPE_ADDRESS, read_address)),
    };
    let mut found = Vec::new();
    let mut failure = error::NO_DATA;
    match long {
        Some(Ok(addresses)) => found.extend(addresses.into_iter().map(long_endpoint)),
        Some(Err(error)) => failure = error,
        None => {}
    }
    match short {
        Some(Ok(addresses)) => found.extend(addresses.into_iter().map(short_endpoint)),
        Some(Err(error)) => failure = error,
        None => {}
    }
    match found.is_empty() {
        true => Err(failure),
        false => Ok(found),
    }
}

/// Las de IPv4, que son las que entienden las funciones de antes.
pub fn short_addresses(name: &str) -> Result<Vec<IpAddr>> {
    let found = addresses(name, Version::Short)?;
    Ok(found.iter().map(Endpoint::ip).collect())
}

/// El nombre de una dirección.
pub fn name_of(address: IpAddr) -> Result<String> {
    use core::fmt::Write;
    let is_own = |own: &Endpoint| own.ip() == address;
    if address.is_loopback() || own_addresses(Version::Both).iter().any(is_own) {
        return Ok(HOST_NAME.into());
    }
    let reversed = match address {
        IpAddr::V4(address) => {
            let [a, b, c, d] = address.octets();
            alloc::format!("{d}.{c}.{b}.{a}.in-addr.arpa")
        }
        IpAddr::V6(address) => {
            let mut reversed = String::new();
            for byte in address.octets().iter().rev() {
                let _ = write!(reversed, "{:x}.{:x}.", byte & 0xF, byte >> 4);
            }
            reversed + "ip6.arpa"
        }
    };
    let read = |data: &[u8], at, _| read_name(data, at);
    let mut names = ask(&reversed, TYPE_POINTER, read)?;
    Ok(names.swap_remove(0))
}

/// `ADDRINFOA` o `ADDRINFOW`, según el tipo de los caracteres.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information<C> {
    pub flags: i32,
    pub family: i32,
    pub kind: i32,
    pub protocol: i32,
    pub length: usize,
    pub canonical_name: *mut C,
    pub address: *mut Address,
    pub next: *mut Information<C>,
}

/// Cada elemento de la lista, con lo que señala.
#[repr(C)]
pub struct Node<C> {
    information: Information<C>,
    address: Address,
    name: Vec<C>,
}

pub fn look_up<C: Copy>(
    name: Option<&str>,
    service: Option<&str>,
    hints: Option<&Information<C>>,
    encode: impl Fn(&str) -> Vec<C>,
) -> Result<*mut Information<C>> {
    const PASSIVE: i32 = 1;
    const CANONICAL_NAME: i32 = 2;
    const NUMERIC_HOST: i32 = 4;
    /// Las de IPv4, escritas como de IPv6: si no hay otras, o también.
    const MAPPED: i32 = 0x800;
    const ALL: i32 = 0x100;
    let (flags, family, kind, protocol) = hints.map_or((0, 0, 0, 0), |hints| {
        (hints.flags, hints.family, hints.kind, hints.protocol)
    });
    let version = match family {
        AF_UNSPEC => Version::Both,
        AF_INET => Version::Short,
        AF_INET6 => Version::Long,
        _ => return Err(error::NO_SUCH_FAMILY),
    };
    let port = match service {
        None | Some("") => 0,
        Some(service) => match service.parse() {
            Ok(port) => port,
            Err(_) => records::port_of(service).ok_or(error::TYPE_NOT_FOUND)?,
        },
    };
    let found = match name {
        None | Some("") if service.is_none() => return Err(error::HOST_NOT_FOUND),
        None | Some("") if flags & PASSIVE != 0 => {
            version.pick(Ipv6Addr::UNSPECIFIED, Ipv4Addr::UNSPECIFIED)
        }
        None | Some("") => version.pick(Ipv6Addr::LOCALHOST, Ipv4Addr::LOCALHOST),
        Some(name) if flags & NUMERIC_HOST != 0 && written(name).is_none() => {
            return Err(error::HOST_NOT_FOUND);
        }
        Some(name) if version == Version::Long && flags & MAPPED != 0 => {
            let long = addresses(name, version);
            let mut found = long.as_ref().cloned().unwrap_or_default();
            if (found.is_empty() || flags & ALL != 0)
                && let Ok(short) = addresses(name, Version::Short)
            {
                let short = short.iter().filter_map(|address| match address.ip() {
                    IpAddr::V4(address) => Some(long_endpoint(address.to_ipv6_mapped())),
                    IpAddr::V6(_) => None,
                });
                found.extend(short);
            }
            match found.is_empty() {
                true => long?,
                false => found,
            }
        }
        Some(name) => addresses(name, version)?,
    };
    let mut next = ptr::null_mut();
    for (index, address) in found.iter().enumerate().rev() {
        // El nombre solo va en el primero.
        let canonical = match name {
            Some(name) if flags & CANONICAL_NAME != 0 && index == 0 => encode(name),
            _ => Vec::new(),
        };
        let address = Address::new(Endpoint { port, ..*address });
        let node = Box::leak(Box::new(Node {
            information: Information {
                flags: 0,
                family: address.family(),
                kind,
                protocol,
                length: address.size() as usize,
                canonical_name: ptr::null_mut(),
                address: ptr::null_mut(),
                next,
            },
            address,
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

pub unsafe fn narrow(text: *const u8) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: lo garantiza quien llama.
    let text = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    Some(text.to_string_lossy().into_owned())
}

pub unsafe fn wide(text: *const u16) -> Option<String> {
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
pub const HOST_NAME: &str = "mi-os";

/// Escribe un texto y su nulo final, si caben.
pub unsafe fn copy<C: Copy>(text: &[C], end: C, target: *mut C, size: i32) -> Result {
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

/// Una dirección como las lee `inet_addr`: de una a cuatro partes, en decimal, en
/// hexadecimal con `0x` o en octal con un cero, y la última llena lo que falte.
pub fn loose_address(text: &str) -> Option<Ipv4Addr> {
    let number = |part: &str| {
        let (digits, radix) = match part.strip_prefix("0x").or(part.strip_prefix("0X")) {
            Some(digits) => (digits, 16),
            None if part.len() > 1 && part.starts_with('0') => (part, 8),
            None => (part, 10),
        };
        // `from_str_radix` admitiría un signo.
        let valid = digits.chars().all(|c| c.is_digit(radix));
        valid.then(|| u32::from_str_radix(digits, radix).ok())?
    };
    let parts: Option<Vec<u32>> = text.split('.').map(number).collect();
    let parts = parts.filter(|parts| parts.len() <= 4)?;
    let (last, first) = parts.split_last()?;
    // Los bits que quedan para la última.
    let left = 32 - 8 * first.len() as u32;
    if first.iter().any(|part| *part > 255) || (*last as u64) >> left != 0 {
        return None;
    }
    let places = (0..).map(|index| 24 - 8 * index);
    let start = first.iter().zip(places).map(|(part, shift)| part << shift);
    Some(Ipv4Addr::from(start.sum::<u32>() | last))
}

pub unsafe extern "system" fn inet_addr(text: *const u8) -> u32 {
    let address = unsafe { narrow(text) }.and_then(|text| loose_address(&text));
    address.map_or(u32::MAX, |address| u32::from_ne_bytes(address.octets()))
}

/// Devuelve uno si es una dirección, cero si no, y -1 si la familia no vale.
unsafe fn parse_address(family: i32, text: Option<String>, target: *mut u8) -> i32 {
    fn put<const N: usize>(address: Option<[u8; N]>, target: *mut u8) -> i32 {
        let Some(address) = address else {
            return 0;
        };
        // SAFETY: lo garantiza quien llama a la función exportada.
        unsafe { target.copy_from_nonoverlapping(address.as_ptr(), N) };
        1
    }
    let text = text.unwrap_or_default();
    match family {
        AF_INET => put(text.parse().ok().map(|one: Ipv4Addr| one.octets()), target),
        AF_INET6 => put(text.parse().ok().map(|one: Ipv6Addr| one.octets()), target),
        _ => finish(Err(error::NO_SUCH_FAMILY)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_pton(family: i32, text: *const u8, target: *mut u8) -> i32 {
    unsafe { parse_address(family, narrow(text), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InetPtonW(family: i32, text: *const u16, target: *mut u8) -> i32 {
    unsafe { parse_address(family, wide(text), target) }
}

/// Escribe una dirección. Devuelve el mismo sitio, o nulo.
unsafe fn show_address<C: Copy + Default>(
    family: i32,
    address: *const u8,
    encode: fn(&str) -> Vec<C>,
    target: *mut C,
    size: usize,
) -> *const C {
    let result = (|| {
        // SAFETY: lo garantiza quien llama a la función exportada.
        unsafe {
            let address = match family {
                AF_INET => IpAddr::from(address.cast::<[u8; 4]>().read_unaligned()),
                AF_INET6 => IpAddr::from(address.cast::<[u8; 16]>().read_unaligned()),
                _ => return Err(error::NO_SUCH_FAMILY),
            };
            let text = alloc::format!("{address}");
            // Aquí, que no quepa es un dato que no vale.
            copy(&encode(&text), C::default(), target, size.min(64) as i32)
                .map_err(|_| error::INVALID)
        }
    })();
    match result {
        Ok(()) => target,
        Err(error) => {
            WSASetLastError(error);
            ptr::null()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn inet_ntop(
    family: i32,
    address: *const u8,
    target: *mut u8,
    size: usize,
) -> *const u8 {
    unsafe { show_address(family, address, bytes, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InetNtopW(
    family: i32,
    address: *const u8,
    target: *mut u16,
    size: usize,
) -> *const u16 {
    unsafe { show_address(family, address, units, target, size) }
}

fn bytes(text: &str) -> Vec<u8> {
    text.bytes().collect()
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Dónde escribir un nombre y cuánto cabe.
type Space<C> = (*mut C, u32);

/// El nombre de un equipo y el de un servicio, a partir de su dirección. Devuelve el error,
/// además de anotarlo.
unsafe fn name_information<C: Copy + Default>(
    address: *const Address,
    length: i32,
    host: Space<C>,
    service: Space<C>,
    flags: i32,
    encode: fn(&str) -> Vec<C>,
) -> i32 {
    const SHORT: i32 = 1;
    const NUMERIC_HOST: i32 = 2;
    const NAME_REQUIRED: i32 = 4;
    const NUMERIC_SERVICE: i32 = 8;
    const DATAGRAMS: i32 = 0x10;
    /// `ERROR_INSUFFICIENT_BUFFER`.
    const TOO_SMALL: i32 = 122;
    let is_asked = |space: &Space<C>| !space.0.is_null() && space.1 > 0;
    let put = |text: &str, space: Space<C>| {
        let size = space.1.min(i32::MAX as u32) as i32;
        // SAFETY: lo garantiza quien llama a la función exportada.
        unsafe { copy(&encode(text), C::default(), space.0, size) }.map_err(|_| TOO_SMALL)
    };
    let result = (|| {
        // SAFETY: igual que arriba.
        let endpoint = unsafe { Address::read(address, length) }?;
        if !is_asked(&host) && !is_asked(&service) {
            return Err(error::HOST_NOT_FOUND);
        }
        if is_asked(&host) {
            let address = endpoint.ip();
            let name = match flags & NUMERIC_HOST {
                0 => name_of(address),
                _ if flags & NAME_REQUIRED != 0 => return Err(error::INVALID),
                _ => Err(error::HOST_NOT_FOUND),
            };
            let name = match name {
                Ok(name) if flags & SHORT != 0 => match name.split_once('.') {
                    Some((short, _)) => short.into(),
                    None => name,
                },
                Ok(name) => name,
                Err(_) if flags & NAME_REQUIRED != 0 => return Err(error::HOST_NOT_FOUND),
                Err(_) => records::address_text(Endpoint {
                    port: 0,
                    ..endpoint
                }),
            };
            put(&name, host)?;
        }
        if is_asked(&service) {
            let name = match flags & NUMERIC_SERVICE {
                0 => records::service_at(endpoint.port, flags & DATAGRAMS != 0),
                _ => None,
            };
            match name {
                Some(name) => put(name, service)?,
                None => put(&alloc::format!("{}", endpoint.port), service)?,
            }
        }
        Ok(())
    })();
    let error = result.err().unwrap_or(0);
    WSASetLastError(error);
    error
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn getnameinfo(
    address: *const Address,
    length: i32,
    host: *mut u8,
    host_size: u32,
    service: *mut u8,
    service_size: u32,
    flags: i32,
) -> i32 {
    let (host, service) = ((host, host_size), (service, service_size));
    unsafe { name_information(address, length, host, service, flags, bytes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNameInfoW(
    address: *const Address,
    length: i32,
    host: *mut u16,
    host_size: u32,
    service: *mut u16,
    service_size: u32,
    flags: i32,
) -> i32 {
    let (host, service) = ((host, host_size), (service, service_size));
    unsafe { name_information(address, length, host, service, flags, units) }
}
