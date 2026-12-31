//! The cards from before the AX200, of each of the families: how they start, how they are in a network,
//! and what the computer does for them.

#[path = "fake/old.rs"]
mod fake;
#[path = "../../card/tests/in_the_air/mod.rs"]
mod in_the_air;

use fake::{
    Board, DECRYPTED, FAMILIES, Fake, Heard, OWN, WHOLE, file_of, file_with, half, off, speed,
    started, word,
};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::{Kind, Method};
use wifi::station::{self, Action, Event, Key, KeyKind, Network, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_intel::{Chip, Failure, Gone, Step};
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];
const LAST: u16 = FAMILIES[3];

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

fn is_early(product: u16) -> bool {
    [FAMILIES[0], FAMILIES[1]].contains(&product)
}

fn header(frame: &[u8]) -> usize {
    if frame[0] == 0x88 { 26 } else { 24 }
}

fn start_of(number: u64, key: u8) -> [u8; 8] {
    let [a, b, c, d, e, f, ..] = number.to_le_bytes();
    [a, b, 0, 1 << 5 | key << 6, c, d, e, f]
}

struct World {
    chip: Chip<Board>,
    fake: Rc<RefCell<Fake>>,
    station: Station,
    point: AccessPoint<Random>,
    guest: Option<Guest<Random>>,
    events: Vec<Event>,
    arrived: Vec<Vec<u8>>,
    number: u64,
    order: u16,
}

