//! The program that has been loaded in the made-up chip: what it wants to be told and in what order, the
//! air, and what it says.

use super::orders::{Channel, Entered, Installed, Order, Search, part, parts};
use super::rings::{Name, Pointer, Ring};
use super::{Fake, INSIDE, Kind, OWN, bytes, half, word, words};
use std::collections::{HashMap, HashSet, VecDeque};
use wifi::Mac;
use wifi_card::ccmp;

/// The conversations.
const FRAMES: u8 = 1;
const ORDERS: u8 = 2;
/// The size of the pieces in which it counts the room for the orders.
const CREDIT: usize = 1792;
/// The number with which it knows the network, the place of its address and the sum of it.
const PEER: u16 = 11;
const PLACE: u32 = 0x4A5;
const SUM: u32 = 0xB;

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
    /// What else has gone wrong with it.
    pub about: u32,
    /// Others that come inside the same one: for whom, from whom, and what.
    pub more: Vec<(Mac, Mac, Vec<u8>)>,
    /// It comes through the way of those of which nothing is noted.
    pub is_refused: bool,
}

impl Air {
    pub fn new(frame: &[u8]) -> Self {
        Self {
            frame: frame.into(),
            signal: 60,
            encryption: None,
            about: 0,
            more: Vec::new(),
            is_refused: false,
        }
    }
}

pub const CCMP: u32 = 6;
pub const TKIP: u32 = 4;

/// How it behaves, which stays when it is restarted.
#[derive(Default, Clone)]
pub struct How {
    /// It does not say that the frames have gone out.
    pub holds: bool,
    /// It does not answer to these.
    pub is_mute: Option<fn(&Order) -> bool>,
    /// It cannot go to any channel, or it does not want the keys.
    pub refuses: bool,
    pub refuses_keys: bool,
    /// The memory that it wants, if it is not the usual.
    pub wanted: Option<Vec<u32>>,
    /// The questions of the start to which it does not answer, or says that no.
    pub is_silent_to: Option<u16>,
    pub says_no_to: Option<u16>,
    pub major: Option<u8>,
    /// The rules of its country: from, to, power and what else.
    pub rules: Option<Vec<[u32; 4]>>,
    pub says_no_rules: bool,
    /// It says what it can do in another way.
    pub services: Option<Vec<u8>>,
    pub has_only_two: bool,
    /// It says of the network only its number.
    pub says_little: bool,
    /// It says that it gives back what it does not.
    pub lies: bool,
    /// Another address.
    pub mac: Option<Mac>,
    /// Where it says that its memory is, and how much there is, if it is not the usual.
    pub inside: Option<Option<[u64; 2]>>,
    /// It does not look at the tables of the places, and gives back the numbers as they are.
    pub reads_no_tables: bool,
}

/// What it has noted of the frames of a priority.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Queue {
    pub place: u32,
    pub size: u32,
    pub first: u32,
    /// It looks at the number of the encryption.
    pub checks: bool,
    /// It no longer works, and which of its four parts have been forgotten.
    is_over: bool,
    forgotten: u32,
}

#[derive(Default)]
pub struct Program {
    /// How far it has gone in what is agreed at the start.
    pub agreed: Vec<u16>,
    given: HashMap<u8, Vec<u8>>,
    has_asked: bool,
    /// The registers that are copied.
    pub seen: Vec<u32>,
    pub is_working: bool,

    pub orders: Vec<Order>,
    credits: u32,
    connected: u32,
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
    pub queues: HashMap<u32, Queue>,
    /// The memory where it notes which frames go together.
    links: Vec<u32>,
    lent_links: HashSet<u32>,
    /// The number with which each one goes.
    link_numbers: HashMap<u32, u32>,
    has_asked_radios: bool,
    /// For which radios it has been told how the frames are wanted.
    wanted: HashSet<u32>,
    /// The places that it has been given for what comes, as they are given.
    places: VecDeque<[u32; 2]>,
    /// The frames of which it has not said that they have gone out.
    pub busy: Vec<[u32; 2]>,
    pub sent: Vec<Sent>,
    count: u64,
    /// What it has to say, and through which engine.
    pub out: VecDeque<(u32, Vec<u8>)>,
}

/// The start of what it says.
fn message(whose: u8, flags: u8, end: u8, body: &[u8]) -> Vec<u8> {
    let [low, high] = (body.len() as u16).to_le_bytes();
    let mut message = vec![whose, flags, low, high, end, 0, 0, 0];
    message.extend(body);
    message
}

/// A part of what is said at the start.
fn piece(kind: u8, body: &[u8]) -> Vec<u8> {
    [&[kind][..], &(body.len() as u16).to_le_bytes(), body].concat()
}

/// In the order in which they have to be asked: that it be told, which computer it is, the memory, which
/// card it is, the board, the second program, the notes, how it is talked to, and that it begins.
const RADIOS: u16 = 0x57;
const TELL: u16 = 0x20;
const COMPUTER: u16 = 0x34;
const LENT: u16 = 0x36;
const CARD: u16 = 0x24;
const BOARD: u16 = 0x25;
const SECOND: u16 = 0x3C;
const NOTES: u16 = 0x2F;
const SETTINGS: u16 = 0x23;
const MODE: u16 = 0x22;

/// The first part: before there are rings.
impl Fake {
    pub(super) fn greet(&mut self) {
        self.say_through_bus(2, &bytes(&[2, 0, 0, 0, 0]));
    }

    fn say_through_bus(&mut self, kind: u32, body: &[u8]) {
        let start = [1, kind, 7, 0x10, 0, body.len() as u32, 1, 0x4000];
        let mut whole = [bytes(&start), body.to_vec()].concat();
        whole.resize(whole.len().next_multiple_of(4), 0);
        self.start.says.push_back(whole);
    }

    /// Something of the service of the start.
    pub fn say_start(&mut self, kind: u8, turn: u16, what: u16, body: &[u8]) {
        let mut all = vec![kind];
        for half in [turn, what, body.len() as u16] {
            all.extend(half.to_le_bytes());
        }
        all.extend(body);
        self.say_through_bus(1, &all);
    }

    pub(super) fn hear_message(&mut self, heard: &[u8]) {
        let start = words(&heard[..32]);
        assert_eq!((start[0], start[2], start[4]), (1, 1, 0));
        let size = start[5] as usize;
        assert_eq!(heard.len(), 32 + size.next_multiple_of(4));
        let body = &heard[32..32 + size];
        match start[1] {
            2 => {
                assert_eq!(word(body, 0), 2);
                // Another service first, and then the one that is wanted.
                self.say_through_bus(4, &bytes(&[4, 0x0F, 1, 7, 3]));
                self.say_through_bus(4, &bytes(&[4, 0x45, 0x101, 7, 0x22]));
            }
            1 => {
                assert_eq!((start[6], start[7]), (7, 0x22));
                self.asked_for(body);
            }
            other => panic!("{other}"),
        }
    }

