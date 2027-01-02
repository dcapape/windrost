//! `iphlpapi.dll` of windrost: which network cards there are and how they are configured. There is at
//! most one, besides the one that every machine has for itself (`127.0.0.1`).

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    ConnectionInformation, Endpoint, LongInformation, Neighbor, NetworkCounters,
    NetworkInformation, NetworkSettings, Status, Traffic, network, system,
};
use core::alloc::Layout;
use core::mem::offset_of;
use core::net::{IpAddr, Ipv6Addr, SocketAddr};
use core::ptr;

comun::runtime!();

mod changes;
mod dhcp;
mod echo;
mod interfaces;
mod leftover;
mod networks;
mod old;
mod routes;
mod settings;
mod wlan;

mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const INVALID_HANDLE: u32 = 6;
    pub const OPEN_FAILED: u32 = 110;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const IO_PENDING: u32 = 997;
    pub const BAD_ARGUMENTS: u32 = 160;
    pub const NOT_FOUND: u32 = 1168;
    pub const NETWORK_UNREACHABLE: u32 = 1231;
    pub const BUFFER_OVERFLOW: u32 = 111;
    pub const NOT_ENOUGH_MEMORY: u32 = 8;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const CALL_NOT_IMPLEMENTED: u32 = 120;
    pub const NO_DATA: u32 = 232;
    pub const SERVICE_NOT_ACTIVE: u32 = 1062;
    pub const NO_SYSTEM_RESOURCES: u32 = 1450;
    pub const NO_MORE_ITEMS: u32 = 259;
    pub const OBJECT_ALREADY_EXISTS: u32 = 5010;
}

const AF_UNSPEC: u32 = 0;
const AF_INET: u16 = 2;
const AF_INET6: u32 = 23;
const TYPE_ETHERNET: u32 = 6;
const TYPE_LOOPBACK: u32 = 24;
const TYPE_WIRELESS: u32 = 71;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64) -> Status;
    fn NtSetNetwork(operation: u32, settings: *const NetworkSettings) -> Status;
    fn NtQueryNetworkCounters(counters: *mut NetworkCounters) -> Status;
    fn NtQuerySystemInformation(class: u32, buffer: *mut u8, size: u32, needed: *mut u32)
    -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

fn set_error(error: u32) {
    // SAFETY: it only changes the thread's error.
    unsafe { SetLastError(error) };
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_iphlpapi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// `SOCKADDR_INET`: both versions fit.
#[repr(C, align(4))]
#[derive(Clone, Copy, Default)]
pub struct Address {
    family: u16,
    port: [u8; 2],
    data: [u8; 24],
}

impl Address {
    const SHORT: u32 = 16;
    const LONG: u32 = 28;

    /// The size of its own.
    fn size(&self) -> u32 {
        match self.family {
            Endpoint::V6 => Self::LONG,
            _ => Self::SHORT,
        }
    }

    /// `None` if it is of neither.
    ///
    /// # Safety
    ///
    /// As many bytes as the one of its family takes must be readable.
    unsafe fn read(from: *const Self) -> Option<Endpoint> {
        let mut read = Self::default();
        // SAFETY: the caller guarantees it.
        unsafe {
            read.family = from.cast::<u16>().read_unaligned();
            if ![Endpoint::V4, Endpoint::V6].contains(&read.family) {
                return None;
            }
            let size = read.size() as usize;
            ptr::from_mut(&mut read)
                .cast::<u8>()
                .copy_from_nonoverlapping(from.cast(), size);
        }
        let mut endpoint = Endpoint {
            port: u16::from_be_bytes(read.port),
            family: read.family,
            ..Endpoint::default()
        };
        if read.family == Endpoint::V6 {
            endpoint.address.copy_from_slice(&read.data[4..20]);
            let scope = read.data[20..].first_chunk().expect("quedan cuatro bytes");
            endpoint.scope = u32::from_ne_bytes(*scope);
        } else {
            endpoint.address[..4].copy_from_slice(&read.data[..4]);
        }
        Some(endpoint)
    }
}

impl From<Endpoint> for Address {
    fn from(from: Endpoint) -> Self {
        let mut data = [0; 24];
        if from.family == Endpoint::V6 {
            data[4..20].copy_from_slice(&from.address);
            data[20..].copy_from_slice(&from.scope.to_ne_bytes());
        } else {
            data[..4].copy_from_slice(&from.address[..4]);
        }
        Self {
            family: from.family,
            port: from.port.to_be_bytes(),
            data,
        }
    }
}

/// An address without a port. Those that are only valid in their network say which card they belong
/// to.
fn endpoint(address: IpAddr, card: u32) -> Endpoint {
    let is_near = matches!(address, IpAddr::V6(address) if address.is_unicast_link_local());
    Endpoint {
        scope: if is_near { card } else { 0 },
        ..SocketAddr::new(address, 0).into()
    }
}

/// `SOCKET_ADDRESS`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Pointer {
    address: u64,
    length: u32,
}

