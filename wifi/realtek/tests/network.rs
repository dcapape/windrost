//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;
#[path = "../../card/tests/in_the_air/mod.rs"]
mod in_the_air;

use fake::board::{Board, Extra};
use fake::{Fake, OWN, Reach, Wire, file, started};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::frame::kind;
use wifi::security::{Kind, Method};
use wifi::station::{Action, Event, Heard, Key, KeyKind, Network, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_card::air::header;
use wifi_card::ccmp;
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;
use wifi_realtek::pci::{Gone, Pci};
use wifi_realtek::usb::Usb;
use wifi_realtek::{Chip, Failure, Model};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];
const MODELS: [Model; 2] = [Model::Rtl8821c, Model::Rtl8822b];

const AES: u32 = 4 << 20;
const NOT_DECRYPTED: u32 = 1 << 27;
const PAIRWISE: u8 = 4;

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

/// How one of its keys is written.
fn written(key: &[u8; 16], number: u8, of: Mac) -> [u32; 8] {
    let is_for_all = of[0] & 1 != 0;
    let first = 1 << 15 | u32::from(is_for_all) << 6 | 4 << 2 | u32::from(number);
    let part = |at: usize| u32::from_le_bytes(key[at..at + 4].try_into().unwrap());
    [
        first | u32::from(of[0]) << 16 | u32::from(of[1]) << 24,
        u32::from_le_bytes([of[2], of[3], of[4], of[5]]),
        part(0),
        part(4),
        part(8),
        part(12),
        0,
        0,
    ]
}

struct World<L> {
    chip: Chip<L>,
    fake: Rc<RefCell<Fake>>,
    station: Station,
    point: AccessPoint<Random>,
    guest: Option<Guest<Random>>,
    events: Vec<Event>,
    arrived: Vec<Vec<u8>>,
    /// The number of the last thing that the network has encrypted, and that of the frame.
    number: u64,
    order: u16,
    /// And of what this computer has encrypted.
    theirs: u64,
}

