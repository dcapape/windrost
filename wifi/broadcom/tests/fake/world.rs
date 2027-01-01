//! A whole network around a made-up card: an access point, and the computer that uses the card.
#![allow(dead_code)]

use super::program::{Near, OWN, Program};
use std::cell::RefCell;
use std::rc::Rc;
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
    /// Gives the computer what the program says.
    fn flush(&mut self);
}

pub struct World<D, S> {
    pub chip: D,
    pub fake: Rc<RefCell<S>>,
    pub station: Station,
    pub point: AccessPoint<Random>,
    pub guest: Option<Guest<Random>>,
    pub events: Vec<Event>,
    pub arrived: Vec<Vec<u8>>,
    /// The chip is told that it is in after what comes first.
    pub is_late: bool,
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
        }
    }

    /// What the network sends goes through the chip, which decrypts what it has the key of.
    pub fn hear(&mut self, (frame, is_protected): Sent) {
        let mut fake = self.fake.borrow_mut();
        if frame[0] == 0xC0 {
            let reason = u32::from(frame[24]);
            fake.program().say(6, 0, reason, 0, NETWORK, &[]);
            fake.flush();
            return;
        }
        assert_eq!(frame[0], 8);
        if is_protected {
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            let own = if is_for_all {
                fake.program().keys.get(&keys.group.number)
            } else {
                fake.program().pairwise.as_ref()
            };
            let own = own.expect("it does not have that key").clone();
            let key = match is_for_all {
                true => keys.group.key,
                false => keys.keys.as_ref().unwrap().data,
            };
            assert_eq!(own.data[..16], key);
            let is_old = is_for_all && self.point.has_old_group;
            assert_eq!(own.cipher, if is_old { 2 } else { 4 });
            if is_old {
                let (sent, received) = OLD_SIGNING.split_at(8);
                assert_eq!(own.data[16..], [received, sent].concat());
            }
            // It has to be allowed what it is going to use.
            assert_ne!(fake.program().variables["wsec"][0] & own.cipher as u8, 0);
        }
        assert_eq!(frame[24..30], [0xAA, 0xAA, 3, 0, 0, 0]);
        let ethernet = [&frame[4..10], &frame[16..22], &frame[30..]].concat();
        fake.program().hear(&ethernet);
        fake.flush();
    }

    /// What the chip says to the network, and what the network answers.
    pub fn carry(&mut self) {
        let is_entering = self.fake.borrow_mut().program().entering.is_some();
        if is_entering {
            let [prove, ask] = self.fake.borrow_mut().program().ask_in();
            let proved = self.point.receive(&prove);
            assert_eq!(proved[0].0[24..30], [0, 0, 2, 0, 0, 0]);
            let mut answers = self.point.receive(&ask).into_iter();
            let (answer, _) = answers.next().unwrap();
            let is_in = answer[26..28] == [0, 0];
            let elements = is_in.then_some(&answer[30..]);
            if self.is_late {
                for one in answers.by_ref() {
                    self.hear(one);
                }
            }
            self.fake.borrow_mut().program().answered(elements);
            self.fake.borrow_mut().flush();
            for one in answers {
                self.hear(one);
            }
        }
        let sent = std::mem::take(&mut self.fake.borrow_mut().program().sent);
        for (one, is_protected) in sent {
            let is_of_keys = one[12..14] == [0x88, 0x8E];
            assert!(is_of_keys || is_protected == self.point.method.is_some());
            // The answers with which the keys are agreed on, with nothing: the other one has none yet.
            let is_done = self.point.keys.as_ref().is_some_and(|keys| keys.is_done);
            assert!(!is_of_keys || is_protected == is_done);
            let mut frame = vec![8, 1, 0, 0];
            frame.extend(NETWORK);
            frame.extend(&one[6..12]);
            frame.extend(&one[..6]);
            frame.extend([0, 0, 0xAA, 0xAA, 3, 0, 0, 0]);
            frame.extend(&one[12..]);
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

    pub fn settle(&mut self) {
        loop {
            let now = self.fake.borrow().now();
            let mut is_quiet = true;
            for report in self.chip.hear() {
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
            // Some of it was waiting for the chip to be ready.
            is_quiet &= self.fake.borrow_mut().program().sent.is_empty();
            self.carry();
            self.station.tick(now);
            while let Some(action) = self.station.next_action() {
                is_quiet = false;
                self.chip.obey(&action);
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

    /// The search is over when all its parts are.
    pub fn finish_search(&mut self) {
        for _ in 0..3 {
            self.fake.borrow_mut().program().finish_search();
            self.fake.borrow_mut().flush();
            self.settle();
        }
        assert!(self.fake.borrow_mut().program().search.is_none());
    }

    pub fn find(&mut self) {
        let near = Near {
            beacon: self.point.beacon(),
            channel: HOME,
            signal: -35,
            hidden: None,
        };
        self.fake.borrow_mut().program().near = vec![near];
        self.station.scan(b"");
        self.settle();
        self.finish_search();
        assert_eq!(self.events, [Event::Scanned]);
        let found = &self.station.networks()[0];
        assert_eq!((found.channel, found.signal), (HOME, -35));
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
            let back = [&to[..], &OTHER, &[8, 0], b"adios"].concat();
            let sent = self.point.send(&back);
            self.hear(sent);
            self.settle();
            assert_eq!(std::mem::take(&mut self.arrived), [back]);
        }
    }
}

/// Comes in, says something, changes the key of everyone, and leaves.
pub fn whole_connection<D: Device, S: Side>(world: &mut World<D, S>) {
    world.find();
    world.join();
    world.check_data();
    let is_private = world.point.method.is_some();
    if is_private {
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
        assert_eq!(
            world.fake.borrow_mut().program().keys[&2].data[..16],
            [0x22; 16]
        );
    }
    world.station.leave();
    world.settle();
    let mut fake = world.fake.borrow_mut();
    let program = fake.program();
    assert!(program.network.is_none() && program.keys.is_empty());
    // With the reason that was said to the network.
    assert_eq!(program.left.last(), Some(&3));
}