const NOWHERE: Pointer = Pointer {
    address: 0,
    length: 0,
};

/// `IP_ADAPTER_UNICAST_ADDRESS_LH`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Unicast {
    length: u32,
    flags: u32,
    next: u64,
    address: Pointer,
    prefix_origin: u32,
    suffix_origin: u32,
    state: u32,
    valid_lifetime: u32,
    preferred_lifetime: u32,
    lease_lifetime: u32,
    prefix_length: u8,
}

/// `IP_ADAPTER_DNS_SERVER_ADDRESS_XP`, and the same for gateways.
#[repr(C)]
#[derive(Clone, Copy)]
struct Server {
    length: u32,
    reserved: u32,
    next: u64,
    address: Pointer,
}

/// `IP_ADAPTER_ADDRESSES_LH`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
    length: u32,
    index: u32,
    next: u64,
    name: u64,
    unicast: u64,
    anycast: u64,
    multicast: u64,
    dns: u64,
    dns_suffix: u64,
    description: u64,
    friendly_name: u64,
    physical_address: [u8; 8],
    physical_length: u32,
    flags: u32,
    mtu: u32,
    kind: u32,
    status: u32,
    index_v6: u32,
    zones: [u32; 16],
    prefix: u64,
    transmit_speed: u64,
    receive_speed: u64,
    wins: u64,
    gateway: u64,
    metric: u32,
    metric_v6: u32,
    luid: u64,
    dhcp_server: Pointer,
    compartment: u32,
    network: [u32; 4],
    connection: u32,
    tunnel: u32,
    dhcp_v6_server: Pointer,
    dhcp_v6_id: [u8; 130],
    dhcp_v6_id_length: u32,
    dhcp_v6_association: u32,
    dns_suffixes: u64,
}

const _: () = {
    assert!(size_of::<Adapter>() == 448 && size_of::<Unicast>() == 64);
    assert!(offset_of!(Adapter, luid) == 224 && offset_of!(Adapter, gateway) == 208);
};

/// How many addresses fit: the IPv4 one, the one of the network itself and those of the router.
const UNICASTS: usize = 6;
/// How many servers of names: two of each version.
const NAMERS: usize = 4;
/// And ways out, one of each.
const GATEWAYS: usize = 2;

/// A card with everything it points to, which travels together in the memory of the program.
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    adapter: Adapter,
    unicast: [Unicast; UNICASTS],
    dns: [Server; NAMERS],
    gateways: [Server; GATEWAYS],
    /// Those of the ones above, in that order.
    addresses: [Address; UNICASTS + NAMERS + GATEWAYS],
    /// The identifier of the card, in the form of a GUID.
    name: [u8; 40],
    alias: [u16; 40],
    text: [u16; 24],
}

/// An address of a card, and where it came from.
#[derive(Clone, Copy)]
struct Own {
    address: IpAddr,
    /// How many bits belong to the network.
    length: u8,
    prefix_origin: u32,
    suffix_origin: u32,
    valid: u32,
    preferred: u32,
}

mod origin {
    pub const MANUAL: u32 = 1;
    pub const WELL_KNOWN: u32 = 2;
    pub const DHCP: u32 = 3;
    pub const ROUTER: u32 = 4;
    pub const PHYSICAL_ADDRESS: u32 = 4;
}

/// What is reported of each card.
struct Card {
    index: u32,
    kind: u32,
    /// What it is, and how the user calls it.
    text: &'static str,
    alias: String,
    /// Someone has switched it off.
    is_off: bool,
    /// It is on, but in no network.
    is_down: bool,
    /// The IPv4 address comes from the network.
    is_automatic: bool,
    mac: Option<[u8; 6]>,
    /// Zeros if there is none yet.
    address: [u8; 4],
    mask: [u8; 4],
    dns: Vec<[u8; 4]>,
    gateway: Option<[u8; 4]>,
    /// The IPv6 ones.
    long: Vec<Own>,
    long_dns: Vec<Ipv6Addr>,
    long_gateway: Option<Ipv6Addr>,
    /// Someone has chosen it.
    is_long_gateway_manual: bool,
    traffic: Traffic,
}

fn luid(kind: u32, index: u32) -> u64 {
    (kind as u64) << 48 | (index as u64) << 24
}

/// At startup, the address may take a while to arrive. Units of 100 ns.
const PATIENT: i64 = -5 * 10_000_000;
const NO_WAIT: i64 = 0;

fn known_long(address: [u8; 16]) -> Option<Ipv6Addr> {
    (address != [0; 16]).then(|| address.into())
}

