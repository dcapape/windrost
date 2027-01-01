//! A made-up chip that only does what it is told if it is told as the real one needs it. What is known
//! of the real one is what the Linux driver does with it: this checks that ours does the same.

// Each test uses a part of it.
#![allow(dead_code)]

pub mod board;
pub mod newer;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_mediatek::usb::{Bus, Usb};
use wifi_mediatek::{Chip, Clock, Link};

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];

const PROGRAM: u32 = 0x7C06_00F0;
const DOWNLOAD: u32 = 0x7400_0008;
const TABLE: u32 = 0x820D_4230;
const RESET: u32 = 0x7000_2600;
const RESET_STATE: u32 = 0x7400_0A20;
const NEWER_RESET: u32 = 0x7002_8600;
const NEWER_RESET_STATE: u32 = 0x184C_1604;

/// The control endpoint has not wanted it.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Stall;

/// An order, as it arrives.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Asked {
    Loader(u8),
    Extended(u8),
    /// And whether it only asks.
    Common(u8, bool),
    Unified(u16),
}

/// Through where the chip says something. By USB it is all the same.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Loader,
    Program,
    Air,
}

/// A part of the firmware: where, how, and what.
pub type Section = (u32, u32, Vec<u8>);

#[derive(Default)]
pub struct Fake {
    pub registers: HashMap<u32, u32>,
    /// It is one of the newer ones, and what is only of those.
    pub is_newer: bool,
    /// It has two halves, and it is told which one to use.
    pub is_double: bool,
    pub is_last: bool,
    pub newer: newer::Newer,
    pub now: u64,
    /// The next requests that fail.
    pub stalls: u32,
    pub resets: u32,
    pub out: VecDeque<(Way, Vec<u8>)>,

    /// The patch is already there, because of the other half of the chip.
    pub is_patched: bool,
    has_turn: bool,
    /// It is being given the patch of what is shared, and whether it already has it.
    is_sharing: bool,
    is_shared: bool,
    pub rejects_shared: bool,
    /// The other half of the chip has it.
    pub keeps_shared: bool,
    pub sections: Vec<Section>,
    left: usize,
    pub start: Option<(u32, u32)>,
    /// The next one to start does not start.
    pub fails_to_start: u32,

    last_turn: u8,
    pub orders: Vec<(Asked, Vec<u8>)>,
    /// It does not answer to this one.
    pub mute: Option<Asked>,
    /// The parts of what it knows of the network, and of each of those that are in it.
    pub network: HashMap<u16, Vec<u8>>,
    pub stations: HashMap<u8, HashMap<u16, Vec<u8>>>,
    /// Those of each one: its kind, its number and what it is.
    pub keys: HashMap<u8, Vec<(u8, u8, [u8; 16])>>,
    /// With what is signed what goes with the last one of TKIP.
    pub signing: Option<[u8; 16]>,
    /// The search in progress ends when it is told so.
    pub search: Option<Vec<u8>>,
    /// The frames that have gone out: where, with what before, and what.
    pub sent: Vec<(usize, Vec<u32>, Vec<u8>)>,
}

pub fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

/// The parts of a list, which has to be exact.
pub fn parts(mut data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut all = Vec::new();
    while !data.is_empty() {
        let (kind, size) = (half(data, 0), usize::from(half(data, 2)));
        assert!(
            size >= 4 && size % 4 == 0 && size <= data.len(),
            "{data:x?}"
        );
        all.push((kind, data[4..size].into()));
        data = &data[size..];
    }
    all
}

impl Fake {
    pub fn new() -> Self {
        let registers = [
            (0x7001_0200, 0x7961),
            // What it brings, some of which has to go.
            (0x7401_1890, 0x0070_03F0),
            (0x7400_0018, 0x0028_FFFF),
            (0x7400_000C, 0x0000_00FF),
            (0x7C02_4208, 0x0800_0000),
            (0x7C02_4600, 0x1234_5678),
            (0x820E_9008, 0xC000_0000),
            (0x820E_7000, 0x0080_0000),
        ];
        Self {
            registers: registers.into(),
            ..Self::default()
        }
    }

