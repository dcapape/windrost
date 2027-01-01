//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;
#[path = "../../card/tests/in_the_air/mod.rs"]
mod in_the_air;

use fake::board::{Board, Extra};
use fake::{Fake, OWN, Reach, Wire, file, file_of, started};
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
const BY_USB: &[Model] = <Usb<Wire>>::MODELS;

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

/// Where the network is: in 5 GHz, if it can go there.
fn home(model: Model) -> Channel {
    match model {
        Model::Rtl8723d => Channel {
            band: Band::Two,
            number: 6,
        },
        _ => Channel {
            band: Band::Five,
            number: 36,
        },
    }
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
        point.number = home(model).number;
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
        let model = self.fake.borrow().model;
        assert_eq!((found.channel, found.signal), (home(model), -35));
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
    for (model, (method, has_old_group)) in L::MODELS
        .iter()
        .flat_map(|model| all.clone().map(move |one| (*model, one)))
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
    for &model in BY_USB {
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
        let least = if home(model).band == Band::Two { 3 } else { 10 };
        assert!(
            channels
                .iter()
                .filter(|&&one| one == home(model).number)
                .count()
                > least
        );
        assert_eq!(channels.last(), Some(&home(model).number));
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

/// In 5 GHz, and in the last ones of 2.4 GHz, nobody asks before hearing a network of that channel.
#[test]
fn a_hidden_network_where_it_has_to_listen() {
    let heard = |name: &[u8], number: u8, says: u8, band: Band| {
        let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8822b);
        fake.borrow_mut().channels.clear();
        chip.perform(&Action::Scan(name.into())).unwrap();
        let mut beacon = vec![0; 36];
        beacon[0] = kind::BEACON;
        beacon[4..10].fill(0xFF);
        beacon[10..16].copy_from_slice(&NETWORK);
        beacon.extend([0, 0, 3, 1, says]);
        let mut is_done = false;
        while !is_done {
            fake.borrow_mut().now += 5;
            let is_there = fake.borrow().channels.last() == Some(&number);
            if is_there {
                let mut fake = fake.borrow_mut();
                let about = fake.heard(-50);
                fake.hear(0, &about, &beacon);
            }
            let reports = chip.receive().unwrap();
            is_done = reports.iter().any(|one| matches!(one, Report::Scanned));
        }
        let first = if band == Band::Two { 11 } else { 0 };
        fake.borrow().sent.len() - first.max(11)
    };
    assert_eq!(heard(b"Secreta", 100, 100, Band::Five), 1);
    assert_eq!(heard(b"Secreta", 13, 13, Band::Two), 1);
    // It is the one of the channel next to it.
    assert_eq!(heard(b"Secreta", 12, 11, Band::Two), 0);
    // Nobody is looked for by name.
    assert_eq!(heard(b"", 100, 100, Band::Five), 0);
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
    for &model in BY_USB {
        let (mut chip, fake) =
            enter::<Usb<Wire>>(model, &fast(home(model).band, home(model).number));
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
        // A speed that does not exist is not used to look after the radio.
        for speed in 0..=0xFF {
            let mut own = fake.borrow_mut();
            own.tell(0x0C, &[speed, 0, 0, 0]);
            own.now += 2000;
            let warmth = u32::from(speed) % 0x40;
            for radio in &mut own.radios {
                radio.insert(0x42, warmth << 10 | warmth << 1);
            }
            drop(own);
            while !fake.borrow().out.is_empty() {
                chip.receive().unwrap();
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
    it_looks_after_the_radio_by::<Usb<Wire>>();
    it_looks_after_the_radio_by::<Pci<Board>>();
}

fn it_looks_after_the_radio_by<L: Reach>() {
    for &model in L::MODELS {
        let (mut chip, fake) = enter::<L>(model, &fast(Band::Two, 6));
        let heard = fake.borrow().heard(-40);
        let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
        let calibrated = |fake: &Fake| {
            let orders = fake.long_orders.iter().filter(|one| one[2] == 0x0E);
            // The last one is measured twice, and both agree.
            // Twelve measurements each time: three of each of its four radios.
            let of_four = fake.four.shots.len() / 12;
            orders.count() + fake.older.measured + fake.single.rounds / 2 + of_four
        };
        let before = calibrated(&fake.borrow());
        let mut turn = |warmth: u32, mistakes: u32| {
            let mut one = fake.borrow_mut();
            let place = if model == Model::Rtl8822c { 1 } else { 10 };
            for radio in &mut one.radios {
                radio.insert(0x42, warmth << place);
            }
            one.set(0xF48, mistakes);
            one.set(0x2D08, mistakes);
            one.set(0xDA4, mistakes);
            one.now += 2000;
            one.hear(0, &heard, &[&beacon[..], &[0; 14]].concat());
            drop(one);
            chip.receive().unwrap();
        };
        (0..4).for_each(|_| turn(0x1A, 0));
        let corrected = |fake: &Fake| [0xC1C, 0xC94, 0x18A0, 0xC80].map(|at| fake.register(at));
        let before_that = corrected(&fake.borrow());
        assert_eq!(calibrated(&fake.borrow()), before);
        (0..80).for_each(|_| turn(0x2A, 4000));
        let own = fake.borrow();
        // It is told how the network is heard, and with a strong one it listens less.
        let signal = own.orders.iter().rfind(|one| one[0] == 0x42).unwrap();
        // With two radios, what counts is what they hear between them.
        let is_alone = own.has_one_radio() || own.has_four();
        let mean = if is_alone { 60 } else { 58 };
        assert_eq!(signal[1..4], [0, 0, mean]);
        let gain = if model == Model::Rtl8822c {
            0x1D70
        } else {
            0xC50
        };
        assert!((60..=0x5A).contains(&(own.byte(gain) & 0x7F)));
        // The first time it is told everything, and then it goes on from where it was.
        let speeds = own.orders.iter().filter(|one| one[0] == 0x40);
        let goes_on: Vec<_> = speeds.map(|one| one[3] >> 3 & 1).collect();
        assert_eq!(
            (goes_on[0], goes_on[1..].iter().all(|&one| one == 1)),
            (0, true)
        );
        assert!(goes_on.len() > 9);
        // What the warmth takes away is given back, and it has been calibrated again.
        assert_ne!(corrected(&own), before_that);
        match model {
            // This one adjusts its crystal instead.
            Model::Rtl8822c => assert_eq!(own.radios[1][&0xBB], 0x80010),
            _ => assert_eq!(calibrated(&own), before + 1),
        }
    }
}

/// Before it uses a channel, the RTL8822C measures its amplifiers in it.
#[test]
fn the_newest_measures_each_channel() {
    let (mut chip, fake) = enter::<Usb<Wire>>(Model::Rtl8822c, &fast(Band::Five, 36));
    let own = fake.borrow();
    for radio in 0..2 {
        let step = |at: u32| own.newest.steps[&(radio, 0x200 + at)];
        // What one step lacks, also those below.
        let all: Vec<u32> = (0..11).map(step).collect();
        let more = fake::newest::STEP | 1 << 12;
        let same = fake::newest::STEP;
        assert_eq!(all[..5], [same, more, more, more, same]);
        assert!(all[5..].iter().all(|&one| one == same));
    }
    // The curve that it has heard is the one that it is given, with the second half turned round.
    assert_eq!(own.register(0x1B0C), 0x0100_1FDF);
    assert_eq!(own.byte(0x1B04), 0x5B);
    // Its queues go out again, and Bluetooth knows that it has ended.
    assert_eq!(own.byte(0x522), 0);
    let warned = own.orders.iter().filter(|one| one[0] == 0x6D);
    assert_eq!(warned.map(|one| one[1]).collect::<Vec<_>>(), [1, 0]);
    // It is told apart what it is measured with: it is measured once in each radio.
    let measured = |shots: &[u32]| shots.iter().filter(|&&one| one >> 1 == 0xB).count();
    let count = measured(&own.newest.shots);
    assert_eq!(count, 2);
    drop(own);
    // In the same channel it is still worth, and in another one it is not.
    chip.perform(&Action::Leave).unwrap();
    come_in(&mut chip, &fake, &fast(Band::Five, 36));
    assert_eq!(measured(&fake.borrow().newest.shots), 2);
    chip.perform(&Action::Leave).unwrap();
    come_in(&mut chip, &fake, &fast(Band::Two, 6));
    assert_eq!(measured(&fake.borrow().newest.shots), 4);
}

/// One of 802.11ac with 80 MHz, or with less.
fn wide(number: u8, how: u8, width: u8) -> Network {
    let mut network = fast(Band::Five, number);
    let faster = network.elements.iter().position(|&one| one == 45).unwrap();
    // Short pauses also with 40 MHz.
    network.elements[faster + 2] |= 1 << 6;
    let own = [0xB2, 1, 0x80, 3, 0xFA, 0xFF, 0, 0, 0xFA, 0xFF, 0, 0];
    network.elements.extend([191, 12]);
    network.elements.extend(own);
    network.elements.extend([61, 3, number, how, 0]);
    network.elements.extend([192, 5, width, 0, 0, 0, 0]);
    network
}

/// As much as it can, where it can go.
fn at_home(model: Model) -> Network {
    match home(model).band {
        Band::Two => fast(Band::Two, 6),
        _ => wide(36, 5, 1),
    }
}

#[test]
fn a_wide_network() {
    for &model in BY_USB.iter().filter(|&&one| home(one).band == Band::Five) {
        // Each piece of the 80 MHz, and one of 40.
        for (network, center, width, piece) in [
            (wide(36, 5, 1), 42, 2, 4),
            (wide(40, 7, 1), 42, 2, 2),
            (wide(44, 5, 1), 42, 2, 1),
            (wide(48, 7, 1), 42, 2, 3),
            (wide(149, 5, 0), 151, 1, 2),
            (wide(153, 7, 0), 151, 1, 1),
            (wide(157, 0, 0), 157, 0, 0),
        ] {
            let (mut chip, fake) = enter::<Usb<Wire>>(model, &network);
            assert_eq!(fake.borrow().channels.last(), Some(&center));
            assert_eq!(fake.borrow().width(), (width, piece));
            let powers = match model {
                Model::Rtl8822c => 0x3A00,
                Model::Rtl8812a | Model::Rtl8821a => 0xC10,
                _ => 0x1D00,
            };
            let is_one = fake.borrow().has_one_radio();
            let last = if is_one { 0x35 } else { 0x3F };
            let has = |at: u16| fake.borrow().registers.contains_key(&(powers + at));
            if model == Model::Rtl8814a {
                let own = fake.borrow();
                let has = |one| (0..4).all(|radio| own.four.powers.contains_key(&(radio, one)));
                assert!((0x2C..=last as u8).all(has));
            } else {
                assert!((0x2C..=last).all(has));
            }
            {
                let own = fake.borrow();
                let told = own.orders.iter().rfind(|one| one[0] == 0x40).unwrap();
                let has_correction = !is_one && !own.is_older();
                let correction = if has_correction { 1 << 2 } else { 0 };
                let family = if is_one { 10 } else { 9 };
                assert_eq!(told[2], family | 1 << 5 | 1 << 7);
                assert_eq!(told[3], width as u8 | correction | 1 << 4 | 1 << 6);
                // The last speed does not exist with 20 MHz.
                let of_one = if width == 0 { 0x1FF } else { 0x3FF };
                let of_two = if is_one { 0 } else { of_one << 22 };
                let mask = 0x10 | of_one << 12 | of_two;
                assert_eq!(fake::word(told, 4), mask);
            }
            let frame = frame_to_network(0x88, b"\0\0hola");
            let send = |chip: &mut Chip<Usb<Wire>>| {
                let action = Action::Send {
                    frame: frame.clone(),
                    is_protected: false,
                };
                chip.perform(&action).unwrap();
                fake.borrow_mut().sent.pop().unwrap().1
            };
            let words = send(&mut chip);
            let last = match (is_one, width) {
                (true, 0) => 0x34,
                (true, _) => 0x35,
                (_, 0) => 0x3E,
                _ => 0x3F,
            };
            assert_eq!((words[4] & 0x7F, words[5] >> 5 & 0b11), (last, width));
            // It comes back to the whole of it after looking in others.
            chip.perform(&Action::Scan(Vec::new())).unwrap();
            fake.borrow_mut().now += 200;
            chip.receive().unwrap();
            assert_ne!(fake.borrow().channels.last(), Some(&center));
            assert_eq!(fake.borrow().width().0, 0);
            send(&mut chip);
            assert_eq!(fake.borrow().width(), (width, piece));
        }
    }
}

/// What the network announced was not so: it is told when it comes in.
#[test]
fn a_network_that_is_less_than_it_seemed() {
    let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8822b);
    chip.perform(&Action::Join(wide(36, 5, 1))).unwrap();
    assert_eq!(fake.borrow().width(), (2, 4));
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: false,
    })
    .unwrap();
    assert_eq!(fake.borrow().width(), (0, 0));

    // And one that becomes narrower is left, after it has said it several times.
    let (mut chip, fake) = enter::<Usb<Wire>>(Model::Rtl8822b, &wide(40, 7, 1));
    let now = wide(40, 0, 0);
    let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    let beacon = [&start[..], &[0; 14], &now.elements].concat();
    for expected in [0, 0, 1] {
        fake.borrow_mut().hear(0, &[], &beacon);
        let all = chip.receive().unwrap();
        let lost = all.iter().filter(|one| matches!(one, Report::Lost));
        assert_eq!(lost.count(), expected);
    }
}

/// Some are sold with less in them.
#[test]
fn one_that_can_do_less() {
    for (says, kind, has_wide, has_fastest) in [
        (7, 3, true, true),
        (6, 3, true, false),
        (1, 3, false, false),
        (0, 2, true, false),
    ] {
        let (mut chip, fake) = fake::off::<Usb<Wire>>(Model::Rtl8822b);
        fake.borrow_mut().abilities = [2 << 5 | says, kind << 2];
        chip.start(&file().0).unwrap();
        let (band, five) = chip.abilities().pop().unwrap();
        assert_eq!(band, Band::Five);
        let find = |kind| wifi::element::find(&five, kind).map(|one| one.body.to_vec());
        assert_eq!(find(45).unwrap()[0] & 1 << 1 != 0, has_wide);
        assert_eq!(find(191).is_some(), has_fastest);
        come_in(&mut chip, &fake, &wide(36, 5, 1));
        let width = match (has_wide, has_fastest) {
            (_, true) => 2,
            (true, _) => 1,
            _ => 0,
        };
        assert_eq!(fake.borrow().width().0, width);
    }
}

/// Something of the network that is not data, and what it is answered.
fn say<L: Reach>(chip: &mut Chip<L>, fake: &Rc<RefCell<Fake>>, body: &[u8]) -> Vec<fake::Sent> {
    let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0, 0]].concat();
    fake.borrow_mut().hear(0, &[], &[&start[..], body].concat());
    // It is not for anyone else.
    assert!(chip.receive().unwrap().is_empty());
    std::mem::take(&mut fake.borrow_mut().sent)
}

