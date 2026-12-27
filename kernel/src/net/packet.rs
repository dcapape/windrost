//! Lo común a todos los protocolos: enteros en orden de red, sumas de
//! comprobación y el envío de paquetes IPv4 sobre Ethernet, con ARP.

use super::e1000::E1000;
use alloc::vec::Vec;
use core::net::Ipv4Addr;

pub type Mac = [u8; 6];

const BROADCAST: Mac = [0xFF; 6];
pub const ETHERTYPE_IP: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;

pub const ICMP: u8 = 1;
pub const TCP: u8 = 6;
pub const UDP: u8 = 17;

const IP_HEADER: usize = 20;
const TIME_TO_LIVE: u8 = 64;
const DO_NOT_FRAGMENT: u16 = 0x4000;

/// Vecinos cuya dirección se recuerda.
const NEIGHBORS: usize = 16;
/// Paquetes que esperan a conocer la dirección de su vecino.
const WAITING: usize = 16;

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

/// Cabecera ficticia que entra en la suma de TCP y UDP.
pub fn pseudo_header(from: Ipv4Addr, to: Ipv4Addr, protocol: u8, length: usize) -> [u8; 12] {
    let mut header = [0; 12];
    header[..4].copy_from_slice(&from.octets());
    header[4..8].copy_from_slice(&to.octets());
    header[9] = protocol;
    header[10..].copy_from_slice(&(length as u16).to_be_bytes());
    header
}

/// Paquete IPv4 recibido, ya comprobado.
pub struct Packet<'a> {
    pub from: Ipv4Addr,
    pub to: Ipv4Addr,
    pub protocol: u8,
    /// Por cuántos equipos más podía pasar.
    pub hops: u8,
    pub data: &'a [u8],
}

impl<'a> Packet<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        if data.len() < IP_HEADER || data[0] >> 4 != 4 {
            return None;
        }
        let header = (data[0] & 0xF) as usize * 4;
        // Ethernet rellena las tramas cortas: manda el tamaño de la cabecera.
        let total = u16_at(data, 2) as usize;
        if header < IP_HEADER || total < header || total > data.len() {
            return None;
        }
        // Los fragmentos no se admiten: TCP los evita y DNS no los necesita.
        let fragment = u16_at(data, 6) & 0x3FFF != 0;
        if fragment || checksum(&[&data[..header]]) != 0 {
            return None;
        }
        Some(Self {
            from: address_at(data, 12),
            to: address_at(data, 16),
            protocol: data[9],
            hops: data[8],
            data: &data[header..total],
        })
    }

    /// Comprueba la suma de un segmento TCP o UDP.
    pub fn is_intact(&self) -> bool {
        let pseudo = pseudo_header(self.from, self.to, self.protocol, self.data.len());
        checksum(&[&pseudo, self.data]) == 0
    }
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

/// La tarjeta y lo que hace falta para enviar paquetes por ella.
pub struct Link {
    pub nic: E1000,
    pub config: Config,
    neighbors: Vec<(Ipv4Addr, Mac)>,
    waiting: Vec<(Ipv4Addr, Vec<u8>)>,
    identifier: u16,
}

impl Link {
    pub fn new(nic: E1000) -> Self {
        Self {
            nic,
            config: Config::NONE,
            neighbors: Vec::new(),
            waiting: Vec::new(),
            identifier: 0,
        }
    }

    fn transmit(&mut self, to: Mac, kind: u16, payload: &[u8]) {
        let frame = [&to[..], &self.nic.mac, &kind.to_be_bytes(), payload].concat();
        self.nic.send(&frame);
    }

    /// Envía un paquete. `parts` son los trozos consecutivos de su contenido.
    pub fn send(&mut self, to: Ipv4Addr, protocol: u8, parts: &[&[u8]]) {
        self.send_near(to, protocol, TIME_TO_LIVE, parts);
    }

    /// Igual, diciendo por cuántos equipos puede pasar.
    pub fn send_near(&mut self, to: Ipv4Addr, protocol: u8, hops: u8, parts: &[&[u8]]) {
        let length = IP_HEADER + parts.iter().map(|part| part.len()).sum::<usize>();
        self.identifier = self.identifier.wrapping_add(1);
        let mut packet = Vec::with_capacity(length);
        packet.extend([0x45, 0]);
        packet.extend((length as u16).to_be_bytes());
        packet.extend(self.identifier.to_be_bytes());
        packet.extend(DO_NOT_FRAGMENT.to_be_bytes());
        packet.extend([hops, protocol, 0, 0]);
        packet.extend(self.config.address.octets());
        packet.extend(to.octets());
        let sum = checksum(&[&packet]);
        packet[10..12].copy_from_slice(&sum.to_be_bytes());
        for part in parts {
            packet.extend_from_slice(part);
        }

        if to.is_broadcast() || to == self.config.broadcast() {
            return self.transmit(BROADCAST, ETHERTYPE_IP, &packet);
        }
        // Fuera de la red local, todo pasa por la puerta de enlace.
        let local = to & self.config.mask == self.config.address & self.config.mask;
        let hop = if local { to } else { self.config.gateway };
        match self.neighbors.iter().find(|(address, _)| *address == hop) {
            Some(&(_, mac)) => self.transmit(mac, ETHERTYPE_IP, &packet),
            None => {
                if self.waiting.len() == WAITING {
                    self.waiting.remove(0);
                }
                self.waiting.push((hop, packet));
                self.send_arp(1, BROADCAST, [0; 6], hop);
            }
        }
    }

    pub fn send_udp(&mut self, from_port: u16, to: core::net::SocketAddrV4, data: &[u8]) {
        let length = 8 + data.len();
        let mut header = [0; 8];
        header[..2].copy_from_slice(&from_port.to_be_bytes());
        header[2..4].copy_from_slice(&to.port().to_be_bytes());
        header[4..6].copy_from_slice(&(length as u16).to_be_bytes());
        let pseudo = pseudo_header(self.config.address, *to.ip(), UDP, length);
        // Un cero significaría que no hay suma.
        let sum = match checksum(&[&pseudo, &header, data]) {
            0 => 0xFFFF,
            sum => sum,
        };
        header[6..].copy_from_slice(&sum.to_be_bytes());
        self.send(*to.ip(), UDP, &[&header, data]);
    }

    fn send_arp(&mut self, operation: u16, to: Mac, target: Mac, address: Ipv4Addr) {
        let mut message = Vec::with_capacity(28);
        message.extend([0, 1, 8, 0, 6, 4]); // Ethernet e IPv4, con sus tamaños
        message.extend(operation.to_be_bytes());
        message.extend(self.nic.mac);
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
        self.neighbors.retain(|(address, _)| *address != from);
        if self.neighbors.len() == NEIGHBORS {
            self.neighbors.remove(0);
        }
        self.neighbors.push((from, mac));
        if u16_at(data, 6) == 1 {
            self.send_arp(2, mac, mac, from);
        }
        let ready: Vec<_> = self
            .waiting
            .extract_if(.., |(hop, _)| *hop == from)
            .collect();
        for (_, packet) in ready {
            self.transmit(mac, ETHERTYPE_IP, &packet);
        }
    }

    /// Con otra configuración, los vecinos conocidos ya no valen.
    pub fn configure(&mut self, config: Config) {
        if config.address != self.config.address {
            self.neighbors.clear();
            self.waiting.clear();
        }
        self.config = config;
    }
}
