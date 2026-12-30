//! The service with a made-up card and access points: what it chooses, and when it insists.

use std::cell::RefCell;
use std::rc::Rc;
use wifi::profile::{Profile, Secret, Security};
use wifi::security::Method;
use wifi::service::{Notice, Request, Status, mode, notice, read_known};
use wifi::station::{Action, Heard, Key, KeyKind, Network, State, Station, Way};
use wifi::{Band, Channel, Mac};
use wifi_keys::access_point::{AccessPoint, Sent};
use wifi_keys::guest::Order;
use wlansvc::{Card, Keeper, Random, Saved, Store, error, why};

const OWN: Mac = [2, 0, 0, 0, 0, 1];
const PASSWORD: &str = "contrasena";

fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

struct Place {
    point: AccessPoint<Random>,
    signal: i8,
    is_on: bool,
    is_hidden: bool,
}

/// The kernel and what is around.
struct Air {
    station: Station,
    places: Vec<Place>,
    joined: Option<Mac>,
    is_on: bool,
    now: u64,
    scans: usize,
    keys: Vec<Key>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Air>>);

impl Card for Shared {
    fn is_on(&self) -> bool {
        self.0.borrow().is_on
    }

    fn mac(&self) -> Mac {
        OWN
    }

    fn networks(&self) -> Vec<Network> {
        self.0.borrow().station.networks().into()
    }

    fn scan(&mut self, name: &[u8]) {
        self.0.borrow_mut().station.scan(name);
    }

    fn join(&mut self, mac: Mac, way: &Way) -> bool {
        let air = &mut *self.0.borrow_mut();
        air.station.join(mac, way.clone(), air.now)
    }

    fn obey(&mut self, order: Order) {
        let air = &mut *self.0.borrow_mut();
        let (station, now) = (&mut air.station, air.now);
        match order {
            Order::Prove { step, status, body } => station.prove(step, status, &body, now),
            Order::Proved => station.proved(now),
            Order::SendKeyMessage(message) => station.send_key_message(&message),
            Order::Install(key) => station.install(key),
            Order::Open => station.open(),
            Order::GiveUp(reason) => station.give_up(reason),
        }
    }

    fn leave(&mut self) {
        self.0.borrow_mut().station.leave();
    }
}

#[derive(Default)]
struct Memory {
    saved: Vec<Saved>,
    is_full: bool,
}

impl Store for Memory {
    fn load(&mut self) -> Saved {
        Saved {
            profiles: Vec::new(),
            is_automatic: true,
        }
    }

    fn save(&mut self, saved: &Saved) -> bool {
        if !self.is_full {
            self.saved.push(saved.clone());
        }
        !self.is_full
    }

    fn protect(&self, password: &str) -> Option<Vec<u8>> {
        Some(password.bytes().rev().collect())
    }

    fn unprotect(&self, password: &[u8]) -> Option<String> {
        String::from_utf8(password.iter().rev().copied().collect()).ok()
    }

    fn random(&self) -> Random {
        random
    }
}

struct World {
    air: Shared,
    keeper: Keeper<Shared, Memory>,
    seen: u64,
}

fn place(number: u8, name: &str, method: Option<Method>, signal: i8) -> Place {
    let mac = [2, 0, 0, 0, 1, number];
    let bytes = PASSWORD.as_bytes();
    Place {
        point: AccessPoint::new(mac, name.as_bytes(), method, bytes, random as Random),
        signal,
        is_on: true,
        is_hidden: false,
    }
}

fn profile(name: &str, security: Security, password: &str) -> Profile {
    let secret = match security {
        Security::Open => Secret::None,
        _ => Secret::Plain(password.into()),
    };
    Profile {
        name: name.into(),
        network: name.into(),
        is_hidden: false,
        is_automatic: true,
        security,
        secret,
    }
}

impl World {
    fn new(places: Vec<Place>) -> Self {
        let air = Shared(Rc::new(RefCell::new(Air {
            station: Station::new(OWN, Vec::new()),
            places,
            joined: None,
            is_on: true,
            now: 1000,
            scans: 0,
            keys: Vec::new(),
        })));
        Self {
            keeper: Keeper::new(air.clone(), Memory::default()),
            air,
            seen: 0,
        }
    }

