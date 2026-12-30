//! A whole connection with a made-up access point: from finding it to the data.

use wifi::security::{Kind, Method};
use wifi::station::{Action, Event, Heard, Key, KeyKind, Reason, State, Station, Way};
use wifi::{Band, Channel, Mac};
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING, Sent};
use wifi_keys::guest::{Failure, Guest, Order};
use wifi_keys::handshake::Shared;

const OWN: Mac = [2, 0, 0, 0, 0, 1];
const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];
const NAME: &[u8] = b"casa";
const PASSWORD: &[u8] = b"contrasena";
const METHODS: [Method; 3] = [Method::Password, Method::PasswordSha256, Method::Sae];

type Random = fn(&mut [u8; 32]) -> bool;

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

struct World {
    station: Station,
    guest: Option<Guest<Random>>,
    point: AccessPoint<Random>,
    now: u64,
    events: Vec<Event>,
    keys: Vec<Key>,
    /// What has reached this computer.
    arrived: Vec<Vec<u8>>,
    /// Loses the frames whose turn is a multiple of this one, in both directions.
    loses: usize,
    turn: usize,
}

impl World {
    fn new(method: Option<Method>) -> Self {
        let point = AccessPoint::new(NETWORK, NAME, method, PASSWORD, random as Random);
        Self {
            station: Station::new(OWN, Vec::new()),
            guest: None,
            point,
            now: 1000,
            events: Vec::new(),
            keys: Vec::new(),
            arrived: Vec::new(),
            loses: 0,
            turn: 0,
        }
    }

    fn is_lost(&mut self) -> bool {
        self.turn += 1;
        self.loses != 0 && self.turn.is_multiple_of(self.loses)
    }

    fn hear(&mut self, (frame, was_protected): Sent) {
        let heard = Heard {
            channel: Channel {
                band: Band::Two,
                number: 6,
            },
            signal: -50,
            was_protected,
        };
        let arrived = &mut self.arrived;
        self.station
            .receive(&frame, heard, self.now, |one| arrived.push(one.into()));
    }

    fn find(&mut self) {
        self.station.scan(b"");
        assert_eq!(self.station.next_action(), Some(Action::Scan(b"".into())));
        self.hear((self.point.beacon(), false));
        self.station.scanned(self.now);
        assert_eq!(self.station.next_event(), Some(Event::Scanned));
    }

    fn join(&mut self, password: &[u8]) {
        let network = self.station.networks()[0].clone();
        let (guest, way, orders) = Guest::new(password, network, OWN, random as Random).unwrap();
        self.guest = Some(guest);
        assert!(self.station.join(NETWORK, way, self.now));
        self.obey(orders);
        self.settle();
    }

    fn obey(&mut self, orders: Vec<Order>) {
        for order in orders {
            match order {
                Order::Prove { step, status, body } => {
                    self.station.prove(step, status, &body, self.now);
                }
                Order::Proved => self.station.proved(self.now),
                Order::SendKeyMessage(message) => self.station.send_key_message(&message),
                Order::Install(key) => self.station.install(key),
                Order::Open => self.station.open(),
                Order::GiveUp(reason) => self.station.give_up(reason),
            }
        }
    }

    /// Until nobody has anything else to say.
    fn settle(&mut self) {
        loop {
            if let Some(event) = self.station.next_event() {
                let orders = self.guest.as_mut().map(|guest| guest.receive(&event));
                self.obey(orders.unwrap_or_default());
                self.events.push(event);
            } else if let Some(action) = self.station.next_action() {
                match action {
                    Action::Send { frame, .. } if !self.is_lost() => {
                        for sent in self.point.receive(&frame) {
                            if !self.is_lost() {
                                self.hear(sent);
                            }
                        }
                    }
                    Action::Install(key) => self.keys.push(key),
                    _ => {}
                }
            } else {
                return;
            }
        }
    }

    fn wait(&mut self, time: u64) {
        for _ in 0..time / 100 {
            self.now += 100;
            self.station.tick(self.now);
            self.settle();
        }
    }

    fn left(&self) -> Option<Reason> {
        self.events.iter().find_map(|event| match event {
            Event::Left(reason) => Some(*reason),
            _ => None,
        })
    }

    fn check_data(&mut self) {
        let out = [&OTHER[..], &OWN, &[8, 0], b"hola"].concat();
        assert!(self.station.send(&out));
        self.settle();
        assert_eq!(self.point.arrived, [out]);
        let back = [&OWN[..], &OTHER, &[8, 0], b"adios"].concat();
        let (frame, _) = self.point.send(&back);
        let is_open = self.point.method.is_none();
        // What is not encrypted only counts in an open network.
        self.hear((frame.clone(), false));
        assert_eq!(self.arrived.len(), usize::from(is_open));
        self.arrived.clear();
        self.hear((frame, true));
        assert_eq!(self.arrived, [back]);
    }
}

#[test]
fn an_open_one() {
    let mut world = World::new(None);
    world.find();
    let found = &world.station.networks()[0];
    assert_eq!((&found.name[..], found.kind), (NAME, Kind::Open));
    assert!(world.station.join(NETWORK, Way::Open, world.now));
    world.settle();
    assert_eq!(world.events, [Event::Entered, Event::Connected]);
    world.check_data();
}

