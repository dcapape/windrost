//! Red: una tarjeta, UDP y TCP sobre IPv4 y sobre IPv6, también dentro del propio equipo. La
//! dirección de IPv4 se pide por DHCP, y las de IPv6 salen de lo que anuncie el encaminador, que
//! puede mandar pedirlas a un servidor; de los nombres se encarga `ws2_32`.
//!
//! Un hilo mira la tarjeta en cada tic. Quien espera algo se bloquea hasta que
//! cambie el estado de algún socket.

mod afd;
mod dhcp;
mod discovery;
mod e1000;
mod fragments;
mod long_dhcp;
mod operation;
mod options;
mod packet;
mod raw;
mod tcp;
pub mod tests;

use crate::memory::OutOfMemory;
use crate::port;
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor, ticks};
use crate::sync::Mutex;
use crate::time;
pub use afd::Afd;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use comun::nt::{
    ConnectionInformation, Endpoint, NetworkInformation, SocketInformation, Status, network,
};
use comun::random;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use core::sync::atomic::{AtomicU64, Ordering};
use dhcp::Dhcp;
use e1000::E1000;
use fragments::{Added, Fragments};
use long_dhcp::LongDhcp;
use options::Options;
use packet::{
    ETHERTYPE_ARP, ETHERTYPE_IP, ETHERTYPE_LONG, ICMP, ICMP6, IGMP, LONG_HEADER, Link, Mac, Nic,
    Packet, TCP, UDP, Way,
};
use tcp::{Segment, Tcp};

type Result<T = ()> = core::result::Result<T, Status>;

/// Por encima de los programas: si la tarjeta se llena, se pierden paquetes.
const PRIORITY: u8 = 16;
/// Puertos que se reparten a quien no pide uno.
const FIRST_PORT: u16 = 49152;
/// Mensajes UDP sin leer que se guardan por socket.
const QUEUE: usize = 64;
/// Y lo que pueden ocupar entre todos.
const QUEUE_BYTES: usize = 1 << 20;
/// Los que caben en un paquete de IP, con la cabecera de UDP o la del eco.
const LARGEST_DATAGRAM: usize = 65507;
const LARGEST_LONG_DATAGRAM: usize = 65527;
/// El tipo de la petición de eco, y el de IPv6.
const ECHO: u8 = 8;
const LONG_ECHO: u8 = 128;

/// Cambia con cada novedad. Su dirección es también la clave de espera.
static ACTIVITY: AtomicU64 = AtomicU64::new(0);
static STACK: Mutex<Option<Stack>> = Mutex::new(None);

enum Kind {
    /// TCP sin conectar todavía.
    Idle,
    /// Se conectará en cuanto haya dirección.
    Waiting(SocketAddr),
    Tcp(Box<Tcp>),
    /// Espera conexiones, y cuántas puede tener sin aceptar.
    Listening(usize),
    Udp {
        peer: Option<SocketAddr>,
        queue: VecDeque<Message>,
        class: Class,
    },
}

/// Lo que lleva un socket que no es de TCP.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Datagrams,
    /// Ecos: el puerto es su identificador.
    Echoes,
    /// Los paquetes de un protocolo, o los de todos si es cero.
    Raw(u8),
}

/// Lo que espera a que lo lean: unos datos, o que algo no ha llegado.
struct Message {
    from: SocketAddr,
    to: IpAddr,
    /// Por cuántos equipos más podía pasar.
    hops: u8,
    data: Result<Vec<u8>>,
}

/// Con quién puede hablar un socket.
#[derive(Clone, Copy, PartialEq)]
enum Family {
    Short,
    Long,
    /// De IPv6, pero también con los de IPv4, que ve como `::ffff:10.0.2.2`.
    Both,
}

struct Entry {
    kind: Kind,
    family: Family,
    /// Cero si aún no tiene.
    port: u16,
    /// La dirección por la que atiende, o ninguna en concreto.
    address: IpAddr,
    /// De los que quiere recibir.
    groups: Vec<IpAddr>,
    options: Options,
    /// Comparte el puerto con el que la aceptó.
    is_accepted: bool,
    /// El proceso que lo ha abierto.
    owner: u64,
    created: i64,
}

