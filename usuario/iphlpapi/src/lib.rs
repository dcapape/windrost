//! `iphlpapi.dll` de mi-os: qué tarjetas de red hay y cómo están configuradas.
//! Hay como mucho una, además de la propia de cada equipo (`127.0.0.1`).

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use alloc::vec::Vec;
use comun::nt::{ConnectionInformation, NetworkInformation, Status, Traffic, network, system};
use core::alloc::Layout;
use core::mem::offset_of;
use core::ptr;

comun::runtime!();

mod changes;
mod echo;
mod interfaces;
mod old;
mod routes;

mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const IO_PENDING: u32 = 997;
    pub const NOT_FOUND: u32 = 1168;
    pub const NETWORK_UNREACHABLE: u32 = 1231;
    pub const BUFFER_OVERFLOW: u32 = 111;
    pub const NOT_ENOUGH_MEMORY: u32 = 8;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const CALL_NOT_IMPLEMENTED: u32 = 120;
    pub const NO_DATA: u32 = 232;
    pub const SERVICE_NOT_ACTIVE: u32 = 1062;
}

const AF_UNSPEC: u32 = 0;
const AF_INET: u16 = 2;
const AF_INET6: u32 = 23;
const TYPE_ETHERNET: u32 = 6;
const TYPE_LOOPBACK: u32 = 24;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64) -> Status;
    fn NtQuerySystemInformation(class: u32, buffer: *mut u8, size: u32, needed: *mut u32)
    -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

fn set_error(error: u32) {
    // SAFETY: solo cambia el error del hilo.
    unsafe { SetLastError(error) };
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
    traffic: Traffic,
}

fn luid(kind: u32, index: u32) -> u64 {
    (kind as u64) << 48 | (index as u64) << 24
}

/// Al arrancar, la dirección puede tardar un poco en llegar. Unidades de 100 ns.
const PATIENT: i64 = -5 * 10_000_000;
const NO_WAIT: i64 = 0;

fn cards(limit: i64) -> Vec<Card> {
    let mut found = NetworkInformation::default();
    let mut cards = Vec::new();
    // SAFETY: los punteros son válidos durante la llamada.
    if unsafe { NtQueryNetwork(&mut found, &limit) } == Status::SUCCESS {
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
            traffic: found.traffic,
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
        traffic: Traffic::default(),
    });
    cards
}

impl Card {
    /// El identificador, con forma de GUID.
    fn id(&self) -> alloc::string::String {
        alloc::format!("{{00000000-0000-0000-0000-{:012X}}}", self.index)
    }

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
        let id = self.id();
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
    let cards = cards(PATIENT);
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

// --- Tráfico ---

/// `MIB_IF_ROW2`: una tarjeta y lo que ha pasado por ella.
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
        let mut physical_address = [0; 32];
        if let Some(mac) = self.mac {
            physical_address[..6].copy_from_slice(&mac);
        }
        let mut text = [0; 257];
        for (unit, c) in text[..256].iter_mut().zip(self.text.encode_utf16()) {
            *unit = c;
        }
        // Los mismos datos que en `GetAdaptersAddresses`.
        let adapter = self.entry(0, 0, 0).adapter;
        Row {
            luid: adapter.luid,
            index: self.index,
            id: [0, 0, 0, self.index.swap_bytes()],
            alias: text,
            description: text,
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
            flags: 0,
            status: UP,
            administrative_status: UP,
            connected: UP,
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

/// Delante de cada tabla que se da va lo que mide, para soltarla.
const BEFORE: usize = 16;

fn table_layout(size: usize) -> Layout {
    Layout::from_size_align(BEFORE + size, BEFORE).expect("son pocas filas")
}

/// Da una tabla nueva: cuántas filas tiene y, en el siguiente múltiplo de ocho, las filas.
unsafe fn new_table<T: Copy>(rows: &[T], target: *mut *mut u8) -> u32 {
    const HEAD: usize = 8;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let size = HEAD + size_of_val(rows);
    // SAFETY: el bloque es de ese tamaño, y quien llama da dónde guardar el puntero.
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

/// La suelta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeMibTable(table: *mut u8) {
    if !table.is_null() {
        // SAFETY: es de `new_table`, que apuntó delante lo que mide.
        unsafe {
            let block = table.sub(BEFORE);
            alloc::alloc::dealloc(block, table_layout(block.cast::<usize>().read()));
        }
    }
}

/// Las tarjetas y su tráfico.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable2(target: *mut *mut u8) -> u32 {
    let rows: Vec<Row> = cards(NO_WAIT).iter().map(Card::row).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { new_table(&rows, target) }
}

/// Pide más o menos detalle; siempre se da todo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfTable2Ex(_level: u32, target: *mut *mut u8) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { GetIfTable2(target) }
}

