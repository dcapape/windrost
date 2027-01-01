//! A whole network around a made-up card: an access point, and the computer that uses the card.

use super::program::{Installed, Near, OWN, Program};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::element;
use wifi::security::{Method, Skills};
use wifi::station::{Action, Event, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;

pub const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
pub const OTHER: Mac = [2, 0, 0, 0, 0, 7];
pub const HOME: Channel = Channel {
    band: Band::Two,
    number: 6,
};

/// What a board says of its channels: 14 is not used, and 52 and 149 have their things.
pub fn board_channels(has_five: bool) -> Vec<[u8; 2]> {
    let mut all: Vec<[u8; 2]> = (1..=14).map(|one| [one, 0]).collect();
    all[2][1] = 1;
    if has_five {
        all.extend([36, 40, 44, 48].map(|one| [one, 0]));
        all.extend([[52, 3], [56, 0x83], [149, 8], [153, 4], [165, 0xC]]);
    }
    all
}

pub type Random = fn(&mut [u8; 32]) -> bool;

pub fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

/// What the tests need of a card, whatever the way to it.
pub trait Device {
    fn mac(&self) -> Mac;
    fn abilities(&self) -> Vec<(Band, Vec<u8>)>;
    fn skills(&self) -> Skills;
    /// It is an error of the test if it fails.
    fn hear(&mut self) -> Vec<Report>;
    fn obey(&mut self, action: &Action);
}

/// And of who pretends to be the card.
pub trait Side {
    fn program(&mut self) -> &mut Program;
    fn now(&self) -> u64;
    fn wait(&mut self, milliseconds: u64);
}

pub struct World<D, S> {
    pub chip: D,
    pub fake: Rc<RefCell<S>>,
    pub station: Station,
    pub point: AccessPoint<Random>,
    pub guest: Option<Guest<Random>>,
    pub events: Vec<Event>,
    pub arrived: Vec<Vec<u8>>,
    /// The chip says that it is in after what comes first.
    pub is_late: bool,
    pub channel: Channel,
    /// What the network says besides.
    pub more: Vec<u8>,
}

impl<D: Device, S: Side> World<D, S> {
    pub fn new((chip, fake): (D, Rc<RefCell<S>>), method: Option<Method>) -> Self {
        let station = Station::new(chip.mac(), chip.abilities());
        let station = station.with_skills(chip.skills()).with_slow_entry(true);
        let password = b"contrasena";
        Self {
            chip,
            fake,
            station,
            point: AccessPoint::new(NETWORK, b"casa", method, password, random as Random),
            guest: None,
            events: Vec::new(),
            arrived: Vec::new(),
            is_late: false,
            channel: HOME,
            more: Vec::new(),
        }
    }

    fn check_key(&self, own: &Installed, is_for_all: bool) {
        let keys = self.point.keys.as_ref().unwrap();
        let (key, counter) = match is_for_all {
            true => (keys.group.key, keys.group.sequence),
            false => (keys.keys.as_ref().unwrap().data, [0; 6]),
        };
        assert_eq!(own.key[..16], key);
        let is_old = is_for_all && self.point.has_old_group;
        assert_eq!(own.cipher, if is_old { 1 } else { 2 });
        if is_old {
            let (network, computers) = OLD_SIGNING.split_at(8);
            assert_eq!(own.key[16..], [computers, network].concat());
        }
        if let Some(said) = own.counter {
            assert_eq!(said, [&counter[..], &[0, 0]].concat()[..]);
            let number = if is_for_all { keys.group.number } else { 0 };
            assert_eq!(own.number, Some(number));
        }
    }

    /// What the network sends goes through the chip, which decrypts what it has the key of.
    pub fn hear(&mut self, (frame, is_protected): Sent) {
        let mut fake = self.fake.borrow_mut();
        let program = fake.program();
        match frame[0] {
            0xC0 => program.lose(8, u16::from(frame[24])),
            0xB0 => program.hear_order(&frame),
            _ => {
                assert_eq!(frame[0], 8);
                if is_protected {
                    let is_for_all = frame[4] & 1 != 0;
                    let own = if is_for_all {
                        &program.group
                    } else {
                        &program.pairwise
                    };
                    self.check_key(own.as_ref().expect("without its key"), is_for_all);
                }
                assert_eq!(frame[24..30], [0xAA, 0xAA, 3, 0, 0, 0]);
                let ethernet = [&frame[4..10], &frame[16..22], &frame[30..]].concat();
                program.hear(&ethernet);
            }
        }
    }

    /// What the chip says to the network to come in, and what the network answers.
    fn carry_entry(&mut self) {
        let entering = self.fake.borrow_mut().program().entering.clone();
        let Some(entering) = entering else {
            return;
        };
        let frame = |kind: u8, body: &[u8]| {
            wifi::frame::management(kind, NETWORK, OWN, entering.network, body)
        };
        let is_proof = entering.get(0x11F) == Some(&[6, 0]);
        assert_eq!(entering.get(0x233).is_some(), is_proof);
        if !is_proof {
            assert_eq!(entering.get(0x11F), Some(&[0, 0][..]));
            let proved = self.point.receive(&frame(0xB0, &[0, 0, 1, 0, 0, 0]));
            assert_eq!(proved[0].0[24..30], [0, 0, 2, 0, 0, 0]);
        }
        let mut body = vec![0x11, 0, 10, 0];
        element::write(&mut body, 0, entering.get(0).unwrap());
        if let Some(security) = entering.get(0x30) {
            element::write(&mut body, 0x30, security);
        }
        let mut answers = self.point.receive(&frame(0, &body)).into_iter();
        let (answer, _) = answers.next().unwrap();
        let number = |at: usize| u16::from_le_bytes([answer[at], answer[at + 1]]);
        if self.is_late {
            for one in answers.by_ref() {
                self.hear(one);
            }
        }
        let numbers = [24, 26, 28].map(number);
        self.fake
            .borrow_mut()
            .program()
            .answer_entry(numbers, &answer[30..]);
        for one in answers {
            self.hear(one);
        }
    }

    pub fn carry(&mut self) {
        self.carry_entry();
        let said = std::mem::take(&mut self.fake.borrow_mut().program().said);
        for frame in said {
            for answer in self.point.receive(&frame) {
                self.hear(answer);
            }
        }
        let sent = std::mem::take(&mut self.fake.borrow_mut().program().sent);
        for one in sent {
            let ethernet = &one.ethernet;
            let is_of_keys = ethernet[12..14] == [0x88, 0x8E];
            assert_eq!(is_of_keys, one.mark != 0);
            assert!(is_of_keys || one.is_protected == self.point.method.is_some());
            // The answers with which the keys are agreed on, with nothing: the other one has none yet.
            let is_done = self.point.keys.as_ref().is_some_and(|keys| keys.is_done);
            assert!(!is_of_keys || one.is_protected == is_done);
            let mut frame = vec![8, 1, 0, 0];
            frame.extend(NETWORK);
            frame.extend(&ethernet[6..12]);
            frame.extend(&ethernet[..6]);
            frame.extend([0, 0, 0xAA, 0xAA, 3, 0, 0, 0]);
            frame.extend(&ethernet[12..]);
            for answer in self.point.receive(&frame) {
                self.hear(answer);
            }
        }
    }

    pub fn obey(&mut self, orders: Vec<Order>) {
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

    /// Goes on until nothing happens for a while.
    pub fn settle(&mut self) {
        let mut quiet = 0;
        while quiet < 5 {
            quiet += 1;
            self.fake.borrow_mut().wait(1);
            let now = self.fake.borrow().now();
            for report in self.chip.hear() {
                quiet = 0;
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
            self.carry();
            self.station.tick(now);
            while let Some(action) = self.station.next_action() {
                quiet = 0;
                self.chip.obey(&action);
                self.carry();
            }
            while let Some(event) = self.station.next_event() {
                quiet = 0;
                let orders = self.guest.as_mut().map(|guest| guest.receive(&event));
                self.obey(orders.unwrap_or_default());
                self.events.push(event);
            }
        }
    }

    /// The network, as it is heard.
    pub fn near(&self) -> Near {
        let beacon = self.point.beacon();
        let mut elements = beacon[36..].to_vec();
        elements.extend(&self.more);
        Near {
            mac: NETWORK,
            channel: self.channel,
            signal: -35,
            abilities: u16::from_le_bytes([beacon[34], beacon[35]]),
            elements,
            hidden: None,
        }
    }

    pub fn search(&mut self) {
        self.station.scan(b"");
        for _ in 0..200 {
            self.settle();
            if !self.station.is_scanning() {
                return;
            }
            self.fake.borrow_mut().wait(100);
        }
        panic!("the search does not end");
    }

    pub fn find(&mut self) {
        self.point.number = self.channel.number;
        let near = self.near();
        self.fake.borrow_mut().program().near = vec![near];
        self.search();
        assert_eq!(self.events, [Event::Scanned]);
        let found = &self.station.networks()[0];
        assert_eq!((found.channel, found.signal), (self.channel, -35));
        assert_eq!(found.name, b"casa");
    }

    pub fn ask_in(&mut self) {
        let network = self.station.networks()[0].clone();
        let now = self.fake.borrow().now();
        if self.point.method.is_some() {
            let password = b"contrasena";
            let (guest, way, orders) =
                Guest::with_skills(password, network, OWN, self.chip.skills(), random as Random)
                    .unwrap();
            self.guest = Some(guest);
            assert!(self.station.join(NETWORK, way, now));
            self.obey(orders);
        } else {
            let way = wifi::station::Way::Open;
            assert!(self.station.join(NETWORK, way, now));
        }
        self.settle();
    }

    pub fn join(&mut self) {
        self.ask_in();
        assert_eq!(self.station.state(), State::Connected, "{:?}", self.events);
    }

    pub fn check_data(&mut self) {
        let out = [&OTHER[..], &OWN, &[8, 0], b"hola"].concat();
        assert!(self.station.send(&out));
        self.settle();
        assert_eq!(std::mem::take(&mut self.point.arrived), [out]);
        for to in [OWN, wifi::EVERYONE] {
            for _ in 0..2 {
                let back = [&to[..], &OTHER, &[8, 0], b"adios"].concat();
                let sent = self.point.send(&back);
                self.hear(sent);
                self.settle();
                assert_eq!(std::mem::take(&mut self.arrived), [back]);
            }
        }
    }

    pub fn change_key(&mut self, number: u8) {
        let group = Shared {
            number,
            key: [0x22; 16],
            signing: None,
            sequence: [9, 8, 0, 0, 0, 0],
        };
        let sent = self.point.change(group).unwrap();
        self.hear(sent);
        self.settle();
        let group = self.fake.borrow_mut().program().group.clone().unwrap();
        assert_eq!(group.key[..16], [0x22; 16]);
    }
}

/// Comes in, says something, searches meanwhile, changes the key of everyone, and leaves.
pub fn whole_connection<D: Device, S: Side>(world: &mut World<D, S>) {
    world.find();
    world.join();
    world.check_data();
    world.search();
    world.check_data();
    if world.point.method.is_some() {
        world.change_key(2);
        world.check_data();
    }
    world.station.leave();
    world.settle();
    let mut fake = world.fake.borrow_mut();
    let program = fake.program();
    assert!(program.network.is_none() && program.pairwise.is_none());
    // With the reason that was said to the network.
    assert_eq!(program.left, [(NETWORK, 3)]);
}