impl World {
    fn new(product: u16, method: Option<Method>) -> Self {
        let (chip, fake) = started(product);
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

    /// Which key it has that is that one, for everyone or not.
    fn has_key(&self, is_for_all: bool, key: &[u8; 16]) -> Option<u8> {
        let fake = self.fake.borrow();
        let own = fake.keys.get(&is_for_all.into())?;
        (own[4..20] == key[..]).then_some(own[3] & 3)
    }

    fn hear(&mut self, (mut frame, is_protected): Sent) {
        self.order += 1;
        frame[22..24].copy_from_slice(&(self.order << 4).to_le_bytes());
        let mut heard = Heard {
            signal: [90, 35],
            channel: self.point.number,
            ..Heard::default()
        };
        if is_protected {
            self.number += 1;
            frame[1] |= 0x40;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            // That of everyone had already been used when this computer came in.
            let number = self.number + if is_for_all { 1000 } else { 0 };
            let at = header(&frame);
            if is_for_all && self.point.has_old_group {
                // The card leaves it as it was in the air.
                let signing = OLD_SIGNING.first_chunk().unwrap();
                let which = keys.group.number;
                let key = &keys.group.key;
                frame = in_the_air::encrypted(key, signing, &frame, at, number, which);
            } else {
                let key = match is_for_all {
                    true => keys.group.key,
                    false => keys.keys.as_ref().unwrap().data,
                };
                let found = self.has_key(is_for_all, &key);
                heard.state |= found.map_or(2 << 8, |_| DECRYPTED);
                frame.splice(at..at, start_of(number, found.unwrap_or(0)));
                frame.extend([0xEE; 8]);
            }
        }
        self.fake.borrow_mut().hear(&heard, &frame);
    }

    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().sent);
        for out in sent {
            if out.number.is_some() {
                let keys = self.point.keys.as_ref().unwrap();
                let own = keys.keys.as_ref().unwrap().data;
                assert_eq!(self.has_key(false, &own), Some(0));
            }
            for answer in self.point.receive(&out.frame) {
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
        for to in [OWN, wifi::EVERYONE, OWN, wifi::EVERYONE] {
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
    let ways = [all[0], all[1], all[2], (Some(Method::Password), true)];
    let every = FAMILIES.map(|product| ways.map(|way| (product, way)));
    for (product, (method, has_old_group)) in every.concat() {
        let mut world = World::new(product, method);
        world.point.has_old_group = has_old_group;
        world.find();
        world.join();
        world.check_data();
        if method.is_some() {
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
            // The card is not told that of TKIP.
            assert_eq!(fake.keys.contains_key(&1), !has_old_group);
            let protects = method == Some(Method::Sae);
            assert_eq!(fake.management.is_some(), protects);
            for key in fake.keys.values() {
                assert_eq!(half(key, 2) >> 15 != 0, protects);
            }
        }
        assert!(world.fake.borrow().is_staying);
        assert_eq!(world.fake.borrow().has_turns, product != LAST);

        world.station.leave();
        world.settle();
        let fake = world.fake.borrow();
        assert!(fake.peer.is_none() && !fake.is_staying && !fake.has_turns);
        assert!(fake.network.is_none() && !fake.is_together);
        // Its places are kept.
        assert_eq!(fake.places.len(), 3);
        let all = fake.orders.iter().filter(|one| one.0 == (1, 0x28));
        let all: Vec<_> = all.map(|one| (one.1[4], one.1[100])).collect();
        assert_eq!(all, [(1, 0), (2, 1), (2, 0), (3, 0)]);
    }
}

#[test]
fn another_time() {
    for product in FAMILIES {
        let mut world = World::new(product, None);
        world.find();
        for _ in 0..3 {
            world.join();
            world.check_data();
            world.fake.borrow_mut().stop_staying();
            world.settle();
            world.station.leave();
            world.settle();
        }
        world.join();
        world.station.scan(b"");
        world.settle();
        let network = world.station.networks()[0].clone();
        world.chip.perform(&Action::Join(network)).unwrap();
        assert!(world.fake.borrow().search.is_none());
        let all = world.chip.receive().unwrap();
        assert!(all.iter().any(|one| matches!(one, Report::Scanned)));
    }
}

#[test]
fn a_program_that_fails() {
    for product in FAMILIES {
        let mut world = World::new(product, Some(Method::Password));
        world.find();
        world.join();
        world.station.scan(b"");
        world.settle();
        world.fake.borrow_mut().fall();
        assert_eq!(world.chip.receive().err(), Some(Failure::Fallen));
        let second = if is_early(product) { 0 } else { 0x2010_1234 };
        assert_eq!(world.chip.faults(), Some([0x34, second]));
        world.fake.borrow_mut().fails_to_start = 3;
        let file = file_of(product);
        assert_eq!(world.chip.start(&file, None), Err(Failure::Silent));
        world.chip.start(&file, None).unwrap();
        let reports = world.chip.receive().unwrap();
        assert!(matches!(reports[..], [Report::Scanned, Report::Lost]));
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

#[test]
fn starting() {
    for product in FAMILIES {
        let (chip, fake) = started(product);
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        let fake = fake.borrow();
        // One time for each program, and another one between both.
        assert_eq!(fake.resets, 3);
        let step = if is_early(product) {
            fake.registers[&0x028] & 0xF
        } else {
            // It says somewhere else that it is of the third one.
            2 << 2
        };
        // Its radio is the third one, with its own step and its own batch.
        // It was left ready to be woken up when it was switched off between both.
        let early = u32::from(is_early(product)) << 9;
        let how = early | 0b11 << 27 | 0x0010_0000 | 1 << 19 | step | 2 << 14 | 1 << 12;
        assert_eq!(fake.registers[&0x000], how);
        let registers = [
            (0x00C, 0),
            (0x03C, 2),
            (0x0A8, 0x800F_FFFF),
            (0x240, 0xFFFF_0000),
            (0x1D00, 1 << 31 | 1 << 3),
        ];
        for (register, value) in registers {
            assert_eq!(fake.registers[&register], value, "{register:#x}");
        }
        let calls = if product == FAMILIES[0] { 1 << 31 } else { 0 };
        assert_eq!(fake.registers[&0x004], calls | 0x1234_5640);
        assert_eq!(fake.registers[&0x100] >> 29 & 1 != 0, is_early(product));
        if is_early(product) {
            // The link can sleep again.
            assert_eq!(fake.inside[&0x0300_3010] & 1 << 11, 0);
            assert_eq!(fake.inside[&0x0300_300C] & 0b11 << 24, 0);
            assert_ne!(fake.inside[&0x0300_300C] & 1 << 22, 0);
        }
        let forced = fake.inside[&0x0300_4068];
        assert_eq!(forced & 1 << 3 != 0, product == FAMILIES[0]);
        // The queue of the orders, that goes on without anyone having to say so.
        assert_eq!(fake.inside[&0x0300_2D0C], 7 | 1 << 3 | 1 << 4 | 0x017F_0000);

        let all: Vec<_> = fake.orders.iter().map(|one| one.0).collect();
        let is_there = |one| all.contains(&one);
        assert_eq!(is_there((1, 0x7E)), is_early(product));
        assert_eq!(is_there((1, 0x4F)), !is_early(product));
        assert_eq!(is_there((1, 0x0C)), !is_early(product));
        assert_eq!(is_there((1, 0xC8)), product != FAMILIES[0]);
        assert_eq!(is_there((4, 0x04)), product != FAMILIES[0]);
        assert_eq!(is_there((2, 0x01)), product == LAST);
        let place = fake.places[&0].clone();
        let how = &place[place.len() - 16..];
        assert_eq!(
            [word(how, 0), word(how, 4)],
            [3, 3 << 1 | 1 << 10 | 1 << 12]
        );
        let channel: &[u8] = match product {
            LAST => &[1, 0, 0, 0, 1, 0, 0, 0],
            _ => &[1, 1, 0, 0],
        };
        assert_eq!(place[16..16 + channel.len()], *channel);

        let all = chip.abilities();
        assert_eq!([all[0].0, all[1].0], [Band::Two, Band::Five]);
        assert_eq!(all[0].1[5..8], [0xFF, 0xFF, 0]);
        // The 7260 does not have the good correction.
        assert_eq!(all[0].1[2] & 1 != 0, product != FAMILIES[0]);
    }
}

#[test]
fn models() {
    let file = |product, revision, radio: u32| {
        let (mut chip, fake) = off(product);
        let registers = [(0x028, revision), (0x09C, radio << 12)];
        fake.borrow_mut().registers.extend(registers);
        let model = chip.identify().unwrap();
        assert_eq!(model.more, None);
        (model.name, model.file)
    };
    let all = [
        (0x08B2, 0x144, "Intel 7260", "7260-17"),
        (0x08B3, 0x164, "Intel 3160", "3160-17"),
        (0x095A, 0x184, "Intel 7265", "7265-17"),
        (0x095B, 0x210, "Intel 7265", "7265D-29"),
        (0x3165, 0x210, "Intel 3165", "7265D-29"),
        (0x24FB, 0x220, "Intel 3168", "3168-29"),
        (0x24F3, 0x201, "Intel 8260", "8000C-36"),
        (0x24FD, 0x230, "Intel 8265", "8265-36"),
        (0x2526, 0x321, "Intel 9260", "9260-th-b0-jf-b0-46"),
        (0x9DF0, 0x312, "Intel 9560", "9000-pu-b0-jf-b0-46"),
    ];
    for (product, revision, name, own) in all {
        let expected = format!("iwlwifi-{own}.ucode");
        assert_eq!(file(product, revision, 0x105), (name, &expected[..]));
    }
    let (name, _) = file(0x31DC, 0x312, 0x108);
    assert_eq!(name, "Intel 9461");
}

/// The 3168 has its channels in a place of its own.
fn channels_apart(fake: &RefCell<Fake>) {
    let mut fake = fake.borrow_mut();
    let channels = fake.parts[&1][0x40..].to_vec();
    fake.parts.insert(8, channels);
    fake.parts.get_mut(&1).unwrap()[0x40..].fill(0);
}

/// The half that is in the processor, and those that are something else inside.
#[test]
fn others_of_the_same() {
    for product in [0x08B3, 0x3165, 0x24FB, 0x24F3, 0x30DC, 0x31DC, 0x9DF0] {
        let (mut chip, fake) = off(product);
        if product == 0x24FB {
            channels_apart(&fake);
        }
        chip.start(&file_of(product), None).unwrap();
        let fake = fake.borrow();
        let clock = match product {
            0x30DC => 2820,
            0x31DC => 670,
            0x9DF0 => 650,
            _ => continue,
        };
        let told = fake.has(2, 0x01).unwrap();
        assert_eq!([word(told, 0), word(told, 4)], [0, clock]);
    }
}

#[test]
fn what_it_has_written_inside() {
    for product in FAMILIES {
        let try_with = |change: &dyn Fn(&mut Fake)| {
            let (mut chip, fake) = off(product);
            change(&mut fake.borrow_mut());
            let result = chip.start(&file_of(product), None);
            result.map(|()| (chip.mac(), chip.abilities()))
        };
        // One antenna, only one band and without 802.11n.
        let about = if is_early(product) { 1 } else { 12 };
        let poor = try_with(&|fake| fake.parts.get_mut(&about).unwrap()[4] = 0b10_0001).unwrap();
        assert_eq!(poor.1, [(Band::Two, Vec::new())]);
        let one = try_with(&|fake| fake.parts.get_mut(&about).unwrap()[4] = 0b10_0111).unwrap();
        assert_eq!(one.1[0].1[5..7], [0xFF, 0]);
        // Without channels it is worth nothing. The others are told them by the laws.
        if product == FAMILIES[0] {
            let none = try_with(&|fake| fake.parts.get_mut(&1).unwrap()[0x40..].fill(0));
            assert_eq!(none, Err(Failure::Nonsense));
        }
        // It does not say its address, or it is not one.
        if is_early(product) {
            for part in [vec![0; 3000], vec![0xFF; 3000], Vec::new()] {
                let none = try_with(&|fake| {
                    fake.parts.insert(0, part.clone());
                });
                assert_eq!(none, Err(Failure::Nonsense));
            }
        } else {
            // The maker of the computer has given it another one.
            let given = [2, 1, 2, 3, 4, 5];
            let own = try_with(&|fake| {
                fake.parts.insert(11, [&[0, 0][..], &given].concat());
            });
            assert_eq!(own.unwrap().0, given);
            let own = try_with(&|fake| {
                fake.parts.remove(&11);
            });
            assert_eq!(own.unwrap().0, OWN);
        }
    }
    // The last ones may say that they do not want to be told the laws, or that they have one antenna.
    for product in [FAMILIES[2], LAST] {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().parts.get_mut(&3).unwrap()[0x507 * 2] = 0;
        chip.start(&file_of(product), None).unwrap();
        assert!(fake.borrow().has(1, 0xC8).is_none());

        let (mut chip, fake) = off(product);
        let radio = 0x1100_0000_u32.to_le_bytes();
        fake.borrow_mut().parts.get_mut(&12).unwrap()[..4].copy_from_slice(&radio);
        fake.borrow_mut().antennas = Some(0x11);
        chip.start(&file_of(product), None).unwrap();
        let fake = fake.borrow();
        let told = fake.orders.iter().filter(|one| one.0 == (1, 0x98));
        assert!(told.map(|one| word(&one.1, 0)).eq([1, 1]));
    }
}

#[test]
fn it_insists() {
    for product in FAMILIES {
        let fails = |change: &dyn Fn(&mut Fake)| {
            let (mut chip, fake) = off(product);
            change(&mut fake.borrow_mut());
            (chip.start(&file_of(product), None), chip.step())
        };
        assert_eq!(
            fails(&|fake| fake.fails_to_start = 2),
            (Ok(()), Step::Ready)
        );
        let silent = |step| (Err(Failure::Silent), step);
        assert_eq!(fails(&|fake| fake.fails_to_start = 3), silent(Step::Boot));
        let mute = |order| fails(&|fake: &mut Fake| fake.mute = Some(order));
        assert_eq!(mute((1, 0x88)), silent(Step::FindOut));
        assert_eq!(mute((1, 0xD2)), silent(Step::Prepare));
        let refused = fails(&|fake| fake.refuses = Some((1, 0x98)));
        assert_eq!(refused, (Err(Failure::Nonsense), Step::FindOut));
        // Without this one it can go on.
        assert_eq!(fails(&|fake| fake.refuses = Some((1, 0xEE))).0, Ok(()));
        let off = fails(&|fake| fake.is_switched_off = true);
        assert_eq!(off.0, Err(Failure::SwitchedOff));
        assert_eq!(
            fails(&|fake| fake.is_gone = true).0,
            Err(Failure::Bus(Gone))
        );
    }
}

#[test]
fn files() {
    for product in FAMILIES {
        let try_with = |file: &[u8]| off(product).0.start(file, None);
        let whole = file_of(product);
        for size in (0..whole.len()).step_by(4999).chain([4, 8, 88, 92, 96]) {
            assert_eq!(try_with(&whole[..size]), Err(Failure::File), "{size}");
        }
        let other = file_with(product, |all| {
            all.iter_mut().find(|one| one[0] == 0x18).unwrap()[2] = 12;
        });
        assert_eq!(try_with(&other), Err(Failure::File));
        // That of another family.
        for other in FAMILIES {
            let is_early = is_early(product) && is_early(other);
            if other != product && !is_early {
                assert_eq!(try_with(&file_of(other)), Err(Failure::File));
            }
        }
    }
}

#[test]
fn searches() {
    for product in FAMILIES {
        let (mut chip, fake) = started(product);
        let mut search = |name: &[u8]| {
            chip.perform(&Action::Scan(name.into())).unwrap();
            let asked = fake.borrow().search.clone().unwrap();
            fake.borrow_mut().finish_search();
            assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
            asked
        };
        let (named, any) = (search(b"Secreta"), search(b""));
        // Where the names, the channels and the question are, and how long each channel is.
        let (names, channels, each, question) = match product {
            _ if is_early(product) => (56, 764, 12, 1244),
            _ if product != LAST => (1004, 48, 8, 476),
            _ => (1008, 52, 8, 480),
        };
        assert_eq!(
            named[names..names + 10],
            [&[0, 7], &b"Secreta"[..], &[0]].concat()
        );
        assert!(named[names + 10..names + 680].iter().all(|&one| one == 0));
        assert!(any[names..names + 680].iter().all(|&one| one == 0));

        let count = if is_early(product) {
            named[4]
        } else {
            named[channels - 3]
        };
        let number = |at: usize| named[channels + at * each + 4];
        let found: Vec<_> = (0..usize::from(count)).map(number).collect();
        // The laws do not allow number 7, and the first one does not know them.
        let expected = (1..=13).filter(|&one| one != 7 || product == FAMILIES[0]);
        let expected = expected.chain((36..=64).step_by(4));
        assert_eq!(
            found,
            expected.chain((100..=140).step_by(4)).collect::<Vec<_>>()
        );
        let how = |asked: &[u8]| match is_early(product) {
            true => word(asked, 12),
            false => half(asked, 12).into(),
        };
        let first = |asked: &[u8]| word(asked, channels);
        if is_early(product) {
            assert_eq!([how(&named), how(&any)], [0b1000_1101, 0b1000_1011]);
            assert_eq!([first(&named), first(&any)], [1 << 28 | 1 << 1, 1 << 28]);
            assert_eq!(half(&named, 10), 1 | 3 << 1 | 3 << 4 | 3 << 7);
            assert_eq!(word(&named, 32), 1 << 13 | 1 << 12);
            assert_eq!((word(&named, 36), named[40]), (1 << 14 | 13, 1));
        } else {
            let usual = 1 << 2 | 1 << 5 | 1 << 13;
            assert_eq!([how(&named), how(&any)], [usual | 1 << 4, usual | 1 << 3]);
            assert_eq!([first(&named), first(&any)], [1, 0]);
            assert_eq!([half(&named, 22), half(&any, 22)], [100, 300]);
        }
        // The question, and where each part of it is.
        let says_channel = if is_early(product) { 0 } else { 3 };
        let at = |at: usize| {
            (
                half(&named, question + at * 4),
                half(&named, question + 2 + at * 4),
            )
        };
        let two = 16 + says_channel;
        let expected = [(0, 26), (26, two), (26 + two, 10), (36 + two, 28)];
        assert_eq!([0, 1, 2, 3].map(at), expected);
        let start = [&[0x40, 0, 0, 0][..], &[0xFF; 6], &OWN, &[0xFF; 6]].concat();
        assert_eq!(named[question + 16..][..22], start);
    }
}

fn fast(band: Band, number: u8) -> Network {
    let mut elements = vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36];
    if band != Band::Two {
        elements = vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108];
    }
    elements.extend([5, 4, 0, 3, 0, 0]);
    elements.extend([42, 1, 0b10]);
    elements.extend([
        45, 26, 0xEF, 0x01, 0x17, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0,
    ]);
    elements.extend([0; 13]);
    elements.extend([61, 22, number, 5, 3]);
    elements.extend([0; 19]);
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

fn enter(product: u16, network: &Network) -> (Chip<Board>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = started(product);
    fake.borrow_mut().orders.clear();
    chip.perform(&Action::Join(network.clone())).unwrap();
    let start = [
        &[0x80, 0, 0, 0][..],
        &[0xFF; 6],
        &NETWORK,
        &NETWORK,
        &[0; 2],
    ];
    let mut beacon = start.concat();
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

#[test]
fn what_it_is_told_of_a_network() {
    for product in FAMILIES {
        let (_, fake) = enter(product, &fast(Band::Five, 100));
        let fake = fake.borrow();
        let asked: Vec<_> = fake.orders.iter().map(|one| one.0.1).collect();
        let turns: &[u8] = if product == LAST { &[] } else { &[0x2C] };
        let meets = [0x08, 0x28, 0x2B, 0x18, 0x4E, 0x29];
        let enters = [0x08, 0x18, 0x28, 0xD1, 0xD0, 0xA9];
        assert_eq!(asked, [&meets[..], &enters, turns, &[0x4E]].concat());

        let place = &fake.places[&0];
        let how = &place[place.len() - 16..];
        assert_eq!(
            [word(how, 0), word(how, 4)],
            [3, 3 << 1 | 2 << 10 | 2 << 12]
        );
        let channel: &[u8] = match product {
            LAST => &[100, 0, 0, 0, 0, 0, 0, 0],
            _ => &[0, 100, 0, 0],
        };
        assert_eq!(place[16..16 + channel.len()], *channel);
        let peer = &fake.peer.as_ref().unwrap().1;
        assert_eq!(word(peer, 20), 1 << 28 | 3 << 19 | 5 << 23);

        let own = fake.network.as_ref().unwrap();
        // The queues: that of the background, the usual one, that of video and that of voice.
        let queues = [0, 1, 2, 3, 4].map(|at| own[60 + at * 8 + 5]);
        assert_eq!(queues, [1 << 0, 1 << 1, 1 << 2, 1 << 3, 0]);
        let rest: Vec<_> = (25..37).map(|at| word(own, at * 4)).collect();
        let next = 2 * 100 * 1024;
        let between = [100, !0 / 100, 300, !0 / 300];
        let expected = [&[1, 1000 + next, next, 1], &between[..], &[10, 5, 1000, 0]];
        assert_eq!(rest, expected.concat());

        // It begins with the slowest one.
        let speeds = fake.speeds.as_ref().unwrap();
        assert_eq!(speeds[4..8], [1, 0, if product == LAST { 2 } else { 1 }, 3]);
        let antenna = if product == LAST { 2 } else { 1 } << 14;
        let table: Vec<_> = (0..16).map(|at| word(speeds, 20 + at * 4)).collect();
        assert_eq!(table[..2], [1 << 8 | antenna; 2]);
        assert_eq!(table[2..], [13 | antenna; 14]);
    }
}

/// Anyone can say whatever they want in a beacon.
#[test]
fn a_beacon_with_the_largest_numbers() {
    for product in FAMILIES {
        let mut network = fast(Band::Five, 36);
        network.interval = u16::MAX;
        let (mut chip, fake) = started(product);
        chip.perform(&Action::Join(network)).unwrap();
        let start = [
            &[0x80, 0, 0, 0][..],
            &[0xFF; 6],
            &NETWORK,
            &NETWORK,
            &[0; 2],
        ];
        let mut beacon = start.concat();
        beacon.extend([0xFF; 12]);
        beacon.extend([5, 4, 255, 255, 0, 0]);
        fake.borrow_mut().hear(&Heard::default(), &beacon);
        let enter = Action::Enter {
            number: 0xC005,
            elements: Vec::new(),
            has_priorities: true,
        };
        chip.perform(&enter).unwrap();
        assert!(fake.borrow().is_together);
    }
}

fn data(size: usize, order: u16) -> Vec<u8> {
    let mut frame = [&[8, 1, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
    frame[4..16].copy_from_slice(&[NETWORK, OWN].concat());
    frame.extend((order << 4).to_le_bytes());
    frame.extend((0..size).map(|at| (at as u16 ^ order) as u8));
    frame
}

fn send(chip: &mut Chip<Board>, frame: Vec<u8>, is_protected: bool) -> Result<(), Failure<Gone>> {
    chip.perform(&Action::Send {
        frame,
        is_protected,
    })
}

fn install(chip: &mut Chip<Board>, kind: KeyKind, number: u8, signing: Option<[u8; 16]>) {
    let key = Key {
        kind,
        number,
        key: [number + 1; 16],
        signing,
        sequence: [5, 1, 0, 0, 0, 0],
    };
    chip.perform(&Action::Install(key)).unwrap();
}

#[test]
fn what_goes_out() {
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Two, 1));
        let start = |kind: u8| [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat();
        let with_priority = [&start(0x88)[..], &[0, 0], b"it says this"].concat();
        // Without a key, nothing that needs it goes out.
        send(&mut chip, with_priority.clone(), true).unwrap();
        assert!(fake.borrow().sent.is_empty());

        install(&mut chip, KeyKind::Pairwise, 0, None);
        for (order, is_protected) in [(0_u16, true), (1, false), (2, true)] {
            send(&mut chip, with_priority.clone(), is_protected).unwrap();
            let out = fake.borrow_mut().sent.pop().unwrap();
            // The computer numbers them.
            assert_eq!(out.frame[22..24], (order << 4).to_le_bytes());
            assert_eq!(out.frame[24..], with_priority[24..]);
            assert_eq!(out.number.is_some(), is_protected);
            let flags = 1 << 0 | 1 << 3 | 1 << 4 | 1 << 12 | 1 << 20;
            assert_eq!(word(&out.about, 4), flags);
            assert_eq!(out.about[49..54], [3, 15, 0, 0, 0]);
        }
        // Those that are not data go at the slowest speed, and the card numbers them.
        let antenna = if product == LAST { 2 } else { 1 } << 14;
        let farewell = [&start(0xC0)[..], &[3, 0]].concat();
        send(&mut chip, farewell.clone(), false).unwrap();
        let out = fake.borrow_mut().sent.pop().unwrap();
        assert_eq!(out.frame, farewell);
        assert_eq!(word(&out.about, 4), 1 << 3 | 1 << 12 | 1 << 13);
        assert_eq!(word(&out.about, 12), 1 << 9 | 10 | antenna);
        assert_eq!(out.about[49..54], [3, 3, 8, 2, 0]);
        // One that is longer than any is not sent.
        send(&mut chip, data(3000, 1), false).unwrap();
        assert!(fake.borrow().sent.is_empty());
    }
}

/// It goes as fast as the air lets it, and not more.
#[test]
fn speeds() {
    let slow: fn(u32) -> (bool, u8) = |one| match speed(one) {
        0..=390 => (true, 0),
        391..=585 => (true, 2),
        _ => (true, 5),
    };
    let nothing: fn(u32) -> (bool, u8) = |_| (false, 15);
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Five, 36));
        let run = |chip: &mut Chip<Board>, air, count: u16| {
            fake.borrow_mut().air = air;
            let mut used = Vec::new();
            for order in 0..count {
                used.push(speed(word(fake.borrow().speeds.as_ref().unwrap(), 20)));
                send(chip, data(100, order), false).unwrap();
                chip.receive().unwrap();
            }
            used
        };
        let used = run(&mut chip, None, 200);
        assert_eq!((used[0], used[199]), (65, 1444), "{used:?}");
        let used = run(&mut chip, Some(slow), 1000);
        let settled = &used[500..];
        let is_right = |one: &&u32| **one == 390;
        assert!(settled.iter().filter(is_right).count() > 450, "{used:?}");
        // But it tries now and then, in case it is better.
        assert!(settled.iter().any(|&one| one > 390));
        let used = run(&mut chip, Some(nothing), 100);
        assert_eq!(used[99], 65);
        let used = run(&mut chip, None, 2000);
        assert_eq!(used[1999], 1444);
    }
    // With 802.11b and g, in order.
    let mut network = fast(Band::Two, 6);
    network.elements.truncate(10);
    let (mut chip, fake) = enter(FAMILIES[1], &network);
    let mut used = Vec::new();
    for order in 0..200 {
        let own = speed(word(fake.borrow().speeds.as_ref().unwrap(), 20));
        if used.last() != Some(&own) {
            used.push(own);
        }
        send(&mut chip, data(100, order), false).unwrap();
        chip.receive().unwrap();
    }
    assert_eq!(used, [10, 20, 55, 60, 90, 110, 120, 180]);
}

fn frames(chip: &mut Chip<Board>) -> Vec<(Vec<u8>, station::Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

#[test]
fn what_comes_in() {
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Five, 36));
        install(&mut chip, KeyKind::Group, 1, None);
        let frame = |order: u8, flags: u8, to: Mac| {
            let start = [&[0x08, flags, 0, 0][..], &to, &NETWORK, &OTHER].concat();
            [&start[..], &[order << 4, 0], b"what it says"].concat()
        };
        let hidden = |order: u8, number: u64, to: Mac| {
            let mut frame = frame(order, 0x42, to);
            frame.splice(24..24, start_of(number, 1));
            frame.extend([0xEE; 8]);
            frame
        };
        let hear = |heard: Heard, frame: &[u8]| fake.borrow_mut().hear(&heard, frame);
        let decrypted = Heard {
            state: WHOLE | DECRYPTED,
            channel: 157,
            signal: [0, 60],
            ..Heard::default()
        };
        let all = wifi::EVERYONE;
        hear(decrypted, &hidden(1, 262, all));
        let (arrived, heard) = frames(&mut chip).pop().unwrap();
        assert_eq!(arrived, frame(1, 0x42, all));
        assert_eq!((heard.channel.number, heard.signal), (157, -60));
        assert!(heard.was_protected);
        // It had already been used up to number 261.
        hear(decrypted, &hidden(2, 261, all));
        assert!(frames(&mut chip).is_empty());

        // What is broken, or has not been decrypted, does not arrive.
        let bad = [
            DECRYPTED | 0b01,
            DECRYPTED | 0b10,
            WHOLE,
            WHOLE | 2 << 8,
            WHOLE | DECRYPTED & !(1 << 6),
            WHOLE | DECRYPTED & !(1 << 11),
        ];
        for state in bad {
            hear(Heard { state, ..decrypted }, &hidden(3, 300, all));
            assert!(frames(&mut chip).is_empty(), "{state:x}");
        }
    }
    // The last one takes apart those that come together, and leaves an address the other way round.
    let (mut chip, fake) = enter(LAST, &fast(Band::Five, 36));
    let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER, &[16, 0, 0, 0]].concat();
    let whole = [&start[..], b"hola"].concat();
    let heard = Heard {
        is_one_of_several: true,
        ..Heard::default()
    };
    fake.borrow_mut().hear(&heard, &whole);
    assert_eq!(frames(&mut chip)[0].0, whole);
}