/// Como se guardan aquí: las de IPv4 escritas como de IPv6 se quedan en lo que son, y de la
/// tarjeta no hace falta acordarse, porque solo hay una.
fn clean(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

impl Entry {
    /// ¿Puede hablar con esa dirección?
    fn admits(&self, address: IpAddr) -> bool {
        match self.family {
            Family::Short => address.is_ipv4(),
            Family::Long => address.is_ipv6(),
            Family::Both => true,
        }
    }

    /// ¿Atiende a lo que llega a esa dirección?
    fn attends(&self, to: IpAddr) -> bool {
        self.admits(to) && (self.address.is_unspecified() || self.address == to)
    }

    /// Ninguna dirección en concreto, de las suyas.
    fn nowhere(&self) -> SocketAddr {
        let ip = match self.family {
            Family::Short => Ipv4Addr::UNSPECIFIED.into(),
            _ => Ipv6Addr::UNSPECIFIED.into(),
        };
        SocketAddr::new(ip, 0)
    }

    /// Una dirección como la ve quien usa el socket.
    fn show(&self, address: SocketAddr) -> Endpoint {
        let long = match address.ip() {
            IpAddr::V4(_) if self.family == Family::Short => return address.into(),
            IpAddr::V4(ip) => ip.to_ipv6_mapped(),
            IpAddr::V6(ip) => ip,
        };
        SocketAddr::from(SocketAddrV6::new(long, address.port(), 0, scope(long))).into()
    }

    fn tcp(&mut self) -> Option<&mut Box<Tcp>> {
        match &mut self.kind {
            Kind::Tcp(tcp) => Some(tcp),
            _ => None,
        }
    }

    /// Deja algo para que lo lean, si cabe.
    fn push(&mut self, message: Message) {
        if let Kind::Udp { queue, .. } = &mut self.kind {
            let size = |one: &Message| one.data.as_ref().map_or(0, Vec::len);
            let used: usize = queue.iter().map(size).sum();
            if queue.len() < QUEUE && used + size(&message) <= QUEUE_BYTES {
                queue.push_back(message);
            }
        }
    }

    /// Cómo sale lo que se envíe a esa dirección.
    fn way(&self, to: IpAddr) -> Way {
        self.options.way(to)
    }

    /// Empieza la conexión que estuviera esperando a tener dirección.
    fn start(&mut self, link: &mut Link) {
        if let Kind::Waiting(to) = self.kind
            && link.reaches(to.ip()) == Ok(true)
        {
            let (sequence, hops) = (random::next() as u32, self.options.hops);
            self.kind = Kind::Tcp(Box::new(Tcp::connect(link, self.port, to, sequence, hops)));
        }
    }
}

/// En qué tarjeta vale una dirección, si no vale en todas.
fn scope(address: Ipv6Addr) -> u32 {
    if discovery::is_near(address) {
        network::CARD
    } else {
        0
    }
}

/// Una conexión que aún no ha aceptado nadie.
struct Incoming {
    /// El socket que la espera.
    listener: u64,
    tcp: Box<Tcp>,
}

struct Stack {
    link: Link,
    dhcp: Dhcp,
    long_dhcp: LongDhcp,
    fragments: Fragments,
    sockets: BTreeMap<u64, Entry>,
    incoming: Vec<Incoming>,
    /// Lo que los programas han dejado pendiente, por orden.
    operations: Vec<operation::Operation>,
    next_id: u64,
    /// Esperas pendientes pedidas a `\Device\Afd`.
    polls: Vec<afd::Poll>,
    buffer: Vec<u8>,
}

/// Lo que guarda la tabla de identificadores de un proceso. Al soltarlo se cierra.
pub struct Socket {
    id: u64,
    pub link: port::Link,
}

/// Busca la tarjeta y arranca la red. Devuelve su dirección física, si hay.
pub fn init() -> core::result::Result<Option<Mac>, OutOfMemory> {
    let nic = E1000::find()?;
    let nic = nic.map(|nic| Box::new(nic) as Box<dyn Nic>);
    let mac = nic.as_ref().map(|nic| nic.mac());
    *STACK.lock() = Some(Stack::new(nic));
    scheduler::spawn("red", PRIORITY, || {
        loop {
            if let Some(stack) = &mut *STACK.lock() {
                stack.poll();
            }
            let next = ticks() + 1;
            scheduler::block(WaitFor::Key(0), Some(next), || ticks() < next);
        }
    })?;
    Ok(mac)
}

fn activity_key() -> usize {
    ACTIVITY.as_ptr() as usize
}

fn notify() {
    ACTIVITY.fetch_add(1, Ordering::Relaxed);
    scheduler::wake(activity_key());
}

impl Stack {
    fn new(nic: Option<Box<dyn Nic>>) -> Self {
        Self {
            link: Link::new(nic),
            dhcp: Dhcp::new(random::next() as u32),
            long_dhcp: LongDhcp::new(),
            fragments: Fragments::new(),
            sockets: BTreeMap::new(),
            incoming: Vec::new(),
            operations: Vec::new(),
            next_id: 1,
            polls: Vec::new(),
            buffer: Vec::new(),
        }
    }

    /// Atiende lo recibido y los plazos vencidos.
    fn poll(&mut self) {
        let mut news = false;
        let mut frame = core::mem::take(&mut self.buffer);
        while let Some(nic) = &mut self.link.nic
            && nic.receive(&mut frame)
        {
            news = true;
            if frame.len() < 14 {
                continue;
            }
            let data = &frame[14..];
            match packet::u16_at(&frame, 12) {
                ETHERTYPE_ARP => self.link.receive_arp(data),
                ETHERTYPE_IP | ETHERTYPE_LONG => {
                    let whole;
                    let data = match self.fragments.add(data) {
                        Added::Other => data,
                        Added::Waiting => continue,
                        Added::Whole(packet) => {
                            whole = packet;
                            &whole
                        }
                    };
                    // Lo que dice ser de aquí dentro no puede venir de fuera.
                    let packet = Packet::parse(data);
                    let is_foreign =
                        |packet: &Packet| !packet.from.is_loopback() && !packet.to.is_loopback();
                    if let Some(packet) = packet.filter(is_foreign) {
                        self.receive(&packet);
                    }
                }
                _ => {}
            }
        }
        self.buffer = frame;
        if self.link.nic.is_some() {
            self.dhcp.tick(&mut self.link);
            discovery::tick(&mut self.link);
            self.long_dhcp.tick(&mut self.link);
        }
        for entry in self.sockets.values_mut() {
            entry.start(&mut self.link);
            if let Kind::Tcp(tcp) = &mut entry.kind {
                let before = tcp.is_open();
                tcp.tick(&mut self.link);
                news |= tcp.is_open() != before;
            }
        }
        for incoming in &mut self.incoming {
            incoming.tcp.tick(&mut self.link);
        }
        self.incoming
            .retain(|incoming| incoming.tcp.is_open().is_ok());
        // Las que siguen en manos de un programa las quita él al cerrarlas.
        self.sockets
            .retain(|&id, entry| !matches!(&entry.kind, Kind::Tcp(tcp) if id & ORPHAN != 0 && tcp.is_over()));
        self.settle(news);
    }

    /// Entrega lo que haya para este mismo equipo y, si ha cambiado algo, avisa a quien
    /// espera.
    fn settle(&mut self, news: bool) {
        let mut any = news;
        let mut fresh = news;
        loop {
            fresh |= self.show_sent();
            while let Some(data) = self.link.local.pop_front() {
                fresh = true;
                if let Some(packet) = Packet::parse(&data) {
                    self.receive(&packet);
                }
            }
            if !fresh {
                break;
            }
            any = true;
            fresh = false;
            // Lo que terminan puede enviar algo más.
            self.finish_operations();
        }
        self.finish_polls(any);
        if any {
            notify();
        }
    }

    fn receive(&mut self, packet: &Packet) {
        self.deliver_raw(packet);
        match packet.protocol {
            UDP => self.receive_udp(packet),
            ICMP6 if packet.to.is_ipv6() => self.receive_long_icmp(packet),
            // Un encaminador quiere saber de qué grupos se quiere recibir.
            IGMP if packet.data.first() == Some(&0x11) => self.link.report_groups(false),
            _ if !self.link.is_here(packet.to) => {}
            TCP => self.receive_tcp(packet),
            ICMP => self.receive_icmp(packet),
            _ => {}
        }
    }

    fn receive_icmp(&mut self, packet: &Packet) {
        const ANSWER: u8 = 0;
        const UNREACHABLE: u8 = 3;
        const TOO_BIG: u8 = 4;
        const TOO_FAR: u8 = 11;
        let data = packet.data;
        if data.len() < 8 || packet::checksum(&[data]) != 0 {
            return;
        }
        let kind = data[0];
        if kind == ANSWER {
            self.deliver_echo(packet, data);
        }
        if matches!(kind, UNREACHABLE | TOO_FAR) {
            // Detrás viene el principio del paquete que no ha llegado.
            let lost = &data[8..];
            let header = lost.first().map_or(0, |byte| (byte & 0xF) as usize * 4);
            if header >= 20 && lost.len() >= header + 8 {
                let (start, protocol) = (&lost[header..header + 8], lost[9]);
                let from = packet::address_at(lost, 12);
                let to = packet::address_at(lost, 16).into();
                if protocol == ICMP && start[0] == ECHO {
                    self.deliver_echo(packet, start);
                } else if kind == UNREACHABLE && data[1] == TOO_BIG {
                    if self.link.is_here(from.into()) {
                        self.link.narrow(to, packet::u16_at(data, 6) as usize);
                        self.shrink(to);
                    }
                } else if protocol == UDP {
                    self.fail_datagram(start, to, kind == TOO_FAR);
                }
            }
        }
        if kind == ECHO {
            let mut answer = packet.data.to_vec();
            answer[..4].fill(0);
            let sum = packet::checksum(&[&answer]);
            answer[2..4].copy_from_slice(&sum.to_be_bytes());
            let way = Way::NORMAL;
            self.link
                .send(packet.to, packet.from, ICMP, way, &[&answer]);
        }
    }

    fn receive_long_icmp(&mut self, packet: &Packet) {
        const UNREACHABLE: u8 = 1;
        const TOO_BIG: u8 = 2;
        const TOO_FAR: u8 = 3;
        const ANSWER: u8 = 129;
        let data = packet.data;
        if data.len() < 8 || !packet.is_intact() || !self.link.accepts(packet.to) {
            return;
        }
        // Lo que se ha enviado y no ha llegado, detrás de su cabecera.
        let lost = data.get(8 + LONG_HEADER..).unwrap_or_default();
        let lost_kind = data.get(8 + 6);
        match data[0] {
            ANSWER => self.deliver_echo(packet, data),
            UNREACHABLE | TOO_FAR
                if lost_kind == Some(&ICMP6) && lost.len() >= 8 && lost[0] == LONG_ECHO =>
            {
                self.deliver_echo(packet, &lost[..8]);
            }
            UNREACHABLE | TOO_FAR if lost_kind == Some(&UDP) && lost.len() >= 8 => {
                let to = packet::long_address_at(data, 8 + 24);
                self.fail_datagram(&lost[..8], to.into(), data[0] == TOO_FAR);
            }
            TOO_BIG if data.len() >= 8 + LONG_HEADER => {
                let from = packet::long_address_at(data, 8 + 8);
                let to = packet::long_address_at(data, 8 + 24);
                if self.link.is_here(from.into()) {
                    let size = packet::u32_at(data, 4) as usize;
                    self.link.narrow(to.into(), size);
                    self.shrink(to.into());
                }
            }
            LONG_ECHO => {
                // A quien pregunta a un grupo se le contesta con la dirección propia.
                let from = match self.link.is_here(packet.to) {
                    true => packet.to,
                    false => self.link.source_for(packet.from),
                };
                let answer = discovery::message(from, packet.from, ANSWER, 0, &[&data[4..]]);
                let way = Way::NORMAL;
                self.link.send(from, packet.from, ICMP6, way, &[&answer]);
            }
            discovery::GROUP_QUERY => self.link.report_groups(true),
            _ => discovery::receive(&mut self.link, packet),
        }
    }

    /// Las conexiones con ese equipo tienen que usar paquetes más pequeños.
    fn shrink(&mut self, peer: IpAddr) {
        let open = self.sockets.values_mut().filter_map(Entry::tcp);
        let incoming = self.incoming.iter_mut().map(|incoming| &mut incoming.tcp);
        for tcp in open.chain(incoming).filter(|tcp| tcp.peer().ip() == peer) {
            tcp.shrink(&mut self.link);
        }
    }

    /// Da a su socket la respuesta a un eco. `echo` empieza por su cabecera.
    fn deliver_echo(&mut self, packet: &Packet, echo: &[u8]) {
        let from = SocketAddr::new(packet.from, packet::u16_at(echo, 6));
        let head = [packet.data[0], packet.data[1], packet.hops, 0];
        self.queue_echo(packet::u16_at(echo, 4), from, &head, &echo[8..]);
    }

    fn queue_echo(&mut self, id: u16, from: SocketAddr, head: &[u8; 4], data: &[u8]) {
        let to = self.link.source_for(from.ip());
        for entry in self.sockets.values_mut() {
            let class = Class::Echoes;
            let is_echo = matches!(entry.kind, Kind::Udp { class: one, .. } if one == class);
            if is_echo && entry.port == id && entry.admits(from.ip()) {
                entry.push(Message {
                    from,
                    to,
                    hops: head[2],
                    data: Ok([head, data].concat()),
                });
            }
        }
    }

    /// Un datagrama no ha llegado: lo sabrá quien lo envió, si quiere. `header` es la suya.
    fn fail_datagram(&mut self, header: &[u8], to: IpAddr, is_far: bool) {
        let own = packet::u16_at(header, 0);
        let peer = SocketAddr::new(to, packet::u16_at(header, 2));
        for entry in self.sockets.values_mut() {
            let Kind::Udp { peer: known, .. } = &entry.kind else {
                continue;
            };
            let class =
                matches!(&entry.kind, Kind::Udp { class, .. } if *class == Class::Datagrams);
            let is_from = class && entry.port == own && known.is_none_or(|known| known == peer);
            let (wants, status) = match is_far {
                true => (entry.options.far_fails, Status::HOPLIMIT_EXCEEDED),
                false => (entry.options.nobody_fails, Status::PORT_UNREACHABLE),
            };
            if is_from && wants && entry.admits(to) {
                entry.push(Message {
                    from: peer,
                    to,
                    hops: 0,
                    data: Err(status),
                });
            }
        }
    }

    /// Contesta que en ese puerto no atiende nadie.
    fn refuse_datagram(&mut self, packet: &Packet) {
        const NO_PORT: [u8; 8] = [3, 3, 0, 0, 0, 0, 0, 0];
        /// Lo que se devuelve de un paquete de IPv6: que quepa en cualquier red.
        const LONGEST: usize = 1232;
        let (from, to, way) = (packet.to, packet.from, Way::NORMAL);
        if !self.link.is_here(from) || to.is_unspecified() || to.is_multicast() {
            return;
        }
        if to.is_ipv6() {
            let lost = &packet.whole[..packet.whole.len().min(LONGEST)];
            let message = discovery::message(from, to, 1, 4, &[&[0; 4], lost]);
            return self.link.send(from, to, ICMP6, way, &[&message]);
        }
        let header = packet.whole.len() - packet.data.len();
        let lost = &packet.whole[..header + 8];
        let mut message = [&NO_PORT, lost].concat();
        let sum = packet::checksum(&[&message]);
        message[2..4].copy_from_slice(&sum.to_be_bytes());
        self.link.send(from, to, ICMP, way, &[&message]);
    }

    /// `data` empieza por su cabecera (`network::ECHO`).
    fn send_echo(&mut self, id: u16, to: SocketAddr, way: Way, data: &[u8]) {
        const ANSWER: u8 = 129;
        let (head, data) = data.split_at(network::ECHO_HEADER);
        let is_long = to.is_ipv6();
        if self.link.is_here(to.ip()) {
            let kind = if is_long { ANSWER } else { 0 };
            return self.queue_echo(id, to, &[kind, 0, 128, 0], data);
        }
        let way = Way {
            hops: head[0].max(1),
            ..way
        };
        let from = self.link.source_for(to.ip());
        let numbers = [id.to_be_bytes(), to.port().to_be_bytes()].concat();
        if is_long {
            let message = discovery::message(from, to.ip(), LONG_ECHO, 0, &[&numbers, data]);
            let parts: [&[u8]; 1] = [&message];
            return self.link.send(from, to.ip(), ICMP6, way, &parts);
        }
        let mut header = [ECHO, 0, 0, 0, 0, 0, 0, 0];
        header[4..].copy_from_slice(&numbers);
        let sum = packet::checksum(&[&header, data]);
        header[2..4].copy_from_slice(&sum.to_be_bytes());
        let parts: [&[u8]; 2] = [&header, data];
        self.link.send(from, to.ip(), ICMP, way, &parts);
    }

    fn receive_udp(&mut self, packet: &Packet) {
        if packet.data.len() < 8 {
            return;
        }
        let (from, to) = (
            packet::u16_at(packet.data, 0),
            packet::u16_at(packet.data, 2),
        );
        let length = packet::u16_at(packet.data, 4) as usize;
        // En IPv6 la suma es obligatoria.
        let summed = packet::u16_at(packet.data, 6) != 0 || packet.to.is_ipv6();
        if !(8..=packet.data.len()).contains(&length) || summed && !packet.is_intact() {
            return;
        }
        let data = &packet.data[8..length];
        if to == dhcp::CLIENT_PORT && packet.to.is_ipv4() {
            return self.dhcp.receive(&mut self.link, data);
        }
        if !self.link.accepts(packet.to) {
            return;
        }
        if to == long_dhcp::CLIENT_PORT && packet.to.is_ipv6() {
            return self.long_dhcp.receive(&mut self.link, data);
        }
        let from = SocketAddr::new(packet.from, from);
        let mut is_known = false;
        for entry in self.sockets.values_mut() {
            // Lo difundido no llega a quien solo atiende aquí dentro, ni lo de un grupo a quien
            // no lo ha pedido.
            let reaches = match packet.to.is_multicast() {
                true => entry.groups.contains(&packet.to),
                false if entry.attends(packet.to) => true,
                false => {
                    let inside = entry.address.is_loopback() || packet.to.is_loopback();
                    entry.admits(packet.to) && !inside
                }
            };
            if entry.port != to || !reaches {
                continue;
            }
            if let Kind::Udp { peer, class, .. } = &entry.kind
                && *class == Class::Datagrams
                && peer.is_none_or(|peer| peer == from)
            {
                is_known = true;
                entry.push(Message {
                    from,
                    to: packet.to,
                    hops: packet.hops,
                    data: Ok(data.to_vec()),
                });
            }
        }
        if !is_known {
            self.refuse_datagram(packet);
        }
    }

    fn receive_tcp(&mut self, packet: &Packet) {
        let Some(segment) = Segment::parse(packet.data).filter(|_| packet.is_intact()) else {
            return;
        };
        let peer = SocketAddr::new(packet.from, segment.from);
        let local = SocketAddr::new(packet.to, segment.to);
        let known = self.sockets.values_mut().filter_map(Entry::tcp);
        let incoming = self.incoming.iter_mut().map(|incoming| &mut incoming.tcp);
        if let Some(tcp) = known.chain(incoming).find(|tcp| tcp.is(local, peer)) {
            return tcp.receive(&mut self.link, &segment);
        }
        match self.listener(local).filter(|_| segment.is_request()) {
            Some(listener) => {
                let sequence = random::next() as u32;
                let mut tcp = Tcp::accept(&mut self.link, local, peer, &segment, sequence);
                tcp.hops = self.entry(listener).0.options.hops;
                let tcp = Box::new(tcp);
                self.incoming.push(Incoming { listener, tcp });
            }
            None => segment.refuse(&mut self.link, local.ip(), peer),
        }
    }

    /// Quién espera conexiones en esa dirección, si le caben más.
    fn listener(&self, local: SocketAddr) -> Option<u64> {
        let (&id, _) = self.sockets.iter().find(|(id, entry)| {
            let Kind::Listening(most) = entry.kind else {
                return false;
            };
            let waiting = self.incoming.iter().filter(|one| one.listener == **id);
            entry.port == local.port() && entry.attends(local.ip()) && waiting.count() < most
        })?;
        Some(id)
    }

    /// Dónde está la primera conexión que un socket puede aceptar ya.
    fn arrived(&self, listener: u64) -> Option<usize> {
        self.incoming.iter().position(|incoming| {
            incoming.listener == listener && incoming.tcp.is_open() == Ok(true)
        })
    }

    /// Pone una conexión que ha llegado en un socket.
    fn give(&mut self, at: usize, to: u64) -> Endpoint {
        let Incoming { tcp, .. } = self.incoming.remove(at);
        let (local, peer) = (tcp.local(), tcp.peer());
        let entry = self.entry(to).0;
        entry.port = local.port();
        entry.address = local.ip();
        entry.is_accepted = true;
        entry.kind = Kind::Tcp(tcp);
        entry.show(peer)
    }

    /// Un socket nuevo. Devuelve su número.
    fn add(&mut self, kind: Kind, family: Family, owner: u64) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let entry = Entry {
            kind,
            family,
            port: 0,
            address: match family {
                Family::Short => Ipv4Addr::UNSPECIFIED.into(),
                _ => Ipv6Addr::UNSPECIFIED.into(),
            },
            groups: Vec::new(),
            options: Options::NORMAL,
            is_accepted: false,
            owner,
            created: time::now(),
        };
        self.sockets.insert(id, entry);
        id
    }

    fn entry(&mut self, id: u64) -> (&mut Entry, &mut Link) {
        let entry = self.sockets.get_mut(&id);
        (entry.expect("el socket sigue abierto"), &mut self.link)
    }

    /// ¿Se queda con ese puerto otro socket de la misma clase? Los de TCP y UDP van aparte.
    fn is_port_used(&self, is_udp: bool, family: Family, address: IpAddr, port: u16) -> bool {
        let meets = |other: &Entry| {
            let together = [family, other.family].contains(&Family::Both) || family == other.family;
            let any = address.is_unspecified() || other.address.is_unspecified();
            together && (any || address == other.address)
        };
        let mut others = self.sockets.values().filter(|entry| !entry.is_accepted);
        is_udp && matches!(port, dhcp::CLIENT_PORT | long_dhcp::CLIENT_PORT)
            || others.any(|entry| {
                matches!(entry.kind, Kind::Udp { .. }) == is_udp
                    && entry.port == port
                    && meets(entry)
            })
    }

    /// Da un puerto libre al socket si no tenía.
    fn assign_port(&mut self, id: u64) -> Result<u16> {
        let entry = self.entry(id).0;
        let is_raw = matches!(
            &entry.kind,
            Kind::Udp {
                class: Class::Raw(_),
                ..
            }
        );
        if entry.port != 0 || is_raw {
            return Ok(entry.port);
        }
        let is_udp = matches!(entry.kind, Kind::Udp { .. });
        let (family, any) = (entry.family, entry.nowhere().ip());
        let count = u16::MAX - FIRST_PORT;
        let start = random::next() as u16 % count;
        let port = (0..count)
            .map(|offset| FIRST_PORT + ((start as u32 + offset as u32) % count as u32) as u16)
            .find(|&port| !self.is_port_used(is_udp, family, any, port))
            .ok_or(Status::ADDRESS_ALREADY_EXISTS)?;
        self.entry(id).0.port = port;
        Ok(port)
    }
}

