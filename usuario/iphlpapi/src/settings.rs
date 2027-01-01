//! What someone chooses for the card: a fixed address, whom to ask for names, how it is called and
//! whether it is on. The kernel uses it and the registry keeps it, where Windows does except for
//! what Windows keeps in formats of its own.

use crate::interfaces::Guid;
use crate::{Card, NO_WAIT, NtSetNetwork, TYPE_LOOPBACK, all_cards, error, network_now};
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::nt::{Endpoint, NetworkSettings, StaticRoute, Status, network};
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use core::ptr;

pub const MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
const SHORT: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
const LONG: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\Interfaces";
/// The network cards, in the class with that number.
const NAMES: &str =
    r"SYSTEM\CurrentControlSet\Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}";
/// The one of the only card, in `Card::id`.
const CARD: &str = "{00000000-0000-0000-0000-000000000002}";

/// Those that `route -p add` saves: in the name of each value, the network, its mask or how many
/// bits it has, the router and the metric.
const ROUTES: [&str; 2] = [
    r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\PersistentRoutes",
    r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\PersistentRoutes",
];

pub const TEXT: u32 = 1;
pub const NUMBER: u32 = 4;
const TEXTS: u32 = 7;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegOpenKeyExW(key: u64, path: *const u16, options: u32, access: u32, new: *mut u64) -> u32;
    fn RegEnumValueW(
        key: u64,
        index: u32,
        name: *mut u16,
        length: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn RegDeleteKeyValueW(key: u64, path: *const u16, name: *const u16) -> u32;
    fn Sleep(ms: u32);
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The first text of a value, or none if there is no such value.
pub fn read(path: &str, name: &str) -> Option<String> {
    const ANY_TEXT: u32 = 0x2 | 0x20;
    let (path, name) = (wide(path), wide(name));
    let mut data = [0u16; 256];
    let mut size = size_of_val(&data) as u32;
    // SAFETY: the texts end in a null and the size of the room is given.
    let status = unsafe {
        let (path, name) = (path.as_ptr(), name.as_ptr());
        let target = data.as_mut_ptr().cast();
        RegGetValueW(
            MACHINE,
            path,
            name,
            ANY_TEXT,
            ptr::null_mut(),
            target,
            &mut size,
        )
    };
    let end = data.iter().position(|&unit| unit == 0)?;
    (status == 0 && end > 0).then(|| String::from_utf16_lossy(&data[..end]))
}

pub fn read_number(path: &str, name: &str) -> Option<u32> {
    const ONLY_DWORD: u32 = 0x10;
    let (path, name) = (wide(path), wide(name));
    let (mut number, mut size) = (0u32, 4);
    // SAFETY: same as above.
    let status = unsafe {
        let (path, name) = (path.as_ptr(), name.as_ptr());
        let target = (&raw mut number).cast();
        RegGetValueW(
            MACHINE,
            path,
            name,
            ONLY_DWORD,
            ptr::null_mut(),
            target,
            &mut size,
        )
    };
    (status == 0).then_some(number)
}

pub fn write(path: &str, name: &str, kind: u32, data: &[u8]) -> u32 {
    let (path, name) = (wide(path), wide(name));
    // SAFETY: the texts end in a null, and the size is that of the data.
    unsafe {
        let (path, name) = (path.as_ptr(), name.as_ptr());
        RegSetKeyValueW(MACHINE, path, name, kind, data.as_ptr(), data.len() as u32)
    }
}

/// An empty text removes the value.
pub fn write_text(path: &str, name: &str, kind: u32, text: &str) -> u32 {
    if text.is_empty() {
        let (path, name) = (wide(path), wide(name));
        // SAFETY: the texts end in a null.
        return match unsafe { RegDeleteKeyValueW(MACHINE, path.as_ptr(), name.as_ptr()) } {
            error::FILE_NOT_FOUND => 0,
            status => status,
        };
    }
    let mut units = wide(text);
    if kind == TEXTS {
        units.push(0);
    }
    let data: Vec<u8> = units.into_iter().flat_map(u16::to_le_bytes).collect();
    write(path, name, kind, &data)
}

/// Addresses as they are written, without those that are zero.
fn list<T: Into<IpAddr>>(all: impl IntoIterator<Item = T>) -> String {
    let all = all.into_iter().map(Into::into);
    let all: Vec<String> = all
        .filter(|one: &IpAddr| !one.is_unspecified())
        .map(|one| one.to_string())
        .collect();
    all.join(",")
}

/// The first two addresses of a list, which can be separated in any way.
fn split<T: core::str::FromStr + Copy>(text: &str, none: T) -> Option<[T; 2]> {
    let mut found = [none; 2];
    let all = text.split([',', ' ', ';']).filter(|one| !one.is_empty());
    for (place, one) in found.iter_mut().zip(all) {
        *place = one.parse().ok()?;
    }
    Some(found)
}

fn save(settings: &NetworkSettings) -> u32 {
    let short = alloc::format!(r"{SHORT}\{CARD}");
    let long = alloc::format!(r"{LONG}\{CARD}");
    let name = alloc::format!(r"{NAMES}\{CARD}\Connection");
    let end = settings.name.iter().position(|&unit| unit == 0);
    let own_name = String::from_utf16_lossy(&settings.name[..end.unwrap_or(0)]);
    let is_automatic = settings.address == [0; 4];
    let one = |address: [u8; 4]| list([Ipv4Addr::from(address)]);
    let long_address = match settings.long_address {
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] => String::new(),
        address => alloc::format!("{}/{}", Ipv6Addr::from(address), settings.long_length),
    };
    let texts = [
        (&short, "IPAddress", TEXTS, one(settings.address)),
        (&short, "SubnetMask", TEXTS, one(settings.mask)),
        (&short, "DefaultGateway", TEXTS, one(settings.gateway)),
        (&short, "NameServer", TEXT, list(settings.dns)),
        (&long, "IPAddress", TEXTS, long_address),
        (
            &long,
            "DefaultGateway",
            TEXTS,
            list([settings.long_gateway]),
        ),
        (&long, "NameServer", TEXT, list(settings.long_dns)),
        (&name, "Name", TEXT, own_name),
    ];
    let numbers = [
        (&short, "EnableDHCP", is_automatic as u32),
        (&short, "Disabled", settings.is_off),
    ];
    let texts = texts
        .iter()
        .map(|(path, name, kind, text)| write_text(path, name, *kind, text));
    let numbers = numbers
        .iter()
        .map(|(path, name, number)| write(path, name, NUMBER, &number.to_le_bytes()));
    // All of them, even if one fails.
    texts
        .chain(numbers)
        .fold(0, |first, status| if first != 0 { first } else { status })
}

