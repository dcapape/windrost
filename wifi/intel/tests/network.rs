//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;

use fake::{
    Board, DECRYPTED, Fake, Family, Heard, OWN, WHOLE, family, file, half, has_others, is_apart,
    is_new, searched, started, word,
};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::{Kind, Method};
use wifi::station::{self, Action, Event, Key, KeyKind, Network, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_intel::{Chip, Failure};
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];

/// What is said of a frame.
const IS_FILLED: u8 = 1 << 5;
const HAS_SEVERAL: u8 = 1 << 6;

/// The kinds of keys, as the card is told them.
const PAIRWISE: u32 = 2;
const GROUP: u32 = 2 | 1 << 6;
const OLD_GROUP: u32 = 3 | 1 << 6;
const PROTECTS: u32 = 1 << 5;

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

/// What the encryption puts before what it hides.
fn start_of(number: u64, key: u8) -> [u8; 8] {
    let [a, b, c, d, e, f, ..] = number.to_le_bytes();
    [a, b, 0, 1 << 5 | key << 6, c, d, e, f]
}

/// The same with TKIP, where the second byte only repeats the first one, changed.
fn old_start_of(number: u64, key: u8) -> [u8; 8] {
    let [a, b, c, d, e, f, ..] = number.to_le_bytes();
    [b, (b | 0x20) & 0x7F, a, 1 << 5 | key << 6, c, d, e, f]
}

/// How the card says that it has decrypted one with TKIP.
const OLD_DECRYPTED: u32 = 3 << 8 | 1 << 5 | 1 << 6;

fn header(frame: &[u8]) -> usize {
    if frame[0] == 0x88 { 26 } else { 24 }
}

struct World {
    chip: Chip<Board>,
    fake: Rc<RefCell<Fake>>,
    station: Station,
    point: AccessPoint<Random>,
    guest: Option<Guest<Random>>,
    events: Vec<Event>,
    arrived: Vec<Vec<u8>>,
    /// The number of the last thing that the network has encrypted, and that of the frame.
    number: u64,
    order: u16,
}

impl World {
    fn new(method: Option<Method>) -> Self {
        let (chip, fake) = started();
        let station = Station::new(chip.mac(), chip.abilities());
        let password = b"contrasena";
        let mut point = AccessPoint::new(NETWORK, b"casa", method, password, random as Random);
        point.number = 36;
        Self {
            chip,
            fake,
            station,
            point,
            guest: None,
            events: Vec::new(),
            arrived: Vec::new(),
            number: 0,
            order: 0,
        }
    }

    fn has_key(&self, kind: u32, key: &[u8; 16]) -> Option<u8> {
        let fake = self.fake.borrow();
        let mut all = fake.keys.iter();
        let is_it = |one: &(&(u32, u32), &Vec<u8>)| {
            one.0.0 & !PROTECTS == kind && one.0.0 != GROUP | PROTECTS && one.1[..16] == key[..]
        };
        all.find(is_it).map(|one| one.0.1 as u8)
    }

    /// What the network sends goes through the card, which decrypts what it has the key of.
    fn hear(&mut self, (mut frame, is_protected): Sent) {
        self.order += 1;
        frame[22..24].copy_from_slice(&(self.order << 4).to_le_bytes());
        let mut heard = Heard {
            // The best of its two antennas.
            signal: [90, 35],
            channel: self.point.number,
            ..Heard::default()
        };
        if is_protected {
            self.number += 1;
            frame[1] |= 0x40;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            let is_old = is_for_all && self.point.has_old_group;
            let (kind, key) = match is_for_all {
                true if is_old => (OLD_GROUP, keys.group.key),
                true => (GROUP, keys.group.key),
                false => (PAIRWISE, keys.keys.as_ref().unwrap().data),
            };
            let found = self.has_key(kind, &key);
            heard.state |= match found {
                Some(_) if is_old => OLD_DECRYPTED,
                Some(_) => DECRYPTED,
                None => 2 << 8,
            };
            // That of everyone had already been used when this computer came in.
            let number = self.number + if is_for_all { 1000 } else { 0 };
            let at = header(&frame);
            let start = if is_old { old_start_of } else { start_of };
            frame.splice(at..at, start(number, found.unwrap_or(0)));
            // Half of the times it leaves its check at the end.
            if self.number.is_multiple_of(2) {
                heard.checks = 4;
                frame.extend([0xEE; 8]);
            }
        }
        let end = header(&frame) + if is_protected { 8 } else { 0 };
        if !end.is_multiple_of(4) {
            heard.flags |= IS_FILLED;
            frame.splice(end..end, [0xEE; 2]);
        }
        self.fake.borrow_mut().hear(&heard, &frame);
    }