#[test]
fn several_that_come_in_a_row() {
    several_that_come_in_a_row_by::<Usb<Wire>>();
    several_that_come_in_a_row_by::<Pci<Board>>();
}

fn several_that_come_in_a_row_by<L: Reach>() {
    for &model in L::MODELS {
        let (mut chip, fake) = enter::<L>(model, &at_home(model));
        let asks = [3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0];
        let answers = say(&mut chip, &fake, &asks);
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].2[24..], [3, 1, 9, 0, 0, 2 | 5 << 2, 16, 0, 0]);
        let mut hear = |order: u8| {
            let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
            let frame = [&start[..], &[order << 4, 0, 5, 0], b"data"].concat();
            fake.borrow_mut().hear(0, &[], &frame);
            let order = |(frame, _): (Vec<u8>, Heard)| frame[22] >> 4;
            read(&mut chip).into_iter().map(order).collect::<Vec<_>>()
        };
        assert_eq!(hear(5), [5]);
        assert!(hear(7).is_empty());
        assert!(hear(8).is_empty());
        assert_eq!(hear(6), [6, 7, 8]);
        assert!(hear(6).is_empty());
        // It ends.
        let ends = [3, 2, 0, 1 << 3 | 5 << 4, 1, 0];
        assert!(say(&mut chip, &fake, &ends).is_empty());
    }
}

