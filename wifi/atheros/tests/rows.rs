//! Several frames for the network in a row: how they go out, and what happens when some are lost.

mod fake;

use fake::around::*;
use fake::{Card, Fake, MODELS, OWN, Sent};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::Band;
use wifi::frame::kind;
use wifi::station::{Action, KeyKind, Network};
use wifi::wire::Report;
use wifi_atheros::Model;
use wifi_card::ccmp;

/// Those that send in a row: inside the computer, and with 802.11n.
fn models() -> impl Iterator<Item = Model> {
    let all = MODELS.into_iter();
    all.filter(|&model| !fake::is_usb(model) && model != Model::Ar2427)
}

struct World {
    chip: Card,
    fake: Rc<RefCell<Fake>>,
    /// Everything that has gone out.
    sent: Vec<Sent>,
    /// How many have been given, and how many times the network has spoken.
    given: u32,
    said: u16,
    size: usize,
    is_closed: bool,
}

impl World {
    fn new(model: Model, network: &Network, change: impl Fn(&mut Fake)) -> Self {
        let (mut chip, fake) = started_with(model, |fake| {
            // 64 KB, and 4 µs.
            (fake.rows.most, fake.rows.pause) = (0xFFFF, 4.0);
            change(fake);
        });
        come_in(&mut chip, network);
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        Self {
            chip,
            fake,
            sent: Vec::new(),
            given: 0,
            said: 0,
            size: 1400,
            // It takes long, and changes little of the rest.
            is_closed: false,
        }
    }

    fn usual(model: Model) -> Self {
        let place = home(model);
        let mut world = Self::new(model, &fast(place.band, place.number), |_| {});
        world.begin(64);
        world
    }

    fn send(&mut self, count: u32) {
        for _ in 0..count {
            let mut more = vec![0, 0, 0xAA, 0xAA, 3, 0, 0, 0, 8, 0];
            more.extend(self.given.to_le_bytes());
            more.resize(self.size, 7);
            self.given += 1;
            let action = Action::Send {
                frame: frame_to_network(0x88, &more),
                is_protected: self.is_closed,
            };
            self.chip.perform(&action).unwrap();
        }
        self.look();
    }

    fn look(&mut self) {
        self.sent.append(&mut self.fake.borrow_mut().sent);
    }

    /// Lets the time go by, a millisecond each time.
    fn wait(&mut self, milliseconds: u32) {
        for _ in 0..milliseconds {
            self.fake.borrow_mut().wait(1);
            let now = self.fake.borrow().now();
            if now.is_multiple_of(100) {
                self.fake.borrow_mut().hear(30, &beacon());
            }
            self.chip.receive().unwrap();
            self.look();
        }
    }

    /// The network says something about this.
    fn say(&mut self, body: &[u8]) {
        self.said += 1;
        let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
        let order = (self.said << 4).to_le_bytes();
        let frame = [&start[..], &order, body].concat();
        self.fake.borrow_mut().hear(40, &frame);
        self.wait(1);
    }

    /// What it has been asked, if it has.
    fn asked(&self) -> Option<&Sent> {
        let is_one = |one: &&Sent| one.frame[0] == 0xD0 && one.frame[24..26] == [3, 0];
        self.sent.iter().find(is_one)
    }

    /// Until the network says that it takes them, after having learnt which speeds are good.
    fn begin(&mut self, size: u16) {
        for _ in 0..16 {
            self.send(1);
            self.wait(1);
        }
        assert!(self.asked().is_none());
        self.send(3);
        let asked = self.asked().expect("it asks").frame.clone();
        assert_eq!(asked[24..], [3, 0, 1, 2, 16, 0, 0, 0, 1]);
        let how = (2 | size << 6).to_le_bytes();
        self.say(&[3, 1, asked[26], 0, 0, how[0], how[1], 0, 0]);
        for _ in 0..300 {
            self.send(2);
            self.wait(1);
        }
        self.wait(20);
        self.check(self.given);
        self.sent.clear();
    }

    /// Everything has arrived, with what it said, and the numbers go one after another.
    fn check(&self, count: u32) {
        let mut arrived = self.fake.borrow().rows.arrived.clone();
        arrived.sort_unstable();
        arrived.dedup();
        let expected: Vec<u16> = (0..count as u16).collect();
        assert_eq!(arrived, expected, "{:?}", self.fake.borrow().model);
    }

