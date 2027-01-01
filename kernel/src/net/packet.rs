//! What is common to all the protocols: integers in network order, checksums and the sending of IP
//! packets over Ethernet, with ARP. Neighbors in IPv6 are handled by `discovery`.

use super::counters;
use super::discovery::{self, Discovery};
use super::fragments::{seal, split};
use super::routes::Routes;
use crate::arch::lines::Attend;
use crate::arch::pci::Device;
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::firewall;
use comun::nt::{Endpoint, NEIGHBORS, Neighbor, NetworkSettings, Status, Traffic, counter};
use comun::random;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub type Mac = [u8; 6];

const BROADCAST: Mac = [0xFF; 6];
pub const ETHERTYPE_IP: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;
pub const ETHERTYPE_LONG: u16 = 0x86DD;

/// The options for all the machines passed through, in IPv6.
pub const HOP_BY_HOP: u8 = 0;
pub const ICMP: u8 = 1;
pub const IGMP: u8 = 2;
pub const TCP: u8 = 6;
pub const UDP: u8 = 17;
/// The IPv6 ICMP.
pub const ICMP6: u8 = 58;

const IP_HEADER: usize = 20;
pub const LONG_HEADER: usize = 40;
/// What fits in an Ethernet frame.
pub const LARGEST: usize = 1500;
/// How many machines it can go through, as in Windows, if nothing else is said.
pub const TIME_TO_LIVE: u8 = 128;
/// The least that an IPv4 network accepts, for the few machines that do not say how much fits.
const SMALLEST: usize = 576;
const DO_NOT_FRAGMENT: u16 = 0x4000;

/// How a packet is sent.
#[derive(Clone, Copy)]
pub struct Way {
    /// How many machines it can go through.
    pub hops: u8,
    /// It cannot be split along the way.
    pub whole: bool,
    /// If it goes to a group, it also reaches those on this machine.
    pub returns: bool,
}

impl Way {
    pub const NORMAL: Self = Self::with_hops(TIME_TO_LIVE);

    pub const fn with_hops(hops: u8) -> Self {
        Self {
            hops,
            whole: false,
            returns: true,
        }
    }
}

/// Packets waiting for the address of their neighbor to be known.
const WAITING: usize = 64;

pub fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

pub fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

pub fn address_at(data: &[u8], at: usize) -> Ipv4Addr {
    Ipv4Addr::from_bits(u32_at(data, at))
}

/// Internet checksum (RFC 1071). Only the last part can have an odd number of bytes. It is zero
/// when verifying correct data.
pub fn checksum(parts: &[&[u8]]) -> u16 {
    let mut sum = 0u64;
    for part in parts {
        let (pairs, rest) = part.as_chunks::<2>();
        sum += pairs
            .iter()
            .map(|&pair| u16::from_be_bytes(pair) as u64)
            .sum::<u64>();
        if let [last] = rest {
            sum += (*last as u64) << 8;
        }
    }
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Pseudo-header that is included in the TCP and UDP checksum. The IPv4 one is shorter, and what is
/// left over does not change the sum.
pub fn pseudo_header(from: IpAddr, to: IpAddr, protocol: u8, length: usize) -> [u8; 40] {
    let mut header = [0; 40];
    match (from, to) {
        (IpAddr::V6(from), IpAddr::V6(to)) => {
            header[..16].copy_from_slice(&from.octets());
            header[16..32].copy_from_slice(&to.octets());
        }
        (IpAddr::V4(from), IpAddr::V4(to)) => {
            header[..4].copy_from_slice(&from.octets());
            header[4..8].copy_from_slice(&to.octets());
        }
        _ => {}
    }
    header[32..36].copy_from_slice(&(length as u32).to_be_bytes());
    header[39] = protocol;
    header
}

/// Received packet, already verified.
pub struct Packet<'a> {
    pub from: IpAddr,
    pub to: IpAddr,
    pub protocol: u8,
    /// How many more machines it could go through.
    pub hops: u8,
    pub data: &'a [u8],
    /// With its header.
    pub whole: &'a [u8],
}