/// La tarjeta que tenga el identificador o, si es cero, el número.
fn find(id: u64, index: u32) -> Option<Card> {
    let mut cards = cards(NO_WAIT).into_iter();
    cards.find(|card| match id {
        0 => card.index == index,
        id => luid(card.kind, card.index) == id,
    })
}

/// Rellena una fila que trae puesto de qué tarjeta es.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry2(row: *mut Row) -> u32 {
    if row.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        match find((*row).luid, (*row).index) {
            Some(card) => row.write(card.row()),
            None => return error::FILE_NOT_FOUND,
        }
    }
    0
}

// --- Las conexiones de cada proceso ---

/// Lo que se cuenta de cada conexión en una tabla.
#[derive(Clone, Copy, PartialEq)]
enum Detail {
    Basic,
    /// Y de quién es.
    Owner,
    /// Y desde cuándo.
    Module,
}

/// Todas las de un tipo, por puerto.
fn connections(kind: u32) -> Vec<ConnectionInformation> {
    const SIZE: usize = size_of::<ConnectionInformation>();
    let mut needed = 0;
    let mut list: Vec<ConnectionInformation> = Vec::new();
    loop {
        let (buffer, room) = (list.as_mut_ptr(), (list.len() * SIZE) as u32);
        // SAFETY: el tamaño es el de la lista.
        let status = unsafe {
            NtQuerySystemInformation(system::CONNECTIONS, buffer.cast(), room, &mut needed)
        };
        match status {
            // Entre una pregunta y otra puede haber alguna más.
            Status::INFO_LENGTH_MISMATCH => {
                list.resize(needed as usize / SIZE + 8, ConnectionInformation::default())
            }
            Status::SUCCESS => break,
            _ => return Vec::new(),
        }
    }
    list.truncate(needed as usize / SIZE);
    list.retain(|connection| connection.kind == kind);
    list.sort_by_key(|c| (c.address, c.port, c.peer_address, c.peer_port));
    list
}

/// Los puertos van en el orden de la red, y en la mitad baja.
fn network_order(port: u16) -> u32 {
    port.to_be() as u32
}

/// Da una tabla, que empieza por cuántas filas tiene.
unsafe fn give_table(rows: &[Vec<u8>], alignment: usize, target: *mut u32, size: *mut u32) -> u32 {
    let mut table = (rows.len() as u32).to_le_bytes().to_vec();
    table.resize(alignment, 0);
    rows.iter().for_each(|row| table.extend(row));
    // SAFETY: lo garantiza quien llama, que dice cuánto le cabe.
    unsafe {
        let room = ptr::replace(size, table.len() as u32) as usize;
        if target.is_null() || room < table.len() {
            return error::INSUFFICIENT_BUFFER;
        }
        target.cast::<u8>().copy_from(table.as_ptr(), table.len());
    }
    0
}

/// Lo que va detrás del dueño si se pide el módulo, que no se sabe.
fn add_module(row: &mut Vec<u8>, connection: &ConnectionInformation, size: usize) {
    row.resize(row.len().next_multiple_of(8), 0);
    row.extend(connection.created.to_le_bytes());
    row.resize(size, 0);
}

fn tcp_row(connection: &ConnectionInformation, detail: Detail) -> Vec<u8> {
    let mut row = Vec::new();
    row.extend(connection.state.to_le_bytes());
    row.extend(connection.address);
    row.extend(network_order(connection.port).to_le_bytes());
    row.extend(connection.peer_address);
    row.extend(network_order(connection.peer_port).to_le_bytes());
    if detail != Detail::Basic {
        row.extend((connection.process as u32).to_le_bytes());
    }
    if detail == Detail::Module {
        add_module(&mut row, connection, 160);
    }
    row
}

