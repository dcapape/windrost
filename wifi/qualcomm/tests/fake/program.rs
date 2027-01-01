//! The program that has been loaded in the made-up chip: what it wants to be told and in what order, the
//! air, and what it says.

use super::orders::{Channel, Dialect, Entered, Installed, Order, Search, part};
use super::{Fake, Kind, OWN, START, Stage, bytes, half, word, words};
use std::collections::HashSet;
use wifi::Mac;
use wifi_card::ccmp;

/// The conversations.
const ORDERS: u8 = 2;
const FRAMES: u8 = 1;
/// How much room there is for the orders, and in pieces of what size.
const CREDITS: u32 = 2;
const CREDIT: usize = 1792;
/// The number with which it knows the network.
const PEER: u16 = 11;

/// A frame that has gone out, as it goes in the air but without encryption.
#[derive(Clone, PartialEq, Debug)]
pub struct Sent {
    pub frame: Vec<u8>,
    pub is_protected: bool,
    pub priority: u8,
}

/// Something that comes from the air, without its encryption.
#[derive(Clone, Debug)]
pub struct Air {
    pub frame: Vec<u8>,
    /// How much above -95 dBm.
    pub signal: u8,
    /// With which kind of encryption, which key and which number.
    pub encryption: Option<(u32, u8, u64)>,
    /// What else is said of it.
    pub about: u32,
    /// Others that come inside the same one: for whom, from whom, and what.
    pub more: Vec<(Mac, Mac, Vec<u8>)>,
}

impl Air {
    pub fn new(frame: &[u8]) -> Self {
        Self {
            frame: frame.into(),
            signal: 60,
            encryption: None,
            about: 0,
            more: Vec::new(),
        }
    }
}

pub const CCMP: u32 = 6;
pub const TKIP: u32 = 4;
const NOTHING: u32 = 7;

/// How it behaves, which stays when it is restarted.
#[derive(Default, Clone)]
pub struct How {
    /// It does not say that the frames have gone out.
    pub holds: bool,
    /// It does not answer to these.
    pub is_mute: Option<fn(&Order) -> bool>,
    /// It cannot go to any channel.
    pub refuses: bool,
    /// The computer has a switch for the radio, and it is off.
    pub has_switch: bool,
    pub is_off: bool,
    /// The memory that it wants, if it is not the usual.
    pub wanted: Option<Vec<[u32; 4]>>,
    pub major: Option<u8>,
    pub rules: Option<u32>,
    /// It says what it can do in another way.
    pub services: Option<Vec<u8>>,
    pub has_only_two: bool,
}

#[derive(Default)]
struct Ring {
    start: u32,
    count: u32,
    filled: u32,
    turn: u32,
}

pub struct Program {
    kind: Option<Kind>,
    pub orders: Vec<Order>,
    credits: u32,
    /// How many of the things of the agreement have been done.
    agreed: u8,
    is_ready: bool,
    interface: Option<Mac>,
    pub place: Option<Channel>,
    pub peer: Option<Mac>,
    pub entered: Option<Entered>,
    pub is_up: bool,
    pub is_allowed: bool,
    pub keys: Vec<Installed>,
    pub search: Option<Search>,
    has_said_version: bool,
    ring: Ring,
    goes_together: bool,
    /// The frames of which it has not said that they have gone out.
    pub busy: HashSet<u16>,
    pub sent: Vec<Sent>,
}

impl Program {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind: Some(kind),
            orders: Vec::new(),
            credits: CREDITS,
            agreed: 0,
            is_ready: false,
            interface: None,
            place: None,
            peer: None,
            entered: None,
            is_up: false,
            is_allowed: false,
            keys: Vec::new(),
            search: None,
            has_said_version: false,
            ring: Ring::default(),
            goes_together: false,
            busy: HashSet::new(),
            sent: Vec::new(),
        }
    }
}

/// The start of what it says.
fn message(whose: u8, flags: u8, end: u8, body: &[u8]) -> Vec<u8> {
    let [low, high] = (body.len() as u16).to_le_bytes();
    let mut message = vec![whose, flags, low, high, end, 0, 0, 0];
    message.extend(body);
    message
}

impl Fake {
    /// It has just started.
    pub(super) fn begin(&mut self) {
        let [low, high] = (CREDIT as u16).to_le_bytes();
        self.say(1, 0, &[1, 0, CREDITS as u8, 0, low, high, 9, 0]);
    }

