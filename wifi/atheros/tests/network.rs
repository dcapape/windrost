//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;
#[path = "../../card/tests/in_the_air/mod.rs"]
mod in_the_air;

use fake::around::*;
use fake::{Card, Fake, MODELS, OWN, started};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::frame::kind;
use wifi::security::Method;
use wifi::station::{Action, Event, Heard, KeyKind, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel};
use wifi_atheros::Model;
use wifi_card::air::header;
use wifi_card::ccmp;
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

struct World {
    chip: Card,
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

impl World {
    fn new(model: Model, method: Option<Method>) -> Self {
        let (chip, fake) = started(model);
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

    fn hear(&mut self, (mut frame, is_protected): Sent) {
        self.order += 1;
        frame[22..24].copy_from_slice(&(self.order << 4).to_le_bytes());
        if is_protected {
            self.number += 1;
            frame[1] |= 0x40;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            // That of everyone had already been used when this computer came in.
            let number = self.number + if is_for_all { 1000 } else { 0 };
            let at = header(&frame).unwrap();
            let group = &keys.group;
            if !is_for_all {
                let own = keys.keys.as_ref().unwrap().data;
                ccmp::close(&own, number, &mut frame).unwrap();
            } else if self.point.has_old_group {
                let signing = OLD_SIGNING.first_chunk().unwrap();
                let which = group.number;
                frame = in_the_air::encrypted(&group.key, signing, &frame, at, number, which);
            } else {
                ccmp::close(&group.key, number, &mut frame).unwrap();
                frame[at + 3] |= group.number << 6;
            }
        }
        self.fake.borrow_mut().hear(60, &frame);
    }

    fn is_here(&self) -> bool {
        self.fake.borrow().channels.last() == Some(&frequency(self.point.number))
    }

    /// Gives the network what has gone out.
    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().sent);
        for sent in sent {
            let mut frame = sent.frame;
            if frame[0] == kind::PROBE {
                if self.is_here() {
                    const ANSWER: u8 = 0x50;
                    let mut answer = self.point.beacon();
                    answer[0] = ANSWER;
                    answer[4..10].copy_from_slice(&OWN);
                    self.hear((answer, false));
                }
                continue;
            }
            if frame[0] == kind::EMPTY {
                continue;
            }
            if frame[1] & 0x40 != 0 {
                let own = self.point.keys.as_ref().unwrap().keys.as_ref().unwrap();
                self.theirs += 1;
                assert_eq!(ccmp::open(&own.data, &mut frame), Some(self.theirs));
            }
            for answer in self.point.receive(&frame) {
                self.hear(answer);
            }
        }
    }