fn udp_row(connection: &ConnectionInformation, detail: Detail) -> Vec<u8> {
    let mut row = Vec::new();
    row.extend(connection.address);
    row.extend(network_order(connection.port).to_le_bytes());
    if detail != Detail::Basic {
        row.extend((connection.process as u32).to_le_bytes());
    }
    if detail == Detail::Module {
        add_module(&mut row, connection, 160);
    }
    row
}

fn alignment(detail: Detail) -> usize {
    if detail == Detail::Module { 8 } else { 4 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcpTable(target: *mut u32, size: *mut u32, _sorted: i32) -> u32 {
    let rows = connections(network::TCP);
    let rows: Vec<_> = rows.iter().map(|c| tcp_row(c, Detail::Basic)).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { give_table(&rows, 4, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUdpTable(target: *mut u32, size: *mut u32, _sorted: i32) -> u32 {
    let rows = connections(network::UDP);
    let rows: Vec<_> = rows.iter().map(|c| udp_row(c, Detail::Basic)).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { give_table(&rows, 4, target, size) }
}

/// Como la del dueño, y además si la tarjeta se ocupa de ella, que nunca.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcpTable2(target: *mut u32, size: *mut u32, _sorted: i32) -> u32 {
    let rows = connections(network::TCP);
    let row = |connection| [tcp_row(connection, Detail::Owner), [0; 4].to_vec()].concat();
    let rows: Vec<_> = rows.iter().map(row).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { give_table(&rows, 4, target, size) }
}

/// No hay IPv6.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcp6Table2(target: *mut u32, size: *mut u32, _sorted: i32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give_table(&[], 4, target, size) }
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
    // De cada detalle hay tres clases seguidas: quien escucha, lo conectado y todo.
    const LISTENING: u32 = 0;
    let detail = match class / 3 {
        0 => Detail::Basic,
        1 => Detail::Owner,
        2 => Detail::Module,
        _ => return error::INVALID_PARAMETER,
    };
    let rows = match family {
        // Nadie escucha: solo hay conexiones salientes.
        _ if class % 3 == LISTENING => Vec::new(),
        family if family == AF_INET as u32 => connections(network::TCP),
        AF_INET6 => Vec::new(),
        _ => return error::INVALID_PARAMETER,
    };
    let rows: Vec<_> = rows.iter().map(|c| tcp_row(c, detail)).collect();
    // SAFETY: lo garantiza quien llama.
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
    let rows = match family {
        family if family == AF_INET as u32 => connections(network::UDP),
        AF_INET6 => Vec::new(),
        _ => return error::INVALID_PARAMETER,
    };
    let rows: Vec<_> = rows.iter().map(|c| udp_row(c, detail)).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { give_table(&rows, alignment(detail), target, size) }
}

// --- `wlanapi.dll` ---

/// No hay redes inalámbricas: lo mismo que contesta un Windows sin su servicio.
macro_rules! no_wireless {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            error::SERVICE_NOT_ACTIVE
        }
    )* };
}

no_wireless! { WlanOpenHandle WlanCloseHandle WlanEnumInterfaces WlanQueryInterface }

#[unsafe(no_mangle)]
pub extern "system" fn WlanFreeMemory(_block: u64) {}

// --- `sensapi.dll` ---

/// Si hay red. En `kind` queda de qué clase: aquí, siempre un cable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsNetworkAlive(kind: *mut u32) -> i32 {
    const LOCAL_NETWORK: u32 = 1;
    let alive = cards(PATIENT).iter().any(|card| card.kind != TYPE_LOOPBACK);
    if !kind.is_null() {
        // SAFETY: lo garantiza quien llama.
        unsafe { kind.write_unaligned(if alive { LOCAL_NETWORK } else { 0 }) };
    }
    // Sin red tampoco es un error.
    set_error(0);
    alive as i32
}

/// Windows ya no lo comprueba, y contesta esto mismo.
#[unsafe(no_mangle)]
pub extern "system" fn IsDestinationReachableW(_destination: u64, _quality: u64) -> i32 {
    set_error(error::CALL_NOT_IMPLEMENTED);
    0
}