    pub fn say(&mut self, engine: usize, whose: u8, body: &[u8]) {
        self.out.push_back((engine, message(whose, 0, 0, body)));
    }

    /// Something about the orders.
    pub fn say_news(&mut self, number: u32, body: &[u8]) {
        let body = [&number.to_le_bytes(), body].concat();
        self.say(2, ORDERS, &body);
    }

    /// The same, which in the first dialect is a part with its number.
    fn say_part(&mut self, numbers: (u32, u32), tag: u16, body: &[u8]) {
        match self.kind.dialect() {
            Dialect::Tagged => self.say_news(numbers.0, &part(tag, body)),
            Dialect::Plain => self.say_news(numbers.1, body),
        }
    }

    /// Something about the frames.
    pub fn say_frames(&mut self, body: &[u8]) {
        let engine = if self.kind.is_old() { 5 } else { 1 };
        self.say(engine, FRAMES, body);
    }

    pub(super) fn obey(&mut self, engine: usize, data: &[u8]) {
        let (whose, flags, size) = (data[0], data[1], usize::from(half(data, 2)));
        assert!(size + 8 <= data.len(), "{size} in {}", data.len());
        let body = &data[8..];
        match engine {
            0 => {
                assert_eq!((whose, flags, body.len()), (0, 0, size));
                self.agree(body);
            }
            3 => {
                assert_eq!((whose, body.len()), (ORDERS, size));
                assert_eq!(self.program.agreed, 3, "before coming to an agreement");
                // It has to say when there is room again.
                assert_eq!(flags, 1);
                let cost = data.len().div_ceil(CREDIT) as u32;
                let left = self.program.credits.checked_sub(cost);
                self.program.credits = left.expect("there is no room for it");
                self.order(word(body, 0), &body[4..]);
                self.program.credits += cost;
                let about = [1, 4, 0, 0, ORDERS, cost as u8, 0, 0];
                let room = message(ORDERS, 1 << 1, about.len() as u8, &about);
                self.out.push_back((2, room));
            }
            4 => {
                assert_eq!((whose, flags), (FRAMES, 0));
                self.obey_frames(body, size);
            }
            _ => panic!("nobody listens to {engine}"),
        }
    }

    fn agree(&mut self, body: &[u8]) {
        match half(body, 0) {
            2 => {
                assert_eq!((body.len(), half(body, 6)), (8, 0));
                let (service, flags) = (half(body, 2), half(body, 4));
                let whose = match service {
                    0x300 => {
                        assert_eq!(flags, 1 << 3);
                        FRAMES
                    }
                    0x100 => {
                        assert_eq!(flags, (CREDITS as u16) << 8);
                        ORDERS
                    }
                    _ => panic!("{service:x}"),
                };
                self.program.agreed += 1;
                let [low, high] = service.to_le_bytes();
                self.say(1, 0, &[3, 0, low, high, 0, whose, 0, 8]);
            }
            5 => {
                assert_eq!(body[2..], [0; 10]);
                assert_eq!(self.program.agreed, 2);
                self.program.agreed = 3;
                self.say_services();
            }
            other => panic!("{other}"),
        }
    }

