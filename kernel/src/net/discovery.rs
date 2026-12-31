//! What a machine finds out on its own in IPv6: which addresses it takes, which way is out and
//! where each neighbor is (RFC 4861, 4862 and 8106).
//!
//! The first address comes from the card and is only valid on this network. The others are allowed
//! by the router, if there is one, when it advertises its network, or are given by a server
//! (`long_dhcp`).

use super::counters;
use super::packet::{
    HOP_BY_HOP, ICMP6, LARGEST, Link, Mac, Packet, Way, checksum, long_address_at, pseudo_header,
    u16_at, u32_at,
};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::vec::Vec;
use comun::nt::{LongAddress, LongInformation, NetworkSettings, Status};
use core::net::{IpAddr, Ipv6Addr};

/// ICMP messages understood here.
pub const GROUP_QUERY: u8 = 130;
const ROUTER_SOLICITATION: u8 = 133;
const ROUTER_ADVERTISEMENT: u8 = 134;
const NEIGHBOR_SOLICITATION: u8 = 135;
const NEIGHBOR_ADVERTISEMENT: u8 = 136;
const GROUP_REPORT: u8 = 143;

/// The options they carry.
const SOURCE_MAC: u8 = 1;
const TARGET_MAC: u8 = 2;
const PREFIX: u8 = 3;
const SIZE: u8 = 5;
const NAME_SERVER: u8 = 25;

const ALL: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 1);
const ROUTERS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 2);
const REPORTS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 0x16);

/// With another number it would have gone through some router.
const NOT_FORWARDED: u8 = 255;
/// How long the others have to say that an address is already theirs.
const CHECK: u64 = TICKS_PER_SECOND;
/// How often a router is asked for, and how many times.
const RETRY: u64 = 4 * TICKS_PER_SECOND;
const ATTEMPTS: u32 = 3;
/// How long to wait for the first one before assuming there is none.
const PATIENCE: u64 = 3 * TICKS_PER_SECOND;
/// Ninguna red admite menos.
const SMALLEST: usize = 1280;
/// More than this is only sent by someone who wants to cause trouble.
const MOST: usize = 8;

/// An address of this machine.
struct Own {
    address: Ipv6Addr,
    /// How many bits belong to the network.
    length: u8,
    /// Until then it is being checked whether it already belongs to someone else.
    ready: u64,
    preferred: u64,
    valid: u64,
    /// Someone has chosen it.
    is_manual: bool,
}

impl Own {
    fn is_ready(&self) -> bool {
        ticks() >= self.ready
    }
}

/// A network whose machines are right here.
struct Network {
    address: Ipv6Addr,
    length: u8,
    valid: u64,
}

pub struct Discovery {
    /// The first one, unless it belongs to someone else, is the one that is only valid on this
    /// network.
    own: Vec<Own>,
    networks: Vec<Network>,
    /// Each one, and until when.
    gateway: Option<(Ipv6Addr, u64)>,
    dns: Option<(Ipv6Addr, u64)>,
    /// Those someone has chosen, which go before the ones above. If there are none, zeros.
    manual_gateway: Ipv6Addr,
    manual_dns: [Ipv6Addr; 2],
    /// What fits in a packet over this network.
    largest: usize,
    /// And to some machines, if less fits along the way.
    paths: Vec<(Ipv6Addr, usize)>,
    asked: u32,
    next: u64,
    patience: u64,
    has_started: bool,
    /// What the router says has to be requested over DHCPv6: everything, or only the names.
    dhcp: (bool, bool),
}

/// The tick at which those seconds will have passed. The highest number means forever.
fn after(seconds: u32) -> u64 {
    match seconds {
        u32::MAX => u64::MAX,
        seconds => ticks() + seconds as u64 * TICKS_PER_SECOND,
    }
}

fn seconds_until(until: u64) -> u32 {
    match until {
        u64::MAX => u32::MAX,
        until => (until.saturating_sub(ticks()) / TICKS_PER_SECOND) as u32,
    }
}

fn same_network(a: Ipv6Addr, b: Ipv6Addr, length: u8) -> bool {
    let mask = u128::MAX.checked_shl(128 - length as u32).unwrap_or(0);
    (a.to_bits() ^ b.to_bits()) & mask == 0
}

/// Only valid on this network, whether for one machine or several.
pub fn is_near(address: Ipv6Addr) -> bool {
    let scope = address.octets()[1] & 0xF;
    address.is_unicast_link_local() || address.is_multicast() && scope <= 2
}