    /// Gives the network what has gone out, if the card was told to encrypt it as it should.
    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().sent);
        for (about, frame) in sent {
            let is_protected = word(&about, 4) & 0b10 == 0;
            assert_eq!(is_protected, frame[1] & 0x40 != 0);
            if is_protected {
                let keys = self.point.keys.as_ref().unwrap();
                let own = keys.keys.as_ref().unwrap().data;
                assert_eq!(self.has_key(PAIRWISE, &own), Some(0));
            }
            for answer in self.point.receive(&frame) {
                self.hear(answer);
            }
        }
    }

    fn obey(&mut self, orders: Vec<Order>) {
        let now = self.fake.borrow().now;
        for order in orders {
            match order {
                Order::Prove { step, status, body } => self.station.prove(step, status, &body, now),
                Order::Proved => self.station.proved(now),
                Order::SendKeyMessage(message) => self.station.send_key_message(&message),
                Order::Install(key) => self.station.install(key),
                Order::Open => self.station.open(),
                Order::GiveUp(reason) => self.station.give_up(reason),
            }
        }
    }

    fn settle(&mut self) {
        loop {
            let now = self.fake.borrow().now;
            let mut is_quiet = true;
            for report in self.chip.receive().unwrap() {
                is_quiet = false;
                match report {
                    Report::Frame(frame, heard) => {
                        let arrived = &mut self.arrived;
                        let take = |one: &[u8]| arrived.push(one.into());
                        self.station.receive(&frame, heard, now, take);
                    }
                    Report::Scanned => self.station.scanned(now),
                    Report::Lost => self.station.lost(),
                    Report::Hello(_) => panic!("it is not said"),
                }
            }
            self.station.tick(now);
            while let Some(action) = self.station.next_action() {
                is_quiet = false;
                self.chip.perform(&action).unwrap();
                self.carry();
            }
            while let Some(event) = self.station.next_event() {
                is_quiet = false;
                let orders = self.guest.as_mut().map(|guest| guest.receive(&event));
                self.obey(orders.unwrap_or_default());
                self.events.push(event);
            }
            if is_quiet {
                return;
            }
        }
    }

    fn wait(&mut self, milliseconds: u64) {
        for _ in 0..milliseconds / 100 {
            self.fake.borrow_mut().now += 100;
            self.settle();
        }
    }

    fn find(&mut self) {
        self.station.scan(b"");
        self.settle();
        let beacon = self.point.beacon();
        self.hear((beacon, false));
        self.fake.borrow_mut().finish_search();
        self.settle();
        assert_eq!(self.events, [Event::Scanned]);
        let found = &self.station.networks()[0];
        let channel = Channel {
            band: Band::Five,
            number: 36,
        };
        assert_eq!((found.channel, found.signal), (channel, -35));
    }

    fn join(&mut self) {
        let network = self.station.networks()[0].clone();
        let now = self.fake.borrow().now;
        if self.point.method.is_some() {
            let password = b"contrasena";
            let (guest, way, orders) =
                Guest::new(password, network, OWN, random as Random).unwrap();
            self.guest = Some(guest);
            assert!(self.station.join(NETWORK, way, now));
            self.obey(orders);
        } else {
            assert!(self.station.join(NETWORK, station::Way::Open, now));
        }
        self.settle();
        assert_eq!(self.station.state(), State::Connected, "{:?}", self.events);
    }

    fn check_data(&mut self) {
        let out = [&OTHER[..], &OWN, &[8, 0], b"hola"].concat();
        assert!(self.station.send(&out));
        self.settle();
        assert_eq!(std::mem::take(&mut self.point.arrived), [out]);
        // An odd one and an even one, so that it comes in both ways.
        for to in [OWN, wifi::EVERYONE, OWN, OWN] {
            let back = [&to[..], &OTHER, &[8, 0], b"adios"].concat();
            let sent = self.point.send(&back);
            self.hear(sent);
            self.settle();
            assert_eq!(std::mem::take(&mut self.arrived), [back]);
        }
    }
}

#[test]
fn whole_connections() {
    let methods = [None, Some(Method::Password), Some(Method::Sae)];
    let all = methods.map(|method| (method, false));
    let old = (Some(Method::Password), true);
    for (method, has_old_group) in all.into_iter().chain([old]) {
        let mut world = World::new(method);
        world.point.has_old_group = has_old_group;
        world.find();
        world.join();
        world.check_data();
        if method.is_some() {
            // Another key for everyone.
            let group = Shared {
                number: 2,
                key: [0x22; 16],
                signing: None,
                sequence: [0; 6],
            };
            let sent = world.point.change(group).unwrap();
            world.hear(sent);
            world.settle();
            world.check_data();
            let fake = world.fake.borrow();
            let group = if has_old_group { OLD_GROUP } else { GROUP };
            let key = &fake.keys[&(group, 2)];
            assert_eq!(key[..32], [[0x22; 16], [0; 16]].concat());
            let mut kinds: Vec<_> = fake.keys.keys().map(|one| one.0).collect();
            kinds.sort();
            // The orders are protected with that of the data, and those for everyone with their own.
            let expected: &[u32] = match method {
                Some(Method::Sae) => &[PAIRWISE | PROTECTS, GROUP, GROUP, GROUP | PROTECTS],
                _ => &[PAIRWISE, group, group],
            };
            assert_eq!(kinds, expected);
        }
        assert!(world.fake.borrow().is_staying);

        world.station.leave();
        world.settle();
        let fake = world.fake.borrow();
        assert!(fake.peer.is_none() && fake.queues.is_empty() && !fake.is_staying);
        assert!(fake.network.is_none() && fake.place.is_none());
        // Before that, it was told that it was no longer in it.
        let (order, at) = if is_apart() {
            ((3, 0x08), 36)
        } else {
            ((1, 0x28), 100)
        };
        let all = fake.orders.iter().filter(|one| one.0 == order);
        let all: Vec<_> = all.map(|one| (one.1[4], one.1[at])).collect();
        assert_eq!(all, [(1, 0), (2, 1), (2, 0), (3, 0)]);
    }
}