impl<L: Reach> World<L> {
    fn new(model: Model, method: Option<Method>) -> Self {
        let (chip, fake) = started::<L>(model);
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
            theirs: 0,
        }
    }

    /// What the network sends goes through the chip, which decrypts what it has the key of.
    fn hear(&mut self, (mut frame, is_protected): Sent) {
        self.order += 1;
        frame[22..24].copy_from_slice(&(self.order << 4).to_le_bytes());
        let mut about = 0;
        if is_protected {
            self.number += 1;
            frame[1] |= 0x40;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            let is_data = frame[0] & 0x0C == 8;
            // That of everyone had already been used when this computer came in.
            let number = self.number + if is_for_all { 1000 } else { 0 };
            let at = header(&frame).unwrap();
            let group = &keys.group;
            let own = keys.keys.as_ref().unwrap().data;
            if is_for_all && self.point.has_old_group {
                let signing = OLD_SIGNING.first_chunk().unwrap();
                let which = group.number;
                frame = in_the_air::encrypted(&group.key, signing, &frame, at, number, which);
                about |= NOT_DECRYPTED;
            } else if !is_data {
                ccmp::close(&own, number, &mut frame).unwrap();
                about |= AES | NOT_DECRYPTED;
            } else {
                let (place, which, wanted) = match is_for_all {
                    true => {
                        let wanted = written(&group.key, group.number, wifi::EVERYONE);
                        (group.number, group.number, wanted)
                    }
                    false => (PAIRWISE, 0, written(&own, 0, NETWORK)),
                };
                assert_eq!(self.fake.borrow().keys.get(&place), Some(&wanted));
                frame.splice(at..at, ccmp::start(which, number));
                frame.extend([0xEE; 8]);
                about |= AES;
            }
        }
        let mut fake = self.fake.borrow_mut();
        let heard = fake.heard(-35);
        fake.hear(about, &heard, &frame);
    }

    /// Gives the network what has gone out, if the chip was told to encrypt it as it should.
    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().sent);
        for (_, words, mut frame) in sent {
            // What it asks everyone while it searches is not for this one.
            if frame[0] == kind::PROBE || frame[0] == kind::EMPTY {
                continue;
            }
            let is_protected = frame[1] & 0x40 != 0;
            let is_encrypted = words[1] >> 22 & 3 == 3;
            if is_protected {
                let own = self.point.keys.as_ref().unwrap().keys.as_ref().unwrap();
                self.theirs += 1;
                let at = header(&frame).unwrap();
                if is_encrypted {
                    let keys = &self.fake.borrow().keys;
                    assert_eq!(keys[&PAIRWISE], written(&own.data, 0, NETWORK));
                    assert_eq!(frame[at..at + 8], ccmp::start(0, self.theirs));
                    frame.drain(at..at + 8);
                } else {
                    assert_eq!(ccmp::open(&own.data, &mut frame), Some(self.theirs));
                }
            } else {
                assert!(!is_encrypted);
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

    /// Lets the time go by, with the network saying ten times each second that it is there, if it is.
    fn wait(&mut self, milliseconds: u64, is_there: bool) {
        for _ in 0..milliseconds / 10 {
            self.fake.borrow_mut().now += 10;
            let now = self.fake.borrow().now;
            let is_here = self.fake.borrow().channels.last() == Some(&self.point.number);
            if is_there && is_here && now % 100 < 10 {
                let beacon = self.point.beacon();
                self.hear((beacon, false));
            }
            self.settle();
        }
    }

    fn find(&mut self) {
        self.station.scan(b"");
        self.wait(6000, true);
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
    whole_connections_by::<Usb<Wire>>();
    whole_connections_by::<Pci<Board>>();
}

fn whole_connections_by<L: Reach>() {
    let methods = [None, Some(Method::Password), Some(Method::Sae)];
    let all = methods.map(|method| (method, false));
    let old = (Some(Method::Password), true);
    let all = all.into_iter().chain([old]);
    for (model, (method, has_old_group)) in MODELS
        .into_iter()
        .flat_map(|model| all.clone().map(move |one| (model, one)))
    {
        let mut world = World::<L>::new(model, method);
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
            let has_it = world
                .fake
                .borrow()
                .keys
                .get(&2)
                .is_some_and(|key| key[0] != 0);
            // The chip is not given that of TKIP.
            assert_eq!(has_it, !has_old_group);
        }
        assert_eq!(world.fake.borrow().register(0x100) >> 16 & 3, 2);

        world.station.leave();
        world.settle();
        let fake = world.fake.borrow();
        assert!(fake.keys.values().all(|key| key[0] == 0));
        assert_eq!(fake.register(0x100) >> 16 & 3, 0);
        assert!((0x618..0x61E).all(|at| fake.byte(at) == 0));
    }
}

#[test]
fn a_network_that_goes_away() {
    for model in MODELS {
        let mut world = World::<Usb<Wire>>::new(model, Some(Method::Password));
        world.find();
        world.join();
        world.wait(20_000, true);
        assert_eq!(world.station.state(), State::Connected);
        // While it looks for others, it comes back now and then.
        world.fake.borrow_mut().channels.clear();
        world.station.scan(b"");
        world.wait(9000, true);
        assert_eq!(world.station.state(), State::Connected);
        assert_eq!(world.events.last(), Some(&Event::Scanned));
        let channels = world.fake.borrow().channels.clone();
        assert!(channels.iter().filter(|&&one| one == 36).count() > 10);
        assert_eq!(channels.last(), Some(&36));
        world.check_data();

        world.wait(12_000, false);
        assert_eq!(world.station.state(), State::Out);
        let lost = Event::Left(wifi::station::Reason::Lost);
        assert_eq!(world.events.last(), Some(&lost));
    }
}

#[test]
fn a_program_that_fails() {
    let mut world = World::<Pci<Board>>::new(Model::Rtl8821c, Some(Method::Password));
    world.find();
    world.join();
    world.station.scan(b"");
    world.settle();
    world.fake.borrow_mut().is_fallen = true;
    let mut reports = Vec::new();
    let fallen = loop {
        world.fake.borrow_mut().now += 100;
        match world.chip.receive() {
            Ok(more) => reports.extend(more),
            Err(failure) => break failure,
        }
    };
    assert_eq!(fallen, Failure::Fallen);
    world.fake.borrow_mut().is_fallen = false;
    world.chip.start(&file().0).unwrap();
    reports.extend(world.chip.receive().unwrap());
    assert!(
        matches!(reports[..], [Report::Scanned, Report::Lost]),
        "{reports:?}"
    );
    // It is as good as new.
    world.station.lost();
    world.station.scanned(0);
    world.settle();
    world.point.keys = None;
    (world.events, world.number, world.theirs) = (Vec::new(), 0, 0);
    world.fake.borrow_mut().sent.clear();
    world.find();
    world.join();
    world.check_data();
}

#[test]
fn searches() {
    let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8822b);
    fake.borrow_mut().channels.clear();
    chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
    // It lets in the beacons of all.
    assert_eq!(fake.borrow().register(0x608) & 1 << 7, 0);
    let start = fake.borrow().now;
    loop {
        fake.borrow_mut().now += 5;
        // Another one meanwhile is the same one.
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        if !chip.receive().unwrap().is_empty() {
            break;
        }
    }
    let fake = fake.borrow();
    let took = fake.now - start;
    assert!((3000..6000).contains(&took), "{took}");
    let mut expected: Vec<u8> = wifi_card::air::channels(true)
        .map(|one| one.number)
        .collect();
    // It was already in the first one.
    expected.remove(0);
    assert_eq!(fake.channels, expected);
    assert_ne!(fake.register(0x608) & 1 << 7, 0);
    // It only asks where it is always allowed to.
    assert_eq!(fake.sent.len(), 11);
    for (_, words, frame) in &fake.sent {
        assert_eq!(
            (frame[0], &frame[24..33]),
            (kind::PROBE, &b"\x00\x07Secreta"[..])
        );
        assert_eq!((words[3], words[4]), (1 << 8 | 1 << 10, 0));
        assert_eq!(words[1] >> 8 & 0x1F, 18);
    }
}