#[test]
fn several_that_go_out_in_a_row() {
    several_that_go_out_in_a_row_by::<Usb<Wire>>();
    several_that_go_out_in_a_row_by::<Pci<Board>>();
}

fn several_that_go_out_in_a_row_by<L: Reach>() {
    for &model in L::MODELS {
        let (mut chip, fake) = enter::<L>(model, &at_home(model));
        let send = |chip: &mut Chip<L>, count: u8, priority: u8| {
            for at in 0..count {
                let more = [&[priority, 0][..], b"data", &[at]].concat();
                let action = Action::Send {
                    frame: frame_to_network(0x88, &more),
                    is_protected: false,
                };
                chip.perform(&action).unwrap();
            }
            std::mem::take(&mut fake.borrow_mut().sent)
        };
        let row = |one: &fake::Sent| (one.1[2] >> 12 & 1, one.1[3] >> 17 & 0x1F);
        let order = |one: &fake::Sent| one.1[9] >> 12;
        let sent = send(&mut chip, 20, 0);
        // The last ones wait for the answer, and the first one that it says is the next one.
        assert_eq!(sent.len(), 17);
        assert!(sent.iter().all(|one| row(one) == (0, 0)));
        assert_eq!(sent[16].2[24..], [3, 0, 1, 2, 16, 0, 0, 0, 1]);
        let sent = say(&mut chip, &fake, &[3, 1, 1, 0, 0, 2, 8, 0, 0]);
        assert_eq!(sent.iter().map(order).collect::<Vec<_>>(), [16, 17, 18, 19]);
        // Thirty-two at most, with 8 microseconds between two.
        assert!(sent.iter().all(|one| row(one) == (1, 16)));
        assert!(sent.iter().all(|one| one.1[2] >> 20 & 0b111 == 5));
        assert_eq!(row(&send(&mut chip, 1, 0)[0]), (1, 16));
        // The rest of the priorities go one by one.
        assert_eq!(row(&send(&mut chip, 1, 5)[0]), (0, 0));
        // It no longer takes them.
        assert!(say(&mut chip, &fake, &[3, 2, 0, 0, 1, 0]).is_empty());
        assert_eq!(row(&send(&mut chip, 1, 0)[0]), (0, 0));
        // When it comes in again, everything starts again.
        chip.perform(&Action::Leave).unwrap();
        come_in(&mut chip, &fake, &at_home(model));
        fake.borrow_mut().sent.clear();
        assert_eq!(order(&send(&mut chip, 1, 0)[0]), 0);
    }
}

