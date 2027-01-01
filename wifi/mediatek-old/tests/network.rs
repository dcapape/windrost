//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;
#[path = "../../card/tests/in_the_air/mod.rs"]
mod in_the_air;

use fake::board::Board;
use fake::{BY_USB, Card, Fake, OWN, Reach, Where, Wire, patch, program, started};
use std::cell::RefCell;
use std::fmt::Debug;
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
use wifi_mediatek_old::Chip;
use wifi_mediatek_old::pci::Pci;
use wifi_mediatek_old::usb::Usb;

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];

fn narrow(channel: Channel) -> Where {
    (channel.band == Band::Five, channel.number, 0)
}

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

/// Where its network can be.
fn homes(card: Card) -> Vec<Channel> {
    let two = Channel {
        band: Band::Two,
        number: 6,
    };
    let five = Channel {
        band: Band::Five,
        number: 36,
    };
    let count = if card.has_five() { 2 } else { 1 };
    [two, five][..count].into()
}

fn all<L: Reach>() -> impl Iterator<Item = (Card, Channel)> {
    let each = |&card: &Card| homes(card).into_iter().map(move |home| (card, home));
    L::CARDS.iter().flat_map(each)
}

struct World<L: Reach> {
    chip: Chip<L>,
    fake: Rc<RefCell<Fake>>,
    home: Channel,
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

impl<L: Reach> World<L>
where
    L::Error: Debug,
{
    fn new(card: Card, home: Channel, method: Option<Method>) -> Self {
        let (chip, fake) = started::<L>(card);
        let station = Station::new(chip.mac(), chip.abilities());
        let password = b"contrasena";
        let mut point = AccessPoint::new(NETWORK, b"casa", method, password, random as Random);
        point.number = home.number;
        Self {
            chip,
            fake,
            home,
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
        self.fake.borrow_mut().hear(-56, &frame);
    }

    fn is_here(&self) -> bool {
        self.fake.borrow().channels.last() == Some(&narrow(self.home))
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
        assert_eq!((found.channel, found.signal), (self.home, -56));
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

fn whole_connections_by<L: Reach>()
where
    L::Error: Debug,
{
    let methods = [None, Some(Method::Password), Some(Method::Sae)];
    let ways = methods.map(|method| (method, false));
    let old = (Some(Method::Password), true);
    let ways = ways.into_iter().chain([old]);
    for ((card, home), (method, has_old_group)) in
        all::<L>().flat_map(|one| ways.clone().map(move |way| (one, way)))
    {
        let mut world = World::<L>::new(card, home, method);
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
        // It answers those of its network, and says that it is a real one.
        let network = |world: &World<L>| world.fake.borrow().network();
        assert_eq!(network(&world), [2, 0x0900, 2, 1 << 11]);

        world.station.leave();
        world.settle();
        assert_eq!(network(&world), [0; 4]);
    }
}

#[test]
fn whole_connections() {
    whole_connections_by::<Usb<Wire>>();
    whole_connections_by::<Pci<Board>>();
    whole_connections_by::<Usb<Wire<true>>>();
    whole_connections_by::<Pci<Board<true>>>();
}

fn a_network_that_goes_away_by<L: Reach>()
where
    L::Error: Debug,
{
    for (card, home) in all::<L>() {
        let mut world = World::<L>::new(card, home, Some(Method::Password));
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
        let home = narrow(world.home);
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

#[test]
fn a_network_that_goes_away() {
    a_network_that_goes_away_by::<Usb<Wire>>();
    a_network_that_goes_away_by::<Pci<Board>>();
    a_network_that_goes_away_by::<Usb<Wire<true>>>();
    a_network_that_goes_away_by::<Pci<Board<true>>>();
}

/// It stops answering, or it is taken out: what it was doing is lost, and it is known.
fn a_chip_that_fails_by<L: Reach>()
where
    L::Error: Debug,
{
    for (card, home) in all::<L>() {
        let mut world = World::<L>::new(card, home, Some(Method::Password));
        world.find();
        world.join();
        world.station.scan(b"");
        world.settle();
        world.fake.borrow_mut().is_gone = true;
        world.fake.borrow_mut().wait(1000);
        assert!(world.chip.receive().is_err());
        world.fake.borrow_mut().is_gone = false;
        world.chip.start(&patch(), &program()).unwrap();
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

#[test]
fn a_chip_that_fails() {
    a_chip_that_fails_by::<Usb<Wire>>();
    a_chip_that_fails_by::<Pci<Board>>();
    a_chip_that_fails_by::<Usb<Wire<true>>>();
    a_chip_that_fails_by::<Pci<Board<true>>>();
}

/// In 5 GHz, and in the last ones of 2.4 GHz, nobody asks before hearing a network of that channel.
#[test]
fn a_hidden_network_where_it_has_to_listen() {
    let heard = |name: &[u8], number: u8, says: u8, band: Band| {
        let (mut chip, fake) = started::<Usb<Wire>>(BY_USB[0]);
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
            let place = (band == Band::Five, number, 0);
            let is_there = fake.borrow().channels.last() == Some(&place);
            if is_there {
                fake.borrow_mut().hear(-60, &beacon);
            }
            let reports = chip.receive().unwrap();
            is_done = reports.iter().any(|one| matches!(one, Report::Scanned));
        }
        let fake = fake.borrow();
        let slowest = if band == Band::Two { 0 } else { 1 << 13 };
        let last = fake.sent.last().unwrap();
        assert!(fake.sent.len() == 11 || last.speed() == slowest);
        fake.sent.len() - 11
    };
    assert_eq!(heard(b"Secreta", 100, 100, Band::Five), 1);
    assert_eq!(heard(b"Secreta", 13, 13, Band::Two), 1);
    // It is the one of the channel next to it.
    assert_eq!(heard(b"Secreta", 12, 11, Band::Two), 0);
    // Nobody is looked for by name.
    assert_eq!(heard(b"", 100, 100, Band::Five), 0);
}

fn searches_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card);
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
        let expected = if card.has_five() {
            3000..8000
        } else {
            800..2000
        };
        assert!(expected.contains(&took), "{took}");
        let expected: Vec<Where> = wifi_card::air::channels(card.has_five())
            .map(narrow)
            .collect();
        assert_eq!(fake.channels, expected);
        // It only asks where it is always allowed to.
        assert_eq!(fake.sent.len(), 11);
        for sent in &fake.sent {
            assert_eq!(
                (sent.frame[0], &sent.frame[24..33]),
                (kind::PROBE, &b"\x00\x07Secreta"[..])
            );
            // At 1 Mb/s, without waiting for an answer.
            assert_eq!((sent.speed(), sent.is_answered()), (0, false));
        }
    }
}

#[test]
fn searches() {
    searches_by::<Usb<Wire>>();
    searches_by::<Pci<Board>>();
    searches_by::<Usb<Wire<true>>>();
    searches_by::<Pci<Board<true>>>();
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
        abilities: 1 << 10 | 1 << 5 | 1,
        interval: 100,
        elements,
        seen: 0,
    }
}

type Own<L> = (Chip<L>, Rc<RefCell<Fake>>);

fn enter<L: Reach>(card: Card, network: &Network) -> Own<L>
where
    L::Error: Debug,
{
    let (mut chip, fake) = started::<L>(card);
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    (chip, fake)
}

fn frame_to_network(kind: u8, more: &[u8]) -> Vec<u8> {
    [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0], more].concat()
}

fn install<L: Reach>(chip: &mut Chip<L>, kind: KeyKind, number: u8, sequence: [u8; 6])
where
    L::Error: Debug,
{
    let key = Key {
        kind,
        number,
        key: [number + 1; 16],
        signing: None,
        sequence,
    };
    chip.perform(&Action::Install(key)).unwrap();
}

/// Those of the third version on know the good correction of errors.
fn correction(card: Card) -> u16 {
    if card.version() >= 0x22 && !card.is_single() {
        1 << 6
    } else {
        0
    }
}

/// What the chip is told of how everyone speaks in a network.
#[test]
fn what_it_is_told_of_a_network() {
    let (_, fake) = enter::<Usb<Wire>>(BY_USB[0], &fast(Band::Two, 6));
    let own = |fake: &Rc<RefCell<Fake>>, at: u32| fake.borrow().register(at);
    // The slots, how long it waits, the beacons and the short announcements.
    assert_eq!(own(&fake, 0x1104) & 0xFF, 9);
    assert_eq!(own(&fake, 0x1348) >> 8 & 0xFF, 9 + 15);
    assert_eq!(own(&fake, 0x1114) & 0xFFFF, 1600);
    assert_eq!(own(&fake, 0x1404) & 1 << 4, 1 << 4);
    // Nobody has to be warned.
    for (at, rate) in [
        (0x136C, 0x2004),
        (0x1370, 0x2084),
        (0x1374, 0x2004),
        (0x13E0, 0x2004),
        (0x13E4, 0x2084),
        (0x13E8, 0x2104),
    ] {
        assert_eq!(own(&fake, at) & 0x3_FFFF, rate, "{at:#x}");
    }
    // The usual traffic, that of the background, video and voice.
    let waits = [0x1300, 0x1304, 0x1308, 0x130C].map(|at| own(&fake, at));
    assert_eq!(waits, [0xA_4300, 0xA_4700, 0x4_325E, 0x3_222F]);
    assert_eq!(own(&fake, 0x214) & 0xFFFF, 0x2273);
    assert_eq!(own(&fake, 0x218) & 0xFFFF, 0x2344);
    assert_eq!(own(&fake, 0x21C) & 0xFFFF, 0x34AA);
    assert_eq!((own(&fake, 0x220), own(&fake, 0x224)), (0, 0x002F_005E));

    // With others that are older, and long slots.
    let mut network = fast(Band::Two, 6);
    network.abilities = 1;
    network.elements.extend([42, 1, 0b110]);
    network.elements.extend([61, 22, 6, 0, 0b111, 0]);
    network.elements.extend([0; 18]);
    let (_, fake) = enter::<Usb<Wire>>(BY_USB[0], &network);
    assert_eq!(own(&fake, 0x1104) & 0xFF, 20);
    assert_eq!(own(&fake, 0x1404) & 1 << 4, 0);
    assert_eq!(own(&fake, 0x1368) >> 16 & 0b11, 2);
    for at in [0x136C, 0x1370, 0x1374, 0x1378, 0x13E0, 0x13E4, 0x13E8] {
        assert_eq!(own(&fake, at) & 0x3_FFFF, 1 << 16 | 3, "{at:#x}");
    }
    // Only what is wide has to be warned of.
    let mut network = fast(Band::Two, 6);
    network.elements.extend([61, 22, 6, 0, 0b010, 0]);
    network.elements.extend([0; 18]);
    let (_, fake) = enter::<Usb<Wire>>(BY_USB[0], &network);
    let warned = [0x136C, 0x1370, 0x1374, 0x1378, 0x13E0, 0x13E4, 0x13E8];
    let warned = warned.map(|at| own(&fake, at) >> 16 & 1);
    assert_eq!(warned, [0, 1, 0, 1, 0, 1, 1]);
}

/// What is not data goes at the slowest speed that the network wants everyone to know.
#[test]
fn the_slowest_speed() {
    const OLD: u16 = 1 << 13;
    // 6 and 12, 12 and 24, 1 and 2, and none.
    let networks = [
        (Band::Two, 6, vec![0x8C, 0x98, 0x24], OLD),
        (Band::Five, 36, vec![0x0C, 0x98, 0xB0], OLD | 2),
        (Band::Two, 6, vec![0x82, 0x84, 0x0C], 0),
        (Band::Five, 36, vec![0x0C, 0x18], OLD),
    ];
    for (band, number, rates, slowest) in networks {
        let mut network = fast(band, number);
        network.elements = [&[1, rates.len() as u8][..], &rates].concat();
        let (mut chip, fake) = started::<Usb<Wire>>(BY_USB[0]);
        chip.perform(&Action::Join(network)).unwrap();
        for (first, speed) in [
            (0xB0, slowest),
            (0x40, if band == Band::Two { 0 } else { OLD }),
        ] {
            let start = [&[first, 0, 0, 0][..], &NETWORK, &OWN, &NETWORK].concat();
            let frame = [&start[..], &[0; 8]].concat();
            let action = Action::Send {
                frame,
                is_protected: false,
            };
            chip.perform(&action).unwrap();
            let sent = fake.borrow_mut().sent.pop().unwrap();
            assert_eq!(sent.speed(), speed);
            // It goes on its own, and nothing is asked about it.
            assert_eq!((sent.queue, sent.about[19]), (3, 0));
        }
    }
}

fn what_goes_out_by<L: Reach>()
where
    L::Error: Debug,
{
    for (card, home) in all::<L>() {
        let (mut chip, fake) = enter::<L>(card, &fast(home.band, home.number));
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        let mut send = |frame: Vec<u8>, is_protected| {
            let action = Action::Send {
                frame,
                is_protected,
            };
            chip.perform(&action).unwrap();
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

        let sent = send(with(1, [8, 0]), true);
        assert_eq!(sent.queue, 1);
        let mut opened = sent.frame.clone();
        assert_eq!(ccmp::open(&[1; 16], &mut opened), Some(1));
        assert_eq!(opened[24..], with(1, [8, 0])[24..]);
        // Each priority has its queue, and its numbers.
        for (priority, queue) in [(2, 1), (3, 0), (4, 2), (5, 2), (6, 3), (7, 3)] {
            let sent = send(with(priority, [8, 0]), true);
            assert_eq!((sent.queue, sent.frame[22]), (queue, 0));
        }
        let sent = send(with(1, [8, 0]), true);
        assert_eq!(sent.frame[22], 0x10);

        // Those of the keys go at the slowest speed, in case the others do not arrive.
        let slowest = if home.band == Band::Two { 0 } else { 1 << 13 };
        let sent = send(with(6, [0x88, 0x8E]), false);
        assert_eq!((sent.queue, sent.speed()), (3, slowest));

        // It learns: the fastest one that is heard.
        let mut common = |hears: fn(u16) -> bool| {
            fake.borrow_mut().hears = hears;
            for _ in 0..3000 {
                send(with(1, [8, 0]), true);
            }
            let mut all: Vec<u16> = (0..20)
                .map(|_| send(with(1, [8, 0]), true).speed())
                .collect();
            all.sort();
            all[10]
        };
        const SHORT: u16 = 1 << 9;
        // With each antenna, eight more.
        let last = if card.is_single() { 7 } else { 15 };
        assert_eq!(common(|_| true), 2 << 13 | SHORT | correction(card) | last);
        // The others arrive now and then.
        let hears = |speed: u16| speed >> 13 != 2 || speed & 0x3F <= 4;
        assert_eq!(common(hears), 2 << 13 | SHORT | correction(card) | 4);
    }
}

#[test]
fn what_goes_out() {
    what_goes_out_by::<Usb<Wire>>();
    what_goes_out_by::<Pci<Board>>();
    what_goes_out_by::<Usb<Wire<true>>>();
    what_goes_out_by::<Pci<Board<true>>>();
}

fn read<L: Reach>(chip: &mut Chip<L>) -> Vec<(Vec<u8>, Heard)>
where
    L::Error: Debug,
{
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

fn what_comes_in_by<L: Reach>()
where
    L::Error: Debug,
{
    for (card, home) in all::<L>() {
        let (mut chip, fake) = enter::<L>(card, &fast(home.band, home.number));
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        let hear = |frame: &[u8]| fake.borrow_mut().hear(-60, frame);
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
        assert_eq!(arrived[24..], plain(1, 2)[24..]);
        assert_eq!((how.channel, how.signal), (home, -60));
        assert!(how.was_protected);

        // What has been changed on the way does not arrive.
        let mut broken = closed(2, 50);
        *broken.last_mut().unwrap() ^= 1;
        hear(&broken);
        assert!(read(&mut chip).is_empty());
        // Nor what the chip says that is broken.
        fake.borrow_mut().hear_with(-60, &closed(2, 50), 1 << 8);
        assert!(read(&mut chip).is_empty());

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
}

#[test]
fn what_comes_in() {
    what_comes_in_by::<Usb<Wire>>();
    what_comes_in_by::<Pci<Board>>();
    what_comes_in_by::<Usb<Wire<true>>>();
    what_comes_in_by::<Pci<Board<true>>>();
}

fn several_that_come_in_a_row_by<L: Reach>()
where
    L::Error: Debug,
{
    let card = L::CARDS[1];
    let (mut chip, fake) = enter::<L>(card, &fast(Band::Two, 6));
    let start = [&OWN[..], &NETWORK, &NETWORK].concat();
    let mut say = |order: u8, body: &[u8]| {
        let frame = [&[0xD0, 0, 0, 0], &start[..], &[order << 4, 0], body].concat();
        fake.borrow_mut().hear(-56, &frame);
        assert!(read(&mut chip).is_empty());
        std::mem::take(&mut fake.borrow_mut().sent)
    };
    let answers = say(1, &[3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0]);
    assert_eq!(answers.len(), 1);
    let answer = &answers[0].frame;
    assert_eq!(answer[24..], [3, 1, 9, 0, 0, 2 | 5 << 2, 16, 0, 0]);
    // The chip is the one that answers them.
    assert_eq!(fake.borrow().register(0x180C) >> 16, 1 << 5);
    let mut hear = |order: u8| {
        let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        let frame = [&start[..], &[order << 4, 0, 5, 0], b"data"].concat();
        fake.borrow_mut().hear(-56, &frame);
        let order = |(frame, _): (Vec<u8>, Heard)| frame[22] >> 4;
        read(&mut chip).into_iter().map(order).collect::<Vec<_>>()
    };
    assert_eq!(hear(5), [5]);
    assert!(hear(7).is_empty());
    assert!(hear(8).is_empty());
    assert_eq!(hear(6), [6, 7, 8]);
    assert!(hear(6).is_empty());
    assert!(hear(10).is_empty());
    // The network says that it is not going to send again the one before.
    let skips = [&[0x84, 0, 0, 0][..], &OWN, &NETWORK, &[4, 0x50, 0xA0, 0]].concat();
    fake.borrow_mut().hear(-56, &skips);
    let given = read(&mut chip);
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].0[22] >> 4, 10);
    let ends = [
        &[0xD0, 0, 0, 0],
        &start[..],
        &[0xB0, 0, 3, 2, 0, 5 << 4 | 8, 1, 0],
    ]
    .concat();
    fake.borrow_mut().hear(-56, &ends);
    chip.receive().unwrap();
    assert_eq!(fake.borrow().register(0x180C) >> 16, 0);
}

#[test]
fn several_that_come_in_a_row() {
    several_that_come_in_a_row_by::<Usb<Wire>>();
    several_that_come_in_a_row_by::<Pci<Board>>();
    several_that_come_in_a_row_by::<Usb<Wire<true>>>();
    several_that_come_in_a_row_by::<Pci<Board<true>>>();
}

fn several_that_go_out_in_a_row_by<L: Reach>()
where
    L::Error: Debug,
{
    let (mut chip, fake) = enter::<L>(L::CARDS[1], &fast(Band::Two, 6));
    let more = [0, 0, 0xAA, 0xAA, 3, 0, 0, 0, 8, 0, 1, 2, 3];
    let frame = frame_to_network(0x88, &more);
    let action = Action::Send {
        frame,
        is_protected: false,
    };
    let mut asks = None;
    for _ in 0..3000 {
        chip.perform(&action).unwrap();
        fake.borrow_mut().wait(5);
        chip.receive().unwrap();
        let sent = std::mem::take(&mut fake.borrow_mut().sent);
        // Until the network says yes, each one goes on its own.
        let is_row = |one: &fake::Sent| one.is_in_row();
        assert!(!sent.iter().any(is_row));
        asks = sent.into_iter().find(|one| one.frame[0] == 0xD0);
        if asks.is_some() {
            break;
        }
    }
    let asks = asks.expect("it never asks").frame;
    assert_eq!(asks[24..26], [3, 0]);
    // It takes six at once.
    let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0x10, 0]].concat();
    let [low, high] = (2_u16 | 6 << 6).to_le_bytes();
    let body = [3, 1, asks[26], 0, 0, low, high, 0, 0];
    let answer = [&start[..], &body].concat();
    fake.borrow_mut().hear(-56, &answer);
    chip.receive().unwrap();
    fake.borrow_mut().sent.clear();
    let mut rows = 0;
    for _ in 0..500 {
        chip.perform(&action).unwrap();
        fake.borrow_mut().wait(5);
        chip.receive().unwrap();
        for sent in std::mem::take(&mut fake.borrow_mut().sent) {
            if !sent.is_in_row() {
                continue;
            }
            rows += 1;
            // Only the fast ones, with the time that the network needs between two.
            assert_eq!((sent.speed() >> 13, sent.about[0] >> 5), (2, 5));
            assert_eq!(sent.about[4] >> 2, 5);
        }
    }
    assert!(rows > 400, "{rows}");
}

#[test]
fn several_that_go_out_in_a_row() {
    several_that_go_out_in_a_row_by::<Usb<Wire>>();
    several_that_go_out_in_a_row_by::<Pci<Board>>();
    several_that_go_out_in_a_row_by::<Usb<Wire<true>>>();
    several_that_go_out_in_a_row_by::<Pci<Board<true>>>();
}

#[test]
fn garbage() {
    let mut value = 1_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    for (card, home) in all::<Usb<Wire>>() {
        let (mut chip, fake) = enter::<Usb<Wire>>(card, &fast(home.band, home.number));
        install(&mut chip, KeyKind::Pairwise, 0, [0; 6]);
        for first in [0x88, 0x08, 0xC0, 0xB4, 0x84, 0xFF] {
            for size in 0..80 {
                fake.borrow_mut().hear(-90, &vec![first; size]);
                fake.borrow_mut().arrivals.push_back((0, vec![first; size]));
                fake.borrow_mut().arrivals.push_back((1, vec![first; size]));
                chip.receive().unwrap();
            }
        }
        // All of what it says may be anything.
        let frame = frame_to_network(0x88, &[0, 0, 1, 2, 3]);
        for round in 0..2000 {
            let size = random() as usize % 200;
            let mut packet: Vec<u8> = (0..size).map(|_| random() as u8).collect();
            if let Some(two) = packet.first_chunk_mut() {
                *two = (random() as u16 % 200).to_le_bytes();
            }
            let mut own = fake.borrow_mut();
            own.arrivals.push_back((random() as usize % 3, packet));
            own.news
                .push_back((random() << 8 | random() & 0xFF, random()));
            own.wait(u64::from(random() % 50));
            drop(own);
            let action = Action::Send {
                frame: frame.clone(),
                is_protected: round % 2 == 0,
            };
            chip.perform(&action).unwrap();
            let _ = chip.receive().unwrap();
        }
        // What is sent may be anything, too.
        for size in 0..60 {
            for first in [0x88, 0xB0, 0x40] {
                let action = Action::Send {
                    frame: vec![first; size],
                    is_protected: false,
                };
                chip.perform(&action).unwrap();
            }
        }
    }
}

/// Two that are not data do not have the same number, or the network would take the second one for a
/// repetition.
#[test]
fn everything_is_numbered() {
    let (mut chip, fake) = started::<Usb<Wire>>(BY_USB[2]);
    chip.perform(&Action::Join(fast(Band::Two, 6))).unwrap();
    let start = [&[0xB0, 0, 0, 0][..], &NETWORK, &OWN, &NETWORK, &[0; 8]].concat();
    for number in 0..20_u16 {
        let action = Action::Send {
            frame: start.clone(),
            is_protected: false,
        };
        chip.perform(&action).unwrap();
        let sent = fake.borrow_mut().sent.pop().unwrap();
        assert_eq!(sent.frame[22..24], (number << 4).to_le_bytes());
    }
}

/// One of 802.11ac, as wide as it says, up to what this card knows.
fn wide(number: u8, width: u8) -> Network {
    let mut network = fast(Band::Five, number);
    let is_above = (number - 36) % 8 == 0;
    // It hears the good correction of errors, and the short pause with 20 and 40 MHz.
    network.elements[12] = 0xEF;
    let how = match (width, is_above) {
        (20, _) => 0,
        (_, true) => 0b101,
        (_, false) => 0b111,
    };
    network.elements.extend([61, 22, number, how]);
    network.elements.extend([0; 20]);
    let abilities = (1_u32 << 4 | 1 << 5 | 7 << 23).to_le_bytes();
    network.elements.extend([191, 12]);
    network.elements.extend(abilities);
    // Two antennas, with everything.
    network
        .elements
        .extend([0xFA, 0xFF, 0, 0, 0xFA, 0xFF, 0, 0]);
    let center = 36 + (number - 36) / 16 * 16 + 6;
    network
        .elements
        .extend([192, 5, u8::from(width == 80), center, 0, 0xFA, 0xFF]);
    network
}

fn wide_networks_by<L: Reach>()
where
    L::Error: Debug,
{
    // The channel, how wide, the one in the middle, how it is inside, and what it hears first.
    let known = [
        (36, 20, 36, 0, 0x1E4),
        (36, 40, 38, 1, 0x1E4),
        (48, 40, 46, 3, 0x2E1),
        (36, 80, 42, 0, 0x1E4),
        (40, 80, 42, 1, 0x2E1),
        (44, 80, 42, 2, 0x41E),
        (48, 80, 42, 3, 0x81B),
        (100, 80, 106, 0, 0x1E4),
        (161, 80, 155, 3, 0x81B),
    ];
    let cards = L::CARDS.iter().filter(|card| card.has_five());
    for (&card, (number, width, center, how, hears)) in
        cards.flat_map(|card| known.map(|one| (card, one)))
    {
        // It does not know anything wider.
        if !card.has_ac() && width == 80 {
            continue;
        }
        let (mut chip, fake) = enter::<L>(card, &wide(number, width));
        let which = [20, 40, 80].iter().position(|&one| one == width).unwrap();
        let place = Some(([center, which as u8, how, 0], false));
        assert_eq!(fake.borrow().place, place, "{number} {width}");
        assert_eq!(fake.borrow().register(0x141C) & 0xFFF, hears);
        let widths = [[0, 1], [2, 3], [3, 7]][which];
        let own = [
            fake.borrow().register(0x2004) >> 3 & 3,
            fake.borrow().register(0x2300) >> 12 & 7,
        ];
        // In those with a single antenna, its program does it.
        assert!(own == widths || card.is_single());

        // What it hears is still of its own channel.
        let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
        let frame = [&start[..], &[0x10, 0, 0, 0], b"what it says"].concat();
        fake.borrow_mut().hear(-60, &frame);
        let (_, how) = read(&mut chip).pop().unwrap();
        let home = Channel {
            band: Band::Five,
            number,
        };
        assert_eq!((how.channel, how.signal), (home, -60));

        // And after looking for others it comes back as wide.
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        for _ in 0..3000 {
            fake.borrow_mut().wait(5);
            if !chip.receive().unwrap().is_empty() {
                break;
            }
        }
        assert_eq!(fake.borrow().place, place);

        // It ends with the fastest that both know.
        fake.borrow_mut().sent.clear();
        let more = [0, 0, 0xAA, 0xAA, 3, 0, 0, 0, 8, 0, 1, 2, 3];
        let action = Action::Send {
            frame: frame_to_network(0x88, &more),
            is_protected: false,
        };
        let mut speeds = Vec::new();
        for _ in 0..3000 {
            chip.perform(&action).unwrap();
            fake.borrow_mut().wait(1);
            chip.receive().unwrap();
            let sent = std::mem::take(&mut fake.borrow_mut().sent);
            speeds.extend(
                sent.iter()
                    .filter(|one| one.frame[0] == 0x88)
                    .map(|one| one.speed()),
            );
        }
        // Some wait until the network says whether they can go in a row.
        speeds.drain(..speeds.len() - 100);
        speeds.sort();
        let second = u16::from(!card.is_single()) << 4;
        let kind = match (card.has_ac(), width) {
            (false, _) => 2 << 13 | 15,
            // The last one does not exist in 20 MHz.
            (true, 20) => 4 << 13 | second | 8,
            (true, _) => 4 << 13 | second | 9,
        };
        let expected = kind | 1 << 9 | (which as u16) << 7 | correction(card);
        assert_eq!(speeds[50], expected, "{:#x} {expected:#x}", speeds[50]);
    }
}

#[test]
fn wide_networks() {
    wide_networks_by::<Usb<Wire>>();
    wide_networks_by::<Pci<Board>>();
    wide_networks_by::<Usb<Wire<true>>>();
    wide_networks_by::<Pci<Board<true>>>();
}

/// What is heard is amplified less when the network is near, and when there is noise.
fn it_looks_after_what_it_hears_by<L: Reach>()
where
    L::Error: Debug,
{
    for (card, home) in all::<L>() {
        let (mut chip, fake) = enter::<L>(card, &fast(home.band, home.number));
        let own = |at: u32| fake.borrow().register(at);
        assert_eq!((own(0x2310), own(0x2314)), (0x1F << 16, 0x20 << 16));
        let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
        let beacon = [&beacon[..], &[0; 14]].concat();
        let mut level = |signal: i8, seconds: u32| {
            for _ in 0..seconds {
                for _ in 0..10 {
                    fake.borrow_mut().wait(100);
                    fake.borrow_mut().hear(signal, &beacon);
                    chip.receive().unwrap();
                }
            }
            [0x2320, 0x2324].map(|at| fake.borrow().register(at) >> 8 & 0xFF)
        };
        // All that it can, as it was measured.
        let far = [0x53, 0x51];
        assert_eq!(level(-90, 30), far, "{card:x?}");
        let has_hearer = card.second & fake::HEARERS != 0;
        let less = if has_hearer { 10 } else { 14 };
        assert_eq!(level(-50, 30), far.map(|gain| gain - less));
        assert_eq!(own(0x2948), 0xF000_A990);
        let is_two = home.band == Band::Two;
        let first = if is_two { 0x1111_1516 } else { 0x0808_0808 };
        assert_eq!(own(0x238C), first);
        assert_eq!(level(-90, 30), far);
        assert_eq!(own(0x2948), 0xF000_A991);
        // With noise, a little less and not more.
        fake.borrow_mut().registers.insert(0x1704, 2000);
        assert_eq!(level(-90, 30), far.map(|gain| gain - 4));
        let how = match (has_hearer, is_two) {
            (true, true) => 0x0F36,
            _ => 0x1836,
        };
        assert_eq!(own(0x2320) >> 16, how);
        assert_eq!(own(0x2320) & 0xFF, 0xF8);
    }
}

#[test]
fn it_looks_after_what_it_hears() {
    it_looks_after_what_it_hears_by::<Usb<Wire>>();
    it_looks_after_what_it_hears_by::<Pci<Board>>();
}

/// The power is corrected with what goes out, or with the heat, or not at all.
fn it_looks_after_the_power_by<L: Reach>()
where
    L::Error: Debug,
{
    for (card, home) in all::<L>() {
        let (mut chip, fake) = enter::<L>(card, &fast(home.band, home.number));
        let is_outside = card.first == fake::OUTSIDE_ALL || card.first & 0x300 == 0;
        let is_five = home.band == Band::Five;
        let follows = card.second & fake::BY_POWER != 0;
        let flag = u32::from(is_five) | u32::from(is_outside) << 8;
        let last = |part: u32| {
            let own = fake.borrow();
            let found = own.measured.iter().rfind(|one| one.0 == part);
            found.map(|one| one.1)
        };
        assert_eq!(last(9), follows.then_some(flag));
        // Everything that is measured where it is going to speak.
        for part in [7, 8, 12] {
            assert_eq!(last(part), Some(is_five.into()));
        }
        assert_eq!((last(2), last(15)), (Some(0), Some(0)));
        assert_eq!(last(6), is_five.then_some(0));

        for _ in 0..10 {
            fake.borrow_mut().wait(1001);
            chip.receive().unwrap();
        }
        let corrected = fake.borrow().corrected.clone();
        if !follows {
            assert!(corrected.is_empty());
            continue;
        }
        let slopes = if is_five { [0x21, 0x22] } else { [0x11, 0x12] };
        let offset = if is_five { 0x40 } else { 0x30 };
        let asks = [0, 1, 0, 0, 0, 0, 0, 0];
        let corrects = [
            is_outside.into(),
            2,
            0,
            0,
            slopes[0],
            slopes[1],
            offset,
            offset,
        ];
        assert_eq!(corrected, [asks, corrects].repeat(5));
        let shape = fake
            .borrow()
            .measured
            .iter()
            .filter(|one| one.0 == 11)
            .count();
        assert_eq!(shape, usize::from(!is_outside));
        // While it is measuring, it waits.
        fake.borrow_mut().registers.insert(0x2088, 1 << 4);
        for _ in 0..5 {
            fake.borrow_mut().wait(1001);
            chip.receive().unwrap();
        }
        assert_eq!(fake.borrow().corrected.len(), 11);
    }
}

#[test]
fn it_looks_after_the_power() {
    it_looks_after_the_power_by::<Usb<Wire>>();
    it_looks_after_the_power_by::<Pci<Board>>();
}