/// Lo que se ha leído de un socket.
pub struct Received {
    pub count: usize,
    pub from: Endpoint,
    /// El mensaje era más largo.
    pub is_cut: bool,
    /// Lo que el socket ha pedido saber de él, como lo da `WSARecvMsg`.
    pub control: Vec<u8>,
}

/// Lo que se hace con los sockets, sin esperar: nada si todavía no se puede.
impl Stack {
    fn connect(&mut self, id: u64, to: SocketAddr) -> Result<Option<()>> {
        let is_broadcast = matches!(to.ip(), IpAddr::V4(ip) if ip.is_broadcast());
        let is_nobody = to.ip().is_unspecified();
        let is_raw = match &mut self.entry(id).0.kind {
            // Desde ahora vuelve a hablar con todos.
            Kind::Udp { peer, .. } if is_nobody => {
                *peer = None;
                return Ok(Some(()));
            }
            Kind::Udp { class, .. } => matches!(class, Class::Raw(_)),
            _ => false,
        };
        if to.port() == 0 && !is_raw || is_nobody || is_broadcast {
            return Err(Status::INVALID_PARAMETER);
        }
        if !self.entry(id).0.admits(to.ip()) {
            return Err(Status::NETWORK_UNREACHABLE);
        }
        let is_reachable = self.link.reaches(to.ip())?;
        self.assign_port(id)?;
        let (entry, link) = self.entry(id);
        match &mut entry.kind {
            Kind::Udp { .. } if !is_reachable => Ok(None),
            Kind::Udp { peer, .. } => {
                *peer = Some(to);
                Ok(Some(()))
            }
            Kind::Idle => {
                // Aunque quien llama no espere, la conexión sigue adelante.
                entry.kind = Kind::Waiting(to);
                entry.start(link);
                Ok(None)
            }
            Kind::Waiting(peer) if *peer == to => Ok(None),
            Kind::Tcp(tcp) if tcp.peer() == to => Ok(tcp.is_open()?.then_some(())),
            Kind::Waiting(_) | Kind::Tcp(_) => Err(Status::CONNECTION_ACTIVE),
            Kind::Listening(_) => Err(Status::INVALID_PARAMETER),
        }
    }