/// Headphones in the same chip, with one antenna for both.
#[test]
fn it_takes_turns_with_bluetooth() {
    const IS_ON: u16 = 1 << 1;
    const MUSIC: u8 = 1 << 6 | 1 << 3 | 1 << 0;
    let has_it = |one: &&Model| **one != Model::Rtl8814a;
    for &model in <Pci<Board>>::MODELS.iter().filter(has_it) {
        let (mut chip, fake) = fake::off::<Usb<Wire>>(model);
        let mut whole = fake::whole_fuse(model);
        whole[0xC3] = 1;
        fake.borrow_mut().write_inside(&whole);
        fake.borrow_mut().bluetooth = IS_ON;
        chip.start(&file_of(model).0).unwrap();
        let has_asked = |fake: &Fake| fake.orders.iter().any(|one| one[..2] == [0x61, 1]);
        assert!(has_asked(&fake.borrow()));
        come_in(&mut chip, &fake, &fast(Band::Two, 6));
        let last = |number: u8| {
            let own = fake.borrow();
            let one = own.orders.iter().rfind(|one| one[0] == number);
            one.map(|one| one[1..6].to_vec())
        };
        let first = || {
            let own = fake.borrow();
            [own.register(0x6C0), own.register(0x6C4)]
        };
        let usual = [0x42A, 0x430, 0x434].map(|one| fake.borrow().register(one));
        let longest = fake.borrow().byte(0x455);

        // It is quiet, and Bluetooth has more time.
        fake.borrow_mut().tell(9, &[2, MUSIC, 0, 0, 0, 0, 0]);
        chip.receive().unwrap();
        assert_eq!(last(0x60), Some(vec![0x51, 8, 3, 0x10, 0x55]));
        assert_eq!(last(0x69).unwrap()[..2], [0x0B, 0xC1]);
        assert_eq!(first(), [0x6655_5555, 0x5A5A_5A5A]);
        assert_eq!(fake.borrow().half(0x42A), 0x0808);
        assert_eq!(fake.borrow().byte(0x455), 0x20);

        // The same thing said again changes nothing.
        let said = fake.borrow().orders.len();
        fake.borrow_mut().tell(9, &[2, MUSIC, 0, 0, 0, 0, 0]);
        chip.receive().unwrap();
        assert_eq!(fake.borrow().orders.len(), said);

        // A lot goes out.
        let action = Action::Send {
            frame: frame_to_network(8, b"hola"),
            is_protected: false,
        };
        (0..150).for_each(|_| chip.perform(&action).unwrap());
        fake.borrow_mut().now += 2000;
        chip.receive().unwrap();
        chip.receive().unwrap();
        assert_eq!(last(0x60), Some(vec![0x51, 8, 3, 0x10, 0x54]));
        assert_eq!(fake.borrow().half(0xAA) & 1 << 9, 1 << 9);

        // It is turned off, and everything is as it was.
        fake.borrow_mut().bluetooth = 0;
        fake.borrow_mut().tell(9, &[4, 0, 0]);
        chip.receive().unwrap();
        assert_eq!(last(0x60), Some(vec![0; 5]));
        assert_eq!(first(), [0x6655_5555; 2]);
        let now = [0x42A, 0x430, 0x434].map(|one| fake.borrow().register(one));
        assert_eq!(now, usual);
        assert_eq!(fake.borrow().byte(0x455), longest);
    }
}

