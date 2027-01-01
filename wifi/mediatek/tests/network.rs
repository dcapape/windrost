//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;

use fake::board::Board;
use fake::{Asked, Fake, OWN, Reach, Wire, code, parts, patch, started, started_as, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::{Kind, Method};
use wifi::station::{Action, Event, Heard, Key, KeyKind, Network, State, Station};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Guest, Order};
use wifi_keys::handshake::Shared;
use wifi_mediatek::pci::Pci;
use wifi_mediatek::usb::Usb;
use wifi_mediatek::{Chip, Failure};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];

const GROUP_1: u32 = 1 << 11;
const GROUP_2: u32 = 1 << 12;
const GROUP_3: u32 = 1 << 13;
const GROUP_4: u32 = 1 << 14;
const GROUP_5: u32 = 1 << 15;
const CCMP: u32 = 4 << 16;
const TKIP: u32 = 2 << 16;
const TKIP_UNSIGNED: u32 = 3 << 16;
const NOT_DECRYPTED: u32 = 1 << 23;

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

/// The numbers of a frame, least significant byte first, in their group.
fn number(value: u64) -> Vec<u8> {
    let mut group = value.to_le_bytes().to_vec();
    group.resize(16, 0);
    group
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
}

impl<L: Reach> World<L> {
    fn of(model: u32, method: Option<Method>) -> Self {
        let (chip, fake) = started_as::<L>(model);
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
        let heard = [150_u8, 90, 0, 0, 0, 0, 0, 0];
        let (mut about, mut groups) = (GROUP_3, Vec::new());
        if is_protected {
            self.number += 1;
            frame[1] |= 0x40;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            let (whose, key) = match is_for_all {
                true => (19, keys.group.key),
                false => (1, keys.keys.as_ref().unwrap().data),
            };
            let fake = self.fake.borrow();
            let has_it = fake.keys.get(&whose);
            let is_old = is_for_all && self.point.has_old_group;
            let (kind, encryption) = if is_old { (4, TKIP) } else { (5, CCMP) };
            let has_it =
                has_it.and_then(|all| all.iter().find(|one| (one.0, one.2) == (kind, key)));
            assert_eq!(fake.signing, is_old.then_some(OLD_SIGNING).or(fake.signing));
            about |= encryption | GROUP_1;
            match has_it {
                Some(&(_, number, _)) => about |= u32::from(number) << 21,
                None => about |= NOT_DECRYPTED,
            }
            // That of everyone had already been used when this computer came in.
            groups = number(self.number + if is_for_all { 1000 } else { 0 });
        }
        // The signal goes in the second word of its group.
        groups.extend([0; 4]);
        groups.extend(&heard[..4]);
        let place = u32::from(self.point.number) << 8;
        self.fake
            .borrow_mut()
            .hear([0, about, 0, place, 0], &groups, &frame);
    }