    /// What it can do.
    fn say_services(&mut self) {
        let is_old = self.kind.is_old();
        let how = self.how.clone();
        if let Some(services) = how.services {
            return self.say_news(if is_old { 0x8000 } else { 1 }, &services);
        }
        let services: &[u32] = match is_old {
            true => &[0x11],
            false => &[0x1D, 0x25, 0x41, 0x5C],
        };
        let mut bits = vec![0; if is_old { 16 } else { 32 }];
        for one in services {
            bits[*one as usize / 4] |= 1 << (one % 4);
        }
        let antennas = match self.kind {
            Kind::Old => 3,
            Kind::Small10 | Kind::Small11 | Kind::OldSmall => 1,
            _ => 2,
        };
        // Both bands, or only the first one.
        let bands = if how.has_only_two { 0b10 } else { 0b11 };
        let (faster, fastest) = (0x185B, 0x3380_1832);
        // For the whole world.
        let rules = how.rules.unwrap_or(0x6C);
        let limits = [rules, 0, 0, 0, 0, 2312, 2732, 4920, 6100];
        // Some for each network, some for each station, and some that is always the same.
        let wanted = how.wanted.unwrap_or(match is_old {
            true => vec![[1, 100, 1 << 2, 5], [5, 4096, 0, 3]],
            false => vec![[1, 1002, 1 << 0, 9], [2, 200, 1 << 1, 9], [3, 65536, 0, 2]],
        });
        let count = wanted.len() as u32;
        if is_old {
            let mut all = vec![1, 2, bands, 3];
            all.extend(bits);
            all.extend([antennas, faster, fastest, 0xFFFA, 0, 63]);
            all.extend(limits);
            all.extend([0, 0, count]);
            all.extend(wanted.iter().flatten());
            self.say_news(0x8000, &bytes(&all));
            return;
        }
        let mut all = vec![7, 0x0100_0000, 53, 0x5F41_4351, 0x4C4D, 0, 0];
        let switch = u32::from(how.has_switch) << 1;
        all.extend([bands, 3, antennas, faster, fastest, 0xFFFA, 0, 63]);
        all.extend([switch, 0, 1024, count, 0, 0]);
        let wanted = wanted.iter().flat_map(|one| part(0x22, &bytes(one)));
        let parts = [
            part(0x20, &bytes(&all)),
            part(0x21, &bytes(&limits)),
            part(0x10, &bytes(&bits)),
            part(0x12, &wanted.collect::<Vec<_>>()),
        ];
        self.say_news(1, &parts.concat());
    }

