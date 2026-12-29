//! The tables from before Windows Vista, only for version 4 and with the addresses written as
//! letters or in a number.

use crate::{Card, NO_WAIT, PATIENT, TYPE_LOOPBACK, all_cards, cards, error, give_table};
use alloc::string::ToString;
use alloc::vec::Vec;
use core::net::Ipv4Addr;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetComputerNameA(target: *mut u8, size: *mut u32) -> i32;
}

/// `IP_ADDR_STRING`.
#[repr(C)]
#[derive(Clone, Copy)]
struct AddressText {
    next: u64,
    address: [u8; 16],
    mask: [u8; 16],
    context: u32,
}

impl AddressText {
    const NONE: Self = Self {
        next: 0,
        address: [0; 16],
        mask: [0; 16],
        context: 0,
    };

    fn new(address: [u8; 4], mask: [u8; 4], context: u32) -> Self {
        Self {
            next: 0,
            address: text(&Ipv4Addr::from(address).to_string()),
            mask: text(&Ipv4Addr::from(mask).to_string()),
            context,
        }
    }

    fn one(address: Option<[u8; 4]>) -> Self {
        address.map_or(Self::NONE, |address| Self::new(address, [255; 4], 0))
    }
}

fn text<const N: usize>(text: &str) -> [u8; N] {
    let mut target = [0; N];
    let count = text.len().min(N - 1);
    target[..count].copy_from_slice(&text.as_bytes()[..count]);
    target
}

/// `IP_ADAPTER_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
    next: u64,
    combo: u32,
    name: [u8; 260],
    description: [u8; 132],
    address_length: u32,
    address: [u8; 8],
    index: u32,
    kind: u32,
    dhcp: u32,
    current: u64,
    addresses: AddressText,
    gateways: AddressText,
    dhcp_server: AddressText,
    has_wins: i32,
    wins: [AddressText; 2],
    lease_obtained: i64,
    lease_expires: i64,
}

/// `FIXED_INFO`.
#[repr(C)]
struct Parameters {
    host: [u8; 132],
    domain: [u8; 132],
    current_dns: u64,
    dns: AddressText,
    node: u32,
    scope: [u8; 260],
    routing: u32,
    proxy: u32,
    dns_enabled: u32,
}

/// `IP_PER_ADAPTER_INFO`.
#[repr(C)]
struct PerAdapter {
    automatic: u32,
    automatic_now: u32,
    current_dns: u64,
    dns: AddressText,
}

const _: () = {
    assert!(size_of::<AddressText>() == 48 && size_of::<Adapter>() == 704);
    assert!(size_of::<Parameters>() == 600 && size_of::<PerAdapter>() == 64);
};

/// A structure whose list of servers has one more, which goes right after it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Followed<T> {
    row: T,
    other: AddressText,
}

/// Gives a structure with its servers. `link` says where in it the first one is.
unsafe fn give_servers<T: Copy>(
    mut row: T,
    link: impl Fn(&mut T) -> &mut AddressText,
    servers: &[[u8; 4]],
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let target: *mut Followed<T> = target.cast();
    let first = link(&mut row);
    *first = AddressText::one(servers.first().copied());
    let Some(&other) = servers.get(1) else {
        // SAFETY: the caller guarantees it.
        return unsafe { give(&[row], target.cast(), size, error::BUFFER_OVERFLOW) };
    };
    first.next = target as u64 + core::mem::offset_of!(Followed<T>, other) as u64;
    let other = AddressText::one(Some(other));
    // SAFETY: same as above.
    unsafe {
        give(
            &[Followed { row, other }],
            target,
            size,
            error::BUFFER_OVERFLOW,
        )
    }
}

/// Writes `rows` if they fit, and says how much is needed.
unsafe fn give<T: Copy>(rows: &[T], target: *mut T, size: *mut u32, short: u32) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let needed = size_of_val(rows) as u32;
    // SAFETY: guaranteed by the caller, who says how much fits.
    unsafe {
        if ptr::replace(size, needed) < needed || target.is_null() {
            return short;
        }
        target
            .cast::<u8>()
            .copy_from(rows.as_ptr().cast(), needed as usize);
    }
    0
}