/// The one of the network itself, those that the router has allowed and the chosen one.
fn long_addresses(found: &LongInformation, chosen: [u8; 16]) -> Vec<Own> {
    let near = known_long(found.local).map(|address| Own {
        address: address.into(),
        length: 64,
        prefix_origin: origin::WELL_KNOWN,
        suffix_origin: origin::PHYSICAL_ADDRESS,
        valid: u32::MAX,
        preferred: u32::MAX,
    });
    let given = found.addresses.iter().filter(|one| one.length != 0);
    let given = given.map(|one| {
        let (prefix_origin, suffix_origin) = match one.address == chosen {
            true => (origin::MANUAL, origin::MANUAL),
            false => (origin::ROUTER, origin::PHYSICAL_ADDRESS),
        };
        Own {
            address: Ipv6Addr::from(one.address).into(),
            length: one.length as u8,
            prefix_origin,
            suffix_origin,
            valid: one.valid,
            preferred: one.preferred,
        }
    });
    near.into_iter().chain(given).collect()
}

/// What the kernel knows of the network. It waits until that time for an address, and without one
/// says the rest.
fn network_within(limit: i64) -> Option<NetworkInformation> {
    let mut found = NetworkInformation::default();
    // SAFETY: the pointers are valid during the call.
    let status = unsafe { NtQueryNetwork(&mut found, &limit) };
    [Status::SUCCESS, Status::TIMEOUT]
        .contains(&status)
        .then_some(found)
}

fn network_now() -> Option<NetworkInformation> {
    network_within(NO_WAIT)
}

/// The computers of this network whose card the kernel knows.
fn neighbors() -> Vec<Neighbor> {
    let all = network_now().map_or_else(Vec::new, |found| found.neighbors.to_vec());
    all.into_iter().filter(|one| one.family != 0).collect()
}

/// How the user calls the card.
fn alias(settings: &NetworkSettings, is_wireless: bool) -> String {
    let name = &settings.name;
    let end = name.iter().position(|&unit| unit == 0).unwrap_or(0);
    match end {
        0 if is_wireless => "Wi-Fi".into(),
        0 => "Ethernet".into(),
        end => String::from_utf16_lossy(&name[..end]),
    }
}

/// Those that are on.
fn cards(limit: i64) -> Vec<Card> {
    let mut cards = all_cards(limit);
    cards.retain(|card| !card.is_off);
    cards
}

fn all_cards(limit: i64) -> Vec<Card> {
    let mut cards = Vec::new();
    if let Some(found) = network_within(limit) {
        let known = |address: [u8; 4]| (address != [0; 4]).then_some(address);
        let dns = [found.dns, found.other_dns].into_iter().filter_map(known);
        let long_dns = [found.long.dns, found.long.other_dns].into_iter();
        let settings = &found.settings;
        let is_wireless = found.flags & network::IS_WIRELESS != 0;
        cards.push(Card {
            index: network::CARD,
            kind: if is_wireless {
                TYPE_WIRELESS
            } else {
                TYPE_ETHERNET
            },
            text: if is_wireless {
                wlan::DESCRIPTION
            } else {
                "Intel(R) PRO/1000"
            },
            alias: alias(settings, is_wireless),
            is_off: settings.is_off != 0,
            is_down: found.flags & network::IS_DOWN != 0,
            is_automatic: settings.address == [0; 4],
            mac: Some(found.mac),
            address: found.address,
            mask: found.mask,
            dns: dns.collect(),
            gateway: known(found.gateway),
            long: long_addresses(&found.long, settings.long_address),
            long_dns: long_dns.filter_map(known_long).collect(),
            long_gateway: known_long(found.long.gateway),
            is_long_gateway_manual: settings.long_gateway != [0; 16],
            traffic: found.traffic,
        });
    }
    cards.push(Card {
        index: 1,
        kind: TYPE_LOOPBACK,
        text: "Software Loopback Interface 1",
        alias: "Loopback Pseudo-Interface 1".into(),
        is_off: false,
        is_down: false,
        is_automatic: false,
        mac: None,
        address: [127, 0, 0, 1],
        mask: [255, 0, 0, 0],
        dns: Vec::new(),
        gateway: None,
        long: [Own {
            address: Ipv6Addr::LOCALHOST.into(),
            length: 128,
            prefix_origin: origin::WELL_KNOWN,
            suffix_origin: origin::WELL_KNOWN,
            valid: u32::MAX,
            preferred: u32::MAX,
        }]
        .into(),
        long_dns: Vec::new(),
        long_gateway: None,
        is_long_gateway_manual: false,
        traffic: Traffic::default(),
    });
    cards
}

impl Card {
    /// The identifier, in the form of a GUID.
    fn id(&self) -> alloc::string::String {
        alloc::format!("{{00000000-0000-0000-0000-{:012X}}}", self.index)
    }

