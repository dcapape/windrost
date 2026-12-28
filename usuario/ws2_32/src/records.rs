//! The old name functions (`gethostbyname`, `getservbyport`…), which answer with a per-thread
//! record, and the addresses written with their port.

use crate::names::{self, HOST_NAME, copy, narrow, wide};
use crate::socket::{Address, ProtocolInformation};
use crate::{AF_INET, AF_INET6, Result, WSASetLastError, error, finish, native};
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::nt::Endpoint;
use core::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV6};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `HOSTENT`.
#[repr(C)]
pub struct HostEntry {
    pub name: *const u8,
    pub aliases: *const *const u8,
    pub family: i16,
    pub length: i16,
    pub addresses: *const *const [u8; 16],
}

/// 64-bit `SERVENT`.
#[repr(C)]
pub struct ServiceEntry {
    pub name: *const u8,
    pub aliases: *const *const u8,
    pub protocol: *const u8,
    /// In network order.
    pub port: [u8; 2],
}

/// `PROTOENT`.
#[repr(C)]
pub struct ProtocolEntry {
    pub name: *const u8,
    pub aliases: *const *const u8,
    pub number: i16,
}

/// The last thing answered to a thread, with everything it points to.
#[derive(Default)]
struct Answers {
    address: [u8; 16],
    host: Option<Box<HostEntry>>,
    host_name: Vec<u8>,
    /// The IPv4 ones only take up the beginning.
    addresses: Vec<[u8; 16]>,
    list: Vec<*const [u8; 16]>,
    service: Option<Box<ServiceEntry>>,
    service_texts: [Vec<u8>; 2],
    protocol: Option<Box<ProtocolEntry>>,
    protocol_texts: [Vec<u8>; 2],
    protocol_aliases: Vec<*const u8>,
}

/// Empty alias list.
struct NoAliases([*const u8; 1]);
// SAFETY: it is a null that does not change.
unsafe impl Sync for NoAliases {}
static NO_ALIASES: NoAliases = NoAliases([ptr::null()]);

static INDEX: AtomicU32 = AtomicU32::new(0);

pub fn start() {
    // SAFETY: it has no requirements.
    INDEX.store(unsafe { native::TlsAlloc() }, Relaxed);
}

/// A thread that ends releases its own.
pub fn finish_thread() {
    // SAFETY: it is the one that was stored, and nobody uses it any more.
    unsafe {
        let answers = native::TlsGetValue(INDEX.load(Relaxed)) as *mut Answers;
        if !answers.is_null() {
            native::TlsSetValue(INDEX.load(Relaxed), 0);
            drop(Box::from_raw(answers));
        }
    }
}

fn answers<'a>() -> &'a mut Answers {
    let index = INDEX.load(Relaxed);
    // SAFETY: only this thread uses it, and no function here calls another that requests it.
    unsafe {
        let mut known = native::TlsGetValue(index) as *mut Answers;
        if known.is_null() {
            known = Box::into_raw(Box::default());
            native::TlsSetValue(index, known as u64);
        }
        &mut *known
    }
}

fn with_end(text: &str) -> Vec<u8> {
    text.bytes().chain([0]).collect()
}

/// A pointer, or null leaving the error.
fn or_null<T>(result: Result<*const T>) -> *const T {
    result.unwrap_or_else(|error| {
        WSASetLastError(error);
        ptr::null()
    })
}

pub extern "system" fn inet_ntoa(address: u32) -> *const u8 {
    let text = Ipv4Addr::from_octets(address.to_ne_bytes()).to_string();
    let target = &mut answers().address;
    target.fill(0);
    // The longest text, with its null, takes up 16 bytes.
    target[..text.len()].copy_from_slice(text.as_bytes());
    target.as_ptr()
}

// --- Equipos ---

/// They are all of the same family.
fn give_host(name: &str, addresses: &[IpAddr]) -> *const HostEntry {
    let answers = answers();
    answers.host_name = with_end(name);
    let octets = |address: &IpAddr| Endpoint::from(SocketAddr::new(*address, 0)).address;
    answers.addresses = addresses.iter().map(octets).collect();
    let is_long = addresses.iter().any(IpAddr::is_ipv6);
    answers.list = answers.addresses.iter().map(ptr::from_ref).collect();
    answers.list.push(ptr::null());
    let entry = HostEntry {
        name: answers.host_name.as_ptr(),
        aliases: NO_ALIASES.0.as_ptr(),
        family: if is_long { AF_INET6 } else { AF_INET } as i16,
        length: if is_long { 16 } else { 4 },
        addresses: answers.list.as_ptr(),
    };
    &raw const **answers.host.insert(Box::new(entry))
}

