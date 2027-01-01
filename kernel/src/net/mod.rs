//! Network: one card, UDP and TCP over IPv4 and over IPv6, also within the machine itself. The IPv4
//! address is requested over DHCP, and the IPv6 ones come from what the router advertises, which
//! may say to request them from a server; names are handled by `ws2_32`.
//!
//! A thread attends the card when it interrupts, and the timeouts when they expire. If the interrupts
//! do not arrive, it looks at everything on every tick. Whoever waits for something blocks until the
//! state of some socket changes.

mod afd;
mod cabled;
mod counters;
mod dhcp;
mod discovery;
pub mod firewall;
mod fragments;
mod long_dhcp;
mod operation;
mod options;
mod packet;
mod pcnet;
mod raw;
mod routes;
mod tcp;
pub mod tests;
mod virtio;

use crate::arch::lines::{self, Attend};
use crate::arch::pci::Device;
use crate::memory::OutOfMemory;
use crate::port;
use crate::process::{Process, UserThread};
use crate::scheduler::{self, WaitFor, ticks};
use crate::security::{self, Container};
use crate::sync::Mutex;
use crate::time;
use crate::trace::system::{self, kind};
pub use afd::Afd;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use cabled::Cabled;
use comun::nt::{
    Category, ConnectionInformation, Endpoint, NetworkInformation, NetworkSettings,
    SocketInformation, StaticRoute, Status, counter, network,
};
use comun::random;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use core::sync::atomic::{AtomicU64, Ordering};
pub use counters::read as counters;
use dhcp::Dhcp;
use firewall::{Asked, Firewall, Traffic};
use fragments::{Added, Fragments};
use long_dhcp::LongDhcp;
use options::Options;
use packet::{
    Config, ETHERTYPE_ARP, ETHERTYPE_IP, ETHERTYPE_LONG, ICMP, ICMP6, IGMP, LONG_HEADER, Link,
    Packet, TCP, UDP, Way,
};
pub use packet::{Mac, Nic};
use pcnet::Pcnet;
use tcp::{Segment, Tcp};
use virtio::VirtioNet;

type Result<T = ()> = core::result::Result<T, Status>;

/// Above the programs: if the card fills up, packets are lost.
const PRIORITY: u8 = 16;
/// What a card may take to agree with who is on the other end of its cable, in ticks.
const NEGOTIATION: u64 = 6 * scheduler::TICKS_PER_SECOND;
/// How long everything can go without being looked at, in ticks: what is counted in seconds does not
/// need more.
const REST: u64 = scheduler::TICKS_PER_SECOND / 10;
/// Ports handed out to those who do not ask for one.
const FIRST_PORT: u16 = 49152;
/// Unread UDP messages that are kept per socket.
const QUEUE: usize = 64;
/// And what they can take up all together.
const QUEUE_BYTES: usize = 1 << 20;
/// Those that fit in an IP packet, with the UDP header or the echo one.
const LARGEST_DATAGRAM: usize = 65507;
const LARGEST_LONG_DATAGRAM: usize = 65527;
/// The type of the echo request, and the IPv6 one.
const ECHO: u8 = 8;
const LONG_ECHO: u8 = 128;

/// It changes with every piece of news. Its address is also the wait key.
static ACTIVITY: AtomicU64 = AtomicU64::new(0);
static STACK: Mutex<Option<Stack>> = Mutex::new(None);

enum Kind {
    /// TCP not connected yet.
    Idle,
    /// It will connect as soon as there is an address.
    Waiting(SocketAddr),
    Tcp(Box<Tcp>),
    /// It waits for connections, and how many it can have without accepting.
    Listening(usize),
    Udp {
        peer: Option<SocketAddr>,
        queue: VecDeque<Message>,
        class: Class,
    },
}

/// What a socket that is not TCP carries.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Datagrams,
    /// Echoes: the port is their identifier.
    Echoes,
    /// The packets of one protocol, or those of all of them if it is zero.
    Raw(u8),
}

/// What waits to be read: some data, or that something has not arrived.
struct Message {
    from: SocketAddr,
    to: IpAddr,
    /// How many more machines it could go through.
    hops: u8,
    data: Result<Vec<u8>>,
}

/// Whom a socket can talk to.
#[derive(Clone, Copy, PartialEq)]
enum Family {
    Short,
    Long,
    /// IPv6, but also with IPv4 machines, which it sees as `::ffff:10.0.2.2`.
    Both,
}

struct Entry {
    kind: Kind,
    family: Family,
    /// Zero if it does not have one yet.
    port: u16,
    /// The address on which it listens, or none in particular.
    address: IpAddr,
    /// Those it wants to receive from.
    groups: Vec<IpAddr>,
    options: Options,
    /// It shares the port with the one that accepted it.
    is_accepted: bool,
    /// The process that has opened it.
    owner: u64,
    /// And its path, for the firewall.
    program: String,
    /// What whoever has opened it was confined to.
    container: Option<Arc<Container>>,
    asked: Asked,
    created: i64,
}

