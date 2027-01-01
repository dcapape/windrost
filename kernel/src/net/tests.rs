//! IPv6 tests between two fake machines, which share a cable that is also fake: the network of a
//! virtual machine does not always have it.

use super::cabled::{self, Cabled};
use super::packet::{ETHERTYPE_LONG, ICMP6, Link, Mac, Nic, Packet, UDP};
use super::{Class, Entry, Family, Kind, Owner, Stack, discovery, fragments, packet};
use crate::arch::{lines, pci};
use crate::println;
use crate::scheduler::{self, TICKS_PER_SECOND, ticks};
use crate::security::Container;
use crate::sync::Mutex;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::access;
use comun::nt::{Category, Endpoint, NetworkSettings, StaticRoute, Status, Traffic, network};
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// The frames that a card has sent and those that have reached it.
#[derive(Default)]
struct Wire {
    sent: Vec<Vec<u8>>,
    received: VecDeque<Vec<u8>>,
}

struct Fake {
    mac: Mac,
    wire: Arc<Mutex<Wire>>,
}

impl Nic for Fake {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn traffic(&self) -> Traffic {
        Traffic::default()
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        match self.wire.lock().received.pop_front() {
            Some(frame) => *target = frame,
            None => return false,
        }
        true
    }

    fn send(&mut self, frame: &[u8]) {
        self.wire.lock().sent.push(frame.to_vec());
    }
}

struct Computer {
    stack: Stack,
    wire: Arc<Mutex<Wire>>,
}

impl Computer {
    fn new(last: u8) -> Self {
        let wire = Arc::new(Mutex::new(Wire::default()));
        let mac = [2, 0, 0, 0, 0, last];
        let nic = Fake {
            mac,
            wire: wire.clone(),
        };
        Self {
            stack: Stack::new(Some(Box::new(nic))),
            wire,
        }
    }

    fn local(&self) -> Ipv6Addr {
        self.stack.link.discovery.information().local.into()
    }

    fn open(&mut self, kind: Kind, port: u16) -> u64 {
        let id = self.stack.add(kind, Family::Long, 1);
        self.stack.entry(id).0.port = port;
        id
    }

    fn read(&mut self, id: u64, most: usize) -> Option<(Vec<u8>, Endpoint)> {
        let mut data = alloc::vec![0; most];
        let received = self.stack.receive_into(id, &mut data, false).unwrap()?;
        data.truncate(received.count);
        Some((data, received.from))
    }
}

/// Carries the frames of each one to the others. Returns all of them.
fn carry(computers: &mut [&mut Computer]) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for from in 0..computers.len() {
        let sent = core::mem::take(&mut computers[from].wire.lock().sent);
        for (to, computer) in computers.iter().enumerate() {
            if to != from {
                computer.wire.lock().received.extend(sent.iter().cloned());
            }
        }
        all.extend(sent);
    }
    for computer in computers {
        computer.stack.poll();
    }
    all
}

/// Lets them run until something happens. Returns what has gone over the cable.
fn run(
    computers: &mut [&mut Computer],
    mut is_done: impl FnMut(&mut [&mut Computer]) -> bool,
) -> Vec<Vec<u8>> {
    let end = ticks() + 10 * TICKS_PER_SECOND;
    let mut all = Vec::new();
    loop {
        all.extend(carry(computers));
        if is_done(computers) {
            return all;
        }
        assert!(ticks() < end, "no ha pasado lo que se esperaba");
        scheduler::sleep_ms(1);
    }
}

fn sees(class: Class) -> Kind {
    Kind::Udp {
        peer: None,
        queue: VecDeque::new(),
        class,
    }
}

fn datagrams(echo: bool) -> Kind {
    sees(match echo {
        true => Class::Echoes,
        false => Class::Datagrams,
    })
}

const ROUTER_MAC: Mac = [2, 0, 0, 0, 0, 0xFE];
const ROUTER: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1);
const ALL: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 1);
const PREFIX: Ipv6Addr = Ipv6Addr::new(0x2001, 0xDB8, 1, 0, 0, 0, 0, 0);
const NAMES: Ipv6Addr = Ipv6Addr::new(0x2001, 0xDB8, 1, 0, 0, 0, 0, 0x53);
const FAR: Ipv6Addr = Ipv6Addr::new(0x2001, 0xDB8, 9, 0, 0, 0, 0, 1);

/// An ICMP message sent by the router.
fn from_router(to: Ipv6Addr, kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let message = discovery::message(ROUTER.into(), to.into(), kind, 0, parts);
    let mut frame = [&[0x33, 0x33, 0, 0, 0, 1][..], &ROUTER_MAC].concat();
    frame.extend(ETHERTYPE_LONG.to_be_bytes());
    frame.extend([0x60, 0, 0, 0]);
    frame.extend((message.len() as u16).to_be_bytes());
    frame.extend([ICMP6, 255]);
    frame.extend(ROUTER.octets());
    frame.extend(to.octets());
    frame.extend(message);
    frame
}

/// What it advertises: how long it is of use, its network and whom to ask for names.
fn advertisement(lifetime: u16) -> Vec<u8> {
    let seconds = 7200u32.to_be_bytes();
    let head = [&[64, 0][..], &lifetime.to_be_bytes(), &[0; 8]].concat();
    let mac = [&[1, 1][..], &ROUTER_MAC].concat();
    let prefix = [
        &[3, 4, 64, 0xC0][..],
        &seconds,
        &seconds,
        &[0; 4],
        &PREFIX.octets(),
    ];
    let names = [&[25, 3, 0, 0][..], &seconds, &NAMES.octets()].concat();
    from_router(ALL, 134, &[&head, &mac, &prefix.concat(), &names])
}

/// What a DHCPv6 server replies to a message, with an address or only the names.
fn from_server(asked: &[u8], kind: u8, lease: Option<(Ipv6Addr, u32)>) -> Vec<u8> {
    let option = |kind: u16, data: &[u8]| {
        let length = (data.len() as u16).to_be_bytes();
        [&kind.to_be_bytes()[..], &length, data].concat()
    };
    let mut message = [&[kind], &asked[1..4]].concat();
    // Who asks is the first option of what it has sent.
    let client = 4 + 4 + packet::u16_at(asked, 6) as usize;
    message.extend_from_slice(&asked[4..client]);
    message.extend(option(2, b"servidor"));
    if let Some((address, seconds)) = lease {
        let seconds = seconds.to_be_bytes();
        let one = option(5, &[&address.octets()[..], &seconds, &seconds].concat());
        message.extend(option(3, &[&[0, 0, 0, 1][..], &[0; 8], &one].concat()));
    }
    message.extend(option(23, &NAMES.octets()));
    message
}