/// The computer takes away TKIP, only from what goes to everyone and is well signed.
#[test]
fn an_old_key_for_everyone() {
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Five, 36));
        install(&mut chip, KeyKind::Group, 1, Some(OLD_SIGNING));
        assert!(!fake.borrow().keys.contains_key(&1));
        let mut arrives = |number: u64, to: Mac, which: u8, is_right: bool| {
            let start = [&[8, 0x42, 0, 0][..], &to, &NETWORK, &OTHER, &[0, 0]].concat();
            let frame = [&start[..], b"hola"].concat();
            let signing = OLD_SIGNING.first_chunk().unwrap();
            let mut hidden = in_the_air::encrypted(&[2; 16], signing, &frame, 24, number, which);
            if !is_right {
                hidden[34] ^= 1;
            }
            fake.borrow_mut().hear(&Heard::default(), &hidden);
            let arrived = frames(&mut chip);
            assert!(arrived.iter().all(|one| one.0 == frame));
            arrived.len()
        };
        let all = wifi::EVERYONE;
        assert_eq!(arrives(261, all, 1, true), 0);
        assert_eq!(arrives(262, all, 1, true), 1);
        assert_eq!(arrives(262, all, 1, true), 0);
        assert_eq!(arrives(263, OWN, 1, true), 0);
        assert_eq!(arrives(264, all, 2, true), 0);
        assert_eq!(arrives(265, all, 1, false), 0);
        assert_eq!(arrives(0x1_0000, all, 1, true), 1);
    }
}