impl<'a> Packet<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        match data.first()? >> 4 {
            4 => Self::parse_short(data),
            6 => Self::parse_long(data),
            _ => None,
        }
    }

    fn parse_short(data: &'a [u8]) -> Option<Self> {
        if data.len() < IP_HEADER {
            return None;
        }
        let header = (data[0] & 0xF) as usize * 4;
        // Ethernet pads short frames: the size in the header decides.
        let total = u16_at(data, 2) as usize;
        if header < IP_HEADER || total < header || total > data.len() {
            return None;
        }
        // `fragments` has already joined the pieces.
        let fragment = u16_at(data, 6) & 0x3FFF != 0;
        if fragment || checksum(&[&data[..header]]) != 0 {
            return None;
        }
        Some(Self {
            from: address_at(data, 12).into(),
            to: address_at(data, 16).into(),
            protocol: data[9],
            hops: data[8],
            data: &data[header..total],
            whole: &data[..total],
        })
    }

    fn parse_long(data: &'a [u8]) -> Option<Self> {
        const ROUTING: u8 = 43;
        const FOR_TARGET: u8 = 60;
        if data.len() < LONG_HEADER {
            return None;
        }
        let total = LONG_HEADER + u16_at(data, 4) as usize;
        let (from, to) = (long_address_at(data, 8), long_address_at(data, 24));
        // IPv4 addresses written as IPv6 do not travel over the network.
        let is_mixed = from.to_ipv4_mapped().is_some() || to.to_ipv4_mapped().is_some();
        if total > data.len() || is_mixed || from.is_multicast() {
            return None;
        }
        let (mut protocol, mut at) = (data[6], LONG_HEADER);
        while matches!(protocol, HOP_BY_HOP | ROUTING | FOR_TARGET) {
            let header = data[..total].get(at..at + 8)?;
            // It would still have to go through other machines.
            if protocol == ROUTING && header[3] != 0 {
                return None;
            }
            protocol = header[0];
            at += 8 + header[1] as usize * 8;
        }
        Some(Self {
            from: from.into(),
            to: to.into(),
            protocol,
            hops: data[7],
            data: data[..total].get(at..)?,
            whole: &data[..total],
        })
    }

    /// Verifies the checksum of a TCP or UDP segment, or of an IPv6 ICMP message.
    pub fn is_intact(&self) -> bool {
        let pseudo = pseudo_header(self.from, self.to, self.protocol, self.data.len());
        checksum(&[&pseudo, self.data]) == 0
    }
}

pub fn long_address_at(data: &[u8], at: usize) -> Ipv6Addr {
    let octets: [u8; 16] = data[at..at + 16].try_into().expect("son dieciséis bytes");
    octets.into()
}

#[derive(Clone, Copy, PartialEq)]
pub struct Config {
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub dns: [Ipv4Addr; 2],
}

impl Config {
    pub const NONE: Self = Self {
        address: Ipv4Addr::UNSPECIFIED,
        mask: Ipv4Addr::UNSPECIFIED,
        gateway: Ipv4Addr::UNSPECIFIED,
        dns: [Ipv4Addr::UNSPECIFIED; 2],
    };

    /// What someone has chosen, over what the network has given.
    fn chosen(settings: &NetworkSettings, given: Self) -> Self {
        if settings.is_off != 0 {
            return Self::NONE;
        }
        let dns = settings.dns.map(Ipv4Addr::from);
        if settings.address != [0; 4] {
            return Self {
                address: settings.address.into(),
                mask: settings.mask.into(),
                gateway: settings.gateway.into(),
                dns,
            };
        }
        match dns[0].is_unspecified() {
            true => given,
            false => Self { dns, ..given },
        }
    }

    pub fn is_ready(&self) -> bool {
        !self.address.is_unspecified()
    }

    /// Broadcast address of the local network.
    fn broadcast(&self) -> Ipv4Addr {
        self.address | !self.mask
    }