/// One with everything that this card knows how to do, and more.
fn fast(band: Band, number: u8) -> Network {
    let mut elements = vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36];
    if band != Band::Two {
        elements = vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108];
    }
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

fn enter<L: Reach>(model: Model, network: &Network) -> (Chip<L>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = started(model);
    come_in(&mut chip, &fake, network);
    (chip, fake)
}

fn come_in<L: Reach>(chip: &mut Chip<L>, fake: &Rc<RefCell<Fake>>, network: &Network) {
    fake.borrow_mut().orders.clear();
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
}

#[test]
fn what_it_is_told_of_a_network() {
    let speeds = |fake: &Fake| {
        let all = fake.orders.iter().filter(|one| one[0] == 0x40);
        all.cloned().collect::<Vec<_>>()
    };
    let (_, fake) = enter::<Usb<Wire>>(Model::Rtl8822b, &fast(Band::Five, 100));
    let fake = fake.borrow();
    // Two streams without 802.11b; short pause and correction; and 6, 9, and all of 802.11n.
    let all = [
        0x40,
        0,
        4 | 1 << 5 | 1 << 7,
        1 << 2 | 1 << 6,
        0x30,
        0xF0,
        0xFF,
        0x0F,
    ];
    assert_eq!(speeds(&fake), [all]);
    let mac: Vec<u8> = (0x618..0x61E).map(|at| fake.byte(at)).collect();
    assert_eq!(mac, NETWORK);
    assert_eq!((fake.half(0x6A8) & 0x7FF, fake.byte(0x102) & 3), (5, 2));
    assert_eq!(fake.channels.last(), Some(&100));
    // The usual one: three slots of 9 and 16; from 15 to 1023, without end.
    assert_eq!(fake.register(0x508), 43 | 4 << 8 | 10 << 12);
    assert_eq!(fake.register(0x50C), 79 | 4 << 8 | 10 << 12);
    assert_eq!(fake.register(0x504), 34 | 3 << 8 | 4 << 12 | 94 << 16);
    assert_eq!(fake.register(0x500), 34 | 2 << 8 | 3 << 12 | 47 << 16);
    let is_in = fake.orders.iter().any(|one| one[..3] == [1, 1, 0]);
    assert!(is_in);

    // With a single antenna, and in the other band, with the long slots.
    let mut network = fast(Band::Two, 6);
    network.abilities = 1;
    let (_, fake) = enter::<Pci<Board>>(Model::Rtl8821c, &network);
    let fake = fake.borrow();
    let all = [0x40, 0, 3 | 1 << 5 | 1 << 7, 1 << 6, 0x15, 0xF0, 0x0F, 0];
    assert_eq!(speeds(&fake), [all]);
    assert_eq!(fake.register(0x508) & 0xFF, 70);
}

