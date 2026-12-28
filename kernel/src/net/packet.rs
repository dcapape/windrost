//! Lo común a todos los protocolos: enteros en orden de red, sumas de
//! comprobación y el envío de paquetes IP sobre Ethernet, con ARP. De los vecinos en IPv6 se
//! ocupa `discovery`.

use super::discovery::{self, Discovery};
use super::fragments::{seal, split};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::nt::{Status, Traffic};
use comun::random;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub type Mac = [u8; 6];

const BROADCAST: Mac = [0xFF; 6];
pub const ETHERTYPE_IP: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;
pub const ETHERTYPE_LONG: u16 = 0x86DD;

/// Las opciones para todos los equipos por los que se pasa, en IPv6.
pub const HOP_BY_HOP: u8 = 0;
pub const ICMP: u8 = 1;
pub const IGMP: u8 = 2;
pub const TCP: u8 = 6;
pub const UDP: u8 = 17;
/// El ICMP de IPv6.
pub const ICMP6: u8 = 58;

const IP_HEADER: usize = 20;
pub const LONG_HEADER: usize = 40;
/// Lo que cabe en una trama Ethernet.
pub const LARGEST: usize = 1500;
/// Por cuántos equipos puede pasar, como en Windows, si no se dice otra cosa.
pub const TIME_TO_LIVE: u8 = 128;
/// Lo menos que admite una red de IPv4, por los pocos equipos que no dicen cuánto cabe.
const SMALLEST: usize = 576;
const DO_NOT_FRAGMENT: u16 = 0x4000;

/// Cómo se envía un paquete.
#[derive(Clone, Copy)]
pub struct Way {
    /// Por cuántos equipos puede pasar.
    pub hops: u8,
    /// No se puede partir por el camino.
    pub whole: bool,
    /// Si va a un grupo, llega también a los de este equipo.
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

/// Vecinos cuya dirección se recuerda.
const NEIGHBORS: usize = 16;
/// Paquetes que esperan a conocer la dirección de su vecino.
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

/// Suma de comprobación de Internet (RFC 1071). Solo la última parte puede tener
/// un número impar de bytes. Vale cero al comprobar unos datos correctos.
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

/// Cabecera ficticia que entra en la suma de TCP y UDP. La de IPv4 es más corta, y lo que
/// sobra no cambia la suma.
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

/// Paquete recibido, ya comprobado.
pub struct Packet<'a> {
    pub from: IpAddr,
    pub to: IpAddr,
    pub protocol: u8,
    /// Por cuántos equipos más podía pasar.
    pub hops: u8,
    pub data: &'a [u8],
    /// Con su cabecera.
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
        // Ethernet rellena las tramas cortas: manda el tamaño de la cabecera.
        let total = u16_at(data, 2) as usize;
        if header < IP_HEADER || total < header || total > data.len() {
            return None;
        }
        // Los trozos ya los ha juntado `fragments`.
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
        // Las de IPv4 escritas como de IPv6 no viajan por la red.
        let is_mixed = from.to_ipv4_mapped().is_some() || to.to_ipv4_mapped().is_some();
        if total > data.len() || is_mixed || from.is_multicast() {
            return None;
        }
        let (mut protocol, mut at) = (data[6], LONG_HEADER);
        while matches!(protocol, HOP_BY_HOP | ROUTING | FOR_TARGET) {
            let header = data[..total].get(at..at + 8)?;
            // Aún tendría que pasar por otros equipos.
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

    /// Comprueba la suma de un segmento TCP o UDP, o de un mensaje ICMP de IPv6.
    pub fn is_intact(&self) -> bool {
        let pseudo = pseudo_header(self.from, self.to, self.protocol, self.data.len());
        checksum(&[&pseudo, self.data]) == 0
    }
}

pub fn long_address_at(data: &[u8], at: usize) -> Ipv6Addr {
    let octets: [u8; 16] = data[at..at + 16].try_into().expect("son dieciséis bytes");
    octets.into()
}

#[derive(Clone, Copy)]
pub struct Config {
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub dns: Ipv4Addr,
}

impl Config {
    pub const NONE: Self = Self {
        address: Ipv4Addr::UNSPECIFIED,
        mask: Ipv4Addr::UNSPECIFIED,
        gateway: Ipv4Addr::UNSPECIFIED,
        dns: Ipv4Addr::UNSPECIFIED,
    };