    fn send(&mut self, id: u64, data: &[u8], to: Option<SocketAddr>) -> Result<Option<usize>> {
        if let Kind::Udp { class, peer, .. } = self.entry(id).0.kind {
            let to = to.or(peer).ok_or(Status::CONNECTION_INVALID)?;
            let entry = self.entry(id).0;
            if !entry.admits(to.ip()) {
                return Err(Status::NETWORK_UNREACHABLE);
            }
            let way = entry.way(to.ip());
            let own_header = entry.options.own_header;
            let (head, ip_header) = match class {
                Class::Echoes => (network::ECHO_HEADER, 28),
                Class::Datagrams => (0, 28),
                Class::Raw(_) => (0, if own_header { 0 } else { 20 }),
            };
            let (most, extra) = match to.is_ipv6() {
                true => (LARGEST_LONG_DATAGRAM, ip_header + 20),
                false => (LARGEST_DATAGRAM + 28 - ip_header, ip_header),
            };
            if !(head..=most + head).contains(&data.len()) {
                return Err(Status::INVALID_BUFFER_SIZE);
            }
            if !self.link.reaches(to.ip())? {
                return Ok(None);
            }
            let size = data.len() - head + extra;
            if way.whole && !self.link.is_here(to.ip()) && size > self.link.largest(to.ip()) {
                return Err(Status::INVALID_BUFFER_SIZE);
            }
            let port = self.assign_port(id)?;
            match class {
                Class::Echoes => self.send_echo(port, to, way, data),
                Class::Datagrams => self.link.send_udp(port, to, way, data),
                Class::Raw(protocol) => self.send_raw(id, protocol, to.ip(), data)?,
            }
            return Ok(Some(data.len()));
        }
        let (entry, link) = self.entry(id);
        match &mut entry.kind {
            Kind::Tcp(tcp) if tcp.can_send() => {
                let count = tcp.write(link, data)?;
                Ok((count > 0 || data.is_empty()).then_some(count))
            }
            Kind::Waiting(_) | Kind::Tcp(_) => Ok(None),
            _ => Err(Status::CONNECTION_INVALID),
        }
    }

