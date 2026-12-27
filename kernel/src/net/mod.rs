//! Red: una tarjeta, IPv4, UDP y conexiones TCP salientes. La dirección se pide
//! por DHCP; de los nombres se encarga `ws2_32`.
//!
//! Un hilo mira la tarjeta en cada tic. Quien espera algo se bloquea hasta que
//! cambie el estado de algún socket.

mod afd;
mod dhcp;
mod e1000;
mod packet;
mod tcp;

use crate::memory::OutOfMemory;
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor, ticks};
use crate::sync::Mutex;
use crate::time;
pub use afd::Afd;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use comun::nt::{ConnectionInformation, NetworkInformation, SocketInformation, Status, network};
use comun::random;
use core::net::{Ipv4Addr, SocketAddrV4};
use core::sync::atomic::{AtomicU64, Ordering};
use dhcp::Dhcp;
use e1000::E1000;
use packet::{ETHERTYPE_ARP, ETHERTYPE_IP, ICMP, Link, Mac, Packet, TCP, UDP};
use tcp::{Segment, Tcp};

type Result<T = ()> = core::result::Result<T, Status>;

/// Por encima de los programas: si la tarjeta se llena, se pierden paquetes.
const PRIORITY: u8 = 16;
/// Puertos que se reparten a quien no pide uno.
const FIRST_PORT: u16 = 49152;
/// Mensajes UDP sin leer que se guardan por socket.
const QUEUE: usize = 64;
const LARGEST_DATAGRAM: usize = 1472;
/// El tipo de la petición de eco.
const ECHO: u8 = 8;

/// Cambia con cada novedad. Su dirección es también la clave de espera.
static ACTIVITY: AtomicU64 = AtomicU64::new(0);
static STACK: Mutex<Option<Stack>> = Mutex::new(None);

enum Kind {
    /// TCP sin conectar todavía.
    Idle,
    /// Se conectará en cuanto haya dirección.
    Waiting(SocketAddrV4),
    Tcp(Box<Tcp>),
    Udp {
        peer: Option<SocketAddrV4>,
        queue: VecDeque<(SocketAddrV4, Vec<u8>)>,
        /// No es UDP: son ecos, y el puerto es su identificador.
        echo: bool,
    },
}

struct Entry {
    kind: Kind,
    /// Cero si aún no tiene.
    port: u16,
    /// El proceso que lo ha abierto.
    owner: u64,
    created: i64,
}

impl Entry {
    /// Empieza la conexión que estuviera esperando a tener dirección.
    fn start(&mut self, link: &mut Link) {
        if let Kind::Waiting(to) = self.kind
            && link.config.is_ready()
        {
            let sequence = random::next() as u32;
            self.kind = Kind::Tcp(Box::new(Tcp::connect(link, self.port, to, sequence)));
        }
    }
}

struct Stack {
    link: Link,
    dhcp: Dhcp,
    sockets: BTreeMap<u64, Entry>,
    next_id: u64,
    /// Esperas pendientes pedidas a `\Device\Afd`.
    polls: Vec<afd::Poll>,
    buffer: Vec<u8>,
}

/// Lo que guarda la tabla de identificadores de un proceso. Al soltarlo se cierra.
pub struct Socket(u64);

/// Busca la tarjeta y arranca la red. Devuelve su dirección física, si hay.
pub fn init() -> core::result::Result<Option<Mac>, OutOfMemory> {
    let Some(nic) = E1000::find()? else {
        return Ok(None);
    };
    let mac = nic.mac;
    *STACK.lock() = Some(Stack {
        link: Link::new(nic),
        dhcp: Dhcp::new(random::next() as u32),
        sockets: BTreeMap::new(),
        next_id: 1,
        polls: Vec::new(),
        buffer: Vec::new(),
    });
    scheduler::spawn("red", PRIORITY, || {
        loop {
            if let Some(stack) = &mut *STACK.lock() {
                stack.poll();
            }
            let next = ticks() + 1;
            scheduler::block(WaitFor::Key(0), Some(next), || ticks() < next);
        }
    })?;
    Ok(Some(mac))
}

fn activity_key() -> usize {
    ACTIVITY.as_ptr() as usize
}

fn notify() {
    ACTIVITY.fetch_add(1, Ordering::Relaxed);
    scheduler::wake(activity_key());
}

