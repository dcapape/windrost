//! Lo que un equipo averigua por su cuenta en IPv6: qué direcciones se pone, por dónde se sale y
//! dónde está cada vecino (RFC 4861, 4862 y 8106).
//!
//! La primera dirección sale de la tarjeta y solo vale en esta red. Las demás las permite el
//! encaminador, si lo hay, al anunciar su red, o las da un servidor (`long_dhcp`).

use super::packet::{
    HOP_BY_HOP, ICMP6, LARGEST, Link, Mac, Packet, Way, checksum, long_address_at, pseudo_header,
    u16_at, u32_at,
};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::vec::Vec;
use comun::nt::{LongAddress, LongInformation, Status};
use core::net::{IpAddr, Ipv6Addr};

/// Mensajes de ICMP que se entienden aquí.
pub const GROUP_QUERY: u8 = 130;
const ROUTER_SOLICITATION: u8 = 133;
const ROUTER_ADVERTISEMENT: u8 = 134;
const NEIGHBOR_SOLICITATION: u8 = 135;
const NEIGHBOR_ADVERTISEMENT: u8 = 136;
const GROUP_REPORT: u8 = 143;

/// Las opciones que llevan.
const SOURCE_MAC: u8 = 1;
const TARGET_MAC: u8 = 2;
const PREFIX: u8 = 3;
const SIZE: u8 = 5;
const NAME_SERVER: u8 = 25;

const ALL: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 1);
const ROUTERS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 2);
const REPORTS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 0x16);

/// Con otro número habría pasado por algún encaminador.
const NOT_FORWARDED: u8 = 255;
/// Lo que tienen los demás para decir que una dirección ya es suya.
const CHECK: u64 = TICKS_PER_SECOND;
/// Cada cuánto se pregunta por un encaminador, y cuántas veces.
const RETRY: u64 = 4 * TICKS_PER_SECOND;
const ATTEMPTS: u32 = 3;
/// Lo que se espera al primero antes de dar por hecho que no hay.
const PATIENCE: u64 = 3 * TICKS_PER_SECOND;
/// Ninguna red admite menos.
const SMALLEST: usize = 1280;
/// Más de esto solo lo manda alguien que quiere molestar.
const MOST: usize = 8;

/// Una dirección de este equipo.
struct Own {
    address: Ipv6Addr,
    /// Cuántos bits son de la red.
    length: u8,
    /// Hasta entonces se está mirando si ya es de otro.
    ready: u64,
    preferred: u64,
    valid: u64,
}

impl Own {
    fn is_ready(&self) -> bool {
        ticks() >= self.ready
    }
}

/// Una red cuyos equipos están aquí mismo.
struct Network {
    address: Ipv6Addr,
    length: u8,
    valid: u64,
}

pub struct Discovery {
    /// La primera, si no es de otro, es la que solo vale en esta red.
    own: Vec<Own>,
    networks: Vec<Network>,
    /// Cada uno, y hasta cuándo.
    gateway: Option<(Ipv6Addr, u64)>,
    dns: Option<(Ipv6Addr, u64)>,
    /// Lo que cabe en un paquete por esta red.
    largest: usize,
    /// Y hasta algunos equipos, si por el camino cabe menos.
    paths: Vec<(Ipv6Addr, usize)>,
    asked: u32,
    next: u64,
    patience: u64,
    has_started: bool,
    /// Lo que dice el encaminador que hay que pedir por DHCPv6: todo, o solo los nombres.
    dhcp: (bool, bool),
}

/// El tic en el que habrán pasado esos segundos. El mayor número es para siempre.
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

/// Solo vale en esta red, sea de un equipo o de varios.
pub fn is_near(address: Ipv6Addr) -> bool {
    let scope = address.octets()[1] & 0xF;
    address.is_unicast_link_local() || address.is_multicast() && scope <= 2
}

/// El grupo en el que se pregunta por una dirección.
fn group_of(address: Ipv6Addr) -> Ipv6Addr {
    let [.., a, b] = address.segments();
    Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 1, 0xFF00 | a & 0xFF, b)
}