    fn asked_for(&mut self, message: &[u8]) {
        assert_eq!(message[0], 0);
        let [turn, what, size] = [1, 3, 5].map(|at| half(message, at));
        assert_eq!(message.len(), 7 + usize::from(size));
        let mut all = HashMap::new();
        let mut rest = &message[7..];
        while !rest.is_empty() {
            let size = usize::from(half(rest, 1));
            all.insert(rest[0], rest[3..3 + size].to_vec());
            rest = &rest[3 + size..];
        }
        if what == RADIOS {
            assert!(self.kind == Kind::Last && all.is_empty());
            assert!(self.program.agreed.is_empty());
            self.program.has_asked_radios = true;
        }
        if self.how.is_silent_to == Some(what) {
            return;
        }
        let says_no = self.how.says_no_to == Some(what);
        let result = if says_no {
            None
        } else {
            self.agree(what, &all)
        };
        let (how, more) = match result {
            Some(more) => ([0; 4], more),
            None => ([1, 0, 3, 0], Vec::new()),
        };
        let body = [piece(2, &how), more].concat();
        self.say_start(2, turn, what, &body);
        if !says_no {
            self.go_on_from(what, how == [0; 4]);
        }
    }

    /// What it answers, or `None` if it does not want to.
    fn agree(&mut self, what: u16, all: &HashMap<u8, Vec<u8>>) -> Option<Vec<u8>> {
        if what == RADIOS {
            return Some(piece(0x10, &[1]));
        }
        let is_last = self.kind == Kind::Last;
        assert_eq!(self.program.has_asked_radios, is_last);
        let agreed = &mut self.program.agreed;
        let expected = match what {
            TELL => None,
            COMPUTER => Some(TELL),
            LENT => Some(COMPUTER),
            CARD => Some(LENT),
            BOARD => Some(CARD),
            SECOND => Some(BOARD),
            NOTES => Some(SECOND),
            SETTINGS => Some(NOTES),
            MODE => Some(SETTINGS),
            _ => panic!("{what:x}"),
        };
        if what != MODE || all[&1] == [0; 4] {
            assert!(
                agreed.last() == expected.as_ref() || agreed.last() == Some(&what),
                "{what:x} after {agreed:x?}"
            );
        }
        if agreed.last() != Some(&what) {
            agreed.push(what);
        }
        match what {
            // That there is memory to give, that it has been given, and that it has finished.
            TELL => {
                for one in [0x16, 0x17, 0x18] {
                    assert_eq!(all[&one], [1]);
                }
            }
            COMPUTER => {
                assert_eq!(all[&0x10], [1, 0, 0, 0]);
                assert_eq!(all[&0x13], [if is_last { 0x0E } else { 0x1E }]);
                let knows = all.get(&0x27).map(|one| words(one));
                assert_eq!(knows, is_last.then(|| vec![0x18, 0]));
            }
            LENT => return self.lend(&all[&1]).then(Vec::new),
            CARD => {
                assert!(all.is_empty());
                let chip = piece(0x10, &bytes(&[self.files.chip, 0]));
                let mut said = [chip, piece(0x11, &bytes(&[self.files.number]))].concat();
                let usual = Some([INSIDE.into(), 0x8_0000]);
                if let Some(inside) = self.how.inside.unwrap_or(usual)
                    && is_last
                {
                    let all = [inside[0], inside[1], 0, 0, 0, 0, 0, 0];
                    let all: Vec<u8> = all.iter().flat_map(|one| one.to_le_bytes()).collect();
                    said.extend(piece(0x1C, &all));
                }
                return Some(said);
            }
            BOARD => self.give_board(all),
            SECOND => {
                let place = &all[&1];
                assert_eq!((place.len(), word(place, 4)), (8, 0));
                let (place, size) = (word(place, 0), word(&all[&2], 0) as usize);
                assert_eq!(place % 0x1_0000, 0);
                assert!(self.load(place, size) == self.files.second);
                assert!(self.program.given[&0] == self.files.board);
                if let Some(rules) = self.program.given.get(&4) {
                    assert!(*rules == self.files.rules);
                }
            }
            NOTES => assert_eq!(all[&0x10], [1]),
            SETTINGS => {
                assert_eq!((all[&0x11][0], all[&0x11].len()), (9, 1 + 9 * 20));
                assert_eq!((all[&0x12][0], all[&0x12].len()), (14, 1 + 14 * 12));
                let ways: Vec<Vec<u32>> = all[&0x12][1..].chunks(12).map(words).collect();
                // Those that are used here.
                for way in [
                    [1, 2, 0],
                    [1, 1, 2],
                    [0x100, 2, 3],
                    [0x100, 1, 2],
                    [0x300, 2, 4],
                    [0x300, 1, 1],
                ] {
                    assert!(ways.iter().any(|one| *one == way), "{way:x?}");
                }
                let (usual, other) = if is_last { (0x17, 0x14) } else { (0x14, 0x17) };
                assert!(!all.contains_key(&other));
                let seen = &all[&usual];
                assert!(usize::from(seen[0]) <= 36);
                self.program.seen = words(&seen[1..]);
                assert_eq!(self.program.seen.len(), usize::from(seen[0]));
                assert!(super::are_different(&self.program.seen));
            }
            _ => {
                assert_eq!(what, MODE);
                self.program.is_working = all[&1] == [0; 4];
                assert!(self.program.is_working || all[&1] == [4, 0, 0, 0]);
            }
        }
        Some(Vec::new())
    }

    fn go_on_from(&mut self, what: u16, is_right: bool) {
        match what {
            COMPUTER => {
                // First all of it together, and if there is not so much, in pieces.
                let wanted = self.how.wanted.clone().unwrap_or(vec![8_454_144]);
                self.want(&wanted);
            }
            LENT if is_right => self.say_start(4, 0, 0x37, &[]),
            LENT => self.want(&[0x20_0000, 0x20_0000, 0x10_0000, 0x8_0000, 0x1_C000]),
            SECOND => self.say_start(4, 0, 0x38, &[]),
            MODE if self.program.is_working => {
                let [low, high] = (CREDIT as u16).to_le_bytes();
                self.say(2, 0, &[1, 0, 2, 0, low, high, 9, 0]);
            }
            _ => {}
        }
    }

    fn want(&mut self, wanted: &[u32]) {
        let mut body = vec![wanted.len() as u8];
        for (at, size) in wanted.iter().enumerate() {
            body.extend(bytes(&[*size, at as u32 + 1]));
            // It would like it somewhere, but that does not matter here.
            body.push(1);
            body.extend([0; 13]);
        }
        self.say_start(4, 0, 0x35, &piece(1, &body));
        self.program.has_asked = true;
        self.program.given.insert(0xFF, bytes(wanted));
    }