/// As they are kept here: IPv4 addresses written as IPv6 are reduced to what they are, and there is
/// no need to remember the card, because there is only one.
fn clean(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

impl Entry {
    /// Inside this computer, confined programs only talk to those of their own package.
    fn is_apart(&self, other: &Self) -> bool {
        let [own, other] = [self, other].map(|one| one.container.as_ref());
        own.map(|one| one.what().package()) != other.map(|one| one.what().package())
    }

    /// Whether what it is confined to lets another computer call it.
    pub fn may_be_called(&self, from: IpAddr, in_private: bool) -> bool {
        let container = self.container.as_ref();
        container.is_none_or(|container| container.may_be_called(from, in_private))
    }

    /// Can it talk to that address?
    fn admits(&self, address: IpAddr) -> bool {
        match self.family {
            Family::Short => address.is_ipv4(),
            Family::Long => address.is_ipv6(),
            Family::Both => true,
        }
    }

    /// Does it handle what arrives at that address?
    fn attends(&self, to: IpAddr) -> bool {
        self.admits(to) && (self.address.is_unspecified() || self.address == to)
    }

    /// No address in particular, of its own kind.
    fn nowhere(&self) -> SocketAddr {
        let ip = match self.family {
            Family::Short => Ipv4Addr::UNSPECIFIED.into(),
            _ => Ipv6Addr::UNSPECIFIED.into(),
        };
        SocketAddr::new(ip, 0)
    }

    /// An address as seen by whoever uses the socket.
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

    /// Leaves something to be read, if it fits.
    fn push(&mut self, message: Message) {
        if let Kind::Udp { queue, .. } = &mut self.kind {
            let size = |one: &Message| one.data.as_ref().map_or(0, Vec::len);
            let used: usize = queue.iter().map(size).sum();
            if queue.len() < QUEUE && used + size(&message) <= QUEUE_BYTES {
                queue.push_back(message);
            }
        }
    }

    /// How what is sent to that address goes out.
    fn way(&self, to: IpAddr) -> Way {
        self.options.way(to)
    }

    /// Starts the connection that was waiting to have an address.
    fn start(&mut self, link: &mut Link) {
        if let Kind::Waiting(to) = self.kind
            && link.reaches(to.ip()) == Ok(true)
        {
            let (sequence, hops) = (random::next() as u32, self.options.hops);
            self.kind = Kind::Tcp(Box::new(Tcp::connect(link, self.port, to, sequence, hops)));
        }
    }
}

/// On which card an address is valid, if it is not valid on all of them.
fn scope(address: Ipv6Addr) -> u32 {
    if discovery::is_near(address) {
        network::CARD
    } else {
        0
    }
}

/// A connection that nobody has accepted yet.
struct Incoming {
    /// The socket that waits for it.
    listener: u64,
    tcp: Box<Tcp>,
}

struct Stack {
    link: Link,
    /// With a wireless card and one with a cable, the one that is not used now.
    spare: Option<Box<dyn Nic>>,
    firewall: Firewall,
    dhcp: Dhcp,
    long_dhcp: LongDhcp,
    fragments: Fragments,
    sockets: BTreeMap<u64, Entry>,
    incoming: Vec<Incoming>,
    /// What the programs have left pending, in order.
    operations: Vec<operation::Operation>,
    next_id: u64,
    /// Esperas pendientes pedidas a `\Device\Afd`.
    polls: Vec<afd::Poll>,
    buffer: Vec<u8>,
    /// Nothing is done with the card until it is known what has been chosen for it.
    is_held: bool,
    /// The interrupt line of the card of the kernel, if it has one that can be used, and who listens to
    /// it.
    line: Option<(u8, u64)>,
    /// Whether the cable of that card led somewhere the last time that it was looked at.
    had_cable: Option<bool>,
    /// Until when a card that has just started may say that it has no cable and have one. Zero if
    /// it is not waited for.
    negotiates_until: u64,
    /// The addresses that were being used the last time they were looked at, and how many times
    /// they have changed.
    last: (Config, Vec<IpAddr>),
    changes: u32,
}

/// What the handle table of a process holds. It is closed when dropped.
pub struct Socket {
    id: u64,
    pub link: port::Link,
}

fn boxed<T: Nic + 'static>(nic: Option<T>) -> Option<Box<dyn Nic>> {
    nic.map(|nic| Box::new(nic) as Box<dyn Nic>)
}

/// Starting after that one, which is not wanted now.
fn find_card(after: Option<u32>) -> core::result::Result<Option<Box<dyn Nic>>, OutOfMemory> {
    if let Some(nic) = boxed(Cabled::find(after)?) {
        return Ok(Some(nic));
    }
    if let Some(nic) = boxed(VirtioNet::find()?) {
        return Ok(Some(nic));
    }
    Ok(boxed(Pcnet::find()?))
}

fn listen((device, attend): (Device, Attend)) -> Option<(u8, u64)> {
    let attend = move || {
        let is_own = attend();
        if is_own {
            look_now();
        }
        is_own
    };
    lines::listen_for_now(device, Box::new(attend))
}

/// Looks for a card again, if none with a cable is being used: one may have been enabled, or the one
/// that there was may have been disabled.
pub fn look_for_card() {
    look_for_card_after(None);
}

fn look_for_card_after(after: Option<u32>) {
    let has_cable = |stack: &Stack| {
        let mut all = stack.link.nic.iter().chain(&stack.spare);
        all.any(|nic| !nic.is_wireless())
    };
    if STACK.lock().as_ref().is_none_or(has_cable) {
        return;
    }
    // Without memory for it, it is as if it were not there.
    let Ok(Some(nic)) = find_card(after) else {
        return;
    };
    let interrupts = nic.interrupts();
    let mut stack = STACK.lock();
    let Some(stack) = stack.as_mut() else { return };
    // One of a driver may have arrived meanwhile.
    if stack.add_card(nic) {
        stack.line = interrupts.and_then(listen);
        stack.had_cable = None;
        stack.negotiates_until = ticks() + NEGOTIATION;
        look_now();
    }
}

/// Only one of the cards with a cable is used at a time. If nobody is on the other end of its cable, it is
/// the turn of the next one, because it may be in another one.
fn turn_cards() {
    /// Those of 2.5 gigabits take up to five seconds to agree on the speed.
    const PATIENCE: usize = 8;
    let mut idle = 0;
    loop {
        scheduler::sleep_ms(1000);
        let alone = STACK.lock().as_ref().and_then(Stack::card_without_cable);
        idle = if alone.is_some() { idle + 1 } else { 0 };
        let Some(device) = alone.filter(|_| idle >= PATIENCE) else {
            continue;
        };
        idle = 0;
        let _changing = CHANGING.lock();
        if cabled::free(Some(device))
            .iter()
            .any(|one| one.number() != device)
        {
            leave_card(device);
            look_for_card_after(Some(device));
        }
    }
}

/// Held while a card with a cable is being changed for another one.
pub static CHANGING: Mutex<()> = Mutex::new(());

/// Lets go of that device, if it is the card that the kernel uses.
pub fn leave_card(device: u32) {
    let gone = {
        let mut stack = STACK.lock();
        let Some(stack) = stack.as_mut() else { return };
        let mut all = stack.link.nic.iter().chain(&stack.spare);
        if !all.any(|nic| nic.device().is_some_and(|one| one.number() == device)) {
            return;
        }
        let mut gone = stack.remove_card(Owner::Kernel);
        if let Some(nic) = &mut gone {
            nic.stop();
        }
        if let Some((_, listener)) = stack.line.take() {
            lines::leave(listener);
        }
        gone
    };
    drop(gone);
    notify();
}

/// Finds the card and starts the network. Returns its physical address, if any.
pub fn init() -> core::result::Result<Option<Mac>, OutOfMemory> {
    let nic = find_card(None)?;
    let mac = nic.as_ref().map(|nic| nic.mac());
    let interrupts = nic.as_ref().and_then(|nic| nic.interrupts());
    let mut stack = Stack::new(nic);
    stack.firewall = firewall::restore();
    stack.line = interrupts.and_then(listen);
    *STACK.lock() = Some(stack);
    scheduler::spawn("red", PRIORITY, || {
        loop {
            let seen = NOTICES.load(Ordering::Relaxed);
            let next = match &mut *STACK.lock() {
                Some(stack) => {
                    stack.look_at_cable();
                    stack.poll();
                    stack.next_look()
                }
                None => ticks() + 1,
            };
            let key = WaitFor::Key(NOTICES.as_ptr() as usize);
            scheduler::block(key, Some(next), || {
                ticks() < next && NOTICES.load(Ordering::Relaxed) == seen
            });
        }
    })?;
    if cabled::free(None).len() > 1 {
        scheduler::spawn("tarjetas de red", PRIORITY, turn_cards)?;
    }
    Ok(mac)
}