pub unsafe extern "system" fn gethostbyname(name: *const u8) -> *const HostEntry {
    let name = unsafe { narrow(name) }.filter(|name| !name.is_empty());
    let name = name.as_deref().unwrap_or(HOST_NAME);
    or_null(names::short_addresses(name).map(|addresses| give_host(name, &addresses)))
}

pub unsafe extern "system" fn gethostbyaddr(
    address: *const u8,
    length: i32,
    family: i32,
) -> *const HostEntry {
    or_null((|| {
        let needed = match family {
            AF_INET => 4,
            AF_INET6 => 16,
            _ => return Err(error::NO_SUCH_FAMILY),
        };
        if address.is_null() || length < needed {
            return Err(error::FAULT);
        }
        // SAFETY: the caller guarantees it.
        let address = unsafe {
            match family {
                AF_INET => IpAddr::from(address.cast::<[u8; 4]>().read_unaligned()),
                _ => IpAddr::from(address.cast::<[u8; 16]>().read_unaligned()),
            }
        };
        let name = names::name_of(address)?;
        Ok(give_host(&name, &[address]))
    })())
}

// --- Services and protocols ---

const TCP: &str = "tcp";
const UDP: &str = "udp";

/// The most common ones, with their port and the protocols they are used with.
const SERVICES: [(&str, u16, &[&str]); 26] = [
    ("echo", 7, &[TCP, UDP]),
    ("ftp-data", 20, &[TCP]),
    ("ftp", 21, &[TCP]),
    ("ssh", 22, &[TCP]),
    ("telnet", 23, &[TCP]),
    ("smtp", 25, &[TCP]),
    ("time", 37, &[TCP, UDP]),
    ("domain", 53, &[TCP, UDP]),
    ("tftp", 69, &[UDP]),
    ("gopher", 70, &[TCP]),
    ("finger", 79, &[TCP]),
    ("http", 80, &[TCP]),
    ("pop3", 110, &[TCP]),
    ("nntp", 119, &[TCP]),
    ("ntp", 123, &[UDP]),
    ("epmap", 135, &[TCP, UDP]),
    ("imap", 143, &[TCP]),
    ("snmp", 161, &[UDP]),
    ("irc", 194, &[TCP]),
    ("ldap", 389, &[TCP]),
    ("https", 443, &[TCP, UDP]),
    ("microsoft-ds", 445, &[TCP, UDP]),
    ("ldaps", 636, &[TCP]),
    ("imaps", 993, &[TCP]),
    ("pop3s", 995, &[TCP]),
    ("ms-wbt-server", 3389, &[TCP, UDP]),
];

type Service = (&'static str, u16, &'static str);

/// The first one that satisfies that, with the requested protocol or with any.
fn find_service(is: impl Fn(&str, u16) -> bool, protocol: Option<&str>) -> Option<Service> {
    SERVICES.iter().find_map(|&(name, port, protocols)| {
        let wanted = |own: &&&str| protocol.is_none_or(|wanted| own.eq_ignore_ascii_case(wanted));
        let protocol = protocols.iter().find(wanted)?;
        is(name, port).then_some((name, port, *protocol))
    })
}

pub fn port_of(name: &str) -> Option<u16> {
    find_service(|own, _| own.eq_ignore_ascii_case(name), None).map(|service| service.1)
}

pub fn service_at(port: u16, datagrams: bool) -> Option<&'static str> {
    let protocol = if datagrams { UDP } else { TCP };
    find_service(|_, own| own == port, Some(protocol)).map(|service| service.0)
}

fn give_service(found: Option<Service>) -> *const ServiceEntry {
    or_null(found.ok_or(error::NO_DATA).map(|(name, port, protocol)| {
        let answers = answers();
        answers.service_texts = [with_end(name), with_end(protocol)];
        let entry = ServiceEntry {
            name: answers.service_texts[0].as_ptr(),
            aliases: NO_ALIASES.0.as_ptr(),
            protocol: answers.service_texts[1].as_ptr(),
            port: port.to_be_bytes(),
        };
        &raw const **answers.service.insert(Box::new(entry))
    }))
}