    pub fn is_ready(&self) -> bool {
        !self.address.is_unspecified()
    }

    /// Dirección de difusión de la red local.
    fn broadcast(&self) -> Ipv4Addr {
        self.address | !self.mask
    }

    /// ¿Va dirigido a este equipo?
    pub fn accepts(&self, to: Ipv4Addr) -> bool {
        self.is_ready() && (to == self.address || to.is_broadcast() || to == self.broadcast())
    }
}

/// Lo que se le pide a una tarjeta.
pub trait Nic: Send {
    fn mac(&self) -> Mac;
    fn traffic(&self) -> Traffic;
    /// Copia en `target` la siguiente trama recibida, si la hay.
    fn receive(&mut self, target: &mut Vec<u8>) -> bool;
    fn send(&mut self, frame: &[u8]);
}

/// La tarjeta, si la hay, y lo que hace falta para enviar paquetes por ella.
pub struct Link {
    pub nic: Option<Box<dyn Nic>>,
    pub config: Config,
    pub discovery: Discovery,
    neighbors: Vec<(IpAddr, Mac)>,
    waiting: Vec<(IpAddr, Vec<u8>)>,
    /// Los grupos de los que algún programa quiere recibir, y cuántas veces lo han pedido.
    groups: Vec<(IpAddr, usize)>,
    /// Los paquetes para este mismo equipo, que no llegan a salir.
    pub local: VecDeque<Vec<u8>>,
    /// Hasta algunos equipos caben paquetes más pequeños. Los de IPv6 los sabe `discovery`.
    paths: Vec<(Ipv4Addr, usize)>,
    /// Algún programa quiere ver todo lo que sale, y lo que falta por enseñarle.
    pub is_watched: bool,
    pub seen: Vec<Vec<u8>>,
    identifier: u16,
}

/// A quién se le da un paquete.
enum Hop {
    /// A varios, con una dirección física que sale de la suya.
    Many(Mac),
    One(IpAddr),
}

impl Link {
    pub fn new(nic: Option<Box<dyn Nic>>) -> Self {
        Self {
            nic,
            config: Config::NONE,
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

    /// La dirección física, o ceros si no hay tarjeta.
    pub fn mac(&self) -> Mac {
        self.nic.as_ref().map_or([0; 6], |nic| nic.mac())
    }

    /// ¿Es una dirección de este equipo?
    pub fn is_here(&self, address: IpAddr) -> bool {
        address.is_loopback()
            || match address {
                IpAddr::V4(address) => self.config.is_ready() && address == self.config.address,
                IpAddr::V6(address) => self.discovery.has(address),
            }
    }

    /// ¿Va dirigido a este equipo, solo o con otros?
    pub fn accepts(&self, to: IpAddr) -> bool {
        self.is_here(to)
            || self.is_member(to)
            || match to {
                IpAddr::V4(to) => self.config.accepts(to),
                IpAddr::V6(to) => self.discovery.hears(to),
            }
    }

    /// ¿Se puede llegar ya? A este mismo equipo, siempre.
    pub fn reaches(&self, to: IpAddr) -> Result<bool, Status> {
        match (to, &self.nic) {
            _ if to.is_loopback() => Ok(true),
            (_, None) => Err(Status::NETWORK_UNREACHABLE),
            (IpAddr::V4(_), _) => Ok(self.config.is_ready()),
            (IpAddr::V6(to), _) => self.discovery.reaches(to),
        }
    }

    /// Con qué dirección se habla con otra.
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

    /// Lo que cabe en cada paquete hasta ese equipo.
    pub fn largest(&self, to: IpAddr) -> usize {
        match to {
            IpAddr::V4(to) => {
                let path = self.paths.iter().find(|path| path.0 == to);
                path.map_or(LARGEST, |path| path.1)
            }
            IpAddr::V6(to) => self.discovery.largest(to),
        }
    }

    /// Los datos de TCP que caben en cada paquete hasta ese equipo.
    pub fn segment(&self, to: IpAddr) -> usize {
        const HEADER: usize = 20;
        let header = if to.is_ipv4() { IP_HEADER } else { LONG_HEADER };
        self.largest(to) - header - HEADER
    }

    /// Por el camino a ese equipo solo caben paquetes de ese tamaño.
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

    /// Envía un paquete. `parts` son los trozos consecutivos de su contenido.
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
        self.send_packet(to, packet, way);
    }

    /// Envía un paquete con la cabecera que ha hecho un programa, menos lo que rellena el
    /// sistema: el tamaño, la suma y, si van a cero, el número y quién lo envía.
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
        // Pide que no se parta, o ya es un trozo de otro.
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
        // Quien no quiere que se parta ya ha recibido un error, o lo repetirá más corto.
        if !way.whole {
            for piece in split(&packet, largest, random::next() as u32) {
                self.forward(to, piece);
            }
        }
    }