    /// Gives the network what has gone out, if the chip was told to encrypt it as it should.
    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().sent);
        for (_, words, frame) in sent {
            let is_protected = words[3] & 1 << 1 != 0;
            assert_eq!(is_protected, frame[1] & 0x40 != 0);
            if is_protected {
                let fake = self.fake.borrow();
                let own = self.point.keys.as_ref().unwrap().keys.as_ref().unwrap();
                assert_eq!(fake.keys[&1], [(5, 0, own.data)]);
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
        // The best of its two antennas.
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
        assert_eq!(self.chip.refusals(), 0);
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
    for model in [0x7961, 0x7902, 0x7925] {
        whole_connections_by::<Usb<Wire>>(model);
    }
    for model in [0x7961, 0x7920, 0x7902, 0x7925] {
        whole_connections_by::<Pci<Board>>(model);
    }
}

fn whole_connections_by<L: Reach>(model: u32) {
    let methods = [None, Some(Method::Password), Some(Method::Sae)];
    let all = methods.map(|method| (method, false));
    let old = (Some(Method::Password), true);
    for (method, has_old_group) in all.into_iter().chain([old]) {
        let mut world = World::<L>::of(model, method);
        world.point.has_old_group = has_old_group;
        world.find();
        world.join();
        world.check_data();
        let Some(_) = method else {
            continue;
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
        let keys = world.fake.borrow().keys[&19].clone();
        let kind = if has_old_group { 4 } else { 5 };
        assert!(keys.contains(&(kind, 2, [0x22; 16])), "{keys:?}");
        // That of the orders goes with that of the data that there is.
        let has_orders = keys.iter().any(|one| one.0 == 10);
        assert_eq!(has_orders, method == Some(Method::Sae));

        world.station.leave();
        world.settle();
        let fake = world.fake.borrow();
        assert!(!fake.stations.contains_key(&1) && !fake.keys.contains_key(&1));
        // Out, and without its address.
        assert_eq!(fake.network[&0][8..16], [1, 0, 0, 0, 0, 0, 0, 0]);
    }
}

#[test]
fn a_network_that_goes_away() {
    for model in [0x7961, 0x7925] {
        a_network_that_goes_away_by::<Usb<Wire>>(model);
        a_network_that_goes_away_by::<Pci<Board>>(model);
    }
}

fn a_network_that_goes_away_by<L: Reach>(model: u32) {
    let mut world = World::<L>::of(model, Some(Method::Password));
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

#[test]
fn a_program_that_fails() {
    for model in [0x7961, 0x7925] {
        a_program_that_fails_by::<Usb<Wire>>(model);
        a_program_that_fails_by::<Pci<Board>>(model);
    }
}

fn a_program_that_fails_by<L: Reach>(model: u32) {
    let mut world = World::<L>::of(model, Some(Method::Password));
    world.find();
    world.join();
    world.station.scan(b"");
    world.settle();
    world.fake.borrow_mut().fall();
    assert_eq!(world.chip.receive().err(), Some(Failure::Fallen));
    world.chip.start(&patch().0, &code().0).unwrap();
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
    assert_eq!(asked[..8], [1, 0, 1, 4, 1, 2, 1 << 5, 1]);
    assert_eq!((word(&asked, 8), &asked[12..19]), (7, &b"Secreta"[..]));
    // Thirty-two channels, and six more further on.
    assert_eq!(asked[158..164], [4, 32, 1, 1, 1, 2]);
    assert_eq!(asked[830 - 4..830 + 4], [6, 0, 0, 0, 2, 144, 2, 149]);
    assert_eq!((asked[224], asked[226], asked[1185]), (44, 1, 1));
    assert_eq!(asked[1110..1116], [0xFF; 6]);
    // Another one meanwhile is the same one, and it does not wait forever.
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    fake.borrow_mut().now += 14_000;
    assert!(chip.receive().unwrap().is_empty());
    fake.borrow_mut().now += 1000;
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    assert!(fake.borrow().search.is_none());
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    let asked = fake.borrow().search.clone().unwrap();
    assert_eq!(asked[..12], [2, 0, 1, 1, 0, 2, 1 << 5, 1, 0, 0, 0, 0]);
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

fn enter(network: &Network) -> (Chip<Usb<Wire>>, Rc<RefCell<Fake>>) {
    enter_as(0x7961, network)
}

fn enter_as(model: u32, network: &Network) -> (Chip<Usb<Wire>>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = started_as(model);
    fake.borrow_mut().orders.clear();
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    (chip, fake)
}

#[test]
fn what_it_is_told_of_a_network() {
    let (_, fake) = enter(&fast(Band::Five, 100));
    let fake = fake.borrow();
    let place = fake
        .orders
        .iter()
        .find(|one| one.0 == Asked::Extended(0x08));
    // Where there may be radars, it does not speak first.
    let place = &place.unwrap().1;
    assert_eq!(place[..12], [100, 100, 0, 2, 2, 5, 0, 0, 0, 0, 1, 0]);

    let own = &fake.stations[&1];
    let basic = [&[2, 0, 1, 0, 2, 1, 5, 0][..], &NETWORK, &[1, 0]].concat();
    assert_eq!(own[&0], basic);
    assert_eq!(own[&9], [0x6F, 0, 0, 0]);
    assert!(!own.contains_key(&10) && !own.contains_key(&103));
    // 6, 12 and 24 Mb/s are needed; 802.11a and n; 64 KB with 4 µs; and its signal.
    assert_eq!(own[&0x15], [0b1_0101, 0, 0b1_1000, 0x17, 0, 120, 0, 0]);
    let mut speeds = vec![0xC0, 0x3F, 0xFF, 0xFF];
    speeds.resize(12, 0);
    assert_eq!(own[&1], speeds);
    assert_eq!(own[&7], [0, 0, 0, 0, 2, 0, 0, 0]);
    let table = [&NETWORK[..], &[0, 0, 0, 1, 0, 0, 5, 0, 0, 0]].concat();
    assert_eq!(own[&100], table);
    assert_eq!(own[&101], [0, 1, 1, 1, 0, 0, 0, 0]);
    assert_eq!(own[&102], [1, 1, 3, 5, 0, 0, 0, 0]);
    assert_eq!(own[&106], [1, 0, 1, 0]);
    assert_eq!(own[&113], [0; 4]);
    let all = &fake.stations[&19];
    assert_eq!(all[&100][..7], [2, 0, 0, 0, 0, 9, 14]);

    let start = [&[1, 0, 0, 0, 1, 0, 1, 0, 0, 0][..], &NETWORK].concat();
    let rest = [19, 0, 100, 0, 3, 0b11_0001, 19, 0, 0b11_1000, 0, 0, 0];
    assert_eq!(fake.network[&0], [&start[..], &rest].concat());
    assert_eq!(fake.network[&15], [1, 0, 0, 0]);
    assert_eq!(fake.network[&2], [100, 100, 0, 0, 2, 3, 1, 0, 0, 1, 0, 0]);
    // It can sleep when there is nothing to do.
    assert_eq!(fake.network[&21], [2, 0, 0, 0]);

    let waits = fake
        .orders
        .iter()
        .find(|one| one.0 == Asked::Common(0x1D, false));
    let waits = &waits.unwrap().1;
    let numbers: Vec<_> = waits.chunks(2).map(|one| one[0]).collect();
    assert_eq!(numbers[..10], [15, 255, 0, 3, 0, 15, 255, 0, 7, 0]);
    assert_eq!(numbers[10..20], [7, 15, 94, 2, 0, 3, 7, 47, 2, 0]);
    assert_eq!(waits[36..], [2, 0, 0, 0, 0, 1, 0, 0]);
    // The highest of the longest waits: 1023.
    assert_eq!(waits[2..4], [255, 3]);
    assert_eq!(
        fake.register(0x820E_40A4),
        360 | 2 << 10 | 16 << 16 | 9 << 24
    );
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
    let (mut chip, fake) = enter(&wide(40, 7));
    let place = |fake: &Fake| {
        let mut all = fake.orders.iter();
        let place = all.rfind(|one| one.0 == Asked::Extended(0x08)).unwrap();
        place.1[..3].to_vec()
    };
    {
        let fake = fake.borrow();
        assert_eq!(place(&fake), [40, 42, 2]);
        let own = &fake.stations[&1];
        assert_eq!(
            own[&10],
            [0x30, 0, 0x80, 3, 0xFA, 0xFF, 0xFA, 0xFF, 0, 0, 0, 0]
        );
        assert_eq!(own[&7], [0, 0, 0, 0, 2, 0x12, 0, 0]);
        assert_eq!(own[&0x15][2], 0b11_1000);
        assert_eq!(own[&102], [1, 1, 7, 5, 0, 0, 0, 0]);
        assert_eq!(own[&103], [1, 0, 1, 0, 0, 0, 0, 0]);
        // The other half of its 40 MHz is below it.
        assert_eq!(fake.network[&2], [40, 42, 0, 2, 2, 3, 1, 4, 3, 1, 0, 0]);
    }
    // It goes to only its own channel, and says it several times.
    let mut now = wide(40, 0);
    let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    now.elements.splice(..0, [0; 14]);
    let beacon = [&start[..], &now.elements].concat();
    for expected in [0, 0, 1] {
        fake.borrow_mut().hear([0, 0, 0, 40 << 8, 0], &[], &beacon);
        let all = chip.receive().unwrap();
        let lost = all.iter().filter(|one| matches!(one, Report::Lost));
        assert_eq!(lost.count(), expected);
    }
    assert!(!fake.borrow().stations.contains_key(&1));
}

/// Something of the network that is not data, and what the chip has been told to answer.
fn say(chip: &mut Chip<Usb<Wire>>, fake: &Rc<RefCell<Fake>>, body: &[u8]) -> Vec<Vec<u8>> {
    let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0, 0]].concat();
    let frame = [&start[..], body].concat();
    fake.borrow_mut().hear([0, 0, 0, 36 << 8, 0], &[], &frame);
    // It is not for anyone else.
    assert!(chip.receive().unwrap().is_empty());
    let sent = std::mem::take(&mut fake.borrow_mut().sent);
    sent.into_iter().map(|(_, _, frame)| frame).collect()
}

#[test]
fn several_that_come_in_a_row() {
    let (mut chip, fake) = enter(&wide(36, 5));
    let asks = [3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0];
    let answers = say(&mut chip, &fake, &asks);
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0][24..], [3, 1, 9, 0, 0, 2 | 5 << 2, 16, 0, 0]);
    {
        let fake = fake.borrow();
        let own = &fake.stations[&1];
        assert_eq!(own[&6], [5, 2, 0, 1, 5, 0, 64, 0]);
        let table = [&[5, 2, 0, 0, 0, 0, 0, 0, 64, 0][..], &NETWORK];
        let table = [&table.concat()[..], &[5, 0, 1, 0, 0, 0, 0, 0]].concat();
        assert_eq!(own[&108], table);
        assert!(own.contains_key(&100), "the rest is still there");
    }
    let mut hear = |order: u8| {
        let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        let frame = [&start[..], &[order << 4, 0, 5, 0], b"data"].concat();
        fake.borrow_mut().hear([0, 0, 0, 36 << 8, 0], &[], &frame);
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
    assert_eq!(fake.borrow().stations[&1][&6], [5, 2, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn several_that_go_out_in_a_row() {
    let (mut chip, fake) = enter(&wide(36, 5));
    let start = [&[0x88, 1, 0, 0][..], &NETWORK, &OWN, &OTHER].concat();
    let send = |chip: &mut Chip<Usb<Wire>>, count: u8| {
        for at in 0..count {
            let frame = [&start[..], &[0, 0, 0, 0], b"data", &[at]].concat();
            let action = Action::Send {
                frame,
                is_protected: false,
            };
            chip.perform(&action).unwrap();
        }
        let sent = std::mem::take(&mut fake.borrow_mut().sent);
        let all = sent.into_iter().map(|(_, _, frame)| frame);
        all.collect::<Vec<_>>()
    };
    let sent = send(&mut chip, 20);
    // The last ones wait for the answer.
    assert_eq!(sent.len(), 17);
    assert_eq!(sent[16][24..], [3, 0, 1, 2, 16, 0, 0, 0, 1]);
    let sent = say(&mut chip, &fake, &[3, 1, 1, 0, 0, 2, 8, 0, 0]);
    let order: Vec<_> = sent.iter().map(|one| *one.last().unwrap()).collect();
    assert_eq!(order, [16, 17, 18, 19]);
    {
        let fake = fake.borrow();
        let own = &fake.stations[&1];
        assert_eq!(own[&6], [0, 1, 0, 1, 16, 0, 32, 0]);
        let mut table = vec![0, 1, 0, 0, 16, 0, 1, 0, 32, 0];
        table.resize(24, 0);
        assert_eq!(own[&108], table);
    }
    assert_eq!(send(&mut chip, 3).len(), 3);
    // It no longer takes them.
    assert!(say(&mut chip, &fake, &[3, 2, 0, 0, 1, 0]).is_empty());
    assert_eq!(fake.borrow().stations[&1][&6], [0, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(send(&mut chip, 3).len(), 3);
}

#[test]
fn the_other_band() {
    let mut network = fast(Band::Two, 6);
    network.abilities = 1;
    let (_, fake) = enter(&network);
    let fake = fake.borrow();
    let own = &fake.stations[&1];
    // 1, 2 and 6 Mb/s; 802.11b, g and n.
    assert_eq!(own[&0x15][..3], [0b1_0011, 0, 0b1_0011]);
    // 1, 2, 5.5 and 11 on one side, and 6, 9, 12 and 18 on the other.
    assert_eq!(own[&1][..2], (0b1111 << 6 | 0b1111_u16).to_le_bytes());
    assert_eq!(fake.network[&0][21], 0b1110);
    // Its slots are the long ones.
    assert_eq!(
        fake.register(0x820E_40A4),
        360 | 2 << 10 | 10 << 16 | 20 << 24
    );
    assert_eq!(fake.register(0x820E_2084), 3);
}

#[test]
fn what_goes_out() {
    let (mut chip, fake) = enter(&fast(Band::Five, 36));
    let mut send = |frame: Vec<u8>, is_protected| {
        let action = Action::Send {
            frame,
            is_protected,
        };
        chip.perform(&action).unwrap();
        fake.borrow_mut().sent.pop().unwrap()
    };
    let start = |kind: u8| [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat();
    let header = [0xAA, 0xAA, 3, 0, 0, 0];
    let long = 1 << 31 | 2 << 16 | 1;

    let data = [&start(0x88)[..], &[0, 0], &header, &[8, 0], b"hola"].concat();
    let (output, words, frame) = send(data.clone(), true);
    assert_eq!((output, frame[1], &frame[2..]), (1, 0x41, &data[2..]));
    let size = 64 + data.len() as u32;
    assert_eq!(words[0], size | 1 << 23 | 1 << 25);
    assert_eq!(words[1], long | 13 << 11);
    assert_eq!(words[2..5], [0x28, 15 << 11 | 1 << 1, 0]);
    assert_eq!(words[6..9], [0, 0, 0x28]);

    // Those of the keys go at the slowest speed, in case the others do not arrive.
    let keys = [&start(0x88)[..], &[0, 0], &header, &[0x88, 0x8E], b"hola"].concat();
    let (output, words, _) = send(keys, false);
    assert_eq!(output, 1);
    assert_eq!(words[2], 1 << 31 | 1 << 13 | 0x28);
    assert_eq!(words[3], 1 << 28 | 15 << 11);
    assert_eq!(words[6..8], [(1 << 6 | 11) << 16 | 1 << 2, 24 << 11]);

    let farewell = [&start(0xC0)[..], &[3, 0]].concat();
    let (output, words, frame) = send(farewell, true);
    assert_eq!((output, frame[1] & 0x40), (5, 0x40));
    assert_eq!(words[0] >> 25, 0x10);
    assert_eq!(words[1], long | 12 << 11);
    assert_eq!((words[2], words[8]), (1 << 31 | 1 << 13 | 0xC, 0xC));
}

fn read(chip: &mut Chip<Usb<Wire>>) -> Vec<(Vec<u8>, Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

#[test]
fn what_comes_in() {
    what_comes_in_as(0x7961);
    what_comes_in_as(0x7925);
}

fn what_comes_in_as(model: u32) {
    let (mut chip, fake) = enter_as(model, &fast(Band::Five, 36));
    let hear = |about: u32, more: u32, last: u32, groups: &[u8], frame: &[u8]| {
        let mut fake = fake.borrow_mut();
        fake.hear([0, about, more, 157 << 8, last], groups, frame);
    };
    let frame = |order: u8, flags: u8| {
        let start = [&[0x88, flags, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0, 0, 0], b"what it says"].concat()
    };
    let group = |size: usize| vec![0xEE; size];

    // With every group, and the padding of the header, which goes before it. The signal is after the
    // first six words of the last group, and not where the others have it.
    let all = GROUP_1 | GROUP_2 | GROUP_3 | GROUP_4 | GROUP_5;
    let heard = [vec![100, 0x5A, 0xFF, 0xFF], group(44)].concat();
    let long = [group(16), number(1), group(8 + 8 + 24), heard, group(2)].concat();
    hear(all | CCMP, 1 << 14, 0, &long, &frame(1, 0x42));
    let (arrived, heard) = read(&mut chip).pop().unwrap();
    let channel = Channel {
        band: Band::Five,
        number: 157,
    };
    assert_eq!(arrived, frame(1, 0x42));
    assert_eq!((heard.channel, heard.signal), (channel, -60));
    assert!(heard.was_protected);

    // What is broken, or cannot be decrypted, does not arrive.
    let bad = [
        (1 << 27, 0),
        (1 << 25 | CCMP | GROUP_1, 0),
        (1 << 26, 0),
        (CCMP | NOT_DECRYPTED | GROUP_1, 0),
        (CCMP | 1 << 24 | GROUP_1, 0),
        (0, 1 << 23),
        (0, 1 << 24),
        (0, 1 << 13),
        // Without its number, it could be a repeated one.
        (CCMP, 0),
        // The old encryption is not for what goes only to this computer.
        (TKIP | GROUP_1, 0),
    ];
    for (about, more) in bad {
        let groups = if about & GROUP_1 != 0 {
            number(50)
        } else {
            Vec::new()
        };
        hear(about, more, 0, &groups, &frame(2, 0x42));
        assert!(read(&mut chip).is_empty(), "{about:x} {more:x}");
    }

    // The same number, or a lower one, is a repetition.
    let mut arrives = |value: u64, order: u8, flags: u8, last: u32| {
        // The ones that come together have two bytes after the header.
        let mut frame = frame(order, flags);
        if last != 0 {
            frame.splice(26..26, [0, 0]);
        }
        hear(CCMP | GROUP_1, 0, last, &number(value), &frame);
        read(&mut chip).len()
    };
    assert_eq!(arrives(2, 3, 0x42, 0), 1);
    assert_eq!(arrives(2, 4, 0x42, 0), 0);
    assert_eq!(arrives(1, 5, 0x42, 0), 0);
    assert_eq!(arrives(0x1_0000_0000, 6, 0x42, 0), 1);
    assert_eq!(arrives(3, 7, 0x42, 0), 0);
    // Those that come inside the same one have the same number.
    let next = 0x1_0000_0001;
    let whole = [3, 2, 1].map(|last| arrives(next, 8, 0x42, last));
    assert_eq!(whole, [1, 1, 1]);
    // And the whole of it again is none.
    let whole = [3, 2, 1].map(|last| arrives(next, 8, 0x4A, last));
    assert_eq!(whole, [0, 0, 0]);

    // Without encryption, only the order number says it.
    let mut arrives = |order: u8, flags: u8| {
        hear(0, 0, 0, &[], &frame(order, flags));
        read(&mut chip).len()
    };
    assert_eq!(
        [arrives(9, 2), arrives(9, 0xA), arrives(10, 0xA)],
        [1, 0, 1]
    );
}

#[test]
fn garbage() {
    let (mut chip, fake) = enter(&fast(Band::Five, 36));
    for about in (0..32).map(|bits| bits << 11) {
        for size in 0..140 {
            let mut fake = fake.borrow_mut();
            fake.hear([0, about, 3 << 14, 0, 3], &[], &vec![0x88; size]);
        }
    }
    chip.receive().unwrap();
}

#[test]
fn keys_start_where_they_are() {
    keys_start_where_they_are_as(0x7961);
    keys_start_where_they_are_as(0x7925);
}

fn keys_start_where_they_are_as(model: u32) {
    let (mut chip, fake) = enter_as(model, &fast(Band::Five, 36));
    let install = |chip: &mut Chip<Usb<Wire>>, kind, number, sequence| {
        let key = Key {
            kind,
            number,
            key: [number + 1; 16],
            signing: None,
            sequence,
        };
        chip.perform(&Action::Install(key)).unwrap();
    };
    // Without that of the data, that of the orders has nowhere to go.
    install(&mut chip, KeyKind::Management, 4, [0; 6]);
    assert!(fake.borrow().keys.is_empty());
    install(&mut chip, KeyKind::Group, 1, [5, 1, 0, 0, 0, 0]);
    install(&mut chip, KeyKind::Management, 4, [0; 6]);
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let expected = [(5, 1, [2; 16]), (10, 0, [5; 16])];
    assert_eq!(fake.borrow().keys[&19], expected);
    assert_eq!(fake.borrow().keys[&1], [(5, 0, [1; 16])]);
    let mut arrives = |value: u64, key: u32| {
        let to = wifi::EVERYONE;
        let start = [&[8, 0x42, 0, 0][..], &to, &NETWORK, &OTHER, &[0, 0]].concat();
        let about = CCMP | GROUP_1 | key << 21;
        let groups = number(value);
        fake.borrow_mut()
            .hear([0, about, 0, 36 << 8, 0], &groups, &start);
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
    an_old_key_for_everyone_as(0x7961);
    an_old_key_for_everyone_as(0x7925);
}

fn an_old_key_for_everyone_as(model: u32) {
    let (mut chip, fake) = enter_as(model, &fast(Band::Five, 36));
    let key = Key {
        kind: KeyKind::Group,
        number: 1,
        key: [2; 16],
        signing: Some(OLD_SIGNING),
        sequence: [5, 1, 0, 0, 0, 0],
    };
    chip.perform(&Action::Install(key)).unwrap();
    assert_eq!(fake.borrow().keys[&19], [(4, 1, [2; 16])]);
    assert_eq!(fake.borrow().signing, Some(OLD_SIGNING));
    let mut arrives = |value: u64, encryption: u32, to: Mac| {
        let start = [&[8, 0x42, 0, 0][..], &to, &NETWORK, &OTHER, &[0, 0]].concat();
        let about = encryption | GROUP_1 | 1 << 21;
        fake.borrow_mut()
            .hear([0, about, 0, 36 << 8, 0], &number(value), &start);
        read(&mut chip).len()
    };
    let everyone = wifi::EVERYONE;
    // It had already been used up to number 261.
    assert_eq!(arrives(261, TKIP, everyone), 0);
    assert_eq!(arrives(262, TKIP, everyone), 1);
    assert_eq!(arrives(262, TKIP, everyone), 0);
    assert_eq!(arrives(263, TKIP, OWN), 0);
    assert_eq!(arrives(263, TKIP_UNSIGNED, everyone), 0);
    // Its check, or its signature, is wrong.
    assert_eq!(arrives(263, TKIP | 1 << 25, everyone), 0);
    assert_eq!(arrives(263, TKIP | 1 << 26, everyone), 0);
    assert_eq!(arrives(263, TKIP, everyone), 1);
}

#[test]
fn the_parts_are_exact() {
    assert_eq!(parts(&[1, 0, 8, 0, 1, 2, 3, 4]), [(1, vec![1, 2, 3, 4])]);
}