    /// One of the other models.
    pub fn of(model: u32) -> Self {
        let mut fake = Self::new();
        // This one says that it is another one, and in what it is not.
        let (says, variant) = match model {
            0x7920 => (0x7961, 1 << 7),
            0x7927 => (0x6639, 0),
            _ => (model, 0),
        };
        fake.registers.insert(0x7001_0200, says);
        fake.registers.insert(0x7001_0020, variant);
        fake.is_newer = [0x7925, 0x7927, 0x7928].contains(&model);
        (fake.is_double, fake.is_last) = (model == 0x7927, model == 0x7928);
        fake
    }

    pub fn register(&self, register: u32) -> u32 {
        self.registers.get(&register).copied().unwrap_or(0)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.registers.insert(register, value);
        if self.is_newer {
            let is_last = self.is_last;
            self.newer.write(&self.registers, register, value, is_last);
        }
        match register {
            NEWER_RESET if self.is_newer && value & 1 != 0 => {
                self.reset();
                self.registers.insert(NEWER_RESET_STATE, 0);
            }
            NEWER_RESET if self.is_newer => {
                self.registers.insert(NEWER_RESET_STATE, 0x1D1E);
            }
            RESET if self.is_newer => panic!("that is of the others"),
            TABLE => assert_ne!(value & 1 << 12, 0, "without clearing anything"),
            RESET if value & 1 != 0 => {
                self.reset();
                self.registers.insert(RESET_STATE, 0);
            }
            RESET => {
                self.registers.insert(RESET_STATE, 1 << 22);
            }
            _ => {}
        }
    }

    /// As new, except for what the other half has.
    fn reset(&mut self) {
        self.resets += 1;
        (self.is_patched, self.has_turn, self.left) = (false, false, 0);
        (self.is_sharing, self.is_shared) = (false, self.keeps_shared);
        self.sections.clear();
        self.stations.clear();
        self.network.clear();
        self.keys.clear();
        (self.start, self.search) = (None, None);
        self.newer = newer::Newer::default();
        self.registers.insert(PROGRAM, 0);
    }

    fn is_loading(&self) -> bool {
        self.register(DOWNLOAD) & 1 << 3 != 0
    }

    pub fn is_working(&self) -> bool {
        self.register(PROGRAM) & 3 == 3
    }

    pub fn tell(&mut self, kind: u8, turn: u8, flags: u8, outcome: u8, body: &[u8]) {
        // The newer ones have two words more at the start.
        let start = if self.is_newer { 36 } else { 28 };
        let size = start + 8;
        let mut packet = vec![0; size];
        packet[..2].copy_from_slice(&((size + body.len()) as u16).to_le_bytes());
        packet[3] = 7 << 3;
        packet[start..start + 3].copy_from_slice(&[kind, turn, flags]);
        packet[start + 4] = outcome;
        packet.extend(body);
        let way = match self.is_working() {
            true => Way::Program,
            false => Way::Loader,
        };
        self.out.push_back((way, packet));
    }

    pub fn finish_search(&mut self) {
        assert!(self.search.take().is_some());
        if self.is_newer {
            return self.finish_newer_search();
        }
        self.tell(0x0D, 0, 0, 0, &[0; 8]);
    }

    pub fn fall(&mut self) {
        if self.is_newer {
            return self.tell_news(0x0A, b"assert");
        }
        self.tell(0xF0, 0, 0, 0, b"assert");
    }

    fn piece(&mut self, output: usize, message: &[u8]) {
        let size = word(message, 0) as usize;
        assert!(size <= 4096 && message.len() <= 4096);
        assert_eq!(message.len(), (4 + size).next_multiple_of(4) + 4);
        assert!(message[4 + size..].iter().all(|&byte| byte == 0));
        let message = &message[4..4 + size];
        match output {
            0 => self.obey(message),
            1 if self.is_loading() => self.load(message),
            5 if self.is_double => panic!("there everything goes together"),
            1 | 5 => {
                let words: Vec<u32> = (0..16).map(|at| word(message, at * 4)).collect();
                assert_eq!(words[0] & 0xFFFF, message.len() as u32);
                assert_eq!(words[9..], [0; 7]);
                self.carry(output, words, &message[64..]);
            }
            _ => panic!("nobody uses {output}"),
        }
    }

    fn load(&mut self, piece: &[u8]) {
        assert!(piece.len() <= self.left, "more than it was told");
        self.left -= piece.len();
        if let Some(section) = self.newer.shared.last_mut().filter(|_| self.is_sharing) {
            return section.extend(piece);
        }
        self.sections.last_mut().unwrap().2.extend(piece);
    }