/// Los 64 bits de la derecha, que salen de la dirección física.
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
            largest: LARGEST,
            paths: Vec::new(),
            asked: 0,
            next: 0,
            patience: 0,
            has_started: false,
            dhcp: (false, false),
        }
    }

    /// ¿Hay que pedir algo por DHCPv6? Todo, o solo los nombres.
    pub fn wants_dhcp(&self) -> (bool, bool) {
        self.dhcp
    }

    /// A quién preguntar los nombres, y hasta cuándo.
    pub fn set_names(&mut self, server: Ipv6Addr, until: u64) {
        self.dns = Some((server, until));
    }

    pub fn has(&self, address: Ipv6Addr) -> bool {
        let mut own = self.own.iter();
        own.any(|own| own.address == address && own.is_ready())
    }

    /// ¿Es uno de los grupos en los que hay que estar?
    pub fn hears(&self, to: Ipv6Addr) -> bool {
        to == ALL || self.own.iter().any(|own| group_of(own.address) == to)
    }

    /// Con qué dirección se habla con otra, si hay alguna que sirva.
    pub fn source(&self, to: Ipv6Addr) -> Option<Ipv6Addr> {
        let near = is_near(to);
        let now = ticks();
        let fitting = self
            .own
            .iter()
            .filter(|own| own.is_ready() && own.address.is_unicast_link_local() == near);
        // La de su misma red si puede ser, y mejor una a la que le quede tiempo.
        let best = fitting.max_by_key(|own| {
            let together = same_network(own.address, to, own.length);
            (own.preferred > now, together)
        });
        best.map(|own| own.address)
    }

    /// A quién se le da lo que va a ese equipo.
    pub fn hop(&self, to: Ipv6Addr) -> Option<Ipv6Addr> {
        let is_here = |network: &Network| same_network(network.address, to, network.length);
        match is_near(to) || self.networks.iter().any(is_here) {
            true => Some(to),
            false => self.gateway.map(|gateway| gateway.0),
        }
    }

    pub fn reaches(&self, to: Ipv6Addr) -> Result<bool, Status> {
        if to.is_unspecified() || self.has(to) {
            return Ok(true);
        }
        let is_known = to.is_multicast() || self.hop(to).is_some();
        match self.source(to) {
            Some(_) if is_known => Ok(true),
            _ if ticks() < self.patience || !self.has_started => Ok(false),
            _ => Err(Status::NETWORK_UNREACHABLE),
        }
    }

    pub fn largest(&self, to: Ipv6Addr) -> usize {
        let path = self.paths.iter().find(|path| path.0 == to);
        path.map_or(self.largest, |path| path.1.min(self.largest))
    }

    /// Por el camino a ese equipo solo caben paquetes de ese tamaño.
    pub fn narrow(&mut self, to: Ipv6Addr, size: usize) {
        self.paths.retain(|path| path.0 != to);
        if self.paths.len() == MOST {
            self.paths.remove(0);
        }
        self.paths.push((to, size.max(SMALLEST)));
    }

    pub fn information(&self) -> LongInformation {
        let mut found = LongInformation {
            gateway: self.gateway.map_or([0; 16], |one| one.0.octets()),
            dns: self.dns.map_or([0; 16], |one| one.0.octets()),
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

    /// Quita lo que ya no vale.
    fn forget(&mut self) {
        let now = ticks();
        self.own.retain(|own| own.valid > now);
        self.networks.retain(|network| network.valid > now);
        self.gateway = self.gateway.filter(|one| one.1 > now);
        self.dns = self.dns.filter(|one| one.1 > now);
    }
}

/// Lo que toca hacer en cada tic.
pub fn tick(link: &mut Link) {
    let now = ticks();
    if !link.discovery.has_started {
        link.discovery.has_started = true;
        link.discovery.patience = now + CHECK + PATIENCE;
        let address = 0xFE80 << 112 | identifier(link.mac());
        add(link, address.into(), 64, u64::MAX, u64::MAX);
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

/// Envía un mensaje que no saldrá de esta red.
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

/// Un mensaje con su suma.
pub fn message(from: IpAddr, to: IpAddr, kind: u8, code: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut message = [&[kind, code, 0, 0], parts.concat().as_slice()].concat();
    let pseudo = pseudo_header(from, to, ICMP6, message.len());
    let sum = checksum(&[&pseudo, &message]);
    message[2..4].copy_from_slice(&sum.to_be_bytes());
    message
}

/// Se pone una dirección, y pregunta si ya es de alguien.
fn add(link: &mut Link, address: Ipv6Addr, length: u8, preferred: u64, valid: u64) {
    link.discovery.own.push(Own {
        address,
        length,
        ready: ticks() + CHECK,
        preferred,
        valid,
    });
    let group = group_of(address);
    report(link, group);
    let body: [&[u8]; 2] = [&[0; 4], &address.octets()];
    let nobody = Ipv6Addr::UNSPECIFIED;
    send(link, nobody, group, NEIGHBOR_SOLICITATION, 0, &body);
}

/// Se pone la dirección que le ha dado un servidor, o alarga sus plazos, que van en segundos.
pub fn set_address(link: &mut Link, address: Ipv6Addr, preferred: u32, valid: u32) {
    let (preferred, valid) = (after(preferred), after(valid));
    let mut own = link.discovery.own.iter_mut();
    match own.find(|own| own.address == address) {
        Some(own) => (own.preferred, own.valid) = (preferred, valid),
        // Solo se sabe que esa es suya, no qué más hay en la red.
        None => add(link, address, 128, preferred, valid),
    }
}

/// Pregunta dónde está un vecino.
pub fn solicit(link: &mut Link, address: Ipv6Addr) {
    let Some(from) = link.discovery.source(address) else {
        return;
    };
    let mac = option(SOURCE_MAC, link.mac());
    let body: [&[u8]; 3] = [&[0; 4], &address.octets(), &mac];
    let group = group_of(address);
    send(link, from, group, NEIGHBOR_SOLICITATION, 0, &body);
}

/// Dice a la red que se quiere recibir lo de un grupo (RFC 3810).
pub fn report(link: &mut Link, group: Ipv6Addr) {
    /// De cualquiera que lo mande.
    const FROM_ANYONE: u8 = 4;
    /// Que lo miren todos los equipos por los que pase.
    const ALERT: [u8; 8] = [ICMP6, 0, 5, 2, 0, 0, 1, 0];
    let from = link.discovery.source(REPORTS);
    let (from, to) = (from.unwrap_or(Ipv6Addr::UNSPECIFIED).into(), REPORTS.into());
    let body: [&[u8]; 2] = [&[0, 0, 0, 1, FROM_ANYONE, 0, 0, 0], &group.octets()];
    let message = message(from, to, GROUP_REPORT, 0, &body);
    link.send(from, to, HOP_BY_HOP, Way::with_hops(1), &[&ALERT, &message]);
}

/// Cada opción de un mensaje: su clase y lo que lleva, contando los dos primeros bytes.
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

/// Atiende un mensaje cuya suma ya se ha comprobado.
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

/// Renuncia a una dirección que se estaba mirando, porque ya la tiene otro.
fn give_up(link: &mut Link, address: Ipv6Addr) -> bool {
    let own = &mut link.discovery.own;
    let is_taken = |own: &Own| own.address == address && !own.is_ready();
    let any = own.iter().any(is_taken);
    own.retain(|own| !is_taken(own));
    any
}

/// Alguien pregunta por una dirección, que puede ser de aquí.
fn receive_question(link: &mut Link, from: Ipv6Addr, data: &[u8]) {
    const ASKED: u8 = 0x40;
    const REPLACES: u8 = 0x20;
    let target = long_address_at(data, 8);
    if from.is_unspecified() && give_up(link, target) || !link.discovery.has(target) {
        return;
    }
    // Quien pregunta sin dirección quiere ponerse esa misma: que lo oigan todos.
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

/// Lo que anuncia un encaminador: él mismo, las redes que hay y a quién preguntar los nombres.
fn receive_router(link: &mut Link, from: Ipv6Addr, data: &[u8]) {
    const MANAGED: u8 = 0x80;
    const OTHER: u8 = 0x40;
    let lifetime = u16_at(data, 6) as u32;
    let known = &mut link.discovery;
    known.dhcp = (data[5] & MANAGED != 0, data[5] & OTHER != 0);
    match known.gateway {
        // Mientras valga el primero, no se cambia por otro.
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
    /// Nadie puede quitar una dirección antes, por si el anuncio es falso.
    const LEAST: u32 = 2 * 60 * 60;
    let (length, flags) = (option[2], option[3]);
    let (valid, preferred) = (u32_at(option, 4), u32_at(option, 8));
    let prefix = long_address_at(option, 16);
    if length > 128 || prefix.is_multicast() || is_near(prefix) || preferred > valid {
        return;
    }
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
    // Las que ha dado un servidor no salen de aquí.
    let is_same =
        |own: &&mut Own| own.length == length && same_network(own.address, prefix, length);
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
        let address = network | identifier(link.mac());
        add(link, address.into(), length, after(preferred), after(valid));
    }
}