#[test]
fn with_a_password() {
    for method in METHODS {
        for is_direct in [false, true] {
            for token in [&b""[..], b"espera un poco"] {
                let mut world = World::new(Some(method));
                world.point.is_direct = is_direct;
                world.point.token = token.into();
                world.find();
                assert_eq!(world.station.networks()[0].kind, Kind::Password(method));
                world.join(PASSWORD);
                assert_eq!(world.station.state(), State::Connected, "{method:?}");
                let kinds: Vec<KeyKind> = world.keys.iter().map(|key| key.kind).collect();
                let all = [KeyKind::Pairwise, KeyKind::Group, KeyKind::Management];
                let count = if method == Method::Sae { 3 } else { 2 };
                assert_eq!(kinds, all[..count]);
                world.check_data();

                let group = Shared {
                    number: 2,
                    key: [0x22; 16],
                    signing: None,
                    sequence: [0; 6],
                };
                // The one of the orders is the same as before, and is not given again.
                world.keys.clear();
                let change = world.point.change(group).unwrap();
                world.hear(change);
                world.settle();
                assert_eq!(world.keys.len(), 1);
                assert_eq!(world.keys[0].key, [0x22; 16]);
            }
        }
    }
}

/// As many of the routers that the companies give: AES for each one, and TKIP for everyone.
#[test]
fn with_an_old_key_for_everyone() {
    let mut world = World::new(Some(Method::Password));
    world.point.has_old_group = true;
    world.find();
    let kind = world.station.networks()[0].kind;
    assert_eq!(kind, Kind::Password(Method::Password));
    world.join(PASSWORD);
    assert_eq!(world.station.state(), State::Connected);
    let signing: Vec<_> = world.keys.iter().map(|key| key.signing).collect();
    assert_eq!(signing, [None, Some(OLD_SIGNING)]);
    world.check_data();
}

#[test]
fn another_password() {
    for method in METHODS {
        let mut world = World::new(Some(method));
        world.find();
        world.join(b"otra distinta");
        world.wait(12_000);
        let expected = match method {
            Method::Sae => Reason::WrongPassword,
            _ => Reason::WithoutKeys,
        };
        assert_eq!(world.left(), Some(expected), "{method:?}");
        assert_eq!(world.station.state(), State::Out);
        assert!(world.keys.is_empty());
    }
}

#[test]
fn someone_in_the_middle() {
    let mut world = World::new(Some(Method::Password));
    world.point.lies = true;
    world.find();
    world.join(PASSWORD);
    assert_eq!(world.left(), Some(Reason::Changed));
    assert!(world.keys.is_empty());
}

#[test]
fn what_is_lost_is_sent_again() {
    for method in [None, Some(Method::Password), Some(Method::Sae)] {
        // The first one that is sent, or its answer.
        for loses in [1, 2] {
            let mut world = World::new(method);
            world.find();
            world.loses = loses;
            match method {
                None => {
                    assert!(world.station.join(NETWORK, Way::Open, world.now));
                    world.settle();
                }
                Some(_) => world.join(PASSWORD),
            }
            assert_eq!(world.station.state(), State::Proving);
            world.loses = 0;
            world.wait(600);
            assert_eq!(
                world.station.state(),
                State::Connected,
                "{method:?} {loses}"
            );
        }
    }
}

#[test]
fn nobody_answers() {
    let mut world = World::new(None);
    world.find();
    world.loses = 1;
    assert!(world.station.join(NETWORK, Way::Open, world.now));
    world.settle();
    world.wait(3000);
    assert_eq!(world.left(), Some(Reason::Silent));
}

#[test]
fn put_out() {
    for method in [Method::Password, Method::Sae] {
        let mut world = World::new(Some(method));
        world.find();
        world.join(PASSWORD);
        // From another one it does not count, nor without protection where it should have it.
        let (mut other, _) = world.point.put_out(OWN, 7, true);
        other[10..16].copy_from_slice(&OTHER);
        world.hear((other, true));
        assert_eq!(world.station.state(), State::Connected);
        let order = world.point.put_out(OWN, 7, false);
        world.hear(order);
        world.settle();
        if method == Method::Sae {
            assert_eq!(world.station.state(), State::Connected);
            let order = world.point.put_out(OWN, 7, true);
            world.hear(order);
            world.settle();
        }
        assert_eq!(world.left(), Some(Reason::PutOut(7)));
        let out = [&OTHER[..], &OWN, &[8, 0], b"hola"].concat();
        assert!(!world.station.send(&out));
    }
}

#[test]
fn passwords_that_cannot_be() {
    let mut world = World::new(Some(Method::Password));
    world.find();
    let network = world.station.networks()[0].clone();
    let new = |password: &[u8], network| Guest::new(password, network, OWN, random as Random).err();
    for password in [&b"corta"[..], &[b'a'; 65], &[b'x'; 64]] {
        assert_eq!(new(password, network.clone()), Some(Failure::Password));
    }
    assert_eq!(new(&[b'a'; 64], network.clone()), None);
    let without = Guest::new(PASSWORD, network, OWN, |_: &mut [u8; 32]| false);
    assert!(without.is_ok(), "the numbers are not needed until it is in");
}