    /// Is it addressed to this machine?
    pub fn accepts(&self, to: Ipv4Addr) -> bool {
        self.is_ready() && (to == self.address || to.is_broadcast() || to == self.broadcast())
    }
}

/// What is asked of a card.
pub trait Nic: Send {
    fn mac(&self) -> Mac;
    fn traffic(&self) -> Traffic;
    /// Copies into `target` the next received frame, if any.
    fn receive(&mut self, target: &mut Vec<u8>) -> bool;
    fn send(&mut self, frame: &[u8]);

    /// The device, and how to attend its interrupts. After one there are no more until `rearm`.
    fn interrupts(&self) -> Option<(Device, Attend)> {
        None
    }

    /// Which device it is, if its driver is one of the kernel.
    fn device(&self) -> Option<Device> {
        None
    }

    /// It is going to be let go of: it no longer interrupts nor touches the memory. Dropping it gives
    /// back what it used.
    fn stop(&mut self) {}

    /// Asks it to interrupt with the next frame. False if some have already arrived.
    fn rearm(&mut self) -> bool {
        true
    }

    fn is_wireless(&self) -> bool {
        false
    }

    /// Whether it is that of a driver of Windows, which can go away.
    fn is_of_driver(&self) -> bool {
        false
    }

    /// Whether it is in some network. That of a cable is not looked at.
    fn is_up(&self) -> bool {
        true
    }
}

/// The card, if there is one, and what is needed to send packets through it.
pub struct Link {
    pub nic: Option<Box<dyn Nic>>,
    /// What is used: what has been chosen and, for the rest, what the network has given.
    pub config: Config,
    given: Config,
    pub settings: NetworkSettings,
    pub place: Place,
    pub routes: Routes,
    pub discovery: Discovery,
    neighbors: Vec<(IpAddr, Mac)>,
    waiting: Vec<(IpAddr, Vec<u8>)>,
    /// The groups from which some program wants to receive, and how many times it has been
    /// requested.
    groups: Vec<(IpAddr, usize)>,
    /// The packets for this very machine, which never go out.
    pub local: VecDeque<Vec<u8>>,
    /// Smaller packets fit on the way to some machines. `discovery` knows the IPv6 ones.
    paths: Vec<(Ipv4Addr, usize)>,
    /// Some program wants to see everything that goes out, and what is yet to be shown to it.
    pub is_watched: bool,
    pub seen: Vec<Vec<u8>>,
    identifier: u16,
}

/// The network that the card is in. It is told from others by the physical address of its router, as
/// Windows does.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    address: Ipv4Addr,
    gateway: Option<IpAddr>,
    /// Zeros until it answers.
    pub router: Mac,
    /// Someone has said of which kind it is. Until then, it is a public one.
    pub is_recognized: bool,
    pub is_private: bool,
    /// When the router is asked for again.
    next: u64,
}

impl Place {
    pub const NONE: Self = Self {
        address: Ipv4Addr::UNSPECIFIED,
        gateway: None,
        router: [0; 6],
        is_recognized: false,
        is_private: false,
        next: 0,
    };
}

/// Who a packet is given to.
enum Hop {
    /// To several, with a physical address that comes from theirs.
    Many(Mac),
    One(IpAddr),
}

impl Link {
    pub fn new(nic: Option<Box<dyn Nic>>) -> Self {
        Self {
            nic,
            config: Config::NONE,
            given: Config::NONE,
            settings: NetworkSettings::NONE,
            place: Place::NONE,
            routes: Vec::new(),
            discovery: Discovery::new(),
            neighbors: Vec::new(),
            waiting: Vec::new(),
            groups: Vec::new(),
            local: VecDeque::new(),
            paths: Vec::new(),
            is_watched: false,
            seen: Vec::new(),
            identifier: 0,
        }
    }

    /// The physical address, or zeros if there is no card.
    pub fn mac(&self) -> Mac {
        self.nic.as_ref().map_or([0; 6], |nic| nic.mac())
    }