    fn obey(&mut self, orders: Vec<Order>) {
        let now = self.fake.borrow().now();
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
            let now = self.fake.borrow().now();
            let mut is_quiet = true;
            let reports = self.chip.receive().unwrap();
            self.carry();
            for report in reports {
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
            self.fake.borrow_mut().wait(10);
            let now = self.fake.borrow().now();
            if is_there && self.is_here() && now % 100 < 10 {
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
        assert_eq!(found.channel, home(self.fake.borrow().model));
        // Sixty over the noise.
        assert!((-50..-30).contains(&found.signal), "{}", found.signal);
    }

    fn join(&mut self) {
        let network = self.station.networks()[0].clone();
        let now = self.fake.borrow().now();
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

fn frequency(number: u8) -> u32 {
    match u32::from(number) {
        14 => 2484,
        number @ 1..=13 => 2407 + number * 5,
        number => 5000 + number * 5,
    }
}

#[test]
fn whole_connections() {
    let methods = [None, Some(Method::Password), Some(Method::Sae)];
    let all = methods.map(|method| (method, false));
    let old = (Some(Method::Password), true);
    let all = all.into_iter().chain([old]);
    for (model, (method, has_old_group)) in MODELS
        .into_iter()
        .flat_map(|model| all.clone().map(move |one| (model, one)))
    {
        let mut world = World::new(model, method);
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
        }
        // It only hears the beacons of its own.
        let filter = |world: &World| world.fake.borrow().register(0x803C) & 0x210;
        assert_eq!(filter(&world), 0x200);
        assert_eq!(world.fake.borrow().register(0x8008), 0x0000_0002);

        world.station.leave();
        world.settle();
        assert_eq!(filter(&world), 0x10);
        assert_eq!(world.fake.borrow().register(0x8008), 0);
    }
}

#[test]
fn a_network_that_goes_away() {
    for model in MODELS {
        let mut world = World::new(model, Some(Method::Password));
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
        let home = frequency(world.point.number);
        let channels = world.fake.borrow().channels.clone();
        assert!(channels.iter().filter(|&&one| one == home).count() >= 7);
        assert_eq!(channels.last(), Some(&home));
        world.check_data();

        world.wait(12_000, false);
        assert_eq!(world.station.state(), State::Out);
        let lost = Event::Left(wifi::station::Reason::Lost);
        assert_eq!(world.events.last(), Some(&lost));
    }
}

/// It stops answering, or it is taken out: what it was doing is lost, and it is known.
#[test]
fn a_chip_that_fails() {
    for model in MODELS {
        let mut world = World::new(model, Some(Method::Password));
        world.find();
        world.join();
        world.station.scan(b"");
        world.settle();
        world.fake.borrow_mut().is_gone = true;
        world.fake.borrow_mut().wait(1000);
        assert!(world.chip.receive().is_err());
        world.fake.borrow_mut().is_gone = false;
        world.chip.start().unwrap();
        let reports = world.chip.receive().unwrap();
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
}

/// The real one stops now and then, and has to be emptied without the network noticing.
#[test]
fn a_chip_that_gets_stuck() {
    for model in MODELS {
        let mut world = World::new(model, Some(Method::Sae));
        world.find();
        world.join();
        let out = [&OTHER[..], &OWN, &[8, 0], b"lost"].concat();
        let resets = world.fake.borrow().resets;
        // Those that go by USB look after what they send by themselves.
        let looks = u32::from(!fake::is_usb(model));
        world.fake.borrow_mut().is_stuck = true;
        for _ in 0..100 {
            world.station.send(&out);
            world.settle();
        }
        world.wait(1500, true);
        assert_eq!(world.fake.borrow().resets, resets);
        world.wait(2500, true);
        assert_eq!(world.fake.borrow().resets, resets + looks);
        // What was waiting is lost, with its numbers.
        world.fake.borrow_mut().is_stuck = false;
        world.theirs += 100;
        world.check_data();

        // It hears nothing: not even its network.
        let resets = world.fake.borrow().resets;
        world.fake.borrow_mut().is_deaf = true;
        world.wait(6000, true);
        assert_eq!(world.fake.borrow().resets, resets + 1);
        assert_eq!(world.station.state(), State::Connected);
        world.check_data();
    }
}

/// In 5 GHz, and in the last ones of 2.4 GHz, nobody asks before hearing a network of that channel.
#[test]
fn a_hidden_network_where_it_has_to_listen() {
    let heard = |name: &[u8], number: u8, says: u8, band: Band| {
        let (mut chip, fake) = started(Model::Ar9462);
        fake.borrow_mut().channels.clear();
        chip.perform(&Action::Scan(name.into())).unwrap();
        let mut beacon = vec![0; 36];
        beacon[0] = kind::BEACON;
        beacon[4..10].fill(0xFF);
        beacon[10..16].copy_from_slice(&NETWORK);
        beacon.extend([0, 0, 3, 1, says]);
        let mut is_done = false;
        while !is_done {
            fake.borrow_mut().wait(5);
            let is_there = fake.borrow().channels.last() == Some(&frequency(number));
            if is_there {
                fake.borrow_mut().hear(50, &beacon);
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
    for model in MODELS {
        let (mut chip, fake) = started(model);
        fake.borrow_mut().channels.clear();
        chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
        let start = fake.borrow().now();
        loop {
            fake.borrow_mut().wait(5);
            // Another one meanwhile is the same one.
            chip.perform(&Action::Scan(Vec::new())).unwrap();
            if !chip.receive().unwrap().is_empty() {
                break;
            }
        }
        let fake = fake.borrow();
        let took = fake.now() - start;
        let has_five = home(model).band == Band::Five;
        let expected = if has_five { 3000..7000 } else { 800..2000 };
        assert!(expected.contains(&took), "{took}");
        let expected: Vec<u32> = wifi_card::air::channels(has_five)
            .map(|one| frequency(one.number))
            .collect();
        assert_eq!(fake.channels, expected);
        // It only asks where it is always allowed to.
        assert_eq!(fake.sent.len(), 11);
        for sent in &fake.sent {
            assert_eq!(
                (sent.frame[0], &sent.frame[24..33]),
                (kind::PROBE, &b"\x00\x07Secreta"[..])
            );
            // At 1 Mb/s, once.
            assert_eq!((sent.words[13] >> 16, sent.words[14]), (1, 0x1B));
        }
    }
}

/// What is not data goes at the slowest speed that the network wants everyone to know.
#[test]
fn the_slowest_speed() {
    // 6 and 12, 12 and 24, 1 and 2, and none.
    let networks = [
        (Band::Two, 6, vec![0x8C, 0x98, 0x24], 0x0B),
        (Band::Five, 36, vec![0x0C, 0x98, 0xB0], 0x0A),
        (Band::Two, 6, vec![0x82, 0x84, 0x0C], 0x1B),
        (Band::Five, 36, vec![0x0C, 0x18], 0x0B),
    ];
    for (band, number, rates, slowest) in networks {
        let mut network = fast(band, number);
        network.elements = [&[1, rates.len() as u8][..], &rates].concat();
        let (mut chip, fake) = started(Model::Ar9462);
        chip.perform(&Action::Join(network)).unwrap();
        for (first, speed) in [
            (0xB0, slowest),
            (0x40, if band == Band::Two { 0x1B } else { 0x0B }),
        ] {
            let start = [&[first, 0, 0, 0][..], &NETWORK, &OWN, &NETWORK].concat();
            let frame = [&start[..], &[0; 8]].concat();
            let action = Action::Send {
                frame,
                is_protected: false,
            };
            chip.perform(&action).unwrap();
            let sent = fake.borrow_mut().sent.pop().unwrap();
            assert_eq!(sent.words[14], speed);
        }
    }
}

#[test]
fn what_goes_out() {
    let (mut chip, fake) = enter(Model::Ar9300, &fast(Band::Five, 36));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let mut send = |frame: Vec<u8>, is_protected| {
        let action = Action::Send {
            frame,
            is_protected,
        };
        chip.perform(&action).unwrap();
        refuse(&mut chip, &fake);
        // It says what has happened, and the next one is chosen with that.
        fake.borrow_mut().wait(1);
        chip.receive().unwrap();
        fake.borrow_mut().sent.pop().unwrap()
    };
    let start = [0xAA, 0xAA, 3, 0, 0, 0];
    let with = |priority: u8, kind: [u8; 2]| {
        let more = [&[priority, 0], &start[..], &kind, b"hola"].concat();
        frame_to_network(0x88, &more)
    };

    let sent = send(with(0, [8, 0]), true);
    assert_eq!(sent.queue, 1);
    let mut opened = sent.frame.clone();
    assert_eq!(ccmp::open(&[1; 16], &mut opened), Some(1));
    assert_eq!(opened[24..], with(0, [8, 0])[24..]);
    // Four ways, and the last one is the slowest.
    assert!((0..4).all(|way| sent.words[13] >> (16 + 4 * way) & 0xF > 0));
    assert_eq!(sent.words[14] >> 24, 0x0B);
    // Each priority has its queue, and its numbers.
    let queues = [(1, 0), (2, 0), (3, 1), (4, 2), (5, 2), (6, 3), (7, 3)];
    for (priority, queue) in queues {
        let sent = send(with(priority, [8, 0]), true);
        assert_eq!((sent.queue, sent.frame[22]), (queue, 0));
    }
    let sent = send(with(0, [8, 0]), true);
    assert_eq!(sent.frame[22], 0x10);

    // Those of the keys go at the slowest speed, in case the others do not arrive.
    let sent = send(with(6, [0x88, 0x8E]), false);
    assert_eq!((sent.queue, sent.words[14]), (3, 0x0B));
    // What is for everyone is only sent once.
    let mut all = with(0, [8, 0]);
    all[4..10].fill(0xFF);
    let sent = send(all, false);
    assert_eq!((sent.words[13] >> 16, sent.words[14]), (1, 0x0B));

    // It learns: the fastest one that is heard.
    let first = |sent: &fake::Sent| sent.words[14] as u8;
    for _ in 0..3000 {
        send(with(0, [8, 0]), true);
    }
    let firsts = (0..20).filter(|_| first(&send(with(0, [8, 0]), true)) == 0x97);
    assert!(firsts.count() >= 18);
}

/// With 802.11g and old cards around, they are warned.
#[test]
fn old_ones_around() {
    let mut network = fast(Band::Two, 6);
    network.elements.extend([42, 1, 2]);
    let (mut chip, fake) = enter(Model::Ar9485, &network);
    let frame = frame_to_network(0x88, &[0, 0, 0xAA, 0xAA, 3, 0, 0, 0, 8, 0, 1]);
    let action = Action::Send {
        frame,
        is_protected: false,
    };
    for _ in 0..200 {
        fake.borrow_mut().wait(1);
        chip.receive().unwrap();
        chip.perform(&action).unwrap();
        refuse(&mut chip, &fake);
    }
    let sent = fake.borrow_mut().sent.pop().unwrap();
    // The last one is slow, and has no need.
    assert_eq!(sent.words[11] >> 31, 1);
    let warns = |way: usize| sent.words[15 + way / 2] >> (16 * (way % 2) + 15) & 1 != 0;
    let is_old = |way: usize| (0x18..=0x1B).contains(&(sent.words[14] >> (8 * way) & 0xFF));
    assert!((0..4).all(|way| warns(way) != is_old(way)));
}

#[test]
fn what_comes_in() {
    let (mut chip, fake) = enter(Model::Ar9580, &fast(Band::Five, 157));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let hear = |frame: &[u8]| fake.borrow_mut().hear(35, frame);
    let plain = |order: u8, flags: u8| {
        let start = [&[0x88, flags, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0, 0, 0], b"what it says"].concat()
    };
    let closed = |order: u8, number: u64| {
        let mut frame = plain(order, 2);
        ccmp::close(&[1; 16], number, &mut frame).unwrap();
        frame
    };
    hear(&closed(1, 1));
    let (arrived, how) = read(&mut chip).pop().unwrap();
    let channel = Channel {
        band: Band::Five,
        number: 157,
    };
    assert_eq!(arrived[24..], plain(1, 2)[24..]);
    assert_eq!((how.channel, how.signal), (channel, -60));
    assert!(how.was_protected);

    // What has been changed on the way does not arrive.
    let mut broken = closed(2, 50);
    *broken.last_mut().unwrap() ^= 1;
    hear(&broken);
    assert!(read(&mut chip).is_empty());
    // Nor what the chip says that is broken, or what comes in pieces.
    let whole = [&closed(2, 50)[..], &[0; 4]].concat();
    for (end, more) in [(1 | 1 << 2, 0), (1 | 1 << 4, 0), (3, 1 << 12), (3, 0)] {
        fake.borrow_mut().leave(1, &whole, 35, end, more);
        assert!(read(&mut chip).is_empty());
    }

    // The same number, or a lower one, is a repetition.
    let mut arrives = |number: u64, order: u8| {
        hear(&closed(order, number));
        read(&mut chip).len()
    };
    assert_eq!([arrives(2, 3), arrives(2, 4), arrives(1, 5)], [1, 0, 0]);
    assert_eq!([arrives(0x1_0000_0000, 6), arrives(3, 7)], [1, 0]);

    // Without encryption, only the order number says it.
    let mut arrives = |order: u8, flags: u8| {
        hear(&plain(order, flags));
        read(&mut chip).len()
    };
    let all = [arrives(9, 2), arrives(9, 0xA), arrives(10, 0xA)];
    assert_eq!(all, [1, 0, 1]);
}

#[test]
fn several_that_come_in_a_row() {
    let (mut chip, fake) = enter(Model::Ar9462, &fast(Band::Five, 36));
    let start = [&OWN[..], &NETWORK, &NETWORK].concat();
    let mut say = |order: u8, body: &[u8]| {
        let frame = [&[0xD0, 0, 0, 0], &start[..], &[order << 4, 0], body].concat();
        fake.borrow_mut().hear(40, &frame);
        assert!(read(&mut chip).is_empty());
        std::mem::take(&mut fake.borrow_mut().sent)
    };
    let answers = say(1, &[3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0]);
    assert_eq!(answers.len(), 1);
    let answer = &answers[0].frame;
    assert_eq!(answer[24..], [3, 1, 9, 0, 0, 2 | 5 << 2, 16, 0, 0]);
    let mut hear = |order: u8| {
        let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        let frame = [&start[..], &[order << 4, 0, 5, 0], b"data"].concat();
        fake.borrow_mut().hear(40, &frame);
        let order = |(frame, _): (Vec<u8>, Heard)| frame[22] >> 4;
        read(&mut chip).into_iter().map(order).collect::<Vec<_>>()
    };
    assert_eq!(hear(5), [5]);
    assert!(hear(7).is_empty());
    assert!(hear(8).is_empty());
    assert_eq!(hear(6), [6, 7, 8]);
    assert!(hear(6).is_empty());
}

#[test]
fn garbage() {
    let mut value = 1_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    for model in MODELS {
        let (mut chip, fake) = enter(model, &fast(home(model).band, home(model).number));
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        for first in [0x88, 0x08, 0xC0, 0xB4, 0x84, 0xFF] {
            for size in 0..80 {
                let mut own = fake.borrow_mut();
                let end = 1 | random() & 0xFFFF_FFFE;
                own.leave(size % 2, &vec![first; size], -5, end, random() & 0xF000);
                own.leave(1, &vec![first; size], 5, 3, 0);
                drop(own);
                chip.receive().unwrap();
            }
        }
        // All of what it says may be anything.
        for round in 0..300 {
            {
                let mut own = fake.borrow_mut();
                let size = own.memory.len() as u32 / 4;
                for _ in 0..2000 {
                    let at = (random() % size * 4) as usize;
                    let what = random() << 24 | random();
                    own.memory[at..at + 4].copy_from_slice(&what.to_le_bytes());
                }
                own.places = Default::default();
                let some = (0..random() % 90).map(|_| random() as u8);
                let some: Vec<u8> = some.collect();
                own.inside_usb.says.push_back((random() as usize % 2, some));
                own.is_stuck = true;
                own.is_broken = true;
                own.wait(round * 7);
            }
            let frame = frame_to_network(0x88, &[0, 0, 1, 2, 3]);
            let action = Action::Send {
                frame,
                is_protected: round % 2 == 0,
            };
            chip.perform(&action).unwrap();
            let _ = chip.receive();
        }
    }
}

/// The two that share the chip with Bluetooth tell it where they are, and hear it.
#[test]
fn bluetooth() {
    for model in [Model::Ar9462, Model::Ar9565] {
        for has_bluetooth in [true, false] {
            let (mut chip, fake) = started_with(model, |fake| fake.has_bluetooth = has_bluetooth);
            come_in(&mut chip, &fast(Band::Two, 6));
            let kinds = |fake: &Fake| fake.told.iter().map(|one| one.0).collect::<Vec<_>>();
            assert!(!fake.borrow().told.is_empty());
            fake.borrow_mut().told.clear();
            if !has_bluetooth {
                continue;
            }
            // It asks for the version and the state, and it is given both.
            const TALK: u32 = 0x0C;
            for (what, answer) in [(0, 1), (3, 4)] {
                fake.borrow_mut().told.clear();
                fake.borrow_mut().tell([0, TALK | what << 8, 0, 0]);
                chip.receive().unwrap();
                let own = fake.borrow();
                let has_it = own
                    .told
                    .iter()
                    .any(|one| one.0 == 0x80 && one.1[1] & 0xFFFF == TALK | answer << 8);
                assert!(what == 3 || has_it, "{:?}", own.told);
            }
            // Messages without sense, more than fit.
            for value in 0..200_u32 {
                let what = value.wrapping_mul(0x0101_4321);
                fake.borrow_mut().tell([what, what >> 3, !what, what]);
                chip.receive().unwrap();
            }
            let _ = kinds;
        }
    }
    // The other one has three wires.
    let (_, fake) = started(Model::Ar9485);
    let own = fake.borrow();
    assert!(own.told.is_empty());
    assert_ne!(own.register(0x8170), 0);
}

/// Hours in the same network: what looks after the radio does not disturb it.
#[test]
fn it_looks_after_the_radio() {
    for model in MODELS {
        let place = home(model);
        let (mut chip, fake) = enter(model, &fast(place.band, place.number));
        let resets = fake.borrow().resets;
        let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
        for second in 0..5000 {
            let mut own = fake.borrow_mut();
            own.wait(1000);
            // In a noisy place at the start, and quiet afterwards.
            let mistakes = if second < 1000 { 5000 } else { 0 };
            for register in [0x812C, 0x8134] {
                let count = own.register(register) + mistakes;
                own.registers.insert(register, count);
            }
            for register in [0x80F4, 0x80EC, 0x80F0, 0x80F8] {
                let count = own.register(register).wrapping_add(44_000_000);
                own.registers.insert(register, count);
            }
            own.hear(30, &[&beacon[..], &[0; 14]].concat());
            drop(own);
            chip.receive().unwrap();
        }
        assert_eq!(fake.borrow().resets, resets);
        assert!(chip.receive().is_ok());
    }
}

/// It speaks less where the network says that less is allowed.
#[test]
fn how_loud_it_speaks() {
    for model in MODELS {
        let place = home(model);
        let powers = |country: Option<u8>, less: u8| {
            let mut network = fast(place.band, place.number);
            if let Some(most) = country {
                let first = if place.band == Band::Two { 1 } else { 36 };
                network
                    .elements
                    .extend([7, 6, b'E', b'S', 4, first, 13, most]);
            }
            network.elements.extend([32, 1, less]);
            let (_, fake) = enter(model, &network);
            let own = fake.borrow();
            // Those of 802.11b, 802.11a and 802.11n.
            let new = [
                0xA3C0, 0xA3C4, 0xA3CC, 0xA3D0, 0xA3D4, 0xA3E4, 0xA3E8, 0xA3EC,
            ];
            let old = [
                0x9934, 0x9938, 0xA234, 0xA238, 0xA38C, 0xA390, 0x9934, 0x9934,
            ];
            let mut registers = if own.is_old() { old } else { new };
            if own.is_old() && place.band != Band::Two {
                // Those of 802.11b are not used.
                (registers[2], registers[3]) = (0x9934, 0x9934);
            }
            let all = registers.map(|register| own.register(register).to_le_bytes());
            let most = all.into_iter().flatten().max().unwrap();
            // In the older ones they count from five decibels below, but not in the first ones.
            let is_below = own.is_old() && !fake::old::is_outside(model);
            most - if is_below { 10 } else { 0 }
        };
        let usual = powers(None, 0);
        assert!((10..=40).contains(&usual), "{usual}");
        assert_eq!(powers(Some(30), 0), usual);
        assert!(powers(Some(8), 0) <= 16);
        assert!(powers(Some(8), 3) <= 10);
        assert_eq!(powers(Some(0), 9), 0);
    }
}

/// The one that goes by USB chooses the speeds by itself, from those that it is told.
#[test]
fn the_speeds_that_it_is_told() {
    let speeds = |fake: &Rc<RefCell<Fake>>| fake.borrow().inside_usb.speeds.clone();
    let (mut chip, fake) = started(Model::Ar9271);
    chip.perform(&Action::Join(fast(Band::Two, 6))).unwrap();
    let legacy = vec![2, 4, 11, 22, 12, 18, 24, 36];
    let mut told = speeds(&fake).unwrap();
    told.0.sort_unstable();
    let mut sorted = legacy.clone();
    sorted.sort_unstable();
    assert_eq!(told, (sorted, vec![], 0));
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    let told = speeds(&fake).unwrap();
    assert_eq!((told.1, told.2), ((0..8).collect(), 1 << 3 | 1 << 2));
    assert_eq!(fake.borrow().inside_usb.nodes[&1], NETWORK);
    chip.perform(&Action::Leave).unwrap();
    assert_eq!(fake.borrow().inside_usb.nodes.len(), 1);
}

/// With an AR7010 there are two antennas, and one of them has 5 GHz.
#[test]
fn the_speeds_of_the_two_antennas() {
    for (model, band, number) in [
        (Model::Ar9280Usb, Band::Five, 36),
        (Model::Ar9280Usb, Band::Two, 1),
        (Model::Ar9287Usb, Band::Two, 11),
    ] {
        let (_chip, fake) = enter(model, &fast(band, number));
        let own = fake.borrow();
        let (_, faster, how) = own.inside_usb.speeds.clone().unwrap();
        assert_eq!(faster, (0..16).collect::<Vec<_>>());
        assert_eq!(how & !(1 << 2), 1 << 3 | 1);
    }
}

/// The older ones forget now and then to say that they have finished with one. That one is lost, with the
/// one after it, and nothing else.
#[test]
fn one_that_is_not_said() {
    let (mut chip, fake) = enter(Model::Ar9285, &fast(Band::Two, 6));
    let frame = |order: u8| {
        let start = [&[0x08, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0], b"what it says"].concat()
    };
    for round in 0..200 {
        fake.borrow_mut().old.forgets = 1;
        fake.borrow_mut().hear(30, &frame(1));
        assert!(read(&mut chip).is_empty());
        fake.borrow_mut().hear(30, &frame(2));
        assert!(read(&mut chip).is_empty(), "{round}");
        fake.borrow_mut().hear(30, &frame(3 + round % 2));
        assert_eq!(read(&mut chip).len(), 1, "{round}");
    }
    // More than fit: the ones that do are there, and it goes on.
    for order in 0..200_u8 {
        fake.borrow_mut().hear(30, &frame(order % 16));
    }
    assert!((140..=144).contains(&read(&mut chip).len()));
    fake.borrow_mut().hear(30, &frame(9));
    assert_eq!(read(&mut chip).len(), 1);
}

/// If the computer does not give the rest of a frame in time, the older ones wait for more of it before they
/// start to send it.
#[test]
fn a_slow_computer() {
    let network = fast(Band::Two, 6);
    let (mut chip, fake) = enter(Model::Ar9285, &network);
    let waits = |fake: &Rc<RefCell<Fake>>| fake.borrow().register(0x30) >> 4 & 0x3F;
    assert_eq!(waits(&fake), 4);
    let frame = frame_to_network(0x88, &[0, 0, 0xAA, 0xAA, 3, 0, 0, 0, 8, 0, 1]);
    let action = Action::Send {
        frame,
        is_protected: false,
    };
    for level in [5, 6, 7] {
        fake.borrow_mut().old.runs_out = true;
        chip.perform(&action).unwrap();
        fake.borrow_mut().wait(1);
        chip.receive().unwrap();
        assert_eq!(waits(&fake), level);
    }
    // It goes on like that in another channel, but not without end.
    chip.perform(&Action::Leave).unwrap();
    chip.perform(&Action::Join(network)).unwrap();
    assert_eq!(waits(&fake), 7);
    for _ in 0..100 {
        fake.borrow_mut().old.runs_out = true;
        chip.perform(&action).unwrap();
        fake.borrow_mut().wait(1);
        chip.receive().unwrap();
    }
    assert_eq!(waits(&fake), 31);
}