fn frame_to_network(kind: u8, more: &[u8]) -> Vec<u8> {
    [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0], more].concat()
}

fn install<L: Reach>(chip: &mut Chip<L>, kind: KeyKind, number: u8, sequence: [u8; 6]) {
    let key = Key {
        kind,
        number,
        key: [number + 1; 16],
        signing: None,
        sequence,
    };
    chip.perform(&Action::Install(key)).unwrap();
}

/// What is not data goes at the slowest speed that the network wants everyone to know.
#[test]
fn the_slowest_speed() {
    // 6 and 12, 12 and 24, 1 and 2, and none.
    let networks = [
        (Band::Two, 6, vec![0x8C, 0x98, 0x24], 4),
        (Band::Five, 36, vec![0x0C, 0x98, 0xB0], 6),
        (Band::Two, 6, vec![0x82, 0x84, 0x0C], 0),
        (Band::Five, 36, vec![0x0C, 0x18], 4),
    ];
    for (band, number, rates, slowest) in networks {
        let mut network = fast(band, number);
        network.elements = [&[1, rates.len() as u8][..], &rates].concat();
        let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8821c);
        chip.perform(&Action::Join(network)).unwrap();
        for (first, speed) in [
            (0xB0, slowest),
            (0x40, if band == Band::Two { 0 } else { 4 }),
        ] {
            let start = [&[first, 0, 0, 0][..], &NETWORK, &OWN, &NETWORK].concat();
            let frame = [&start[..], &[0; 8]].concat();
            let action = Action::Send {
                frame,
                is_protected: false,
            };
            chip.perform(&action).unwrap();
            let (_, words, _) = fake.borrow_mut().sent.pop().unwrap();
            assert_eq!(words[4] & 0x7F, speed);
        }
    }
}

#[test]
fn what_goes_out() {
    let (mut chip, fake) = enter::<Usb<Wire>>(Model::Rtl8822b, &fast(Band::Five, 36));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let mut send = |frame: Vec<u8>, is_protected| {
        let action = Action::Send {
            frame,
            is_protected,
        };
        chip.perform(&action).unwrap();
        fake.borrow_mut().sent.pop().unwrap()
    };
    let start = 48 << 16 | 1 << 26;
    let header = [0xAA, 0xAA, 3, 0, 0, 0];

    let data = frame_to_network(0x88, &[&[0, 0], &header[..], &[8, 0], b"hola"].concat());
    let (output, words, frame) = send(data.clone(), true);
    assert_eq!((output, frame[1]), (2, 0x41));
    let whole = [&data[24..26], &ccmp::start(0, 1), &data[26..]].concat();
    assert_eq!(frame[24..], whole);
    assert_eq!(words[0], start | frame.len() as u32);
    assert_eq!(words[1], 3 << 22 | 4 << 16);
    // Up to the last one of two streams; what answers, at 24; and with correction.
    assert_eq!(words[3..6], [0, 0x1B | 8 << 24, 1 << 7]);
    assert_eq!((words[8], words[9]), (0, 0));
    // The next one has the next numbers.
    let (_, words, frame) = send(data, true);
    assert_eq!(frame[22..24], [0x10, 0]);
    assert_eq!(
        (words[9], ccmp::number(*frame[26..].first_chunk().unwrap())),
        (1 << 12, 2)
    );

    // Those of the keys go at the slowest speed, in case the others do not arrive.
    let keys = [&[6, 0], &header[..], &[0x88, 0x8E], b"hola"].concat();
    let (output, words, frame) = send(frame_to_network(0x88, &keys), false);
    assert_eq!((output, frame[1], words[1]), (1, 1, 6 << 8 | 7 << 16));
    assert_eq!(words[3..6], [1 << 8 | 1 << 10, 4, 0]);

    // The chip only encrypts data.
    let farewell = frame_to_network(0xC0, &[3, 0]);
    let (output, words, mut frame) = send(farewell.clone(), true);
    assert_eq!((output, words[1]), (0, 18 << 8 | 7 << 16));
    assert_eq!((words[0], words[8]), (start | 1 << 31 | 42, 1 << 15));
    assert_eq!(ccmp::open(&[1; 16], &mut frame), Some(3));
    assert_eq!(frame[24..], farewell[24..]);
}