#[test]
fn another_time() {
    // Coming in again, and when it no longer had to stay.
    let mut world = World::new(None);
    world.find();
    for _ in 0..3 {
        world.join();
        world.check_data();
        world.fake.borrow_mut().stop_staying();
        world.settle();
        world.station.leave();
        world.settle();
    }
    // It leaves one to go into the other, and does not leave the search halfway.
    world.join();
    world.station.scan(b"");
    world.settle();
    let network = world.station.networks()[0].clone();
    world.chip.perform(&Action::Join(network)).unwrap();
    assert!(world.fake.borrow().search.is_none());
    let all = world.chip.receive().unwrap();
    assert!(all.iter().any(|one| matches!(one, Report::Scanned)));
}

#[test]
fn a_network_that_goes_away() {
    let mut world = World::new(Some(Method::Password));
    world.find();
    world.join();
    for _ in 0..5 {
        world.wait(5000);
        let beacon = world.point.beacon();
        world.hear((beacon, false));
        world.settle();
    }
    // While it looks for others it does not hear it.
    world.station.scan(b"");
    world.wait(10_000);
    world.fake.borrow_mut().finish_search();
    world.wait(5000);
    assert_eq!(world.station.state(), State::Connected);
    world.wait(3000);
    assert_eq!(world.station.state(), State::Out);
    let lost = Event::Left(station::Reason::Lost);
    assert_eq!(world.events.last(), Some(&lost));
}

#[test]
fn a_program_that_fails() {
    let mut world = World::new(Some(Method::Password));
    world.find();
    world.join();
    world.station.scan(b"");
    world.settle();
    world.fake.borrow_mut().fall();
    assert_eq!(world.chip.receive().err(), Some(Failure::Fallen));
    // It does not start the first time that it is told to, and even so it is said what was lost.
    world.fake.borrow_mut().fails_to_start = 3;
    assert_eq!(world.chip.start(&file(), None), Err(Failure::Silent));
    world.chip.start(&file(), None).unwrap();
    let reports = world.chip.receive().unwrap();
    assert!(matches!(reports[..], [Report::Scanned, Report::Lost]));
    // It is as good as new.
    world.station.lost();
    world.station.scanned(0);
    world.settle();
    world.point.keys = None;
    (world.events, world.number) = (Vec::new(), 0);
    world.find();
    world.join();
    world.check_data();
}

#[test]
fn searches() {
    let (mut chip, fake) = started();
    chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
    let asked = fake.borrow().search.clone().unwrap();
    // It asks in each one, and says everything that it hears.
    assert_eq!((word(&asked, 4), half(&asked, 8)), (6, 0b1000_0110));
    assert_eq!(asked[12..20], [10, 10, 2, 8, 10, 0, 44, 1]);
    assert_eq!(asked[40..44], [110, 110, 0, 0]);
    assert_eq!(asked[44..48], [1 << 5, 31, 10, 2]);
    // Number 7 is not allowed here, nor are those from 149 on.
    let expected = (1..=13).filter(|&one| one != 7);
    let expected = expected.chain((36..=64).step_by(4));
    let expected = expected.chain((100..=140).step_by(4));
    assert_eq!(searched(&asked), expected.collect());
    // That it is of the first band is said in one place or in another.
    let [above, own] = if is_apart() { [1 << 6, 0] } else { [0, 1] };
    assert_eq!(asked[48..56], [1, 0, 0, above, 1, own, 1, 0]);
    assert_eq!(asked[48 + 12 * 8..][..8], [1, 0, 0, 0, 36, 0, 1, 0]);
    // Once.
    assert_eq!(asked[584..596], [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    // The question, and where each part of it is.
    let parts: Vec<_> = (0..5)
        .map(|at| (half(&asked, 596 + at * 4), half(&asked, 598 + at * 4)))
        .collect();
    assert_eq!(parts, [(0, 26), (26, 19), (45, 10), (0, 0), (55, 28)]);
    let question = &asked[616..616 + 512];
    let start = [&[0x40, 0, 0, 0][..], &[0xFF; 6], &OWN, &[0xFF; 6]].concat();
    assert_eq!(question[..22], start);
    assert_eq!(question[24..28], [0, 0, 1, 8]);
    assert_eq!(question[42..47], [3, 1, 0, 1, 8]);
    assert_eq!(question[55..57], [45, 26]);
    let name = &asked[1128..][..38];
    assert_eq!(name[..13], [&[0; 4][..], &[0, 7], b"Secreta"].concat());
    assert!(name[13..].iter().all(|&one| one == 0));

    // Another one meanwhile is the same one, and it does not wait forever.
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    fake.borrow_mut().now += 14_000;
    assert!(chip.receive().unwrap().is_empty());
    fake.borrow_mut().now += 1000;
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    assert!(fake.borrow().search.is_none());
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    let asked = fake.borrow().search.clone().unwrap();
    // For any, it only listens.
    assert_eq!(half(&asked, 8), 0b1000_1000_0110);
    assert_eq!(asked[48..52], [0, 0, 0, above]);
}

/// One with everything that this card knows how to do, and more.
fn fast(band: Band, number: u8) -> Network {
    let mut elements = vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36];
    if band != Band::Two {
        elements = vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108];
    }
    // It announces its keys every three beacons.
    elements.extend([5, 4, 0, 3, 0, 0]);
    // There are some old ones in it.
    elements.extend([42, 1, 0b10]);
    // Three antennas, and more width.
    elements.extend([
        45, 26, 0xEF, 0x01, 0x17, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0,
    ]);
    elements.extend([0; 13]);
    elements.extend([61, 22, number, 5, 3]);
    elements.extend([0; 19]);
    elements.extend([221, 24, 0x00, 0x50, 0xF2, 2, 1, 1, 0x80, 0]);
    elements.extend([0x03, 0xA4, 0, 0, 0x27, 0xA4, 0, 0]);
    elements.extend([0x42, 0x43, 0x5E, 0, 0x62, 0x32, 0x2F, 0]);
    Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel { band, number },
        signal: -50,
        kind: Kind::Open,
        abilities: 1 << 10 | 1,
        interval: 100,
        elements,
        seen: 0,
    }
}