    /// The IPv4 one, if there is one already.
    fn short(&self) -> Option<Own> {
        let origin = match self.is_automatic {
            true => origin::DHCP,
            false => origin::MANUAL,
        };
        (self.address != [0; 4]).then(|| Own {
            address: self.address.into(),
            length: u32::from_be_bytes(self.mask).count_ones() as u8,
            prefix_origin: origin,
            suffix_origin: origin,
            valid: u32::MAX,
            preferred: u32::MAX,
        })
    }

    /// `base` is where it will end up, to calculate the pointers.
    fn entry(&self, base: u64, next: u64, family: u32, flags: u32) -> Entry {
        const SKIP_UNICAST: u32 = 0x1;
        const SKIP_DNS: u32 = 0x8;
        const INCLUDE_GATEWAYS: u32 = 0x80;
        const DHCP_ENABLED: u32 = 0x4;
        const IPV4_ENABLED: u32 = 0x80;
        const IPV6_ENABLED: u32 = 0x100;
        const UP: u32 = 1;
        const DOWN: u32 = 2;
        const DEDICATED: u32 = 1;
        const PREFERRED: u32 = 4;
        /// What is only valid in its network.
        const LINK: usize = 2;
        let at = |offset: usize| base + offset as u64;
        let wants_short = family != AF_INET6;
        let wants_long = family != AF_INET as u32;

        // The addresses go together, and each element points to the one with its same number.
        let mut addresses = [Address::default(); UNICASTS + NAMERS + GATEWAYS];
        let mut put = |index: usize, address: IpAddr| {
            let address = Address::from(endpoint(address, self.index));
            addresses[index] = address;
            Pointer {
                address: at(offset_of!(Entry, addresses) + index * size_of::<Address>()),
                length: address.size(),
            }
        };

        let own = self.long.iter().copied().filter(|_| wants_long);
        let own = own.chain(self.short().filter(|_| wants_short));
        let own = own.filter(|_| flags & SKIP_UNICAST == 0).take(UNICASTS);
        let mut unicast = [NO_UNICAST; UNICASTS];
        let mut unicast_count = 0;
        for (index, own) in own.enumerate() {
            unicast_count = index + 1;
            unicast[index] = Unicast {
                length: size_of::<Unicast>() as u32,
                flags: 0,
                next: 0,
                address: put(index, own.address),
                prefix_origin: own.prefix_origin,
                suffix_origin: own.suffix_origin,
                state: PREFERRED,
                valid_lifetime: own.valid,
                preferred_lifetime: own.preferred,
                lease_lifetime: own.valid,
                prefix_length: own.length,
            };
        }
        for index in 1..unicast_count {
            let place = offset_of!(Entry, unicast) + index * size_of::<Unicast>();
            unicast[index - 1].next = at(place);
        }

        // Writes a linked list, and says where its first element is.
        let mut servers = |list: &mut [Server], start: usize, offset: usize, all: Vec<IpAddr>| {
            let count = all.len().min(list.len());
            for (index, address) in all.into_iter().take(count).enumerate() {
                list[index].address = put(start + index, address);
                if index + 1 < count {
                    list[index].next = at(offset + (index + 1) * size_of::<Server>());
                }
            }
            if count > 0 { at(offset) } else { 0 }
        };
        let both = |short: &[[u8; 4]], long: &[Ipv6Addr], is_wanted: bool| -> Vec<IpAddr> {
            let short = short.iter().filter(|_| wants_short);
            let long = long.iter().filter(|_| wants_long);
            let short = short.map(|&one| IpAddr::from(one));
            let all = short.chain(long.map(|&one| IpAddr::from(one)));
            all.filter(|_| is_wanted).collect()
        };
        let mut dns = [NO_SERVER; NAMERS];
        let all = both(&self.dns, &self.long_dns, flags & SKIP_DNS == 0);
        let first_dns = servers(&mut dns, UNICASTS, offset_of!(Entry, dns), all);
        let mut gateways = [NO_SERVER; GATEWAYS];
        let all = both(
            self.gateway.as_slice(),
            self.long_gateway.as_slice(),
            flags & INCLUDE_GATEWAYS != 0,
        );
        let first_gateway = servers(
            &mut gateways,
            UNICASTS + NAMERS,
            offset_of!(Entry, gateways),
            all,
        );

        let mut physical_address = [0; 8];
        if let Some(mac) = self.mac {
            physical_address[..6].copy_from_slice(&mac);
        }
        let dhcp = if self.is_automatic { DHCP_ENABLED } else { 0 };
        let (speed, mtu) = match self.kind {
            TYPE_ETHERNET => (1_000_000_000, 1500),
            // How fast it goes is not known, which is told like this. With a zero, task managers take it
            // for a card that is not in use, and do not show it.
            TYPE_WIRELESS if self.is_down => (0, 1500),
            TYPE_WIRELESS => (u64::MAX, 1500),
            _ => (1_073_741_824, u32::MAX),
        };
        let has_long = !self.long.is_empty();
        let mut zones = [0; 16];
        zones[LINK] = if has_long { self.index } else { 0 };

        let mut name = [0; 40];
        let id = self.id();
        name[..id.len()].copy_from_slice(id.as_bytes());
        // The last one is always a null, and also serves as an empty text.
        let mut text = [0; 24];
        let limit = text.len() - 1;
        for (unit, c) in text[..limit].iter_mut().zip(self.text.encode_utf16()) {
            *unit = c;
        }
        let mut alias = [0; 40];
        for (unit, c) in alias[..39].iter_mut().zip(self.alias.encode_utf16()) {
            *unit = c;
        }
        let empty = at(offset_of!(Entry, text) + limit * 2);

        Entry {
            adapter: Adapter {
                length: size_of::<Adapter>() as u32,
                index: self.index,
                next,
                name: at(offset_of!(Entry, name)),
                unicast: match unicast_count {
                    0 => 0,
                    _ => at(offset_of!(Entry, unicast)),
                },
                anycast: 0,
                multicast: 0,
                dns: first_dns,
                dns_suffix: empty,
                description: at(offset_of!(Entry, text)),
                friendly_name: at(offset_of!(Entry, alias)),
                physical_address,
                physical_length: if self.mac.is_some() { 6 } else { 0 },
                flags: IPV4_ENABLED | dhcp | if has_long { IPV6_ENABLED } else { 0 },
                mtu,
                kind: self.kind,
                status: if self.is_down { DOWN } else { UP },
                index_v6: if has_long { self.index } else { 0 },
                zones,
                prefix: 0,
                transmit_speed: speed,
                receive_speed: speed,
                wins: 0,
                gateway: first_gateway,
                metric: 25,
                metric_v6: if has_long { 25 } else { 0 },
                luid: luid(self.kind, self.index),
                dhcp_server: NOWHERE,
                compartment: 1,
                network: [0; 4],
                connection: DEDICATED,
                tunnel: 0,
                dhcp_v6_server: NOWHERE,
                dhcp_v6_id: [0; 130],
                dhcp_v6_id_length: 0,
                dhcp_v6_association: 0,
                dns_suffixes: 0,
            },
            unicast,
            dns,
            gateways,
            addresses,
            name,
            alias,
            text,
        }
    }
}