fn read<L: Reach>(chip: &mut Chip<L>) -> Vec<(Vec<u8>, Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

#[test]
fn what_comes_in() {
    let (mut chip, fake) = enter::<Usb<Wire>>(Model::Rtl8821c, &fast(Band::Five, 157));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let heard = fake.borrow().heard(-60);
    let hear = |about: u32, frame: &[u8]| fake.borrow_mut().hear(about, &heard, frame);
    let plain = |order: u8, flags: u8| {
        let start = [&[0x88, flags, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0, 0, 0], b"what it says"].concat()
    };
    let closed = |order: u8, flags: u8, number: u64| {
        let mut frame = plain(order, flags);
        frame.splice(26..26, ccmp::start(0, number));
        frame.extend([0xEE; 8]);
        frame
    };
    // Even if it has been moved a little.
    hear(AES | 2 << 24, &closed(1, 0x42, 1));
    let (arrived, how) = read(&mut chip).pop().unwrap();
    let channel = Channel {
        band: Band::Five,
        number: 157,
    };
    assert_eq!(arrived, plain(1, 0x42));
    assert_eq!((how.channel, how.signal), (channel, -60));
    assert!(how.was_protected);

    // What is broken, or cannot be decrypted, does not arrive.
    for about in [AES | 1 << 14, AES | 1 << 15, AES | NOT_DECRYPTED, 0] {
        hear(about, &closed(2, 0x42, 50));
        assert!(read(&mut chip).is_empty(), "{about:x}");
    }

    // The same number, or a lower one, is a repetition.
    let mut arrives = |number: u64, order: u8| {
        hear(AES, &closed(order, 0x42, number));
        read(&mut chip).len()
    };
    assert_eq!([arrives(2, 3), arrives(2, 4), arrives(1, 5)], [1, 0, 0]);
    assert_eq!([arrives(0x1_0000_0000, 6), arrives(3, 7)], [1, 0]);

    // Without encryption, only the order number says it.
    let mut arrives = |order: u8, flags: u8| {
        hear(0, &plain(order, flags));
        read(&mut chip).len()
    };
    let all = [arrives(9, 2), arrives(9, 0xA), arrives(10, 0xA)];
    assert_eq!(all, [1, 0, 1]);
}

#[test]
fn orders_that_are_encrypted() {
    let (mut chip, fake) = enter::<Usb<Wire>>(Model::Rtl8821c, &fast(Band::Five, 36));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let heard = fake.borrow().heard(-60);
    let start = [&[0xC0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0x10, 0]].concat();
    let farewell = [&start[..], &[3, 0]].concat();
    for (key, count) in [([1; 16], 1), ([9; 16], 0)] {
        let mut frame = farewell.clone();
        ccmp::close(&key, 5, &mut frame).unwrap();
        fake.borrow_mut().hear(AES | NOT_DECRYPTED, &heard, &frame);
        let arrived = read(&mut chip);
        assert_eq!(arrived.len(), count);
        for (frame, how) in arrived {
            assert_eq!(frame[24..], [3, 0]);
            assert!(how.was_protected);
        }
    }
}

#[test]
fn garbage() {
    for model in MODELS {
        let (mut chip, fake) = enter::<Usb<Wire>>(model, &fast(Band::Five, 36));
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        let heard = fake.borrow().heard(-60);
        for about in [0, AES, AES | NOT_DECRYPTED, 3 << 24] {
            for first in [0x88, 0x08, 0xC0, 0xB4, 0xFF] {
                for size in 0..80 {
                    let mut fake = fake.borrow_mut();
                    fake.hear(about, &heard, &vec![first; size]);
                    fake.tell(first, &vec![first; size]);
                }
            }
        }
        for size in 0..200 {
            fake.borrow_mut().out.push_back(vec![0xFF; size]);
            fake.borrow_mut().out.push_back(vec![0x11; size]);
        }
        while !fake.borrow().out.is_empty() {
            chip.receive().unwrap();
        }
    }
}

/// Every two seconds it looks after the radio.
#[test]
fn it_looks_after_the_radio() {
    for model in MODELS {
        let (mut chip, fake) = enter::<Pci<Board>>(model, &fast(Band::Two, 6));
        let heard = fake.borrow().heard(-40);
        let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
        let calibrated = |fake: &Fake| fake.long_orders.iter().filter(|one| one[2] == 0x0E).count();
        let before = calibrated(&fake.borrow());
        let mut turn = |warmth: u32, mistakes: u32| {
            let mut one = fake.borrow_mut();
            one.radios[0].insert(0x42, warmth << 10);
            one.set(0xF48, mistakes);
            one.now += 2000;
            one.hear(0, &heard, &[&beacon[..], &[0; 14]].concat());
            drop(one);
            chip.receive().unwrap();
        };
        (0..4).for_each(|_| turn(0x1A, 0));
        let scale = fake.borrow().register(0xC1C);
        let power = fake.borrow().register(0xC94);
        assert_eq!(calibrated(&fake.borrow()), before);
        (0..80).for_each(|_| turn(0x2A, 4000));
        let own = fake.borrow();
        // It is told how the network is heard, and with a strong one it listens less.
        let signal = own.orders.iter().rfind(|one| one[0] == 0x42).unwrap();
        // With two radios, what counts is what they hear between them.
        let mean = if model == Model::Rtl8822b { 58 } else { 60 };
        assert_eq!(signal[1..4], [0, 0, mean]);
        assert!((60..=0x5A).contains(&(own.byte(0xC50) & 0x7F)));
        // The first time it is told everything, and then it goes on from where it was.
        let speeds = own.orders.iter().filter(|one| one[0] == 0x40);
        let goes_on: Vec<_> = speeds.map(|one| one[3] >> 3 & 1).collect();
        assert_eq!(
            (goes_on[0], goes_on[1..].iter().all(|&one| one == 1)),
            (0, true)
        );
        assert!(goes_on.len() > 9);
        // What the warmth takes away is given back, and it has been calibrated again.
        assert_ne!((own.register(0xC1C), own.register(0xC94)), (scale, power));
        assert_eq!(calibrated(&own), before + 1);
    }
}

/// A slot where the notes may arrive late, and where the card may be taken out.
#[test]
fn a_slow_slot() {
    let fake = Rc::new(RefCell::new(Fake::new(Model::Rtl8821c)));
    let (board, extra) = Board::new(fake.clone());
    let mut chip = Chip::new(Pci::new(board), Model::Rtl8821c);
    chip.start(&file().0).unwrap();
    come_in(&mut chip, &fake, &fast(Band::Five, 36));
    let set = |change: fn(&mut Extra)| change(&mut extra.borrow_mut());
    let frame = |order: u16| {
        let start = [&[8, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &(order << 4).to_le_bytes(), b"hola"].concat()
    };
    for round in 0..2 {
        // More than there are in the ring.
        for order in 0..300 {
            let order = order + round * 300;
            fake.borrow_mut().hear(0, &[], &frame(order));
            let arrived = read(&mut chip);
            assert_eq!(arrived.len(), 1);
            assert_eq!(arrived[0].0, frame(order));
        }
        set(|extra| extra.is_late = true);
    }
    set(|extra| extra.is_late = false);

    // It takes nothing: what does not fit is lost, and in the end it has to be started again.
    let action = Action::Send {
        frame: frame_to_network(8, b"hola"),
        is_protected: false,
    };
    set(|extra| extra.holds = true);
    for _ in 0..70 {
        chip.perform(&action).unwrap();
    }
    fake.borrow_mut().now += 20_000;
    assert_eq!(chip.perform(&action), Err(Failure::Silent));

    set(|extra| extra.is_gone = true);
    assert_eq!(chip.receive().err(), Some(Failure::Bus(Gone)));
    assert_eq!(chip.start(&file().0), Err(Failure::Silent));
    chip.stop();
}