/// What was saved. What cannot be understood is as if it was not there.
fn load() -> NetworkSettings {
    let short = alloc::format!(r"{SHORT}\{CARD}");
    let long = alloc::format!(r"{LONG}\{CARD}");
    let mut settings = NetworkSettings {
        is_off: (read_number(&short, "Disabled").unwrap_or(0) != 0) as u32,
        ..NetworkSettings::NONE
    };
    let one = |name| read(&short, name)?.parse::<Ipv4Addr>().ok();
    if read_number(&short, "EnableDHCP") == Some(0)
        && let (Some(address), Some(mask)) = (one("IPAddress"), one("SubnetMask"))
    {
        settings.address = address.octets();
        settings.mask = mask.octets();
        settings.gateway = one("DefaultGateway").map_or([0; 4], |one| one.octets());
    }
    let names = read(&short, "NameServer");
    if let Some(names) = names.and_then(|names| split(&names, Ipv4Addr::UNSPECIFIED)) {
        settings.dns = names.map(|one| one.octets());
    }
    let address = read(&long, "IPAddress");
    if let Some((address, length)) = address.as_deref().and_then(|text| text.split_once('/'))
        && let (Ok(address), Ok(length)) = (address.parse::<Ipv6Addr>(), length.parse())
    {
        settings.long_address = address.octets();
        settings.long_length = length;
    }
    let gateway = read(&long, "DefaultGateway").and_then(|text| text.parse::<Ipv6Addr>().ok());
    settings.long_gateway = gateway.map_or([0; 16], |one| one.octets());
    let names = read(&long, "NameServer");
    if let Some(names) = names.and_then(|names| split(&names, Ipv6Addr::UNSPECIFIED)) {
        settings.long_dns = names.map(|one| one.octets());
    }
    if let Some(name) = read(&alloc::format!(r"{NAMES}\{CARD}\Connection"), "Name") {
        set_name(&mut settings, &name);
    }
    settings
}

fn set_name(settings: &mut NetworkSettings, name: &str) {
    settings.name = [0; 40];
    let room = settings.name.len() - 1;
    for (place, unit) in settings.name[..room].iter_mut().zip(name.encode_utf16()) {
        *place = unit;
    }
}