    fn lend(&mut self, body: &[u8]) -> bool {
        assert!(self.program.has_asked);
        if body == [0] {
            return false;
        }
        let wanted = words(&self.program.given[&0xFF]);
        assert_eq!(body.len(), 1 + wanted.len() * 17);
        assert_eq!(usize::from(body[0]), wanted.len());
        let mut taken: Vec<[u32; 2]> = Vec::new();
        for (at, (one, size)) in body[1..].chunks(17).zip(wanted).enumerate() {
            let place = word(one, 0);
            assert_eq!(
                (word(one, 4), word(one, 8), word(one, 12), one[16]),
                (0, size, at as u32 + 1, 0)
            );
            assert_eq!(place % size.next_power_of_two(), 0);
            assert!(self.load(place, size as usize).iter().all(|&one| one == 0));
            assert!(
                taken
                    .iter()
                    .all(|other| place + size <= other[0] || other[1] <= place)
            );
            taken.push([place, place + size]);
        }
        true
    }

    /// The board and the rules of the countries, in pieces.
    fn give_board(&mut self, all: &HashMap<u8, Vec<u8>>) {
        assert_eq!(
            (&all[&1][..], &all[&0x10][..]),
            (&[1][..], &bytes(&[self.files.number])[..])
        );
        let kind = all[&0x15][0];
        let is_elf = self.files.board.starts_with(b"\x7FELF");
        assert!(kind == u8::from(is_elf) || kind == 4);
        let kind = if kind == 1 { 0 } else { kind };
        let (left, turn) = (word(&all[&0x11], 0) as usize, word(&all[&0x12], 0));
        let data = &all[&0x13];
        let data = &data[2..2 + usize::from(half(data, 0))];
        let given = self.program.given.entry(kind).or_default();
        if turn == 0 {
            given.clear();
        }
        assert_eq!(given.len(), turn as usize * 6144);
        given.extend(data);
        let is_last = all[&0x14] == [1];
        assert_eq!(is_last, left == data.len());
        assert!(is_last || data.len() == 6144);
    }

    /// It can start to use its rings.
    pub fn is_working(&self) -> bool {
        self.has_program() && self.program.is_working
    }
}

/// What goes through the engines.
impl Fake {
    pub fn say(&mut self, engine: u32, whose: u8, body: &[u8]) {
        self.program
            .out
            .push_back((engine, message(whose, 0, 0, body)));
    }

    /// Something about the orders.
    pub fn say_news(&mut self, number: u32, body: &[u8]) {
        let body = [&number.to_le_bytes(), body].concat();
        self.say(2, ORDERS, &body);
    }

    fn say_part(&mut self, number: u32, tag: u16, body: &[u8]) {
        self.say_news(number, &part(tag, body));
    }

    /// Something about the frames.
    pub fn say_frames(&mut self, body: &[u32]) {
        self.say(1, FRAMES, &bytes(body));
    }

    /// Puts what it has to say where there is room for it.
    pub(super) fn give(&mut self) {
        while let Some((engine, _)) = self.program.out.front() {
            let engine = *engine;
            let Some(place) = self.take(Name::EngineRoom(engine)) else {
                return;
            };
            assert_eq!(place[1], 0);
            let (_, data) = self.program.out.pop_front().unwrap();
            assert!(data.len() <= 2048);
            self.save(place[0], &data);
            let size = (data.len() as u32) << 16;
            assert!(self.put(Name::EngineIn(engine), &[size, 0, 0, 0]));
        }
    }

    /// The computer has put something in a ring, or has taken something.
    pub(super) fn ring(&mut self, name: Name) {
        match name {
            Name::EngineOut(engine) => {
                while let Some(element) = self.take(name) {
                    let size = element[1] >> 16;
                    assert!(element[1] & 0xFFFF == 0 && element[3] == 0);
                    let data = self.load(element[0], size as usize);
                    self.obey(engine, &data);
                }
            }
            Name::Idle => {
                while let Some(element) = self.take(name) {
                    let number = match self.kind {
                        Kind::Last => (0x4000 + self.program.links.len() as u32) << 3 << 12,
                        _ => 0,
                    };
                    assert_eq!((element[0] % 128, element[1]), (0, 1 << 8 | number));
                    self.program.links.push(element[0]);
                    self.program.link_numbers.insert(element[0], element[1]);
                }
                assert_eq!(self.program.links.len(), 8191);
                assert!(super::are_different(&self.program.links));
            }
            Name::GivenBack => {
                while let Some(element) = self.take(name) {
                    // Whose it is, and that it is one of these.
                    let number = self.program.link_numbers[&element[0]];
                    assert_eq!(element[1..], [number, 4 | 1 << 6, 0, 0, 0, 0, 0]);
                    assert!(self.program.lent_links.remove(&element[0]));
                    self.program.links.push(element[0]);
                }
            }
            Name::Out => {
                while let Some(element) = self.take(name) {
                    self.send(&element);
                }
            }
            Name::Orders => {
                while let Some(element) = self.take(name) {
                    self.arrange(&element);
                }
            }
            Name::EngineRoom(_) => self.give(),
            _ => {}
        }
    }

    fn obey(&mut self, engine: u32, data: &[u8]) {
        assert!(self.is_working());
        let (whose, flags, size) = (data[0], data[1], usize::from(half(data, 2)));
        assert_eq!(size + 8, data.len());
        let body = &data[8..];
        match engine {
            0 => {
                assert_eq!((whose, flags), (0, 0));
                self.connect(body);
            }
            3 => {
                assert_eq!(whose, ORDERS);
                assert_eq!(self.program.connected, 3, "before coming to an agreement");
                // It has to say when there is room again.
                assert_eq!(flags, 1);
                let cost = data.len().div_ceil(CREDIT) as u32;
                let left = self.program.credits.checked_sub(cost);
                self.program.credits = left.expect("there is no room for it");
                self.order(word(body, 0), &body[4..]);
                self.program.credits += cost;
                let about = [1, 4, 0, 0, ORDERS, cost as u8, 0, 0];
                let room = message(0, 1 << 1, about.len() as u8, &about);
                self.program.out.push_back((2, room));
            }
            4 => {
                assert_eq!((whose, flags), (FRAMES, 0));
                self.obey_frames(&words(body));
            }
            _ => panic!("nobody listens to {engine}"),
        }
    }