fn enter(network: &Network) -> (Chip<Board>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = started();
    fake.borrow_mut().orders.clear();
    chip.perform(&Action::Join(network.clone())).unwrap();
    // When it said what is for everyone would come after two more.
    let mut beacon = [
        &[0x80, 0, 0, 0][..],
        &[0xFF; 6],
        &NETWORK,
        &NETWORK,
        &[0; 2],
    ]
    .concat();
    beacon.extend(0x1_0000_0000_u64.to_le_bytes());
    beacon.extend([100, 0, 1, 0, 5, 4, 2, 3, 0, 0]);
    fake.borrow_mut().hear(&Heard::default(), &beacon);
    chip.perform(&Action::Enter {
        number: 0xC005,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    chip.receive().unwrap();
    (chip, fake)
}

/// The same as in the next one, told in several orders.
#[test]
fn what_it_is_told_apart() {
    if !is_apart() {
        return;
    }
    let (_, fake) = enter(&fast(Band::Five, 100));
    let fake = fake.borrow();
    let asked: Vec<_> = fake.orders.iter().map(|one| one.0).collect();
    let meets = [
        (1, 0x08),
        (5, 0x08),
        (3, 0x08),
        (3, 0x09),
        (3, 0x09),
        (3, 0x09),
        (3, 0x0A),
        (5, 0x17),
        (3, 0x05),
    ];
    let enters = [
        (1, 0x08),
        (5, 0x08),
        (3, 0x0A),
        (3, 0x08),
        (3, 0x09),
        (1, 0xD1),
        (1, 0xD0),
        (1, 0xA9),
        (5, 0x0F),
        (5, 0x17),
        // It has no keys, and so there is nothing to wait for.
        (3, 0x0A),
        // And so it can already sleep.
        (1, 0x77),
        (1, 0xA9),
    ];
    assert_eq!(asked, [&meets[..], &enters].concat());

    let own = fake.network.as_ref().unwrap();
    let start = [&[0, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0][..], &OWN, &[0, 0]].concat();
    assert_eq!(own[..20], start);
    let rest: Vec<_> = (5..13).map(|at| word(own, at * 4)).collect();
    assert_eq!(rest, [1 << 2, 0, 0, 1, 1, 5, 0, 0]);

    let join = fake.join.as_ref().unwrap();
    assert_eq!([0, 4, 8, 12].map(|at| word(join, at)), [2, 0, 0, 0]);
    assert_eq!(join[16..22], OWN);
    // 6, 12 and 24 Mb/s are needed, its slots are the short ones, and there are old ones in it.
    let how: Vec<_> = (6..15).map(|at| word(join, at * 4)).collect();
    assert_eq!(how, [0b1_1110, 1, 0, 1, 0b1_0101, 0, 1, 0b111, 0b11]);
    let queue = |number: u8| match family() {
        Family::Newest => 1 << (number - 1),
        _ => 1 << number,
    };
    let [video, voice] = [94_u16 * 32, 47 * 32].map(u16::to_le_bytes);
    let waits = [
        [15, 0, 255, 3, 7, queue(1), 0, 0],
        [15, 0, 255, 3, 3, queue(2), 0, 0],
        [7, 0, 15, 0, 2, queue(3), video[0], video[1]],
        [3, 0, 7, 0, 2, queue(4), voice[0], voice[1]],
        [0; 8],
    ];
    assert_eq!(join[60..100], waits.concat());
    assert!(join[100..136].iter().all(|&one| one == 0));
    assert_eq!([word(join, 136), word(join, 140)], [100, 300]);
    assert!(join[144..].iter().all(|&one| one == 0));

    let (met, peer) = fake.peer.as_ref().unwrap();
    assert_eq!(*met, NETWORK);
    // Two at the same time, 4 µs, 64 KB, and it does not protect its orders.
    let how: Vec<_> = (7..17).map(|at| word(peer, at * 4)).collect();
    assert_eq!(how, [5, 0, 0, 1, 0, 0, 0, 5, 3, 128]);
    assert!(peer[68..].iter().all(|&one| one == 0));
    check_rest(&fake);
}

/// Until it is trusted, all its orders are taken as protected, and then, only if they are.
#[test]
fn when_it_is_trusted() {
    if !is_apart() {
        return;
    }
    for (method, protects) in [(Method::Password, 0), (Method::Sae, 1)] {
        let mut world = World::new(Some(method));
        world.find();
        world.join();
        let fake = world.fake.borrow();
        let all = fake.orders.iter().filter(|one| one.0 == (3, 0x0A));
        let all: Vec<_> = all.map(|one| word(&one.1, 36)).collect();
        assert!(all.len() >= 2 && all[..2] == [1, 1]);
        assert_eq!(all.last(), Some(&protects));
    }
}

/// It only sleeps when it has the keys, and it stops doing so when it leaves.
#[test]
fn when_it_sleeps() {
    let mut world = World::new(Some(Method::Password));
    world.find();
    world.fake.borrow_mut().orders.clear();
    world.join();
    {
        let fake = world.fake.borrow();
        let at = |order| fake.orders.iter().rposition(|one| one.0 == order);
        let key = if has_others() { (1, 0x17) } else { (5, 0x18) };
        assert!(at((1, 0x77)) > at(key));
        let all = fake.orders.iter().filter(|one| one.0 == (1, 0xA9));
        assert_eq!(all.map(|one| one.1[4]).collect::<Vec<_>>(), [0, 3]);
    }
    world.station.leave();
    world.settle();
    let fake = world.fake.borrow();
    assert_eq!(fake.has(1, 0x77).unwrap(), &[0; 4]);
    assert_eq!(fake.has(1, 0xA9).unwrap()[4], 0);
}

#[test]
fn what_it_is_told_of_a_network() {
    if is_apart() {
        return;
    }
    let (_, fake) = enter(&fast(Band::Five, 100));
    let fake = fake.borrow();
    let asked: Vec<_> = fake.orders.iter().map(|one| one.0).collect();
    let meets = [
        (1, 0x08),
        (5, 0x08),
        (1, 0x28),
        (1, 0x2B),
        (1, 0x18),
        if is_new() { (1, 0x1D) } else { (5, 0x17) },
        (3, 0x05),
    ];
    let enters = [
        (1, 0x08),
        (5, 0x08),
        (1, 0x18),
        (1, 0x28),
        (1, 0xD1),
        (1, 0xD0),
        (1, 0xA9),
        (5, 0x0F),
        // The queue of the data.
        if is_new() { (1, 0x1D) } else { (5, 0x17) },
        // It has no keys, and so it can already sleep.
        (1, 0x77),
        (1, 0xA9),
    ];
    assert_eq!(asked, [&meets[..], &enters].concat());

    let place = fake.place.as_ref().unwrap();
    assert_eq!(
        place[..16],
        [0, 0, 0, 0, 2, 0, 0, 0, 100, 0, 0, 0, 0, 1, 0, 0]
    );
    // Its two antennas, both when it saves power and when it does not.
    assert_eq!(word(&fake.reception, 4), 3 << 1 | 2 << 10 | 2 << 12);
    assert_eq!(word(fake.has(3, 5).unwrap(), 12), 900);
    let (met, peer) = fake.peer.as_ref().unwrap();
    assert_eq!(*met, NETWORK);
    // 40 MHz, 64 KB with 4 µs, and two at the same time.
    assert_eq!(word(peer, 20), 1 << 26 | 1 << 28 | 3 << 19 | 5 << 23);
    assert_eq!(word(peer, 24), 3 << 26 | 3 << 28 | 0xF << 19 | 7 << 23);

    let own = fake.network.as_ref().unwrap();
    assert_eq!(own.len(), 148);
    let start: Vec<_> = (0..4).map(|at| word(own, at * 4)).collect();
    assert_eq!(start, [0, 2, 5, 0]);
    assert_eq!((&own[16..22], &own[24..30]), (&OWN[..], &NETWORK[..]));
    // 6, 12 and 24 Mb/s are needed.
    assert_eq!([word(own, 32), word(own, 36)], [1, 0b1_0101]);
    assert_eq!(word(own, 40), 1 << 3 | 1 << 23 | 1 << 24);
    let how: Vec<_> = (11..15).map(|at| word(own, at * 4)).collect();
    // It is told of everything that is for groups, and its slots are the short ones.
    assert_eq!(how, [0, 1 << 4, 1 << 2, 0b11]);
    assert_eq!(own[60..68], [0; 8]);
    // That of the background, the usual one, that of video and that of voice.
    assert_eq!(own[68..76], [15, 0, 255, 3, 7, 1 << 1, 0, 0]);
    assert_eq!(own[76..84], [15, 0, 255, 3, 3, 1 << 2, 0, 0]);
    let [low, high] = (94_u16 * 32).to_le_bytes();
    assert_eq!(own[84..92], [7, 0, 15, 0, 2, 1 << 3, low, high]);
    let [low, high] = (47_u16 * 32).to_le_bytes();
    assert_eq!(own[92..100], [3, 0, 7, 0, 2, 1 << 4, low, high]);
    let rest: Vec<_> = (25..37).map(|at| word(own, at * 4)).collect();
    let next = 2 * 100 * 1024;
    let expected = [1, 1000 + next, next, 1, 100, 0, 300, 0, 10, 5, 1000, 0];
    assert_eq!(rest, expected);

    check_rest(&fake);
}

/// What is told in the same way in all the families.
fn check_rest(fake: &Fake) {
    let kept = fake.has(1, 0xD1).unwrap();
    assert_eq!(
        [0, 4, 8, 12].map(|at| word(kept, at)),
        [1, 4096, 8192, 1_000_000]
    );
    let limits: Vec<_> = (13..23).map(|at| word(kept, at * 4)).collect();
    assert_eq!(
        limits,
        [2016, 320, 2016, 320, 10016, 2016, 2016, 320, 2016, 320]
    );
    let groups = [&[1, 0, 0, 1][..], &NETWORK, &[0, 0]].concat();
    assert_eq!(fake.has(1, 0xD0).unwrap(), &groups);
    assert_eq!(fake.has(1, 0x77).unwrap(), &[1, 0, 0, 0]);
    let power = fake.has(1, 0xA9).unwrap();
    assert_eq!(power[..8], [0, 0, 0, 0, 3, 0, 25, 0]);
    assert_eq!([8, 12].map(|at| word(power, at)), [100_000; 2]);
    assert_eq!(power[16..], [0; 24]);
    let speeds = fake.has(5, 0x0F).unwrap();
    assert_eq!(
        speeds[..12],
        [0, 0, 0, 0, 1, 1, 0b11, 0b11, 2, 0, 0xF0, 0x0F]
    );
    let rest = [255, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0xFF, 14, 0, 0];
    assert_eq!(speeds[12..], rest);
}

/// One of 802.11ac with 80 MHz.
fn wide(number: u8, how: u8) -> Network {
    let mut network = fast(Band::Five, number);
    let place = wifi::element::find(&network.elements, 61).unwrap().whole;
    let at = place.as_ptr().addr() - network.elements.as_ptr().addr();
    let size = place.len();
    network.elements.drain(at..at + size);
    let rest = [61, 3, number, how, 0, 192, 5, 1, 0, 0, 0, 0];
    network.elements.extend(rest);
    let ability = [0xB2, 0x79, 0x8B, 0x03, 0xEA, 0xFF, 0, 0, 0xEA, 0xFF, 0, 0];
    network.elements.extend([191, 12]);
    network.elements.extend(ability);
    network
}

#[test]
fn a_wide_network() {
    for (number, how, far) in [(36, 5, 1), (40, 7, 0), (44, 5, 4), (48, 7, 5)] {
        let (_, fake) = enter(&wide(number, how));
        let fake = fake.borrow();
        let place = fake.place.as_ref().unwrap();
        assert_eq!(place[8..16], [number, 0, 0, 0, 0, 2, far, 0]);
        let peer = &fake.peer.as_ref().unwrap().1;
        let expected = 0b11 << 26 | 1 << 28 | 7 << 19 | 5 << 23;
        match is_apart() {
            true => assert_eq!([40, 56, 60].map(|at| word(peer, at)), [1, 5, 7]),
            false => assert_eq!(word(peer, 20), expected),
        }
        let speeds = fake.has(5, 0x0F).unwrap();
        assert_eq!(speeds[4..10], [2, 2, 0b11, 0b111, 2, 0]);
        let speeds = [12, 14, 18, 20].map(|at| half(speeds, at));
        assert_eq!(speeds, [0x3FF, 0, 0x3FF, 0]);
    }
}

#[test]
fn several_that_come_in_a_row() {
    let (mut chip, fake) = enter(&wide(36, 5));
    let say = |chip: &mut Chip<Board>, body: &[u8]| {
        let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0, 0]].concat();
        let frame = [&start[..], body].concat();
        fake.borrow_mut().hear(&Heard::default(), &frame);
        assert!(chip.receive().unwrap().is_empty());
        let sent = std::mem::take(&mut fake.borrow_mut().sent);
        sent.into_iter().map(|one| one.1).collect::<Vec<_>>()
    };
    let asks = [3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0];
    let answers = say(&mut chip, &asks);
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0][24..], [3, 1, 9, 0, 0, 2 | 5 << 2, 16, 0, 0]);
    let row = fake.borrow().has(5, 0x16).unwrap().clone();
    assert_eq!(row[8..], [5, 0, 0, 0, 5, 0, 64, 0]);
    let mut hear = |order: u8| {
        let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        let frame = [&start[..], &[order << 4, 0, 5, 0], b"data"].concat();
        fake.borrow_mut().hear(&Heard::default(), &frame);
        let order = |(frame, _): (Vec<u8>, station::Heard)| frame[22] >> 4;
        read(&mut chip).into_iter().map(order).collect::<Vec<_>>()
    };
    assert_eq!(hear(5), [5]);
    assert!(hear(7).is_empty());
    assert_eq!(hear(6), [6, 7]);
    // It ends, and another one is still there when it leaves.
    assert!(say(&mut chip, &[3, 2, 0, 1 << 3 | 5 << 4, 1, 0]).is_empty());
    assert!(fake.borrow().rows.is_empty());
    say(&mut chip, &asks);
    assert_eq!(fake.borrow().rows.len(), 1);
    chip.perform(&Action::Leave).unwrap();
    let fake = fake.borrow();
    assert!(fake.rows.is_empty() && fake.queues.is_empty() && fake.peer.is_none());
}