/// A slot where the notes may arrive late, and where the card may be taken out.
#[test]
fn a_slow_slot() {
    let fake = Rc::new(RefCell::new(Fake::new(Model::Rtl8821c)));
    let (board, extra) = Board::new(fake.clone());
    let mut chip = Chip::new(Pci::new(board), Model::Rtl8821c, fake::SPARE);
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

/// The older ones are measured by this computer, and what is found is what they use.
#[test]
fn the_older_ones_are_measured() {
    use fake::older::{HEARD, SENT};
    for model in [Model::Rtl8812a, Model::Rtl8821a] {
        for (is_deaf, number) in [(false, 36), (false, 100), (true, 36)] {
            let (mut chip, fake) = started::<Usb<Wire>>(model);
            fake.borrow_mut().older.is_deaf = is_deaf;
            let before = fake.borrow().older.measured;
            come_in(&mut chip, &fake, &wide(number, 5, 1));
            let own = fake.borrow();
            assert_eq!(own.older.measured, before + 1);
            let radios = if model == Model::Rtl8812a { 2 } else { 1 };
            for more in [0, 0x200].into_iter().take(radios) {
                let sent = [0xCD4, 0xCCC].map(|at| own.older.other(at + more) & 0x7FF);
                assert_eq!(sent, SENT);
                let heard = own.register(0xC10 + more);
                let expected = match is_deaf {
                    false => [HEARD[0] >> 1, HEARD[1] >> 1],
                    true => [0x100, 0],
                };
                assert_eq!([heard & 0x3FF, heard >> 16 & 0x3FF], expected);
                // With a neutral scale it would be 0x200 over 0x200, plus what its board says.
                assert_eq!(own.register(0xC1C + more) >> 21, 0x200);
            }
            // Everything that was only to measure is as it was.
            assert_eq!(own.byte(0x82F) & 1 << 7, 0);
            assert_eq!((own.byte(0x522), own.radios[0][&0xEF]), (0, 0));
        }
    }
}

/// Each of the four radios is measured, and what is found is what they use.
#[test]
fn the_four_radios_are_measured() {
    use fake::four::SENT;
    const PLACES: [u16; 4] = [0xC94, 0xE94, 0x1894, 0x1A94];
    for (network, width) in [
        (fast(Band::Two, 6), 0),
        (wide(149, 5, 0), 1),
        (wide(36, 5, 1), 2),
    ] {
        let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8814a);
        assert!(fake.borrow().four.shots.is_empty());
        let before = [0x520, 0x808, 0x838, 0x90C, 0xA14, 0x9A4, 0xCBC]
            .map(|at| (at, fake.borrow().register(at)));
        chip.perform(&Action::Join(network.clone())).unwrap();
        {
            let own = fake.borrow();
            let of_all = |which| (0..4).map(move |radio| (radio, which));
            let expected = of_all(0).chain(of_all(width + 3)).chain(of_all(9 - width));
            assert_eq!(own.four.shots, expected.collect::<Vec<_>>());
            for (radio, at) in (0_u8..).zip(PLACES) {
                assert_eq!(own.register(at) & 0xC01, 0x401);
                assert_eq!(own.four.corrections[&radio], SENT | u32::from(radio));
                let inside = &own.radios[usize::from(radio)];
                assert_eq!(inside[&0x08] >> 10, 0b00011_00011);
                assert_eq!([inside[&0xEF], inside[&0x8F]], [0, 0x8_8001]);
            }
            // What was only to measure is as it was.
            for (at, value) in before {
                let is_band = |at| at == 0x808 && width > 0;
                if !is_band(at) {
                    assert_eq!(own.register(at), value, "{at:#x}");
                }
            }
            assert_eq!(own.register(0x1A60), 0x0780_8003);
        }
        chip.perform(&Action::Leave).unwrap();

        // If they do not come out right, they are not used; and if they do not end, the same.
        for is_stuck in [false, true] {
            {
                let mut one = fake.borrow_mut();
                (one.four.is_wrong, one.four.is_stuck) = (!is_stuck, is_stuck);
                one.four.shots.clear();
            }
            chip.perform(&Action::Join(network.clone())).unwrap();
            let own = fake.borrow();
            assert_eq!(own.four.shots.len(), 4 + 16 + 16);
            assert!(PLACES.iter().all(|&at| own.register(at) & 0xC01 == 0));
            assert_eq!(own.radios[3][&0x08] == 0x8400, is_stuck);
            drop(own);
            chip.perform(&Action::Leave).unwrap();
        }
    }
}

