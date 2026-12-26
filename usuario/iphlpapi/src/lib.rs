//! `iphlpapi.dll` de mi-os: qué tarjetas de red hay y cómo están configuradas.
//! Hay como mucho una, además de la propia de cada equipo (`127.0.0.1`).

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use alloc::vec::Vec;
use comun::nt::{NetworkInformation, Status};
use core::mem::offset_of;
use core::ptr;

comun::runtime!();

mod error {
    pub const INVALID_PARAMETER: u32 = 87;
    pub const BUFFER_OVERFLOW: u32 = 111;
    pub const NO_DATA: u32 = 232;
}

const AF_UNSPEC: u32 = 0;
const AF_INET: u16 = 2;
const AF_INET6: u32 = 23;
const TYPE_ETHERNET: u32 = 6;
const TYPE_LOOPBACK: u32 = 24;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64) -> Status;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_iphlpapi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// `SOCKADDR_IN`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Address {
    family: u16,
    port: u16,
    address: [u8; 4],
    zero: [u8; 8],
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

/// `IP_ADAPTER_DNS_SERVER_ADDRESS_XP`, e igual para las puertas de enlace.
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

/// Una tarjeta con todo lo que señala, que viaja junto en la memoria del programa.
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    adapter: Adapter,
    unicast: Unicast,
    dns: Server,
    gateway: Server,
    addresses: [Address; 3],
    /// El identificador de la tarjeta, con forma de GUID.
    name: [u8; 40],
    text: [u16; 24],
}

/// Lo que se cuenta de cada tarjeta.
struct Card {
    index: u32,
    kind: u32,
    text: &'static str,
    mac: Option<[u8; 6]>,
    address: [u8; 4],
    mask: [u8; 4],
    dns: Option<[u8; 4]>,
    gateway: Option<[u8; 4]>,
}

fn luid(kind: u32, index: u32) -> u64 {
    (kind as u64) << 48 | (index as u64) << 24
}

fn cards() -> Vec<Card> {
    /// Al arrancar, la dirección puede tardar un poco en llegar. Unidades de 100 ns.
    const LIMIT: i64 = -5 * 10_000_000;
    let mut found = NetworkInformation::default();
    let mut cards = Vec::new();
    // SAFETY: los punteros son válidos durante la llamada.
    if unsafe { NtQueryNetwork(&mut found, &LIMIT) } == Status::SUCCESS {
        let known = |address: [u8; 4]| (address != [0; 4]).then_some(address);
        cards.push(Card {
            index: 2,
            kind: TYPE_ETHERNET,
            text: "Ethernet",
            mac: Some(found.mac),
            address: found.address,
            mask: found.mask,
            dns: known(found.dns),
            gateway: known(found.gateway),
        });
    }
    cards.push(Card {
        index: 1,
        kind: TYPE_LOOPBACK,
        text: "Loopback Pseudo-Interface 1",
        mac: None,
        address: [127, 0, 0, 1],
        mask: [255, 0, 0, 0],
        dns: None,
        gateway: None,
    });
    cards
}