    fn order(&mut self, number: u32, body: &[u8]) {
        let order = Order::read(self.kind, number, body);
        self.program.orders.push(order.clone());
        let is_mute = self.how.is_mute.is_some_and(|is_mute| is_mute(&order));
        let program = &mut self.program;
        assert_eq!(program.is_ready, !matches!(order, Order::Init { .. }));
        match order {
            Order::Init {
                lent,
                puts_in_order,
            } => {
                program.is_ready = true;
                assert_eq!(puts_in_order, self.kind.puts_in_order());
                let mut last = 0;
                for [_, address, size] in lent {
                    assert!(address % 4 == 0 && address >= last);
                    assert!(
                        self.load(address, size as usize)
                            .iter()
                            .all(|&one| one == 0)
                    );
                    last = address + size;
                }
                if is_mute {
                    return;
                }
                let mac = [&OWN[..], &[0, 0], &[0; 4]].concat();
                match self.kind.dialect() {
                    Dialect::Tagged => {
                        self.say_news(2, &part(0x23, &[&[0; 24][..], &mac].concat()));
                    }
                    Dialect::Plain => self.say_news(0x8001, &[&[0; 8][..], &mac].concat()),
                }
            }
            Order::OwnAddress(mac) => assert_eq!(mac, OWN),
            Order::SetCard(which, value) => {
                assert!(value < 256);
                if (which, value) == (0x2E, 1) && self.kind.dialect() == Dialect::Tagged {
                    let state = if self.how.is_off { 1 } else { 2 };
                    self.say_news(0x1_E004, &part(0xE7, &bytes(&[16, 0, state])));
                }
            }
            Order::SetOwn(..) | Order::SavePower(_) | Order::SavePowerHow(..) => {
                assert!(program.interface.is_some());
            }
            Order::KeepQuiet => assert!(program.interface.is_some()),
            Order::Rules(_) | Order::Channels(_) => {}
            Order::Create(mac) => {
                assert_eq!((mac, program.interface.replace(mac)), (OWN, None));
            }
            Order::Delete => {
                assert!(program.interface.take().is_some());
            }
            Order::Echo(value) => {
                if !is_mute {
                    self.say_part((0x1_D001, 0x9001), 0x95, &value.to_le_bytes());
                }
            }
            Order::Start {
                is_again, channel, ..
            } => {
                assert!(program.interface.is_some());
                assert_eq!(program.place.is_some(), is_again);
                assert!(program.search.is_none(), "it is somewhere else");
                program.place = Some(channel);
                let state = u32::from(self.how.refuses);
                if !is_mute {
                    let body = bytes(&[0, 0, u32::from(is_again), state]);
                    self.say_part((0x5001, 0x9004), 0x28, &body);
                }
            }
            Order::CreatePeer(mac) => {
                assert!(program.place.is_some());
                assert_eq!(program.peer.replace(mac), None);
                if !is_mute {
                    let number = PEER.to_le_bytes();
                    let map = [&[3, 0][..], &number, &mac, &[0, 0]].concat();
                    self.say_frames(&map);
                    // It can know it with more than one.
                    let map = [&[3, 0, 12, 0][..], &mac, &[0, 0]].concat();
                    self.say_frames(&map);
                }
            }
            Order::SetPeer(mac, which, value) => {
                assert_eq!(program.peer, Some(mac));
                if which == 3 {
                    program.is_allowed = value == 1;
                }
            }
            Order::Enter(entered) => {
                assert_eq!(program.peer, Some(entered.mac));
                let place = program.place.unwrap();
                // What it is told of both has to be the same.
                let is_two = place.frequency < 3000;
                let is_one = match entered.mode {
                    0 => !is_two,
                    1 | 2 => is_two && place.mode >= 1,
                    other => u32::from(place.mode) >= other,
                };
                assert!(is_one, "{} in {place:?}", entered.mode);
                assert!(!entered.speeds.is_empty());
                assert!(entered.pause <= 16);
                program.entered = Some(entered);
            }
            Order::Up(number, mac) => {
                assert_eq!(program.peer, Some(mac));
                let entered = program.entered.as_ref().expect("nobody has come in");
                assert_eq!(entered.number, number);
                program.is_up = true;
            }
            Order::Down => {
                assert!(program.is_up);
                program.is_up = false;
            }
            Order::Waits(_) => assert!(program.peer.is_some()),
            Order::Install(key) => {
                assert_eq!(program.peer, Some(key.mac));
                let size = if key.cipher == 2 { 32 } else { 16 };
                let signature = if key.cipher == 2 { 8 } else { 0 };
                assert_eq!((key.data.len(), key.signatures), (size, [signature; 2]));
                assert!(key.cipher == 4 || key.flags == 1);
                let is_same = |one: &Installed| (one.number, one.flags) == (key.number, key.flags);
                program.keys.retain(|one| !is_same(one));
                program.keys.push(key);
                if !is_mute {
                    self.say_frames(&[0xB, 0, 11, 0, 0, 0, 0, 0]);
                }
            }
            Order::DeletePeer(mac) => {
                assert_eq!(program.peer.take(), Some(mac));
                assert!(!program.is_up, "it is still in");
                program.entered = None;
                program.is_allowed = false;
                program.keys.clear();
                if !is_mute {
                    self.say_frames(&[4, 0, 12, 0]);
                    self.say_frames(&[4, 0, PEER as u8, 0]);
                    if self.kind.dialect() == Dialect::Tagged {
                        let body = [&[0; 4][..], &mac, &[0, 0]].concat();
                        self.say_news(0x6007, &part(0xE1, &body));
                    }
                }
            }
            Order::Stop => {
                assert!(program.peer.is_none(), "there is still somebody");
                assert!(program.place.take().is_some());
                if !is_mute {
                    self.say_part((0x5002, 0x9007), 0x29, &[0; 4]);
                }
            }
            Order::Search(search) => {
                assert!(program.interface.is_some());
                let number = search.number;
                assert!(program.search.replace(search).is_none(), "there is one");
                if !is_mute {
                    self.say_search(1, number, 0);
                    self.say_search(4, number, 2412);
                }
            }
            Order::StopSearch(number) => {
                if !is_mute && let Some(search) = self.program.search.take() {
                    assert_eq!(search.number, number);
                    self.say_search(2, number, 0);
                }
            }
        }
    }

    pub fn say_search(&mut self, what: u32, number: u32, frequency: u32) {
        let body = bytes(&[what, 0, frequency, 0xA001, number, 0]);
        self.say_part((0x3001, 0x9000), 0x24, &body);
    }

    pub fn finish_search(&mut self) {
        let search = self.program.search.take().expect("there is none");
        self.say_search(2, search.number, 0);
    }