/// What the clocks of the chip put in some channels is taken away, and only in them.
#[test]
fn the_four_radios_avoid_its_clocks() {
    const PLACES: [u16; 4] = [0x880, 0x884, 0x898, 0x89C];
    let look = |board: u8, network: &Network| {
        let (mut chip, fake) = fake::off::<Pci<Board>>(Model::Rtl8814a);
        let mut whole = fake::whole_fuse(Model::Rtl8814a);
        whole[0xCA] = board;
        fake.borrow_mut().write_inside(&whole);
        chip.start(&file_of(Model::Rtl8814a).0).unwrap();
        chip.perform(&Action::Join(network.clone())).unwrap();
        let own = fake.borrow();
        let masks = PLACES.map(|at| own.register(at));
        let has_any = own.byte(0x874) & 1;
        (own.register(0x87C) >> 13 & 0x7F, has_any, masks)
    };
    let none = (0x7E, 0, [0; 4]);
    assert_eq!(look(1, &wide(36, 5, 1)), none);
    assert_eq!(look(1, &wide(149, 5, 1)), (0x2C, 1, [0, 0, 1 << 16, 0]));
    assert_eq!(look(1, &wide(149, 5, 0)), (0x0E, 1, [1 << 16, 0, 0, 0]));
    assert_eq!(look(1, &wide(153, 0, 0)), (0x0E, 1, [0, 0, 0, 1 << 16]));
    // Some are only heard on one of the boards.
    assert_eq!(look(1, &wide(52, 5, 1)), none);
    assert_eq!(look(0, &wide(52, 5, 1)), (0x1C, 1, [0, 0, 0, 1]));
    assert_eq!(look(0, &wide(52, 5, 0)), (0x1E, 1, [0, 1, 0, 0]));
    // In 2.4 GHz, two megahertz below the middle of channel 7.
    assert_eq!(look(1, &fast(Band::Two, 7)), (3 << 1 | 1, 0, [0; 4]));
    assert_eq!(look(1, &fast(Band::Two, 1)), none);
}