    /// Is it in a private network, and not in a public one?
    pub fn is_private(&self) -> bool {
        self.place.is_private
    }

    /// What the firewall does in this kind of network.
    pub fn profile(&self) -> usize {
        match self.is_private() {
            true => firewall::PRIVATE,
            false => firewall::PUBLIC,
        }
    }

    /// Finds out whether it is still in the same network. In another one, or while it is not known,
    /// it is in a public one. Says whether it is of another kind than before.
    pub fn look_at_place(&mut self) -> bool {
        let was_private = self.place.is_private;
        let is_out = self.is_off() || !self.is_up();
        let gateway = self.gateway(true).or_else(|| self.gateway(false));
        let (address, gateway) = match is_out {
            true => (Ipv4Addr::UNSPECIFIED, None),
            false => (self.config.address, gateway),
        };
        if (address, gateway) != (self.place.address, self.place.gateway) {
            self.place = Place {
                address,
                gateway,
                ..Place::NONE
            };
        }
        if let Some(gateway) = gateway {
            let known = self.neighbors.iter().find(|one| one.0 == gateway);
            match known.map(|one| one.1) {
                Some(router) if router != self.place.router => {
                    self.place = Place {
                        address,
                        gateway: self.place.gateway,
                        router,
                        ..Place::NONE
                    };
                }
                None if self.place.router == [0; 6] && self.place.next <= ticks() => {
                    self.place.next = ticks() + TICKS_PER_SECOND;
                    self.ask_for(gateway);
                }
                _ => {}
            }
        }
        was_private != self.place.is_private
    }

    /// Is it an address of this machine?
    pub fn is_here(&self, address: IpAddr) -> bool {
        address.is_loopback()
            || match address {
                IpAddr::V4(address) => self.config.is_ready() && address == self.config.address,
                IpAddr::V6(address) => self.discovery.has(address),
            }
    }

    /// Is it addressed to this machine, alone or with others?
    pub fn accepts(&self, to: IpAddr) -> bool {
        self.is_here(to)
            || self.is_member(to)
            || match to {
                IpAddr::V4(to) => self.config.accepts(to),
                IpAddr::V6(to) => self.discovery.hears(to),
            }
    }

    /// Can it be reached yet? This very machine, always.
    pub fn reaches(&self, to: IpAddr) -> Result<bool, Status> {
        match (to, &self.nic) {
            _ if to.is_loopback() => Ok(true),
            (_, None) => Err(Status::NETWORK_UNREACHABLE),
            _ if self.is_off() || !self.is_up() => Err(Status::NETWORK_UNREACHABLE),
            (IpAddr::V4(_), _) if !self.config.is_ready() => Ok(false),
            (IpAddr::V4(_), _) if self.hop(to).is_none() => Err(Status::NETWORK_UNREACHABLE),
            (IpAddr::V4(_), _) => Ok(true),
            (IpAddr::V6(to), _) => self.discovery.reaches(to, self.hop(to.into()).is_some()),
        }
    }

    /// Which address is used to talk to another one.
    pub fn source_for(&self, to: IpAddr) -> IpAddr {
        match to {
            IpAddr::V4(to) if to.is_loopback() => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V4(_) => self.config.address.into(),
            IpAddr::V6(_) if self.is_here(to) => to,
            IpAddr::V6(to) => {
                let source = self.discovery.source(to);
                source.unwrap_or(Ipv6Addr::UNSPECIFIED).into()
            }
        }
    }

    /// What fits in each packet to that machine.
    pub fn largest(&self, to: IpAddr) -> usize {
        match to {
            IpAddr::V4(to) => {
                let path = self.paths.iter().find(|path| path.0 == to);
                path.map_or(LARGEST, |path| path.1)
            }
            IpAddr::V6(to) => self.discovery.largest(to),
        }
    }

    /// The TCP data that fits in each packet to that machine.
    pub fn segment(&self, to: IpAddr) -> usize {
        const HEADER: usize = 20;
        let header = if to.is_ipv4() { IP_HEADER } else { LONG_HEADER };
        self.largest(to) - header - HEADER
    }