    fn receive_into(&mut self, id: u64, target: &mut [u8], peek: bool) -> Result<Option<Received>> {
        let (entry, link) = self.entry(id);
        match &mut entry.kind {
            Kind::Idle | Kind::Listening(_) => Err(Status::CONNECTION_INVALID),
            Kind::Waiting(_) => Ok(None),
            Kind::Tcp(tcp) => {
                let (count, peer) = (tcp.read(link, target, peek)?, tcp.peer());
                Ok(count.map(|count| Received {
                    count,
                    from: entry.show(peer),
                    is_cut: false,
                    control: Vec::new(),
                }))
            }
            Kind::Udp { queue, .. } => {
                let Some(message) = queue.front() else {
                    return Ok(None);
                };
                let data = match &message.data {
                    Ok(data) => data,
                    Err(status) => {
                        let status = *status;
                        queue.pop_front();
                        return Err(status);
                    }
                };
                let count = data.len().min(target.len());
                target[..count].copy_from_slice(&data[..count]);
                let (from, is_cut) = (message.from, count < data.len());
                let control = entry.options.control(message);
                if !peek {
                    queue.pop_front();
                }
                Ok(Some(Received {
                    count,
                    from: entry.show(from),
                    is_cut,
                    control,
                }))
            }
        }
    }
}