const NO_UNICAST: Unicast = Unicast {
    length: size_of::<Unicast>() as u32,
    flags: 0,
    next: 0,
    address: NOWHERE,
    prefix_origin: 0,
    suffix_origin: 0,
    state: 0,
    valid_lifetime: 0,
    preferred_lifetime: 0,
    lease_lifetime: 0,
    prefix_length: 0,
};

const NO_SERVER: Server = Server {
    length: size_of::<Server>() as u32,
    reserved: 0,
    next: 0,
    address: NOWHERE,
};

/// A linked list with the cards, inside the block given by the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAdaptersAddresses(
    family: u32,
    flags: u32,
    _reserved: u64,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    if ![AF_UNSPEC, AF_INET as u32, AF_INET6].contains(&family) {
        return error::INVALID_PARAMETER;
    }
    let mut cards = cards(PATIENT);
    if family == AF_INET6 {
        cards.retain(|card| !card.long.is_empty());
        if cards.is_empty() {
            return error::NO_DATA;
        }
    }
    let needed = (cards.len() * size_of::<Entry>()) as u32;
    // SAFETY: guaranteed by the caller, who says how much fits.
    unsafe {
        let available = ptr::replace(size, needed);
        if target.is_null() || available < needed {
            return error::BUFFER_OVERFLOW;
        }
        for (index, card) in cards.iter().enumerate() {
            let place = target.cast::<Entry>().wrapping_add(index);
            let next = match index + 1 < cards.len() {
                true => place.wrapping_add(1) as u64,
                false => 0,
            };
            place.write_unaligned(card.entry(place as u64, next, family, flags));
        }
    }
    0
}

/// The network mask with that many leading ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertLengthToIpv4Mask(length: u32, mask: *mut [u8; 4]) -> u32 {
    let (bits, result) = match length {
        0 => (0, 0),
        1..=32 => (u32::MAX << (32 - length), 0),
        _ => (u32::MAX, error::INVALID_PARAMETER),
    };
    // SAFETY: the caller guarantees it.
    unsafe { mask.write_unaligned(bits.to_be_bytes()) };
    result
}

// --- Traffic ---