/// The group in which an address is asked about.
fn group_of(address: Ipv6Addr) -> Ipv6Addr {
    let [.., a, b] = address.segments();
    Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 1, 0xFF00 | a & 0xFF, b)
}

/// The 64 bits on the right, which come from the physical address.
fn identifier(mac: Mac) -> u128 {
    let [a, b, c, d, e, f] = mac;
    u64::from_be_bytes([a ^ 2, b, c, 0xFF, 0xFE, d, e, f]) as u128
}

impl Discovery {
    pub fn new() -> Self {
        Self {
            own: Vec::new(),
            networks: Vec::new(),
            gateway: None,
            dns: None,
            manual_gateway: Ipv6Addr::UNSPECIFIED,
            manual_dns: [Ipv6Addr::UNSPECIFIED; 2],
            largest: LARGEST,
            paths: Vec::new(),
            asked: 0,
            next: 0,
            patience: 0,
            has_started: false,
            dhcp: (false, false),
        }
    }

    /// Does anything have to be requested over DHCPv6? Everything, or only the names.
    pub fn wants_dhcp(&self) -> (bool, bool) {
        self.dhcp
    }

    /// Whom to ask for names, and until when.
    pub fn set_names(&mut self, server: Ipv6Addr, until: u64) {
        self.dns = Some((server, until));
    }

    /// Those that can already be used.
    pub fn addresses(&self) -> Vec<IpAddr> {
        let ready = self.own.iter().filter(|own| own.is_ready());
        ready.map(|own| own.address.into()).collect()
    }

    pub fn has(&self, address: Ipv6Addr) -> bool {
        let mut own = self.own.iter();
        own.any(|own| own.address == address && own.is_ready())
    }

    /// Is it one of the groups that must be joined?
    pub fn hears(&self, to: Ipv6Addr) -> bool {
        to == ALL || self.own.iter().any(|own| group_of(own.address) == to)
    }

    /// Which address is used to talk to another one, if any will do.
    pub fn source(&self, to: Ipv6Addr) -> Option<Ipv6Addr> {
        let near = is_near(to);
        let now = ticks();
        let fitting = self
            .own
            .iter()
            .filter(|own| own.is_ready() && own.address.is_unicast_link_local() == near);
        // The one on its same network if possible, and preferably one with time left.
        let best = fitting.max_by_key(|own| {
            let together = same_network(own.address, to, own.length);
            (own.preferred > now, together)
        });
        best.map(|own| own.address)
    }

    /// How many bits of its address are equal, if that machine is on some network of this one.
    pub fn beside(&self, to: Ipv6Addr) -> Option<u8> {
        let networks = self.networks.iter().map(|one| (one.address, one.length));
        let manual = self.own.iter().filter(|own| own.is_manual);
        let all = networks.chain(manual.map(|own| (own.address, own.length)));
        let near = all.filter(|&(address, length)| same_network(address, to, length));
        match is_near(to) {
            true => Some(128),
            false => near.map(|(_, length)| length).max(),
        }
    }

    pub fn forget_gateway(&mut self) {
        (self.gateway, self.manual_gateway) = (None, Ipv6Addr::UNSPECIFIED);
    }

    pub fn gateway(&self) -> Option<Ipv6Addr> {
        match self.manual_gateway.is_unspecified() {
            true => self.gateway.map(|gateway| gateway.0),
            false => Some(self.manual_gateway),
        }
    }

    fn dns(&self) -> [Ipv6Addr; 2] {
        let given = self.dns.map_or(Ipv6Addr::UNSPECIFIED, |one| one.0);
        match self.manual_dns[0].is_unspecified() {
            true => [given, Ipv6Addr::UNSPECIFIED],
            false => self.manual_dns,
        }
    }

    /// `has_route`: it is known who to give it to.
    pub fn reaches(&self, to: Ipv6Addr, has_route: bool) -> Result<bool, Status> {
        if to.is_unspecified() || self.has(to) {
            return Ok(true);
        }
        let is_known = to.is_multicast() || has_route;
        match self.source(to) {
            Some(_) if is_known => Ok(true),
            _ if ticks() < self.patience || !self.has_started => Ok(false),
            _ => Err(Status::NETWORK_UNREACHABLE),
        }
    }

    /// Whether an address is still being checked, or a router may still answer.
    pub fn is_asking(&self) -> bool {
        let has_router = self.gateway.is_some() || ticks() >= self.patience;
        !self.has_started || !has_router || !self.own.iter().all(Own::is_ready)
    }