    /// What is told to the part of the frames. More of it than what is said can be read at once.
    fn obey_frames(&mut self, body: &[u8], size: usize) {
        match body[0] {
            0 => {
                assert_eq!((size, body), (4, &[0; 4][..]));
                let is_same = if self.kind.is_old() { 2 } else { 3 };
                // The oldest of its files is of before.
                let usual = if self.kind == Kind::New21 { 2 } else { is_same };
                let major = self.how.major.unwrap_or(usual);
                self.program.has_said_version = true;
                self.say_frames(&[0, 1, major, 0]);
            }
            2 => {
                assert!(self.program.has_said_version);
                assert_eq!((size, body.len(), &body[1..4]), (40, 40, &[1, 0, 0][..]));
                let numbers: Vec<u16> = (12..40).step_by(2).map(|at| half(body, at)).collect();
                assert_eq!(numbers[..3], [512, 2048, 0xFFFF]);
                assert_eq!(numbers[4..], [59, 75, 21, 31, 3, 20, 6, 10, 1, 2]);
                let filled = word(body, 4);
                // It is already full.
                assert_eq!(word(&self.load(filled, 4), 0), numbers[3].into());
                self.program.ring = Ring {
                    start: word(body, 8),
                    count: 512,
                    filled,
                    turn: 0,
                };
            }
            5 => {
                assert_eq!((size, body), (3, &[5, 64, 3][..]));
                self.program.goes_together = true;
            }
            1 => self.send(body, size),
            7 => self.send_old(body, size),
            other => panic!("{other}"),
        }
    }

    fn has_program(&self, number: u16) {
        assert!(self.program.goes_together && self.program.place.is_some());
        assert!(self.program.peer.is_some());
        assert!(!self.program.busy.contains(&number), "it still has it");
    }

    fn major(&self) -> u8 {
        let new = if self.kind.is_old() || self.kind == Kind::New21 {
            2
        } else {
            3
        };
        self.how.major.unwrap_or(new)
    }

    fn send(&mut self, body: &[u8], size: usize) {
        const HAS_HEADER: u8 = 1 << 0;
        const WITHOUT_ENCRYPTION: u8 = 1 << 2;
        let (how, about) = (body[1], half(body, 2));
        let (length, number) = (usize::from(half(body, 4)), half(body, 6));
        let pieces = word(body, 8);
        assert_eq!(word(body, 12), 0xFFFF);
        assert_eq!(size, body.len());
        assert_eq!(size, 16 + length.min(50).next_multiple_of(4));
        assert_eq!(how & !(0b111 << 5 | WITHOUT_ENCRYPTION), HAS_HEADER);
        assert_eq!(about >> 11, 1);
        assert_eq!(about & 0x3F, 0);
        self.has_program(number);
        let priority = (about >> 6 & 0x1F) as u8;
        let is_encrypted = how & WITHOUT_ENCRYPTION == 0;
        let frame = match how >> 5 {
            1 => {
                let pieces = words(&self.load(pieces, 16));
                assert_eq!(pieces[1..], [length as u32, 0, 0]);
                let frame = self.load(pieces[0], length);
                assert_eq!(
                    frame[..size.min(length).min(50)],
                    body[16..][..length.min(50)]
                );
                self.finish_data(frame, priority, is_encrypted)
            }
            3 => {
                assert!(self.major() >= 3 && priority == 17);
                let frame = self.load(pieces, length);
                assert_eq!(frame[..length.min(50)], body[16..][..length.min(50)]);
                self.finish_other(frame, is_encrypted)
            }
            kind => panic!("{kind}"),
        };
        self.program.sent.push(Sent {
            frame,
            is_protected: is_encrypted,
            priority,
        });
        self.program.busy.insert(number);
        if !self.how.holds {
            self.release(&[number]);
        }
    }

    /// Says that some have gone out.
    pub fn release(&mut self, numbers: &[u16]) {
        let mut body = vec![7, 0, numbers.len() as u8, 0];
        for number in numbers {
            assert!(self.program.busy.remove(number));
            body.extend(number.to_le_bytes());
        }
        // They go in groups of four bytes.
        body.resize(body.len().next_multiple_of(4), 0xFF);
        self.say_frames(&body);
    }

