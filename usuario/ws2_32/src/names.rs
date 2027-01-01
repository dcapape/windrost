//! Names and addresses: DNS queries (RFC 1035) and text conversions.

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
/// The name of an address.
const TYPE_POINTER: u16 = 12;
const CLASS_INTERNET: u16 = 1;

struct Handle(u64);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is ours.
        unsafe { native::NtClose(self.0) };
    }
}

pub fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

/// Asks for a single name. `None` if the name is not valid.
pub fn question(name: &str, kind: u16) -> Option<Vec<u8>> {
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.is_empty() || name.len() > 253 || !name.is_ascii() {
        return None;
    }
    let mut message = Vec::with_capacity(name.len() + 18);
    message.extend((random::next() as u16).to_be_bytes());
    // Standard query, to be fully resolved by the server, and one question.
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

/// Position after a name, which can end in a reference to another.
pub fn skip_name(data: &[u8], mut at: usize) -> Option<usize> {
    loop {
        match *data.get(at)? {
            0 => return Some(at + 1),
            length if length & 0xC0 == 0xC0 => return Some(at + 2),
            length => at += 1 + length as usize,
        }
    }
}

/// The name at a place, following the references.
pub fn read_name(data: &[u8], mut at: usize) -> Option<String> {
    /// Only a malformed message makes more jumps.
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

/// What is read from a record: the whole message, where the data is and how much it takes up.
type Read<T> = fn(&[u8], usize, usize) -> Option<T>;

fn read_address(data: &[u8], at: usize, length: usize) -> Option<Ipv4Addr> {
    let octets: [u8; 4] = data.get(at..at + length)?.try_into().ok()?;
    Some(Ipv4Addr::from_octets(octets))
}

fn read_long_address(data: &[u8], at: usize, length: usize) -> Option<Ipv6Addr> {
    let octets: [u8; 16] = data.get(at..at + length)?.try_into().ok()?;
    Some(Ipv6Addr::from(octets))
}

/// Does this message answer this question?
fn is_answer(data: &[u8], question: &[u8]) -> bool {
    const RESPONSE: u8 = 0x80;
    data.len() >= question.len()
        && data[..2] == question[..2]
        && data[2] & RESPONSE != 0
        && data[12..question.len()].eq_ignore_ascii_case(&question[12..])
}

/// The records of a kind that an answer brings. `None` if it is malformed.
fn answers<T>(data: &[u8], question: &[u8], wanted: u16, read: Read<T>) -> Option<Result<Vec<T>>> {
    const NAME_ERROR: u8 = 3;
    match data[3] & 0xF {
        0 => {}
        NAME_ERROR => return Some(Err(error::HOST_NOT_FOUND)),
        _ => return Some(Err(error::TRY_AGAIN)),
    }
    let mut found = Vec::new();
    let mut at = question.len();
    // The answers include the aliases passed through: they are ignored.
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

fn ask<T>(name: &str, kind: u16, read: Read<T>) -> Result<Vec<T>> {
    let question = question(name, kind).ok_or(error::HOST_NOT_FOUND)?;
    let answer = converse(&question).map_err(|error| match error {
        // As in Windows, a confined program does not get to know why.
        error::ACCESS_DENIED => error::HOST_NOT_FOUND,
        error => error,
    })?;
    answers(&answer, &question, kind, read).unwrap_or(Err(error::TRY_AGAIN))
}

/// Whom to ask, in order: those of IPv4 go first, unless only those of IPv6 have been chosen.
pub fn servers(information: &NetworkInformation) -> Vec<IpAddr> {
    let short = [information.dns, information.other_dns].map(IpAddr::from);
    let long = [information.long.dns, information.long.other_dns].map(IpAddr::from);
    let settings = &information.settings;
    let mut all = match settings.dns[0] == [0; 4] && settings.long_dns[0] != [0; 16] {
        true => [long, short].concat(),
        false => [short, long].concat(),
    };
    all.retain(|server| !server.is_unspecified());
    all
}

/// The whole answer of a DNS server. For a confined program, which may not reach them, it is
/// `services.exe` that asks.
pub fn converse(question: &[u8]) -> Result<Vec<u8>> {
    let mut answer = alloc::vec![0; LONGEST_ANSWER];
    let mut size = 0;
    // SAFETY: what there is and what fits are stated.
    match unsafe {
        let (data, length) = (question.as_ptr(), question.len());
        native::MiosAskNames(data, length, answer.as_mut_ptr(), answer.len(), &mut size)
    } {
        NOT_CONFINED => converse_directly(question),
        0 if is_answer(&answer[..size], question) => {
            answer.truncate(size);
            Ok(answer)
        }
        0 => Err(error::TRY_AGAIN),
        error => Err(error),
    }
}

/// What `MiosAskNames` says to those that can ask by themselves.
const NOT_CONFINED: i32 = -1;
/// Its size goes in 16 bits.
const LONGEST_ANSWER: usize = 0xFFFF;

/// Only in windrost: for `services.exe`, which asks for others. It returns an error of Winsock.
///
/// # Safety
///
/// What there is and what fits have to be stated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosConverse(
    question: *const u8,
    length: usize,
    target: *mut u8,
    room: usize,
    size: *mut usize,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *size = 0;
        match converse_directly(core::slice::from_raw_parts(question, length)) {
            Ok(answer) if answer.len() <= room => {
                target.copy_from_nonoverlapping(answer.as_ptr(), answer.len());
                *size = answer.len();
                0
            }
            Ok(_) => error::NO_RECOVERY,
            Err(error) => error,
        }
    }
}

/// Asks the DNS servers, one after another.
fn converse_directly(question: &[u8]) -> Result<Vec<u8>> {
    const ROUNDS: usize = 2;
    const ANSWER_LIMIT: u32 = 2_000;
    let servers = servers(&network_ready()?);
    let limit = milliseconds(ANSWER_LIMIT);
    let mut last = error::NO_RECOVERY;
    // With only one, it is insisted on more.
    let attempts = if servers.len() == 1 {
        2 * ROUNDS
    } else {
        ROUNDS
    };
    for server in servers.iter().cycle().take(attempts * servers.len()) {
        match converse_with(*server, question, &limit) {
            Ok(answer) => return Ok(answer),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn converse_with(server: IpAddr, question: &[u8], limit: &i64) -> Result<Vec<u8>> {
    /// It did not fit in a packet: the whole one has to be asked for over a connection.
    const TRUNCATED: u8 = 2;
    let version = if server.is_ipv6() { network::LONG } else { 0 };
    let server = Endpoint::from(SocketAddr::new(server, DNS_PORT));
    let socket = connect(&server, network::UDP | version, limit)?;
    send(&socket, question, limit)?;
    let mut answer = [0; 1500];
    while let Some(received) = receive(&socket, &mut answer, limit) {
        let answer = &answer[..received];
        if !is_answer(answer, question) {
            continue;
        }
        if answer[2] & TRUNCATED != 0 {
            let whole = converse_connected(&server, version, question, limit);
            // What did fit is better than nothing.
            return Ok(whole.unwrap_or_else(|| answer.to_vec()));
        }
        return Ok(answer.to_vec());
    }
    Err(error::TRY_AGAIN)
}

/// The same over TCP, where each message carries its size in front.
fn converse_connected(
    server: &Endpoint,
    version: u32,
    question: &[u8],
    limit: &i64,
) -> Option<Vec<u8>> {
    let socket = connect(server, network::TCP | version, limit).ok()?;
    let size = (question.len() as u16).to_be_bytes();
    send(&socket, &[&size, question].concat(), limit).ok()?;
    let mut message = Vec::new();
    loop {
        if let Some(size) = u16_at(&message, 0)
            && let Some(answer) = message.get(2..2 + size as usize)
        {
            return is_answer(answer, question).then(|| answer.to_vec());
        }
        let mut piece = [0; 1500];
        let received = receive(&socket, &mut piece, limit).filter(|&received| received > 0)?;
        message.extend(&piece[..received]);
    }
}

fn connect(server: &Endpoint, kind: u32, limit: &i64) -> Result<Handle> {
    let mut socket = 0;
    // SAFETY: the pointers are valid during each call.
    unsafe {
        check(native::NtCreateSocket(&mut socket, kind, 0))?;
        let socket = Handle(socket);
        check(native::NtConnectSocket(socket.0, server, limit)).map_err(|_| error::NO_RECOVERY)?;
        Ok(socket)
    }
}

fn send(socket: &Handle, data: &[u8], limit: &i64) -> Result {
    let mut sent = 0;
    // SAFETY: same as above.
    check(unsafe {
        native::NtSendSocket(
            socket.0,
            data.as_ptr(),
            data.len() as u32,
            ptr::null(),
            &mut sent,
            limit,
        )
    })
}

fn receive(socket: &Handle, target: &mut [u8], limit: &i64) -> Option<usize> {
    let mut received = 0;
    // SAFETY: same as above.
    let status = unsafe {
        native::NtReceiveSocket(
            socket.0,
            target.as_mut_ptr(),
            target.len() as u32,
            0,
            ptr::null_mut(),
            &mut received,
            limit,
        )
    };
    (status == Status::SUCCESS).then_some(received as usize)
}

/// What the network has given, waiting for it if the computer has just started.
pub fn network_ready() -> Result<NetworkInformation> {
    const LIMIT: u32 = 15_000;
    let mut information = NetworkInformation::default();
    // SAFETY: the pointers are valid during the call.
    let status = unsafe { native::NtQueryNetwork(&mut information, &milliseconds(LIMIT)) };
    check(status).map_err(|_| error::TRY_AGAIN)?;
    Ok(information)
}

/// What is already known about the network, without waiting.
fn network_now() -> NetworkInformation {
    let mut information = NetworkInformation::default();
    // SAFETY: the pointers are valid during the call.
    unsafe { native::NtQueryNetwork(&mut information, &0) };
    information
}

/// The addresses this computer has or, without a network, that of itself.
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

/// Those only valid in one network carry the number of the card.
fn long_endpoint(address: Ipv6Addr) -> Endpoint {
    let scope = match address.is_unicast_link_local() {
        true => network::CARD,
        false => 0,
    };
    SocketAddr::V6(SocketAddrV6::new(address, 0, 0, scope)).into()
}

/// Which addresses are looked for.
#[derive(Clone, Copy, PartialEq)]
pub enum Version {
    Short,
    Long,
    Both,
}

impl Version {
    /// The one of each version looked for. As in Windows, first the IPv6 one.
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

/// A written address. IPv6 ones can say which card: `fe80::1%2`.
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

/// The addresses of a name, which can also be a written address.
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
    // Without an IPv6 address to go out with, those of others are of no use.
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

/// The IPv4 ones, which are those the old functions understand.
pub fn short_addresses(name: &str) -> Result<Vec<IpAddr>> {
    let found = addresses(name, Version::Short)?;
    Ok(found.iter().map(Endpoint::ip).collect())
}

/// The name of an address.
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

/// `ADDRINFOA` or `ADDRINFOW`, according to the type of the characters.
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

/// Each element of the list, with what it points to.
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
    /// The IPv4 ones, written as IPv6: if there are no others, or as well.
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
        // The name only goes in the first one.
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
        // SAFETY: each element came from `look_up`, inside a `Node`.
        let node = unsafe { Box::from_raw(information.cast::<Node<C>>()) };
        information = node.information.next;
    }
}

pub unsafe fn narrow(text: *const u8) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees it.
    let text = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    Some(text.to_string_lossy().into_owned())
}

pub unsafe fn wide(text: *const u16) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees it.
    let units = unsafe {
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        core::slice::from_raw_parts(text, length)
    };
    Some(String::from_utf16_lossy(units))
}

/// Stores the list. These functions return the error, besides recording it.
unsafe fn deliver<C>(found: Result<*mut Information<C>>, result: *mut *mut Information<C>) -> i32 {
    let (list, error) = match found {
        Ok(list) => (list, 0),
        Err(error) => (ptr::null_mut(), error),
    };
    // SAFETY: the caller guarantees it.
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

/// The same name `GetComputerName` gives.
pub const HOST_NAME: &str = "windrost";

/// Writes a text and its final null, if they fit.
pub unsafe fn copy<C: Copy>(text: &[C], end: C, target: *mut C, size: i32) -> Result {
    if target.is_null() || size as i64 <= text.len() as i64 {
        return Err(error::FAULT);
    }
    // SAFETY: the caller guarantees it.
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

/// An address as `inet_addr` reads them: from one to four parts, in decimal, in hexadecimal with
/// `0x` or in octal with a zero, and the last one fills whatever is missing.
pub fn loose_address(text: &str) -> Option<Ipv4Addr> {
    let number = |part: &str| {
        let (digits, radix) = match part.strip_prefix("0x").or(part.strip_prefix("0X")) {
            Some(digits) => (digits, 16),
            None if part.len() > 1 && part.starts_with('0') => (part, 8),
            None => (part, 10),
        };
        // `from_str_radix` would accept a sign.
        let valid = digits.chars().all(|c| c.is_digit(radix));
        valid.then(|| u32::from_str_radix(digits, radix).ok())?
    };
    let parts: Option<Vec<u32>> = text.split('.').map(number).collect();
    let parts = parts.filter(|parts| parts.len() <= 4)?;
    let (last, first) = parts.split_last()?;
    // The bits left for the last one.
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

/// Returns one if it is an address, zero if not, and -1 if the family is not valid.
unsafe fn parse_address(family: i32, text: Option<String>, target: *mut u8) -> i32 {
    fn put<const N: usize>(address: Option<[u8; N]>, target: *mut u8) -> i32 {
        let Some(address) = address else {
            return 0;
        };
        // SAFETY: guaranteed by the caller of the exported function.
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

/// Writes an address. Returns the same place, or null.
unsafe fn show_address<C: Copy + Default>(
    family: i32,
    address: *const u8,
    encode: fn(&str) -> Vec<C>,
    target: *mut C,
    size: usize,
) -> *const C {
    let result = (|| {
        // SAFETY: guaranteed by the caller of the exported function.
        unsafe {
            let address = match family {
                AF_INET => IpAddr::from(address.cast::<[u8; 4]>().read_unaligned()),
                AF_INET6 => IpAddr::from(address.cast::<[u8; 16]>().read_unaligned()),
                _ => return Err(error::NO_SUCH_FAMILY),
            };
            let text = alloc::format!("{address}");
            // Here, not fitting is an invalid value.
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

/// Where to write a name and how much fits.
type Space<C> = (*mut C, u32);

/// The name of a computer and that of a service, from its address. Returns the error, besides
/// recording it.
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
        // SAFETY: guaranteed by the caller of the exported function.
        unsafe { copy(&encode(text), C::default(), space.0, size) }.map_err(|_| TOO_SMALL)
    };
    let result = (|| {
        // SAFETY: same as above.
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
