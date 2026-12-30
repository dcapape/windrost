//! Which way each packet goes out, and the addresses of each card, as reported since Windows Vista.

use crate::{
    AF_INET, AF_INET6, AF_UNSPEC, Address, Card, NO_WAIT, Own, PATIENT, TYPE_LOOPBACK, cards,
    endpoint, error, find, give_table, neighbors, network, new_table,
};
use alloc::vec::Vec;
use comun::nt::{Endpoint, Neighbor};
use core::mem::offset_of;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub struct Route {
    card: u32,
    id: u64,
    pub to: IpAddr,
    /// How many bits have to be equal.
    length: u8,
    next: IpAddr,
    metric: u32,
    loopback: bool,
    /// `NL_ROUTE_ORIGIN`: who has said it.
    origin: u32,
}

/// The bits aligned to the left, whatever version they are of.
fn bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => (address.to_bits() as u128) << 96,
        IpAddr::V6(address) => address.to_bits(),
    }
}

fn mask(length: u8) -> u128 {
    u128::MAX.checked_shl(128 - length as u32).unwrap_or(0)
}

/// The network of an address.
fn network(address: Ipv6Addr, length: u8) -> Ipv6Addr {
    Ipv6Addr::from_bits(address.to_bits() & mask(length))
}

impl Route {
    fn matches(&self, to: IpAddr) -> bool {
        self.to.is_ipv4() == to.is_ipv4() && (bits(to) ^ bits(self.to)) & mask(self.length) == 0
    }

    /// It has to go through another machine.
    fn is_indirect(&self) -> bool {
        !self.next.is_unspecified()
    }
}

/// Those of a card: its own address, its network, broadcast and whatever has no known route.
fn routes_of(card: &Card) -> Vec<Route> {
    const METRIC: u32 = 25;
    const LINK: u32 = 256;
    const MANUAL: u32 = 0;
    const DHCP: u32 = 2;
    const ROUTER: u32 = 3;
    let route = |to: IpAddr, length, next, metric| Route {
        card: card.index,
        id: card.luid(),
        to,
        length,
        next,
        metric,
        loopback: card.kind == TYPE_LOOPBACK,
        origin: MANUAL,
    };
    let mut routes = Vec::new();
    let nowhere = Ipv4Addr::UNSPECIFIED.into();
    if let Some(gateway) = card.gateway {
        routes.push(Route {
            origin: if card.is_automatic { DHCP } else { MANUAL },
            ..route(nowhere, 0, gateway.into(), METRIC)
        });
    }
    if let Some(own) = card.short() {
        let (address, mask) = (Ipv4Addr::from(card.address), Ipv4Addr::from(card.mask));
        let direct = |to: Ipv4Addr, length| route(to.into(), length, nowhere, LINK);
        routes.extend([
            direct(address & mask, own.length),
            direct(address, 32),
            direct(address | !mask, 32),
            direct(Ipv4Addr::BROADCAST, 32),
        ]);
    }
    let nowhere = Ipv6Addr::UNSPECIFIED.into();
    if let Some(gateway) = card.long_gateway {
        let is_manual = card.is_long_gateway_manual;
        routes.push(Route {
            origin: if is_manual { MANUAL } else { ROUTER },
            ..route(nowhere, 0, gateway.into(), METRIC)
        });
    }
    let direct = |to: Ipv6Addr, length| route(to.into(), length, nowhere, LINK);
    for own in &card.long {
        if let IpAddr::V6(address) = own.address {
            if own.length < 128 {
                routes.push(direct(network(address, own.length), own.length));
            }
            routes.push(direct(address, 128));
        }
    }
    if !card.long.is_empty() {
        let groups = Ipv6Addr::new(0xFF00, 0, 0, 0, 0, 0, 0, 0);
        routes.push(direct(groups, 8));
    }
    routes
}

pub fn routes(limit: i64) -> Vec<Route> {
    cards(limit).iter().flat_map(routes_of).collect()
}