    pub fn largest(&self, to: Ipv6Addr) -> usize {
        let path = self.paths.iter().find(|path| path.0 == to);
        path.map_or(self.largest, |path| path.1.min(self.largest))
    }

    /// Only packets of that size fit along the way to that machine.
    pub fn narrow(&mut self, to: Ipv6Addr, size: usize) {
        self.paths.retain(|path| path.0 != to);
        if self.paths.len() == MOST {
            self.paths.remove(0);
        }
        self.paths.push((to, size.max(SMALLEST)));
    }

    pub fn information(&self) -> LongInformation {
        let [dns, other_dns] = self.dns().map(|one| one.octets());
        let mut found = LongInformation {
            gateway: self.gateway().map_or([0; 16], |one| one.octets()),
            dns,
            other_dns,
            ..LongInformation::default()
        };
        let mut places = found.addresses.iter_mut();
        for own in self.own.iter().filter(|own| own.is_ready()) {
            if own.address.is_unicast_link_local() {
                found.local = own.address.octets();
            } else if let Some(place) = places.next() {
                *place = LongAddress {
                    address: own.address.octets(),
                    length: own.length as u32,
                    valid: seconds_until(own.valid),
                    preferred: seconds_until(own.preferred),
                };
            }
        }
        found
    }

    /// Removes what is no longer valid.
    fn forget(&mut self) {
        let now = ticks();
        self.own.retain(|own| own.valid > now);
        self.networks.retain(|network| network.valid > now);
        self.gateway = self.gateway.filter(|one| one.1 > now);
        self.dns = self.dns.filter(|one| one.1 > now);
    }
}

/// What has to be done on each tick.
pub fn tick(link: &mut Link) {
    let now = ticks();
    if !link.discovery.has_started {
        link.discovery.has_started = true;
        link.discovery.patience = now + CHECK + PATIENCE;
        let address = 0xFE80 << 112 | identifier(link.mac());
        add(link, address.into(), 64, u64::MAX, u64::MAX);
        choose(link);
    }
    link.discovery.forget();
    let known = &mut link.discovery;
    let is_time = now >= known.next && known.asked < ATTEMPTS && known.gateway.is_none();
    if is_time && let Some(from) = known.source(ROUTERS) {
        known.asked += 1;
        known.next = now + RETRY;
        let mac = option(SOURCE_MAC, link.mac());
        send(
            link,
            from,
            ROUTERS,
            ROUTER_SOLICITATION,
            0,
            &[&[0; 4], &mac],
        );
    }
}

fn option(kind: u8, mac: Mac) -> [u8; 8] {
    let [a, b, c, d, e, f] = mac;
    [kind, 1, a, b, c, d, e, f]
}

/// Sends a message that will not leave this network.
fn send(link: &mut Link, from: Ipv6Addr, to: Ipv6Addr, kind: u8, code: u8, parts: &[&[u8]]) {
    let message = message(from.into(), to.into(), kind, code, parts);
    link.send(
        from.into(),
        to.into(),
        ICMP6,
        Way::with_hops(NOT_FORWARDED),
        &[&message],
    );
}

/// A message with its checksum.
pub fn message(from: IpAddr, to: IpAddr, kind: u8, code: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut message = [&[kind, code, 0, 0], parts.concat().as_slice()].concat();
    let pseudo = pseudo_header(from, to, ICMP6, message.len());
    let sum = checksum(&[&pseudo, &message]);
    message[2..4].copy_from_slice(&sum.to_be_bytes());
    message
}

/// Takes an address, and asks whether it already belongs to someone.
fn add(link: &mut Link, address: Ipv6Addr, length: u8, preferred: u64, valid: u64) {
    link.discovery.own.push(Own {
        address,
        length,
        ready: ticks() + CHECK,
        preferred,
        valid,
        is_manual: false,
    });
    let group = group_of(address);
    report(link, group);
    let body: [&[u8]; 2] = [&[0; 4], &address.octets()];
    let nobody = Ipv6Addr::UNSPECIFIED;
    send(link, nobody, group, NEIGHBOR_SOLICITATION, 0, &body);
}