/// One channel needs its own thresholds, and the next one those of before.
#[test]
fn the_four_radios_in_channel_140() {
    let (mut chip, fake) = fake::off::<Pci<Board>>(Model::Rtl8814a);
    let mut whole = fake::whole_fuse(Model::Rtl8814a);
    whole[0xCA] = 0;
    fake.borrow_mut().write_inside(&whole);
    chip.start(&file_of(Model::Rtl8814a).0).unwrap();
    let mut go = |network: &Network| {
        chip.perform(&Action::Join(network.clone())).unwrap();
        [0x82C, 0x830].map(|at| fake.borrow().register(at))
    };
    let before = go(&wide(132, 0, 0));
    let own = [0x7543_8170, 0x79A1_8A0A];
    assert_ne!(before, own);
    assert_eq!(go(&wide(140, 0, 0)), own);
    assert_eq!(go(&wide(132, 0, 0)), before);
    go(&wide(140, 0, 0));
    let wider = [before[0] & !0xF000 | 3 << 12, before[1]];
    assert_eq!(go(&wide(36, 5, 1)), wider);
}

/// It is told twice among which speeds to choose: the second time, those that it does not have to use.
#[test]
fn the_speeds_of_the_four_radios() {
    let (mut chip, fake) = enter::<Usb<Wire>>(Model::Rtl8814a, &wide(36, 5, 1));
    let own = fake.borrow();
    let at = own.orders.iter().rposition(|one| one[0] == 0x40).unwrap();
    assert_eq!(own.orders[at + 1][0], 0x46);
    assert_eq!(own.orders[at + 1][1..4], own.orders[at][1..4]);
    assert_eq!(own.orders[at + 1][4..], [0; 4]);
    assert_eq!(own.register(0x458), 0xFFFF);
    drop(own);
    chip.stop();
    assert!(!fake.borrow().is_on);
}

/// How much goes in a row is also told to the chip itself.
#[test]
fn the_rows_of_the_older_ones() {
    let (_, fake) = enter::<Usb<Wire>>(Model::Rtl8812a, &fast(Band::Five, 36));
    assert_eq!(fake.borrow().register(0x458), 1 << 31 | 0xFFFF);
}

/// The RTL8821A does not leave written whether its Bluetooth is on.
#[test]
fn an_older_one_takes_turns_with_bluetooth() {
    const MUSIC: u8 = 1 << 6 | 1 << 3 | 1 << 0;
    let model = Model::Rtl8821a;
    let (mut chip, fake) = fake::off::<Usb<Wire>>(model);
    let mut whole = fake::whole_fuse(model);
    whole[0xC3] = 1;
    fake.borrow_mut().write_inside(&whole);
    chip.start(&file_of(model).0).unwrap();
    let asked = || {
        let own = fake.borrow();
        own.orders
            .iter()
            .filter(|one| one[..2] == [0x61, 1])
            .count()
    };
    assert_eq!(asked(), 1);
    let antenna = || {
        (
            fake.borrow().byte(0xCB4),
            fake.borrow().byte(0xCB7) >> 4 & 0b11,
        )
    };
    let turn = || {
        let own = fake.borrow();
        let one = own.orders.iter().rfind(|one| one[0] == 0x60);
        one.map(|one| one[1..6].to_vec())
    };
    let set_busy = |is_busy: bool| {
        let mut fake = fake.borrow_mut();
        fake.set(0x770, if is_busy { 5 } else { 0 });
        fake.now += 2000;
    };
    set_busy(true);
    come_in(&mut chip, &fake, &fast(Band::Five, 36));
    chip.receive().unwrap();
    assert_eq!(antenna(), (0x77, 2));
    chip.perform(&Action::Leave).unwrap();
    come_in(&mut chip, &fake, &fast(Band::Two, 6));
    set_busy(true);
    chip.receive().unwrap();
    assert_eq!(antenna(), (0x66, 1));
    assert!(asked() >= 1);
    // The sixth byte does not mean the same in this one.
    fake.borrow_mut().tell(9, &[2, MUSIC, 0, 0, 0, 0xFF, 0]);
    chip.receive().unwrap();
    assert_eq!(turn(), Some(vec![0x51, 8, 3, 0x10, 0x55]));
    // It has to do nothing ten times in a row to be off.
    let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    let beacon = [&beacon[..], &[0; 14]].concat();
    for left in (0..10).rev() {
        set_busy(false);
        fake.borrow_mut().hear(0, &[], &beacon);
        chip.receive().unwrap();
        chip.receive().unwrap();
        assert_eq!(turn() == Some(vec![0; 5]), left == 0, "{left}");
    }
    chip.stop();
    assert_eq!(fake.borrow().half(0xAA), 1 << 15);
}