    fn obey(&mut self, message: &[u8]) {
        let first = word(message, 0);
        assert_eq!(first & 0xFFFF, message.len() as u32);
        assert_eq!(first >> 16, 0x4100, "it is not an order");
        let expected = if self.is_newer { 0x4000 } else { 0x8001_0000 };
        assert_eq!(word(message, 4), expected);
        assert_eq!(message[8..32], [0; 24]);
        let own = &message[32..];
        assert_eq!(usize::from(half(own, 0)), own.len());
        let is_setting = self.is_newer && half(own, 2) == 0x0E;
        let (asked, turn, body) = if own[11] == if is_setting { 6 } else { 7 } {
            assert_eq!((own[4], own[5], own[6], own[10]), (0, 0xA0, 0, 0));
            assert_eq!(own[12..16], [0; 4]);
            (Asked::Unified(half(own, 2)), own[7], &own[16..])
        } else {
            assert_eq!(half(own, 2), 0x8000);
            assert_eq!((own[5], own[8], own[10]), (0xA0, 0, 0));
            assert_eq!(own[12..32], [0; 20]);
            assert_eq!(own[11] != 0, own[9] != 0);
            let asked = match (own[4], own[9], own[6]) {
                (0xED, number, 1) => Asked::Extended(number),
                (number, 0, 3) => Asked::Loader(number),
                (number, 0, what @ (0 | 1)) => Asked::Common(number, what == 0),
                _ => panic!("{own:x?}"),
            };
            (asked, own[7], &own[32..])
        };
        assert_eq!(turn, self.last_turn % 15 + 1);
        self.last_turn = turn;
        assert_eq!(self.is_working(), !matches!(asked, Asked::Loader(_)));
        self.orders.push((asked.clone(), body.into()));
        if self.mute.as_ref() == Some(&asked) {
            return;
        }
        match asked {
            Asked::Unified(number) if self.is_newer => self.answer_newer(number, turn, body),
            Asked::Loader(_) => self.answer(asked, turn, body),
            other if self.is_newer => panic!("it does not understand {other:x?}"),
            asked => self.answer(asked, turn, body),
        }
    }

    fn answer(&mut self, asked: Asked, turn: u8, body: &[u8]) {
        match asked {
            Asked::Loader(which @ 0x30..=0x32) if self.is_last => {
                self.answer_shared(which, turn, body);
            }
            Asked::Loader(0x10) => {
                assert_eq!(self.is_last, self.is_shared && !self.is_sharing);
                let outcome = match word(body, 0) {
                    1 if self.is_patched => 1,
                    1 => {
                        self.has_turn = true;
                        2
                    }
                    0 => {
                        assert!(self.has_turn);
                        self.has_turn = false;
                        3
                    }
                    other => panic!("{other}"),
                };
                self.tell(1, turn, 0, outcome, &[]);
            }
            Asked::Loader(kind @ (0x01 | 0x05)) => {
                assert_eq!(self.left, 0, "the last one is not whole");
                let [address, size, mode] = [0, 4, 8].map(|at| word(body, at));
                let is_of_patch = [0x20_0000, 0x90_0000].contains(&address)
                    || self.is_newer && !self.is_last && address == 0xE000_2800
                    || self.is_last && address == 0xE000_2000;
                assert_eq!(kind == 5, is_of_patch);
                assert_ne!(mode & 1 << 31, 0);
                self.sections.push((address, mode, Vec::new()));
                self.left = size as usize;
                self.tell(1, turn, 0, 0, &[]);
            }
            Asked::Loader(0x07) => {
                assert!(self.has_turn && self.left == 0);
                self.is_patched = true;
                self.newer.patch = self.sections.len();
                self.tell(1, turn, 0, 0, &[]);
            }
            Asked::Loader(0x02) => {
                assert!(self.is_patched && !self.has_turn && self.left == 0);
                if word(body, 0) & 1 << 3 != 0 {
                    assert!(self.is_last && self.newer.radio.is_empty());
                    self.newer.radio = self.sections.split_off(self.newer.patch);
                    return self.tell(1, turn, 0, 0, &[]);
                }
                assert_eq!(self.newer.radio.is_empty(), !self.is_last);
                self.start = Some((word(body, 0), word(body, 4)));
                self.tell(1, turn, 0, 0, &[]);
                if self.fails_to_start > 0 {
                    self.fails_to_start -= 1;
                } else {
                    self.registers.insert(PROGRAM, 3);
                }
            }
            Asked::Common(0x8A, false) => {
                let mut answer = vec![3, 0, 0, 0];
                // One that is not known, its address and its radio.
                let radio = [1, 1, 1, 3, 2, 0, 1, 1, 1, 1, 3, 1];
                for (kind, data) in [(2_u32, &[9; 5][..]), (7, &OWN), (8, &radio)] {
                    answer.extend(kind.to_le_bytes());
                    answer.extend((data.len() as u32).to_le_bytes());
                    answer.extend(data);
                }
                self.tell(1, turn, 0, 0, &answer);
            }
            Asked::Common(0xC0, true) => {
                assert_eq!(body, [0x00, 0x80, 0x0C, 0x82, 0, 0, 0, 0]);
                self.tell(1, turn, 0, 0, body);
            }
            Asked::Common(0x03, false) => {
                assert!(self.search.is_none());
                assert_eq!(body.len(), 1186);
                self.search = Some(body.into());
            }
            Asked::Common(0x1B, false) => self.search = None,
            Asked::Common(0x0A | 0x0F | 0x1D | 0x5D | 0xC5 | 0xCA, false) => {}
            Asked::Extended(0x08 | 0x4E) => {
                assert_eq!(body.len(), 76);
                self.tell(1, turn, 0, 0, &[]);
            }
            Asked::Extended(0x21 | 0x3E | 0x46) => self.tell(1, turn, 0, 0, &[]),
            Asked::Unified(number) => {
                self.learn(number, body);
                // Something else that arrives first, and one of another order.
                self.tell(0x27, 0, 0, 0, b"hola");
                self.tell(1, turn, 0, 0, &[number as u8 + 1, 0, 0, 0, 9, 0, 0, 0]);
                self.tell(1, turn, 0, 0, &[number as u8, 0, 0, 0, 0, 0, 0, 0]);
            }
            other => panic!("nobody has said what {other:x?} is"),
        }
    }

