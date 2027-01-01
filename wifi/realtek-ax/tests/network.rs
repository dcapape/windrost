//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;
#[path = "../../card/tests/in_the_air/mod.rs"]
mod in_the_air;

use fake::board::{Board, Extra, slot};
use fake::stick::Stick;
use fake::{Fake, OWN, Reach, antennas, file, started};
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
use wifi_realtek_ax::pci::{Gone, Pci};
use wifi_realtek_ax::usb::Usb;
use wifi_realtek_ax::{Chip, Failure, Model, Way};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];
const MODELS: [Model; 6] = [
    Model::Rtl8851b,
    Model::Rtl8852a,
    Model::Rtl8852b,
    Model::Rtl8852bt,
    Model::Rtl8852c,
    Model::Rtl8922a,
];

/// One of each of the two generations, which do each thing in their own way.
const EACH: [Model; 2] = [Model::Rtl8852b, Model::Rtl8922a];

/// One of them does not exist by USB.
fn models<L: Reach>() -> impl Iterator<Item = Model> + Clone {
    let is_usb = L::WAY == Way::Usb;
    let exists = move |model: &Model| !is_usb || *model != Model::Rtl8852bt;
    MODELS.into_iter().filter(exists)
}

/// The speeds, with the numbers of the chip.
const SIX: u32 = 4;
const FASTER: u32 = 0x87;

/// Where it says which frames it lets in.
fn filter(fake: &Fake) -> u32 {
    fake.register(if fake.is_seven() { 0x1_1420 } else { 0xCE20 })
}