/// Uses what someone has chosen. Without having started yet, it is done when starting.
pub fn choose(link: &mut Link) {
    let settings: NetworkSettings = link.settings;
    let known = &mut link.discovery;
    if !known.has_started {
        return;
    }
    known.manual_gateway = settings.long_gateway.into();
    known.manual_dns = settings.long_dns.map(Ipv6Addr::from);
    let (address, length) = (Ipv6Addr::from(settings.long_address), settings.long_length);
    let is_same = |own: &Own| own.address == address && own.length as u32 == length;
    known.own.retain(|own| !own.is_manual || is_same(own));
    if address.is_unspecified() || known.own.iter().any(|own| own.is_manual) {
        return;
    }
    // The same one could have come from the router.
    known.own.retain(|own| own.address != address);
    add(link, address, length as u8, u64::MAX, u64::MAX);
    if let Some(own) = link.discovery.own.last_mut() {
        own.is_manual = true;
    }
}

/// Takes the address that a server has given it, or extends its lifetimes, which are in seconds.
pub fn set_address(link: &mut Link, address: Ipv6Addr, preferred: u32, valid: u32) {
    let (preferred, valid) = (after(preferred), after(valid));
    let mut own = link.discovery.own.iter_mut();
    match own.find(|own| own.address == address) {
        Some(own) if own.is_manual => {}
        Some(own) => (own.preferred, own.valid) = (preferred, valid),
        // It is only known that this one is its own, not what else is on the network.
        None => add(link, address, 128, preferred, valid),
    }
}

/// Asks where a neighbor is.
pub fn solicit(link: &mut Link, address: Ipv6Addr) {
    let Some(from) = link.discovery.source(address) else {
        return;
    };
    let mac = option(SOURCE_MAC, link.mac());
    let body: [&[u8]; 3] = [&[0; 4], &address.octets(), &mac];
    let group = group_of(address);
    send(link, from, group, NEIGHBOR_SOLICITATION, 0, &body);
}

/// Tells the network that traffic for a group is wanted (RFC 3810).
pub fn report(link: &mut Link, group: Ipv6Addr) {
    /// From anyone who sends it.
    const FROM_ANYONE: u8 = 4;
    /// All the machines it passes through should look at it.
    const ALERT: [u8; 8] = [ICMP6, 0, 5, 2, 0, 0, 1, 0];
    let from = link.discovery.source(REPORTS);
    let (from, to) = (from.unwrap_or(Ipv6Addr::UNSPECIFIED).into(), REPORTS.into());
    let body: [&[u8]; 2] = [&[0, 0, 0, 1, FROM_ANYONE, 0, 0, 0], &group.octets()];
    let message = message(from, to, GROUP_REPORT, 0, &body);
    link.send(from, to, HOP_BY_HOP, Way::with_hops(1), &[&ALERT, &message]);
    // `send` does not see what message goes after the alert.
    counters::add_message(to, true, GROUP_REPORT);
}

/// Each option of a message: its type and what it carries, counting the first two bytes.
fn options(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let (kind, length) = (*data.first()?, *data.get(1)? as usize * 8);
        if length == 0 || length > data.len() {
            return None;
        }
        let (option, rest) = data.split_at(length);
        data = rest;
        Some((kind, option))
    })
}

fn mac_in(data: &[u8], wanted: u8) -> Option<Mac> {
    let (_, option) = options(data).find(|option| option.0 == wanted)?;
    option[2..8].try_into().ok()
}

/// Handles a message whose checksum has already been verified.
pub fn receive(link: &mut Link, packet: &Packet) {
    let data = packet.data;
    let IpAddr::V6(from) = packet.from else {
        return;
    };
    if packet.hops != NOT_FORWARDED || data.len() < 8 || data[1] != 0 {
        return;
    }
    match data[0] {
        ROUTER_ADVERTISEMENT if data.len() >= 16 && from.is_unicast_link_local() => {
            receive_router(link, from, data);
        }
        NEIGHBOR_SOLICITATION if data.len() >= 24 => receive_question(link, from, data),
        NEIGHBOR_ADVERTISEMENT if data.len() >= 24 => {
            let target = long_address_at(data, 8);
            if give_up(link, target) || link.is_here(target.into()) {
                return;
            }
            let mac = mac_in(&data[24..], TARGET_MAC);
            if let Some(mac) = mac.filter(|_| link.is_neighbor(target.into())) {
                link.learn(target.into(), mac);
            }
        }
        _ => {}
    }
}

/// Gives up an address that was being checked, because someone else already has it.
fn give_up(link: &mut Link, address: Ipv6Addr) -> bool {
    let own = &mut link.discovery.own;
    let is_taken = |own: &Own| own.address == address && !own.is_ready();
    let any = own.iter().any(is_taken);
    own.retain(|own| !is_taken(own));
    any
}