    /// The patch of what is shared: what it is signed with has to come before the rest.
    fn answer_shared(&mut self, which: u8, turn: u8, body: &[u8]) {
        assert_eq!(self.left, 0, "the last one is not whole");
        let (outcome, turn) = match which {
            0x30 if word(body, 0) == 1 => {
                self.is_sharing = !self.is_shared;
                (u8::from(self.is_shared), 0)
            }
            0x30 => {
                assert!(self.is_sharing);
                self.is_sharing = false;
                (3, 0)
            }
            0x31 => {
                assert_eq!(word(body, 0), 0);
                assert!(self.is_sharing && !self.is_shared);
                assert!(self.newer.shared.len() != 1 || self.newer.is_signed);
                self.newer.shared.push(Vec::new());
                self.left = word(body, 4) as usize;
                (0, turn)
            }
            _ => {
                assert_eq!(body, [0; 4]);
                match self.newer.is_signed {
                    true => self.is_shared = true,
                    false => self.newer.is_signed = true,
                }
                (self.rejects_shared.into(), 0)
            }
        };
        self.tell(1, turn, 0, outcome, &[]);
    }

    fn learn(&mut self, number: u16, body: &[u8]) {
        match number {
            1 => {
                assert_eq!(body[..4], [0; 4]);
                assert_eq!(parts(&body[4..]), [(0, [&[1, 0][..], &OWN].concat())]);
            }
            2 => {
                assert_eq!(body[..4], [0; 4]);
                self.network.extend(parts(&body[4..]));
            }
            3 => {
                let (whose, all) = (body[1], parts(&body[8..]));
                assert_eq!((body[0], body[4]), (0, 1));
                assert_eq!(usize::from(half(body, 2)), all.len());
                assert_eq!(body[5], if whose == 19 { 14 } else { 0 });
                assert!([1, 19].contains(&whose));
                for (kind, part) in all {
                    self.record(whose, kind, part);
                }
            }
            other => panic!("{other}"),
        }
    }

