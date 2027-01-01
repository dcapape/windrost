//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;

use fake::orders::{Entered, Order as Asked};
use fake::{Air, CCMP, Dice, InSlot, Kind as Card, Name, OWN, Shared as Fake, TKIP, started};
use wifi::security::{Kind, Method};
use wifi::station::{Action, Event, Heard, Key, KeyKind, Network, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;
use wifi_qualcomm_ax::Failure;

type Chip = wifi_qualcomm_ax::Chip<InSlot>;

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
/// The frames that it can have before they go out.
const OUT: usize = 256;
const OTHER: Mac = [2, 0, 0, 0, 0, 7];

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

struct World {
    chip: Chip,
    fake: Fake,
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
    fn new(card: Card, method: Option<Method>) -> Self {
        let (chip, fake) = started(card);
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

    /// What the network sends goes through the chip, which decrypts what it has the key of.
    fn hear(&mut self, (mut frame, is_protected): Sent) {
        self.order += 1;
        frame[22..24].copy_from_slice(&(self.order << 4).to_le_bytes());
        let mut air = Air::new(&frame);
        if is_protected {
            self.number += 1;
            air.frame[1] |= 0x40;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            let key = match is_for_all {
                true => keys.group.key,
                false => keys.keys.as_ref().unwrap().data,
            };
            let is_old = is_for_all && self.point.has_old_group;
            let fake = self.fake.borrow();
            let own = fake.program.keys.iter().find(|one| one.data[..16] == key);
            let own = own.expect("it does not have that key");
            assert_eq!(own.flags, u32::from(is_for_all));
            assert_eq!(own.cipher, if is_old { 2 } else { 4 });
            if is_old {
                let (sent, received) = OLD_SIGNING.split_at(8);
                assert_eq!(own.data[16..], [received, sent].concat());
            }
            let kind = if is_old { TKIP } else { CCMP };
            // That of everyone had already been used when this computer came in.
            let number = self.number + if is_for_all { 1000 } else { 0 };
            air.encryption = Some((kind, own.number as u8, number));
        }
        self.fake.borrow_mut().hear(&air);
    }

    /// Gives the network what has gone out.
    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().program.sent);
        for one in sent {
            for answer in self.point.receive(&one.frame) {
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
            let way = wifi::station::Way::Open;
            assert!(self.station.join(NETWORK, way, now));
        }
        self.settle();
        assert_eq!(self.station.state(), State::Connected, "{:?}", self.events);
    }

    fn check_data(&mut self) {
        let out = [&OTHER[..], &OWN, &[8, 0], b"hola"].concat();
        assert!(self.station.send(&out));
        self.settle();
        assert_eq!(std::mem::take(&mut self.point.arrived), [out]);
        for to in [OWN, wifi::EVERYONE] {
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
    for card in Card::ALL {
        for (method, has_old_group) in all.into_iter().chain([old]) {
            whole_connection(card, method, has_old_group);
        }
    }
}

fn whole_connection(card: Card, method: Option<Method>, has_old_group: bool) {
    let mut world = World::new(card, method);
    world.point.has_old_group = has_old_group;
    world.find();
    world.join();
    world.check_data();
    assert!(world.fake.borrow().program.is_allowed);
    let Some(_) = method else {
        return;
    };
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
    let is_new = |one: &fake::orders::Installed| one.number == 2 && one.data[..16] == [0x22; 16];
    assert!(world.fake.borrow().program.keys.iter().any(is_new));

    world.station.leave();
    world.settle();
    let program = &world.fake.borrow().program;
    assert!(program.peer.is_none() && program.place.is_none() && !program.is_up);
}

#[test]
fn a_network_that_goes_away() {
    for card in Card::EACH {
        let mut world = World::new(card, Some(Method::Password));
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
        let lost = Event::Left(wifi::station::Reason::Lost);
        assert_eq!(world.events.last(), Some(&lost));
    }
}

#[test]
fn a_program_that_fails() {
    for card in Card::EACH {
        let mut world = World::new(card, Some(Method::Password));
        world.find();
        world.join();
        world.station.scan(b"");
        world.settle();
        world.fake.borrow_mut().fall();
        assert_eq!(world.chip.receive().err(), Some(Failure::Fallen));
        let files = world.fake.borrow().files.all.clone();
        world.chip.start(&files).unwrap();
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
}

fn last(fake: &Fake) -> fake::orders::Search {
    let fake = fake.borrow();
    let search = fake.program.orders.iter().rev().find_map(|one| match one {
        Asked::Search(search) => Some(search.clone()),
        _ => None,
    });
    search.unwrap()
}

#[test]
fn searches() {
    for card in Card::EACH {
        let (mut chip, fake) = started(card);
        chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
        let asked = last(&fake);
        assert_eq!((asked.number, &asked.name[..]), (0xA001, &b"Secreta"[..]));
        assert_eq!(asked.channels.len(), 36);
        assert_eq!(asked.channels[..2], [2412, 2417]);
        assert_eq!((asked.channels[10], asked.channels[11]), (2462, 5180));
        assert_eq!(asked.times, [50, 150, 50, 500]);
        assert_eq!((asked.events, asked.longest), (0x5F, 14_000));
        assert_eq!(asked.how, 1 << 4);
        assert_eq!(asked.elements[..6], [1, 8, 2, 4, 11, 22]);
        // Another one meanwhile is the same one, and it does not wait forever.
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        fake.borrow_mut().now += 14_000;
        assert!(chip.receive().unwrap().is_empty());
        fake.borrow_mut().now += 1000;
        assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
        assert!(fake.borrow().program.search.is_none());
        // The end of the last one is not that of this one.
        chip.perform(&Action::Scan(vec![b'a'; 40])).unwrap();
        assert_eq!((last(&fake).number, last(&fake).name.len()), (0xA002, 0));
        fake.borrow_mut().say_search(2, 0xA001, 0);
        assert!(chip.receive().unwrap().is_empty());
        fake.borrow_mut().finish_search();
        assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
        // It does not say that it has stopped.
        fake.borrow_mut().how.is_mute = Some(|one| matches!(one, Asked::StopSearch(_)));
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        fake.borrow_mut().now += 15_000;
        assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    }
}

/// One with everything that this card knows how to do, and more.
fn fast(band: Band, number: u8) -> Network {
    let mut elements = vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36];
    if band != Band::Two {
        elements = vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108];
    }
    // It announces its keys every three beacons.
    elements.extend([5, 4, 0, 3, 0, 0]);
    // Three antennas, and more width.
    elements.extend([
        45, 26, 0xEF, 0x01, 0x17, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0,
    ]);
    elements.extend([0; 13]);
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

fn enter(card: Card, network: &Network) -> (Chip, Fake) {
    let (mut chip, fake) = started(card);
    fake.borrow_mut().program.orders.clear();
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    (chip, fake)
}

fn entered(fake: &Fake) -> Entered {
    fake.borrow().program.entered.clone().unwrap()
}

#[test]
fn what_it_is_told_of_a_network() {
    for card in Card::EACH {
        let (_, fake) = enter(card, &fast(Band::Five, 100));
        let own = entered(&fake);
        let fake = fake.borrow();
        let expected = Entered {
            mac: NETWORK,
            number: 5,
            // It is let in, with priorities, of 802.11n, and with more than one antenna.
            flags: 1 | 1 << 1 | 1 << 12 | 1 << 16 | 1 << 21,
            abilities: 1 << 10 | 1,
            listens: own.listens,
            faster: own.faster,
            in_a_row: 0xFFFF,
            pause: 4,
            speed_flags: own.speed_flags,
            speeds: vec![12, 18, 24, 36, 48, 72, 96, 108],
            faster_speeds: (0..16).collect(),
            antennas: 2,
            fastest: 0,
            mode: 4,
            fastest_speeds: own.fastest_speeds,
        };
        assert_eq!(own, expected);
        assert_eq!(own.speed_flags & 0b1111, 1 << 3 | 1 << 2 | 1);
        assert_eq!(own.fastest_speeds[..4], [0; 4]);
        let told = fake.asked(|one| matches!(one, Asked::Start { .. }));
        let [
            Asked::Start {
                is_again: false,
                interval: 100,
                every: 3,
                antennas: [2, 2],
                channel,
                ..
            },
        ] = &told[..]
        else {
            panic!("{told:?}");
        };
        assert_eq!((channel.frequency, channel.middle), (5500, 5500));
        assert_eq!((channel.mode, channel.power), (4, 20));
        let waits = fake.asked(|one| matches!(one, Asked::Waits(_)));
        let expected = [
            [15, 1023, 3, 0],
            [15, 1023, 7, 0],
            [7, 15, 2, 94],
            [3, 7, 2, 47],
        ];
        assert_eq!(waits.last(), Some(&Asked::Waits(expected)));
        // Short slots, and a long preamble.
        for (which, value) in [(7, 2), (8, 1)] {
            let is_one = |one: &Asked| *one == Asked::SetOwn(which, value);
            assert_eq!(fake.asked(is_one).len(), 1);
        }
        assert!(fake.program.is_allowed && fake.program.is_up);
    }
}

#[test]
fn the_other_band() {
    for card in [Card::New21, Card::Last] {
        let mut network = fast(Band::Two, 6);
        network.abilities = 1;
        // There is somebody old around.
        network.elements.extend([42, 1, 0b11]);
        let (_, fake) = enter(card, &network);
        let own = entered(&fake);
        // Those of 802.11b are said in another way.
        assert_eq!(own.speeds[..5], [0x82, 0x84, 0x8B, 0x96, 12]);
        assert_eq!((own.mode, own.antennas, own.flags >> 21 & 1), (5, 2, 1));
        assert_eq!(own.faster_speeds.len(), 16);
        let fake = fake.borrow();
        for (which, value) in [(7, 1), (8, 1), (0x2C, 0x21), (0x1A, 1)] {
            let is_one = |one: &Asked| *one == Asked::SetOwn(which, value);
            assert_eq!(fake.asked(is_one).len(), 1, "{which:x}");
        }
        // One of only 802.11b.
        network
            .elements
            .splice(..10, [1, 4, 0x82, 0x84, 0x8B, 0x96]);
        drop(fake);
        let (mut chip, fake) = started(card);
        chip.perform(&Action::Join(network)).unwrap();
        chip.perform(&Action::Enter {
            number: 1,
            elements: Vec::new(),
            has_priorities: false,
        })
        .unwrap();
        let own = entered(&fake);
        assert_eq!((own.mode, own.flags, own.speeds.len()), (2, 1, 4));
    }
}

/// One of 802.11ac with 80 MHz, and three antennas.
fn wide(number: u8, how: u8) -> Network {
    let mut network = fast(Band::Five, number);
    let rest = [61, 3, number, how, 0, 192, 5, 1, 0, 0, 0, 0];
    network.elements.extend(rest);
    let ability = [0xB2, 0x79, 0x8B, 0x03, 0xEA, 0xFF, 0, 0, 0xEA, 0xFF, 0, 0];
    network.elements.extend([191, 12]);
    network.elements.extend(ability);
    network
}

#[test]
fn a_wide_network() {
    for card in Card::EACH {
        let (mut chip, fake) = enter(card, &wide(40, 7));
        {
            let own = entered(&fake);
            let fake = fake.borrow();
            let place = fake.program.place.unwrap();
            assert_eq!((place.frequency, place.middle), (5200, 5210));
            assert_eq!((own.mode, place.mode), (10, 10));
            let wide = 1 << 13 | 1 << 25 | 1 << 26;
            assert_eq!(own.flags & wide, wide);
            assert_eq!(own.speed_flags & 0b1110, 0b1110);
            assert_eq!(own.antennas, 2);
            // Up to the fastest one with each antenna, and none with the rest.
            assert_eq!(own.fastest_speeds[..4], [0, 0xFFFA | 1 << 24, 0, 0xFFFA]);
            assert!(own.in_a_row >= 0xFFFF);
        }
        // It goes to only its own channel, and says it several times.
        let mut now = wide(40, 0);
        let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
        now.elements.splice(..0, [0; 14]);
        let beacon = [&start[..], &now.elements].concat();
        for expected in [0, 0, 1] {
            fake.borrow_mut().hear(&Air::new(&beacon));
            let all = chip.receive().unwrap();
            let lost = all.iter().filter(|one| matches!(one, Report::Lost));
            assert_eq!(lost.count(), expected);
        }
        assert!(fake.borrow().program.peer.is_none());
    }
}

/// What it says when it lets this computer in is not what it had announced.
#[test]
fn a_network_that_changes_its_width() {
    for card in [Card::New21, Card::Last] {
        let (mut chip, fake) = started(card);
        chip.perform(&Action::Join(fast(Band::Five, 36))).unwrap();
        assert_eq!(fake.borrow().program.place.unwrap().mode, 4);
        let all = wide(36, 5).elements;
        chip.perform(&Action::Enter {
            number: 1,
            elements: all.clone(),
            has_priorities: true,
        })
        .unwrap();
        let place = fake.borrow().program.place.unwrap();
        assert_eq!((place.middle, place.mode), (5210, 10));
        // And without priorities, there is none of this.
        let network = Network {
            elements: all,
            ..fast(Band::Five, 36)
        };
        chip.perform(&Action::Join(network)).unwrap();
        chip.perform(&Action::Enter {
            number: 1,
            elements: Vec::new(),
            has_priorities: false,
        })
        .unwrap();
        let place = fake.borrow().program.place.unwrap();
        assert_eq!(
            (place.middle, place.mode, entered(&fake).mode),
            (5180, 0, 0)
        );
    }
}

fn key(kind: KeyKind, number: u8) -> Key {
    Key {
        kind,
        number,
        key: [number + 1; 16],
        signing: None,
        sequence: [0; 6],
    }
}

fn start(kind: u8, flags: u8) -> Vec<u8> {
    [&[kind, flags, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat()
}

#[test]
fn what_goes_out() {
    for card in Card::ALL {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        let install = Action::Install(key(KeyKind::Pairwise, 0));
        chip.perform(&install).unwrap();
        let mut send = |frame: &[u8], is_protected| {
            let action = Action::Send {
                frame: frame.into(),
                is_protected,
            };
            chip.perform(&action).unwrap();
            chip.receive().unwrap();
            fake.borrow_mut().program.sent.pop()
        };
        let header = [0xAA, 0xAA, 3, 0, 0, 0];
        for size in [0, 1, 17, 18, 19, 1000, 1500] {
            let body = vec![7; size];
            let data = [&start(0x88, 1)[..], &[5, 0], &header, &[8, 0], &body].concat();
            for is_protected in [true, false] {
                let sent = send(&data, is_protected).unwrap();
                assert_eq!((sent.is_protected, sent.priority), (is_protected, 5));
                assert_eq!(sent.frame[1], if is_protected { 0x41 } else { 1 });
                assert_eq!((sent.frame[0], &sent.frame[2..]), (0x88, &data[2..]));
            }
        }
        // Without a priority of its own.
        let data = [&start(8, 1)[..], &header, &[8, 0], b"hola"].concat();
        let usual = if card == Card::Last { 0 } else { 16 };
        assert_eq!(send(&data, true).unwrap().priority, usual);

        let farewell = [&start(0xC0, 0)[..], &[3, 0]].concat();
        for is_protected in [true, false] {
            let sent = send(&farewell, is_protected).unwrap();
            assert_eq!(sent.frame[1] & 0x40 != 0, is_protected);
            assert_eq!(sent.frame[2..], farewell[2..]);
        }
        // What is too long, or is not a frame, does not go out.
        assert!(send(&[&start(8, 1)[..], &[0; 3000]].concat(), false).is_none());
        for size in 0..24 {
            assert!(send(&farewell[..size], true).is_none());
        }
        assert!(send(&start(0x88, 1), true).is_none());
    }
}

/// The numbers with which what is not data is encrypted are not repeated.
#[test]
fn many_farewells() {
    for card in [Card::First, Card::Last] {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        let action = Action::Send {
            frame: [&start(0xC0, 0)[..], &[3, 0]].concat(),
            is_protected: true,
        };
        // Without a key, it cannot be protected.
        chip.perform(&action).unwrap();
        assert!(fake.borrow().program.sent.is_empty());
        chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
            .unwrap();
        for _ in 0..3 {
            chip.perform(&action).unwrap();
        }
        assert_eq!(fake.borrow().program.sent.len(), 3);
    }
}

#[test]
fn a_card_that_does_not_finish() {
    for card in Card::EACH {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        fake.borrow_mut().how.holds = true;
        let action = Action::Send {
            frame: [&start(8, 1)[..], &[0xAA, 0xAA, 3, 0, 0, 0, 8, 0]].concat(),
            is_protected: false,
        };
        for _ in 0..OUT + 2 {
            chip.perform(&action).unwrap();
        }
        assert_eq!(fake.borrow().program.sent.len(), OUT);
        // Two of them, and one that it does not have.
        for _ in 0..3 {
            let first = fake.borrow().program.busy[0];
            fake.borrow_mut().release(first);
        }
        let other = match card {
            Card::Last => [0, 0x3FFF << 12 | 5 << 8, 0],
            _ => [0, 0x3FFF << 11 | 3 << 8, 0],
        };
        assert!(fake.borrow_mut().put(Name::Released(0), &other));
        for _ in 0..4 {
            chip.perform(&action).unwrap();
        }
        assert_eq!(fake.borrow().program.sent.len(), OUT + 3);
        fake.borrow_mut().now += 10_000;
        assert_eq!(chip.perform(&action), Err(Failure::Silent));
    }
}

fn read(chip: &mut Chip) -> Vec<(Vec<u8>, Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

fn data(order: u16, flags: u8) -> Vec<u8> {
    let start = [&[0x88, flags, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
    let order = (order << 4).to_le_bytes();
    let header = [0xAA, 0xAA, 3, 0, 0, 0, 8, 0];
    [&start[..], &order, &[5, 0], &header, b"what it says"].concat()
}

#[test]
fn what_comes_in() {
    for card in Card::EACH {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 157));
        let hear = |air: &Air| fake.borrow_mut().hear(air);
        let protected = |order: u16, number: u64| Air {
            encryption: Some((CCMP, 0, number)),
            ..Air::new(&data(order, 0x42))
        };
        hear(&protected(1, 1));
        let (arrived, heard) = read(&mut chip).pop().unwrap();
        let channel = Channel {
            band: Band::Five,
            number: 157,
        };
        assert_eq!(arrived, data(1, 0x42));
        assert_eq!((heard.channel, heard.signal), (channel, -35));
        assert!(heard.was_protected);

        // What is broken, or cannot be decrypted, does not arrive: its sizes, its signature, its
        // encryption or its sum are wrong.
        for bit in [12, 16, 17, 27, 28, 29, 31] {
            let air = Air {
                about: 1 << bit,
                ..protected(2, 50)
            };
            hear(&air);
            assert!(read(&mut chip).is_empty(), "{bit}");
        }
        // The old encryption is not for what goes only to this computer, and neither is another one.
        for kind in [TKIP, 2] {
            let air = Air {
                encryption: Some((kind, 0, 50)),
                ..Air::new(&data(2, 0x42))
            };
            hear(&air);
            assert!(read(&mut chip).is_empty(), "{kind}");
        }
        // It says that it is encrypted, and the chip says that it is not.
        hear(&Air::new(&data(2, 0x42)));
        // It goes to the network.
        hear(&Air::new(&data(2, 1)));
        assert!(read(&mut chip).is_empty());

        // The same number, or a lower one, is a repetition.
        let mut arrives = |number: u64, order: u16| {
            hear(&protected(order, number));
            read(&mut chip).len()
        };
        assert_eq!(arrives(2, 3), 1);
        assert_eq!(arrives(2, 4), 0);
        assert_eq!(arrives(1, 5), 0);
        assert_eq!(arrives(0x1_0000_0000, 6), 1);
        assert_eq!(arrives(3, 7), 0);

        // Those that come inside the same one have the same number.
        let more = |body: &[u8]| (OWN, [8; 6], body.to_vec());
        let together = Air {
            more: vec![more(b"second"), more(b"")],
            ..protected(8, 0x1_0000_0001)
        };
        hear(&together);
        let all = read(&mut chip);
        assert_eq!(all[0].0, data(8, 0x42));
        assert_eq!((all.len(), &all[1].0[26..]), (3, &b"second"[..]));
        assert_eq!(
            (&all[1].0[4..10], &all[1].0[16..22]),
            (&OWN[..], &[8; 6][..])
        );
        // And the whole of it again is none.
        hear(&together);
        assert!(read(&mut chip).is_empty());
        // What would be the start of the data is not an address.
        let mut fooled = protected(9, 0x1_0000_0002);
        fooled.frame[4..10].copy_from_slice(&[0xAA, 0xAA, 3, 0, 0, 0]);
        fooled.more = vec![more(b"second")];
        hear(&fooled);
        assert!(read(&mut chip).is_empty());

        // Without encryption, only the order number says it.
        let mut arrives = |order: u16, flags: u8| {
            hear(&Air::new(&data(order, flags)));
            read(&mut chip).len()
        };
        let all = [arrives(10, 2), arrives(10, 0xA), arrives(11, 0xA)];
        assert_eq!(all, [1, 0, 1]);
        // It goes around the whole ring several times.
        for order in 12..2000 {
            assert_eq!(arrives(order, 2), 1);
        }
    }
}

/// Orders of the network, some of them protected.
#[test]
fn what_comes_in_that_is_not_data() {
    for card in Card::ALL {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
            .unwrap();
        let start = |kind: u8, flags: u8, order: u8| {
            let start = [&[kind, flags, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
            [&start[..], &[order << 4, 0]].concat()
        };
        let farewell = [&start(0xC0, 0, 1)[..], &[3, 0]].concat();
        fake.borrow_mut().hear(&Air::new(&farewell));
        let (frame, heard) = read(&mut chip).pop().unwrap();
        assert_eq!((frame, heard.was_protected), (farewell, false));
        let farewell = [&start(0xC0, 0x40, 2)[..], &[3, 0]].concat();
        let mut arrives = |number| {
            let air = Air {
                encryption: Some((CCMP, 0, number)),
                ..Air::new(&farewell)
            };
            fake.borrow_mut().hear(&air);
            read(&mut chip)
        };
        let (frame, heard) = arrives(5).pop().unwrap();
        assert_eq!((&frame, heard.was_protected), (&farewell, true));
        assert!(arrives(5).is_empty() && arrives(4).is_empty());
        assert_eq!(arrives(6).len(), 1);
        // One that is cut, one that should not be encrypted, one that is wrong, and one that is data.
        let mut fake = fake.borrow_mut();
        fake.say_other(36, 60, 0, &farewell);
        fake.say_other(36, 60, 0, &[&start(0x80, 0x40, 3)[..], &[0; 40]].concat());
        for state in [1, 1 << 3, 1 << 4, 1 << 5] {
            let frame = [&start(0xC0, 0, 4)[..], &[3, 0]].concat();
            fake.say_other(36, 60, state, &frame);
        }
        fake.say_other(36, 60, 0, &data(5, 2));
        fake.say_other(1000, 60, 0, &start(0xC0, 0, 6));
        for size in 0..24 {
            fake.say_other(36, 60, 0, &farewell[..size]);
        }
        drop(fake);
        assert!(read(&mut chip).is_empty());
    }
}

/// The chip puts them in order, once it has been told from which one.
#[test]
fn several_in_a_row() {
    for card in Card::EACH {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        let own = fake.borrow().program.queues[&5];
        assert_eq!((own.size, own.checks), (2, false));
        let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
        // So many of the priority five, from the number 100.
        let how: u16 = 1 << 1 | 5 << 2 | 64 << 6;
        let ask = |order: u8, body: &[u8]| [&start[..], &[order << 4, 0], body].concat();
        let [low, high] = how.to_le_bytes();
        let [first, second] = (100_u16 << 4).to_le_bytes();
        let begins = ask(1, &[3, 0, 9, low, high, 0, 0, first, second]);
        fake.borrow_mut().hear(&Air::new(&begins));
        assert!(read(&mut chip).is_empty());
        {
            let fake = fake.borrow();
            let own = fake.program.queues[&5];
            assert_eq!((own.size, own.first), (64, 100));
            assert_eq!(fake.program.queues[&4].size, 2);
            let told = fake.asked(|one| matches!(one, Asked::Queue { size: 64, .. }));
            assert_eq!(told.len(), 1);
            let answer = &fake.program.sent.last().unwrap().frame;
            assert_eq!(
                (answer[0], answer[24..29].to_vec()),
                (0xD0, vec![3, 1, 9, 0, 0])
            );
        }
        for order in [100, 101, 102] {
            fake.borrow_mut().hear(&Air::new(&data(order, 2)));
        }
        assert_eq!(read(&mut chip).len(), 3);
        // It is over: it says of which one, and that it was the one that sent.
        let ends = ask(2, &[3, 2, 0, 5 << 4 | 1 << 3, 1, 0]);
        fake.borrow_mut().hear(&Air::new(&ends));
        assert!(read(&mut chip).is_empty());
        assert_eq!(fake.borrow().program.queues[&5].size, 2);
        // With the key, it looks at the numbers of all the priorities.
        chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
            .unwrap();
        let mut queues = fake.borrow().program.queues.clone();
        assert!(!queues.remove(&16).unwrap().checks);
        assert!(queues.len() == 16 && queues.values().all(|one| one.checks));
    }
}

/// What the chip could not put in order: that of which nothing was noted is right, and the places of
/// what is wrong are given back.
#[test]
fn what_is_refused() {
    for card in Card::EACH {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        let refused = Air {
            is_refused: true,
            ..Air::new(&data(1, 2))
        };
        fake.borrow_mut().hear(&refused);
        assert_eq!(read(&mut chip)[0].0, data(1, 2));
        let before = fake.borrow_mut().count_places();
        // The last one has only one of them.
        let radios = if card == Card::Last { 2 } else { 3 };
        for radio in [None, Some(0), Some(1)].into_iter().take(radios) {
            for count in [0, 1, 6] {
                for _ in 0..300 {
                    fake.borrow_mut().say_wrong(count, radio);
                    assert!(read(&mut chip).is_empty());
                }
            }
        }
        let mut fake = fake.borrow_mut();
        assert!(fake.has_all_links());
        assert_eq!(fake.count_places(), before);
        // A link that is not one of these would make it write anywhere.
        let element = [0x100, 1 << 8, 0, 0, 0, 0, 0, 1 << 8 | 1];
        assert!(fake.put(Name::Wrong, &element));
        drop(fake);
        assert_eq!(chip.receive().err(), Some(Failure::Nonsense));
    }
}

#[test]
fn what_is_said_of_it_in_the_old_way() {
    for card in [Card::First, Card::Last] {
        let mut world = World::new(card, Some(Method::Password));
        world.fake.borrow_mut().how.says_little = true;
        world.find();
        world.join();
        world.check_data();
    }
}

/// The program no longer hears the network.
#[test]
fn it_is_put_out() {
    for card in [Card::New21, Card::Last] {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        fake.borrow_mut().put_out();
        assert!(matches!(chip.receive().unwrap()[..], [Report::Lost]));
        assert!(fake.borrow().program.peer.is_none());
    }
}

#[test]
fn keys_start_where_they_are() {
    for card in [Card::New21, Card::Last] {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        // What is for what is not data is not for the chip.
        chip.perform(&Action::Install(key(KeyKind::Management, 4)))
            .unwrap();
        assert!(fake.borrow().program.keys.is_empty());
        for (kind, signing) in [(CCMP, None), (TKIP, Some(OLD_SIGNING))] {
            let key = Key {
                signing,
                sequence: [5, 1, 0, 0, 0, 0],
                ..key(KeyKind::Group, 1)
            };
            chip.perform(&Action::Install(key)).unwrap();
            let mut arrives = |number: u64, key: u8, about: u32| {
                let to = wifi::EVERYONE;
                let start = [&[8, 0x42, 0, 0][..], &to, &NETWORK, &OTHER, &[0, 0]].concat();
                let air = Air {
                    encryption: Some((kind, key, number)),
                    about,
                    ..Air::new(&start)
                };
                fake.borrow_mut().hear(&air);
                read(&mut chip).len()
            };
            let is_new = [(261, 0), (262, 0), (262, 0), (263, 1 << 28), (263, 0)];
            let is_new = is_new.map(|(number, about)| arrives(number, 1, about));
            assert_eq!(is_new, [0, 1, 0, 0, 1]);
        }
    }
}

#[test]
fn it_is_not_let_in() {
    for card in [Card::New21, Card::Last] {
        let (mut chip, fake) = started(card);
        fake.borrow_mut().how.refuses = true;
        let join = Action::Join(fast(Band::Five, 36));
        assert_eq!(chip.perform(&join), Err(Failure::Refused));
        // The next time it is.
        fake.borrow_mut().how.refuses = false;
        assert_eq!(chip.perform(&join), Ok(()));
        // A channel that there is not.
        let (mut chip, _) = started(card);
        let join = Action::Join(fast(Band::Five, 37));
        assert_eq!(chip.perform(&join), Err(Failure::Refused));
        // What it does not answer to.
        let mute: [fn(&Asked) -> bool; 3] = [
            |one| matches!(one, Asked::Start { .. }),
            |one| matches!(one, Asked::CreatePeer(_)),
            |one| matches!(one, Asked::Install(_)),
        ];
        for is_mute in mute {
            let (mut chip, fake) = started(card);
            fake.borrow_mut().how.is_mute = Some(is_mute);
            let join = Action::Join(fast(Band::Five, 36));
            let result = chip
                .perform(&join)
                .and_then(|()| chip.perform(&Action::Install(key(KeyKind::Pairwise, 0))));
            assert_eq!(result, Err(Failure::Silent));
        }
    }
}

#[test]
fn garbage() {
    let mut dice = Dice(0x5EED);
    for card in Card::EACH {
        // What it says of the orders, of the frames, and of itself.
        for _ in 0..3 {
            let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
            for _ in 0..1000 {
                let size = dice.next() as usize % 120;
                let mut body = dice.bytes(size);
                // The last one does not have the third one.
                let last = if card == Card::Last { 2 } else { 5 };
                let engine = [1, 2, last][dice.next() as usize % 3];
                let whose = dice.next() as u8 % 4;
                if whose == 1
                    && let Some(first) = body.first_mut()
                {
                    *first = [0, 3, 4, 0x1E, 0x1F, 0x24, 0x2B][usize::from(*first) % 7];
                }
                if whose == 2 && size >= 8 {
                    let numbers: [u32; 9] =
                        [1, 2, 3, 0x3001, 0x7001, 0x5001, 0x4009, 0x3_A001, 0x7006];
                    let number = numbers[dice.next() as usize % 9];
                    body[..4].copy_from_slice(&number.to_le_bytes());
                    let tags: [u16; 10] = [36, 44, 40, 32, 35, 16, 18, 609, 528, 423];
                    let [low, high] = tags[dice.next() as usize % 10].to_le_bytes();
                    body[4..8].copy_from_slice(&[(size - 8) as u8, 0, low, high]);
                }
                let mut fake = fake.borrow_mut();
                fake.say(engine, whose, &body);
                // The sizes do not fit.
                let other = dice.bytes(size.max(1));
                fake.program.out.push_back((engine, other));
                drop(fake);
                chip.receive().unwrap();
            }
            assert!(fake.borrow().program.out.is_empty());
        }
    }
}

/// What is said of the frames can be anything too.
#[test]
fn garbage_from_the_air() {
    let mut dice = Dice(0xA1_5EED);
    for card in Card::EACH {
        let (mut chip, fake) = enter(card, &fast(Band::Five, 36));
        let [whole, _, wrong, length, _, channel, first] = fake.borrow().about();
        fake.borrow_mut().how.lies = true;
        for _ in 0..5000 {
            let mut fake = fake.borrow_mut();
            let place = fake.take_place();
            let mut about = dice.bytes(1000);
            let mut set = |at: usize, value: u32| {
                about[at..at + 4].copy_from_slice(&value.to_le_bytes());
            };
            if dice.next() & 1 == 0 {
                // It looks right, but for some things.
                set(wrong, 0);
                set(wrong + 4, 1 << 31);
                set(length, dice.next() as u32 % 600);
                set(length + 4, 1 << 8);
                set(channel, 36);
                set(first, 0x4288);
                about[whole..whole + 4].copy_from_slice(&[8, 2, 8, 2]);
            }
            fake.save(place[0], &about);
            let part = dice.next() as u32;
            let mut place = place;
            if dice.next().is_multiple_of(50) {
                // One that it did not have.
                place[1] = dice.next() as u32;
            }
            fake.say_heard(place, part, dice.next() as u8 & 0xF);
            for name in [Name::Released(0), Name::Released(3), Name::OrdersDone] {
                let element: Vec<u32> = (0..8).map(|_| dice.next() as u32).collect();
                fake.put(name, &element);
            }
            drop(fake);
            chip.receive().unwrap();
        }
    }
}

#[test]
fn it_is_unplugged() {
    for card in Card::EACH {
        let mut world = World::new(card, Some(Method::Password));
        world.find();
        world.join();
        world.fake.borrow_mut().is_gone = true;
        let gone = Err(Failure::Bus(wifi_qualcomm_ax::Gone));
        assert_eq!(world.chip.receive().map(|_| ()), gone);
        for action in [Action::Leave, Action::Scan(Vec::new())] {
            // Some do not find out until they wait for something.
            let result = world.chip.perform(&action);
            assert!(result == gone || result == Ok(()), "{result:?}");
        }
        let files = world.fake.borrow().files.all.clone();
        assert_eq!(world.chip.start(&files), gone);
        world.chip.stop();
    }
}

/// The chip may give back the numbers of the places as they are, without having looked at the tables.
#[test]
fn a_card_that_does_not_read_its_tables() {
    let mut world = World::new(Card::Last, Some(Method::Password));
    world.fake.borrow_mut().how.reads_no_tables = true;
    world.find();
    world.join();
    for _ in 0..1000 {
        world.check_data();
    }
    let refused = Air {
        is_refused: true,
        ..Air::new(&data(1, 2))
    };
    let (mut chip, fake) = enter(Card::Last, &fast(Band::Five, 36));
    fake.borrow_mut().how.reads_no_tables = true;
    fake.borrow_mut().hear(&refused);
    assert_eq!(read(&mut chip)[0].0, data(1, 2));
}