    /// Only packets of that size fit along the way to that machine.
    pub fn narrow(&mut self, to: IpAddr, size: usize) {
        let to = match to {
            IpAddr::V4(to) => to,
            IpAddr::V6(to) => return self.discovery.narrow(to, size),
        };
        self.paths.retain(|path| path.0 != to);
        if self.paths.len() == NEIGHBORS {
            self.paths.remove(0);
        }
        self.paths.push((to, size.clamp(SMALLEST, LARGEST)));
    }

    fn transmit(&mut self, to: Mac, kind: u16, payload: &[u8]) {
        if self.is_off() {
            return;
        }
        if let Some(nic) = &mut self.nic {
            let frame = [&to[..], &nic.mac(), &kind.to_be_bytes(), payload].concat();
            nic.send(&frame);
        }
    }

    fn transmit_packet(&mut self, to: Mac, packet: &[u8]) {
        let kind = match packet[0] >> 4 {
            4 => ETHERTYPE_IP,
            _ => ETHERTYPE_LONG,
        };
        self.transmit(to, kind, packet);
    }

    /// Sends a packet. `parts` are the consecutive pieces of its contents.
    pub fn send(&mut self, from: IpAddr, to: IpAddr, protocol: u8, way: Way, parts: &[&[u8]]) {
        let mut packet = match (from, to) {
            (IpAddr::V4(from), IpAddr::V4(to)) => {
                self.short_header(from, to, protocol, way, &[], parts)
            }
            (IpAddr::V6(from), IpAddr::V6(to)) => long_header(from, to, protocol, way.hops, parts),
            _ => return,
        };
        for part in parts {
            packet.extend_from_slice(part);
        }
        if let ICMP | ICMP6 = protocol
            && let Some(&kind) = parts.concat().first()
        {
            counters::add_message(to, true, kind);
        }
        self.send_packet(to, packet, way);
    }

    /// Sends a packet with the header that a program has made, except what the system fills in: the
    /// size, the checksum and, if they are zero, the number and who sends it.
    pub fn send_own(&mut self, to: Ipv4Addr, mut packet: Vec<u8>, way: Way) -> Result<(), Status> {
        let header = packet.first().map_or(0, |first| (first & 0xF) as usize * 4);
        let is_short = packet.first().is_some_and(|first| first >> 4 == 4);
        let total = u16::try_from(packet.len());
        let Some(total) = total.ok().filter(|_| is_short && header >= IP_HEADER) else {
            return Err(Status::INVALID_PARAMETER);
        };
        if packet.len() < header {
            return Err(Status::INVALID_PARAMETER);
        }
        packet[2..4].copy_from_slice(&total.to_be_bytes());
        if packet[4..6] == [0, 0] {
            self.identifier = self.identifier.wrapping_add(1);
            packet[4..6].copy_from_slice(&self.identifier.to_be_bytes());
        }
        // It asks not to be split, or it is already a piece of another one.
        let whole = way.whole || u16_at(&packet, 6) != 0;
        if packet[12..16] == [0; 4]
            && let IpAddr::V4(own) = self.source_for(to.into())
        {
            packet[12..16].copy_from_slice(&own.octets());
        }
        seal(&mut packet, header);
        let way = Way { whole, ..way };
        if whole && packet.len() > self.largest(to.into()) && !self.is_here(to.into()) {
            return Err(Status::INVALID_BUFFER_SIZE);
        }
        self.send_packet(to.into(), packet, way);
        Ok(())
    }

    fn send_packet(&mut self, to: IpAddr, packet: Vec<u8>, way: Way) {
        counters::add(to, counter::SENT);
        if self.is_here(to) {
            return self.local.push_back(packet);
        }
        if self.is_watched {
            self.seen.push(packet.clone());
        }
        if way.returns && self.is_member(to) {
            self.local.push_back(packet.clone());
        }
        let largest = self.largest(to);
        if packet.len() <= largest {
            return self.forward(to, packet);
        }
        // Whoever does not want it split has already received an error, or will repeat it shorter.
        if way.whole {
            return counters::add(to, counter::NOT_SPLIT);
        }
        counters::add(to, counter::SPLIT);
        for piece in split(&packet, largest, random::next() as u32) {
            counters::add(to, counter::PIECES_MADE);
            self.forward(to, piece);
        }
    }