pub fn ask(operation: u32, settings: *const NetworkSettings) -> u32 {
    // SAFETY: the pointer is valid during the call, or is not looked at.
    match unsafe { NtSetNetwork(operation, settings) } {
        Status::SUCCESS => 0,
        Status::INVALID_PARAMETER => error::INVALID_PARAMETER,
        Status::ADDRESS_ALREADY_EXISTS => error::OBJECT_ALREADY_EXISTS,
        Status::NETWORK_UNREACHABLE => error::NETWORK_UNREACHABLE,
        Status::QUOTA_EXCEEDED => error::NO_SYSTEM_RESOURCES,
        _ => error::NOT_FOUND,
    }
}

/// `operation` is one of those of `network` about routes.
pub fn change_route(operation: u32, route: &StaticRoute) -> u32 {
    ask(operation, ptr::from_ref(route).cast())
}

/// A saved route, from the name of its value.
fn read_route(text: &str) -> Option<StaticRoute> {
    let mut parts = text.split(',').map(str::trim);
    let mut next = || parts.next();
    let (to, length, through, metric) = (next()?, next()?, next()?, next()?);
    let (to, through): (IpAddr, IpAddr) = (to.parse().ok()?, through.parse().ok()?);
    let octets = |address: IpAddr| {
        let mut whole = [0; 16];
        match address {
            IpAddr::V4(address) => whole[..4].copy_from_slice(&address.octets()),
            IpAddr::V6(address) => whole = address.octets(),
        }
        whole
    };
    let length = match to {
        IpAddr::V4(_) => length.parse::<Ipv4Addr>().ok()?.to_bits().leading_ones(),
        IpAddr::V6(_) => length.parse().ok()?,
    };
    (to.is_ipv4() == through.is_ipv4()).then(|| StaticRoute {
        to: octets(to),
        through: octets(through),
        family: if to.is_ipv4() {
            Endpoint::V4
        } else {
            Endpoint::V6
        },
        length: length as u16,
        metric: metric.parse().unwrap_or(1),
    })
}

/// Uses the saved routes. One that makes no sense does not spoil the others.
fn load_routes() {
    const READ: u32 = 0x2_0019;
    for path in ROUTES {
        let path = wide(path);
        let mut key = 0;
        // SAFETY: the text ends in a null, and the key is closed at the end.
        unsafe {
            if RegOpenKeyExW(MACHINE, path.as_ptr(), 0, READ, &mut key) != 0 {
                continue;
            }
            for index in 0.. {
                let mut name = [0u16; 256];
                let mut length = name.len() as u32;
                let none = ptr::null_mut;
                let place = name.as_mut_ptr();
                match RegEnumValueW(
                    key,
                    index,
                    place,
                    &mut length,
                    none(),
                    none(),
                    ptr::null_mut(),
                    none(),
                ) {
                    0 => {}
                    error::NO_MORE_ITEMS => break,
                    // Too long to be a route.
                    _ if index < 1000 => continue,
                    _ => break,
                }
                let text = String::from_utf16_lossy(&name[..length as usize]);
                if let Some(route) = read_route(&text) {
                    change_route(network::KEEP_ROUTE, &route);
                }
            }
            RegCloseKey(key);
        }
    }
}

/// Only in windrost: uses some settings from now on, and also after restarting.
///
/// # Safety
///
/// `settings` can be read.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSetNetwork(settings: *const NetworkSettings) -> u32 {
    if settings.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    let settings = unsafe { settings.read_unaligned() };
    match ask(network::SET, &settings) {
        0 => save(&settings),
        error => error,
    }
}

/// Only in windrost: uses the saved ones. It is done when starting.
#[unsafe(no_mangle)]
pub extern "system" fn MiosLoadNetwork() -> u32 {
    let settings = load();
    load_routes();
    match ask(network::SET, &settings) {
        // They have been changed by hand, and make no sense: the rest may.
        error::INVALID_PARAMETER => {
            let usable = NetworkSettings {
                is_off: settings.is_off,
                dns: settings.dns,
                long_dns: settings.long_dns,
                name: settings.name,
                ..NetworkSettings::NONE
            };
            ask(network::SET, &usable)
        }
        status => status,
    }
}

// --- DHCP ---

fn has_card(index: u32) -> bool {
    let is_it = |card: &Card| card.index == index && card.kind != TYPE_LOOPBACK;
    all_cards(NO_WAIT).iter().any(is_it)
}