/// Marca las conexiones cuyo programa ya las ha cerrado.
const ORPHAN: u64 = 1 << 63;

/// Repite la operación hasta que dé un resultado, haya un error o venza el plazo
/// (`TIMEOUT`; una conexión que no responde da `IO_TIMEOUT`).
fn wait<T>(
    thread: &UserThread,
    until: Option<u64>,
    mut attempt: impl FnMut(&mut Stack) -> Result<Option<T>>,
) -> Result<T> {
    loop {
        let seen = {
            let mut stack = STACK.lock();
            let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
            // Quizá ya haya llegado, sin esperar al siguiente tic.
            stack.poll();
            let seen = ACTIVITY.load(Ordering::Relaxed);
            let outcome = attempt(stack);
            // Lo que haya enviado puede ser para este mismo equipo.
            stack.settle(false);
            if let Some(value) = outcome? {
                return Ok(value);
            }
            seen
        };
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        if until.is_some_and(|until| ticks() >= until) {
            return Err(Status::TIMEOUT);
        }
        scheduler::block(WaitFor::Key(activity_key()), until, || {
            ACTIVITY.load(Ordering::Relaxed) == seen && !thread.is_doomed()
        });
    }
}

/// Configuración de la red. Si aún no la hay, la espera hasta ese tic.
pub fn information(thread: &UserThread, until: Option<u64>) -> Result<NetworkInformation> {
    wait(thread, until, |stack| {
        let config = stack.link.config;
        let nic = stack.link.nic.as_ref().ok_or(Status::NETWORK_UNREACHABLE)?;
        let long = stack.link.discovery.information();
        // Hay redes en las que solo se reparten direcciones de IPv6.
        let is_ready = config.is_ready() || long.addresses[0].length != 0;
        Ok(is_ready.then(|| NetworkInformation {
            address: config.address.octets(),
            mask: config.mask.octets(),
            gateway: config.gateway.octets(),
            dns: config.dns.octets(),
            mac: nic.mac(),
            reserved: 0,
            traffic: nic.traffic(),
            long,
        }))
    })
}