/// `MIB_IF_ROW2`: a card and what has gone through it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Row {
    luid: u64,
    index: u32,
    id: [u32; 4],
    alias: [u16; 257],
    description: [u16; 257],
    physical_length: u32,
    physical_address: [u8; 32],
    permanent_address: [u8; 32],
    mtu: u32,
    kind: u32,
    tunnel: u32,
    media: u32,
    physical_media: u32,
    access: u32,
    direction: u32,
    flags: u32,
    status: u32,
    administrative_status: u32,
    connected: u32,
    network: [u32; 4],
    connection: u32,
    transmit_speed: u64,
    receive_speed: u64,
    received_bytes: u64,
    received: u64,
    received_other: [u64; 4],
    received_unicast_bytes: u64,
    received_other_bytes: [u64; 2],
    sent_bytes: u64,
    sent: u64,
    sent_other: [u64; 3],
    sent_unicast_bytes: u64,
    sent_other_bytes: [u64; 2],
    queue: u64,
}

const _: () = {
    assert!(size_of::<Row>() == 1352 && offset_of!(Row, received_bytes) == 1208);
    assert!(offset_of!(Row, status) == 1156 && offset_of!(Row, sent_bytes) == 1280);
};

impl Card {
    fn row(&self) -> Row {
        const UP: u32 = 1;
        const DOWN: u32 = 2;
        const NOT_PRESENT: u32 = 6;
        /// A real card, connected to something that works.
        const HARDWARE: u32 = 1;
        const CONNECTOR: u32 = 4;
        let is_real = self.kind != TYPE_LOOPBACK;
        let mut physical_address = [0; 32];
        if let Some(mac) = self.mac {
            physical_address[..6].copy_from_slice(&mac);
        }
        let units = |text: &str| {
            let mut units = [0; 257];
            for (unit, c) in units[..256].iter_mut().zip(text.encode_utf16()) {
                *unit = c;
            }
            units
        };
        // The same data as in `GetAdaptersAddresses`.
        let adapter = self.entry(0, 0, AF_UNSPEC, 0).adapter;
        Row {
            luid: adapter.luid,
            index: self.index,
            id: [0, 0, 0, self.index.swap_bytes()],
            alias: units(&self.alias),
            description: units(self.text),
            physical_length: adapter.physical_length,
            physical_address,
            permanent_address: physical_address,
            mtu: adapter.mtu,
            kind: self.kind,
            tunnel: 0,
            media: 0,
            physical_media: 0,
            access: 2,
            direction: 0,
            flags: if is_real { HARDWARE | CONNECTOR } else { 0 },
            status: match (self.is_off, self.is_down) {
                (true, _) => NOT_PRESENT,
                (_, true) => DOWN,
                _ => UP,
            },
            administrative_status: if self.is_off { DOWN } else { UP },
            connected: if self.is_off || self.is_down {
                DOWN
            } else {
                UP
            },
            network: [0; 4],
            connection: adapter.connection,
            transmit_speed: adapter.transmit_speed,
            receive_speed: adapter.receive_speed,
            received_bytes: self.traffic.received_bytes,
            received: self.traffic.received,
            received_other: [0; 4],
            received_unicast_bytes: self.traffic.received_bytes,
            received_other_bytes: [0; 2],
            sent_bytes: self.traffic.sent_bytes,
            sent: self.traffic.sent,
            sent_other: [0; 3],
            sent_unicast_bytes: self.traffic.sent_bytes,
            sent_other_bytes: [0; 2],
            queue: 0,
        }
    }
}

/// Each table that is given is preceded by its size, to free it.
const BEFORE: usize = 16;

fn table_layout(size: usize) -> Layout {
    Layout::from_size_align(BEFORE + size, BEFORE).expect("son pocas filas")
}

/// Gives a new table: how many rows it has and, at the next multiple of eight, the rows.
unsafe fn new_table<T: Copy>(rows: &[T], target: *mut *mut u8) -> u32 {
    const HEAD: usize = 8;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let size = HEAD + size_of_val(rows);
    // SAFETY: the block is of that size, and the caller gives a place to store the pointer.
    unsafe {
        let block = alloc::alloc::alloc_zeroed(table_layout(size));
        if block.is_null() {
            return error::NOT_ENOUGH_MEMORY;
        }
        block.cast::<usize>().write(size);
        let table = block.add(BEFORE);
        table.cast::<u32>().write(rows.len() as u32);
        table
            .add(HEAD)
            .copy_from(rows.as_ptr().cast(), size_of_val(rows));
        *target = table;
    }
    0
}

/// Frees it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeMibTable(table: *mut u8) {
    if !table.is_null() {
        // SAFETY: it comes from `new_table`, which wrote its size in front.
        unsafe {
            let block = table.sub(BEFORE);
            alloc::alloc::dealloc(block, table_layout(block.cast::<usize>().read()));
        }
    }
}