/// Waits for the server to answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IpRenewAddress(map: *const crate::old::Map) -> u32 {
    const TURN: u32 = 50;
    const TURNS: u32 = 10_000 / TURN;
    const TIMEOUT: u32 = 121;
    if map.is_null() {
        return error::INVALID_PARAMETER;
    }
    // Having given the address back, there is no card to be found: only its number is looked at.
    // SAFETY: the caller guarantees it.
    if unsafe { (*map).index } != comun::nt::network::CARD {
        return error::INVALID_PARAMETER;
    }
    let leases = || network_now().map_or(0, |found| found.leases);
    let before = leases();
    let status = ask(network::RENEW, ptr::null());
    if status != 0 {
        return status;
    }
    for _ in 0..TURNS {
        // SAFETY: it has no requirements.
        unsafe { Sleep(TURN) };
        // Without an address it is zero.
        if ![0, before].contains(&leases()) {
            return 0;
        }
    }
    TIMEOUT
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IpReleaseAddress(map: *const crate::old::Map) -> u32 {
    // SAFETY: the caller guarantees it.
    if map.is_null() || !has_card(unsafe { (*map).index }) {
        return error::INVALID_PARAMETER;
    }
    ask(network::RELEASE, ptr::null())
}

// --- Whom to ask for names ---

/// `DNS_INTERFACE_SETTINGS`.
#[repr(C)]
pub struct Names {
    version: u32,
    flags: u64,
    domain: *mut u16,
    servers: *mut u16,
    search: *mut u16,
    registration: u32,
    registers_name: u32,
    multicast: u32,
    queries_name: u32,
    profile_servers: *mut u16,
}

const IS_LONG: u64 = 1;
const HAS_SERVERS: u64 = 2;

fn is_card(guid: *const Guid) -> bool {
    // SAFETY: the caller guarantees it.
    let guid = (!guid.is_null()).then(|| unsafe { guid.read_unaligned() });
    let mut cards = all_cards(NO_WAIT).into_iter();
    cards.any(|card| card.kind != TYPE_LOOPBACK && Some(card.guid()) == guid)
}

/// The chosen ones: without them, there is no text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetInterfaceDnsSettings(
    guid: *const Guid,
    target: *mut Names,
) -> u32 {
    if target.is_null() || !is_card(guid) {
        return error::INVALID_PARAMETER;
    }
    let settings = network_now().map_or(NetworkSettings::NONE, |found| found.settings);
    // SAFETY: the caller guarantees it.
    unsafe {
        let asked = &mut *target;
        let servers = match asked.flags & IS_LONG {
            0 => list(settings.dns),
            _ => list(settings.long_dns),
        };
        (asked.domain, asked.search) = (ptr::null_mut(), ptr::null_mut());
        (asked.servers, asked.profile_servers) = (ptr::null_mut(), ptr::null_mut());
        (asked.registration, asked.registers_name) = (0, 0);
        (asked.multicast, asked.queries_name) = (0, 0);
        if !servers.is_empty() {
            asked.flags |= HAS_SERVERS;
            asked.servers = Box::into_raw(wide(&servers).into_boxed_slice()).cast();
        }
    }
    0
}

/// # Safety
///
/// It comes from `GetInterfaceDnsSettings`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeInterfaceDnsSettings(settings: *mut Names) {
    if settings.is_null() {
        return;
    }
    // SAFETY: the only text it can have was made there, with only one null, at the end.
    unsafe {
        let text = core::mem::replace(&mut (*settings).servers, ptr::null_mut());
        if !text.is_null() {
            let mut size = 1;
            while *text.add(size - 1) != 0 {
                size += 1;
            }
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(text, size)));
        }
    }
}

/// An empty text leaves it to the network again.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetInterfaceDnsSettings(
    guid: *const Guid,
    source: *const Names,
) -> u32 {
    if source.is_null() || !is_card(guid) {
        return error::INVALID_PARAMETER;
    }
    let Some(found) = network_now() else {
        return error::NOT_FOUND;
    };
    let mut settings = found.settings;
    // SAFETY: the caller guarantees it.
    unsafe {
        let source = &*source;
        if source.flags & HAS_SERVERS == 0 {
            return 0;
        }
        let mut text = String::new();
        if !source.servers.is_null() {
            let mut size = 0;
            while *source.servers.add(size) != 0 {
                size += 1;
            }
            text = String::from_utf16_lossy(core::slice::from_raw_parts(source.servers, size));
        }
        if source.flags & IS_LONG == 0 {
            let Some(names) = split(&text, Ipv4Addr::UNSPECIFIED) else {
                return error::INVALID_PARAMETER;
            };
            settings.dns = names.map(|one| one.octets());
        } else {
            let Some(names) = split(&text, Ipv6Addr::UNSPECIFIED) else {
                return error::INVALID_PARAMETER;
            };
            settings.long_dns = names.map(|one| one.octets());
        }
        MiosSetNetwork(&settings)
    }
}