/// Las conexiones TCP y los puertos UDP en uso, y de quién son.
pub fn connections() -> Vec<ConnectionInformation> {
    // Los de `MIB_TCP_STATE` cuando se espera a cualquiera y cuando aún no han contestado.
    const LISTENING: u32 = 2;
    const CALLING: u32 = 3;
    let stack = STACK.lock();
    let Some(stack) = stack.as_ref() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (id, entry) in &stack.sockets {
        let (kind, state, peer) = match &entry.kind {
            Kind::Idle => continue,
            Kind::Udp { .. } if entry.port == 0 => continue,
            Kind::Udp { class, .. } if *class != Class::Datagrams => continue,
            Kind::Udp { .. } => (network::UDP, 0, None),
            Kind::Listening(_) => (network::TCP, LISTENING, None),
            Kind::Waiting(peer) => (network::TCP, CALLING, Some(*peer)),
            Kind::Tcp(tcp) => match tcp.state_number() {
                Some(state) => (network::TCP, state, Some(tcp.peer())),
                None => continue,
            },
        };
        let address = match &entry.kind {
            Kind::Tcp(tcp) => tcp.local().ip(),
            Kind::Waiting(peer) => stack.link.source_for(peer.ip()),
            _ => entry.address,
        };
        let one = |local: IpAddr| {
            let nowhere = match local {
                IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
                IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
            };
            let describe = |address: SocketAddr| match address {
                SocketAddr::V6(one) => {
                    let scope = scope(*one.ip());
                    SocketAddr::from(SocketAddrV6::new(*one.ip(), one.port(), 0, scope)).into()
                }
                one => one.into(),
            };
            ConnectionInformation {
                process: if id & ORPHAN == 0 { entry.owner } else { 0 },
                created: entry.created,
                kind,
                state,
                local: describe(SocketAddr::new(local, entry.port)),
                peer: describe(peer.unwrap_or(SocketAddr::new(nowhere, 0))),
            }
        };
        found.push(one(address));
        // Quien atiende a las dos versiones sale en las dos listas.
        if entry.family == Family::Both && address.is_unspecified() {
            found.push(one(Ipv4Addr::UNSPECIFIED.into()));
        }
    }
    found
}

impl Socket {
    pub fn open(kind: u32, owner: u64) -> Result<Self> {
        let family = match kind & network::LONG {
            0 => Family::Short,
            _ => Family::Long,
        };
        let class = match kind & 0xFF {
            network::TCP => None,
            network::UDP => Some(Class::Datagrams),
            network::ECHO => Some(Class::Echoes),
            network::RAW => Some(Class::Raw((kind >> network::PROTOCOL_SHIFT) as u8)),
            _ => return Err(Status::INVALID_PARAMETER),
        };
        let kind = class.map_or(Kind::Idle, |class| Kind::Udp {
            peer: None,
            queue: VecDeque::new(),
            class,
        });
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        Ok(Self::with(stack.add(kind, family, owner)))
    }

    fn with(id: u64) -> Self {
        Self {
            id,
            link: port::Link::new(),
        }
    }