    /// Data, to which it puts what the standard wants.
    fn finish_data(&self, mut frame: Vec<u8>, priority: u8, is_encrypted: bool) -> Vec<u8> {
        assert_eq!(frame[0] & 0x8C, 0x08, "it puts its priority on its own");
        assert_eq!(is_encrypted, frame[1] & 0x40 != 0);
        if is_encrypted {
            let mut keys = self.program.keys.iter();
            let key = keys.find(|one| one.flags == 0).expect("there is no key");
            assert_eq!((key.number, key.cipher), (0, 4));
        }
        if let Some(entered) = &self.program.entered
            && entered.flags & 1 << 1 != 0
        {
            assert!(priority < 8 || priority == 16);
            let priority = if priority == 16 { 0 } else { priority };
            frame[0] |= 0x80;
            frame.splice(24..24, [priority, 0]);
        }
        frame
    }

    /// Something else. If it has to encrypt it, there has to be room for that.
    fn finish_other(&self, mut frame: Vec<u8>, is_encrypted: bool) -> Vec<u8> {
        assert_eq!(frame[0] >> 2 & 3, 0);
        if frame[1] & 0x40 == 0 {
            assert!(!is_encrypted);
            return frame;
        }
        let own = self.program.keys.iter().find(|one| one.flags == 0);
        let own = own.expect("there is no key");
        if self.kind.protects() {
            assert!(is_encrypted);
            assert_eq!((frame[26], frame[27]), (0, 1 << 5));
            assert!(frame.ends_with(&[0; 8]));
            frame.truncate(frame.len() - 8);
            frame.drain(24..32);
        } else {
            assert!(!is_encrypted, "it does not know how to");
            let key = own.data[..].try_into().unwrap();
            ccmp::open(&key, &mut frame).expect("it is badly encrypted");
        }
        frame
    }

    /// The way in which the first ones take what is not data.
    fn send_old(&mut self, body: &[u8], size: usize) {
        assert!(self.major() < 3);
        assert_eq!((size, body.len(), &body[1..4]), (56, 56, &[0, 0, 0][..]));
        let (number, length) = (word(body, 8), word(body, 12) as usize);
        assert_eq!(word(body, 16), 0);
        self.has_program(number as u16);
        let frame = self.load(word(body, 4), length);
        let start = length.min(32);
        assert_eq!(body[20..20 + start], frame[..start]);
        let is_encrypted = frame[1] & 0x40 != 0 && self.kind.protects();
        let frame = self.finish_other(frame, is_encrypted);
        let is_protected = body[21] & 0x40 != 0;
        self.program.sent.push(Sent {
            frame,
            is_protected,
            priority: 17,
        });
        let what = if self.kind.is_old() { 0x13 } else { 0xE };
        let body = [&[what, 0, 0, 0][..], &number.to_le_bytes(), &[0; 4]].concat();
        self.say_frames(&body);
    }

    /// Something has come from the air.
    pub fn hear(&mut self, air: &Air) {
        if air.frame[0] >> 2 & 3 == 2 {
            self.hear_data(air);
        } else {
            self.hear_other(air);
        }
    }

    fn hear_other(&mut self, air: &Air) {
        let mut frame = air.frame.clone();
        if let Some((_, key, number)) = air.encryption {
            assert_ne!(frame[1] & 0x40, 0);
            if self.kind.protects() {
                frame.splice(24..24, ccmp::start(key, number));
                frame.extend([0xEE; 8]);
            } else {
                let own = self.program.keys.iter().find(|one| one.flags == 0);
                let own = own.unwrap().data[..].try_into().unwrap();
                ccmp::close(&own, number, &mut frame).unwrap();
            }
        }
        // While it searches it is in another place, and it is said by the beacon.
        let channel = self.channel(&frame);
        self.say_other(channel, air.signal.into(), 0, &frame);
    }

    pub fn say_other(&mut self, channel: u32, signal: u32, state: u32, frame: &[u8]) {
        let about = [channel, signal, 60, 0, frame.len() as u32, state];
        match self.kind.dialect() {
            Dialect::Tagged => {
                let about = [&about[..], &[0; 4]].concat();
                let mut padded = frame.to_vec();
                padded.resize(padded.len().next_multiple_of(4), 0);
                let parts = [part(0x2C, &bytes(&about)), part(0x11, &padded)];
                self.say_news(0x7001, &parts.concat());
            }
            Dialect::Plain => {
                let body = [&bytes(&about), frame].concat();
                self.say_news(0x900B, &body);
            }
        }
    }

    fn channel(&self, _: &[u8]) -> u32 {
        let frequency = self.program.place.map_or(5180, |one| one.frequency);
        match frequency {
            2484 => 14,
            0..3000 => (frequency - 2407) / 5,
            _ => (frequency - 5000) / 5,
        }
    }