/// A machine that the router tells to ask a server.
pub fn long_dhcp() {
    const GIVEN: Ipv6Addr = Ipv6Addr::new(0x2001, 0xDB8, 1, 0, 0, 0, 0x77, 0x77);
    // With an address, which has to be extended soon, and only the names.
    for (flags, is_managed) in [(0x80, true), (0x40, false)] {
        let mut a = Computer::new(5);
        let mut server = Computer::new(6);
        let id = server.open(datagrams(false), 547);
        let servers: IpAddr = "ff02::1:2".parse::<Ipv6Addr>().unwrap().into();
        server.stack.entry(id).0.groups.push(servers);
        server.stack.link.join(servers);
        run(&mut [&mut a, &mut server], |all| {
            all.iter().all(|one| !one.local().is_unspecified())
        });
        let head = [&[64, flags][..], &1800u16.to_be_bytes(), &[0; 8]].concat();
        let router = from_router(ALL, 134, &[&head]);
        a.wire.lock().received.push_back(router);
        let mut asked = Vec::new();
        run(&mut [&mut a, &mut server], |all| {
            if let Some((message, from)) = all[1].read(id, 1000) {
                let (kind, lease) = (message[0], is_managed.then_some((GIVEN, 4)));
                asked.push(kind);
                let answer = from_server(&message, if kind == 1 { 2 } else { 7 }, lease);
                let to = SocketAddr::new(from.ip(), from.port);
                let sent = all[1].stack.send(id, &answer, Some(to));
                assert_eq!(sent, Ok(Some(answer.len())));
            }
            let found = all[0].stack.link.discovery.information();
            let has_address = Ipv6Addr::from(found.addresses[0].address) == GIVEN;
            // The address is extended halfway through its lifetime.
            let is_long = asked.len() > 2 || !is_managed;
            Ipv6Addr::from(found.dns) == NAMES && has_address == is_managed && is_long
        });
        match is_managed {
            true => assert_eq!(asked[..3], [1, 3, 5]),
            false => assert_eq!(asked, [11]),
        }
    }
}

/// Packets that are split and joined, of both versions.
pub fn pieces() {
    let body: Vec<u8> = (0..5000u32).map(|at| (at * 13 / 5) as u8).collect();
    let mut short = [0x45, 0, 0, 0, 0x12, 0x34, 0, 0, 64, UDP, 0, 0].to_vec();
    short.extend([10, 0, 0, 1, 10, 0, 0, 2]);
    short.extend(&body);
    let length = (short.len() as u16).to_be_bytes();
    short[2..4].copy_from_slice(&length);
    fragments::seal(&mut short, 20);
    let mut long = [&[0x60, 0, 0, 0][..], &5000u16.to_be_bytes(), &[UDP, 64]].concat();
    long.extend(ROUTER.octets());
    long.extend(FAR.octets());
    long.extend(&body);
    for packet in [short, long] {
        fragments::check(&packet, 1500);
        fragments::check(&packet, 1280);
    }
}

pub fn long_addresses() {
    let (mut a, mut b) = (Computer::new(1), Computer::new(2));
    let none = Err(Status::NETWORK_UNREACHABLE);

    // At first nothing is known. Each one takes its address and looks for a router.
    a.stack.poll();
    assert!(a.local().is_unspecified());
    assert_eq!(a.stack.link.reaches(FAR.into()), Ok(false));
    let ready = |all: &mut [&mut Computer]| all.iter().all(|one| !one.local().is_unspecified());
    let seen = run(&mut [&mut a, &mut b], ready);
    let expected: Ipv6Addr = "fe80::ff:fe00:2".parse().unwrap();
    assert_eq!(b.local(), expected);
    let kinds: Vec<u8> = seen
        .iter()
        .filter_map(|frame| Packet::parse(&frame[14..]))
        .filter(|packet| packet.protocol == ICMP6 && packet.is_intact())
        .map(|packet| packet.data[0])
        .collect();
    assert!(kinds.contains(&135) && kinds.contains(&143), "{kinds:?}");

    // A third one with the physical address of the first cannot take its address.
    let mut copy = Computer::new(1);
    let end = ticks() + TICKS_PER_SECOND * 3 / 2;
    run(&mut [&mut a, &mut copy], |_| ticks() >= end);
    assert!(copy.local().is_unspecified() && !a.local().is_unspecified());

    talk(&mut a, &mut b);

    // Without a router there is no way out of the network, and this is known soon.
    run(&mut [&mut a, &mut b], |all| {
        all[0].stack.link.reaches(FAR.into()) == none
    });

    // One appears: with its network they each make an address, and outside traffic goes through it.
    for one in [&a, &b] {
        one.wire.lock().received.push_back(advertisement(1800));
    }
    run(&mut [&mut a, &mut b], |all| {
        let ready = |one: &&mut Computer| one.stack.link.reaches(FAR.into()) == Ok(true);
        all.iter().all(ready)
    });
    let found = a.stack.link.discovery.information();
    let own: Ipv6Addr = "2001:db8:1::ff:fe00:1".parse().unwrap();
    assert_eq!(Ipv6Addr::from(found.addresses[0].address), own);
    assert_eq!(found.addresses[0].length, 64);
    assert_eq!(Ipv6Addr::from(found.gateway), ROUTER);
    assert_eq!(Ipv6Addr::from(found.dns), NAMES);
    let id = a.open(datagrams(false), 6000);
    let to = SocketAddr::new(FAR.into(), 53);
    assert_eq!(a.stack.send(id, b"lejos", Some(to)), Ok(Some(5)));
    let sent = carry(&mut [&mut a, &mut b]);
    let frame = sent.last().unwrap();
    let packet = Packet::parse(&frame[14..]).unwrap();
    assert_eq!((&frame[..6], packet.protocol), (&ROUTER_MAC[..], UDP));
    assert_eq!((packet.from, packet.to), (own.into(), FAR.into()));

    // It says goodbye, and there is no way out any more.
    for one in [&a, &b] {
        one.wire.lock().received.push_back(advertisement(0));
    }
    carry(&mut [&mut a, &mut b]);
    assert_eq!(a.stack.link.reaches(FAR.into()), none);
}

