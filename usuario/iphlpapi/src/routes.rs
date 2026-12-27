//! Por dónde sale cada paquete, y las direcciones de cada tarjeta, como se cuentan desde
//! Windows Vista.

use crate::{
    AF_INET, AF_INET6, AF_UNSPEC, Card, NO_WAIT, PATIENT, TYPE_LOOPBACK, cards, error, find,
    give_table, new_table,
};
use alloc::vec::Vec;
use core::mem::offset_of;

/// `SOCKADDR_INET`: caben las dos versiones.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Address {
    family: u16,
    port: u16,
    address: [u8; 4],
    rest: [u32; 5],
}

impl Address {
    fn new(address: [u8; 4]) -> Self {
        Self {
            family: AF_INET,
            address,
            ..Self::default()
        }
    }
}

struct Route {
    card: u32,
    id: u64,
    to: [u8; 4],
    /// Cuántos unos tiene la máscara.
    length: u8,
    next: [u8; 4],
    metric: u32,
    loopback: bool,
}

impl Route {
    fn mask(&self) -> u32 {
        u32::MAX.checked_shl(32 - self.length as u32).unwrap_or(0)
    }

    fn matches(&self, to: [u8; 4]) -> bool {
        (u32::from_be_bytes(to) ^ u32::from_be_bytes(self.to)) & self.mask() == 0
    }

    /// Hay que pasar por otro equipo.
    fn is_indirect(&self) -> bool {
        self.next != [0; 4]
    }
}

/// Las de una tarjeta: lo suyo, su red, a todos y lo que no se sabe por dónde va.
fn routes_of(card: &Card) -> Vec<Route> {
    const METRIC: u32 = 25;
    const LINK: u32 = 256;
    let length = u32::from_be_bytes(card.mask).count_ones() as u8;
    let network = u32::from_be_bytes(card.address) & u32::from_be_bytes(card.mask);
    let route = |to, length, next, metric| Route {
        card: card.index,
        id: card.luid(),
        to,
        length,
        next,
        metric,
        loopback: card.kind == TYPE_LOOPBACK,
    };
    let direct = |to, length| route(to, length, [0; 4], LINK);
    let broadcast = network | !u32::from_be_bytes(card.mask);
    let mut routes = Vec::new();
    if let Some(gateway) = card.gateway {
        routes.push(route([0; 4], 0, gateway, METRIC));
    }
    routes.extend([
        direct(network.to_be_bytes(), length),
        direct(card.address, 32),
        direct(broadcast.to_be_bytes(), 32),
        direct([255; 4], 32),
    ]);
    routes
}

fn routes(limit: i64) -> Vec<Route> {
    cards(limit).iter().flat_map(routes_of).collect()
}

/// La más concreta de las que valen y, si empatan, la primera.
fn best(to: [u8; 4]) -> Option<Route> {
    let fitting = routes(PATIENT)
        .into_iter()
        .filter(|route| route.matches(to));
    fitting.reduce(|best, other| {
        if other.length > best.length {
            other
        } else {
            best
        }
    })
}

// --- Como se contaba antes ---

/// `MIB_IPFORWARDROW`.
fn old_row(route: &Route) -> Vec<u8> {
    const DIRECT: u32 = 3;
    const INDIRECT: u32 = 4;
    const LOCAL: u32 = 2;
    const BY_USER: u32 = 3;
    let how = match route.is_indirect() {
        true => [INDIRECT, BY_USER],
        false => [DIRECT, LOCAL],
    };
    let mut row = route.to.to_vec();
    row.extend(route.mask().to_be_bytes());
    row.extend([0; 4]);
    row.extend(route.next);
    row.extend(route.card.to_le_bytes());
    how.iter()
        .for_each(|number| row.extend(number.to_le_bytes()));
    row.extend([0; 8]);
    row.extend(route.metric.to_le_bytes());
    // Las otras cuatro medidas no se usan.
    row.extend([0xFF; 16]);
    row
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpForwardTable(
    target: *mut u32,
    size: *mut u32,
    _sorted: i32,
) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let rows: Vec<Vec<u8>> = routes(NO_WAIT).iter().map(old_row).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { give_table(&rows, 4, target, size) }
}