    /// `options` must take up a multiple of four bytes.
    fn short_header(
        &mut self,
        from: Ipv4Addr,
        to: Ipv4Addr,
        protocol: u8,
        way: Way,
        options: &[u8],
        parts: &[&[u8]],
    ) -> Vec<u8> {
        let header = IP_HEADER + options.len();
        let length = header + size(parts);
        self.identifier = self.identifier.wrapping_add(1);
        let mut packet = Vec::with_capacity(length);
        packet.extend([0x40 | (header / 4) as u8, 0]);
        packet.extend((length as u16).to_be_bytes());
        packet.extend(self.identifier.to_be_bytes());
        let place = if way.whole { DO_NOT_FRAGMENT } else { 0 };
        packet.extend(place.to_be_bytes());
        packet.extend([way.hops, protocol, 0, 0]);
        packet.extend(from.octets());
        packet.extend(to.octets());
        packet.extend_from_slice(options);
        let sum = checksum(&[&packet]);
        packet[10..12].copy_from_slice(&sum.to_be_bytes());
        packet
    }

    fn forward(&mut self, to: IpAddr, packet: Vec<u8>) {
        let hop = match self.hop(to) {
            Some(Hop::Many(mac)) => return self.transmit_packet(mac, &packet),
            Some(Hop::One(hop)) => hop,
            None => return counters::add(to, counter::NO_ROUTE),
        };
        match self.neighbors.iter().find(|(address, _)| *address == hop) {
            Some(&(_, mac)) => self.transmit_packet(mac, &packet),
            None => {
                if self.waiting.len() == WAITING {
                    counters::add(to, counter::DROPPED);
                    self.waiting.remove(0);
                }
                self.waiting.push((hop, packet));
                self.ask_for(hop);
            }
        }
    }

    /// Asks a neighbor for its physical address.
    fn ask_for(&mut self, neighbor: IpAddr) {
        match neighbor {
            IpAddr::V4(neighbor) => self.send_arp(1, BROADCAST, [0; 6], neighbor),
            IpAddr::V6(neighbor) => discovery::solicit(self, neighbor),
        }
    }

    /// How many bits of its address are equal, if that machine is on the network of this one.
    pub fn beside(&self, to: IpAddr) -> Option<u8> {
        match to {
            IpAddr::V4(to) => {
                let mask = self.config.mask;
                let is_local = to & mask == self.config.address & mask;
                (self.config.is_ready() && is_local).then(|| mask.to_bits().leading_ones() as u8)
            }
            IpAddr::V6(to) => self.discovery.beside(to),
        }
    }

    /// The router for everything else.
    pub fn gateway(&self, is_short: bool) -> Option<IpAddr> {
        match is_short {
            true if self.config.gateway.is_unspecified() => None,
            true => Some(self.config.gateway.into()),
            false => self.discovery.gateway().map(Into::into),
        }
    }

    /// Until the network says it again, or someone chooses another one.
    pub fn forget_gateway(&mut self, is_short: bool) {
        match is_short {
            true => self.config.gateway = Ipv4Addr::UNSPECIFIED,
            false => self.discovery.forget_gateway(),
        }
    }