/// Two machines whose addresses someone has chosen, and a DHCP server.
pub fn chosen() {
    const LONG: Ipv6Addr = Ipv6Addr::new(0x2001, 0xDB8, 5, 0, 0, 0, 0, 0);
    let settings = |last: u8| NetworkSettings {
        address: [10, 1, 0, last],
        mask: [255, 255, 255, 0],
        dns: [[1, 1, 1, 1], [8, 8, 8, 8]],
        long_address: (LONG | Ipv6Addr::from_bits(last as u128)).octets(),
        long_length: 64,
        long_dns: [NAMES.octets(), [0; 16]],
        ..NetworkSettings::NONE
    };
    let (mut a, mut b) = (Computer::new(7), Computer::new(8));
    a.stack.choose(settings(1));
    b.stack.choose(settings(2));
    let short = |last| IpAddr::from([10, 1, 0, last]);
    let long = |last: u128| IpAddr::from(LONG | Ipv6Addr::from_bits(last));
    let seen = run(&mut [&mut a, &mut b], |all| {
        all[0].stack.link.is_here(long(1)) && all[1].stack.link.is_here(long(2))
    });
    // Nobody asks for an address any more.
    let asks = |frame: &Vec<u8>| {
        let packet = Packet::parse(&frame[14..]).filter(|packet| packet.protocol == UDP);
        packet.is_some_and(|packet| packet::u16_at(packet.data, 2) == 67)
    };
    assert!(!seen.iter().any(asks));
    let found = a.stack.link.discovery.information();
    assert_eq!(Ipv6Addr::from(found.dns), NAMES);

    assert_eq!(a.stack.link.reaches(FAR.into()), Ok(false));

    // They talk with both versions, and the connection ends when the address goes away.
    let mut open = Vec::new();
    for (family, to) in [(Family::Short, short(2)), (Family::Long, long(2))] {
        let listener = b.stack.add(Kind::Listening(4), family, 1);
        b.stack.entry(listener).0.port = 80;
        let id = a.stack.add(Kind::Idle, family, 1);
        a.stack.entry(id).0.port = 5003;
        let to = SocketAddr::new(to, 80);
        run(&mut [&mut a, &mut b], |all| {
            all[0].stack.connect(id, to) == Ok(Some(()))
        });
        open.push(id);
    }
    a.stack.choose(settings(3));
    for id in open {
        let tcp = a.stack.entry(id).0.tcp().unwrap();
        assert_eq!(tcp.is_open(), Err(Status::CONNECTION_ABORTED));
    }
    run(&mut [&mut a, &mut b], |all| {
        all[0].stack.link.is_here(long(3))
    });
    assert!(!a.stack.link.is_here(long(1)) && !a.stack.link.is_here(short(1)));

    // Switched off, it neither sends nor receives.
    let off = NetworkSettings {
        is_off: 1,
        ..NetworkSettings::NONE
    };
    a.stack.choose(off);
    a.wire.lock().sent.clear();
    let end = ticks() + TICKS_PER_SECOND;
    let seen = run(&mut [&mut a], |_| ticks() >= end);
    assert!(seen.is_empty());
    let none = Err(Status::NETWORK_UNREACHABLE);
    assert_eq!(a.stack.link.reaches(short(2)), none);

    // On again, it asks for everything, except whom to ask for names.
    a.stack.choose(NetworkSettings {
        dns: [[9, 9, 9, 9], [0; 4]],
        ..NetworkSettings::NONE
    });
    let server = b.stack.add(datagrams(false), Family::Short, 1);
    b.stack.entry(server).0.port = 67;
    let mut asked = Vec::new();
    let mut answer = |all: &mut [&mut Computer], given: [u8; 4]| {
        let Some((message, _)) = all[1].read(server, 1000) else {
            return;
        };
        let kind = message[242];
        asked.push(kind);
        let answer = match kind {
            1 => 2,
            3 => 5,
            _ => return,
        };
        let mut data = message[..240].to_vec();
        data[0] = 2;
        data[16..20].copy_from_slice(&given);
        data.extend([53, 1, answer, 54, 4, 10, 1, 0, 2, 1, 4, 255, 255, 255, 0]);
        data.extend([3, 4, 10, 1, 0, 2, 6, 8, 1, 1, 1, 1, 8, 8, 8, 8, 255]);
        let to = SocketAddr::new(Ipv4Addr::BROADCAST.into(), 68);
        assert!(all[1].stack.send(server, &data, Some(to)).is_ok());
    };
    run(&mut [&mut a, &mut b], |all| {
        answer(all, [10, 1, 0, 50]);
        all[0].stack.link.is_here(short(50))
    });
    let names = [[9, 9, 9, 9].into(), Ipv4Addr::UNSPECIFIED];
    assert_eq!(a.stack.link.config.dns, names);
    a.stack.choose(NetworkSettings::NONE);
    let names = [[1, 1, 1, 1], [8, 8, 8, 8]].map(Ipv4Addr::from);
    assert_eq!(a.stack.link.config.dns, names);
    assert!(a.stack.link.is_here(short(50)));

    // It asks again when told to, and gives the address back.
    a.stack.dhcp.renew();
    run(&mut [&mut a, &mut b], |all| {
        answer(all, [10, 1, 0, 51]);
        all[0].stack.link.is_here(short(51))
    });
    assert_eq!(a.stack.dhcp.leases, 2);
    let (dhcp, link) = (&mut a.stack.dhcp, &mut a.stack.link);
    dhcp.release(link);
    let end = ticks() + 3 * TICKS_PER_SECOND;
    run(&mut [&mut a, &mut b], |all| {
        answer(all, [10, 1, 0, 52]);
        ticks() >= end
    });
    assert!(!a.stack.link.config.is_ready());
    assert_eq!(asked, [1, 3, 3, 7]);
}