/// The RTL8723D is measured through its two ways out, and what is found is what it uses.
#[test]
fn the_single_one_is_measured() {
    use fake::single::{HEARD, SENT};
    for is_deaf in [false, true] {
        let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8723d);
        let start = {
            let mut own = fake.borrow_mut();
            own.single.is_deaf = is_deaf;
            // A scale of one.
            own.set(0xC80, 0x100 << 22);
            own.set(0xCD4, 0x100 << 13);
            let all = [0x522, 0x550, 0x67].map(|at| own.byte(at));
            (all, [0x948, 0x70, 0xC04, 0x85C].map(|at| own.register(at)))
        };
        come_in(&mut chip, &fake, &fast(Band::Two, 6));
        let own = fake.borrow();
        assert_eq!(own.single.rounds, 2);
        let first = own.register(0xC80);
        let of_first = [
            first & 0x3FF,
            own.register(0xC94) >> 28 << 6 | first >> 16 & 0x3F,
        ];
        assert_eq!(of_first, SENT[0]);
        let of_second = [0xCD0, 0xCD4].map(|at| own.register(at) >> 1 & 0x3FF);
        assert_eq!(of_second, SENT[1]);
        let heard = own.register(0xC14);
        let of_first = [
            heard & 0x3FF,
            own.register(0xCA0) >> 28 << 6 | heard >> 10 & 0x3F,
        ];
        let of_second = own.register(0xCD8);
        let of_second = [of_second & 0x3FF, of_second >> 12 & 0x3FF];
        let expected = if is_deaf { [[0x100, 0]; 2] } else { HEARD };
        assert_eq!([of_first, of_second], expected);
        // Everything that was only to measure is as it was.
        let all = [0x522, 0x550, 0x67].map(|at| own.byte(at));
        assert_eq!(
            [0x948, 0x70, 0xC04, 0x85C].map(|at| own.register(at)),
            start.1
        );
        assert_eq!((all[0], all[2]), (start.0[0], start.0[2]));
        assert_eq!(own.register(0xE28) >> 8, 0);
    }
}

/// In its last channels it may hear its own clocks, and it does not listen where they are.
#[test]
fn the_single_one_avoids_its_clocks() {
    for (number, is_disturbed, filter, place) in [
        (13, true, 0x0B, 0xD40),
        (13, false, 0x1F, 0),
        (6, true, 0x1F, 0),
    ] {
        let (mut chip, fake) = started::<Usb<Wire>>(Model::Rtl8723d);
        fake.borrow_mut().single.is_disturbed = is_disturbed;
        come_in(&mut chip, &fake, &fast(Band::Two, number));
        let own = fake.borrow();
        assert_eq!(own.register(0xC40) >> 24 & 0x1F, filter);
        for at in [0xD40, 0xD44, 0xD48, 0xD4C] {
            assert_eq!(own.register(at) != 0, at == place);
        }
        assert_eq!(own.register(0xD2C) >> 28 & 1 != 0, place != 0);
        assert_eq!(own.register(0x88C) >> 20 & 0b11, 0);
    }
}

/// It does not go to 5 GHz, whoever asks for it.
#[test]
fn the_single_one_stays_in_its_band() {
    let (mut chip, fake) = started::<Pci<Board>>(Model::Rtl8723d);
    let join = Action::Join(fast(Band::Five, 36));
    assert_eq!(chip.perform(&join), Err(Failure::Nonsense));
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    loop {
        fake.borrow_mut().now += 5;
        if !chip.receive().unwrap().is_empty() {
            break;
        }
    }
    let expected: Vec<u8> = (1..=13).collect();
    assert_eq!(fake.borrow().channels, expected);
}

/// It has a single antenna, and which way out it takes says whose it is.
#[test]
fn the_antenna_of_the_single_one() {
    for (says, way) in [(0, 0), (1 << 6, 0x280), (1, 0x200), (1 | 1 << 6, 0x80)] {
        let (mut chip, fake) = fake::off::<Usb<Wire>>(Model::Rtl8723d);
        let mut whole = fake::whole_fuse(Model::Rtl8723d);
        whole[0xC3] = says;
        fake.borrow_mut().write_inside(&whole);
        chip.start(&file_of(Model::Rtl8723d).0).unwrap();
        come_in(&mut chip, &fake, &fast(Band::Two, 6));
        let own = fake.borrow();
        assert_eq!(own.half(0x948), way);
        assert_eq!((own.byte(0x67) >> 7, own.byte(0x73) >> 2 & 1), (1, 1));
        drop(own);
        chip.stop();
    }
}