    /// Outside the local network, everything goes through the gateway, except what has a route of
    /// its own.
    fn hop(&self, to: IpAddr) -> Option<Hop> {
        Some(match to {
            IpAddr::V4(to) if to.is_broadcast() || to == self.config.broadcast() => {
                Hop::Many(BROADCAST)
            }
            IpAddr::V4(to) if to.is_multicast() => {
                let [_, b, c, d] = to.octets();
                Hop::Many([1, 0, 0x5E, b & 0x7F, c, d])
            }
            IpAddr::V6(to) if to.is_multicast() => {
                let [.., a, b, c, d] = to.octets();
                Hop::Many([0x33, 0x33, a, b, c, d])
            }
            _ => {
                let beside = self.beside(to);
                let gateway = self.gateway(to.is_ipv4());
                let normal = beside.or(gateway.map(|_| 0));
                match self.added_hop(to, normal) {
                    Some(hop) => Hop::One(hop),
                    None if beside.is_some() => Hop::One(to),
                    None => Hop::One(gateway?),
                }
            }
        })
    }

    /// Which machine receives what goes to that other one.
    pub fn hop_address(&self, to: IpAddr) -> Option<IpAddr> {
        match self.hop(to)? {
            Hop::One(hop) => Some(hop),
            Hop::Many(_) => None,
        }
    }

    pub fn send_udp(&mut self, from_port: u16, to: SocketAddr, way: Way, data: &[u8]) {
        let length = 8 + data.len();
        let mut header = [0; 8];
        header[..2].copy_from_slice(&from_port.to_be_bytes());
        header[2..4].copy_from_slice(&to.port().to_be_bytes());
        header[4..6].copy_from_slice(&(length as u16).to_be_bytes());
        let from = self.source_for(to.ip());
        let pseudo = pseudo_header(from, to.ip(), UDP, length);
        // A zero would mean that there is no checksum.
        let sum = match checksum(&[&pseudo, &header, data]) {
            0 => 0xFFFF,
            sum => sum,
        };
        header[6..].copy_from_slice(&sum.to_be_bytes());
        counters::add(to.ip(), counter::DATAGRAMS_SENT);
        self.send(from, to.ip(), UDP, way, &[&header, data]);
    }

    fn send_arp(&mut self, operation: u16, to: Mac, target: Mac, address: Ipv4Addr) {
        let mut message = Vec::with_capacity(28);
        message.extend([0, 1, 8, 0, 6, 4]); // Ethernet and IPv4, with their sizes
        message.extend(operation.to_be_bytes());
        message.extend(self.mac());
        message.extend(self.config.address.octets());
        message.extend(target);
        message.extend(address.octets());
        self.transmit(to, ETHERTYPE_ARP, &message);
    }

    pub fn receive_arp(&mut self, data: &[u8]) {
        if data.len() < 28 || data[..6] != [0, 1, 8, 0, 6, 4] || !self.config.is_ready() {
            return;
        }
        let mac: Mac = data[8..14].try_into().expect("son seis bytes");
        let (from, to) = (address_at(data, 14), address_at(data, 24));
        if to != self.config.address || from.is_unspecified() {
            return;
        }
        if u16_at(data, 6) == 1 {
            self.send_arp(2, mac, mac, from);
        }
        self.learn(from.into(), mac);
    }

    pub fn known_neighbors(&self) -> [Neighbor; NEIGHBORS] {
        let mut all = [Neighbor::default(); NEIGHBORS];
        for (place, (address, mac)) in all.iter_mut().zip(&self.neighbors) {
            place.mac = *mac;
            match address {
                IpAddr::V4(address) => {
                    place.family = Endpoint::V4;
                    place.address[..4].copy_from_slice(&address.octets());
                }
                IpAddr::V6(address) => {
                    place.family = Endpoint::V6;
                    place.address = address.octets();
                }
            }
        }
        all
    }

    /// Remembers where a neighbor is and sends it what was waiting to know that.
    pub fn learn(&mut self, from: IpAddr, mac: Mac) {
        self.neighbors.retain(|(address, _)| *address != from);
        if self.neighbors.len() == NEIGHBORS {
            self.neighbors.remove(0);
        }
        self.neighbors.push((from, mac));
        let ready: Vec<_> = self
            .waiting
            .extract_if(.., |(hop, _)| *hop == from)
            .collect();
        for (_, packet) in ready {
            self.transmit_packet(mac, &packet);
        }
    }