/// Echoes, UDP and TCP between the two.
fn talk(a: &mut Computer, b: &mut Computer) {
    let there: IpAddr = b.local().into();
    let id = a.open(datagrams(true), 77);
    let to = SocketAddr::new(there, 5);
    let sent = a.stack.send(id, &[64, 0, 0, 0, 1, 2, 3], Some(to));
    assert_eq!(sent, Ok(Some(7)));
    let mut answer = None;
    run(&mut [&mut *a, &mut *b], |all| {
        answer = all[0].read(id, 100);
        answer.is_some()
    });
    let (data, from) = answer.unwrap();
    assert_eq!((data[0], &data[4..]), (129, &[1, 2, 3][..]));
    assert_eq!(
        (from.ip(), from.port, from.scope),
        (there, 5, network::CARD)
    );

    // A datagram to its address and another to a group it is in.
    let group: IpAddr = "ff02::1234".parse::<Ipv6Addr>().unwrap().into();
    let (one, two) = (
        a.open(datagrams(false), 5000),
        b.open(datagrams(false), 5001),
    );
    b.stack.entry(two).0.groups.push(group);
    b.stack.link.join(group);
    for to in [there, group] {
        let to = SocketAddr::new(to, 5001);
        assert_eq!(a.stack.send(one, b"hola", Some(to)), Ok(Some(4)));
        let mut answer = None;
        run(&mut [&mut *a, &mut *b], |all| {
            answer = all[1].read(two, 100);
            answer.is_some()
        });
        let (data, from) = answer.unwrap();
        assert_eq!((&data[..], from.port), (&b"hola"[..], 5000));
        assert_eq!(from.ip(), IpAddr::from(a.local()));
    }

    // One that does not fit in a frame is split, and one that cannot be split does not go out.
    let to = SocketAddr::new(there, 5001);
    let long: Vec<u8> = (0..60_000_u32).map(|at| (at * 7 / 3) as u8).collect();
    assert_eq!(a.stack.send(one, &long, Some(to)), Ok(Some(long.len())));
    let mut answer = None;
    let seen = run(&mut [&mut *a, &mut *b], |all| {
        answer = all[1].read(two, 1 << 16);
        answer.is_some()
    });
    assert!(answer.unwrap().0 == long, "ha cambiado al partirlo");
    assert!(seen.len() > 40 && seen.iter().all(|frame| frame.len() <= 1514));
    let too_long = Err(Status::INVALID_BUFFER_SIZE);
    assert_eq!(a.stack.send(one, &[0; 65_528], Some(to)), too_long);

    // To a port on which nobody is listening, they say so.
    let nobody = SocketAddr::new(there, 4999);
    assert_eq!(a.stack.send(one, b"hola", Some(nobody)), Ok(Some(4)));
    run(&mut [&mut *a, &mut *b], |all| {
        let answer = all[0].stack.receive_into(one, &mut [0; 10], false);
        matches!(answer, Err(Status::PORT_UNREACHABLE))
    });

    // One that sees whole packets: the echo request arrives, and the system sets the checksum.
    let watcher = b.open(sees(Class::Raw(ICMP6)), 0);
    let raw = a.open(sees(Class::Raw(ICMP6)), 0);
    let echo = [128, 0, 0, 0, 0, 9, 0, 1, b'e', b'c', b'o'];
    let there_too = SocketAddr::new(there, 0);
    assert_eq!(a.stack.send(raw, &echo, Some(there_too)), Ok(Some(11)));
    let mut seen = Vec::new();
    run(&mut [&mut *a, &mut *b], |all| {
        seen.extend(all[1].read(watcher, 100).map(|(data, _)| data));
        seen.iter().any(|data| data.ends_with(b"eco"))
    });
    let mut seen = Vec::new();
    run(&mut [&mut *a, &mut *b], |all| {
        seen.extend(all[0].read(raw, 100).map(|(data, _)| data));
        seen.iter()
            .any(|data| data[0] == 129 && data.ends_with(b"eco"))
    });

    // Where nobody is listening, it is rejected.
    let id = a.open(Kind::Idle, 5002);
    assert_eq!(a.stack.connect(id, SocketAddr::new(there, 9)), Ok(None));
    run(&mut [&mut *a, &mut *b], |all| {
        let is_open = |entry: &mut Entry| entry.tcp().map(|tcp| tcp.is_open());
        is_open(all[0].stack.entry(id).0) == Some(Err(Status::CONNECTION_REFUSED))
    });

    // A connection with quite a lot of data. Halfway through, a router says that they do not fit.
    const SIZE: usize = 200_000;
    let listener = b.open(Kind::Listening(4), 80);
    let id = a.open(Kind::Idle, 5003);
    let to = SocketAddr::new(there, 80);
    let data: Vec<u8> = (0..SIZE).map(|at| (at * 7 / 5) as u8).collect();
    let (mut sent, mut received, mut accepted) = (0, Vec::new(), None);
    let mut largest = [0; 2];
    let mut is_told = false;
    let end = ticks() + 20 * TICKS_PER_SECOND;
    while received.len() < SIZE {
        assert!(ticks() < end, "han llegado {} bytes", received.len());
        if a.stack.connect(id, to) == Ok(Some(())) && sent < SIZE {
            sent += a.stack.send(id, &data[sent..], None).unwrap().unwrap_or(0);
        }
        if let (None, Some(at)) = (accepted, b.stack.arrived(listener)) {
            let new = b.open(Kind::Idle, 0);
            assert_eq!(b.stack.give(at, new).ip(), IpAddr::from(a.local()));
            accepted = Some(new);
        }
        if let Some((part, _)) = accepted.and_then(|id| b.read(id, 1 << 16)) {
            received.extend(part);
        }
        // Those already on their way when it said so are as before.
        let was_told = is_told;
        for frame in carry(&mut [&mut *a, &mut *b]) {
            largest[was_told as usize] = largest[was_told as usize].max(frame.len());
            if received.len() > SIZE / 2 && !is_told && frame.len() > 1400 {
                let size = 1300u32.to_be_bytes();
                let lost = &frame[14..14 + packet::LONG_HEADER + 20];
                let told = from_router(a.local(), 2, &[&size, lost]);
                a.wire.lock().received.push_back(told);
                a.stack.poll();
                carry(&mut [&mut *a, &mut *b]);
                is_told = true;
            }
        }
        scheduler::sleep_ms(1);
    }
    assert!(received == data, "los datos han cambiado por el camino");
    assert_eq!((largest, is_told), ([1514, 1314], true));
}