/// How it says that a frame is broken: what it says of the whole of it, and of what is encrypted.
fn broken(model: Model) -> [u32; 2] {
    match model {
        Model::Rtl8922a => [1 << 6, 1 << 7],
        _ => [1 << 9, 1 << 10],
    }
}

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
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
        if is_protected {
            self.number += 1;
            let keys = self.point.keys.as_ref().unwrap();
            let is_for_all = frame[4] & 1 != 0;
            // That of everyone had already been used when this computer came in.
            let number = self.number + if is_for_all { 1000 } else { 0 };
            let at = header(&frame).unwrap();
            let group = &keys.group;
            let own = keys.keys.as_ref().unwrap().data;
            if is_for_all && self.point.has_old_group {
                frame[1] |= 0x40;
                let signing = OLD_SIGNING.first_chunk().unwrap();
                let which = group.number;
                frame = in_the_air::encrypted(&group.key, signing, &frame, at, number, which);
            } else if is_for_all {
                ccmp::close(&group.key, number, &mut frame).unwrap();
                frame[at + 3] |= group.number << 6;
            } else {
                ccmp::close(&own, number, &mut frame).unwrap();
            }
        }
        self.fake.borrow_mut().hear(0, SIX, -35, &frame);
    }

    /// Gives the network what has gone out, if the chip was told to encrypt it as it should.
    fn carry(&mut self) {
        let sent = std::mem::take(&mut self.fake.borrow_mut().sent);
        for sent in sent {
            let mut frame = sent.frame;
            // What it asks everyone while it searches is not for this one.
            if frame[0] == kind::PROBE || frame[0] == kind::EMPTY {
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

/// What its program knows of the network: whether it follows it, and its addresses.
fn home(fake: &Fake) -> (bool, Mac) {
    let addresses = fake.last(1, 6, 0).unwrap();
    let is_in = addresses.word(2) >> 1 & 3 == 2;
    let joined = fake.last(1, 8, 0).unwrap().word(0);
    assert_eq!(joined >> 8 & 1 == 0, is_in);
    (is_in, addresses.content[22..28].try_into().unwrap())
}

#[test]
fn whole_connections() {
    whole_connections_by::<Pci<Board>>();
    whole_connections_by::<Usb<Stick>>();
}

fn whole_connections_by<L: Reach>() {
    let methods = [None, Some(Method::Password), Some(Method::Sae)];
    let all = methods.map(|method| (method, false));
    let old = (Some(Method::Password), true);
    let all = all.into_iter().chain([old]);
    for (model, (method, has_old_group)) in
        models::<L>().flat_map(|model| all.clone().map(move |one| (model, one)))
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
        }
        assert_eq!(home(&world.fake.borrow()), (true, NETWORK));

        world.station.leave();
        world.settle();
        assert_eq!(home(&world.fake.borrow()), (false, [0; 6]));
    }
}

#[test]
fn a_network_that_goes_away() {
    a_network_that_goes_away_by::<Pci<Board>>();
    a_network_that_goes_away_by::<Usb<Stick>>();
}

fn a_network_that_goes_away_by<L: Reach>() {
    for model in models::<L>() {
        let mut world = World::<L>::new(model, Some(Method::Password));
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
    a_program_that_fails_by::<Pci<Board>>();
    a_program_that_fails_by::<Usb<Stick>>();
}

fn a_program_that_fails_by<L: Reach>() {
    EACH.into_iter().for_each(one_that_fails::<L>);
}

fn one_that_fails<L: Reach>(model: Model) {
    let mut world = World::<L>::new(model, Some(Method::Password));
    world.find();
    world.join();
    world.station.scan(b"");
    world.settle();
    world.fake.borrow_mut().fall(0x3000_0000);
    let mut reports = Vec::new();
    let fallen = loop {
        world.fake.borrow_mut().now += 100;
        match world.chip.receive() {
            Ok(more) => reports.extend(more),
            Err(failure) => break failure,
        }
    };
    assert_eq!(fallen, Failure::Fallen);
    world.chip.start(&file::whole(model)).unwrap();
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
    a_hidden_network_where_it_has_to_listen_by::<Pci<Board>>();
    a_hidden_network_where_it_has_to_listen_by::<Usb<Stick>>();
}

fn a_hidden_network_where_it_has_to_listen_by<L: Reach>() {
    EACH.into_iter().for_each(listens::<L>);
}

fn listens<L: Reach>(model: Model) {
    let heard = |name: &[u8], number: u8, says: u8, band: Band| {
        let (mut chip, fake) = started::<L>(model);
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
                fake.borrow_mut().hear(0, SIX, -50, &beacon);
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
    searches_by::<Pci<Board>>();
    searches_by::<Usb<Stick>>();
}

fn searches_by<L: Reach>() {
    EACH.into_iter().for_each(one_that_searches::<L>);
}

fn one_that_searches<L: Reach>(model: Model) {
    let (mut chip, fake) = started::<L>(model);
    let usual = filter(&fake.borrow());
    assert_ne!(usual, 0);
    fake.borrow_mut().channels.clear();
    chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
    // It lets in the beacons of all.
    let now = filter(&fake.borrow());
    assert!(now & !usual == 0 && usual & !now != 0,);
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
    assert!((3000..7000).contains(&took), "{took}");
    let mut expected: Vec<u8> = wifi_card::air::channels(true)
        .map(|one| one.number)
        .collect();
    // It was already in the first one.
    expected.remove(0);
    assert_eq!(fake.channels, expected);
    assert_eq!(filter(&fake), usual);
    // It only asks where it is always allowed to.
    assert_eq!(fake.sent.len(), 11);
    for one in &fake.sent {
        assert_eq!(
            (one.frame[0], &one.frame[24..33]),
            (kind::PROBE, &b"\x00\x07Secreta"[..])
        );
        // Through the queue of what is not data, only with the slowest speed.
        assert_eq!((one.ring, one.words[2] >> 17 & 0x3F), (8, 0x12));
        match model {
            Model::Rtl8922a => assert_eq!((one.words[7], one.info()[0]), (1 << 31, 1 << 10)),
            _ => assert_eq!(one.words[6], 1 << 30 | 1 << 10),
        }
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

/// What it is told last of the speeds of its network.
fn speeds(fake: &Fake) -> [u32; 3] {
    let last = fake.last(2, 1, 0).unwrap();
    [0, 1, 2].map(|at| last.word(at))
}

#[test]
fn what_it_is_told_of_a_network() {
    what_it_is_told_of_a_network_by::<Pci<Board>>();
    what_it_is_told_of_a_network_by::<Usb<Stick>>();
}

fn what_it_is_told_of_a_network_by<L: Reach>() {
    EACH.into_iter().for_each(what_one_is_told::<L>);
}

fn what_one_is_told<L: Reach>(model: Model) {
    let (_, fake) = enter::<L>(model, &fast(Band::Five, 100));
    let own = fake.borrow();
    // Two streams without 802.11b; short pause and correction; from the beginning. It has not been
    // heard yet: all of 802.11n, and only 6 of the others.
    let kinds = (2 | 4) << 1;
    let first = kinds | 1 << 20 | 1 << 21 | 1 << 22 | 1 << 24;
    assert_eq!(speeds(&own), [first, 0xFF0_FF010, 0]);
    if model == Model::Rtl8922a {
        // The band, and the kinds again.
        let order = own.last(2, 1, 0).unwrap();
        let rest = [3, 4, 5].map(|at| order.word(at));
        assert_eq!((order.content.len(), rest), (24, [1 << 29, 2 | 4, 0]));
    }
    assert_eq!(home(&own), (true, NETWORK));
    let addresses = own.last(1, 6, 0).unwrap();
    assert_eq!(addresses.content[16..22], OWN);
    assert_eq!(addresses.word(9), 5);
    assert_eq!(own.channels.last(), Some(&100));
    let waits: Vec<_> = own.orders.iter().filter(|one| one.is(1, 9, 0xF)).collect();
    let said: Vec<_> = waits
        .iter()
        .map(|one| (one.word(0) >> 5, one.word(1)))
        .collect();
    // The usual one: three slots of 9 and 16; from 15 to 1023, without end.
    let expected = [
        (0, 43 | 4 << 8 | 10 << 12),
        (1, 79 | 4 << 8 | 10 << 12),
        (2, 34 | 3 << 8 | 4 << 12 | 94 << 16),
        (3, 34 | 2 << 8 | 3 << 12 | 47 << 16),
    ];
    assert_eq!(said, expected);

    // In the other band, with the long slots.
    let mut network = fast(Band::Two, 6);
    network.abilities = 1;
    let (_, fake) = enter::<L>(model, &network);
    let own = fake.borrow();
    let first = (1 | 2 | 4) << 1 | 1 << 20 | 1 << 21 | 1 << 22 | 1 << 24;
    assert_eq!(speeds(&own), [first, 0xFF0_FF015, 0]);
    let usual = own.orders.iter().find(|one| one.is(1, 9, 0xF)).unwrap();
    assert_eq!(usual.word(1) & 0xFF, 70);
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
    EACH.into_iter().for_each(the_slowest_speed_of);
}

fn the_slowest_speed_of(model: Model) {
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
        let (mut chip, fake) = started::<Pci<Board>>(model);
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
            let sent = fake.borrow_mut().sent.pop().unwrap();
            let place = if model == Model::Rtl8922a { 7 } else { 6 };
            assert_eq!(sent.words[place] >> 16 & 0x1FF, speed);
        }
    }
}

#[test]
fn what_goes_out() {
    for model in [Model::Rtl8852b, Model::Rtl8852c, Model::Rtl8922a] {
        what_it_sends::<Pci<Board>>(model, false);
        what_it_sends::<Usb<Stick>>(model, true);
    }
}

fn what_it_sends<L: Reach>(model: Model, is_usb: bool) {
    let is_seven = model == Model::Rtl8922a;
    let is_newer = model == Model::Rtl8852c || is_seven;
    const PLAIN: u32 = 1 << 22 | 1 << 7;
    let (mut chip, fake) = enter::<L>(model, &fast(Band::Five, 36));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let mut send = |frame: Vec<u8>, is_protected| {
        let action = Action::Send {
            frame,
            is_protected,
        };
        chip.perform(&action).unwrap();
        fake.borrow_mut().sent.pop().unwrap()
    };
    let header = [0xAA, 0xAA, 3, 0, 0, 0];
    let data = frame_to_network(0x88, &[&[0, 0], &header[..], &[8, 0], b"hola"].concat());
    let mut sent = send(data.clone(), true);
    assert_eq!((sent.ring, sent.frame[1]), (0, 0x41));
    // The header has 13 halves.
    assert_eq!(sent.words[0], PLAIN | 13 << 11);
    assert_eq!(sent.words[2], sent.frame.len() as u32);
    // Its program chooses the speed, and it does not go under 6.
    assert_eq!(sent.words[3], 0);
    assert_eq!(sent.info()[..3], [0, 4 << 16, 0]);
    if is_seven {
        // It announces what it sends, and the chip decides when.
        assert_eq!(sent.info()[3..], [0, 1 << 31 | 1 << 27, 0, 0, 0]);
    }
    assert_eq!(ccmp::open(&[1; 16], &mut sent.frame), Some(1));
    assert_eq!(sent.frame[24..], data[24..]);
    // The next one has the next numbers.
    let mut sent = send(data, true);
    assert_eq!((sent.words[3], &sent.frame[22..24]), (1, &[0x10, 0][..]));
    assert_eq!(ccmp::open(&[1; 16], &mut sent.frame), Some(2));

    // Those of voice go through another one.
    let sent = send(
        frame_to_network(0x88, &[&[6, 0], &header[..], &[8, 0]].concat()),
        false,
    );
    // By USB, one of them has fewer.
    let ring = if is_newer && is_usb { 0 } else { 3 };
    assert_eq!((sent.ring, sent.words[0] >> 16 & 0xF), (ring, ring as u32));

    // Those of the keys are not sent with others.
    let keys = [&[0, 0], &header[..], &[0x88, 0x8E], b"hola"].concat();
    let sent = send(frame_to_network(0x88, &keys), false);
    let alone = match is_seven {
        true => sent.words[2] >> 14,
        false => sent.words[3] >> 12,
    };
    assert_eq!((sent.ring, alone & 3), (0, 2));

    let farewell = frame_to_network(0xC0, &[3, 0]);
    let mut sent = send(farewell.clone(), true);
    assert_eq!(sent.ring, 8);
    if is_newer {
        // It does not put the number to any of them.
        assert_eq!(sent.words[0] & 0xF, 0);
        assert_eq!(
            (sent.words[7], sent.info()[0]),
            (1 << 31 | 4 << 16, 1 << 10)
        );
        let number = u32::from(sent.frame[22] >> 4) | u32::from(sent.frame[23]) << 4;
        // One of them has to know that it is not its turn to choose it.
        assert_eq!(sent.words[3], number | u32::from(is_seven) << 13);
    } else {
        assert_eq!(sent.words[6], 1 << 30 | 1 << 10 | 4 << 16);
    }
    assert_eq!(ccmp::open(&[1; 16], &mut sent.frame), Some(3));
    assert_eq!(sent.frame[24..], farewell[24..]);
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
    what_comes_in_by::<Pci<Board>>();
    what_comes_in_by::<Usb<Stick>>();
}

fn what_comes_in_by<L: Reach>() {
    EACH.into_iter().for_each(what_comes_into::<L>);
}

fn what_comes_into<L: Reach>(model: Model) {
    let (mut chip, fake) = enter::<L>(model, &fast(Band::Five, 157));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let hear = |about: u32, frame: &[u8]| {
        assert!(fake.borrow_mut().hear(about, FASTER, -60, frame));
    };
    let plain = |order: u8, flags: u8| {
        let start = [&[0x88, flags, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0, 0, 0], b"what it says"].concat()
    };
    let closed = |order: u8, flags: u8, number: u64| {
        let mut frame = plain(order, flags);
        ccmp::close(&[1; 16], number, &mut frame).unwrap();
        frame
    };
    hear(0, &closed(1, 0x42, 1));
    let (arrived, how) = read(&mut chip).pop().unwrap();
    let channel = Channel {
        band: Band::Five,
        number: 157,
    };
    assert_eq!(arrived, plain(1, 0x42));
    assert_eq!((how.channel, how.signal), (channel, -60));
    assert!(how.was_protected);

    // What is broken, or cannot be decrypted, does not arrive.
    for about in broken(model) {
        hear(about, &closed(2, 0x42, 50));
        assert!(read(&mut chip).is_empty(), "{about:x}");
    }
    let mut changed = closed(2, 0x42, 50);
    *changed.last_mut().unwrap() ^= 1;
    hear(0, &changed);
    assert!(read(&mut chip).is_empty());

    // The same number, or a lower one, is a repetition.
    let mut arrives = |number: u64, order: u8| {
        hear(0, &closed(order, 0x42, number));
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
    EACH.into_iter().for_each(encrypted_orders_for);
}

fn encrypted_orders_for(model: Model) {
    let (mut chip, fake) = enter::<Pci<Board>>(model, &fast(Band::Five, 36));
    install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
    let start = [&[0xC0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0x10, 0]].concat();
    let farewell = [&start[..], &[3, 0]].concat();
    for (key, count) in [([1; 16], 1), ([9; 16], 0)] {
        let mut frame = farewell.clone();
        ccmp::close(&key, 5, &mut frame).unwrap();
        fake.borrow_mut().hear(0, SIX, -60, &frame);
        let arrived = read(&mut chip);
        assert_eq!(arrived.len(), count);
        for (frame, how) in arrived {
            assert_eq!(frame[24..], [3, 0]);
            assert!(how.was_protected);
        }
    }
}

/// Bluetooth, which is in the same chip, has the antennas when it does not disturb.
#[test]
fn the_antennas_are_shared() {
    the_antennas_are_shared_by::<Pci<Board>>();
    the_antennas_are_shared_by::<Usb<Stick>>();
}

fn the_antennas_are_shared_by<L: Reach>() {
    const OURS: (bool, bool) = (true, false);
    for model in models::<L>() {
        let (mut chip, fake) = started::<L>(model);
        let speakers = || fake.borrow().speakers();
        assert_eq!(speakers(), OURS);
        // That of wifi 7 never leaves them.
        let has_turns = model != Model::Rtl8922a;
        let (theirs, both) = match has_turns {
            true => ((false, true), (true, true)),
            false => (OURS, OURS),
        };
        chip.receive().unwrap();
        assert_eq!(speakers(), theirs);
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        assert_eq!(speakers(), OURS);
        while chip.receive().unwrap().is_empty() {
            assert_eq!(speakers(), OURS);
            fake.borrow_mut().now += 5;
        }
        assert_eq!(speakers(), theirs);

        for (band, number, expected) in [(Band::Five, 36, both), (Band::Two, 6, OURS)] {
            let network = fast(band, number);
            chip.perform(&Action::Join(network.clone())).unwrap();
            assert_eq!(speakers(), OURS);
            come_in(&mut chip, &fake, &network);
            assert_eq!(speakers(), expected);
            // Also after looking after the radio, and after looking for others.
            fake.borrow_mut().now += 2000;
            chip.receive().unwrap();
            assert_eq!(speakers(), expected);
            chip.perform(&Action::Scan(Vec::new())).unwrap();
            assert_eq!(speakers(), OURS);
            while chip.receive().unwrap().is_empty() {
                assert_eq!(speakers(), OURS);
                fake.borrow_mut().now += 5;
            }
            assert_eq!(speakers(), expected);
            chip.perform(&Action::Leave).unwrap();
            assert_eq!(speakers(), theirs);
        }
    }
}

/// How a frame arrived is said after it, and it is given with that. If it is not said, it is given
/// anyway.
#[test]
fn how_strong_it_is() {
    EACH.into_iter().for_each(how_strong_it_is_for);
}

fn how_strong_it_is_for(model: Model) {
    let (mut chip, fake) = enter::<Pci<Board>>(model, &fast(Band::Five, 36));
    let frame = |order: u8| {
        let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        [&start[..], &[order << 4, 0, 0, 0], b"hola"].concat()
    };
    let mut signals = || {
        let all = read(&mut chip).into_iter().map(|(_, heard)| heard.signal);
        all.collect::<Vec<_>>()
    };
    fake.borrow_mut().give(1, 0, FASTER, &frame(1));
    fake.borrow_mut().give(1, 0, FASTER, &frame(2));
    assert_eq!(signals(), []);
    fake.borrow_mut().measure(1, -47);
    assert_eq!(signals(), [-47, -47]);
    // The next one is of another time.
    fake.borrow_mut().give(2, 0, FASTER, &frame(3));
    fake.borrow_mut().hear(0, FASTER, -70, &frame(4));
    assert_eq!(signals(), [-47, -70]);
    fake.borrow_mut().give(5, 0, FASTER, &frame(5));
    assert_eq!(signals(), []);
    fake.borrow_mut().now += 20;
    assert_eq!(signals(), [-70]);
}

#[test]
fn garbage() {
    garbage_by::<Pci<Board>>();
    garbage_by::<Usb<Stick>>();
}

fn garbage_by<L: Reach>() {
    for model in models::<L>() {
        let (mut chip, fake) = enter::<L>(model, &fast(Band::Five, 36));
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        let mut empty = || {
            while !fake.borrow().out.is_empty() {
                let result = chip.receive();
                assert!(matches!(result, Ok(_) | Err(Failure::Fallen)));
            }
        };
        for first in [0x88, 0x08, 0xC0, 0xB4, 0xFF, 0x80, 0xD0, 0] {
            for size in 0..80 {
                let turn = size as u32 % 8;
                fake.borrow_mut().give(turn, 0, SIX, &vec![first; size]);
            }
        }
        empty();
        for byte in 0..=0xFF {
            for size in [0, 3, 4, 15, 16, 17, 40, 200] {
                fake.borrow_mut().out.push_back(vec![byte; size]);
            }
        }
        // All the kinds, with lengths that are and are not right.
        let mut number = 1u32;
        for _ in 0..5000 {
            let mut some = || {
                number = number.wrapping_mul(1_103_515_245).wrapping_add(12345);
                number >> 8
            };
            let size = some() as usize % 300;
            let mut one: Vec<u8> = (0..size + 16).map(|_| some() as u8).collect();
            let first = size as u32 | (some() % 12) << 24 | (some() & 1) << 23;
            one[..4].copy_from_slice(&first.to_le_bytes());
            fake.borrow_mut().out.push_back(one);
        }
        empty();
    }
}

/// Every two seconds it looks after the radio.
#[test]
fn it_looks_after_the_radio() {
    for model in MODELS {
        let (mut chip, fake) = enter::<Pci<Board>>(model, &fast(Band::Two, 6));
        let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
        let data = [
            &[0x88, 2, 0, 0][..],
            &OWN,
            &NETWORK,
            &OTHER,
            &[0; 4],
            b"hola",
        ]
        .concat();
        let mut turn = |dbm: i8, warmth: u32| {
            {
                let mut one = fake.borrow_mut();
                one.warm(warmth);
                one.now += 2000;
                assert!(one.hear(0, SIX, dbm, &[&beacon[..], &[0; 14]].concat()));
                one.hear(0, SIX, dbm, &data);
            }
            chip.receive().unwrap();
        };
        (0..60).for_each(|_| turn(-40, 0x20));
        let near = speeds(&fake.borrow());
        (0..60).for_each(|_| turn(-100, 0x30));
        let far = speeds(&fake.borrow());
        // Near it does not lose time with the slowest ones, and it goes on from where it was.
        assert_eq!(near[0] >> 18 & 7, 0);
        let both = if antennas(model) == 2 { !0 } else { 0xF_FFFF };
        assert_eq!(near[1..], [0xFF0_F0000 & both, 0]);
        assert_eq!(far[1..], [0xFF0_FF015 & both, 0]);
    }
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

#[test]
fn a_wide_network() {
    for model in MODELS {
        for (network, center, width) in [
            (wide(36, 5, 1), 42, 2),
            (wide(40, 7, 1), 42, 2),
            (wide(44, 5, 1), 42, 2),
            (wide(48, 7, 1), 42, 2),
            (wide(149, 5, 0), 151, 1),
            (wide(153, 7, 0), 151, 1),
            (wide(157, 0, 0), 157, 0),
        ] {
            let (mut chip, fake) = enter::<Pci<Board>>(model, &network);
            assert_eq!(fake.borrow().channels.last(), Some(&center));
            let [first, low, high] = speeds(&fake.borrow());
            assert_eq!(first >> 1 & 0x1F, 2 | 8);
            assert_eq!(first >> 6 & 3, width);
            // The last speed does not exist with 20 MHz.
            let each: u64 = if width == 0 { 0x1FF } else { 0x3FF };
            let second = if antennas(model) == 2 { each << 24 } else { 0 };
            let all = 0x10 | each << 12 | second;
            assert_eq!([low, high], [all as u32, (all >> 32) as u32]);
            // It comes back to the whole of it after looking in others.
            chip.perform(&Action::Scan(Vec::new())).unwrap();
            fake.borrow_mut().now += 200;
            chip.receive().unwrap();
            assert_ne!(fake.borrow().channels.last(), Some(&center));
            let action = Action::Send {
                frame: frame_to_network(0x88, b"\0\0hola"),
                is_protected: false,
            };
            chip.perform(&action).unwrap();
            assert_eq!(fake.borrow().channels.last(), Some(&center));
        }
    }
}

/// What the network announced was not so: it is told when it comes in.
#[test]
fn a_network_that_is_less_than_it_seemed() {
    EACH.into_iter().for_each(less_than_it_seemed_for);
}

fn less_than_it_seemed_for(model: Model) {
    let (mut chip, fake) = started::<Pci<Board>>(model);
    chip.perform(&Action::Join(wide(36, 5, 1))).unwrap();
    assert_eq!(fake.borrow().channels.last(), Some(&42));
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: false,
    })
    .unwrap();
    assert_eq!(fake.borrow().channels.last(), Some(&36));

    // And one that becomes narrower is left, after it has said it several times.
    let (mut chip, fake) = enter::<Pci<Board>>(model, &wide(40, 7, 1));
    let now = wide(40, 0, 0);
    let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    let beacon = [&start[..], &[0; 14], &now.elements].concat();
    for expected in [0, 0, 1] {
        fake.borrow_mut().hear(0, SIX, -50, &beacon);
        let all = chip.receive().unwrap();
        let lost = all.iter().filter(|one| matches!(one, Report::Lost));
        assert_eq!(lost.count(), expected);
    }
}

/// Something of the network that is not data, and what it is answered.
fn say<L: Reach>(chip: &mut Chip<L>, fake: &Rc<RefCell<Fake>>, body: &[u8]) -> Vec<fake::Sent> {
    let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0, 0]].concat();
    fake.borrow_mut()
        .hear(0, SIX, -50, &[&start[..], body].concat());
    // It is not for anyone else.
    assert!(chip.receive().unwrap().is_empty());
    std::mem::take(&mut fake.borrow_mut().sent)
}

#[test]
fn several_that_come_in_a_row() {
    for model in MODELS {
        let (mut chip, fake) = enter::<Pci<Board>>(model, &wide(36, 5, 1));
        let asks = [3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0];
        let answers = say(&mut chip, &fake, &asks);
        assert_eq!(answers.len(), 1);
        assert_eq!(
            answers[0].frame[24..],
            [3, 1, 9, 0, 0, 2 | 5 << 2, 16, 0, 0]
        );
        // The first of the places that it has for this, from the 5th one.
        let is_seven = model == Model::Rtl8922a;
        let which = u32::from(is_seven);
        let told = |fake: &Rc<RefCell<Fake>>| fake.borrow().last(1, 0xC, which).unwrap().word(0);
        assert_eq!(told(&fake), 0b11 | 5 << 4 | 5 << 20);
        let mut hear = |order: u8| {
            let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
            let frame = [&start[..], &[order << 4, 0, 5, 0], b"data"].concat();
            fake.borrow_mut().hear(0, FASTER, -50, &frame);
            let order = |(frame, _): (Vec<u8>, Heard)| frame[22] >> 4;
            read(&mut chip).into_iter().map(order).collect::<Vec<_>>()
        };
        assert_eq!(hear(5), [5]);
        assert!(hear(7).is_empty());
        assert!(hear(8).is_empty());
        assert_eq!(hear(6), [6, 7, 8]);
        assert!(hear(6).is_empty());
        // The third one takes the place of one that is not of the usual traffic.
        let has_many = model == Model::Rtl8852c || is_seven;
        for (number, priority) in [1, 2, 0, 3].into_iter().enumerate() {
            let before = fake.borrow().orders.len();
            say(
                &mut chip,
                &fake,
                &[3, 0, 9, 2 | priority << 2, 16, 0, 0, 0, 0],
            );
            let has_place = priority < 2 || has_many;
            assert_eq!(fake.borrow().orders.len() - before, usize::from(has_place));
            let place = number as u32 + 1;
            let own = 0b11 | u32::from(priority) << 4;
            if has_many {
                // It has eight, and says which one apart.
                let order = fake.borrow().last(1, 0xC, which).cloned().unwrap();
                // One of them keeps the first eight for itself.
                let place = match is_seven {
                    true => (place + 8) << 24,
                    false => place << 28,
                };
                assert_eq!([order.word(0), order.word(1)], [own, 1 << 8 | place]);
            } else if has_place {
                assert_eq!(told(&fake), own | 1 << 2);
            }
        }
        // It ends.
        let ends = [3, 2, 0, 1 << 3 | 5 << 4, 1, 0];
        assert!(say(&mut chip, &fake, &ends).is_empty());
        assert_eq!(told(&fake), if is_seven { 0b10 | 5 << 4 } else { 0 });
    }
}

#[test]
fn several_that_go_out_in_a_row() {
    for model in MODELS {
        let (mut chip, fake) = enter::<Pci<Board>>(model, &wide(36, 5, 1));
        let send = |chip: &mut Chip<Pci<Board>>, count: u8, priority: u8| {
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
        let row = |one: &fake::Sent| {
            let goes_with_others = match model {
                Model::Rtl8922a => one.words[2] >> 14 & 1,
                _ => one.words[3] >> 12 & 1,
            };
            (goes_with_others, one.info()[1] & 0xFF)
        };
        let order = |one: &fake::Sent| one.words[3] & 0xFFF;
        let sent = send(&mut chip, 20, 0);
        // The last ones wait for the answer, and the first one that it says is the next one.
        assert_eq!(sent.len(), 17);
        assert!(sent.iter().all(|one| row(one) == (0, 0)));
        assert_eq!(sent[16].frame[24..], [3, 0, 1, 2, 16, 0, 0, 0, 1]);
        let sent = say(&mut chip, &fake, &[3, 1, 1, 0, 0, 2, 8, 0, 0]);
        assert_eq!(sent.iter().map(order).collect::<Vec<_>>(), [16, 17, 18, 19]);
        // Thirty-two at most, with 8 microseconds between two.
        assert!(sent.iter().all(|one| row(one) == (1, 31)));
        assert!(sent.iter().all(|one| one.info()[2] >> 18 & 0b111 == 5));
        assert_eq!(row(&send(&mut chip, 1, 0)[0]), (1, 31));
        // The rest of the priorities go one by one.
        assert_eq!(row(&send(&mut chip, 1, 5)[0]), (0, 0));
        // It no longer takes them.
        assert!(say(&mut chip, &fake, &[3, 2, 0, 0, 1, 0]).is_empty());
        assert_eq!(row(&send(&mut chip, 1, 0)[0]), (0, 0));
        // When it comes in again, everything starts again.
        chip.perform(&Action::Leave).unwrap();
        come_in(&mut chip, &fake, &wide(36, 5, 1));
        fake.borrow_mut().sent.clear();
        assert_eq!(order(&send(&mut chip, 1, 0)[0]), 0);
    }
}

/// A slot where the notes may arrive late, and where the card may be taken out.
#[test]
fn a_slow_slot() {
    EACH.into_iter().for_each(a_slow_slot_for);
}

fn a_slow_slot_for(model: Model) {
    let (board, extra, fake) = slot(model);
    let mut chip = Chip::new(Pci::new(board), model, fake::SPARE);
    chip.start(&file::whole(model)).unwrap();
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
            fake.borrow_mut().hear(0, FASTER, -50, &frame(order));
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
    for _ in 0..140 {
        chip.perform(&action).unwrap();
    }
    fake.borrow_mut().now += 20_000;
    assert_eq!(chip.perform(&action), Err(Failure::Silent));

    set(|extra| extra.is_gone = true);
    assert_eq!(chip.receive().err(), Some(Failure::Bus(Gone)));
    assert_eq!(chip.start(&file::whole(model)), Err(Failure::Silent));
    chip.stop();
}