/// The most specific of the matching ones and, if tied, the first.
fn best(to: IpAddr) -> Option<Route> {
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

// --- As it was reported before ---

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
    let octets = |address| (bits(address) >> 96) as u32;
    let mut row = octets(route.to).to_be_bytes().to_vec();
    row.extend(((mask(route.length) >> 96) as u32).to_be_bytes());
    row.extend([0; 4]);
    row.extend(octets(route.next).to_be_bytes());
    row.extend(route.card.to_le_bytes());
    how.iter()
        .for_each(|number| row.extend(number.to_le_bytes()));
    row.extend([0; 8]);
    row.extend(route.metric.to_le_bytes());
    // The other four metrics are not used.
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
    let routes = routes(NO_WAIT);
    let short = routes.iter().filter(|route| route.to.is_ipv4());
    let rows: Vec<Vec<u8>> = short.map(old_row).collect();
    // SAFETY: the caller guarantees it.
    unsafe { give_table(&rows, 4, target, size) }
}

/// Addresses go in network order.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestRoute(to: u32, _from: u32, target: *mut u8) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let Some(route) = best(to.to_ne_bytes().into()) else {
        return error::NETWORK_UNREACHABLE;
    };
    let row = old_row(&route);
    // SAFETY: the caller guarantees it.
    unsafe { target.copy_from(row.as_ptr(), row.len()) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestInterface(to: u32, index: *mut u32) -> u32 {
    if index.is_null() {
        return error::INVALID_PARAMETER;
    }
    let Some(route) = best(to.to_ne_bytes().into()) else {
        return error::NETWORK_UNREACHABLE;
    };
    // SAFETY: the caller guarantees it.
    unsafe { *index = route.card };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBestInterfaceEx(to: *const Address, index: *mut u32) -> u32 {
    if to.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(to) = Address::read(to) else {
            return error::INVALID_PARAMETER;
        };
        let Some(route) = best(to.ip()) else {
            return error::NETWORK_UNREACHABLE;
        };
        *index = route.card;
    }
    0
}

// --- As it is reported now ---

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

impl Forward {
    /// Whether it is the route being looked for: the card, by either of its two numbers.
    pub fn is_same(&self, wanted: &Self) -> bool {
        let is_card = self.id == wanted.id || wanted.id == 0 && self.index == wanted.index;
        // SAFETY: they are references.
        let place = |address: &Address| unsafe { Address::read(address) };
        let is_to = self.length == wanted.length && place(&self.to) == place(&wanted.to);
        is_card && is_to && place(&self.next) == place(&wanted.next)
    }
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

pub fn forward(route: &Route) -> Forward {
    const LOCAL: u32 = 2;
    const BY_USER: u32 = 3;
    Forward {
        id: route.id,
        index: route.card,
        to: endpoint(route.to, route.card).into(),
        length: route.length as u32,
        next: endpoint(route.next, route.card).into(),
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
        origin: route.origin,
    }
}

fn unicast(card: &Card, own: &Own) -> Unicast {
    const PREFERRED: u32 = 4;
    let address = endpoint(own.address, card.index);
    Unicast {
        address: address.into(),
        id: card.luid(),
        index: card.index,
        prefix_origin: own.prefix_origin,
        suffix_origin: own.suffix_origin,
        valid: own.valid,
        preferred: own.preferred,
        length: own.length,
        not_source: 0,
        state: PREFERRED,
        scope: address.scope,
        created: 0,
    }
}

impl Card {
    /// All its addresses, the IPv6 ones first.
    pub fn all(&self) -> impl Iterator<Item = Own> {
        self.long.iter().copied().chain(self.short())
    }

    pub fn has(&self, family: u16) -> bool {
        family == Endpoint::V4 || !self.long.is_empty()
    }
}

pub fn interface(card: &Card, family: u16) -> Interface {
    let row = card.row();
    Interface {
        family,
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

/// Gives the table with the rows of one version or of both.
unsafe fn table<T: Copy>(
    family: u16,
    target: *mut *mut u8,
    mut rows: Vec<T>,
    family_of: impl Fn(&T) -> u16,
) -> u32 {
    if ![AF_UNSPEC, AF_INET as u32, AF_INET6].contains(&(family as u32)) {
        return error::INVALID_PARAMETER;
    }
    rows.retain(|row| family as u32 == AF_UNSPEC || family_of(row) == family);
    unsafe { new_table(&rows, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpForwardTable2(family: u16, target: *mut *mut u8) -> u32 {
    let rows = routes(NO_WAIT).iter().map(forward).collect();
    unsafe { table(family, target, rows, |row: &Forward| row.to.family) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUnicastIpAddressTable(family: u16, target: *mut *mut u8) -> u32 {
    let cards = cards(NO_WAIT);
    let of = |card| Card::all(card).map(move |own| unicast(card, &own));
    let rows = cards.iter().flat_map(of).collect();
    unsafe { table(family, target, rows, |row: &Unicast| row.address.family) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpInterfaceTable(family: u16, target: *mut *mut u8) -> u32 {
    let cards = cards(NO_WAIT);
    let of = |card| {
        let versions = [Endpoint::V6, Endpoint::V4].into_iter();
        let own = versions.filter(move |version| Card::has(card, *version));
        own.map(move |version| interface(card, version))
    };
    let rows = cards.iter().flat_map(of).collect();
    unsafe { table(family, target, rows, |row: &Interface| row.family) }
}

/// `MIB_IPNET_ROW2`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Near {
    address: Address,
    index: u32,
    id: u64,
    mac: [u8; 32],
    mac_length: u32,
    state: u32,
    flags: u32,
    reached: u32,
}

/// The computers of this network whose card is known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpNetTable2(family: u16, target: *mut *mut u8) -> u32 {
    const REACHABLE: u32 = 5;
    const IS_ROUTER: u32 = 1;
    let cards = cards(NO_WAIT);
    let Some(card) = cards.iter().find(|card| card.index == network::CARD) else {
        return error::NOT_FOUND;
    };
    let row = |one: Neighbor| {
        let mut mac = [0; 32];
        mac[..one.mac.len()].copy_from_slice(&one.mac);
        let known = Endpoint {
            address: one.address,
            family: one.family,
            ..Endpoint::default()
        };
        let address = known.ip();
        let is_router = match address {
            IpAddr::V4(address) => card.gateway == Some(address.octets()),
            IpAddr::V6(address) => card.long_gateway == Some(address),
        };
        Near {
            address: endpoint(address, card.index).into(),
            index: card.index,
            id: card.luid(),
            mac,
            mac_length: one.mac.len() as u32,
            state: REACHABLE,
            flags: if is_router { IS_ROUTER } else { 0 },
            reached: 0,
        }
    };
    let rows = neighbors().into_iter().map(row).collect();
    // SAFETY: the caller guarantees it.
    unsafe { table(family, target, rows, |row: &Near| row.address.family) }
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
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(wanted) = Address::read(&raw const (*row).address) else {
            return error::INVALID_PARAMETER;
        };
        let Some(card) = find((*row).id, (*row).index) else {
            return error::NOT_FOUND;
        };
        match card.all().find(|own| own.address == wanted.ip()) {
            Some(own) => row.write(unicast(&card, &own)),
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
    // SAFETY: the caller guarantees it.
    unsafe {
        let family = (*row).family;
        if ![Endpoint::V4, Endpoint::V6].contains(&family) {
            return error::INVALID_PARAMETER;
        }
        match find((*row).id, (*row).index) {
            Some(card) if card.has(family) => row.write(interface(&card, family)),
            Some(_) => return error::NOT_FOUND,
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
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(to) = Address::read(to) else {
            return error::INVALID_PARAMETER;
        };
        let Some(found) = best(to.ip()) else {
            return error::NETWORK_UNREACHABLE;
        };
        let Some(card) = find(found.id, found.card) else {
            return error::NETWORK_UNREACHABLE;
        };
        // The one going out from the same network if possible and, if not, the one from outside it.
        let near = |own: &Own| matches!(own.address, IpAddr::V6(ip) if ip.is_unicast_link_local());
        let same = |own: &Own| own.address.is_ipv4() == to.ip().is_ipv4();
        let together = |own: &Own| (bits(own.address) ^ bits(to.ip())) & mask(own.length) == 0;
        let fitting = card.all().filter(same);
        let Some(own) = fitting.max_by_key(|own| (together(own), !near(own))) else {
            return error::NETWORK_UNREACHABLE;
        };
        route.write(forward(&found));
        source.write(endpoint(own.address, card.index).into());
    }
    0
}

// --- Rows to fill in ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeIpForwardEntry(row: *mut Forward) {
    // SAFETY: guaranteed by the caller. All zeros is a valid row.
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
    /// Let the system decide.
    const UNCHANGED: u32 = 16;
    // SAFETY: same as above.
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
    // SAFETY: same as above.
    unsafe { row.write(empty) };
}

/// What can be chosen is in `settings.rs`: one address for the card, and not more routes.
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
    FlushIpNetTable2 ResolveIpNetEntry2 SendARP SetIfEntry SetIpForwardEntry
    SetIpForwardEntry2 SetIpInterfaceEntry SetTcpEntry SetUnicastIpAddressEntry
}