    fn connect(&mut self, body: &[u8]) {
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
                        self.program.credits = u32::from(flags >> 8);
                        assert_eq!(flags, 1 << 8);
                        ORDERS
                    }
                    _ => panic!("{service:x}"),
                };
                self.program.connected += 1;
                let [low, high] = service.to_le_bytes();
                self.say(2, 0, &[3, 0, low, high, 0, whose, 0, 8]);
            }
            5 => {
                assert_eq!(body[2..], [0; 10]);
                assert_eq!(self.program.connected, 2);
                self.program.connected = 3;
                self.say_services();
            }
            other => panic!("{other}"),
        }
    }

    /// What it can do.
    fn say_services(&mut self) {
        let how = self.how.clone();
        if let Some(services) = how.services {
            return self.say_news(1, &services);
        }
        let mut bits = [0; 32];
        // Those of the first part go with four bits in each number.
        bits[92 / 4] |= 1 << (92 % 4);
        let mut all = [0; 32];
        (all[9], all[13], all[14]) = (2, 5, 22);
        let first = [part(32, &bytes(&all)), part(16, &bytes(&bits))];
        self.say_news(1, &first.concat());
        // And the rest with 32, from 128 on.
        let mut more = [0; 5];
        more[0] = 128;
        for one in [155, 220] {
            more[1 + (one - 128) / 32] |= 1 << ((one - 128) % 32);
        }
        if self.kind == Kind::Last {
            // Those from 256 on go apart.
            let mut rest = [0; 6];
            for one in [281, 421] {
                rest[(one - 256) / 32] |= 1 << ((one - 256) % 32);
            }
            let parts = [part(559, &bytes(&more)), part(16, &bytes(&rest))];
            self.say_news(3, &parts.concat());
        } else {
            self.say_part(3, 559, &bytes(&more));
        }

        let radio = |way: u32, number: u32, bands: u32| {
            let mut all = [0; 58];
            (all[0], all[1], all[2], all[4]) = (way, number, number, bands);
            (all[7], all[8], all[12], all[13]) = (0x185B, 0x3380_1832, 0b11, 0b11);
            (all[15], all[16], all[20], all[21]) = (0x185B, 0x3380_1832, 0b11, 0b11);
            part(528, &bytes(&all))
        };
        let (ways, radios) = if how.has_only_two {
            (vec![part(529, &bytes(&[0, 1, 0]))], vec![radio(0, 0, 0b01)])
        } else {
            // One after the other, or both at the same time.
            (
                vec![part(529, &bytes(&[0, 1, 0])), part(529, &bytes(&[1, 3, 0]))],
                vec![radio(0, 0, 0b11), radio(1, 0, 0b10), radio(1, 1, 0b01)],
            )
        };
        let parts = [
            part(526, &[0; 40]),
            part(527, &bytes(&[ways.len() as u32, 0])),
            part(18, &ways.concat()),
            part(18, &radios.concat()),
        ];
        self.say_news(0x4009, &parts.concat());
        // The second way of saying who is there, in the last one.
        let mut last = [0; 12];
        last[7] = 0b01;
        self.say_news(0x4022, &part(820, &bytes(&last)));
    }

    fn say_rules(&mut self) {
        if self.how.says_no_rules {
            return;
        }
        const RADARS: u32 = 1 << 3;
        let rules = self.how.rules.clone().unwrap_or(vec![
            [2402, 2472, 30, 0],
            [5170, 5250, 23, 0],
            [5250, 5330, 23, RADARS],
            [5490, 5730, 23, RADARS],
            [5735, 5835, 30, 0],
        ]);
        let count = |is_two: bool| {
            let all = rules.iter().filter(|one| (one[0] < 3000) == is_two);
            all.count() as u32
        };
        let mut about = [0; 14];
        (about[2], about[12], about[13]) = (0x5355, count(true), count(false));
        let list = rules.iter().flat_map(|&[from, to, power, flags]| {
            part(608, &bytes(&[from | to << 16, 80 | power << 16, flags]))
        });
        let parts = [
            part(609, &bytes(&about)),
            part(18, &list.collect::<Vec<_>>()),
        ];
        self.say_news(0x3_A001, &parts.concat());
    }

    fn order(&mut self, number: u32, body: &[u8]) {
        let is_last = self.kind == Kind::Last;
        let order = Order::read(is_last, number, body);
        self.program.orders.push(order.clone());
        let is_mute = self.how.is_mute.is_some_and(|is_mute| is_mute(&order));
        let has_in = self.rings.contains_key(&Name::In(0));
        let program = &mut self.program;
        assert_eq!(program.is_ready, !matches!(order, Order::Init { .. }));
        match order {
            Order::Init { antennas } => {
                assert!(has_in, "it needs to know where the frames go");
                if is_last {
                    self.has_tables();
                }
                let program = &mut self.program;
                assert_eq!(antennas, 0b11);
                program.is_ready = true;
                if is_mute {
                    return;
                }
                self.say_rules();
                let mac = self.how.mac.unwrap_or(OWN);
                let body = [&[0; 24][..], &mac, &[0; 2], &[0; 20]].concat();
                self.say_part(2, 35, &body);
            }
            Order::UseBoth | Order::MindRadars | Order::GiveApart => {}
            Order::Maker(maker) => assert_eq!((maker, is_last), (0x02_1122, false)),
            Order::SetCard(_, value) => assert!(value < 256),
            Order::SetOwn(..) | Order::SavePower(_) | Order::SavePowerHow(..) => {
                assert!(program.interface.is_some());
            }
            Order::Channels(all) => assert!(!all.is_empty()),
            Order::Create(mac, antennas) => {
                assert_eq!((mac, program.interface.replace(mac)), (OWN, None));
                assert_eq!(antennas[0], [0, 2, 2]);
            }
            Order::Start {
                is_again, channel, ..
            } => {
                assert!(program.interface.is_some());
                assert_eq!(program.place.is_some(), is_again);
                // The last one wants to know first who is there.
                assert!(!is_last || program.peer.is_some() && program.queues.len() == 17);
                assert!(program.search.is_none(), "it is somewhere else");
                program.place = Some(channel);
                let state = u32::from(self.how.refuses);
                if !is_mute {
                    let body = bytes(&[0, 0, u32::from(is_again), state, 0, 0, 0, 0, 0]);
                    self.say_part(0x5001, 40, &body);
                }
            }
            Order::CreatePeer(mac) => {
                assert_eq!(program.place.is_some(), !is_last);
                assert_eq!(program.peer.replace(mac), None);
                if !is_mute {
                    let low = word(&mac, 0);
                    let high = u32::from(half(&mac, 4));
                    if self.how.says_little {
                        // As the first ones, which do not say where its address is.
                        self.say_frames(&[3 | u32::from(PEER) << 16, low, high]);
                        return;
                    }
                    if is_last {
                        self.say_frames(&[
                            0x2B | u32::from(PEER) << 16,
                            low,
                            high | 0xEEEE << 16,
                            PLACE | SUM << 16,
                        ]);
                        return;
                    }
                    self.say_frames(&[
                        0x1E | u32::from(PEER) << 16,
                        low,
                        high | PLACE << 16,
                        SUM,
                        0,
                        0,
                    ]);
                }
            }
            Order::SetPeer(mac, which, value) => {
                assert_eq!(program.peer, Some(mac));
                if which == 3 {
                    program.is_allowed = value == 1;
                }
                if which == 19 {
                    // It is shared out, and it goes to the first one.
                    assert_eq!(value, 0b11);
                }
            }
            Order::Queue {
                mac,
                priority,
                place,
                size,
            } => {
                assert_eq!(program.peer, Some(mac));
                self.note_queue(priority, place, size);
            }
            Order::Enter(entered) => {
                assert_eq!(program.peer, Some(entered.mac));
                assert_eq!(program.queues.len(), 17);
                let place = program.place.unwrap();
                // What it is told of both has to be the same.
                let is_two = place.frequency < 3000;
                let is_one = match entered.mode {
                    0 => !is_two,
                    1 | 2 => is_two && place.mode >= 1,
                    other => place.mode >= other,
                };
                assert!(is_one, "{} in {place:?}", entered.mode);
                assert!(!entered.speeds.is_empty());
                assert!(entered.pause <= 16);
                let mac = entered.mac;
                program.entered = Some(entered);
                if !is_mute {
                    let body = [&[0; 4][..], &mac, &[0, 0]].concat();
                    self.say_part(0x6006, 434, &body);
                }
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
                let mac = key.mac;
                let state = u32::from(self.how.refuses_keys);
                let end = bytes(&[key.number, key.flags, state]);
                program.keys.push(key);
                if !is_mute {
                    let body = [&[0; 4][..], &mac, &[0, 0], &end].concat();
                    self.say_part(0x5003, 42, &body);
                }
            }
            Order::DeletePeer(mac) => {
                assert_eq!(program.peer.take(), Some(mac));
                assert!(!program.is_up, "it is still in");
                assert!(program.queues.is_empty(), "it still notes its frames");
                assert!(!is_last || program.place.is_none(), "it is still there");
                program.entered = None;
                program.is_allowed = false;
                program.keys.clear();
                if !is_mute {
                    self.say_frames(&[0x1F | u32::from(PEER) << 16, 0, 0]);
                    let body = [&[0; 4][..], &mac, &[0, 0]].concat();
                    self.say_part(0x6007, 451, &body);
                }
            }
            Order::Stop => {
                assert!(is_last || program.peer.is_none(), "there is still somebody");
                assert!(!program.is_up);
                assert!(program.place.take().is_some());
                if !is_mute {
                    self.say_part(0x5002, 41, &[0; 4]);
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
            Order::Send {
                number,
                place,
                size,
                seen,
            } => {
                let frame = self.load(place, size as usize);
                assert_eq!(frame[..seen.len()], seen);
                assert!(self.program.peer.is_some());
                let is_busy = |one: &[u32; 2]| *one == [1, number];
                assert!(!self.program.busy.iter().any(is_busy), "it still has it");
                self.program.busy.push([1, number]);
                let is_protected = frame[1] & 0x40 != 0;
                let frame = self.finish_other(frame);
                self.program.sent.push(Sent {
                    frame,
                    is_protected,
                    priority: 17,
                });
                if !self.how.holds {
                    self.release([1, number]);
                }
            }
        }
    }

    pub fn say_search(&mut self, what: u32, number: u32, frequency: u32) {
        let body = bytes(&[what, 0, frequency, 1, number, 0, 0]);
        self.say_part(0x3001, 36, &body);
    }

    pub fn finish_search(&mut self) {
        let search = self.program.search.take().expect("there is none");
        self.say_search(2, search.number, 0);
    }

    /// The network has not been heard for a while.
    pub fn put_out(&mut self) {
        let mac = self.program.peer.unwrap();
        let body = [&mac[..], &[0, 0], &[0; 8]].concat();
        self.say_part(0x6001, 43, &body);
    }

    /// What is told to the part of the frames.
    fn obey_frames(&mut self, body: &[u32]) {
        match body[0] & 0xFF {
            0 => {
                match self.kind {
                    Kind::Last => assert_eq!(body, [0, 0x2_0405]),
                    _ => assert_eq!(body, [0]),
                }
                let major = u32::from(self.how.major.unwrap_or(3));
                self.program.has_said_version = true;
                self.say_frames(&[major << 16 | 57 << 8]);
            }
            0xB => {
                assert!(self.program.has_said_version);
                self.set_radio_ring(body);
            }
            0xC => self.set_wanted(body),
            other => panic!("{other}"),
        }
    }

    /// How the last one has to give the frames: what it says of them, and where.
    fn set_wanted(&mut self, body: &[u32]) {
        assert_eq!(self.kind, Kind::Last);
        let radio = body[0] >> 8 & 0xFF;
        assert!(self.rings.contains_key(&Name::RadioRoom(radio - 1)));
        // It is on, and it says where each thing goes.
        assert_eq!(body[0], 0xC | radio << 8 | 1 << 26 | 1 << 28);
        // The size of a place. Nothing of what is not data but for one, and all the data.
        assert_eq!(body[1..6], [2048, 0, 0, 1 << 24, 0b1001001 << 18]);
        // The frame, and what goes before and after it, without its start as it was in the air.
        let [whole, ..] = self.about();
        let places = [0xD, whole as u32 | 272 << 16, 144 << 16, 0];
        assert_eq!(body[6..10], places);
        assert_eq!(body[10..], [0; 7]);
        assert!(self.program.wanted.insert(radio), "it was told");
    }

    fn set_radio_ring(&mut self, body: &[u32]) {
        const WITHOUT_COUNT: u32 = 1 << 25;
        assert_eq!(body.len(), 13);
        let radio = body[0] >> 8 & 0xFF;
        let (name, entry) = match (body[0] >> 24, body[0] >> 16 & 0xFF) {
            (2, 5) if radio == 0 => (Name::Room, 2),
            (1, 0) if radio != 0 => (Name::RadioRoom(radio - 1), 2),
            (0, 7) if radio != 0 => (Name::RadioWrong(radio - 1), 8),
            other => panic!("{other:?} of {radio}"),
        };
        let is_out = !matches!(name, Name::RadioWrong(_));
        let has_no_count = matches!(name, Name::RadioRoom(_));
        assert_eq!(body[3] & WITHOUT_COUNT != 0, has_no_count);
        assert_eq!(body[3] >> 16 & 0xFF, entry);
        assert_eq!(
            [body[2], body[5], body[7], body[8], body[9], body[10]],
            [0; 6]
        );
        let (head, tail) = (body[4], body[6]);
        let ring = Ring {
            at: body[1],
            size: body[3] & 0xFFFF,
            entry,
            own: 0,
            says: Some(if is_out { tail } else { head }),
            pointer: Pointer::Memory(if is_out { head } else { tail }),
            is_out,
        };
        if name == Name::Room {
            // It is already full.
            assert_ne!(self.known(head), 0);
            self.rings.insert(name, ring);
        } else {
            self.add_ring(name, ring);
        }
    }

    /// It knows where the tables of the places are before it starts.
    fn has_tables(&self) {
        let start = self
            .how
            .inside
            .flatten()
            .map_or(INSIDE, |one| one[0] as u32);
        let order = |at: u32| self.register(0xA3_8000 + at);
        let keeper = |at: u32| self.register(0xA3_4000 + at);
        // Up to the bit 16 of the address, the table in 19..8 and the place in 8..0, in whole pages.
        let how = 0x10 | 19 << 8 | 8 << 13 | 1 << 18;
        assert_eq!([order(0x50), order(0x54)], [start, how | 0b11 << 19]);
        assert_eq!([keeper(0x40), keeper(0x44)], [start, how]);
        assert_eq!([keeper(0x90), keeper(0x94)], [0b1011, 0b1_0011_1010]);
    }

    /// What the tables say of a place. Nothing if there is none.
    fn convert(&self, number: u32) -> [u32; 2] {
        let start = self.register(0xA3_4040);
        let table = self.register(start + (number >> 9) * 4) << 12;
        if table == 0 || self.how.reads_no_tables {
            return [0; 2];
        }
        let place = table + (number & 0x1FF) * 8;
        [self.known(place), self.known(place + 4)]
    }

    fn last_has_everything(&self) {
        for name in [
            Name::Room,
            Name::RadioRoom(0),
            Name::RadioRoom(1),
            Name::RadioWrong(0),
            Name::Wrong,
            Name::Again,
            Name::Orders,
            Name::OrdersDone,
            Name::Released(0),
            Name::Released(3),
            Name::Idle,
            Name::GivenBack,
        ] {
            assert!(self.rings.contains_key(&name), "without {name:?}");
        }
        self.has_tables();
        let order = |at: u32| self.register(0xA3_8000 + at);
        assert_eq!(order(0) & 0b1100, 0b1100);
        let patience = [0xB08, 0xB0C, 0xB10, 0xB14].map(order);
        assert_eq!(patience, [100_000, 100_000, 100_000, 40_000]);
        assert_eq!([order(0xC), order(0x10)], [0x1111_1111; 2]);
        // What is wrong goes to the computer.
        assert_eq!(order(0xB7C) & 0xFF << 17, 0);
        assert_eq!(self.program.wanted.len(), 2);
        // The table of the priorities is written, and it can no longer be.
        let out = |at: u32| self.register(0xA4_4000 + at);
        assert!(out(0x20) & 1 << 23 == 0 && (0..6).any(|one| out(0x240 + one * 4) != 0));
        // As those of 802.11, looked for by the network and by who hears them, and only for it.
        assert_eq!(out(0x8C), 1 << 1 | 1 << 9 | 1 << 11 | 1 << 14);
    }

    fn has_everything(&self) {
        if self.kind == Kind::Last {
            return self.last_has_everything();
        }
        for name in [
            Name::Room,
            Name::RadioRoom(0),
            Name::RadioRoom(1),
            Name::RadioWrong(0),
            Name::RadioWrong(1),
            Name::Wrong,
            Name::Again,
            Name::Orders,
            Name::OrdersDone,
            Name::Released(0),
            Name::Released(3),
            Name::OutOrders,
            Name::OutOrdersDone,
            Name::Idle,
            Name::GivenBack,
        ] {
            assert!(self.rings.contains_key(&name), "without {name:?}");
        }
        // All of them go through the first one, and what is old is dropped.
        let order = |at: u32| self.register(0xA3_8000 + at);
        assert_eq!(order(0) & 0b1100, 0b1100);
        let (patience, first) = match self.kind {
            Kind::First => (0x50C, 0o1111_1111 << 8),
            _ => (0x5BC, 0x1111_1111),
        };
        for which in 0..4 {
            assert_eq!(order(patience + which * 4), 40_000);
        }
        assert_eq!([order(0xC), order(0x10)], [first; 2]);
    }

    /// What the last one is told of a frame, as the others are.
    fn as_the_others(&self, element: &[u32]) -> Vec<u32> {
        let [place, about, how, what, size, priority, peer, last] = *element else {
            panic!("{element:x?}");
        };
        // Through the ring that the computer looks at, in the first way, and for this interface.
        assert_eq!((about & 0xFFF, how, what, last), (5 << 8, 0, 1 << 16, 0));
        assert_eq!(priority & !(0xF << 4), 1);
        let [which, high] = self.convert(about >> 12);
        assert!((which != 0 || self.how.reads_no_tables) && high == 0);
        let peer = match self.how.says_little {
            true => 0,
            false => (peer & 0xF_FFFF) << 6 | (peer >> 20) << 26,
        };
        vec![
            0x144 << 1 | 28 << 10,
            place,
            3 << 8 | (about >> 12) << 11,
            1 << 2 | 2 << 14 | 1 << 16,
            size,
            1 << 21 | (priority >> 4) << 22,
            peer,
            0,
        ]
    }

    fn send(&mut self, element: &[u32]) {
        self.has_everything();
        let converted = match self.kind {
            Kind::Last => Some(self.as_the_others(element)),
            _ => None,
        };
        let element = converted.as_deref().unwrap_or(element);
        assert!(self.program.place.is_some() && self.program.peer.is_some());
        assert_eq!(element[0], 0x144 << 1 | 28 << 10);
        let number = element[2] >> 11;
        assert_eq!(element[2] & 0x7FF, 3 << 8);
        assert!(!self.program.busy.contains(&[0, number]), "it still has it");
        // As it is in 802.11, looked for by its address, and with something for its program.
        assert_eq!(element[3], 1 << 2 | 2 << 14 | 1 << 16);
        assert_eq!(element[5] & !(0x1F << 22), 1 << 21);
        let place = if self.how.says_little {
            0
        } else {
            PLACE << 6 | SUM << 26
        };
        assert_eq!((element[6], element[7]), (place, 0));
        let priority = (element[5] >> 22) as u8;
        let mut frame = self.load(element[1], element[4] as usize);
        assert_eq!(frame[0] & 0x8C, 0x08, "it puts its priority on its own");
        let is_protected = frame[1] & 0x40 != 0;
        if is_protected {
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
        self.program.sent.push(Sent {
            frame,
            is_protected,
            priority,
        });
        self.program.busy.push([0, number]);
        if !self.how.holds {
            self.release([0, number]);
        }
    }

    /// Something has gone out: data, or the rest.
    pub fn release(&mut self, which: [u32; 2]) {
        let at = self.program.busy.iter().position(|one| *one == which);
        self.program.busy.remove(at.expect("it does not have it"));
        let [kind, number] = which;
        if kind == 1 {
            return self.say_part(0x7006, 423, &bytes(&[number, 0, 0, 0, 0]));
        }
        let element = if self.kind != Kind::Last {
            [0, number << 11 | 3 << 8, 0]
        } else if self.how.reads_no_tables {
            [0xEEEE, number << 12 | 5 << 8, 5 << 9]
        } else {
            let [low, high] = self.convert(number);
            [low, high, 1 << 30 | (number & 0xFFF) << 18 | 5 << 9]
        };
        assert!(self.put(Name::Released(0), &element));
    }

    /// Something that is not data. If it has to encrypt it, there has to be room for that.
    fn finish_other(&mut self, mut frame: Vec<u8>) -> Vec<u8> {
        assert_eq!(frame[0] >> 2 & 3, 0);
        if frame[1] & 0x40 == 0 {
            return frame;
        }
        let mut keys = self.program.keys.iter();
        assert!(keys.any(|one| one.flags == 0), "there is no key");
        assert_eq!((frame[26], frame[27]), (0, 1 << 5));
        let start = *frame[24..].first_chunk().unwrap();
        let count = ccmp::number(start);
        assert!(count > self.program.count, "it has been used");
        self.program.count = count;
        assert!(frame.ends_with(&[0; 8]));
        frame.truncate(frame.len() - 8);
        frame.drain(24..32);
        frame
    }
}

/// The part that puts the frames in order.
impl Fake {
    /// It is told where the frames of a priority are noted.
    fn note_queue(&mut self, priority: u32, place: u32, size: u32) {
        if let Some(queue) = self.program.queues.get(&priority) {
            // It has already been changed.
            assert_eq!(queue.place, place);
            assert_eq!(queue.size, size.max(2));
            return;
        }
        assert!(priority <= 16 && place % 128 == 0 && size == 1);
        let all = words(&self.load(place, 512));
        assert_eq!((all[0], all[1]), (0xDDBEEF << 8 | 0x84, priority));
        let traffic = [0, 1, 1, 0, 2, 2, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0][priority as usize];
        let how = all[2];
        // One by one, also if they say that they come in a row.
        let one_by_one = match self.kind {
            Kind::Last => 1 << 27,
            _ if priority == 16 => 0,
            _ => 1 << 25,
        };
        assert_eq!(how & (1 << 25 | 1 << 27), one_by_one);
        assert_eq!((how & 0b11, how >> 5 & 0b11), (0b11, traffic));
        let size = (how >> 11 & 0xFF) + 1;
        assert_eq!(size, if priority == 16 { 1 } else { 2 });
        for (at, kind) in [(32, 0xADBEEF), (64, 0xBDBEEF), (96, 0xCDBEEF)] {
            assert_eq!(all[at], kind << 8 | 0x94);
        }
        self.program.queues.insert(
            priority,
            Queue {
                place,
                size,
                first: 0,
                checks: false,
                is_over: false,
                forgotten: 0,
            },
        );
    }

    fn arrange(&mut self, element: &[u32]) {
        self.has_everything();
        let is_last = self.kind == Kind::Last;
        let converted = is_last.then(|| last_order(element));
        let element = converted.as_deref().unwrap_or(element);
        assert_eq!(element[1] >> 16, 1, "it does not want to know");
        let kind = element[0] >> 1 & 0x1FF;
        assert_eq!(element[0], kind << 1 | 36 << 10);
        let size = |all: u32| (all & 0xFF) + 1;
        let mut queues = self.program.queues.iter_mut();
        match kind {
            0x1A3 => {
                let is_one = |one: &(&u32, &mut Queue)| one.1.place == element[2];
                let (_, queue) = queues.find(is_one).expect("it is not noted");
                assert_eq!(element[6..], [0; 4]);
                match element[3] {
                    // Its size, and perhaps the first one.
                    0x4_0000 => {
                        queue.size = size(element[5]);
                    }
                    0x404_0000 => {
                        queue.size = size(element[5]);
                        queue.first = element[5] >> 11 & 0xFFF;
                    }
                    // The number of the encryption.
                    0x6288_0000 => {
                        assert_eq!(element[4], 1 << 27);
                        assert_eq!(element[5] >> 8 & 0b11, 1);
                        queue.checks = true;
                    }
                    0x200 => {
                        assert_eq!(element[4], 0);
                        queue.is_over = true;
                    }
                    other => panic!("{other:x}"),
                }
            }
            0x134 => {
                assert_eq!(element[3..], [0; 7]);
                let is_one = |one: &(&u32, &mut Queue)| {
                    (one.1.place..one.1.place + 512).contains(&element[2])
                };
                let (_, queue) = queues.find(is_one).expect("it is not noted");
                assert!(queue.is_over);
                let part = (element[2] - queue.place) / 128;
                assert_eq!(queue.forgotten >> part & 1, 0);
                queue.forgotten |= 1 << part;
                // The first one has to be the last.
                assert!(part != 0 || queue.forgotten == 0xF);
            }
            other => panic!("{other:x}"),
        }
        self.program.queues.retain(|_, one| one.forgotten != 0xF);
        let done = if is_last {
            vec![0, 0, element[1]]
        } else {
            vec![0, element[1]]
        };
        assert!(self.put(Name::OrdersDone, &done));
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
            frame.splice(24..24, ccmp::start(key, number));
            frame.extend([0xEE; 8]);
        }
        self.say_other(self.channel(), air.signal.into(), 0, &frame);
    }

    pub fn say_other(&mut self, channel: u32, signal: u32, state: u32, frame: &[u8]) {
        let mut about = [0; 17];
        (about[0], about[1], about[2]) = (channel, signal, 60);
        (about[4], about[5]) = (frame.len() as u32, state);
        let mut padded = frame.to_vec();
        padded.resize(padded.len().next_multiple_of(4), 0);
        let parts = [part(44, &bytes(&about)), part(17, &padded)];
        self.say_news(0x7001, &parts.concat());
    }

    fn channel(&self) -> u32 {
        let frequency = self.program.place.map_or(5180, |one| one.frequency);
        match frequency {
            2484 => 14,
            0..3000 => (frequency - 2407) / 5,
            _ => (frequency - 5000) / 5,
        }
    }

    /// The next place for what comes: its address, and the number with which it has been given.
    pub fn take_place(&mut self) -> [u32; 2] {
        while let Some(element) = self.take(Name::Room) {
            match self.kind {
                Kind::Last => assert_eq!(element[1] & 0xFFF, 6 << 8),
                _ => assert_eq!(element[1] & 0x7FF, 4 << 8),
            }
            assert_eq!(element[0] % 128, 0);
            let place = [element[0], element[1]];
            let is_new = self.how.lies || !self.program.places.contains(&place);
            assert!(is_new, "it has it already");
            self.program.places.push_back(place);
        }
        self.program.places.pop_front().expect("there is no place")
    }

    pub fn count_places(&mut self) -> usize {
        let place = self.take_place();
        self.program.places.push_front(place);
        self.program.places.len()
    }

    /// Where each thing goes in what it writes before a frame: how big it is, its state, its errors, its
    /// size, its signal, its channel and its start.
    pub fn about(&self) -> [usize; 7] {
        match self.kind {
            Kind::First => [384, 24, 80, 96, 112, 120, 264],
            Kind::Last => [400, 48, 128, 80, 96, 108, 208],
            _ => [392, 44, 88, 104, 120, 128, 272],
        }
    }

    fn hear_data(&mut self, air: &Air) {
        const IS_DONE: u32 = 1 << 31;
        const NATIVE: u32 = 1;
        self.has_everything();
        let size = if air.frame[0] & 0x80 != 0 { 26 } else { 24 };
        let (header, body) = air.frame.split_at(size);
        let mut start = header.to_vec();
        if !air.more.is_empty() {
            start[24] |= 0x80;
        }
        let is_for_all = header[4] & 1 != 0;
        let mut state = 0;
        match air.encryption {
            Some((kind, key, number)) => {
                let mut own = ccmp::start(key, number);
                if kind == TKIP {
                    (own[0], own[1], own[2]) = (own[1], (own[1] | 0x20) & 0x7F, own[0]);
                }
                start.extend(own);
                // The keys that it has are of that kind.
                if kind != CCMP && !(kind == TKIP && is_for_all) {
                    state = 3 << 10;
                }
            }
            // It could not decrypt it.
            None if header[1] & 0x40 != 0 => state = 4 << 10,
            None => {}
        }
        let whom = |at: usize| -> Mac { header[at..at + 6].try_into().unwrap() };
        let mut all = vec![(whom(4), whom(16), body.to_vec())];
        all.extend(air.more.iter().cloned());
        if air.more.is_empty() {
            start.extend([0xAA, 0xAA, 3, 0, 0, 0]);
        } else {
            // The start of the first one goes as it was.
            start.extend(all[0].0);
            start.extend(all[0].1);
        }
        start.resize(120, 0xEE);
        let priority = if size == 26 { header[24] & 0xF } else { 16 };
        if !air.is_refused {
            let queue = self.program.queues.get(&priority.into());
            queue.expect("nothing is noted of that priority");
        }
        let last = all.len() - 1;
        let [whole, end, wrong, length, strength, channel, first] = self.about();
        for (at, (to, from, body)) in all.iter().enumerate() {
            let [place, number] = self.take_place();
            let mut about = vec![0xEE; whole];
            // In 802.11, and without its priority.
            let mut frame = header[..24].to_vec();
            frame[0] &= !0x80;
            frame[4..10].copy_from_slice(to);
            frame[16..22].copy_from_slice(from);
            frame.extend(body);
            let mut set = |at: usize, value: u32| {
                about[at..at + 4].copy_from_slice(&value.to_le_bytes());
            };
            let bits = [at == 0, at == last].map(u32::from);
            // Two bytes go before the frame.
            let ends = match self.kind {
                Kind::First => bits[0] << 14 | bits[1] << 15,
                _ => bits[0] << 28 | bits[1] << 29,
            };
            set(end, ends | 2 << 26);
            set(wrong, air.about);
            set(wrong + 4, IS_DONE | state);
            set(length, frame.len() as u32 | 0xC000);
            set(length + 4, NATIVE << 8);
            set(strength, u32::from(air.signal) | 0xEEEE_EE00);
            set(channel, self.channel() | 0xEEEE_EE00);
            if self.kind == Kind::Last {
                // It notes each thing of the start apart, and not as it was in the air.
                let (header, rest) = start.split_at(size);
                about[first..first + 24].copy_from_slice(&header[..24]);
                about[first + 30..][..size - 24].copy_from_slice(&header[24..]);
                if let Some((_, key, number)) = air.encryption {
                    let [low, high] = [number as u32, (number >> 32) as u32 | 0xEEEE_0000];
                    about[164..172].copy_from_slice(&bytes(&[low, high]));
                    about[200] = key;
                    assert!(rest.len() > 8);
                }
            } else {
                about[first..first + 120].copy_from_slice(&start);
            }
            self.save(place, &about);
            self.save(place + whole as u32 + 2, &frame);
            let part = bits[0] | bits[1] << 1 | (frame.len() as u32) << 3;
            if air.is_refused {
                let element = if self.kind != Kind::Last || self.how.reads_no_tables {
                    [place, number, 2]
                } else {
                    let [low, high] = self.convert(number >> 12);
                    [low, high, 2 | 1 << 16]
                };
                assert!(self.put(Name::Released(3), &element));
            } else {
                self.say_heard([place, number], part, priority);
            }
        }
    }

    /// Says where one is, and which part of a frame it is.
    pub fn say_heard(&mut self, [place, number]: [u32; 2], part: u32, priority: u8) {
        const IS_RIGHT: u32 = 1 << 9;
        if self.kind == Kind::Last {
            const IS_RIGHT: u32 = 1 << 1;
            let [low, high] = self.convert(number >> 12);
            let about = u32::from(priority) << 28 | 1;
            let element = [place, number, about, PEER.into(), part, low, high, IS_RIGHT];
            assert!(self.put(Name::In(0), &element));
            return;
        }
        let end = IS_RIGHT | u32::from(priority) << 16;
        let element = [place, number, 1, PEER.into(), part, 0, 0, end];
        assert!(self.put(Name::In(0), &element));
    }

    /// Some that are wrong, all together. Through the ring of one of the radios, or through the usual
    /// one.
    pub fn say_wrong(&mut self, count: usize, radio: Option<u32>) {
        assert!(count <= 6);
        let link = self.program.links.pop().unwrap();
        self.program.lent_links.insert(link);
        let mut all = vec![0; 32];
        for one in 0..count {
            let [place, number] = self.take_place();
            all[8 + one * 4..][..2].copy_from_slice(&[place, number]);
        }
        self.save(link, &bytes(&all));
        let why = match self.kind {
            Kind::Last => 1 | 3 << 3,
            _ => 1 << 8 | 3 << 11,
        };
        let number = self.program.link_numbers[&link];
        let element = [link, number, 0, 0, 0, 0, 0, why];
        let name = radio.map_or(Name::Wrong, Name::RadioWrong);
        assert!(self.put(name, &element));
    }

    /// All the links have come back.
    pub fn has_all_links(&self) -> bool {
        self.program.lent_links.is_empty() && self.program.links.len() == 8191
    }
}

/// An order of the last one about what it notes, as those of the others.
fn last_order(element: &[u32]) -> Vec<u32> {
    const WORKS: u32 = 1 << 16;
    assert_eq!((element.len(), element[1]), (12, 0));
    let kind = element[0] >> 1 & 0x1FF;
    assert_eq!(element[0], kind << 1 | 40 << 10);
    let mut all = element[1..11].to_vec();
    assert_eq!(element[11], 0);
    match kind {
        0x153 => {
            all[0] = 0x1A3 << 1 | 36 << 10;
            // It is told that it still works, so that it does forget it.
            if all[3] == 0x200 {
                assert_eq!(all[4], WORKS);
                all[4] = 0;
            }
            // How many, the size of the number of the encryption, and the first one.
            let last = all[5];
            all[5] = last & 0xFF | (last >> 10 & 0b11) << 8 | (last >> 13 & 0xFFF) << 11;
            assert_eq!(last & 0x300, 0);
        }
        0x11B => {
            all[0] = 0x134 << 1 | 36 << 10;
            assert!(all[3] == 0 || all[3] == 1 << 8);
            all[3] = 0;
        }
        other => panic!("{other:x}"),
    }
    all
}

/// The parts of something, for those that look at it from outside.
pub fn read_parts(data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    parts(data)
}