/// The real ones: the one that every machine has for itself does not count.
fn real_cards(limit: i64) -> Vec<Card> {
    let mut cards = cards(limit);
    cards.retain(|card| card.kind != TYPE_LOOPBACK);
    cards
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAdaptersInfo(target: *mut u8, size: *mut u32) -> u32 {
    const NOBODY: [u8; 4] = [255; 4];
    let target: *mut Adapter = target.cast();
    let cards = real_cards(PATIENT);
    if cards.is_empty() {
        return error::NO_DATA;
    }
    let count = cards.len();
    let describe = |(at, card): (usize, &Card)| {
        let mut address = [0; 8];
        address[..6].copy_from_slice(&card.mac.unwrap_or_default());
        Adapter {
            next: match at + 1 < count {
                true => target.wrapping_add(at + 1) as u64,
                false => 0,
            },
            combo: card.index,
            name: text(&card.id()),
            description: text(card.text),
            address_length: 6,
            address,
            index: card.index,
            kind: card.kind,
            dhcp: card.is_automatic as u32,
            current: 0,
            addresses: AddressText::new(card.address, card.mask, card.index),
            gateways: AddressText::one(card.gateway),
            // It is not known who gave the address.
            dhcp_server: AddressText::one(Some(NOBODY)),
            has_wins: 0,
            wins: [AddressText::NONE; 2],
            lease_obtained: 0,
            lease_expires: 0,
        }
    };
    let rows: Vec<Adapter> = cards.iter().enumerate().map(describe).collect();
    unsafe { give(&rows, target, size, error::BUFFER_OVERFLOW) }
}

impl Clone for Parameters {
    fn clone(&self) -> Self {
        *self
    }
}
impl Copy for Parameters {}
impl Clone for PerAdapter {
    fn clone(&self) -> Self {
        *self
    }
}
impl Copy for PerAdapter {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNetworkParams(target: *mut u8, size: *mut u32) -> u32 {
    /// Names are asked of whoever knows them, without shouting to the whole network.
    const HYBRID: u32 = 8;
    let mut host = [0; 132];
    let mut room = host.len() as u32;
    // SAFETY: what is stated fits.
    unsafe { GetComputerNameA(host.as_mut_ptr(), &mut room) };
    let dns = real_cards(PATIENT).into_iter().next().map(|card| card.dns);
    let dns = dns.unwrap_or_default();
    let row = Parameters {
        host,
        domain: [0; 132],
        current_dns: 0,
        dns: AddressText::NONE,
        node: HYBRID,
        scope: [0; 260],
        routing: 0,
        proxy: 0,
        dns_enabled: !dns.is_empty() as u32,
    };
    unsafe { give_servers(row, |row| &mut row.dns, &dns, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPerAdapterInfo(
    index: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let cards = cards(PATIENT);
    let Some(card) = cards.iter().find(|card| card.index == index) else {
        return error::INVALID_PARAMETER;
    };
    let row = PerAdapter {
        automatic: 0,
        automatic_now: 0,
        current_dns: 0,
        dns: AddressText::NONE,
    };
    unsafe { give_servers(row, |row| &mut row.dns, &card.dns, target, size) }
}

/// `IP_ADAPTER_INDEX_MAP`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Map {
    pub index: u32,
    name: [u16; 128],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetInterfaceInfo(target: *mut u32, size: *mut u32) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let cards = real_cards(NO_WAIT);
    if cards.is_empty() {
        return error::NO_DATA;
    }
    let row = |card: &Card| {
        let name = alloc::format!("\\DEVICE\\TCPIP_{}", card.id());
        let mut units: Vec<u16> = name.encode_utf16().collect();
        units.resize(128, 0);
        let bytes = units.into_iter().flat_map(u16::to_le_bytes);
        card.index.to_le_bytes().into_iter().chain(bytes).collect()
    };
    let rows: Vec<Vec<u8>> = cards.iter().map(row).collect();
    unsafe { give_table(&rows, 4, target, size) }
}

/// `MIB_IPADDRTABLE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpAddrTable(
    target: *mut u32,
    size: *mut u32,
    _sorted: i32,
) -> u32 {
    const LARGEST: u32 = 65535;
    const PRIMARY: u16 = 1;
    const DYNAMIC: u16 = 4;
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let row = |card: &Card| {
        let how = PRIMARY | if card.is_automatic { DYNAMIC } else { 0 };
        let mut row = card.address.to_vec();
        row.extend(card.index.to_le_bytes());
        row.extend(card.mask);
        row.extend(1u32.to_le_bytes());
        row.extend(LARGEST.to_le_bytes());
        row.extend([0; 2]);
        row.extend(how.to_le_bytes());
        row
    };
    let cards = cards(PATIENT);
    let ready = cards.iter().filter(|card| card.address != [0; 4]);
    let rows: Vec<Vec<u8>> = ready.map(row).collect();
    unsafe { give_table(&rows, 4, target, size) }
}

/// `MIB_IFROW`: the same as `MIB_IF_ROW2` with shorter numbers.
const ENTRY: usize = 860;
const ENTRY_INDEX: usize = 512;

fn entry(card: &Card) -> Vec<u8> {
    const UP: u32 = 1;
    const DOWN: u32 = 2;
    const NOT_OPERATIONAL: u32 = 0;
    const OPERATIONAL: u32 = 5;
    let (wanted, state) = match card.is_off {
        true => (DOWN, NOT_OPERATIONAL),
        false => (UP, OPERATIONAL),
    };
    let new = card.row();
    let name = alloc::format!("\\DEVICE\\TCPIP_{}", card.id());
    let mut row: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    row.resize(ENTRY_INDEX, 0);
    let speed = new.transmit_speed.min(u32::MAX as u64) as u32;
    for number in [card.index, card.kind, new.mtu, speed, new.physical_length] {
        row.extend(number.to_le_bytes());
    }
    row.extend(&new.physical_address[..8]);
    let traffic = &card.traffic;
    let numbers = [
        wanted as u64,
        state as u64,
        0,
        traffic.received_bytes,
        traffic.received,
        0,
        0,
        0,
        0,
        traffic.sent_bytes,
        traffic.sent,
        0,
        0,
        0,
        0,
        card.text.len() as u64 + 1,
    ];
    for number in numbers {
        // They wrap around on reaching the maximum.
        row.extend((number as u32).to_le_bytes());
    }
    row.extend(card.text.bytes());
    row.resize(ENTRY, 0);
    row
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable(target: *mut u32, size: *mut u32, _sorted: i32) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let rows: Vec<Vec<u8>> = all_cards(NO_WAIT).iter().map(entry).collect();
    unsafe { give_table(&rows, 4, target, size) }
}

/// The row comes with the number of the card already set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry(row: *mut u8) -> u32 {
    if row.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let index = row.add(ENTRY_INDEX).cast::<u32>().read_unaligned();
        let cards = all_cards(NO_WAIT);
        let Some(card) = cards.iter().find(|card| card.index == index) else {
            return error::FILE_NOT_FOUND;
        };
        row.copy_from(entry(card).as_ptr(), ENTRY);
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNumberOfInterfaces(target: *mut u32) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = all_cards(NO_WAIT).len() as u32 };
    0
}