    /// `options` debe ocupar un múltiplo de cuatro bytes.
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
            None => return,
        };
        match self.neighbors.iter().find(|(address, _)| *address == hop) {
            Some(&(_, mac)) => self.transmit_packet(mac, &packet),
            None => {
                if self.waiting.len() == WAITING {
                    self.waiting.remove(0);
                }
                self.waiting.push((hop, packet));
                match hop {
                    IpAddr::V4(hop) => self.send_arp(1, BROADCAST, [0; 6], hop),
                    IpAddr::V6(hop) => discovery::solicit(self, hop),
                }
            }
        }
    }

    /// Fuera de la red local, todo pasa por la puerta de enlace.
    fn hop(&self, to: IpAddr) -> Option<Hop> {
        Some(match to {
            IpAddr::V4(to) if to.is_broadcast() || to == self.config.broadcast() => {
                Hop::Many(BROADCAST)
            }
            IpAddr::V4(to) if to.is_multicast() => {
                let [_, b, c, d] = to.octets();
                Hop::Many([1, 0, 0x5E, b & 0x7F, c, d])
            }
            IpAddr::V4(to) => {
                let local = to & self.config.mask == self.config.address & self.config.mask;
                Hop::One(if local { to } else { self.config.gateway }.into())
            }
            IpAddr::V6(to) if to.is_multicast() => {
                let [.., a, b, c, d] = to.octets();
                Hop::Many([0x33, 0x33, a, b, c, d])
            }
            IpAddr::V6(to) => Hop::One(self.discovery.hop(to)?.into()),
        })
    }

    pub fn send_udp(&mut self, from_port: u16, to: SocketAddr, way: Way, data: &[u8]) {
        let length = 8 + data.len();
        let mut header = [0; 8];
        header[..2].copy_from_slice(&from_port.to_be_bytes());
        header[2..4].copy_from_slice(&to.port().to_be_bytes());
        header[4..6].copy_from_slice(&(length as u16).to_be_bytes());
        let from = self.source_for(to.ip());
        let pseudo = pseudo_header(from, to.ip(), UDP, length);
        // Un cero significaría que no hay suma.
        let sum = match checksum(&[&pseudo, &header, data]) {
            0 => 0xFFFF,
            sum => sum,
        };
        header[6..].copy_from_slice(&sum.to_be_bytes());
        self.send(from, to.ip(), UDP, way, &[&header, data]);
    }

    fn send_arp(&mut self, operation: u16, to: Mac, target: Mac, address: Ipv4Addr) {
        let mut message = Vec::with_capacity(28);
        message.extend([0, 1, 8, 0, 6, 4]); // Ethernet e IPv4, con sus tamaños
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

    /// Recuerda dónde está un vecino y le envía lo que esperaba a saberlo.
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

    /// Se le conoce, o se está preguntando por él.
    pub fn is_neighbor(&self, address: IpAddr) -> bool {
        let known = self.neighbors.iter().any(|one| one.0 == address);
        known || self.waiting.iter().any(|one| one.0 == address)
    }

    /// Con otra configuración, los vecinos conocidos ya no valen.
    pub fn configure(&mut self, config: Config) {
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

    /// Los encaminadores se dan cuenta solos de que ya no se quiere.
    pub fn leave(&mut self, group: IpAddr) {
        self.groups.retain_mut(|one| {
            one.1 -= (one.0 == group) as usize;
            one.1 > 0
        });
    }

    /// Repite de qué grupos se quiere recibir, los de una versión.
    pub fn report_groups(&mut self, is_long: bool) {
        for (group, _) in self.groups.clone() {
            if group.is_ipv6() == is_long {
                self.report(group);
            }
        }
    }

    /// Dice a la red que se quiere recibir lo de un grupo.
    fn report(&mut self, group: IpAddr) {
        const REPORT: u8 = 0x16;
        /// Que lo miren todos los equipos por los que pase.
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