/// Times that the thread of the network has been told that there is something to look at.
static NOTICES: AtomicU64 = AtomicU64::new(0);

/// Wakes the thread of the network. Interrupts also call it.
pub fn look_now() {
    NOTICES.fetch_add(1, Ordering::Relaxed);
    scheduler::wake(NOTICES.as_ptr() as usize);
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
            spare: None,
            firewall: Firewall::off(),
            dhcp: Dhcp::new(random::next() as u32),
            long_dhcp: LongDhcp::new(),
            fragments: Fragments::new(),
            sockets: BTreeMap::new(),
            incoming: Vec::new(),
            operations: Vec::new(),
            next_id: 1,
            polls: Vec::new(),
            buffer: Vec::new(),
            is_held: false,
            line: None,
            had_cable: None,
            negotiates_until: ticks() + NEGOTIATION,
            last: (Config::NONE, Vec::new()),
            changes: 0,
        }
    }

    /// Uses what someone has chosen.
    fn choose(&mut self, settings: NetworkSettings) {
        let was_off = self.link.is_off();
        let had_dhcp = self.link.wants_dhcp();
        self.link.settings = settings;
        self.is_held = false;
        if self.link.is_off() && !was_off {
            // On turning it on, everything is found out again.
            self.link.forget_neighbors();
            self.link.discovery = discovery::Discovery::new();
            self.long_dhcp = LongDhcp::new();
        }
        if self.link.wants_dhcp() != had_dhcp {
            self.dhcp.restart(&mut self.link);
        } else {
            self.link.reconfigure();
        }
        discovery::choose(&mut self.link);
        self.look_at_addresses();
        self.settle(true);
    }

    /// If the card is in another kind of network, what the firewall does not allow there is over. Says
    /// whether it is so.
    fn look_at_place(&mut self) -> bool {
        let is_other = self.link.look_at_place();
        if is_other {
            self.cut_forbidden();
        }
        is_other
    }

    /// Someone says of which kind the network with that router is.
    fn recognize(&mut self, category: &Category) -> Result {
        self.look_at_place();
        let place = &mut self.link.place;
        if category.router != place.router {
            return Err(Status::NETWORK_UNREACHABLE);
        }
        let is_private = category.is_private != 0;
        let is_other = is_private != place.is_private;
        (place.is_recognized, place.is_private) = (true, is_private);
        if is_other {
            self.cut_forbidden();
            self.settle(true);
        }
        Ok(())
    }

    /// If the addresses are no longer the same, the connections of those that are gone are over.
    /// Says whether anything has changed.
    fn look_at_addresses(&mut self) -> bool {
        let now = (self.link.config, self.link.discovery.addresses());
        if now == self.last {
            return false;
        }
        self.last = now;
        self.changes = self.changes.wrapping_add(1);
        for entry in self.sockets.values_mut() {
            if let Kind::Tcp(tcp) = &mut entry.kind
                && tcp.is_open().is_ok()
                && !self.link.is_here(tcp.local().ip())
            {
                tcp.reset(&mut self.link);
            }
        }
        let link = &self.link;
        self.incoming
            .retain(|incoming| link.is_here(incoming.tcp.local().ip()));
        true
    }

    /// At which tick everything has to be looked at again, if the card does not call before.
    fn next_look(&mut self) -> u64 {
        let now = ticks();
        let is_waited_for = match &mut self.link.nic {
            // Its driver calls.
            Some(nic) if nic.is_of_driver() => nic.rearm(),
            // An interrupt may be lost, but not for long.
            Some(nic) => self
                .line
                .is_some_and(|(line, _)| nic.rearm() && lines::works(line)),
            None => true,
        };
        // Those that wait for an address.
        let mut sockets = self.sockets.values();
        if !is_waited_for || sockets.any(|entry| matches!(entry.kind, Kind::Waiting(_))) {
            return now + 1;
        }
        let open = self.sockets.values().filter_map(|entry| match &entry.kind {
            Kind::Tcp(tcp) => tcp.timer(),
            _ => None,
        });
        let incoming = self.incoming.iter();
        let incoming = incoming.filter_map(|incoming| incoming.tcp.timer());
        let polls = self.polls_end();
        let times = open.chain(incoming).chain(polls);
        times.fold(now + REST, u64::min).max(now + 1)
    }

    /// Handles what has been received and the expired timeouts.
    fn poll(&mut self) {
        let mut news = false;
        let mut frame = core::mem::take(&mut self.buffer);
        let is_closed = self.is_held || self.link.is_off();
        while let Some(nic) = &mut self.link.nic
            && nic.receive(&mut frame)
        {
            if is_closed {
                continue;
            }
            news = true;
            if frame.len() < 14 {
                continue;
            }
            let data = &frame[14..];
            match packet::u16_at(&frame, 12) {
                ETHERTYPE_ARP => self.link.receive_arp(data),
                ETHERTYPE_IP | ETHERTYPE_LONG => {
                    let is_long = packet::u16_at(&frame, 12) == ETHERTYPE_LONG;
                    counters::add_long(is_long, counter::RECEIVED);
                    let whole;
                    let data = match self.fragments.add(data) {
                        Added::Other => data,
                        Added::Waiting => {
                            counters::add_long(is_long, counter::PIECES);
                            continue;
                        }
                        Added::Whole(packet) => {
                            counters::add_long(is_long, counter::PIECES);
                            counters::add_long(is_long, counter::JOINED);
                            whole = packet;
                            &whole
                        }
                    };
                    // What claims to be from inside here cannot come from outside.
                    let packet = Packet::parse(data);
                    if packet.is_none() {
                        counters::add_long(is_long, counter::BAD_HEADER);
                    }
                    let is_foreign =
                        |packet: &Packet| !packet.from.is_loopback() && !packet.to.is_loopback();
                    if let Some(packet) = packet.filter(is_foreign) {
                        self.receive(&packet, true);
                    }
                }
                _ => {}
            }
        }
        self.buffer = frame;
        if self.link.is_up() && !is_closed {
            self.dhcp.tick(&mut self.link);
            discovery::tick(&mut self.link);
            self.long_dhcp.tick(&mut self.link);
        }
        news |= self.look_at_addresses();
        news |= !is_closed && self.look_at_place();
        for (&id, entry) in &mut self.sockets {
            entry.start(&mut self.link);
            let owner = entry.owner;
            if let Kind::Tcp(tcp) = &mut entry.kind {
                let before = tcp.is_open();
                let retries = tcp.retries();
                tcp.tick(&mut self.link);
                news |= tcp.is_open() != before;
                if tcp.retries() > retries {
                    tell(id, owner, tcp, kind::RETRANSMIT, 0);
                }
                if !tcp.is_told && tcp.is_open() == Ok(true) {
                    tcp.is_told = true;
                    tell(id, owner, tcp, kind::CONNECT, 0);
                }
            }
        }
        for incoming in &mut self.incoming {
            incoming.tcp.tick(&mut self.link);
        }
        self.incoming
            .retain(|incoming| incoming.tcp.is_open().is_ok());
        // Those still in the hands of a program are removed by it on closing them.
        self.sockets
            .retain(|&id, entry| !matches!(&entry.kind, Kind::Tcp(tcp) if id & ORPHAN != 0 && tcp.is_over()));
        self.settle(news);
    }

    /// Delivers whatever there is for this very machine and, if something has changed, notifies
    /// whoever is waiting.
    fn settle(&mut self, news: bool) {
        let mut any = news;
        let mut fresh = news;
        loop {
            fresh |= self.show_sent();
            while let Some(data) = self.link.local.pop_front() {
                fresh = true;
                if let Some(packet) = Packet::parse(&data) {
                    counters::add(packet.to, counter::RECEIVED);
                    self.receive(&packet, false);
                }
            }
            if !fresh {
                break;
            }
            any = true;
            fresh = false;
            // What they finish may send something else.
            self.finish_operations();
        }
        self.finish_polls(any);
        if any {
            notify();
        }
    }

    /// `is_foreign`: it has come through the card.
    fn receive(&mut self, packet: &Packet, is_foreign: bool) {
        self.deliver_raw(packet);
        let fate = match packet.protocol {
            _ if !self.link.accepts(packet.to) => counter::FOREIGN,
            UDP | ICMP | ICMP6 | IGMP | TCP => counter::DELIVERED,
            _ => counter::UNKNOWN_PROTOCOL,
        };
        counters::add(packet.to, fate);
        match packet.protocol {
            UDP => self.receive_udp(packet, is_foreign),
            ICMP6 if packet.to.is_ipv6() => self.receive_long_icmp(packet, is_foreign),
            // A router wants to know from which groups traffic is wanted.
            IGMP if packet.data.first() == Some(&0x11) => self.link.report_groups(false),
            _ if !self.link.is_here(packet.to) => {}
            TCP => self.receive_tcp(packet, is_foreign),
            ICMP => self.receive_icmp(packet, is_foreign),
            _ => {}
        }
    }

    fn receive_icmp(&mut self, packet: &Packet, is_foreign: bool) {
        const ANSWER: u8 = 0;
        const UNREACHABLE: u8 = 3;
        const TOO_BIG: u8 = 4;
        const TOO_FAR: u8 = 11;
        let data = packet.data;
        if data.len() < 8 || packet::checksum(&[data]) != 0 {
            return counters::add(packet.to, counter::BAD_MESSAGES);
        }
        let kind = data[0];
        counters::add_message(packet.to, false, kind);
        if kind == ANSWER {
            self.deliver_echo(packet, data);
        }
        if matches!(kind, UNREACHABLE | TOO_FAR) {
            // After it comes the beginning of the packet that has not arrived.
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
        if kind == ECHO && self.answers_echo(packet, is_foreign) {
            let mut answer = packet.data.to_vec();
            answer[..4].fill(0);
            let sum = packet::checksum(&[&answer]);
            answer[2..4].copy_from_slice(&sum.to_be_bytes());
            let way = Way::NORMAL;
            self.link
                .send(packet.to, packet.from, ICMP, way, &[&answer]);
        }
    }

    fn receive_long_icmp(&mut self, packet: &Packet, is_foreign: bool) {
        const UNREACHABLE: u8 = 1;
        const TOO_BIG: u8 = 2;
        const TOO_FAR: u8 = 3;
        const ANSWER: u8 = 129;
        let data = packet.data;
        if !self.link.accepts(packet.to) {
            return;
        }
        if data.len() < 8 || !packet.is_intact() {
            return counters::add(packet.to, counter::BAD_MESSAGES);
        }
        counters::add_message(packet.to, false, data[0]);
        // What was sent and has not arrived, after its header.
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
            LONG_ECHO if !self.answers_echo(packet, is_foreign) => {}
            LONG_ECHO => {
                // Whoever asks a group is answered with the machine's own address.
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

    /// Does the firewall let it answer an echo?
    fn answers_echo(&mut self, packet: &Packet, is_foreign: bool) -> bool {
        !is_foreign
            || self.filter(&Traffic {
                is_outbound: false,
                program: "",
                protocol: firewall::icmp(packet.from),
                local: SocketAddr::new(packet.to, 0),
                peer: SocketAddr::new(packet.from, 0),
            })
    }

    /// The connections with that machine have to use smaller packets.
    fn shrink(&mut self, peer: IpAddr) {
        let open = self.sockets.values_mut().filter_map(Entry::tcp);
        let incoming = self.incoming.iter_mut().map(|incoming| &mut incoming.tcp);
        for tcp in open.chain(incoming).filter(|tcp| tcp.peer().ip() == peer) {
            tcp.shrink(&mut self.link);
        }
    }

    /// Gives its socket the reply to an echo. `echo` starts at its header.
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

    /// A datagram has not arrived: whoever sent it will know, if they want to. `header` is its own.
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

    /// Answers that nobody is listening on that port.
    fn refuse_datagram(&mut self, packet: &Packet) {
        const NO_PORT: [u8; 8] = [3, 3, 0, 0, 0, 0, 0, 0];
        /// What is returned of an IPv6 packet: it must fit on any network.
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

    /// `data` starts at its header (`network::ECHO`).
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

    fn receive_udp(&mut self, packet: &Packet, is_foreign: bool) {
        if packet.data.len() < 8 {
            return counters::add(packet.to, counter::BAD_DATAGRAMS);
        }
        let (from, to) = (
            packet::u16_at(packet.data, 0),
            packet::u16_at(packet.data, 2),
        );
        let length = packet::u16_at(packet.data, 4) as usize;
        // In IPv6 the checksum is mandatory.
        let summed = packet::u16_at(packet.data, 6) != 0 || packet.to.is_ipv6();
        if !(8..=packet.data.len()).contains(&length) || summed && !packet.is_intact() {
            return counters::add(packet.to, counter::BAD_DATAGRAMS);
        }
        let data = &packet.data[8..length];
        if to == dhcp::CLIENT_PORT && packet.to.is_ipv4() {
            counters::add(packet.to, counter::DATAGRAMS);
            return self.dhcp.receive(&mut self.link, data);
        }
        if !self.link.accepts(packet.to) {
            return;
        }
        if to == long_dhcp::CLIENT_PORT && packet.to.is_ipv6() {
            counters::add(packet.to, counter::DATAGRAMS);
            return self.long_dhcp.receive(&mut self.link, data);
        }
        let from = SocketAddr::new(packet.from, from);
        let local = SocketAddr::new(packet.to, to);
        let sender = self.sockets.values().find(|entry| {
            let is_udp =
                matches!(&entry.kind, Kind::Udp { class, .. } if *class == Class::Datagrams);
            !is_foreign && is_udp && entry.port == from.port() && entry.attends(from.ip())
        });
        let mut listeners = Vec::new();
        for (&id, entry) in &self.sockets {
            // Broadcasts do not reach those who only listen inside here, nor does group traffic
            // reach those who have not asked for it.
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
                // As in Windows, whoever sends it does not get to know.
                if sender.is_some_and(|sender| sender.is_apart(entry)) {
                    return counters::add(packet.to, counter::DATAGRAMS);
                }
                listeners.push(id);
            }
        }
        if listeners.is_empty() {
            counters::add(packet.to, counter::NO_PORT);
            let protocol = comun::firewall::UDP;
            if !is_foreign || self.answers_nobody(protocol, local, from) {
                self.refuse_datagram(packet);
            }
            return;
        }
        counters::add(packet.to, counter::DATAGRAMS);
        for id in listeners {
            if !is_foreign || self.lets_datagram_in(id, local, from) {
                self.entry(id).0.push(Message {
                    from,
                    to: packet.to,
                    hops: packet.hops,
                    data: Ok(data.to_vec()),
                });
            }
        }
    }

    fn receive_tcp(&mut self, packet: &Packet, is_foreign: bool) {
        counters::add(packet.to, counter::SEGMENTS);
        let Some(segment) = Segment::parse(packet.data).filter(|_| packet.is_intact()) else {
            return counters::add(packet.to, counter::BAD_SEGMENTS);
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
                let caller = self
                    .sockets
                    .values()
                    .find(|entry| matches!(&entry.kind, Kind::Tcp(tcp) if tcp.is(peer, local)));
                // As in Windows, nobody answers, and the one that calls gets tired.
                if !is_foreign
                    && caller.is_some_and(|caller| caller.is_apart(&self.sockets[&listener]))
                {
                    return;
                }
                if is_foreign {
                    if !self.sockets[&listener].may_be_called(peer.ip(), self.link.is_private()) {
                        return;
                    }
                    let program = self.entry(listener).0.program.clone();
                    let traffic = Traffic {
                        is_outbound: false,
                        program: &program,
                        protocol: comun::firewall::TCP,
                        local,
                        peer,
                    };
                    // Without an answer, it does not know that there is something here.
                    if !self.filter(&traffic) {
                        return;
                    }
                }
                let sequence = random::next() as u32;
                let mut tcp = Tcp::accept(&mut self.link, local, peer, &segment, sequence);
                tcp.hops = self.entry(listener).0.options.hops;
                let tcp = Box::new(tcp);
                self.incoming.push(Incoming { listener, tcp });
            }
            // Nor that there is nothing.
            None if is_foreign
                && segment.is_request()
                && !self.answers_nobody(comun::firewall::TCP, local, peer) => {}
            None => segment.refuse(&mut self.link, local.ip(), peer),
        }
    }

    /// Who waits for connections on that address, if it has room for more.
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

    /// Where the first connection that a socket can accept now is.
    fn arrived(&self, listener: u64) -> Option<usize> {
        self.incoming.iter().position(|incoming| {
            incoming.listener == listener && incoming.tcp.is_open() == Ok(true)
        })
    }

    /// Puts a connection that has arrived into a socket.
    fn give(&mut self, at: usize, to: u64) -> Endpoint {
        let Incoming { mut tcp, .. } = self.incoming.remove(at);
        let (local, peer) = (tcp.local(), tcp.peer());
        let entry = self.entry(to).0;
        tcp.is_told = true;
        tell(to, entry.owner, &tcp, kind::ACCEPT, 0);
        entry.port = local.port();
        entry.address = local.ip();
        entry.is_accepted = true;
        entry.kind = Kind::Tcp(tcp);
        entry.show(peer)
    }

    /// A new socket. Returns its number.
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
            program: String::new(),
            container: None,
            asked: Asked::default(),
            created: time::now(),
        };
        self.sockets.insert(id, entry);
        id
    }

    fn entry(&mut self, id: u64) -> (&mut Entry, &mut Link) {
        let entry = self.sockets.get_mut(&id);
        (entry.expect("el socket sigue abierto"), &mut self.link)
    }

    /// Does another socket of the same kind hold that port? Those of TCP and UDP are separate.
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

    /// Gives the socket a free port if it had none.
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