    fn data(&self) -> impl Iterator<Item = &Sent> {
        self.sent.iter().filter(|one| one.frame[0] == 0x88)
    }

    fn rows(&self) -> Vec<usize> {
        let firsts = self.data().filter(|one| one.row.1 == 0);
        firsts.map(|one| one.row.0).collect()
    }
}

fn beacon() -> Vec<u8> {
    let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    [&start[..], &[0; 14]].concat()
}

fn number(sent: &Sent) -> u16 {
    u16::from_le_bytes([sent.frame[22], sent.frame[23]]) >> 4
}

#[test]
fn many_at_once() {
    for model in models() {
        let mut world = World::usual(model);
        world.is_closed = true;
        let start = world.given;
        world.fake.borrow_mut().rows.misses = [
            (start as u16 + 3, 1),
            (start as u16 + 20, 2),
            (start as u16 + 21, 1),
        ]
        .into();
        world.send(200);
        world.wait(30);
        world.check(world.given);
        let most = world.rows().into_iter().max().unwrap();
        assert!(most >= 8, "{model:?} {most}");
        // Each one says what it said, and only those that go again say so.
        let mut seen = std::collections::HashSet::new();
        for sent in world.data() {
            let mut frame = sent.frame.clone();
            let is_new = seen.insert(number(sent));
            assert_eq!(frame[1] & 8 == 0, is_new, "{model:?}");
            ccmp::open(&[1; 16], &mut frame).expect("it is closed");
            let own = u32::from_le_bytes(*frame[34..].first_chunk().unwrap());
            assert_eq!(own as u16, number(sent));
        }
        let times = |own: u32| {
            let own = (start + own) as u16;
            world.data().filter(|one| number(one) == own).count()
        };
        assert_eq!([times(2), times(3), times(20), times(21)], [1, 2, 3, 2]);
    }
}

/// The numbers start again after 4095.
#[test]
fn around_the_last_number() {
    let mut world = World::usual(Model::Ar9300);
    let before = world.given;
    let missing = (0..4096).step_by(7).map(|own| (own, 1));
    world.fake.borrow_mut().rows.misses = missing.collect();
    world.fake.borrow_mut().rows.arrived.clear();
    for _ in 0..150 {
        world.send(30);
        world.wait(4);
    }
    world.wait(20);
    let count = world.given - before;
    assert_eq!(count, 4500);
    let arrived = world.fake.borrow().rows.arrived.clone();
    assert_eq!(arrived.len(), 4500);
}

#[test]
fn nobody_asks_without_it() {
    let others = MODELS
        .into_iter()
        .filter(|&model| fake::is_usb(model) || model == Model::Ar2427);
    for model in others {
        let place = home(model);
        let mut world = World::new(model, &fast(place.band, place.number), |_| {});
        for _ in 0..100 {
            world.send(1);
            world.wait(1);
        }
        assert!(world.asked().is_none(), "{model:?}");
        assert!(world.sent.iter().all(|one| one.row.0 <= 1));
    }
}

/// The network is told that it is not coming, until it hears it.
#[test]
fn one_that_never_arrives() {
    for model in models() {
        let mut world = World::usual(model);
        let lost = world.given as u16 + 5;
        world.fake.borrow_mut().rows.misses = [(lost, 1000)].into();
        world.fake.borrow_mut().rows.unheard = 2;
        world.send(200);
        world.wait(100);
        let told: Vec<_> = world
            .sent
            .iter()
            .filter(|one| one.frame[0] == 0x84)
            .collect();
        assert_eq!(told.len(), 3, "{model:?}");
        for one in told {
            assert_eq!(
                (&one.frame[4..10], &one.frame[10..16]),
                (&NETWORK[..], &OWN[..])
            );
            // From there on, those that have not arrived are going to.
            let first = u16::from_le_bytes([one.frame[18], one.frame[19]]) >> 4;
            assert!((lost + 1..=world.given as u16).contains(&first), "{first}");
        }
        let tries = world.data().filter(|one| number(one) == lost).count();
        assert!((5..=31).contains(&tries), "{tries}");
        // While it was missing, the others did not go too far.
        let first = world
            .data()
            .filter(|one| number(one) == lost)
            .last()
            .unwrap();
        let place = world
            .sent
            .iter()
            .position(|one| std::ptr::eq(one, first))
            .unwrap();
        let before = world.sent[..place]
            .iter()
            .filter(|one| one.frame[0] == 0x88);
        assert!(before.map(number).max().unwrap() < lost + 64);
        let arrived = &world.fake.borrow().rows.arrived;
        let all = (0..world.given as u16).filter(|&own| own != lost);
        assert!(all.into_iter().all(|own| arrived.contains(&own)));
    }
}