/// Las direcciones van en el orden de la red.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestRoute(to: u32, _from: u32, target: *mut u8) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let Some(route) = best(to.to_ne_bytes()) else {
        return error::NETWORK_UNREACHABLE;
    };
    let row = old_row(&route);
    // SAFETY: lo garantiza quien llama.
    unsafe { target.copy_from(row.as_ptr(), row.len()) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestInterface(to: u32, index: *mut u32) -> u32 {
    if index.is_null() {
        return error::INVALID_PARAMETER;
    }
    let Some(route) = best(to.to_ne_bytes()) else {
        return error::NETWORK_UNREACHABLE;
    };
    // SAFETY: lo garantiza quien llama.
    unsafe { *index = route.card };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestInterfaceEx(to: *const Address, index: *mut u32) -> u32 {
    if to.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama. Solo se leen los ocho primeros bytes, que tienen
    // todas las direcciones.
    unsafe {
        match (*to).family {
            AF_INET => GetBestInterface(u32::from_ne_bytes((*to).address), index),
            family if family as u32 == AF_INET6 => error::NETWORK_UNREACHABLE,
            _ => error::INVALID_PARAMETER,
        }
    }
}

// --- Como se cuenta ahora ---

/// `MIB_IPFORWARD_ROW2`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Forward {
    id: u64,
    index: u32,
    to: Address,
    length: u32,
    next: Address,
    site: u8,
    valid: u32,
    preferred: u32,
    metric: u32,
    protocol: u32,
    loopback: u8,
    automatic: u8,
    published: u8,
    immortal: u8,
    age: u32,
    origin: u32,
}

/// `MIB_UNICASTIPADDRESS_ROW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Unicast {
    address: Address,
    id: u64,
    index: u32,
    prefix_origin: u32,
    suffix_origin: u32,
    valid: u32,
    preferred: u32,
    length: u8,
    not_source: u8,
    state: u32,
    scope: u32,
    created: i64,
}

/// `MIB_IPINTERFACE_ROW`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Interface {
    family: u16,
    id: u64,
    index: u32,
    largest_reassembly: u32,
    identifier: u64,
    advertisement_intervals: [u32; 2],
    advertising: u8,
    forwarding: u8,
    weak_send: u8,
    weak_receive: u8,
    automatic_metric: u8,
    detects_neighbors: u8,
    managed: u8,
    other_stateful: u8,
    advertises_default: u8,
    router_discovery: u32,
    duplicate_probes: u32,
    base_reachable: u32,
    retransmit: u32,
    path_timeout: u32,
    link_local: u32,
    link_local_timeout: u32,
    zones: [u32; 16],
    site: u32,
    metric: u32,
    mtu: u32,
    connected: u8,
    wakes: u8,
    supports_neighbors: u8,
    supports_routers: u8,
    reachable: u32,
    offload: [u8; 2],
    no_default_routes: u8,
}

const _: () = {
    assert!(size_of::<Forward>() == 104 && offset_of!(Forward, metric) == 84);
    assert!(size_of::<Unicast>() == 80 && offset_of!(Unicast, length) == 60);
    assert!(size_of::<Interface>() == 168 && offset_of!(Interface, metric) == 148);
};

fn forward(route: &Route) -> Forward {
    const LOCAL: u32 = 2;
    const BY_USER: u32 = 3;
    const MANUAL: u32 = 0;
    Forward {
        id: route.id,
        index: route.card,
        to: Address::new(route.to),
        length: route.length as u32,
        next: Address::new(route.next),
        site: 0,
        valid: u32::MAX,
        preferred: u32::MAX,
        metric: if route.is_indirect() { 0 } else { route.metric },
        protocol: if route.is_indirect() { BY_USER } else { LOCAL },
        loopback: route.loopback as u8,
        automatic: 0,
        published: 0,
        immortal: 1,
        age: 0,
        origin: MANUAL,
    }
}

fn unicast(card: &Card) -> Unicast {
    const MANUAL: u32 = 1;
    const DHCP: u32 = 3;
    const PREFERRED: u32 = 4;
    let origin = if card.kind == TYPE_LOOPBACK {
        MANUAL
    } else {
        DHCP
    };
    Unicast {
        address: Address::new(card.address),
        id: card.luid(),
        index: card.index,
        prefix_origin: origin,
        suffix_origin: origin,
        valid: u32::MAX,
        preferred: u32::MAX,
        length: u32::from_be_bytes(card.mask).count_ones() as u8,
        not_source: 0,
        state: PREFERRED,
        scope: 0,
        created: 0,
    }
}

pub fn interface(card: &Card) -> Interface {
    let row = card.row();
    Interface {
        family: AF_INET,
        id: card.luid(),
        index: card.index,
        largest_reassembly: 65535,
        automatic_metric: 1,
        detects_neighbors: 1,
        duplicate_probes: 3,
        base_reachable: 30_000,
        retransmit: 1000,
        path_timeout: 600_000,
        site: 64,
        metric: if card.kind == TYPE_LOOPBACK { 75 } else { 25 },
        mtu: row.mtu,
        connected: 1,
        supports_neighbors: 1,
        supports_routers: 1,
        reachable: 30_000,
        ..Interface::default()
    }
}