#[test]
fn garbage() {
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Five, 36));
        install(&mut chip, KeyKind::Group, 1, Some(OLD_SIGNING));
        for state in [WHOLE, WHOLE | DECRYPTED] {
            for size in 0..60 {
                for byte in [0x88, 0x80, 0xC8, 0xFF] {
                    let heard = Heard {
                        state,
                        ..Heard::default()
                    };
                    fake.borrow_mut().hear(&heard, &vec![byte; size]);
                }
            }
            for _ in 0..3 {
                chip.receive().unwrap();
            }
        }
        let news = [
            (0, 0xC0),
            (0, 0xC1),
            (0, 0x1C),
            (0, 0x6B),
            (0, 0x6D),
            (1, 0x0F),
            (0, 0x02),
            (9, 9),
        ];
        for (group, code) in news {
            for size in 0..90 {
                fake.borrow_mut().say(group, code, &vec![0xFF; size]);
            }
        }
        for _ in 0..4 {
            assert!(frames(&mut chip).is_empty());
        }
    }
}

#[test]
fn the_rings_go_around() {
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Five, 36));
        for order in 0..1200 {
            let own = data(1000, order);
            send(&mut chip, own.clone(), false).unwrap();
            assert!(fake.borrow_mut().sent.pop().unwrap().frame == own);
            let mut heard = own;
            heard[4..16].copy_from_slice(&[OWN, NETWORK].concat());
            heard[1] = 2;
            fake.borrow_mut().hear(&Heard::default(), &heard);
            assert!(frames(&mut chip)[0].0 == heard, "{order}");
        }
        for _ in 0..600 {
            chip.perform(&Action::Scan(Vec::new())).unwrap();
            fake.borrow_mut().finish_search();
            assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
        }
    }
}