/// The cards and their traffic.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable2(target: *mut *mut u8) -> u32 {
    let rows: Vec<Row> = all_cards(NO_WAIT).iter().map(Card::row).collect();
    // SAFETY: the caller guarantees it.
    unsafe { new_table(&rows, target) }
}

/// Asks for more or less detail; everything is always given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable2Ex(_level: u32, target: *mut *mut u8) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { GetIfTable2(target) }
}

/// The card with that identifier or, if it is zero, that number.
fn find(id: u64, index: u32) -> Option<Card> {
    let mut cards = all_cards(NO_WAIT).into_iter();
    cards.find(|card| match id {
        0 => card.index == index,
        id => luid(card.kind, card.index) == id,
    })
}

/// Fills in a row that already says which card it is for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry2(row: *mut Row) -> u32 {
    if row.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        match find((*row).luid, (*row).index) {
            Some(card) => row.write(card.row()),
            None => return error::FILE_NOT_FOUND,
        }
    }
    0
}

// --- The connections of each process ---

/// What is reported of each connection in a table.
#[derive(Clone, Copy, PartialEq)]
enum Detail {
    Basic,
    /// And whose it is.
    Owner,
    /// And since when.
    Module,
}

/// All those of one type and one version, by port.
fn connections(kind: u32, family: u16) -> Vec<ConnectionInformation> {
    const SIZE: usize = size_of::<ConnectionInformation>();
    let mut needed = 0;
    let mut list: Vec<ConnectionInformation> = Vec::new();
    loop {
        let (buffer, room) = (list.as_mut_ptr(), (list.len() * SIZE) as u32);
        // SAFETY: the size is that of the list.
        let status = unsafe {
            NtQuerySystemInformation(system::CONNECTIONS, buffer.cast(), room, &mut needed)
        };
        match status {
            // There may be more of them between one query and the next.
            Status::INFO_LENGTH_MISMATCH => {
                list.resize(needed as usize / SIZE + 8, ConnectionInformation::default())
            }
            Status::SUCCESS => break,
            _ => return Vec::new(),
        }
    }
    list.truncate(needed as usize / SIZE);
    list.retain(|connection| connection.kind == kind && connection.local.family == family);
    list.sort_by_key(|c| (c.local.address, c.local.port, c.peer.address, c.peer.port));
    list
}

/// Ports go in network order, and in the low half.
fn network_order(port: u16) -> u32 {
    port.to_be() as u32
}

/// Gives a table, which starts with how many rows it has.
unsafe fn give_table(rows: &[Vec<u8>], alignment: usize, target: *mut u32, size: *mut u32) -> u32 {
    let mut table = (rows.len() as u32).to_le_bytes().to_vec();
    table.resize(alignment, 0);
    rows.iter().for_each(|row| table.extend(row));
    // SAFETY: guaranteed by the caller, who says how much fits.
    unsafe {
        let room = ptr::replace(size, table.len() as u32) as usize;
        if target.is_null() || room < table.len() {
            return error::INSUFFICIENT_BUFFER;
        }
        target.cast::<u8>().copy_from(table.as_ptr(), table.len());
    }
    0
}

/// What goes after the owner if the module is requested, which is not known.
fn add_module(row: &mut Vec<u8>, connection: &ConnectionInformation, size: usize) {
    row.resize(row.len().next_multiple_of(8), 0);
    row.extend(connection.created.to_le_bytes());
    row.resize(size, 0);
}

/// An endpoint: the address, in IPv6 its card, and the port.
fn put_endpoint(row: &mut Vec<u8>, endpoint: &Endpoint) {
    match endpoint.family {
        Endpoint::V6 => {
            row.extend(endpoint.address);
            row.extend(endpoint.scope.to_le_bytes());
        }
        _ => row.extend(&endpoint.address[..4]),
    }
    row.extend(network_order(endpoint.port).to_le_bytes());
}

fn tcp_row(connection: &ConnectionInformation, detail: Detail) -> Vec<u8> {
    let is_long = connection.local.family == Endpoint::V6;
    let state = connection.state.to_le_bytes();
    // In the IPv6 ones with an owner, the state goes after it.
    let is_last = is_long && detail != Detail::Basic;
    let mut row = Vec::new();
    if !is_last {
        row.extend(state);
    }
    put_endpoint(&mut row, &connection.local);
    put_endpoint(&mut row, &connection.peer);
    if is_last {
        row.extend(state);
    }
    if detail != Detail::Basic {
        row.extend((connection.process as u32).to_le_bytes());
    }
    if detail == Detail::Module {
        add_module(&mut row, connection, if is_long { 192 } else { 160 });
    }
    row
}