#[test]
fn an_old_one() {
    let mut network = fast(Band::Two, 6);
    network.abilities = 1 | 1 << 5;
    // Only the speeds, which are those of 802.11b and some more.
    network.elements.truncate(10);
    let (_, fake) = enter(&network);
    let fake = fake.borrow();
    let place = fake.place.as_ref().unwrap();
    assert_eq!(place[8..16], [6, 0, 0, 0, 1, 0, 0, 0]);
    // It listens as when it met it.
    assert_eq!(word(&fake.reception, 4), 3 << 1 | 1 << 10 | 1 << 12);
    let peer = &fake.peer.as_ref().unwrap().1;
    // 1, 2 and 6 Mb/s are needed. Its start is the short one, and its slots are the long ones.
    if is_apart() {
        let join = fake.join.as_ref().unwrap();
        let how: Vec<_> = (9..15).map(|at| word(join, at * 4)).collect();
        assert_eq!(how, [0b11, 1, 1, 0, 0, 1]);
        assert_eq!([40, 56, 60].map(|at| word(peer, at)), [0; 3]);
    } else {
        let own = fake.network.as_ref().unwrap();
        assert_eq!([word(own, 32), word(own, 36)], [0b11, 1]);
        let how: Vec<_> = (10..15).map(|at| word(own, at * 4)).collect();
        assert_eq!(how, [0, 1 << 5, 0, 1 << 2, 1]);
        assert_eq!(word(peer, 20), 0);
    }
    let speeds = fake.has(5, 0x0F).unwrap();
    assert_eq!(speeds[..12], [0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0xFF, 0]);
    assert_eq!(speeds[12..24], [0; 12]);
}