pub unsafe extern "system" fn getservbyname(
    name: *const u8,
    protocol: *const u8,
) -> *const ServiceEntry {
    let (name, protocol) = unsafe { (narrow(name), narrow(protocol)) };
    let is = |own: &str, _| {
        name.as_deref()
            .is_some_and(|name| own.eq_ignore_ascii_case(name))
    };
    give_service(find_service(is, protocol.as_deref()))
}

pub unsafe extern "system" fn getservbyport(port: i32, protocol: *const u8) -> *const ServiceEntry {
    let port = u16::from_be(port as u16);
    let protocol = unsafe { narrow(protocol) };
    give_service(find_service(|_, own| own == port, protocol.as_deref()))
}

const PROTOCOLS: [(&str, &str, i16); 5] = [
    ("ip", "IP", 0),
    ("icmp", "ICMP", 1),
    ("tcp", "TCP", 6),
    ("udp", "UDP", 17),
    ("ipv6", "IPv6", 41),
];

fn give_protocol(is: impl Fn(&str, &str, i16) -> bool) -> *const ProtocolEntry {
    let found = PROTOCOLS.iter().find(|one| is(one.0, one.1, one.2));
    or_null(found.ok_or(error::NO_DATA).map(|&(name, alias, number)| {
        let answers = answers();
        answers.protocol_texts = [with_end(name), with_end(alias)];
        answers.protocol_aliases = [answers.protocol_texts[1].as_ptr(), ptr::null()].into();
        let entry = ProtocolEntry {
            name: answers.protocol_texts[0].as_ptr(),
            aliases: answers.protocol_aliases.as_ptr(),
            number,
        };
        &raw const **answers.protocol.insert(Box::new(entry))
    }))
}

pub unsafe extern "system" fn getprotobyname(name: *const u8) -> *const ProtocolEntry {
    let name = unsafe { narrow(name) }.unwrap_or_default();
    give_protocol(|own, alias, _| own == name || alias == name)
}

pub extern "system" fn getprotobynumber(number: i32) -> *const ProtocolEntry {
    give_protocol(|_, _, own| own as i32 == number)
}

// --- Addresses with port, written ---

/// `10.0.2.2:80` or `[fe80::1%2]:80`, or without the port if it is zero.
pub fn address_text(endpoint: Endpoint) -> String {
    match (endpoint.port, endpoint.ip(), endpoint.scope) {
        (0, IpAddr::V6(address), scope) if scope != 0 => alloc::format!("{address}%{scope}"),
        (0, address, _) => address.to_string(),
        _ => endpoint.socket().to_string(),
    }
}

unsafe fn write_address(address: *const Address, length: u32) -> Result<String> {
    // SAFETY: guaranteed by the caller of the exported function.
    let endpoint = unsafe { Address::read(address, length as i32)? };
    Ok(address_text(endpoint))
}