/// The chip says that the network has answered, but not what: it is emptied.
#[test]
fn an_answer_that_is_not_said() {
    for model in models() {
        let mut world = World::usual(model);
        let resets = world.fake.borrow().resets;
        world.fake.borrow_mut().rows.muddles = 1;
        world.send(100);
        world.wait(50);
        assert_eq!(world.fake.borrow().resets, resets + 1, "{model:?}");
        world.check(world.given);
        assert!(world.rows().into_iter().max().unwrap() > 1);
        // If it always happens, they go one by one.
        world.fake.borrow_mut().rows.muddles = u32::MAX;
        world.send(200);
        world.wait(400);
        // Two that go together only need one.
        let more = world.fake.borrow().resets - resets;
        assert!((3..=4).contains(&more), "{more}");
        world.check(world.given);

        // What is said of another priority is not of these.
        let mut world = World::usual(model);
        world.fake.borrow_mut().rows.of_others = 2;
        world.send(100);
        world.wait(50);
        world.check(world.given);
        assert!(world.data().filter(|one| one.frame[1] & 8 != 0).count() > 2);
    }
}

#[test]
fn the_network_no_longer_takes_them() {
    for model in models() {
        let mut world = World::usual(model);
        world.send(50);
        world.say(&[3, 2, 0, 0, 1, 0]);
        world.sent.clear();
        for _ in 0..60 {
            world.send(2);
            world.wait(1);
        }
        // It asks again, and nobody answers.
        world.wait(600);
        world.check(world.given);
        assert!(world.rows().into_iter().all(|count| count == 1));

        // And another one does not want them from the start.
        let place = home(model);
        let mut world = World::new(model, &fast(place.band, place.number), |_| {});
        world.send(20);
        world.say(&[3, 1, 1, 37, 0, 2, 0x10, 0, 0]);
        world.send(20);
        world.wait(5);
        world.check(40);
        assert!(world.rows().into_iter().all(|count| count == 1));
    }
}

/// Looking for other networks, or with the chip stuck, nothing is lost.
#[test]
fn meanwhile() {
    for model in models() {
        let mut world = World::usual(model);
        let own = world.fake.borrow().channels.last().copied();
        world.chip.perform(&Action::Scan(Vec::new())).unwrap();
        let mut is_done = false;
        while !is_done {
            world.fake.borrow_mut().wait(1);
            let reports = world.chip.receive().unwrap();
            is_done = reports.iter().any(|one| matches!(one, Report::Scanned));
            world.look();
            if world.fake.borrow().now().is_multiple_of(40) {
                world.send(20);
            }
        }
        world.wait(50);
        world.check(world.given);
        assert!(world.data().all(|one| Some(one.channel) == own));
        // Once it says that it is away, nothing else goes out until it is back.
        let mut is_away = false;
        for one in &world.sent {
            match one.frame[0] {
                kind::EMPTY => is_away = one.frame[1] & 1 << 4 != 0,
                0x88 => assert!(!is_away, "{model:?}"),
                _ => {}
            }
        }

        world.fake.borrow_mut().is_stuck = true;
        world.send(150);
        world.wait(1000);
        world.fake.borrow_mut().is_stuck = false;
        world.wait(3000);
        world.check(world.given);
    }
}