    fn ask(&mut self, request: Request) -> Result<Vec<u8>, u32> {
        let now = self.air.0.borrow().now;
        let answer = self.keeper.answer(request, now);
        answer.map_err(|refusal| refusal.error)
    }

    fn save(&mut self, profile: &Profile) {
        let request = Request::SetProfile {
            xml: profile.write(),
            overwrites: true,
        };
        assert_eq!(self.ask(request), Ok(Vec::new()));
    }

    fn names(&mut self) -> Vec<String> {
        let known = read_known(&self.ask(Request::Profiles).unwrap()).unwrap();
        known.into_iter().map(|one| one.name).collect()
    }

    fn connect(&mut self, name: &str) {
        let request = Request::Connect {
            profile: name.into(),
            is_temporary: false,
            only: None,
        };
        assert_eq!(self.ask(request), Ok(Vec::new()));
    }

    fn step(&mut self) {
        let mut events = Vec::new();
        {
            let air = &mut *self.air.0.borrow_mut();
            air.now += 100;
            let now = air.now;
            air.station.tick(now);
            while let Some(action) = air.station.next_action() {
                air.perform(action);
            }
            events.extend(std::iter::from_fn(|| air.station.next_event()));
        }
        let now = self.air.0.borrow().now;
        events
            .iter()
            .for_each(|event| self.keeper.receive(event, now));
        self.keeper.tick(now);
    }

    fn run(&mut self, seconds: usize) {
        (0..seconds * 10).for_each(|_| self.step());
    }

    fn state(&self) -> (State, Option<String>) {
        let air = self.air.0.borrow();
        let name = air.station.current().map(|one| one.name.clone());
        let name = name.map(|name| String::from_utf8(name).unwrap());
        (air.station.state(), name)
    }

    fn is_in(&self, name: &str) -> bool {
        self.state() == (State::Connected, Some(name.into()))
    }

    /// The new ones, except those of the searches.
    fn notices(&mut self) -> Vec<Notice> {
        let (last, mut all) = self.keeper.notices(self.seen);
        self.seen = last;
        all.retain(|one| one.code != notice::SCAN_COMPLETE);
        all
    }

    fn codes(&mut self) -> Vec<(u32, u32)> {
        let all = self.notices().into_iter();
        all.map(|one| (one.code, one.reason)).collect()
    }
}

impl Air {
    fn hear(&mut self, (frame, was_protected): Sent, signal: i8) {
        let channel = Channel {
            band: Band::Two,
            number: 6,
        };
        let heard = Heard {
            channel,
            signal,
            was_protected,
        };
        self.station.receive(&frame, heard, self.now, |_| {});
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::Scan(called) => {
                self.scans += 1;
                let mut heard = Vec::new();
                for one in self.places.iter_mut().filter(|one| one.is_on) {
                    let name = one.point.name.clone();
                    if one.is_hidden && name != called {
                        one.point.name.clear();
                    }
                    heard.push((one.point.beacon(), one.signal));
                    one.point.name = name;
                }
                for (frame, signal) in heard {
                    self.hear((frame, false), signal);
                }
                self.station.scanned(self.now);
            }
            Action::Join(network) => self.joined = Some(network.mac),
            Action::Send { frame, .. } => {
                let joined = self.joined;
                let mut all = self.places.iter_mut();
                let one = all.find(|one| one.is_on && Some(one.point.mac) == joined);
                if let Some(one) = one {
                    let signal = one.signal;
                    let answers = one.point.receive(&frame);
                    answers.into_iter().for_each(|sent| self.hear(sent, signal));
                }
            }
            Action::Install(key) => self.keys.push(key),
            Action::Enter { .. } => {}
            Action::Leave => self.joined = None,
        }
    }
}