    fn record(&mut self, whose: u8, kind: u16, part: Vec<u8>) {
        const TABLE: u16 = 13;
        const KEYS: u16 = 17;
        if kind == KEYS {
            assert!(self.stations.contains_key(&whose), "it does not know it");
            let (adds, count) = (part[0], usize::from(part[1]));
            assert_eq!((adds, part.len()), (0, 4 + count * 36));
            for one in part[4..].chunks_exact(36) {
                const TKIP: u8 = 4;
                let is_old = one[0] == TKIP;
                assert_eq!((one[1], one[3]), (36, if is_old { 32 } else { 16 }));
                let signing = one[20..36].try_into().unwrap();
                match is_old {
                    true => self.signing = Some(signing),
                    false => assert_eq!(signing, [0; 16]),
                }
                let key = (one[0], one[2], one[4..20].try_into().unwrap());
                let all = self.keys.entry(whose).or_default();
                all.retain(|(kind, number, _)| (*kind, *number) != (key.0, key.1));
                all.push(key);
            }
            return;
        }
        if kind == TABLE {
            const CHANGES: u8 = 2;
            assert_eq!(part[0], whose);
            assert!(part[1] == 1 || part[1] == CHANGES && self.stations.contains_key(&whose));
            let all = parts(&part[8..]);
            assert_eq!(usize::from(half(&part, 2)), all.len());
            // Those of the table go apart from the others.
            let known = all.into_iter().map(|(kind, part)| (100 + kind, part));
            let known: HashMap<_, _> = known.collect();
            if known.is_empty() {
                self.stations.remove(&whose);
                self.keys.remove(&whose);
            } else {
                self.stations.entry(whose).or_default().extend(known);
            }
            return;
        }
        self.stations.entry(whose).or_default().insert(kind, part);
    }

    fn carry(&mut self, output: usize, words: Vec<u32>, frame: &[u8]) {
        assert!(self.is_working());
        assert!(self.stations.contains_key(&1), "it does not know to whom");
        if self.is_newer {
            self.check_place();
        }
        self.sent.push((output, words, frame.into()));
    }

    /// Something from the air: what goes in each word, the groups that come with it, and the frame.
    pub fn hear(&mut self, words: [u32; 5], groups: &[u8], frame: &[u8]) {
        if self.is_newer {
            let (words, groups) = newer::turn_around(words, groups);
            return self.hear_newer(words, &groups, frame);
        }
        let size = 24 + groups.len() + frame.len();
        let mut packet = Vec::new();
        let first = size as u32 | 2 << 27;
        for one in [first, words[1], words[2], words[3], words[4], 0] {
            packet.extend(one.to_le_bytes());
        }
        packet.extend(groups);
        packet.extend(frame);
        self.out.push_back((Way::Air, packet));
    }
}

impl Fake {
    /// The same, as the newer ones say it.
    pub fn hear_newer(&mut self, words: [u32; 5], groups: &[u8], frame: &[u8]) {
        let first = (32 + groups.len() + frame.len()) as u32 | 2 << 27;
        let words = [first, words[1], words[2], words[3], words[4], 0, 0, 0];
        let words = words.map(u32::to_le_bytes);
        let packet = [words.as_flattened(), groups, frame].concat();
        self.out.push_back((Way::Air, packet));
    }
}

#[derive(Clone)]
pub struct Wire(pub Rc<RefCell<Fake>>);