    /// The next place for what comes.
    pub fn take_place(&mut self) -> u32 {
        let filled = word(&self.load(self.program.ring.filled, 4), 0);
        let ring = &mut self.program.ring;
        assert_ne!(ring.turn, filled, "there is no place for it");
        let note = ring.start + ring.turn * 4;
        ring.turn = (ring.turn + 1) % ring.count;
        let place = word(&self.load(note, 4), 0);
        assert_eq!(
            word(&self.load(place + 4, 4), 0),
            0,
            "it had not been cleaned"
        );
        assert_eq!((place - START) % 4, 0);
        place
    }

    fn hear_data(&mut self, air: &Air) {
        const IS_DONE: u32 = 1 << 31;
        let size = if air.frame[0] & 0x80 != 0 { 26 } else { 24 };
        let (header, body) = air.frame.split_at(size);
        let mut start = header.to_vec();
        if !air.more.is_empty() {
            start[24] |= 0x80;
        }
        start.resize(size.next_multiple_of(4), 0xEE);
        let kind = match air.encryption {
            Some((kind, key, number)) => {
                let mut own = ccmp::start(key, number);
                if kind == TKIP {
                    (own[0], own[1], own[2]) = (own[1], 0xEE, own[0]);
                }
                start.extend(own);
                kind
            }
            None => NOTHING,
        };
        let whom = |at: usize| -> Mac { header[at..at + 6].try_into().unwrap() };
        let mut all = vec![(whom(4), whom(16), body.to_vec())];
        all.extend(air.more.iter().cloned());
        let is_together = !air.more.is_empty();
        if is_together {
            // The start of the first one goes as it was.
            start.extend(all[0].0);
            start.extend(all[0].1);
        } else {
            start.extend([0xAA, 0xAA, 3, 0, 0, 0]);
        }
        start.resize(64, 0xEE);
        let last = all.len() - 1;
        let mut places = Vec::new();
        for (at, (to, from, body)) in all.iter().enumerate() {
            let place = self.take_place();
            let mut about = vec![0xEE; 300];
            // In 802.11, and without its priority.
            let mut frame = header[..24].to_vec();
            frame[0] &= !0x80;
            frame[4..10].copy_from_slice(to);
            frame[16..22].copy_from_slice(from);
            frame.extend(body);
            let mut set = |at: usize, value: u32| {
                about[at..at + 4].copy_from_slice(&value.to_le_bytes());
            };
            set(4, IS_DONE | air.about | 0b11);
            set(8, 0);
            set(12, PEER.into());
            set(24, frame.len() as u32);
            set(32, 1 << 8);
            let state = u32::from(at == 0) << 14 | u32::from(at == last) << 15;
            set(56, state);
            set(100, u32::from(air.signal) | 0xEEEE_EE00);
            set(12, u32::from(PEER) | kind << 28);
            about[236..].copy_from_slice(&start);
            self.save(place, &about);
            self.save(place + 300, &frame);
            places.push((place, frame.len()));
        }
        let priority = if size == 26 { header[24] & 0xF } else { 16 };
        self.say_heard(&places, priority);
    }

    /// Says where some are, if it is the program who puts them in order, or how many there are.
    pub fn say_heard(&mut self, places: &[(u32, usize)], priority: u8) {
        if self.kind.puts_in_order() {
            let count = places.len() as u8;
            let mut body = vec![0x12, priority, PEER as u8, 0, 0, 0, count, 0];
            for (place, size) in places {
                body.extend(place.to_le_bytes());
                body.extend((*size as u16).to_le_bytes());
                body.extend([0xEE, 0xEE]);
            }
            return self.say_frames(&body);
        }
        // Seven of its own bytes, which make eight.
        let mut body = vec![1, priority, PEER as u8, 0, 0, 0, 0, 1];
        body.extend([0xEE; 36]);
        body.extend([7, 0, 0xEE, 0xEE]);
        body.extend([0xEE; 8]);
        // One, which is right.
        body.extend([1, 1, 0xEE, 0xEE]);
        self.say_frames(&body);
    }

    pub fn is_working(&self) -> bool {
        self.stage == Stage::Program && self.program.kind.is_some()
    }
}