/// The routes that someone adds.
pub fn routes() {
    let route = |to: [u8; 4], length, through: [u8; 4], metric| {
        let whole = |short: [u8; 4]| {
            let mut whole = [0; 16];
            whole[..4].copy_from_slice(&short);
            whole
        };
        StaticRoute {
            to: whole(to),
            through: whole(through),
            family: Endpoint::V4,
            length,
            metric,
        }
    };
    let settings = |last: u8, gateway| NetworkSettings {
        address: [10, 1, 0, last],
        mask: [255, 255, 255, 0],
        gateway,
        ..NetworkSettings::NONE
    };
    let (mut a, mut b) = (Computer::new(7), Computer::new(8));
    a.stack.choose(settings(1, [0; 4]));
    b.stack.choose(settings(2, [0; 4]));
    let id = a.stack.add(datagrams(false), Family::Short, 1);
    let far = SocketAddr::from(([10, 9, 1, 1], 53));
    let nowhere = Err(Status::NETWORK_UNREACHABLE);
    let unknown = Err(Status::NETWORK_UNREACHABLE);
    assert_eq!(a.stack.link.reaches(far.ip()), nowhere);

    let link = &mut a.stack.link;
    let far_router = route([10, 9, 0, 0], 16, [10, 3, 0, 1], 1);
    assert_eq!(link.add_route(&far_router, false), unknown);
    let bad = Err(Status::INVALID_PARAMETER);
    for one in [
        route([10, 9, 1, 0], 16, [10, 1, 0, 2], 1),
        route([10, 9, 0, 0], 33, [10, 1, 0, 2], 1),
        route([224, 0, 0, 0], 4, [10, 1, 0, 2], 1),
        route([10, 9, 0, 0], 16, [127, 0, 0, 1], 1),
    ] {
        assert_eq!(link.add_route(&one, false), bad);
    }
    // One that was saved waits until its router can be reached.
    link.add_route(&far_router, true).unwrap();
    assert_eq!(link.reaches(far.ip()), nowhere);
    assert_eq!(link.known_routes()[0], StaticRoute::default());

    let near = route([10, 9, 0, 0], 16, [10, 1, 0, 2], 5);
    link.add_route(&near, false).unwrap();
    let again = Err(Status::ADDRESS_ALREADY_EXISTS);
    assert_eq!(link.add_route(&near, false), again);
    assert_eq!(link.known_routes()[..2], [near, StaticRoute::default()]);
    assert_eq!(link.reaches(far.ip()), Ok(true));
    assert_eq!(a.stack.send(id, b"lejos", Some(far)), Ok(Some(5)));
    // First, its physical address is asked for.
    run(&mut [&mut a, &mut b], |all| {
        all[0].stack.link.known_neighbors()[0].family != 0
    });
    let sent = carry(&mut [&mut a, &mut b]);
    let frame = sent.last().unwrap();
    let packet = Packet::parse(&frame[14..]).unwrap();
    assert_eq!(
        (&frame[..6], packet.to),
        (&b.stack.link.mac()[..], far.ip())
    );

    let link = &mut a.stack.link;
    let hop = |link: &Link, to: [u8; 4]| link.hop_address(to.into());
    let router = |last| Some(IpAddr::from([10, 1, 0, last]));
    // The most specific one and, if tied, the one with the lowest metric.
    link.add_route(&route([10, 9, 1, 0], 24, [10, 1, 0, 3], 50), false)
        .unwrap();
    link.add_route(&route([10, 9, 0, 0], 16, [10, 1, 0, 4], 2), false)
        .unwrap();
    assert_eq!(hop(link, [10, 9, 1, 1]), router(3));
    assert_eq!(hop(link, [10, 9, 2, 1]), router(4));
    link.change_route(&route([10, 9, 0, 0], 16, [10, 1, 0, 4], 9))
        .unwrap();
    assert_eq!(hop(link, [10, 9, 2, 1]), router(2));
    // Those on this network do not go through anyone, unless they have one of their own.
    assert_eq!(hop(link, [10, 1, 0, 9]), router(9));
    link.add_route(&route([10, 1, 0, 9], 32, [10, 1, 0, 2], 1), false)
        .unwrap();
    assert_eq!(hop(link, [10, 1, 0, 9]), router(2));
    // Directly, with one's own address or without any, and through someone who is there.
    link.add_route(&route([10, 3, 0, 0], 24, [10, 1, 0, 1], 1), false)
        .unwrap();
    assert_eq!(hop(link, [10, 3, 0, 7]), Some([10, 3, 0, 7].into()));
    assert_eq!(hop(link, [10, 9, 2, 1]), Some([10, 3, 0, 1].into()));

    // To everywhere: the one of the card is preferred, but it can be removed.
    a.stack.choose(settings(1, [10, 1, 0, 5]));
    let link = &mut a.stack.link;
    link.add_route(&route([0; 4], 0, [10, 1, 0, 6], 1), false)
        .unwrap();
    assert_eq!(hop(link, [8, 8, 8, 8]), router(5));
    let whole = route([0; 4], 0, [10, 1, 0, 5], 0);
    link.remove_route(&whole).unwrap();
    assert_eq!(hop(link, [8, 8, 8, 8]), router(6));
    assert_eq!(link.remove_route(&whole), Err(Status::NOT_FOUND));
    // Without saying through where, all of them.
    link.remove_route(&route([10, 9, 0, 0], 16, [0; 4], 0))
        .unwrap();
    assert_eq!(hop(link, [10, 9, 2, 1]), router(6));
    link.remove_route(&route([0; 4], 0, [0; 4], 0)).unwrap();
    assert_eq!(link.reaches([8, 8, 8, 8].into()), nowhere);

    // And in IPv6.
    let long = StaticRoute {
        to: Ipv6Addr::new(0x2001, 0xDB8, 9, 0, 0, 0, 0, 0).octets(),
        through: Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 2).octets(),
        family: Endpoint::V6,
        length: 48,
        metric: 1,
    };
    link.add_route(&long, false).unwrap();
    let to = Ipv6Addr::new(0x2001, 0xDB8, 9, 0, 0, 0, 0, 1);
    assert_eq!(
        link.hop_address(to.into()),
        Some(Ipv6Addr::from(long.through).into())
    );
}