    /// Elige la dirección y el puerto propios; con cero, uno cualquiera.
    pub fn bind(&self, local: SocketAddr) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let local = clean(local);
        let (address, port) = (local.ip(), local.port());
        if !address.is_unspecified() && !stack.link.is_here(address) {
            return Err(Status::INVALID_ADDRESS_COMPONENT);
        }
        let entry = stack.entry(self.id).0;
        if entry.port != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        if !entry.admits(address) {
            return Err(Status::INVALID_ADDRESS_COMPONENT);
        }
        let family = entry.family;
        let is_udp = matches!(entry.kind, Kind::Udp { .. });
        let is_raw = matches!(
            &entry.kind,
            Kind::Udp {
                class: Class::Raw(_),
                ..
            }
        );
        if is_raw {
            // No tienen puertos.
        } else if port == 0 {
            stack.assign_port(self.id)?;
        } else if stack.is_port_used(is_udp, family, address, port) {
            return Err(Status::ADDRESS_ALREADY_EXISTS);
        } else {
            stack.entry(self.id).0.port = port;
        }
        stack.entry(self.id).0.address = address;
        Ok(())
    }

    /// Desde ahora espera conexiones, y guarda hasta `most` sin aceptar.
    pub fn listen(&self, most: usize) -> Result {
        const LIMIT: usize = 200;
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let entry = stack.entry(self.id).0;
        match entry.kind {
            // Antes hay que elegir el puerto.
            Kind::Idle | Kind::Listening(_) if entry.port != 0 => {
                entry.kind = Kind::Listening(most.clamp(1, LIMIT));
                Ok(())
            }
            Kind::Tcp(_) | Kind::Waiting(_) => Err(Status::CONNECTION_ACTIVE),
            _ => Err(Status::INVALID_PARAMETER),
        }
    }

    /// Espera una conexión. Devuelve su socket y con quién es.
    pub fn accept(&self, thread: &UserThread, until: Option<u64>) -> Result<(Self, Endpoint)> {
        let owner = thread.process.id;
        wait(thread, until, |stack| {
            if !matches!(stack.entry(self.id).0.kind, Kind::Listening(_)) {
                return Err(Status::INVALID_PARAMETER);
            }
            let Some(at) = stack.arrived(self.id) else {
                return Ok(None);
            };
            let family = stack.entry(self.id).0.family;
            let id = stack.add(Kind::Idle, family, owner);
            let peer = stack.give(at, id);
            Ok(Some((Self::with(id), peer)))
        })
    }

    /// En UDP solo fija con quién se habla. En TCP espera a que respondan; si vence
    /// el plazo, la conexión sigue intentándose y se puede volver a esperar.
    pub fn connect(&self, thread: &UserThread, to: SocketAddr, until: Option<u64>) -> Result {
        wait(thread, until, |stack| stack.connect(self.id, clean(to)))
    }

    /// Envía al menos un byte y devuelve cuántos ha aceptado.
    pub fn send(
        &self,
        thread: &UserThread,
        data: &[u8],
        to: Option<SocketAddr>,
        until: Option<u64>,
    ) -> Result<usize> {
        let to = to.map(clean);
        wait(thread, until, |stack| stack.send(self.id, data, to))
    }

    /// Espera a que llegue algo. En UDP lo que no quepa de un mensaje se pierde, y se dice.
    pub fn receive(
        &self,
        thread: &UserThread,
        target: &mut [u8],
        peek: bool,
        until: Option<u64>,
    ) -> Result<Received> {
        wait(thread, until, |stack| {
            stack.receive_into(self.id, target, peek)
        })
    }

    /// Avisa de que no se enviará nada más.
    pub fn finish(&self) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        match stack.entry(self.id) {
            (
                Entry {
                    kind: Kind::Tcp(tcp),
                    ..
                },
                link,
            ) => tcp.finish(link),
            _ => return Err(Status::CONNECTION_INVALID),
        }
        stack.settle(false);
        Ok(())
    }

    pub fn query(&self) -> Result<SocketInformation> {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        stack.poll();
        let arrived = stack.arrived(self.id).is_some();
        let (entry, link) = stack.entry(self.id);
        let available = match &entry.kind {
            Kind::Udp { queue, .. } => {
                let sizes = queue.iter().flat_map(|one| &one.data);
                sizes.map(Vec::len).sum()
            }
            Kind::Tcp(tcp) => tcp.available(),
            _ => 0,
        };
        let (peer, state, error) = match &entry.kind {
            Kind::Idle => (None, 0, None),
            Kind::Listening(_) if arrived => (None, network::READABLE, None),
            Kind::Listening(_) => (None, 0, None),
            Kind::Waiting(to) => (Some(*to), 0, None),
            Kind::Udp { peer, queue, .. } => {
                let readable = if queue.is_empty() {
                    0
                } else {
                    network::READABLE
                };
                (*peer, network::WRITABLE | readable, None)
            }
            Kind::Tcp(tcp) => {
                let mut state = 0;
                if tcp.can_receive() {
                    state |= network::READABLE;
                }
                if tcp.can_send() {
                    state |= network::WRITABLE;
                }
                (Some(tcp.peer()), state, tcp.is_open().err())
            }
        };
        let address = match (&entry.kind, peer) {
            (Kind::Tcp(tcp), _) => tcp.local().ip(),
            (_, Some(peer)) if entry.address.is_unspecified() => link.source_for(peer.ip()),
            _ => entry.address,
        };
        let largest = peer.map_or(packet::LARGEST, |peer| link.largest(peer.ip()));
        Ok(SocketInformation {
            local: entry.show(SocketAddr::new(address, entry.port)),
            peer: entry.show(peer.unwrap_or(entry.nowhere())),
            state,
            error: error.map_or(0, |error| error.0),
            available: available as u32,
            largest: largest as u32,
        })
    }

    /// Que uno de IPv6 valga también para IPv4, o que deje de valer. Hay que decirlo antes de
    /// darle un puerto.
    pub fn set_only_long(&self, only_long: bool) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let entry = stack.entry(self.id).0;
        let family = if only_long {
            Family::Long
        } else {
            Family::Both
        };
        if entry.family == Family::Short || entry.port != 0 && entry.family != family {
            return Err(Status::INVALID_PARAMETER);
        }
        entry.family = family;
        Ok(())
    }

    /// Recibir lo que se mande a un grupo, o dejar de hacerlo.
    pub fn set_group(&self, group: IpAddr, is_member: bool) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let (entry, link) = stack.entry(self.id);
        let is_echo = matches!(&entry.kind, Kind::Udp { class, .. } if *class == Class::Echoes);
        let is_udp = matches!(entry.kind, Kind::Udp { .. }) && !is_echo;
        if !is_udp || !group.is_multicast() || !entry.admits(group) {
            return Err(Status::INVALID_PARAMETER);
        }
        // Dos veces el mismo, o dejar uno en el que no se está.
        let known = entry.groups.iter().position(|one| *one == group);
        match known {
            None if is_member => {
                entry.groups.push(group);
                link.join(group);
            }
            Some(at) if !is_member => {
                entry.groups.remove(at);
                link.leave(group);
            }
            _ => return Err(Status::INVALID_ADDRESS_COMPONENT),
        }
        Ok(())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let mut stack = STACK.lock();
        let Some(stack) = stack.as_mut() else {
            return;
        };
        stack.cancel_operations(|operation| operation.socket() == self.id);
        if let Some(mut entry) = stack.sockets.remove(&self.id) {
            for group in core::mem::take(&mut entry.groups) {
                stack.link.leave(group);
            }
            stack.mind_watchers();
            // Una conexión abierta se queda hasta que acabe de despedirse.
            if let Kind::Tcp(tcp) = &mut entry.kind {
                tcp.abandon(&mut stack.link);
                if !tcp.is_over() {
                    stack.sockets.insert(self.id | ORPHAN, entry);
                }
            }
        }
        // Las que nadie ha llegado a aceptar se cortan.
        for mut incoming in stack.incoming.extract_if(.., |one| one.listener == self.id) {
            incoming.tcp.reset(&mut stack.link);
        }
        // Quien esperaba por él se entera de que ya no está.
        stack.settle(true);
    }
}