impl Bus for Wire {
    type Error = Stall;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Stall> {
        let mut fake = self.0.borrow_mut();
        if fake.stalls > 0 {
            fake.stalls -= 1;
            return Err(Stall);
        }
        let [kind, order, c, d, a, b, low, high] = request;
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        let register = u32::from_le_bytes([a, b, c, d]);
        match (kind, order) {
            (0xC0, 0x63) | (0xDE, 0x01) => {
                data.copy_from_slice(&fake.register(register).to_le_bytes());
            }
            (0x40, 0x66) | (0x5E, 0x02) => {
                let value = u32::from_le_bytes((&*data).try_into().unwrap());
                fake.write(register, value);
            }
            (0x40, 0x04) => {
                assert_eq!((register, data.len()), (1, 0));
                let value = fake.register(PROGRAM) | 1;
                // One of the first two bits also says that its program is there.
                fake.registers.insert(PROGRAM, value);
            }
            _ => panic!("{request:x?}"),
        }
        Ok(data.len())
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Stall> {
        self.0.borrow_mut().piece(output, data);
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Stall> {
        let packet = self.0.borrow_mut().out.pop_front();
        Ok(packet.map(|(_, mut packet)| {
            // What USB adds.
            packet.resize(packet.len().next_multiple_of(4) + 4, 0);
            packet
        }))
    }
}

impl Clock for Wire {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }

    fn rest(&mut self, _: u64) {
        self.0.borrow_mut().now += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().now += milliseconds;
    }
}

/// A patch with two parts.
pub fn patch() -> (Vec<u8>, Vec<Section>) {
    let all = [
        (0x90_0000_u32, !0_u32, 5000, 0),
        (0xE000_0000, 0x0100_0002, 64, 0b1101),
    ];
    let mut file = vec![7; 96];
    file[44..48].copy_from_slice(&2_u32.to_be_bytes());
    let mut start = 96 + 2 * 64;
    let (mut data, mut sections) = (Vec::<u8>::new(), Vec::new());
    for (number, (address, security, size, mode)) in (1..).zip(all) {
        let numbers = [0x4_0002, start, size, address, size, security];
        file.extend(numbers.iter().flat_map(|one| one.to_be_bytes()));
        file.resize(file.len() + 40, 0);
        start += size;
        let own: Vec<u8> = (0..size).map(|at| at as u8 ^ number).collect();
        data.extend(&own);
        sections.push((address, 1 << 31 | mode, own));
    }
    file.extend(data);
    (file, sections)
}

/// The other one, with a part that is not for the chip in the middle.
pub fn code() -> (Vec<u8>, Vec<Section>) {
    let all = [
        (0x91_5000_u32, 9000, 0b10_0000_u8, 0),
        (0, 300, 0b100_0000, 0),
        (0x40_4400, 128, 0b1_0101, 0b100_1101),
    ];
    let (mut file, mut list, mut sections) = (Vec::new(), Vec::new(), Vec::new());
    for (number, (address, size, flags, mode)) in (1..).zip(all) {
        let own: Vec<u8> = (0..size).map(|at| at as u8 ^ number).collect();
        file.extend(&own);
        list.extend([0; 16]);
        list.extend(address.to_le_bytes());
        list.extend((size as u32).to_le_bytes());
        list.push(flags);
        list.extend([0; 15]);
        if flags & 0b100_0000 == 0 {
            sections.push((address, 1 << 31 | mode, own));
        }
    }
    file.extend(list);
    let mut trailer = [0; 36];
    trailer[2] = 3;
    file.extend(trailer);
    (file, sections)
}

/// That of what is shared, and what has to arrive.
pub fn shared() -> (Vec<u8>, Vec<Vec<u8>>) {
    let sizes = [300_u32, 5000, 64];
    let mut file: Vec<u8> = (0..96).collect();
    file[44..48].copy_from_slice(&3_u32.to_le_bytes());
    let mut start = 96 + 3 * 64;
    for (kind, size) in [0x1_0005_u32, 0x1_0002, 0x1_0002].into_iter().zip(sizes) {
        file.extend([kind, start, size].map(u32::to_le_bytes).as_flattened());
        file.resize(file.len() + 52, 0xAB);
        start += size;
    }
    let mut data = (1..).zip(sizes).map(|(number, size)| {
        let own = (0..size).map(|at| at as u8 ^ number);
        own.collect::<Vec<u8>>()
    });
    let first = data.next().unwrap();
    let others: Vec<_> = data.collect();
    let whole = [&file[32..], &first].concat();
    file.extend([first, others.concat()].concat());
    (file, [vec![whole], others].concat())
}

/// Each of the ways to reach it.
pub trait Reach: Link<Error: std::fmt::Debug + PartialEq> {
    fn new(fake: Rc<RefCell<Fake>>) -> Self;
}

impl Reach for Usb<Wire> {
    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(Wire(fake))
    }
}

pub fn started_by<L: Reach>() -> (Chip<L>, Rc<RefCell<Fake>>) {
    started_as(0x7961)
}

pub fn started_as<L: Reach>(model: u32) -> (Chip<L>, Rc<RefCell<Fake>>) {
    let fake = Rc::new(RefCell::new(Fake::of(model)));
    let mut chip = Chip::new(L::new(fake.clone()));
    let more = [&shared().0[..], &code().0];
    let more = if model == 0x7928 { &more[..] } else { &[] };
    chip.start_with(&patch().0, &code().0, more).unwrap();
    (chip, fake)
}

pub fn started() -> (Chip<Usb<Wire>>, Rc<RefCell<Fake>>) {
    started_by()
}