/// What the firewall lets through, between a machine without it and another with it.
pub fn firewall() {
    use super::firewall::Firewall;
    use comun::firewall::{ANY, BLOCKS, HAS_CHANGED, Network, OUTBOUND, Policy, Ports, Rule};
    use comun::firewall::{EVERYWHERE, PRIVATE, PUBLIC, TCP as RULE_TCP, applies_in, put};

    const SERVER: &str = r"C:\Program Files\Señal\Server.exe";
    let rule = |flags: u32, program: &str| {
        let mut rule = Rule::EMPTY;
        rule.flags |= flags;
        put(&mut rule.name, "regla");
        put(&mut rule.program, program);
        rule
    };
    let change = |computer: &mut Computer, rules: &[Rule]| {
        let policy = computer.stack.firewall.policy();
        let done = computer.stack.set_firewall(policy, rules.to_vec());
        assert_eq!(done, Ok(()));
    };
    let open = |computer: &mut Computer, kind, port| {
        let id = computer.open(kind, port);
        computer.stack.entry(id).0.program = SERVER.into();
        id
    };

    let (mut a, mut b) = (Computer::new(1), Computer::new(2));
    b.stack.firewall = Firewall::with(Policy::INITIAL, Rule::initial().to_vec());
    run(&mut [&mut a, &mut b], |all| {
        all.iter().all(|one| !one.local().is_unspecified())
    });
    let (here, there): (IpAddr, IpAddr) = (a.local().into(), b.local().into());
    // Long enough for whatever is on its way to arrive.
    let settle = |a: &mut Computer, b: &mut Computer| {
        let end = ticks() + TICKS_PER_SECOND / 5;
        run(&mut [a, b], |_| ticks() >= end);
    };

    // Nobody gets in without permission, nor is told whether there is something there.
    let listener = open(&mut b, Kind::Listening(4), 80);
    let mut port = 5000;
    let mut connect = |a: &mut Computer, b: &mut Computer, to: u16| {
        port += 1;
        let id = a.open(Kind::Idle, port);
        _ = a.stack.connect(id, SocketAddr::new(there, to));
        settle(a, b);
        let outcome = a.stack.entry(id).0.tcp().unwrap().is_open();
        (id, outcome)
    };
    assert_eq!(connect(&mut a, &mut b, 80).1, Ok(false));
    assert_eq!(connect(&mut a, &mut b, 81).1, Ok(false));
    let blocked = b.stack.firewall.blocked();
    assert_eq!(blocked.len(), 1);
    assert_eq!((blocked[0].local.port, blocked[0].flags), (80, 0));
    assert!(comun::firewall::letters(&blocked[0].program).eq(SERVER.chars()));

    // With a rule for another port, another program or another network, neither.
    let mut other_port = rule(0, SERVER);
    (other_port.protocol, other_port.local_ports[0]) = (
        RULE_TCP,
        Ports {
            first: 81,
            last: 90,
        },
    );
    let mut other_network = rule(0, SERVER);
    other_network.remotes[0] = Network::new(FAR.into(), 64).unwrap();
    let others = [other_port, other_network, rule(0, r"C:\otro.exe")];
    change(&mut b, &others);
    assert_eq!(connect(&mut a, &mut b, 80).1, Ok(false));
    // The one of the program does let it in, whatever the case of its path.
    change(&mut b, &[rule(0, &SERVER.to_uppercase())]);
    let (open_one, outcome) = connect(&mut a, &mut b, 80);
    assert_eq!(outcome, Ok(true));
    // One that blocks wins, also over what is already open.
    change(&mut b, &[rule(0, SERVER), rule(BLOCKS, SERVER)]);
    settle(&mut a, &mut b);
    let entry = a.stack.entry(open_one).0;
    assert!(entry.tcp().unwrap().is_open().is_err());
    assert!(b.stack.incoming.is_empty());
    assert_eq!(connect(&mut a, &mut b, 80).1, Ok(false));
    // Turned off, everything goes through, and what is not there is rejected.
    let policy = b.stack.firewall.policy();
    let mut off = policy;
    off.profiles[PUBLIC].is_off = 1;
    assert_eq!(b.stack.set_firewall(off, Vec::new()), Ok(()));
    assert_eq!(connect(&mut a, &mut b, 80).1, Ok(true));
    let refused = Err(Status::CONNECTION_REFUSED);
    assert_eq!(connect(&mut a, &mut b, 81).1, refused);
    // Whoever had read the previous ones has to read them again.
    assert_eq!(b.stack.set_firewall(policy, Vec::new()), Err(HAS_CHANGED));
    let on = Policy {
        profiles: policy.profiles,
        ..b.stack.firewall.policy()
    };
    assert_eq!(b.stack.set_firewall(on, Vec::new()), Ok(()));

    // What is for a kind of network is only for it, and going into another one cuts what was open.
    let mut at_home = rule(0, SERVER);
    at_home.flags ^= EVERYWHERE ^ applies_in(PRIVATE);
    change(&mut b, &[at_home]);
    assert_eq!(connect(&mut a, &mut b, 80).1, Ok(false));
    let recognize = |computer: &mut Computer, is_private| {
        let router = computer.stack.link.place.router;
        let category = Category { router, is_private };
        assert_eq!(computer.stack.recognize(&category), Ok(()));
    };
    recognize(&mut b, 1);
    let (open_one, outcome) = connect(&mut a, &mut b, 80);
    assert_eq!(outcome, Ok(true));
    recognize(&mut b, 1);
    settle(&mut a, &mut b);
    assert_eq!(a.stack.entry(open_one).0.tcp().unwrap().is_open(), Ok(true));
    recognize(&mut b, 0);
    settle(&mut a, &mut b);
    let entry = a.stack.entry(open_one).0;
    assert!(entry.tcp().unwrap().is_open().is_err());
    change(&mut b, &[]);
    // The network is the one of its router. With another one, it is a public one again.
    b.stack.link.settings.long_gateway = a.local().octets();
    discovery::choose(&mut b.stack.link);
    settle(&mut a, &mut b);
    let router = a.stack.link.mac();
    assert!(b.stack.link.place.router == router && !b.stack.link.is_private());
    let wrong = Category {
        router: [9; 6],
        is_private: 1,
    };
    assert!(b.stack.recognize(&wrong).is_err() && !b.stack.link.is_private());
    recognize(&mut b, 1);
    settle(&mut a, &mut b);
    assert!(b.stack.link.is_private() && b.stack.link.place.is_recognized);
    b.stack.link.learn(here, [9; 6]);
    settle(&mut a, &mut b);
    assert!(!b.stack.link.is_private() && !b.stack.link.place.is_recognized);
    b.stack.link.learn(here, router);
    b.stack.link.discovery.forget_gateway();

    // A datagram only comes in if it is an answer.
    let (one, two) = (
        a.open(datagrams(false), 6000),
        open(&mut b, datagrams(false), 6001),
    );
    let (to_a, to_b) = (SocketAddr::new(here, 6000), SocketAddr::new(there, 6001));
    assert_eq!(a.stack.send(one, b"hola", Some(to_b)), Ok(Some(4)));
    settle(&mut a, &mut b);
    assert!(b.read(two, 10).is_none());
    assert_eq!(b.stack.send(two, b"hola", Some(to_a)), Ok(Some(4)));
    assert_eq!(a.stack.send(one, b"hola", Some(to_b)), Ok(Some(4)));
    settle(&mut a, &mut b);
    assert!(b.read(two, 10).is_some());

    // Echoes, with the rules of the start and without them.
    let ping = |a: &mut Computer, b: &mut Computer| {
        let id = a.open(datagrams(true), 77);
        let to = SocketAddr::new(there, 5);
        assert!(a.stack.send(id, &[64, 0, 0, 0, 1], Some(to)).is_ok());
        settle(a, b);
        let answer = a.read(id, 100).is_some();
        a.stack.sockets.remove(&id);
        answer
    };
    assert!(!ping(&mut a, &mut b));
    change(&mut b, &Rule::initial());
    assert!(ping(&mut a, &mut b));

    // Whoever may not go out knows at once, and the others do go out.
    let mut forbidden = rule(OUTBOUND | BLOCKS, SERVER);
    forbidden.protocol = ANY;
    change(&mut b, &[forbidden]);
    a.open(Kind::Listening(4), 90);
    let to = SocketAddr::new(here, 90);
    let (mine, other) = (open(&mut b, Kind::Idle, 7000), b.open(Kind::Idle, 7001));
    let denied = Status::ACCESS_DENIED;
    assert_eq!(b.stack.connect(mine, to), Err(denied));
    assert_eq!(b.stack.send(two, b"hola", Some(to_a)), Err(denied));
    assert_eq!(b.stack.connect(other, to), Ok(None));
    settle(&mut a, &mut b);
    assert_eq!(b.stack.connect(other, to), Ok(Some(())));
    // To itself, always.
    let own = SocketAddr::new(there, 80);
    let id = open(&mut b, Kind::Idle, 7002);
    assert_eq!(b.stack.connect(id, own), Ok(None));
    b.stack.settle(false);
    assert_eq!(b.stack.connect(id, own), Ok(Some(())));
    assert!(b.stack.sockets.contains_key(&listener));

    // What is kept is what is read again.
    b.stack.firewall.check_numbers();
}