fn udp_row(connection: &ConnectionInformation, detail: Detail) -> Vec<u8> {
    let is_long = connection.local.family == Endpoint::V6;
    let mut row = Vec::new();
    put_endpoint(&mut row, &connection.local);
    if detail != Detail::Basic {
        row.extend((connection.process as u32).to_le_bytes());
    }
    if detail == Detail::Module {
        add_module(&mut row, connection, if is_long { 176 } else { 160 });
    }
    row
}

fn alignment(detail: Detail) -> usize {
    if detail == Detail::Module { 8 } else { 4 }
}

/// The tables without an owner, and those that also say whether the card takes care of the
/// connection, which it never does.
macro_rules! tables {
    ($($name:ident: $kind:ident $family:ident $row:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            target: *mut u32,
            size: *mut u32,
            _sorted: i32,
        ) -> u32 {
            if size.is_null() {
                return error::INVALID_PARAMETER;
            }
            let rows = connections(network::$kind, Endpoint::$family);
            let rows: Vec<_> = rows.iter().map($row).collect();
            // SAFETY: the caller guarantees it.
            unsafe { give_table(&rows, 4, target, size) }
        }
    )* };
}

tables! {
    GetTcpTable: TCP V4 |c| tcp_row(c, Detail::Basic);
    GetTcp6Table: TCP V6 |c| tcp_row(c, Detail::Basic);
    GetTcpTable2: TCP V4 |c| [tcp_row(c, Detail::Owner), [0; 4].to_vec()].concat();
    GetTcp6Table2: TCP V6 |c| [tcp_row(c, Detail::Owner), [0; 4].to_vec()].concat();
    GetUdpTable: UDP V4 |c| udp_row(c, Detail::Basic);
    GetUdp6Table: UDP V6 |c| udp_row(c, Detail::Basic);
}

/// The version with which a family is counted.
fn version(family: u32) -> Option<u16> {
    let family = family as u16;
    [Endpoint::V4, Endpoint::V6]
        .contains(&family)
        .then_some(family)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExtendedTcpTable(
    target: *mut u32,
    size: *mut u32,
    _sorted: i32,
    family: u32,
    class: u32,
    _reserved: u32,
) -> u32 {
    // For each level of detail there are three consecutive classes: listeners, connections and
    // everything.
    const LISTENING: u32 = 0;
    const CONNECTED: u32 = 1;
    /// The state of a listener.
    const WAITS: u32 = 2;
    let detail = match class / 3 {
        0 => Detail::Basic,
        1 => Detail::Owner,
        2 => Detail::Module,
        _ => return error::INVALID_PARAMETER,
    };
    let (Some(version), false) = (version(family), size.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    let mut rows = connections(network::TCP, version);
    rows.retain(|connection| match class % 3 {
        LISTENING => connection.state == WAITS,
        CONNECTED => connection.state != WAITS,
        _ => true,
    });
    let rows: Vec<_> = rows.iter().map(|c| tcp_row(c, detail)).collect();
    // SAFETY: the caller guarantees it.
    unsafe { give_table(&rows, alignment(detail), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExtendedUdpTable(
    target: *mut u32,
    size: *mut u32,
    _sorted: i32,
    family: u32,
    class: u32,
    _reserved: u32,
) -> u32 {
    let detail = match class {
        0 => Detail::Basic,
        1 => Detail::Owner,
        2 => Detail::Module,
        _ => return error::INVALID_PARAMETER,
    };
    let (Some(version), false) = (version(family), size.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    let rows = connections(network::UDP, version);
    let rows: Vec<_> = rows.iter().map(|c| udp_row(c, detail)).collect();
    // SAFETY: the caller guarantees it.
    unsafe { give_table(&rows, alignment(detail), target, size) }
}

// --- `sensapi.dll` ---

/// Whether there is a network. `kind` receives what kind: here, always a local one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsNetworkAlive(kind: *mut u32) -> i32 {
    const LOCAL_NETWORK: u32 = 1;
    // It may still be asking for its address.
    let has_address = |card: &Card| {
        let mut long = card.long.iter();
        card.address != [0; 4] || long.any(|one| one.prefix_origin != origin::WELL_KNOWN)
    };
    let is_alive = |card: &Card| card.kind != TYPE_LOOPBACK && !card.is_down && has_address(card);
    let alive = cards(PATIENT).iter().any(is_alive);
    if !kind.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { kind.write_unaligned(if alive { LOCAL_NETWORK } else { 0 }) };
    }
    // Without a network it is not an error either.
    set_error(0);
    alive as i32
}

/// Windows no longer checks it, and answers this same thing.
#[unsafe(no_mangle)]
pub extern "system" fn IsDestinationReachableW(_destination: u64, _quality: u64) -> i32 {
    set_error(error::CALL_NOT_IMPLEMENTED);
    0
}