/// Writes the text if it fits and, in any case, says how much it takes up with its null.
unsafe fn give_text<C: Copy + Default>(text: &[C], target: *mut C, size: *mut u32) -> Result {
    if size.is_null() {
        return Err(error::FAULT);
    }
    unsafe {
        let space = size.replace(text.len() as u32 + 1);
        copy(
            text,
            C::default(),
            target,
            space.min(i32::MAX as u32) as i32,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAddressToStringW(
    address: *const Address,
    length: u32,
    _protocol: *const ProtocolInformation,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    finish(unsafe { write_address(address, length) }.and_then(|text| {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe { give_text(&text, target, size) }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAddressToStringA(
    address: *const Address,
    length: u32,
    _protocol: *const ProtocolInformation,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    let text = unsafe { write_address(address, length) };
    finish(text.and_then(|text| unsafe { give_text(text.as_bytes(), target, size) }))
}

/// `fe80::1%5`, `[fe80::1%5]` o `[fe80::1%5]:443`.
fn read_long(text: &str) -> Option<SocketAddrV6> {
    if let Ok(address) = text.parse() {
        return Some(address);
    }
    let inside = text
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'));
    let text = inside.unwrap_or(text);
    let (address, scope) = match text.split_once('%') {
        Some((address, scope)) => (address, scope.parse().ok()?),
        None => (text, 0),
    };
    Some(SocketAddrV6::new(address.parse().ok()?, 0, 0, scope))
}

unsafe fn read_address(
    text: Option<String>,
    family: i32,
    target: *mut Address,
    length: *mut i32,
) -> i32 {
    finish((|| {
        match family {
            AF_INET => {}
            AF_INET6 => {
                let address = text.and_then(|text| read_long(&text));
                let address = address.ok_or(error::INVALID)?;
                // SAFETY: the caller guarantees it.
                return unsafe {
                    Address::new(SocketAddr::V6(address).into()).write(target, length)
                };
            }
            _ => return Err(error::NO_SUCH_FAMILY),
        }
        let text = text.ok_or(error::INVALID)?;
        let (address, port) = match text.split_once(':') {
            Some((address, port)) => (address, port.parse().ok().filter(|port| *port > 0)),
            None => (&text[..], Some(0)),
        };
        let address = names::loose_address(address).zip(port);
        let (address, port) = address.ok_or(error::INVALID)?;
        // SAFETY: the caller guarantees it.
        unsafe { Address::new(SocketAddr::new(address.into(), port).into()).write(target, length) }
    })())
}

pub unsafe extern "system" fn WSAStringToAddressW(
    text: *const u16,
    family: i32,
    _protocol: *const ProtocolInformation,
    target: *mut Address,
    length: *mut i32,
) -> i32 {
    unsafe { read_address(wide(text), family, target, length) }
}

pub unsafe extern "system" fn WSAStringToAddressA(
    text: *const u8,
    family: i32,
    _protocol: *const ProtocolInformation,
    target: *mut Address,
    length: *mut i32,
) -> i32 {
    unsafe { read_address(narrow(text), family, target, length) }
}

// --- Finding computers and services on the network ---
//
// There is nobody to announce them: it is as if none were found.

const SERVICE_NOT_FOUND: i32 = 10108;
const INVALID_HANDLE: i32 = 6;

#[unsafe(no_mangle)]
pub extern "system" fn WSALookupServiceBeginW(_query: u64, _flags: u32, lookup: *mut u64) -> i32 {
    finish(Err(match lookup.is_null() {
        true => error::FAULT,
        false => SERVICE_NOT_FOUND,
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn WSALookupServiceBeginA(query: u64, flags: u32, lookup: *mut u64) -> i32 {
    WSALookupServiceBeginW(query, flags, lookup)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSALookupServiceNextW(
    _lookup: u64,
    _flags: u32,
    _size: *mut u32,
    _target: *mut u8,
) -> i32 {
    finish(Err(INVALID_HANDLE))
}

#[unsafe(no_mangle)]
pub extern "system" fn WSALookupServiceNextA(
    lookup: u64,
    flags: u32,
    size: *mut u32,
    target: *mut u8,
) -> i32 {
    WSALookupServiceNextW(lookup, flags, size, target)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSALookupServiceEnd(_lookup: u64) -> i32 {
    finish(Err(INVALID_HANDLE))
}

/// Anunciar uno propio.
#[unsafe(no_mangle)]
pub extern "system" fn WSASetServiceW(_service: u64, _operation: i32, _flags: u32) -> i32 {
    finish(Err(SERVICE_NOT_FOUND))
}

#[unsafe(no_mangle)]
pub extern "system" fn WSASetServiceA(service: u64, operation: i32, flags: u32) -> i32 {
    WSASetServiceW(service, operation, flags)
}

// --- Changing the byte order ---

macro_rules! swap {
    ($($name:ident: $type:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(socket: u64, value: $type, target: *mut $type) -> i32 {
            finish(crate::socket::check_socket(socket).and_then(|()| {
                if target.is_null() {
                    return Err(error::FAULT);
                }
                // SAFETY: the caller guarantees it.
                unsafe { *target = value.to_be() };
                Ok(())
            }))
        }
    )* };
}

swap! {
    WSAHtonl: u32;
    WSAHtons: u16;
    WSANtohl: u32;
    WSANtohs: u16;
}