/// Those that come and go: a wireless one and that of a driver.
pub fn two_cards() {
    struct Card {
        owner: Owner,
        is_up: Arc<AtomicBool>,
    }
    impl Nic for Card {
        fn mac(&self) -> Mac {
            [2, 0, 0, 0, 1, self.is_wireless() as u8]
        }

        fn traffic(&self) -> Traffic {
            Traffic::default()
        }

        fn receive(&mut self, _: &mut Vec<u8>) -> bool {
            false
        }

        fn send(&mut self, _: &[u8]) {}

        fn is_wireless(&self) -> bool {
            self.owner == Owner::Wireless
        }

        fn is_of_driver(&self) -> bool {
            self.owner == Owner::Driver
        }

        fn is_up(&self) -> bool {
            self.is_up.load(Relaxed)
        }
    }
    let up = [(); 2].map(|()| Arc::new(AtomicBool::new(false)));
    let card = |owner: Owner| {
        Box::new(Card {
            owner,
            is_up: up[owner as usize].clone(),
        })
    };
    let set = |stack: &mut Stack, owner: Owner, is_up: bool| {
        up[owner as usize].store(is_up, Relaxed);
        stack.link_changed(owner, is_up);
    };
    let is_used = |stack: &Stack, owner: Owner| {
        let nic = stack.link.nic.as_ref();
        nic.is_some_and(|nic| owner.has(&**nic))
    };
    use Owner::{Driver, Wireless};
    for (first, second) in [(Wireless, Driver), (Driver, Wireless)] {
        let mut stack = Stack::new(None);
        assert!(stack.add_card(card(first)) && is_used(&stack, first));
        assert!(stack.add_card(card(second)) && is_used(&stack, Wireless));
        assert!(!stack.add_card(card(second)));
        set(&mut stack, Wireless, true);
        assert!(is_used(&stack, Wireless));
        set(&mut stack, Driver, true);
        assert!(is_used(&stack, Driver));
        set(&mut stack, Wireless, false);
        assert!(is_used(&stack, Driver));
        set(&mut stack, Driver, false);
        assert!(is_used(&stack, Wireless));
        set(&mut stack, Driver, true);
        up[Driver as usize].store(false, Relaxed);
        stack.remove_card(Driver);
        assert!(is_used(&stack, Wireless) && stack.spare.is_none());
        assert!(stack.add_card(card(Driver)));
        stack.remove_card(Wireless);
        assert!(is_used(&stack, Driver) && stack.spare.is_none());
        stack.remove_card(Driver);
        assert!(stack.link.nic.is_none());
    }
    // One of the kernel does not leave its place to another one with a cable, but it does when it goes.
    let mut computer = Computer::new(1);
    assert!(!computer.stack.add_card(card(Driver)));
    assert!(computer.stack.add_card(card(Wireless)));
    assert!(!is_used(&computer.stack, Wireless));
}

/// Those with a cable that nobody is using are started twice, and they ask who the router is more times
/// than there is room in their rings.
pub fn cables() {
    const PATIENCE: u64 = 10 * TICKS_PER_SECOND;
    const TIMES: u16 = 300;
    let in_use = super::STACK.lock().as_ref().and_then(|stack| {
        let device = stack.own_card()?.device()?;
        Some(device.number())
    });
    let wait = |what: &str, is_done: &mut dyn FnMut() -> bool| {
        let end = ticks() + PATIENCE;
        while !is_done() {
            assert!(ticks() < end, "{what}");
            scheduler::sleep_ms(1);
        }
    };
    let others = pci::devices().filter(|device| Some(device.number()) != in_use);
    for device in others {
        let (vendor, product) = device.id();
        for _ in 0..2 {
            let Some(mut card) = Cabled::oldest(device).unwrap() else {
                assert!(
                    !cabled::free(None)
                        .iter()
                        .any(|one| one.number() == device.number())
                );
                break;
            };
            println!("{vendor:04x}:{product:04x}");
            let count = Arc::new(AtomicU64::new(0));
            let (_, attend) = card.interrupts().unwrap();
            let counter = count.clone();
            let listener = lines::listen_for_now(
                device,
                Box::new(move || {
                    let is_own = attend();
                    counter.fetch_add(is_own as u64, Relaxed);
                    is_own
                }),
            );
            wait("el cable no lleva a ninguna parte", &mut || card.is_up());
            let mac = card.mac();
            let mut answer = Vec::new();
            for turn in 0..TIMES {
                // Each time another one asks, to tell the answers apart.
                let [high, low] = turn.to_be_bytes();
                let own = [10, 1, high, low];
                let mut question = Vec::from([0xFF; 6]);
                question.extend(mac);
                question.extend([0x08, 0x06, 0, 1, 8, 0, 6, 4, 0, 1]);
                question.extend(mac);
                question.extend(own);
                question.extend([0; 6]);
                question.extend([10, 0, 2, 2]);
                card.rearm();
                card.send(&question);
                wait("no contesta nadie", &mut || {
                    card.receive(&mut answer)
                        && answer[..6] == mac
                        && answer[12..14] == [0x08, 0x06]
                        && answer[20..22] == [0, 2]
                        && answer[38..42] == own
                });
            }
            let traffic = card.traffic();
            assert!(traffic.sent == TIMES.into() && traffic.received >= TIMES.into());
            if let Some((_, listener)) = listener {
                wait("no interrumpe", &mut || {
                    card.rearm();
                    count.load(Relaxed) > 0
                });
                card.stop();
                lines::leave(listener);
            }
            println!("{} interrupciones", count.load(Relaxed));
        }
    }
}