#[test]
fn comes_in_on_its_own() {
    let methods = [
        (None, Security::Open),
        (Some(Method::Password), Security::Password),
        // With the profile of before the network changed to WPA3.
        (Some(Method::Sae), Security::Password),
        (
            Some(Method::Sae),
            Security::Sae {
                accepts_older: false,
            },
        ),
        (
            Some(Method::Password),
            Security::Sae {
                accepts_older: true,
            },
        ),
    ];
    for (method, security) in methods {
        let mut world = World::new(vec![
            place(1, "casa", method, -80),
            place(2, "casa", method, -50),
            place(3, "otra", None, -30),
        ]);
        world.run(2);
        assert_eq!(world.air.0.borrow().scans, 0);
        world.save(&profile("casa", security, PASSWORD));
        world.run(3);
        assert!(world.is_in("casa"), "{method:?} {security:?}");
        // The one with the best signal.
        assert_eq!(world.air.0.borrow().joined, Some([2, 0, 0, 0, 1, 2]));
        let notices = world.notices();
        let codes: Vec<u32> = notices.iter().map(|one| one.code).collect();
        let expected = [
            notice::PROFILE_CHANGE,
            notice::CONNECTION_START,
            notice::CONNECTION_COMPLETE,
        ];
        assert_eq!(codes, expected);
        let end = &notices[2];
        assert_eq!((end.reason, end.mode), (why::FINE, mode::AUTOMATIC));
        assert_eq!((&end.profile[..], &end.network[..]), ("casa", &b"casa"[..]));
        assert_eq!(end.is_secure, method.is_some());
        let keys = &world.air.0.borrow().keys;
        let pairwise = keys.iter().filter(|key| key.kind == KeyKind::Pairwise);
        assert_eq!(pairwise.count(), usize::from(method.is_some()));
    }
}

#[test]
fn does_not_go_down() {
    let old = place(1, "casa", Some(Method::Password), -50);
    let mut world = World::new(vec![old]);
    let strict = Security::Sae {
        accepts_older: false,
    };
    world.save(&profile("casa", strict, PASSWORD));
    world.run(20);
    assert_eq!(world.state(), (State::Out, None));
    world.notices();
    world.connect("casa");
    world.run(3);
    let failed = [
        (notice::CONNECTION_START, why::FINE),
        (notice::CONNECTION_FAILED, why::NOT_COMPATIBLE),
        (notice::CONNECTION_COMPLETE, why::NOT_COMPATIBLE),
    ];
    assert_eq!(world.codes(), failed);
}

#[test]
fn wrong_password() {
    for method in [Method::Password, Method::Sae] {
        let mut world = World::new(vec![place(1, "casa", Some(method), -50)]);
        world.save(&profile("casa", Security::Password, "equivocada"));
        world.run(300);
        let codes = world.codes();
        let failed = (notice::CONNECTION_FAILED, why::WRONG_PASSWORD);
        let count = codes.iter().filter(|one| **one == failed).count();
        // Once more, just in case: insisting is useless.
        assert_eq!(count, 2, "{method:?} {codes:?}");
        world.save(&profile("casa", Security::Password, PASSWORD));
        world.run(3);
        assert!(world.is_in("casa"));
    }
}

#[test]
fn the_user_decides() {
    let mut world = World::new(vec![
        place(1, "casa", Some(Method::Password), -50),
        place(2, "plaza", None, -40),
    ]);
    world.save(&profile("casa", Security::Password, PASSWORD));
    world.save(&profile("plaza", Security::Open, ""));
    assert_eq!(world.names(), ["plaza", "casa"]);
    let first = Request::SetPosition {
        name: "casa".into(),
        position: 0,
    };
    assert_eq!(world.ask(first), Ok(Vec::new()));
    assert_eq!(world.names(), ["casa", "plaza"]);
    world.run(3);
    assert!(world.is_in("casa"));

    // To another one, without going through the first one again.
    world.notices();
    world.connect("plaza");
    world.run(3);
    assert!(world.is_in("plaza"));
    let changed = [
        (notice::DISCONNECTED, why::FINE),
        (notice::CONNECTION_START, why::FINE),
        (notice::CONNECTION_COMPLETE, why::FINE),
    ];
    assert_eq!(world.codes(), changed);
    let status = Status::read(&world.ask(Request::Status).unwrap()).unwrap();
    assert_eq!((status.mode, &status.profile[..]), (mode::PROFILE, "plaza"));

    // It stays out until it is told to come in.
    assert_eq!(world.ask(Request::Disconnect), Ok(Vec::new()));
    world.run(120);
    assert_eq!(world.state(), (State::Out, None));
    world.connect("casa");
    world.run(3);
    assert!(world.is_in("casa"));

    // Forgetting it also leaves it. Then there is only the other one.
    assert_eq!(
        world.ask(Request::DeleteProfile("casa".into())),
        Ok(Vec::new())
    );
    world.run(10);
    assert!(world.is_in("plaza"));
    let gone = Request::DeleteProfile("casa".into());
    assert_eq!(world.ask(gone), Err(error::NOT_FOUND));
}