impl Stack {
    /// Atiende lo recibido y los plazos vencidos.
    fn poll(&mut self) {
        let mut news = false;
        let mut frame = core::mem::take(&mut self.buffer);
        while self.link.nic.receive(&mut frame) {
            news = true;
            if frame.len() < 14 {
                continue;
            }
            let data = &frame[14..];
            match packet::u16_at(&frame, 12) {
                ETHERTYPE_ARP => self.link.receive_arp(data),
                ETHERTYPE_IP => {
                    if let Some(packet) = Packet::parse(data) {
                        self.receive(&packet);
                    }
                }
                _ => {}
            }
        }
        self.buffer = frame;
        self.dhcp.tick(&mut self.link);
        for entry in self.sockets.values_mut() {
            entry.start(&mut self.link);
            if let Kind::Tcp(tcp) = &mut entry.kind {
                let before = tcp.is_open();
                tcp.tick(&mut self.link);
                news |= tcp.is_open() != before;
            }
        }
        // Las que siguen en manos de un programa las quita él al cerrarlas.
        self.sockets
            .retain(|&id, entry| !matches!(&entry.kind, Kind::Tcp(tcp) if id & ORPHAN != 0 && tcp.is_over()));
        self.finish_polls(news);
        if news {
            notify();
        }
    }

    fn receive(&mut self, packet: &Packet) {
        match packet.protocol {
            UDP => self.receive_udp(packet),
            _ if packet.to != self.link.config.address || !self.link.config.is_ready() => {}
            TCP => self.receive_tcp(packet),
            ICMP => self.receive_icmp(packet),
            _ => {}
        }
    }

    fn receive_icmp(&mut self, packet: &Packet) {
        const ANSWER: u8 = 0;
        const UNREACHABLE: u8 = 3;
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
            if header >= 20 && lost.len() >= header + 8 && lost[9] == ICMP && lost[header] == ECHO {
                self.deliver_echo(packet, &lost[header..header + 8]);
            }
        }
        if kind == ECHO {
            let mut answer = packet.data.to_vec();
            answer[..4].fill(0);
            let sum = packet::checksum(&[&answer]);
            answer[2..4].copy_from_slice(&sum.to_be_bytes());
            self.link.send(packet.from, ICMP, &[&answer]);
        }
    }

    /// Da a su socket la respuesta a un eco. `echo` empieza por su cabecera.
    fn deliver_echo(&mut self, packet: &Packet, echo: &[u8]) {
        let from = SocketAddrV4::new(packet.from, packet::u16_at(echo, 6));
        let head = [packet.data[0], packet.data[1], packet.hops, 0];
        self.queue_echo(packet::u16_at(echo, 4), from, &head, &echo[8..]);
    }

    fn queue_echo(&mut self, id: u16, from: SocketAddrV4, head: &[u8; 4], data: &[u8]) {
        for entry in self.sockets.values_mut().filter(|entry| entry.port == id) {
            if let Kind::Udp { queue, echo, .. } = &mut entry.kind
                && *echo
                && queue.len() < QUEUE
            {
                queue.push_back((from, [head, data].concat()));
            }
        }
    }

    /// `data` empieza por su cabecera (`network::ECHO`).
    fn send_echo(&mut self, id: u16, to: SocketAddrV4, data: &[u8]) {
        const HERE: [u8; 4] = [0, 0, 128, 0];
        let (head, data) = data.split_at(network::ECHO_HEADER);
        if to.ip().is_loopback() || *to.ip() == self.link.config.address {
            return self.queue_echo(id, to, &HERE, data);
        }
        let mut header = [ECHO, 0, 0, 0, 0, 0, 0, 0];
        header[4..6].copy_from_slice(&id.to_be_bytes());
        header[6..].copy_from_slice(&to.port().to_be_bytes());
        let sum = packet::checksum(&[&header, data]);
        header[2..4].copy_from_slice(&sum.to_be_bytes());
        let hops = head[0].max(1);
        self.link.send_near(*to.ip(), ICMP, hops, &[&header, data]);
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
        let summed = packet::u16_at(packet.data, 6) != 0;
        if !(8..=packet.data.len()).contains(&length) || summed && !packet.is_intact() {
            return;
        }
        let data = &packet.data[8..length];
        if to == dhcp::CLIENT_PORT {
            return self.dhcp.receive(&mut self.link, data);
        }
        if !self.link.config.accepts(packet.to) {
            return;
        }
        let from = SocketAddrV4::new(packet.from, from);
        for entry in self.sockets.values_mut() {
            if entry.port != to {
                continue;
            }
            if let Kind::Udp { peer, queue, echo } = &mut entry.kind
                && !*echo
                && peer.is_none_or(|peer| peer == from)
                && queue.len() < QUEUE
            {
                queue.push_back((from, data.to_vec()));
            }
        }
    }

    fn receive_tcp(&mut self, packet: &Packet) {
        let Some(segment) = Segment::parse(packet.data).filter(|_| packet.is_intact()) else {
            return;
        };
        let peer = SocketAddrV4::new(packet.from, segment.from);
        let connection = self
            .sockets
            .values_mut()
            .find_map(|entry| match &mut entry.kind {
                Kind::Tcp(tcp) if tcp.is(segment.to, peer) => Some(tcp),
                _ => None,
            });
        match connection {
            Some(tcp) => tcp.receive(&mut self.link, &segment),
            None => segment.refuse(&mut self.link, peer),
        }
    }

    fn entry(&mut self, id: u64) -> (&mut Entry, &mut Link) {
        let entry = self.sockets.get_mut(&id);
        (entry.expect("el socket sigue abierto"), &mut self.link)
    }

    fn is_port_used(&self, port: u16) -> bool {
        port == dhcp::CLIENT_PORT || self.sockets.values().any(|entry| entry.port == port)
    }

    /// Da un puerto libre al socket si no tenía.
    fn assign_port(&mut self, id: u64) -> Result<u16> {
        let current = self.entry(id).0.port;
        if current != 0 {
            return Ok(current);
        }
        let count = u16::MAX - FIRST_PORT;
        let start = random::next() as u16 % count;
        let port = (0..count)
            .map(|offset| FIRST_PORT + ((start as u32 + offset as u32) % count as u32) as u16)
            .find(|&port| !self.is_port_used(port))
            .ok_or(Status::ADDRESS_ALREADY_EXISTS)?;
        self.entry(id).0.port = port;
        Ok(port)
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
            if let Some(value) = attempt(stack)? {
                return Ok(value);
            }
            ACTIVITY.load(Ordering::Relaxed)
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
        Ok(config.is_ready().then(|| NetworkInformation {
            address: config.address.octets(),
            mask: config.mask.octets(),
            gateway: config.gateway.octets(),
            dns: config.dns.octets(),
            mac: stack.link.nic.mac,
            reserved: 0,
            traffic: stack.link.nic.traffic,
        }))
    })
}