/// Someone asks about an address, which may be from here.
fn receive_question(link: &mut Link, from: Ipv6Addr, data: &[u8]) {
    const ASKED: u8 = 0x40;
    const REPLACES: u8 = 0x20;
    let target = long_address_at(data, 8);
    if from.is_unspecified() && give_up(link, target) || !link.discovery.has(target) {
        return;
    }
    // Whoever asks without an address wants to take that same one: let everyone hear it.
    let (to, flags) = match from.is_unspecified() {
        true => (ALL, REPLACES),
        false => (from, ASKED | REPLACES),
    };
    if !from.is_unspecified()
        && let Some(mac) = mac_in(&data[24..], SOURCE_MAC)
    {
        link.learn(from.into(), mac);
    }
    let mac = option(TARGET_MAC, link.mac());
    let body: [&[u8]; 3] = [&[flags, 0, 0, 0], &target.octets(), &mac];
    send(link, target, to, NEIGHBOR_ADVERTISEMENT, 0, &body);
}

/// What a router advertises: itself, the networks there are and whom to ask for names.
fn receive_router(link: &mut Link, from: Ipv6Addr, data: &[u8]) {
    const MANAGED: u8 = 0x80;
    const OTHER: u8 = 0x40;
    let lifetime = u16_at(data, 6) as u32;
    let known = &mut link.discovery;
    known.dhcp = (data[5] & MANAGED != 0, data[5] & OTHER != 0);
    match known.gateway {
        // While the first one is valid, it is not changed for another.
        Some((gateway, _)) if gateway != from => {}
        _ if lifetime == 0 => known.gateway = None,
        _ => known.gateway = Some((from, after(lifetime))),
    }
    if let Some(mac) = mac_in(&data[16..], SOURCE_MAC) {
        link.learn(from.into(), mac);
    }
    for (kind, option) in options(&data[16..]) {
        match kind {
            SIZE => {
                let size = u32_at(option, 4) as usize;
                if (SMALLEST..=LARGEST).contains(&size) {
                    link.discovery.largest = size;
                }
            }
            PREFIX if option.len() == 32 => receive_prefix(link, option),
            NAME_SERVER if option.len() >= 24 => {
                let lifetime = u32_at(option, 4);
                let server = long_address_at(option, 8);
                link.discovery.dns = (lifetime > 0).then(|| (server, after(lifetime)));
            }
            _ => {}
        }
    }
}

fn receive_prefix(link: &mut Link, option: &[u8]) {
    const IS_HERE: u8 = 0x80;
    const FOR_ADDRESSES: u8 = 0x40;
    /// Nobody can remove an address sooner, in case the advertisement is fake.
    const LEAST: u32 = 2 * 60 * 60;
    let (length, flags) = (option[2], option[3]);
    let (valid, preferred) = (u32_at(option, 4), u32_at(option, 8));
    let prefix = long_address_at(option, 16);
    if length > 128 || prefix.is_multicast() || is_near(prefix) || preferred > valid {
        return;
    }
    let own = identifier(link.mac());
    let known = &mut link.discovery;
    if flags & IS_HERE != 0 {
        let is_same = |one: &Network| one.length == length && one.address == prefix;
        known.networks.retain(|one| !is_same(one));
        if valid > 0 && known.networks.len() < MOST {
            known.networks.push(Network {
                address: prefix,
                length,
                valid: after(valid),
            });
        }
    }
    if flags & FOR_ADDRESSES == 0 || length != 64 {
        return;
    }
    // Those given by a server do not come from here.
    let is_same = |own: &&mut Own| {
        !own.is_manual && own.length == length && same_network(own.address, prefix, length)
    };
    if let Some(own) = known.own.iter_mut().find(is_same) {
        own.preferred = after(preferred);
        let left = seconds_until(own.valid);
        if valid > LEAST || valid > left {
            own.valid = after(valid);
        } else if left > LEAST {
            own.valid = after(LEAST);
        }
    } else if valid > 0 && known.own.len() < MOST {
        let network = prefix.to_bits() >> 64 << 64;
        let address = network | own;
        // It is the one that someone has chosen.
        if known.own.iter().any(|own| own.address.to_bits() == address) {
            return;
        }
        add(link, address.into(), length, after(preferred), after(valid));
    }
}