    /// It is known, or it is being asked for.
    pub fn is_neighbor(&self, address: IpAddr) -> bool {
        let known = self.neighbors.iter().any(|one| one.0 == address);
        known || self.waiting.iter().any(|one| one.0 == address)
    }

    /// With another configuration, the known neighbors are no longer valid.
    pub fn is_off(&self) -> bool {
        self.settings.is_off != 0
    }

    pub fn is_up(&self) -> bool {
        self.nic.as_ref().is_some_and(|nic| nic.is_up())
    }

    /// Does the IPv4 address have to be asked for?
    pub fn wants_dhcp(&self) -> bool {
        !self.is_off() && self.settings.address == [0; 4]
    }

    /// Whoever was around may not be there any more.
    pub fn forget_neighbors(&mut self) {
        self.neighbors.clear();
        self.waiting.clear();
        self.paths.clear();
    }

    /// Uses what the network has given, except for what has been chosen.
    pub fn configure(&mut self, given: Config) {
        self.given = given;
        self.reconfigure();
    }

    /// Looks again at what has been chosen.
    pub fn reconfigure(&mut self) {
        let config = Config::chosen(&self.settings, self.given);
        if config.address != self.config.address {
            self.neighbors.retain(|(address, _)| address.is_ipv6());
            self.waiting.retain(|(hop, _)| hop.is_ipv6());
        }
        let is_new = config.address != self.config.address && config.is_ready();
        self.config = config;
        if is_new {
            self.report_groups(false);
        }
    }

    // --- Grupos ---

    fn is_member(&self, group: IpAddr) -> bool {
        self.groups.iter().any(|one| one.0 == group)
    }

    pub fn join(&mut self, group: IpAddr) {
        match self.groups.iter_mut().find(|one| one.0 == group) {
            Some((_, count)) => *count += 1,
            None => {
                self.groups.push((group, 1));
                self.report(group);
            }
        }
    }

    /// Routers realize on their own that it is no longer wanted.
    pub fn leave(&mut self, group: IpAddr) {
        self.groups.retain_mut(|one| {
            one.1 -= (one.0 == group) as usize;
            one.1 > 0
        });
    }

    /// Repeats from which groups traffic is wanted, those of one version.
    pub fn report_groups(&mut self, is_long: bool) {
        for (group, _) in self.groups.clone() {
            if group.is_ipv6() == is_long {
                self.report(group);
            }
        }
    }

    /// Tells the network that traffic for a group is wanted.
    fn report(&mut self, group: IpAddr) {
        const REPORT: u8 = 0x16;
        /// All the machines it passes through should look at it.
        const ALERT: [u8; 4] = [0x94, 4, 0, 0];
        match group {
            IpAddr::V6(group) => discovery::report(self, group),
            IpAddr::V4(group) if self.config.is_ready() => {
                let mut message = [REPORT, 0, 0, 0, 0, 0, 0, 0];
                message[4..].copy_from_slice(&group.octets());
                let sum = checksum(&[&message]);
                message[2..4].copy_from_slice(&sum.to_be_bytes());
                let (from, way) = (self.config.address, Way::with_hops(1));
                let mut packet = self.short_header(from, group, IGMP, way, &ALERT, &[&message]);
                packet.extend(message);
                if let Some(Hop::Many(mac)) = self.hop(group.into()) {
                    self.transmit_packet(mac, &packet);
                }
            }
            IpAddr::V4(_) => {}
        }
    }
}

fn size(parts: &[&[u8]]) -> usize {
    parts.iter().map(|part| part.len()).sum()
}

fn long_header(from: Ipv6Addr, to: Ipv6Addr, protocol: u8, hops: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length = size(parts);
    let mut packet = Vec::with_capacity(LONG_HEADER + length);
    packet.extend([0x60, 0, 0, 0]);
    packet.extend((length as u16).to_be_bytes());
    packet.extend([protocol, hops]);
    packet.extend(from.octets());
    packet.extend(to.octets());
    packet
}