#[test]
fn comes_back() {
    let mut world = World::new(vec![place(1, "casa", Some(Method::Password), -50)]);
    world.save(&profile("casa", Security::Password, PASSWORD));
    world.run(3);
    assert!(world.is_in("casa"));
    world.notices();
    {
        let air = &mut *world.air.0.borrow_mut();
        air.places[0].is_on = false;
        air.station.lost();
    }
    world.run(100);
    assert_eq!(world.state(), (State::Out, None));
    // It has not been looking for it all the time.
    assert!(world.air.0.borrow().scans < 10);
    world.air.0.borrow_mut().places[0].is_on = true;
    world.run(70);
    assert!(world.is_in("casa"));
    let lost = (notice::DISCONNECTED, why::NOT_AVAILABLE);
    assert_eq!(world.codes()[0], lost);
}

#[test]
fn hidden_and_absent() {
    let mut secret = place(1, "secreta", Some(Method::Sae), -50);
    secret.is_hidden = true;
    let mut world = World::new(vec![secret]);
    let mut known = profile("secreta", Security::Password, PASSWORD);
    (known.is_hidden, known.is_automatic) = (true, false);
    world.save(&known);
    world.run(30);
    assert_eq!(world.state(), (State::Out, None));
    world.connect("secreta");
    world.run(3);
    assert!(world.is_in("secreta"));

    world.notices();
    let absent = Request::Connect {
        profile: profile("nadie", Security::Open, "").write(),
        is_temporary: true,
        only: None,
    };
    assert_eq!(world.ask(absent), Ok(Vec::new()));
    world.run(3);
    let end = world.notices().pop().unwrap();
    assert_eq!(
        (end.reason, end.mode),
        (why::NOT_AVAILABLE, mode::TEMPORARY)
    );
    // And it has not been kept.
    assert_eq!(world.names(), ["secreta"]);
}

#[test]
fn passwords_are_not_shown() {
    let mut world = World::new(Vec::new());
    let known = profile("casa", Security::Password, PASSWORD);
    world.save(&known);
    let mut get = |is_plain| {
        let name = "casa".into();
        let xml = world.ask(Request::Profile { name, is_plain }).unwrap();
        String::from_utf8(xml).unwrap()
    };
    let hidden = get(false);
    assert!(!hidden.contains(PASSWORD));
    assert_eq!(Profile::read(&get(true)), Ok(known.clone()));
    // What it gives can be given back to it.
    let same = |overwrites| Request::SetProfile {
        xml: hidden.clone(),
        overwrites,
    };
    assert_eq!(world.ask(same(false)), Err(error::ALREADY_EXISTS));
    assert_eq!(world.ask(same(true)), Ok(Vec::new()));
    assert_eq!(world.keeper.store.saved.last().unwrap().profiles, [known]);
    world.keeper.store.is_full = true;
    let gone = Request::DeleteProfile("casa".into());
    assert_eq!(world.ask(gone), Err(error::GEN_FAILURE));
    assert_eq!(world.names(), ["casa"]);
}

#[test]
fn turned_off() {
    let mut world = World::new(vec![place(1, "casa", None, -50)]);
    world.save(&profile("casa", Security::Open, ""));
    world.run(3);
    assert!(world.is_in("casa"));
    let switch = |world: &mut World, is_on| {
        {
            let air = &mut *world.air.0.borrow_mut();
            air.is_on = is_on;
            air.station.leave();
        }
        world.keeper.switched(is_on);
    };
    switch(&mut world, false);
    let scans = world.air.0.borrow().scans;
    world.run(100);
    assert_eq!(world.air.0.borrow().scans, scans);
    let request = Request::Connect {
        profile: "casa".into(),
        is_temporary: false,
        only: None,
    };
    assert_eq!(world.ask(request), Err(error::INVALID_STATE));
    switch(&mut world, true);
    world.run(3);
    assert!(world.is_in("casa"));
}