/// Da la tabla, vacía si solo se quiere la versión 6.
unsafe fn table<T: Copy>(family: u16, target: *mut *mut u8, rows: Vec<T>) -> u32 {
    match family as u32 {
        AF_UNSPEC => {}
        AF_INET6 => return unsafe { new_table::<T>(&[], target) },
        family if family == AF_INET as u32 => {}
        _ => return error::INVALID_PARAMETER,
    }
    unsafe { new_table(&rows, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpForwardTable2(family: u16, target: *mut *mut u8) -> u32 {
    unsafe {
        table(
            family,
            target,
            routes(NO_WAIT).iter().map(forward).collect(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUnicastIpAddressTable(family: u16, target: *mut *mut u8) -> u32 {
    unsafe { table(family, target, cards(NO_WAIT).iter().map(unicast).collect()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpInterfaceTable(family: u16, target: *mut *mut u8) -> u32 {
    unsafe {
        table(
            family,
            target,
            cards(NO_WAIT).iter().map(interface).collect(),
        )
    }
}

/// Los vecinos los guarda el sistema para sí.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpNetTable2(family: u16, target: *mut *mut u8) -> u32 {
    _ = (family, target);
    error::NOT_FOUND
}

#[unsafe(no_mangle)]
pub extern "system" fn GetIpNetEntry2(_row: u64) -> u32 {
    error::NOT_FOUND
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUnicastIpAddressEntry(row: *mut Unicast) -> u32 {
    if row.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let found = find((*row).id, (*row).index);
        match found.filter(|card| card.address == (*row).address.address) {
            Some(card) => row.write(unicast(&card)),
            None => return error::NOT_FOUND,
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpInterfaceEntry(row: *mut Interface) -> u32 {
    if row.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if (*row).family != AF_INET {
            return match (*row).family as u32 {
                AF_INET6 => error::NOT_FOUND,
                _ => error::INVALID_PARAMETER,
            };
        }
        match find((*row).id, (*row).index) {
            Some(card) => row.write(interface(&card)),
            None => return error::FILE_NOT_FOUND,
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestRoute2(
    _id: *const u64,
    _index: u32,
    _from: *const Address,
    to: *const Address,
    _options: u32,
    route: *mut Forward,
    source: *mut Address,
) -> u32 {
    if to.is_null() || route.is_null() || source.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        match (*to).family {
            AF_INET => {}
            family if family as u32 == AF_INET6 => return error::NETWORK_UNREACHABLE,
            _ => return error::INVALID_PARAMETER,
        }
        let Some(found) = best((*to).address) else {
            return error::NETWORK_UNREACHABLE;
        };
        let Some(card) = find(found.id, found.card) else {
            return error::NETWORK_UNREACHABLE;
        };
        route.write(forward(&found));
        source.write(Address::new(card.address));
    }
    0
}

// --- Filas por rellenar ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeIpForwardEntry(row: *mut Forward) {
    // SAFETY: lo garantiza quien llama. Todo ceros es una fila válida.
    unsafe {
        let mut empty: Forward = core::mem::zeroed();
        (empty.valid, empty.preferred) = (u32::MAX, u32::MAX);
        (empty.metric, empty.protocol) = (u32::MAX, 3);
        (empty.loopback, empty.automatic) = (1, 1);
        (empty.published, empty.immortal) = (1, 1);
        row.write(empty);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeUnicastIpAddressEntry(row: *mut Unicast) {
    /// Que lo decida el sistema.
    const UNCHANGED: u32 = 16;
    // SAFETY: igual que arriba.
    unsafe {
        let mut empty: Unicast = core::mem::zeroed();
        (empty.prefix_origin, empty.suffix_origin) = (UNCHANGED, UNCHANGED);
        (empty.valid, empty.preferred) = (u32::MAX, u32::MAX);
        empty.length = u8::MAX;
        row.write(empty);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeIpInterfaceEntry(row: *mut Interface) {
    const UNCHANGED: u8 = u8::MAX;
    let empty = Interface {
        advertising: UNCHANGED,
        forwarding: UNCHANGED,
        weak_send: UNCHANGED,
        weak_receive: UNCHANGED,
        automatic_metric: UNCHANGED,
        detects_neighbors: UNCHANGED,
        managed: UNCHANGED,
        other_stateful: UNCHANGED,
        advertises_default: UNCHANGED,
        router_discovery: u32::MAX,
        duplicate_probes: u32::MAX,
        base_reachable: u32::MAX,
        retransmit: u32::MAX,
        path_timeout: u32::MAX,
        link_local: u32::MAX,
        link_local_timeout: u32::MAX,
        zones: [u32::MAX; 16],
        site: u32::MAX,
        metric: u32::MAX,
        mtu: u32::MAX,
        no_default_routes: UNCHANGED,
        ..Interface::default()
    };
    // SAFETY: igual que arriba.
    unsafe { row.write(empty) };
}

/// La red la configura el sistema, por DHCP: no se puede cambiar a mano.
macro_rules! fixed {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            error::NOT_SUPPORTED
        }
    )* };
}

fixed! {
    AddIPAddress CreateIpForwardEntry CreateIpForwardEntry2 CreatePersistentTcpPortReservation
    CreatePersistentUdpPortReservation CreateUnicastIpAddressEntry DeleteIPAddress
    DeleteIpForwardEntry DeleteIpForwardEntry2 DeletePersistentTcpPortReservation
    DeletePersistentUdpPortReservation DeleteUnicastIpAddressEntry FlushIpNetTable
    FlushIpNetTable2 IpReleaseAddress ResolveIpNetEntry2 SendARP SetIfEntry SetIpForwardEntry
    SetIpForwardEntry2 SetIpInterfaceEntry SetTcpEntry SetUnicastIpAddressEntry
}