/// What has been read from a socket.
pub struct Received {
    pub count: usize,
    pub from: Endpoint,
    /// The message was longer.
    pub is_cut: bool,
    /// What the socket has asked to know about it, as `WSARecvMsg` gives it.
    pub control: Vec<u8>,
}

/// What is done with the sockets, without waiting: nothing if it is not possible yet.
impl Stack {
    /// Whether what it is confined to lets it. Inside this computer, it is when it arrives that it is
    /// looked at who it is for.
    fn may_reach(&self, id: u64, to: SocketAddr) -> bool {
        let container = self
            .sockets
            .get(&id)
            .and_then(|entry| entry.container.as_ref());
        let in_private = self.link.is_private();
        self.link.is_here(to.ip())
            || container.is_none_or(|container| container.may_reach(to.ip(), in_private))
    }

    fn connect(&mut self, id: u64, to: SocketAddr) -> Result<Option<()>> {
        let is_broadcast = matches!(to.ip(), IpAddr::V4(ip) if ip.is_broadcast());
        let is_nobody = to.ip().is_unspecified();
        let is_raw = match &mut self.entry(id).0.kind {
            // From now on it talks to everyone again.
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
        if matches!(self.entry(id).0.kind, Kind::Idle) && !self.may_reach(id, to) {
            return Err(Status::ACCESS_DENIED);
        }
        let is_reachable = self.link.reaches(to.ip())?;
        self.assign_port(id)?;
        // A datagram socket only says whom it will talk to: it is looked at when it does.
        if matches!(self.entry(id).0.kind, Kind::Idle) {
            self.check_outbound(id, to)?;
        }
        let (entry, link) = self.entry(id);
        match &mut entry.kind {
            Kind::Udp { .. } if !is_reachable => Ok(None),
            Kind::Udp { peer, .. } => {
                *peer = Some(to);
                Ok(Some(()))
            }
            Kind::Idle => {
                // Even if the caller does not wait, the connection goes ahead.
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
            if !self.may_reach(id, to) {
                // As in Windows, a confined program does not get to know that it is lost.
                return match class {
                    Class::Datagrams => Ok(Some(data.len())),
                    _ => Err(Status::ACCESS_DENIED),
                };
            }
            self.check_outbound(id, to)?;
            if class == Class::Datagrams {
                self.note_asked(id, to);
            }
            match class {
                Class::Echoes => self.send_echo(port, to, way, data),
                Class::Datagrams => self.link.send_udp(port, to, way, data),
                Class::Raw(protocol) => self.send_raw(id, protocol, to.ip(), data)?,
            }
            if class == Class::Datagrams {
                self.tell_datagram(id, to, kind::SEND, data.len());
            }
            return Ok(Some(data.len()));
        }
        let (entry, link) = self.entry(id);
        match &mut entry.kind {
            Kind::Tcp(tcp) if tcp.can_send() => {
                let sequence = tcp.sequences()[0];
                let count = tcp.write(link, data)?;
                if count > 0 {
                    tell_part(id, entry.owner, tcp, kind::SEND, count, sequence);
                }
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
                let sequence = tcp.sequences()[1];
                let (count, peer) = (tcp.read(link, target, peek)?, tcp.peer());
                if let Some(count) = count.filter(|&count| count > 0 && !peek) {
                    tell_part(id, entry.owner, tcp, kind::RECEIVE, count, sequence);
                }
                Ok(count.map(|count| Received {
                    count,
                    from: entry.show(peer),
                    is_cut: false,
                    control: Vec::new(),
                }))
            }
            Kind::Udp { queue, class, .. } => {
                let is_datagram = *class == Class::Datagrams;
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
                let shown = entry.show(from);
                if is_datagram && !peek {
                    self.tell_datagram(id, from, kind::RECEIVE, count);
                }
                Ok(Some(Received {
                    count,
                    from: shown,
                    is_cut,
                    control,
                }))
            }
        }
    }
}

/// Tells the traces what a connection does.
fn tell(id: u64, owner: u64, tcp: &Tcp, kind: u8, size: usize) {
    tell_part(id, owner, tcp, kind, size, 0);
}

fn tell_part(id: u64, owner: u64, tcp: &Tcp, kind: u8, size: usize, sequence: u32) {
    let line = system::Line {
        id,
        owner,
        local: tcp.local(),
        peer: tcp.peer(),
    };
    system::network(&line, false, kind, size, sequence);
}

impl Stack {
    fn tell_datagram(&mut self, id: u64, peer: SocketAddr, kind: u8, size: usize) {
        let entry = self.entry(id).0;
        // If it does not have an address in particular, of the same family as the other one.
        let address = match (entry.address.to_canonical(), peer.ip()) {
            (own, other) if own.is_ipv4() == other.is_ipv4() => own,
            (_, IpAddr::V4(_)) => Ipv4Addr::UNSPECIFIED.into(),
            (_, IpAddr::V6(_)) => Ipv6Addr::UNSPECIFIED.into(),
        };
        let line = system::Line {
            id,
            owner: entry.owner,
            local: SocketAddr::new(address, entry.port),
            peer,
        };
        system::network(&line, true, kind, size, 0);
    }
}

/// Marks the connections whose program has already closed them.
const ORPHAN: u64 = 1 << 63;

/// Repeats the operation until it gives a result, there is an error or the timeout expires
/// (`TIMEOUT`; a connection that does not respond gives `IO_TIMEOUT`).
fn wait<T>(
    thread: &UserThread,
    until: Option<u64>,
    mut attempt: impl FnMut(&mut Stack) -> Result<Option<T>>,
) -> Result<T> {
    loop {
        let seen = {
            let mut stack = STACK.lock();
            let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
            // It may have arrived already, without waiting for the next tick.
            stack.poll();
            let seen = ACTIVITY.load(Ordering::Relaxed);
            let outcome = attempt(stack);
            // What it has sent may be for this very machine.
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

/// Network configuration. If there is none yet, it waits for it until that tick, and then says what
/// there is, and that it is not everything.
pub fn information(
    thread: &UserThread,
    until: Option<u64>,
) -> Result<(NetworkInformation, Status)> {
    let mut last = None;
    let found = wait(thread, until, |stack| {
        let (now, is_ready) = stack.information()?;
        // Before knowing what has been chosen for it, nothing is said.
        last = (!stack.is_held).then_some(now);
        Ok(is_ready.then_some(now))
    });
    match (found, last) {
        (Ok(found), _) => Ok((found, Status::SUCCESS)),
        (Err(Status::TIMEOUT), Some(last)) => Ok((last, Status::TIMEOUT)),
        (Err(status), _) => Err(status),
    }
}

impl Stack {
    /// What there is now, and whether it is everything that is expected.
    fn information(&self) -> Result<(NetworkInformation, bool)> {
        let config = self.link.config;
        let nic = self.link.nic.as_ref().ok_or(Status::NETWORK_UNREACHABLE)?;
        let long = self.link.discovery.information();
        // There are networks on which only IPv6 addresses are handed out.
        let has_address = config.is_ready() || long.addresses[0].length != 0;
        let is_idle = self.is_idle(&**nic);
        let is_ready = (has_address || is_idle) && !self.is_held;
        let states = [
            (network::IS_WIRELESS, nic.is_wireless()),
            (network::IS_DOWN, !nic.is_up()),
            (network::IS_PRIVATE, self.link.place.is_private),
            (network::IS_RECOGNIZED, self.link.place.is_recognized),
        ];
        let states = states.into_iter().filter(|(_, is_so)| *is_so);
        let [dns, other_dns] = config.dns.map(|one| one.octets());
        let information = NetworkInformation {
            address: config.address.octets(),
            mask: config.mask.octets(),
            gateway: config.gateway.octets(),
            dns,
            mac: nic.mac(),
            flags: states.fold(0, |all, (flag, _)| all | flag),
            traffic: nic.traffic(),
            long,
            other_dns,
            changes: self.changes,
            leases: self.dhcp.leases,
            router: self.link.place.router,
            reserved: 0,
            settings: self.link.settings,
            neighbors: self.link.known_neighbors(),
            routes: self.link.known_routes(),
        };
        Ok((information, is_ready))
    }
}

impl Stack {
    /// While it is off, or out of every network, there is nothing to wait for.
    fn is_idle(&self, nic: &dyn Nic) -> bool {
        let may_have_cable = self.negotiates_until != 0 && Owner::Kernel.has(nic);
        self.link.is_off() || !nic.is_up() && !may_have_cable
    }

    /// Whether nothing is left to find out about the network. What it keeps in memory has then
    /// stopped growing, if no program uses it.
    fn is_configured(&self) -> bool {
        let Some(nic) = &self.link.nic else {
            return true;
        };
        let is_idle = self.is_idle(&**nic);
        let is_asking = self.link.wants_dhcp() && self.dhcp.is_asking()
            || self.link.discovery.is_asking()
            || self.long_dhcp.is_asking();
        is_idle || !is_asking
    }
}

/// Waits until nothing is left to find out about the network, or until that tick. Returns whether
/// it has got there.
pub fn wait_until_configured(until: u64) -> bool {
    loop {
        let seen = ACTIVITY.load(Ordering::Relaxed);
        if STACK.lock().as_ref().is_none_or(Stack::is_configured) {
            return true;
        }
        let now = ticks();
        if now >= until {
            return false;
        }
        // Nobody notifies that a router has not answered in time.
        let next = until.min(now + REST);
        scheduler::block(WaitFor::Key(activity_key()), Some(next), || {
            ACTIVITY.load(Ordering::Relaxed) == seen
        });
    }
}

/// Another card has been found. False if it is not wanted, because there was already one.
pub fn attach(nic: Box<dyn Nic>) -> bool {
    let mut stack = STACK.lock();
    stack.as_mut().is_some_and(|stack| stack.add_card(nic))
}

/// Who attends to a card.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Wireless,
    Driver,
    /// One with a cable that windrost drives itself.
    Kernel,
}

impl Owner {
    fn has(self, nic: &dyn Nic) -> bool {
        match self {
            Self::Wireless => nic.is_wireless(),
            Self::Driver => nic.is_of_driver(),
            Self::Kernel => nic.device().is_some(),
        }
    }
}

impl Stack {
    /// There can be a wireless one and another one with a cable.
    fn add_card(&mut self, nic: Box<dyn Nic>) -> bool {
        let Some(now) = &self.link.nic else {
            self.link.nic = Some(nic);
            return true;
        };
        if now.is_wireless() == nic.is_wireless() || self.spare.is_some() {
            return false;
        }
        self.spare = Some(nic);
        self.choose_card();
        true
    }

    /// The cable goes first, if there is one. True if the card is now another one.
    fn choose_card(&mut self) -> bool {
        let Some(other) = &self.spare else {
            return false;
        };
        let changes = self.link.nic.as_ref().is_none_or(|now| {
            let cable = if now.is_wireless() { other } else { now };
            cable.is_up() == now.is_wireless()
        });
        if changes {
            core::mem::swap(&mut self.link.nic, &mut self.spare);
        }
        changes
    }

    /// The card with a cable that the kernel drives, whether or not it is the one that is used.
    fn own_card(&self) -> Option<&dyn Nic> {
        let mut all = self.link.nic.iter().chain(&self.spare);
        let own = all.find(|nic| Owner::Kernel.has(&***nic));
        own.map(|nic| &**nic)
    }

    fn card_without_cable(&self) -> Option<u32> {
        let card = self.own_card().filter(|nic| !nic.is_up())?;
        card.device().map(|device| device.number())
    }

    /// Notices when the cable is plugged in or out.
    fn look_at_cable(&mut self) {
        let has_cable = self.own_card().map(|nic| nic.is_up());
        if self.negotiates_until != 0
            && (has_cable != Some(false) || ticks() >= self.negotiates_until)
        {
            self.negotiates_until = 0;
            // Whoever waits for the network no longer has to, if there is no cable.
            notify();
        }
        if has_cable != self.had_cable {
            self.had_cable = has_cable;
            if let Some(is_up) = has_cable {
                self.link_changed(Owner::Kernel, is_up);
            }
        }
    }

    /// Everything is found out again.
    fn start_again(&mut self, is_up: bool) {
        self.link.forget_neighbors();
        self.link.discovery = discovery::Discovery::new();
        self.long_dhcp = LongDhcp::new();
        self.dhcp.restart(&mut self.link);
        if is_up {
            discovery::choose(&mut self.link);
        }
        self.look_at_addresses();
        // It may have the same router and not be the same one.
        self.link.place = packet::Place::NONE;
        self.cut_forbidden();
        self.settle(true);
    }

    fn link_changed(&mut self, owner: Owner, is_up: bool) {
        let is_another = self.choose_card();
        let Some(nic) = &self.link.nic else {
            return;
        };
        if is_another {
            let is_up = nic.is_up();
            self.start_again(is_up);
        } else if owner.has(&**nic) {
            self.start_again(is_up);
        }
    }

    fn remove_card(&mut self, owner: Owner) -> Option<Box<dyn Nic>> {
        let gone = self.spare.take_if(|nic| owner.has(&**nic));
        if gone.is_some() {
            return gone;
        }
        self.link_changed(owner, false);
        let gone = self.spare.take_if(|nic| owner.has(&**nic));
        if gone.is_some() {
            return gone;
        }
        let gone = self.link.nic.take_if(|nic| owner.has(&**nic))?;
        if self.choose_card() {
            let is_up = self.link.nic.as_ref().is_some_and(|nic| nic.is_up());
            self.start_again(is_up);
        } else {
            self.settle(true);
        }
        Some(gone)
    }
}

/// The card has come into a network, or has left it.
pub fn link_changed(owner: Owner, is_up: bool) {
    if let Some(stack) = &mut *STACK.lock() {
        stack.link_changed(owner, is_up);
    }
}

/// The card is no longer there.
pub fn detach(owner: Owner) {
    if let Some(stack) = &mut *STACK.lock() {
        stack.remove_card(owner);
    }
}

/// Leaves the card still until `choose` or `go_on`.
pub fn hold() {
    if let Some(stack) = &mut *STACK.lock() {
        stack.is_held = true;
    }
}

/// Nobody has chosen anything: everything is asked of the network.
pub fn go_on() {
    if let Some(stack) = &mut *STACK.lock() {
        stack.is_held = false;
    }
}

/// Uses what someone has chosen for the card, if it makes sense.
pub fn choose(settings: NetworkSettings) -> Result {
    let address = Ipv4Addr::from(settings.address);
    let mask = u32::from_be_bytes(settings.mask);
    let is_unusable = |one: Ipv4Addr| one.is_loopback() || one.is_multicast() || one.is_broadcast();
    let is_mask = mask != 0 && mask.leading_ones() + mask.trailing_zeros() == 32;
    if !address.is_unspecified() && (is_unusable(address) || !is_mask) {
        return Err(Status::INVALID_PARAMETER);
    }
    let long = Ipv6Addr::from(settings.long_address);
    let is_unusable = long.is_loopback() || long.is_multicast() || long.is_unicast_link_local();
    let is_length = (1..=128).contains(&settings.long_length);
    if !long.is_unspecified() && (is_unusable || !is_length) {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut stack = STACK.lock();
    let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
    stack.choose(settings);
    Ok(())
}

/// Says of which kind the network is.
pub fn recognize(category: &Category) -> Result {
    let mut stack = STACK.lock();
    let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
    stack.recognize(category)
}

/// Whether this computer is in a private network, and not in a public one.
pub fn is_private() -> bool {
    let stack = STACK.lock();
    stack.as_ref().is_some_and(|stack| stack.link.is_private())
}

/// Adds, removes or changes a route: the operation is one of `network`.
pub fn change_routes(operation: u32, route: &StaticRoute) -> Result {
    let mut stack = STACK.lock();
    let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
    let link = &mut stack.link;
    match operation {
        network::ADD_ROUTE => link.add_route(route, false),
        network::KEEP_ROUTE => link.add_route(route, true),
        network::REMOVE_ROUTE => link.remove_route(route),
        _ => link.change_route(route),
    }?;
    // Whoever is waiting for a change in the network also wants to know this.
    stack.changes = stack.changes.wrapping_add(1);
    stack.look_at_addresses();
    stack.settle(true);
    Ok(())
}

/// Asks the DHCP server again, or gives back the address it had given.
pub fn renew(is_release: bool) -> Result {
    let mut stack = STACK.lock();
    let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
    if !stack.link.wants_dhcp() {
        return Err(Status::INVALID_PARAMETER);
    }
    match is_release {
        true => stack.dhcp.release(&mut stack.link),
        false => stack.dhcp.renew(),
    }
    let news = stack.look_at_addresses();
    stack.settle(news);
    Ok(())
}

/// The TCP connections and the UDP ports in use, and whose they are.
pub fn connections() -> Vec<ConnectionInformation> {
    // Those of `MIB_TCP_STATE` when waiting for anyone and when they have not answered yet.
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
        // Whoever listens on both versions appears in both lists.
        if entry.family == Family::Both && address.is_unspecified() {
            found.push(one(Ipv4Addr::UNSPECIFIED.into()));
        }
    }
    found
}

impl Socket {
    pub fn open(kind: u32, owner: &Process) -> Result<Self> {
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
        let id = stack.add(kind, family, owner.id);
        let entry = stack.entry(id).0;
        entry.program = owner.path.clone();
        entry.container = security::container();
        Ok(Self::with(id))
    }

    fn with(id: u64) -> Self {
        Self {
            id,
            link: port::Link::new(),
        }
    }

    /// Whether whoever opened it was confined.
    pub fn is_confined(&self) -> bool {
        let mut stack = STACK.lock();
        let stack = stack.as_mut();
        stack.is_some_and(|stack| stack.entry(self.id).0.container.is_some())
    }

    /// Chooses its own address and port; with zero, any port.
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

    /// From now on it waits for connections, and keeps up to `most` without accepting.
    pub fn listen(&self, most: usize) -> Result {
        const LIMIT: usize = 200;
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let entry = stack.entry(self.id).0;
        match entry.kind {
            // The port has to be chosen first.
            Kind::Idle | Kind::Listening(_) if entry.port != 0 => {
                entry.kind = Kind::Listening(most.clamp(1, LIMIT));
                Ok(())
            }
            Kind::Tcp(_) | Kind::Waiting(_) => Err(Status::CONNECTION_ACTIVE),
            _ => Err(Status::INVALID_PARAMETER),
        }
    }

    /// Waits for a connection. Returns its socket and whom it is with.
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
            let container = stack.entry(self.id).0.container.clone();
            let entry = stack.entry(id).0;
            (entry.program, entry.container) = (thread.process.path.clone(), container);
            let peer = stack.give(at, id);
            Ok(Some((Self::with(id), peer)))
        })
    }

    /// In UDP it only sets whom to talk to. In TCP it waits for an answer; if the timeout expires,
    /// the connection keeps being attempted and it is possible to wait again.
    pub fn connect(&self, thread: &UserThread, to: SocketAddr, until: Option<u64>) -> Result {
        wait(thread, until, |stack| stack.connect(self.id, clean(to)))
    }

    /// Sends at least one byte and returns how many it has accepted.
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

    /// Waits for something to arrive. In UDP whatever does not fit of a message is lost, and this
    /// is reported.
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

    /// Announces that nothing else will be sent.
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

    /// Makes an IPv6 one valid for IPv4 too, or no longer valid. It has to be said before giving it
    /// a port.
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

    /// Receive what is sent to a group, or stop doing so.
    pub fn set_group(&self, group: IpAddr, is_member: bool) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        let (entry, link) = stack.entry(self.id);
        let is_echo = matches!(&entry.kind, Kind::Udp { class, .. } if *class == Class::Echoes);
        let is_udp = matches!(entry.kind, Kind::Udp { .. }) && !is_echo;
        if !is_udp || !group.is_multicast() || !entry.admits(group) {
            return Err(Status::INVALID_PARAMETER);
        }
        // The same one twice, or leaving one that has not been joined.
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

impl Socket {
    pub fn via(&self) -> afd::Via {
        afd::Via::Socket(self.id)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let mut stack = STACK.lock();
        let Some(stack) = stack.as_mut() else {
            return;
        };
        stack.cancel_operations(|operation| operation.socket() == self.id);
        stack.close_polls(self.via());
        if let Some(mut entry) = stack.sockets.remove(&self.id) {
            for group in core::mem::take(&mut entry.groups) {
                stack.link.leave(group);
            }
            stack.mind_watchers();
            // An open connection stays until it finishes saying goodbye.
            let owner = entry.owner;
            if let Kind::Tcp(tcp) = &mut entry.kind {
                if tcp.is_told {
                    tell(self.id, owner, tcp, kind::DISCONNECT, 0);
                }
                tcp.abandon(&mut stack.link);
                if !tcp.is_over() {
                    stack.sockets.insert(self.id | ORPHAN, entry);
                }
            }
        }
        // Those that nobody has got to accept are cut.
        for mut incoming in stack.incoming.extract_if(.., |one| one.listener == self.id) {
            incoming.tcp.reset(&mut stack.link);
        }
        // Whoever was waiting on it learns that it is gone.
        stack.settle(true);
    }
}