impl Card {
    /// `base` es dónde quedará, para calcular los punteros.
    fn entry(&self, base: u64, next: u64, flags: u32) -> Entry {
        const SKIP_UNICAST: u32 = 0x1;
        const SKIP_DNS: u32 = 0x8;
        const INCLUDE_GATEWAYS: u32 = 0x80;
        const DHCP_ENABLED: u32 = 0x4;
        const IPV4_ENABLED: u32 = 0x80;
        const UP: u32 = 1;
        const DEDICATED: u32 = 1;
        const FROM_DHCP: u32 = 3;
        const MANUAL: u32 = 1;
        const PREFERRED: u32 = 4;
        let at = |offset: usize| base + offset as u64;
        let socket = |index: usize| Pointer {
            address: at(offset_of!(Entry, addresses) + index * size_of::<Address>()),
            length: size_of::<Address>() as u32,
        };
        let address = |address: Option<[u8; 4]>| Address {
            family: AF_INET,
            port: 0,
            address: address.unwrap_or_default(),
            zero: [0; 8],
        };
        let server = |index| Server {
            length: size_of::<Server>() as u32,
            reserved: 0,
            next: 0,
            address: socket(index),
        };
        let dns = self.dns.filter(|_| flags & SKIP_DNS == 0);
        let gateway = self.gateway.filter(|_| flags & INCLUDE_GATEWAYS != 0);
        let shown = |shown: bool, offset| if shown { at(offset) } else { 0 };
        let mut physical_address = [0; 8];
        if let Some(mac) = self.mac {
            physical_address[..6].copy_from_slice(&mac);
        }
        let (origin, dhcp, speed, mtu) = match self.kind {
            TYPE_ETHERNET => (FROM_DHCP, DHCP_ENABLED, 1_000_000_000, 1500),
            _ => (MANUAL, 0, 1_073_741_824, u32::MAX),
        };

        let mut name = [0; 40];
        let id = alloc::format!("{{00000000-0000-0000-0000-{:012X}}}", self.index);
        name[..id.len()].copy_from_slice(id.as_bytes());
        // El último es siempre un nulo, y sirve también de texto vacío.
        let mut text = [0; 24];
        let limit = text.len() - 1;
        for (unit, c) in text[..limit].iter_mut().zip(self.text.encode_utf16()) {
            *unit = c;
        }
        let empty = at(offset_of!(Entry, text) + limit * 2);

        Entry {
            adapter: Adapter {
                length: size_of::<Adapter>() as u32,
                index: self.index,
                next,
                name: at(offset_of!(Entry, name)),
                unicast: shown(flags & SKIP_UNICAST == 0, offset_of!(Entry, unicast)),
                anycast: 0,
                multicast: 0,
                dns: shown(dns.is_some(), offset_of!(Entry, dns)),
                dns_suffix: empty,
                description: at(offset_of!(Entry, text)),
                friendly_name: at(offset_of!(Entry, text)),
                physical_address,
                physical_length: if self.mac.is_some() { 6 } else { 0 },
                flags: IPV4_ENABLED | dhcp,
                mtu,
                kind: self.kind,
                status: UP,
                index_v6: 0,
                zones: [0; 16],
                prefix: 0,
                transmit_speed: speed,
                receive_speed: speed,
                wins: 0,
                gateway: shown(gateway.is_some(), offset_of!(Entry, gateway)),
                metric: 25,
                metric_v6: 0,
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
            unicast: Unicast {
                length: size_of::<Unicast>() as u32,
                flags: 0,
                next: 0,
                address: socket(0),
                prefix_origin: origin,
                suffix_origin: origin,
                state: PREFERRED,
                valid_lifetime: u32::MAX,
                preferred_lifetime: u32::MAX,
                lease_lifetime: u32::MAX,
                prefix_length: u32::from_be_bytes(self.mask).count_ones() as u8,
            },
            dns: server(1),
            gateway: server(2),
            addresses: [address(Some(self.address)), address(dns), address(gateway)],
            name,
            text,
        }
    }
}

/// Una lista enlazada con las tarjetas, dentro del bloque que da el programa.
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
    match family {
        AF_UNSPEC => {}
        family if family == AF_INET as u32 => {}
        AF_INET6 => return error::NO_DATA,
        _ => return error::INVALID_PARAMETER,
    }
    let cards = cards();
    let needed = (cards.len() * size_of::<Entry>()) as u32;
    // SAFETY: lo garantiza quien llama, que dice cuánto le cabe.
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
            place.write_unaligned(card.entry(place as u64, next, flags));
        }
    }
    0
}

/// La máscara de red con tantos unos por delante.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertLengthToIpv4Mask(length: u32, mask: *mut [u8; 4]) -> u32 {
    let (bits, result) = match length {
        0 => (0, 0),
        1..=32 => (u32::MAX << (32 - length), 0),
        _ => (u32::MAX, error::INVALID_PARAMETER),
    };
    // SAFETY: lo garantiza quien llama.
    unsafe { mask.write_unaligned(bits.to_be_bytes()) };
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToIndex(id: *const u64, index: *mut u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    let id = unsafe { id.read_unaligned() };
    let found = [(TYPE_LOOPBACK, 1), (TYPE_ETHERNET, 2)]
        .into_iter()
        .find(|&(kind, index)| luid(kind, index) == id);
    // SAFETY: igual que arriba.
    unsafe { index.write_unaligned(found.map_or(0, |(_, index)| index)) };
    match found {
        Some(_) => 0,
        None => error::INVALID_PARAMETER,
    }
}