/// How much fits in one depends on the network, on the chip and on the speed.
#[test]
fn how_much_fits() {
    let most = |world: &World| world.rows().into_iter().max().unwrap();
    for model in models() {
        // 8 KB, and 16 µs.
        let place = home(model);
        let mut network = fast(place.band, place.number);
        let at = network.elements.windows(2).position(|two| two == [45, 26]);
        network.elements[at.unwrap() + 4] = 7 << 2;
        let mut world = World::new(model, &network, |fake| {
            (fake.rows.most, fake.rows.pause) = (8191, 16.0);
            // Those that are not of a company need more after the first one.
            fake.registers.insert(0x40D8, 0x0080_0000);
        });
        world.begin(64);
        world.send(100);
        world.wait(50);
        assert_eq!(most(&world), 5);
        world.size = 40;
        world.send(100);
        world.wait(50);
        world.check(world.given);
        assert!(most(&world) >= 20);

        // Only the slow ones are heard: they last too much.
        let mut world = World::usual(model);
        let fast_ones = (0x81..=0x97).chain(0x08..=0x0F).chain(0x18..=0x1B);
        world.fake.borrow_mut().unheard = fast_ones.collect();
        for _ in 0..50 {
            world.send(2);
            world.wait(100);
        }
        world.sent.clear();
        world.send(100);
        world.wait(1500);
        assert!(most(&world) <= 2, "{}", most(&world));

        // It waits for few.
        let mut world = World::new(model, &fast(place.band, place.number), |_| {});
        world.begin(8);
        world.send(100);
        world.wait(50);
        world.check(world.given);
        assert_eq!(most(&world), 4);
    }
}

/// Those that ask for silence before, which the first chips can only do if what follows is short.
#[test]
fn with_old_ones_around() {
    for model in models() {
        let mut network = fast(Band::Two, 6);
        network.elements.extend([42, 1, 2]);
        let mut world = World::new(model, &network, |_| {});
        world.begin(64);
        world.send(200);
        world.wait(50);
        world.check(world.given);
        let is_first = matches!(model, Model::Ar5416 | Model::Ar5418);
        let is_long = |one: &&Sent| one.row.1 == 0 && one.row.0 > 6;
        let long: Vec<_> = world.data().filter(is_long).collect();
        assert!(!long.is_empty());
        assert!(
            long.into_iter()
                .all(|one| (one.words[11] >> 31 == 0) == is_first)
        );
    }
}

/// More than fit are lost before they have a number.
#[test]
fn too_many() {
    for model in models() {
        let mut world = World::usual(model);
        let before = world.given;
        world.send(2000);
        world.wait(100);
        let arrived = world.fake.borrow().rows.arrived.len() as u32;
        assert!((before + 256..before + 400).contains(&arrived), "{arrived}");
        world.check(arrived);
    }
}

/// If the computer does not give the rest of a frame in time, it waits for more of it before it starts.
#[test]
fn a_slow_computer() {
    for model in models() {
        let mut world = World::usual(model);
        let waits = |world: &World| world.fake.borrow().register(0x30) >> 4 & 0x3F;
        let before = waits(&world);
        for more in 1..=3 {
            world.fake.borrow_mut().rows.runs_out = true;
            world.send(1);
            world.wait(2);
            assert_eq!(waits(&world), before + more, "{model:?}");
        }
        for _ in 0..100 {
            world.fake.borrow_mut().rows.runs_out = true;
            world.send(1);
            world.wait(2);
        }
        assert_eq!(waits(&world), if model == Model::Ar9285 { 31 } else { 63 });
        world.check(world.given);
    }
}

/// Whatever the chip leaves in the memory, it goes on.
#[test]
fn garbage() {
    let mut value = 1_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    for model in models() {
        let mut world = World::usual(model);
        for round in 0..300 {
            {
                let mut own = world.fake.borrow_mut();
                let size = own.memory.len() as u32 / 4;
                for _ in 0..3000 {
                    let at = (random() % size * 4) as usize;
                    let what = random() << 24 | random();
                    own.memory[at..at + 4].copy_from_slice(&what.to_le_bytes());
                }
                own.places = Default::default();
                (own.is_stuck, own.is_broken) = (true, true);
                own.wait(round * 7);
            }
            let frame = frame_to_network(0x88, &[0, 0, 1, 2, 3]);
            for _ in 0..random() % 40 {
                let action = Action::Send {
                    frame: frame.clone(),
                    is_protected: round % 2 == 0,
                };
                world.chip.perform(&action).unwrap();
            }
            let _ = world.chip.receive();
        }
    }
}