#[test]
fn frames_that_are_not_finished() {
    for product in FAMILIES {
        let (mut chip, fake) = enter(product, &fast(Band::Five, 36));
        fake.borrow_mut().holds = true;
        for order in 0..230 {
            send(&mut chip, data(10, order), false).unwrap();
        }
        // There is no room for more.
        assert_eq!(fake.borrow().sent.len(), 224);
        fake.borrow_mut().let_go();
        for order in 0..100 {
            send(&mut chip, data(10, order), false).unwrap();
        }
        assert_eq!(fake.borrow().sent.len(), 324);
        // When it leaves, what was left is lost, and the next network can use the queue.
        chip.perform(&Action::Leave).unwrap();
        assert!(fake.borrow().peer.is_none());
        fake.borrow_mut().holds = false;
        chip.perform(&Action::Join(fast(Band::Five, 36))).unwrap();
        for order in 0..300 {
            send(&mut chip, data(10, order), false).unwrap();
        }
        assert_eq!(fake.borrow().sent.len(), 624);
    }
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    let cards = [
        (0x08B1, 0x144),
        (0x08B3, 0x164),
        (0x095A, 0x184),
        (0x095A, 0x210),
        (0x24FB, 0x220),
        (0x24F3, 0x201),
        (0x24FD, 0x230),
        (0x2526, 0x321),
        (0x9DF0, 0x312),
    ];
    for (product, revision) in cards {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, revision);
        fake.borrow_mut().is_real = true;
        if product == 0x24FB {
            channels_apart(&fake);
        }
        let model = chip.identify().unwrap();
        let file = std::fs::read(format!("{folder}/{}", model.file)).unwrap();
        let result = chip.start(&file, None);
        println!("{} {:x?}", model.file, fake.borrow().sections);
        assert_eq!(result, Ok(()), "{}", model.file);
    }
}