#[test]
fn without_its_beacons() {
    // It does not wait forever for them.
    let (mut chip, fake) = started();
    chip.perform(&Action::Join(fast(Band::Five, 36))).unwrap();
    let start = fake.borrow().now;
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    assert!((300..400).contains(&(fake.borrow().now - start)));
    let fake = fake.borrow();
    let own = fake.network.as_ref().unwrap();
    // Those that are told of it apart find out on their own.
    match is_apart() {
        true => assert_eq!(word(own, 36), 1),
        false => assert_eq!([100, 104, 108, 112].map(|at| word(own, at)), [1, 0, 0, 0]),
    }
}

#[test]
fn what_goes_out() {
    let (mut chip, fake) = enter(&fast(Band::Two, 1));
    let mut send = |frame: Vec<u8>, is_protected| {
        let action = Action::Send {
            frame,
            is_protected,
        };
        chip.perform(&action).unwrap();
        fake.borrow_mut().sent.pop().unwrap()
    };
    let start = |kind: u8| [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat();
    let logical = [0xAA, 0xAA, 3, 0, 0, 0];

    let data = [&start(0x88)[..], &[0, 0], &logical, &[8, 0], b"hola"].concat();
    let (about, frame) = send(data.clone(), true);
    assert_eq!((frame[1], &frame[2..]), (0x41, &data[2..]));
    assert_eq!(half(&about, 2), 13 << 8 | 1 << 13);
    assert_eq!((word(&about, 4), word(&about, 16)), (0, 0));

    // Those of the keys go before the others and at the slowest speed, which here is that of 1 Mb/s.
    let keys = [&start(0x88)[..], &[0, 0], &logical, &[0x88, 0x8E], b"hola"].concat();
    let (about, _) = send(keys, false);
    assert_eq!((word(&about, 4), word(&about, 16)), (0b111, 1 << 14));
    let farewell = [&start(0xC0)[..], &[3, 0]].concat();
    let (about, frame) = send(farewell, true);
    assert_eq!(frame[1] & 0x40, 0x40);
    assert_eq!((word(&about, 4), word(&about, 16)), (1, 1 << 14));
}

fn read(chip: &mut Chip<Board>) -> Vec<(Vec<u8>, station::Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

#[test]
fn what_comes_in() {
    let (mut chip, fake) = enter(&fast(Band::Five, 36));
    let hear = |heard: Heard, frame: &[u8]| fake.borrow_mut().hear(&heard, frame);
    let frame = |order: u8, flags: u8, priority: u8| {
        let start = [&[0x88, flags, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0, priority, 0], b"what it says"].concat()
    };
    let hidden = |order: u8, flags: u8, number: u64| {
        let mut frame = frame(order, flags, 0);
        let start = [&start_of(number, 0)[..], &[0xEE; 2]].concat();
        frame.splice(26..26, start);
        frame
    };
    let decrypted = Heard {
        flags: IS_FILLED,
        state: WHOLE | DECRYPTED,
        channel: 157,
        signal: [0, 60],
        ..Heard::default()
    };
    hear(decrypted, &hidden(1, 0x42, 1));
    let (arrived, heard) = read(&mut chip).pop().unwrap();
    let channel = Channel {
        band: Band::Five,
        number: 157,
    };
    assert_eq!(arrived, frame(1, 0x42, 0));
    assert_eq!((heard.channel, heard.signal), (channel, -60));
    assert!(heard.was_protected);

    // What is broken, or has not been decrypted, does not arrive.
    let bad = [
        DECRYPTED | 0b01,
        DECRYPTED | 0b10,
        WHOLE,
        WHOLE | 2 << 8,
        WHOLE | DECRYPTED & !(1 << 6),
        WHOLE | DECRYPTED & !(1 << 11),
        // With another encryption.
        WHOLE | DECRYPTED | 1 << 8,
    ];
    for state in bad {
        hear(Heard { state, ..decrypted }, &hidden(2, 0x42, 50));
        assert!(read(&mut chip).is_empty(), "{state:x}");
    }

    // The same number, or a lower one, is a repetition.
    let mut arrives = |number: u64, order: u8, flags: u8, which: u8| {
        let mut heard = decrypted;
        if which != 0 {
            heard.flags |= HAS_SEVERAL;
            // From the first one, and the last one says so.
            heard.which = (which - 1) | if which == 3 { 0x80 } else { 0 };
        }
        hear(heard, &hidden(order, flags, number));
        read(&mut chip).len()
    };
    assert_eq!(arrives(2, 3, 0x42, 0), 1);
    assert_eq!(arrives(2, 4, 0x42, 0), 0);
    assert_eq!(arrives(1, 5, 0x42, 0), 0);
    assert_eq!(arrives(0x1_0000_0000, 6, 0x42, 0), 1);
    assert_eq!(arrives(3, 7, 0x42, 0), 0);
    // Those that come inside the same one have the same number.
    let next = 0x1_0000_0001;
    let whole = [1, 2, 3].map(|which| arrives(next, 8, 0x42, which));
    assert_eq!(whole, [1, 1, 1]);
    // And the whole of it again is none.
    let whole = [1, 2, 3].map(|which| arrives(next, 8, 0x4A, which));
    assert_eq!(whole, [0, 0, 0]);

    // Without encryption, only the order number says it.
    let mut arrives = |order: u8, flags: u8| {
        hear(Heard::default(), &frame(order, flags, 0));
        read(&mut chip).len()
    };
    assert_eq!(
        [arrives(9, 2), arrives(9, 0xA), arrives(10, 0xA)],
        [1, 0, 1]
    );
    // It no longer says that there are several inside.
    let heard = Heard {
        flags: HAS_SEVERAL,
        ..Heard::default()
    };
    hear(heard, &frame(11, 2, 0x80));
    assert_eq!(read(&mut chip)[0].0, frame(11, 2, 0));
    // Nobody has heard how strong it was.
    let heard = Heard {
        signal: [0, 0],
        channel: 14,
        ..Heard::default()
    };
    hear(heard, &frame(12, 2, 0));
    let (_, heard) = read(&mut chip).pop().unwrap();
    assert_eq!((heard.signal, heard.channel.band), (-100, Band::Two));
}

#[test]
fn garbage() {
    let (mut chip, fake) = enter(&fast(Band::Five, 36));
    for flags in [0, IS_FILLED, HAS_SEVERAL, IS_FILLED | HAS_SEVERAL] {
        for (checks, state) in [(0, WHOLE), (0, WHOLE | DECRYPTED), (4, WHOLE | DECRYPTED)] {
            for (size, byte) in (0..60).flat_map(|size| [(size, 0x88), (size, 0x80), (size, 0xC8)])
            {
                let heard = Heard {
                    flags,
                    checks,
                    state,
                    which: 1,
                    ..Heard::default()
                };
                fake.borrow_mut().hear(&heard, &vec![byte; size]);
            }
            for _ in 0..3 {
                chip.receive().unwrap();
            }
        }
    }
}

#[test]
fn keys_start_where_they_are() {
    let (mut chip, fake) = enter(&fast(Band::Five, 36));
    let install = |chip: &mut Chip<Board>, kind, number, sequence| {
        let key = Key {
            kind,
            number,
            key: [number + 1; 16],
            signing: None,
            sequence,
        };
        chip.perform(&Action::Install(key)).unwrap();
    };
    install(&mut chip, KeyKind::Group, 1, [5, 1, 0, 0, 0, 0]);
    install(&mut chip, KeyKind::Management, 4, [7, 0, 0, 0, 0, 0]);
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let keys = fake.borrow().keys.clone();
    let key = |byte: u8, first: u8, second: u8| {
        let used = [&[first, second][..], &[0; 6 + 8]].concat();
        [&[byte; 16][..], &[0; 16 + 16], &used].concat()
    };
    // The new family is not told where that of the data starts, but it is known here.
    let start = if has_others() { [0, 0] } else { [5, 1] };
    assert_eq!(keys[&(GROUP, 1)], key(2, start[0], start[1]));
    assert_eq!(keys[&(GROUP | PROTECTS, 4)], key(5, 7, 0));
    assert_eq!(keys[&(PAIRWISE, 0)], key(1, 0, 0));
    let mut arrives = |value: u64, key: u8| {
        let to = wifi::EVERYONE;
        let start = [&[8, 0x42, 0, 0][..], &to, &NETWORK, &OTHER, &[0, 0]].concat();
        let heard = Heard {
            state: WHOLE | DECRYPTED,
            ..Heard::default()
        };
        let frame = [&start[..], &start_of(value, key)].concat();
        fake.borrow_mut().hear(&heard, &frame);
        read(&mut chip).len()
    };
    let is_new = [
        arrives(261, 1),
        arrives(262, 1),
        arrives(1, 2),
        arrives(262, 1),
    ];
    assert_eq!(is_new, [0, 1, 1, 0]);
}

/// With TKIP, only what goes to everyone, and well signed.
#[test]
fn an_old_key_for_everyone() {
    let (mut chip, fake) = enter(&fast(Band::Five, 36));
    let key = Key {
        kind: KeyKind::Group,
        number: 1,
        key: [2; 16],
        signing: Some(OLD_SIGNING),
        sequence: [5, 1, 0, 0, 0, 0],
    };
    chip.perform(&Action::Install(key)).unwrap();
    let own = fake.borrow().keys[&(OLD_GROUP, 1)].clone();
    assert_eq!(own[..16], [2; 16]);
    assert_eq!(own[32..48], OLD_SIGNING);
    let mut arrives = |value: u64, state: u32, to: Mac| {
        let start = [&[8, 0x42, 0, 0][..], &to, &NETWORK, &OTHER, &[0, 0]].concat();
        let heard = Heard {
            state: WHOLE | state,
            ..Heard::default()
        };
        let frame = [&start[..], &old_start_of(value, 1), b"hola"].concat();
        fake.borrow_mut().hear(&heard, &frame);
        let arrived = read(&mut chip);
        assert!(arrived.iter().all(|one| one.0[24..] == *b"hola"));
        arrived.len()
    };
    let everyone = wifi::EVERYONE;
    // It had already been used up to number 261.
    assert_eq!(arrives(261, OLD_DECRYPTED, everyone), 0);
    assert_eq!(arrives(262, OLD_DECRYPTED, everyone), 1);
    assert_eq!(arrives(262, OLD_DECRYPTED, everyone), 0);
    assert_eq!(arrives(263, OLD_DECRYPTED, OWN), 0);
    // Its check, or its signature, is wrong.
    assert_eq!(arrives(263, OLD_DECRYPTED & !(1 << 5), everyone), 0);
    assert_eq!(arrives(263, OLD_DECRYPTED & !(1 << 6), everyone), 0);
    assert_eq!(arrives(263, OLD_DECRYPTED, everyone), 1);
}