/// Without a cable in the card that is used, it is the turn of another one.
pub fn turns() {
    const PATIENCE: u64 = 60 * TICKS_PER_SECOND;
    let current = || {
        let stack = super::STACK.lock();
        let card = stack.as_ref()?.own_card()?;
        Some((card.device()?.number(), card.is_up()))
    };
    let Some((first, true)) = current().filter(|_| cabled::free(None).len() > 1) else {
        return;
    };
    // Whoever has started the machine reads it, and unplugs it.
    println!("Quita el cable.");
    let end = ticks() + PATIENCE;
    while !current().is_some_and(|(device, is_up)| device != first && is_up) {
        assert!(ticks() < end, "sigue con la misma");
        scheduler::sleep_ms(50);
    }
    assert!(super::wait_until_configured(end), "sin dirección");
}

/// What confined programs reach, and who can call them.
pub fn confined() {
    let container = |package: u8, capabilities: &[&[u8]]| {
        let mut data = alloc::vec![0; 12];
        data[8] = capabilities.len() as u8;
        data.extend([1, 2, 0, 0, 0, 0, 0, 15, 2, 0, 0, 0, package, 0, 0, 0]);
        for one in capabilities {
            data.extend([4, 0, 0, 0]);
            data.extend_from_slice(one);
        }
        Some(Container::new(data, Vec::new()))
    };
    let (mut a, mut b) = (Computer::new(1), Computer::new(2));
    run(&mut [&mut a, &mut b], |all| {
        all.iter().all(|one| !one.local().is_unspecified())
    });
    let (here, there): (IpAddr, IpAddr) = (a.local().into(), b.local().into());
    let settle = |a: &mut Computer, b: &mut Computer| {
        let end = ticks() + TICKS_PER_SECOND / 5;
        run(&mut [a, b], |_| ticks() >= end);
    };
    let to_a = SocketAddr::new(here, 6000);
    let outside = a.open(datagrams(false), 6000);
    a.open(Kind::Listening(20), 90);

    // To whom it can talk and who can call it, first in a public network and then in a private one.
    let mut port = 7000;
    let cases: [(&[&[u8]], _, _); 4] = [
        (&[], [false, false], [false, false]),
        (&[access::INTERNET], [true, false], [false, false]),
        (&[access::INTERNET_SERVER], [true, false], [true, false]),
        (&[access::PRIVATE_NETWORK], [false, true], [false, true]),
    ];
    for (capabilities, goes_out, comes_in) in cases {
        for in_private in [false, true] {
            port += 10;
            b.stack.link.place.is_private = in_private;
            let (goes_out, comes_in) =
                (goes_out[in_private as usize], comes_in[in_private as usize]);
            let open = |computer: &mut Computer, kind, port| {
                let id = computer.open(kind, port);
                computer.stack.entry(id).0.container = container(1, capabilities);
                id
            };
            let own = open(&mut b, datagrams(false), port);
            let to_own = SocketAddr::new(there, port);
            assert_eq!(a.stack.send(outside, b"hola", Some(to_own)), Ok(Some(4)));
            settle(&mut a, &mut b);
            assert_eq!(b.read(own, 10).is_some(), comes_in);
            // What is not allowed is lost without an error.
            assert_eq!(b.stack.send(own, b"hola", Some(to_a)), Ok(Some(4)));
            settle(&mut a, &mut b);
            assert_eq!(a.read(outside, 10).is_some(), goes_out);
            // And now it is an answer.
            assert_eq!(a.stack.send(outside, b"hola", Some(to_own)), Ok(Some(4)));
            settle(&mut a, &mut b);
            assert_eq!(b.read(own, 10).is_some(), goes_out);
            // But it does know that it cannot connect.
            let caller = open(&mut b, Kind::Idle, port + 1);
            let outcome = b.stack.connect(caller, SocketAddr::new(here, 90));
            let denied = Err(Status::ACCESS_DENIED);
            assert_eq!(outcome, if goes_out { Ok(None) } else { denied });
            open(&mut b, Kind::Listening(4), port + 2);
            let caller = a.open(Kind::Idle, port);
            _ = a.stack.connect(caller, SocketAddr::new(there, port + 2));
            settle(&mut a, &mut b);
            let outcome = a.stack.entry(caller).0.tcp().unwrap().is_open();
            assert_eq!(outcome, Ok(comes_in));
        }
    }

    // In the same computer, only those of the same package, whatever they can do.
    let sides = [
        None,
        container(1, &[]),
        container(1, &[]),
        container(2, &[]),
    ];
    for (from, one) in sides.iter().enumerate() {
        for (to, other) in sides.iter().enumerate() {
            port += 10;
            let mut open = |kind, port, container: &Option<Arc<Container>>| {
                let id = b.open(kind, port);
                b.stack.entry(id).0.container = container.clone();
                id
            };
            let (sender, caller) = (
                open(datagrams(false), port, one),
                open(Kind::Idle, port, one),
            );
            let receiver = open(datagrams(false), port + 1, other);
            open(Kind::Listening(4), port + 1, other);
            let place = SocketAddr::new(there, port + 1);
            assert_eq!(b.stack.send(sender, b"hola", Some(place)), Ok(Some(4)));
            assert_eq!(b.stack.connect(caller, place), Ok(None));
            b.stack.settle(false);
            let is_let = from == to || from + to == 3 && from != 0 && to != 0;
            assert_eq!(b.read(receiver, 10).is_some(), is_let);
            let outcome = b.stack.entry(caller).0.tcp().unwrap().is_open();
            assert_eq!(outcome, Ok(is_let));
        }
    }
}