/// Las conexiones TCP y los puertos UDP en uso, y de quién son.
pub fn connections() -> Vec<ConnectionInformation> {
    /// El de `MIB_TCP_STATE` cuando aún no han contestado.
    const CALLING: u32 = 3;
    let stack = STACK.lock();
    let Some(stack) = stack.as_ref() else {
        return Vec::new();
    };
    let describe = |(id, entry): (&u64, &Entry)| {
        let (kind, state, peer) = match &entry.kind {
            Kind::Idle => return None,
            Kind::Udp { .. } if entry.port == 0 => return None,
            Kind::Udp { echo: true, .. } => return None,
            Kind::Udp { .. } => (network::UDP, 0, None),
            Kind::Waiting(peer) => (network::TCP, CALLING, Some(*peer)),
            Kind::Tcp(tcp) => (network::TCP, tcp.state_number()?, Some(tcp.peer())),
        };
        let address = match kind {
            // Los UDP reciben por todas las direcciones.
            network::UDP => Ipv4Addr::UNSPECIFIED,
            _ => stack.link.config.address,
        };
        let peer = peer.unwrap_or(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        Some(ConnectionInformation {
            process: if id & ORPHAN == 0 { entry.owner } else { 0 },
            created: entry.created,
            kind,
            state,
            address: address.octets(),
            peer_address: peer.ip().octets(),
            port: entry.port,
            peer_port: peer.port(),
            reserved: 0,
        })
    };
    stack.sockets.iter().filter_map(describe).collect()
}

impl Socket {
    pub fn open(kind: u32, owner: u64) -> Result<Self> {
        let kind = match kind {
            network::TCP => Kind::Idle,
            network::UDP | network::ECHO => Kind::Udp {
                peer: None,
                queue: VecDeque::new(),
                echo: kind == network::ECHO,
            },
            _ => return Err(Status::INVALID_PARAMETER),
        };
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let id = stack.next_id;
        stack.next_id += 1;
        let entry = Entry {
            kind,
            port: 0,
            owner,
            created: time::now(),
        };
        stack.sockets.insert(id, entry);
        Ok(Self(id))
    }

    /// Elige el puerto propio; con cero, uno cualquiera.
    pub fn bind(&self, port: u16) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        if stack.entry(self.0).0.port != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        if port == 0 {
            return stack.assign_port(self.0).map(drop);
        }
        if stack.is_port_used(port) {
            return Err(Status::ADDRESS_ALREADY_EXISTS);
        }
        stack.entry(self.0).0.port = port;
        Ok(())
    }

    /// En UDP solo fija con quién se habla. En TCP espera a que respondan; si vence
    /// el plazo, la conexión sigue intentándose y se puede volver a esperar.
    pub fn connect(&self, thread: &UserThread, to: SocketAddrV4, until: Option<u64>) -> Result {
        if to.ip().is_loopback() {
            // Aquí no hay servidores.
            return Err(Status::CONNECTION_REFUSED);
        }
        if to.port() == 0 || to.ip().is_unspecified() || to.ip().is_broadcast() {
            return Err(Status::INVALID_PARAMETER);
        }
        wait(thread, until, |stack| {
            stack.assign_port(self.0)?;
            let (entry, link) = stack.entry(self.0);
            match &mut entry.kind {
                Kind::Udp { .. } if !link.config.is_ready() => Ok(None),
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
            }
        })
    }

    /// Envía al menos un byte y devuelve cuántos ha aceptado.
    pub fn send(
        &self,
        thread: &UserThread,
        data: &[u8],
        to: Option<SocketAddrV4>,
        until: Option<u64>,
    ) -> Result<usize> {
        wait(thread, until, |stack| {
            let ready = stack.link.config.is_ready();
            if let Kind::Udp { echo, .. } = stack.entry(self.0).0.kind {
                let head = if echo { network::ECHO_HEADER } else { 0 };
                if !(head..=LARGEST_DATAGRAM + head).contains(&data.len()) {
                    return Err(Status::INVALID_BUFFER_SIZE);
                }
                if !ready {
                    return Ok(None);
                }
                let port = stack.assign_port(self.0)?;
                if echo {
                    let to = to.ok_or(Status::CONNECTION_INVALID)?;
                    stack.send_echo(port, to, data);
                    return Ok(Some(data.len()));
                }
            }
            let (entry, link) = stack.entry(self.0);
            match &mut entry.kind {
                Kind::Idle => Err(Status::CONNECTION_INVALID),
                Kind::Tcp(tcp) if tcp.can_send() => {
                    let count = tcp.write(link, data)?;
                    Ok((count > 0 || data.is_empty()).then_some(count))
                }
                Kind::Waiting(_) | Kind::Tcp(_) => Ok(None),
                Kind::Udp { peer, .. } => {
                    let to = to.or(*peer).ok_or(Status::CONNECTION_INVALID)?;
                    link.send_udp(entry.port, to, data);
                    Ok(Some(data.len()))
                }
            }
        })
    }

    /// Espera a que llegue algo. En UDP lo que no quepa de un mensaje se pierde.
    /// Devuelve también quién lo envía.
    pub fn receive(
        &self,
        thread: &UserThread,
        target: &mut [u8],
        peek: bool,
        until: Option<u64>,
    ) -> Result<(usize, SocketAddrV4)> {
        wait(thread, until, |stack| {
            let (entry, link) = stack.entry(self.0);
            match &mut entry.kind {
                Kind::Idle => Err(Status::CONNECTION_INVALID),
                Kind::Waiting(_) => Ok(None),
                Kind::Tcp(tcp) => {
                    let count = tcp.read(link, target, peek)?;
                    Ok(count.map(|count| (count, tcp.peer())))
                }
                Kind::Udp { queue, .. } => {
                    let Some((from, data)) = queue.front() else {
                        return Ok(None);
                    };
                    let count = data.len().min(target.len());
                    target[..count].copy_from_slice(&data[..count]);
                    let from = *from;
                    if !peek {
                        queue.pop_front();
                    }
                    Ok(Some((count, from)))
                }
            }
        })
    }

    /// Avisa de que no se enviará nada más.
    pub fn finish(&self) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        match stack.entry(self.0) {
            (
                Entry {
                    kind: Kind::Tcp(tcp),
                    ..
                },
                link,
            ) => tcp.finish(link),
            _ => return Err(Status::CONNECTION_INVALID),
        }
        Ok(())
    }

    pub fn query(&self) -> Result<SocketInformation> {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        stack.poll();
        let address = stack.link.config.address;
        let entry = stack.entry(self.0).0;
        let (peer, state, error) = match &entry.kind {
            Kind::Idle => (None, 0, None),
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
        let port = match &entry.kind {
            Kind::Tcp(tcp) => tcp.port(),
            _ => entry.port,
        };
        let peer = peer.unwrap_or(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        Ok(SocketInformation {
            address: address.octets(),
            peer_address: peer.ip().octets(),
            port,
            peer_port: peer.port(),
            state,
            error: error.map_or(0, |error| error.0),
        })
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let mut stack = STACK.lock();
        let Some(stack) = stack.as_mut() else {
            return;
        };
        // Una conexión abierta se queda hasta que acabe de despedirse.
        if let Some(mut entry) = stack.sockets.remove(&self.0)
            && let Kind::Tcp(tcp) = &mut entry.kind
        {
            tcp.abandon(&mut stack.link);
            if !tcp.is_over() {
                stack.sockets.insert(self.0 | ORPHAN, entry);
            }
        }
        // Quien esperaba por él se entera de que ya no está.
        stack.finish_polls(true);
    }
}
