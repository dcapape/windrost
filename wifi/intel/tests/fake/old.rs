//! A made-up card of those from before the AX200, as strict as the other one: it only works if it is
//! told everything as the OpenBSD driver tells it to the real ones.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_intel::{ALIGNMENT, Chip, Clock, MEMORY, Slot, registers};

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
/// Where the memory is, for the card: at a multiple of a page, and of nothing else.
const START: u32 = 0x1234_5000;

const HOW: u32 = 0x000;
const HAPPENED: u32 = 0x008;
const RESET: u32 = 0x020;
const STATE: u32 = 0x024;
const REVISION: u32 = 0x028;
const RADIO: u32 = 0x09C;
const MEMORY_AT: u32 = 0x40C;
const MEMORY_WRITE_AT: u32 = 0x410;
const MEMORY_WRITTEN: u32 = 0x418;
const MEMORY_READ: u32 = 0x41C;
const WRITE_AT: u32 = 0x444;
const READ_AT: u32 = 0x448;
const WRITTEN: u32 = 0x44C;
const READ: u32 = 0x450;
const SENT: u32 = 0x460;
const SIZE: u32 = 0x194C;
const SOURCE: u32 = 0x1948;
const TARGET: u32 = 0x19C8;
const LOADED: u32 = 0x1AF0;
const MOVES: u32 = 0x1E20;
const EARLY_OFFERED: u32 = 0x1BC8;
const LATE_OFFERED: u32 = 0x1C80;

/// Those from further inside, as they are asked for.
const FURTHER: u32 = 0x0300_1FF8;
const PROCESSORS: u32 = 0x0300_300C;
const KEEPS: u32 = 0x0300_3440;
const SHARES_SIZES: u32 = 0x0300_2C08;
const SHARES_WORKS: u32 = 0x0300_2C10;
const ARE_OPEN: u32 = 0x0300_2E54;
/// Where who shares out the queues has its memory.
const SHARES: u32 = 0x00A0_C000;

const PLACES: u32 = 256;
const PIECE: usize = 4096;
const NO_MORE: u32 = 0x5555_0000;

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

/// The families, by one of their products: 7260, 7265 of the second batch, 8265 and 9260.
pub const FAMILIES: [u16; 4] = [0x08B1, 0x095A, 0x24FD, 0x2526];

/// How it is told each thing.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Family {
    First,
    Second,
    Third,
    Fourth,
}

fn family(product: u16) -> Family {
    match product {
        0x08B1..=0x08B4 => Family::First,
        0x095A | 0x095B | 0x3165 | 0x3166 | 0x24FB => Family::Second,
        0x24F3..=0x24F6 | 0x24FD => Family::Third,
        _ => Family::Fourth,
    }
}

/// How long each order is in the first two families, in the third one and in the last one. Nobody uses
/// those that are not in one.
const SIZES: [(u8, u8, [Option<usize>; 3]); 31] = [
    (1, 0x08, [Some(36), Some(36), Some(40)]),
    (1, 0x0C, [None, Some(88), Some(88)]),
    (1, 0x0D, [None, Some(1684), Some(1688)]),
    (1, 0x0E, [None, Some(8), Some(8)]),
    (1, 0x17, [Some(64); 3]),
    (1, 0x18, [Some(44), Some(48), Some(48)]),
    (1, 0x19, [Some(4); 3]),
    (1, 0x1D, [Some(12); 3]),
    (1, 0x1E, [Some(8); 3]),
    (1, 0x1F, [Some(68), Some(68), Some(52)]),
    (1, 0x28, [Some(148); 3]),
    (1, 0x29, [Some(36); 3]),
    (1, 0x2B, [Some(24); 3]),
    (1, 0x2C, [Some(48), Some(64), None]),
    (1, 0x4E, [Some(88); 3]),
    (1, 0x4F, [None, Some(144), Some(144)]),
    (1, 0x51, [Some(1772), None, None]),
    (1, 0x52, [Some(0), None, None]),
    (1, 0x6A, [Some(12); 3]),
    (1, 0x77, [Some(4); 3]),
    (1, 0x7E, [Some(4), None, None]),
    (1, 0x88, [Some(8); 3]),
    (1, 0x98, [Some(4); 3]),
    (1, 0x9B, [Some(8); 3]),
    (1, 0xA9, [Some(40); 3]),
    (1, 0xC8, [Some(28); 3]),
    (1, 0xD0, [Some(12); 3]),
    (1, 0xD1, [Some(92); 3]),
    (1, 0xD2, [Some(44); 3]),
    (1, 0xEE, [Some(32); 3]),
    (5, 0x00, [Some(4); 3]),
];

pub fn part(file: &mut Vec<u8>, kind: u32, body: &[u8]) {
    file.extend(kind.to_le_bytes());
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file.resize(file.len().next_multiple_of(4), 0);
}

type Sections = Vec<(u32, Vec<u8>)>;

/// The two programs of the file: the one that measures and the one that is used.
fn programs(family: Family) -> [Sections; 2] {
    let section = |at: u32, size: usize| {
        let byte = |place: usize| (place * 7 + at as usize / 256) as u8;
        (at, (0..size).map(byte).collect::<Vec<u8>>())
    };
    let next = (0xFFFF_CCCC, vec![0; 4]);
    let brought = (0xAAAA_BBBB, vec![0; 4]);
    let early = |more: usize| vec![section(0x80_0000, 5000 + more), section(0, 0x2_0004)];
    let late = |more: usize| {
        vec![
            section(0x40_4000, 700 + more),
            // This one goes in part where it can only be reached if it is told so.
            section(0x3_8000, 0x3_0000),
            next.clone(),
            section(0x40_5000, 696),
            section(0x45_8000, 9),
            brought.clone(),
            section(0x44_0000, 664),
            // Three groups, and the last one with five pages, the last of them cut.
            section(0x100_0000, 20 * PIECE + 100),
        ]
    };
    match family {
        Family::First | Family::Second => [early(0), early(4)],
        // The last one does not bring anything while it measures, nor separates its processors.
        Family::Fourth => [vec![section(0x40_4000, 712), section(0, 96)], late(4)],
        Family::Third => [late(0), late(4)],
    }
}

/// The versions of the orders, as the real files have them.
fn versions(family: Family) -> Vec<[u8; 4]> {
    let all: [(u8, [u8; 4]); 25] = [
        (0x08, [1, 1, 1, 2]),
        (0x0C, [0, 0, 2, 2]),
        (0x0D, [0, 0, 7, 8]),
        (0x0E, [0, 0, 1, 1]),
        (0x17, [0, 1, 1, 1]),
        (0x18, [7, 7, 10, 10]),
        (0x19, [2, 2, 2, 2]),
        (0x1C, [0, 5, 5, 6]),
        (0x1D, [0, 1, 1, 1]),
        (0x1E, [1, 1, 1, 1]),
        (0x28, [1, 3, 3, 4]),
        (0x29, [1, 2, 2, 2]),
        (0x2B, [1, 1, 1, 1]),
        (0x2C, [1, 1, 2, 2]),
        (0x4E, [1, 2, 3, 3]),
        (0x4F, [0, 0, 1, 1]),
        (0x51, [1, 1, 0, 0]),
        (0x6A, [0, 0, 1, 2]),
        (0x77, [6, 6, 6, 6]),
        (0x88, [2, 2, 3, 3]),
        (0x98, [1, 1, 1, 1]),
        (0x9B, [6, 6, 6, 6]),
        (0xA9, [1, 1, 1, 1]),
        (0xD1, [3, 3, 3, 3]),
        (0xD2, [0, 3, 3, 3]),
    ];
    // Only the last one says in which group they are.
    let group = u8::from(family == Family::Fourth);
    let own = all.map(|(code, all)| [code, group, all[family as usize], 0]);
    own.into_iter().filter(|one| one[2] != 0).collect()
}

pub fn file_of(product: u16) -> Vec<u8> {
    file_with(product, |_| {})
}

pub fn file_with(product: u16, change: impl Fn(&mut Vec<[u8; 4]>)) -> Vec<u8> {
    let family = family(product);
    let mut file = vec![0; 4];
    file.extend(0x0A4C_5749_u32.to_le_bytes());
    file.resize(88, 0);
    part(&mut file, 23, &0x0033_0018_u32.to_le_bytes());
    for (which, first) in [(0_u32, 0x51_u32), (1, 0x61)] {
        let own = [which, first, first + 1].map(u32::to_le_bytes).concat();
        part(&mut file, 22, &own);
    }
    let bits = |all: &[u32]| {
        let mut words = [0_u32; 4];
        for one in all {
            words[*one as usize / 32] |= 1 << (one % 32);
        }
        words
    };
    let changes = match family {
        Family::First | Family::Second => bits(&[9, 14]),
        Family::Third => bits(&[9, 14, 30, 32, 38]),
        Family::Fourth => bits(&[9, 14, 30, 32, 38, 41, 42]),
    };
    let abilities = match family {
        Family::First => bits(&[12]),
        Family::Second => bits(&[1, 12, 73, 74]),
        Family::Third => bits(&[1, 2, 9, 12, 73, 74]),
        Family::Fourth => bits(&[1, 2, 9, 12, 37, 44, 48, 73, 74]),
    };
    for (kind, words) in [(29, changes), (30, abilities)] {
        for (which, word) in words.into_iter().enumerate() {
            let own = [which as u32, word].map(u32::to_le_bytes).concat();
            part(&mut file, kind, &own);
        }
    }
    let mut all = versions(family);
    change(&mut all);
    part(&mut file, 48, &all.concat());
    for (kind, sections) in [20, 19].into_iter().zip(programs(family)) {
        for (at, data) in sections {
            part(&mut file, kind, &[&at.to_le_bytes()[..], &data].concat());
        }
    }
    file
}

/// What it is doing.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default)]
enum Program {
    #[default]
    None,
    Measures,
    Usual,
}

#[derive(Default)]
struct Rings {
    offered: u32,
    arrived: u32,
    /// Up to where it has read what it is given in each queue, of those that it has been told that
    /// there are.
    given: HashMap<u8, u32>,
}

/// A frame that has gone out: what was said of it, the frame, and with which number it was encrypted.
pub struct Out {
    pub about: Vec<u8>,
    pub frame: Vec<u8>,
    pub number: Option<u64>,
}

#[derive(Default)]
pub struct Fake {
    product: u16,
    pub registers: HashMap<u32, u32>,
    pub inside: HashMap<u32, u32>,
    pub now: u64,
    happened: u32,
    pub resets: u32,
    pub is_gone: bool,
    pub is_switched_off: bool,
    pub fails_to_start: u32,
    /// Its program is a real one, and it is only counted.
    pub is_real: bool,
    /// Those that it is told about, if they are not two to send and two to receive.
    pub antennas: Option<u32>,
    pub sections: Vec<(u32, usize)>,
    loaded: Vec<(u32, Vec<u8>)>,
    program: Program,
    rings: Rings,
    pieces: VecDeque<(u32, u32)>,
    out: VecDeque<Vec<u8>>,
    /// What it has written inside.
    pub parts: HashMap<u16, Vec<u8>>,
    /// Where what it brings from the computer is, and the queues that are open.
    brings: Vec<u32>,
    opened: BTreeSet<u8>,

    pub orders: Vec<((u8, u8), Vec<u8>)>,
    pub mute: Option<(u8, u8)>,
    pub refuses: Option<(u8, u8)>,
    measured: BTreeSet<u8>,
    is_ready: bool,
    pub places: HashMap<u32, Vec<u8>>,
    pub network: Option<Vec<u8>>,
    pub is_together: bool,
    pub asks: bool,
    pub peer: Option<(Mac, Vec<u8>)>,
    pub speeds: Option<Vec<u8>>,
    pub has_turns: bool,
    /// The number of the last time that it stayed, and whether it is still there.
    stays: u32,
    pub is_staying: bool,
    /// Those of what arrives, by what they are told that they are.
    pub keys: HashMap<u8, Vec<u8>>,
    pub management: Option<Vec<u8>>,
    pub search: Option<Vec<u8>>,

    pub sent: Vec<Out>,
    /// The number of the last one that was encrypted.
    number: u64,
    /// It does not say that it has finished with them.
    pub holds: bool,
    pub held: Vec<u8>,
    /// How each one goes: whether it arrives, and how many times it is repeated, by the first speed
    /// that it is tried with.
    pub air: Option<fn(u32) -> (bool, u8)>,
}

impl Fake {
    fn new(product: u16) -> Self {
        let mut fake = Self {
            product,
            ..Self::default()
        };
        let revision = match fake.family() {
            Family::First => 0x144,
            Family::Second => 0x210,
            Family::Third => 0x230,
            Family::Fourth => 0x321,
        };
        let registers = [
            (HOW, 0x0010_0F00),
            (0x004, 0x1234_5678),
            (0x03C, 0),
            (0x088, 0),
            (0x0A8, 0),
            (0x100, 0),
            (0x240, 0),
            (0x250, 0),
            (0x1E98, 0),
            (LOADED, 0),
            (REVISION, revision),
            (RADIO, 0x105 << 12),
        ];
        fake.registers.extend(registers);
        let inside = [
            (KEEPS, 0),
            (FURTHER, 0),
            (0x0300_2DA8, 0),
            (0x0300_2E48, 1),
            (ARE_OPEN, 0),
            (0x0300_3010, 0),
            (0x0300_4068, 0),
            (0x0300_3030, 0),
            (0x0302_00B0, 3 << 24),
            (PROCESSORS, 0b11 << 24),
            // The address that is written there.
            (0x0300_3080, 0x0211_2233),
            (0x0300_3084, 0x0000_4455),
        ];
        fake.inside.extend(inside);
        fake.parts = fake.written_inside();
        fake
    }

    fn family(&self) -> Family {
        family(self.product)
    }

    fn is_early(&self) -> bool {
        self.family() < Family::Third
    }

    /// The two bands, 802.11n and two antennas.
    fn written_inside(&self) -> HashMap<u16, Vec<u8>> {
        const ABOUT: u32 = 0b111;
        let is_there = |number: &u8| {
            (1..=13).contains(number) || (36..=64).contains(number) || (100..=140).contains(number)
        };
        let flags: Vec<u8> = channels(self.is_early())
            .flat_map(|number| [if is_there(&number) { 0b1001 } else { 0b1000 }, 0x0A])
            .collect();
        let write = |all: &mut Vec<u8>, at: usize, data: &[u8]| {
            all.resize(all.len().max(at + data.len()), 0xEE);
            all[at..at + data.len()].copy_from_slice(data);
        };
        let mut all = HashMap::new();
        let mut program = vec![0; 4];
        if self.is_early() {
            let mut chip = Vec::new();
            let [a, b, c, d, e, f] = OWN;
            write(&mut chip, 0x15 * 2, &[b, a, d, c, f, e]);
            write(&mut chip, 3000, &[1]);
            all.insert(0, chip);
            write(&mut program, 4, &ABOUT.to_le_bytes());
            write(&mut program, 0x40, &flags);
            // Exactly two pieces.
            write(&mut program, 4095, &[0]);
        } else {
            program[..2].copy_from_slice(&0xE40_u16.to_le_bytes());
            let mut laws = flags;
            write(&mut laws, 0x507 * 2, &[0b111, 0]);
            all.insert(3, laws);
            let mut radio = 0x3300_0000_u32.to_le_bytes().to_vec();
            radio.extend(ABOUT.to_le_bytes());
            all.insert(12, radio);
            let nobody = [0, 0, 0x02, 0xCC, 0xAA, 0xFF, 0xEE, 0x00];
            all.insert(11, nobody.into());
        }
        all.insert(1, program);
        all
    }

    /// It says something on its own.
    pub fn say(&mut self, group: u8, code: u8, data: &[u8]) {
        self.push([code, group, 0, 0x80], data);
    }

    fn push(&mut self, what: [u8; 4], data: &[u8]) {
        let size = (4 + data.len()) as u32 | 1 << 26;
        self.out
            .push_back([&size.to_le_bytes()[..], &what, data].concat());
    }

    pub fn hear(&mut self, heard: &Heard, frame: &[u8]) {
        let size = (frame.len() as u16).to_le_bytes();
        let [first, second] = heard.signal;
        let at = heard.at.to_le_bytes();
        if self.family() == Family::Fourth {
            // Those of the AX200.
            let mut about = vec![0xEE; 48];
            about[..2].copy_from_slice(&size);
            // It says how long the signature that it leaves is.
            let signature = if heard.state >> 8 & 7 == 2 { 4 << 4 } else { 0 };
            about[2..5].copy_from_slice(&[signature, 0, 0]);
            let mut frame = frame.to_vec();
            if heard.is_one_of_several {
                about[3] = 1 << 6;
                frame[16..22].reverse();
            }
            about[12..16].copy_from_slice(&heard.state.to_le_bytes());
            about[32..35].copy_from_slice(&[first, second, heard.channel]);
            about[36..40].copy_from_slice(&at);
            about.extend(frame);
            return self.say(0, 0xC1, &about);
        }
        let mut radio = vec![0xEE; 60];
        radio[1] = 20;
        radio[4..8].copy_from_slice(&at);
        radio[22..24].copy_from_slice(&[heard.channel, 0]);
        radio[28..31].copy_from_slice(&[first, second, 0]);
        self.say(0, 0xC0, &radio);
        let state = heard.state.to_le_bytes();
        self.say(0, 0xC1, &[&size[..], &[0; 2], frame, &state].concat());
    }

    pub fn finish_search(&mut self) {
        assert!(self.search.take().is_some());
        // Before, it says that it has finished a turn.
        if self.is_early() {
            self.say(0, 0xE7, &[0; 16]);
            self.say(0, 0x6D, &[0; 12]);
        } else {
            self.say(0, 0xB5, &[0; 16]);
            self.say(1, 0x0F, &[0; 16]);
        }
    }

    pub fn stop_staying(&mut self) {
        assert!(std::mem::take(&mut self.is_staying));
        self.say_stay(1 << 1);
    }

    fn say_stay(&mut self, what: u32) {
        // There is another one, which is not of anyone here.
        for which in [self.stays + 1, self.stays] {
            let own = [9, 9, which, 0, what, 1].map(u32::to_le_bytes).concat();
            self.say(0, 0x2A, &own);
        }
    }

    pub fn fall(&mut self) {
        self.happened |= 1 << 25;
        self.program = Program::None;
    }

    pub fn has(&self, group: u8, code: u8) -> Option<&Vec<u8>> {
        let mut all = self.orders.iter().rev();
        all.find(|one| one.0 == (group, code)).map(|one| &one.1)
    }

    fn reset(&mut self) {
        self.resets += 1;
        let kept = self.registers.get(&HOW).copied().unwrap();
        self.registers.insert(HOW, kept & !(1 << 22));
        self.registers.insert(STATE, 0);
        self.registers.insert(LOADED, 0);
        for own in [ARE_OPEN, SHARES_WORKS, PROCESSORS] {
            self.inside.insert(own, 0);
        }
        let old = std::mem::take(self);
        *self = Self {
            product: old.product,
            registers: old.registers,
            inside: old.inside,
            now: old.now,
            resets: old.resets,
            is_switched_off: old.is_switched_off,
            fails_to_start: old.fails_to_start,
            is_real: old.is_real,
            sections: old.sections,
            antennas: old.antennas,
            parts: old.parts,
            orders: old.orders,
            mute: old.mute,
            refuses: old.refuses,
            air: old.air,
            stays: old.stays,
            holds: old.holds,
            ..Self::default()
        };
    }

    /// What it answers to each order.
    fn obey(&mut self, group: u8, code: u8, data: &[u8]) -> Result<Vec<u8>, ()> {
        let family = self.family();
        let which = (family as usize).saturating_sub(1);
        let size = match (group, code) {
            (1, 0x6C) => Some(4 + usize::from(half(data, 2))),
            (2, 0x01) => (family == Family::Fourth).then_some(8),
            (4, 0x04) => (family != Family::First).then_some(20),
            _ => {
                let all = SIZES.iter().find(|one| (one.0, one.1) == (group, code));
                all.and_then(|one| one.2[which])
            }
        };
        let size = size.unwrap_or_else(|| panic!("nobody uses {group:x}.{code:x} in {family:?}"));
        assert_eq!(size, data.len(), "{group:x}.{code:x} in {family:?}");
        self.orders.push(((group, code), data.into()));
        let of_measuring = [(1, 0x9B), (1, 0x88), (1, 0xD1), (1, 0x98), (1, 0x6A)];
        match self.program {
            Program::Measures => assert!(of_measuring.contains(&(group, code))),
            _ => assert_ne!((group, code), (1, 0x88)),
        }
        const FINE: u32 = 0;
        const DONE: u32 = 1;
        let number = |value: u32| Ok(value.to_le_bytes().to_vec());
        match (group, code) {
            (1, 0x88) => return self.read_part(data),
            (1, 0x6A) => {
                let shares = matches!(self.product, 0x31DC);
                let antennas = self.antennas.unwrap_or(0x33);
                let is_one = word(data, 0) == antennas << 16 | 0x18 | u32::from(shares) << 31;
                assert!(is_one || self.is_real);
                let measures = self.program == Program::Measures;
                let first = if measures { 0x61 } else { 0x51 };
                if !self.is_real {
                    assert_eq!([word(data, 4), word(data, 8)], [first, first + 1]);
                }
                if measures {
                    self.measure();
                } else {
                    assert_eq!(self.measured.len(), 5);
                }
                self.is_ready = true;
            }
            (1, 0x6C) => {
                let (kind, own) = (half(data, 0), &data[4..]);
                assert!(!self.is_ready);
                // They go in order, from the first one.
                let expected = MEASURED[self.measured.len()];
                assert_eq!((kind, own), (expected.0, expected.1));
                self.measured.insert(self.measured.len() as u8);
            }
            (1, 0x4F) => {
                assert_eq!(
                    word(data, 0),
                    1 << 9 | 1 << 8 | self.pages_in_last(word(data, 0))
                );
                let count = word(data, 8);
                assert_eq!(word(data, 4), 15);
                assert!(
                    data[12 + 4 * (count as usize + 1)..]
                        .iter()
                        .all(|&one| one == 0)
                );
                let all = (0..=count as usize).map(|at| word(data, 12 + at * 4));
                self.brings = all.collect();
            }
            (1, 0x1D) => {
                assert_eq!(data[0], 0);
                assert_eq!(data[8..], [0; 4]);
                let opened = &data[1..8];
                // Its place has been said before opening it.
                assert_eq!(self.rings.given.get(&data[3]), Some(&0));
                match data[3] {
                    1 => assert_eq!(opened, [1, 8, 1, 1, 0, 5, 64]),
                    5 => assert_eq!(opened, [0, 0, 5, 1, 0, 1, 64]),
                    queue => panic!("nobody uses {queue}"),
                }
                self.opened.insert(data[3]);
            }
            (1, 0x08) => {
                let (which, action) = (word(data, 0), word(data, 4));
                assert!(self.asks && which < 3);
                assert_eq!(self.places.contains_key(&which), action == 2);
                assert!(action == 1 || action == 2);
                self.places.insert(which, data.into());
            }
            (1, 0x28) => {
                let action = word(data, 4);
                assert_eq!(self.network.is_some(), action != 1);
                assert!(action != 3 || !self.is_together);
                self.network = (action != 3).then(|| data.into());
            }
            (1, 0x2B) => {
                let action = word(data, 4);
                assert!(self.network.is_some() && self.places.len() == 3);
                assert_eq!(self.is_together, action == 3);
                assert!(action != 3 || self.peer.is_none() && !self.is_staying);
                assert_eq!([word(data, 0), word(data, 8), word(data, 20)], [0; 3]);
                assert_eq!([word(data, 12), word(data, 16)], [!0; 2]);
                self.is_together = action == 1;
                return number(FINE);
            }
            (1, 0x18) => return self.obey_peer(data).and_then(|()| number(DONE)),
            (1, 0x19) => {
                assert_eq!(word(data, 0), 0);
                self.peer.take().unwrap();
                assert!(self.held.is_empty());
                self.keys.clear();
                (self.speeds, self.management) = (None, None);
                return number(DONE);
            }
            (1, 0x4E) => {
                assert!(self.peer.is_some());
                assert_eq!(data[..4], [0; 4]);
                assert_eq!(data[8..20], [0, 0, 0, 0, 0xA0, 0x0F, 3, 0x3F, 0, 0, 0, 0]);
                assert_eq!(data[84..], [0; 4]);
                check_speeds(data);
                self.speeds = Some(data.into());
            }
            (1, 0x1E) => {
                // Only that queue, and until it is empty.
                assert_eq!(data, [1 << 5, 0, 0, 0, 1 << 1, 0, 0, 0]);
                let peer = &self.peer.as_ref().unwrap().1;
                assert_eq!(peer[20..28], [0, 16, 0, 0, 0, 16, 0, 0]);
                for at in std::mem::take(&mut self.held) {
                    self.answer(at, false, 0);
                }
            }
            (1, 0x29) => return self.obey_stay(data),
            (1, 0x2C) => {
                let each = if self.is_early() { 12 } else { 16 };
                let own = self.network.is_some() && word(data, 4) != 0;
                assert_eq!(data[..4], [0; 4]);
                assert_eq!(word(data, 4), if own { 128 } else { 0 });
                for other in 1..4 {
                    assert_eq!(
                        [word(data, other * each), word(data, other * each + 4)],
                        [!0, 0]
                    );
                }
                self.has_turns = own;
            }
            (1, 0x17) => {
                assert!(self.peer.is_some());
                let how = half(data, 2);
                let is_for_all = how >> 14 & 1;
                assert_eq!(data[..2], [0, is_for_all as u8]);
                // Only AES: that of TKIP is of the computer.
                assert_eq!(how & 0x3CFF, 2 | 1 << 3);
                assert_eq!(data[20..36], [0; 16]);
                assert_eq!(data[38..40], [0; 2]);
                assert_eq!(data[44..], [0; 20]);
                self.keys.insert(data[1], data.into());
                return number(DONE);
            }
            (1, 0x1F) => {
                assert!(self.peer.is_some() && word(data, 0) == 2);
                self.management = Some(data.into());
            }
            (1, 0x0D | 0x51) => {
                assert!(self.search.is_none() && self.asks);
                self.search = Some(data.into());
            }
            (1, 0x0E | 0x52) => match self.search {
                Some(_) => self.finish_search(),
                None => return Err(()),
            },
            (1, 0xC8) => {
                assert!(family != Family::First);
                assert_eq!(data[..4], [b'Z', b'Z', 0x10, 0]);
                let is_there = |one: &u8| ![7, 14].contains(one) && *one < 141;
                let flags: Vec<u32> = channels(self.is_early())
                    .map(|one| u32::from(is_there(&one)) | 0x100)
                    .collect();
                let mut all = vec![0; 12];
                all.extend((flags.len() as u32).to_le_bytes());
                flags.iter().for_each(|one| all.extend(one.to_le_bytes()));
                return Ok(all);
            }
            _ => {}
        }
        number(FINE)
    }

    /// Its signature and its pages, as they are in the file.
    fn brought(&self) -> [Vec<u8>; 2] {
        assert!(!self.is_early());
        if self.is_real {
            return [Vec::new(), Vec::new()];
        }
        let [_, usual] = programs(self.family());
        let mut last = usual.into_iter().rev().map(|one| one.1);
        let pages = last.next().unwrap();
        [last.next().unwrap(), pages]
    }

    fn pages_in_last(&self, says: u32) -> u32 {
        match self.is_real {
            true => says & 0xF,
            false => 5,
        }
    }

    fn read_part(&mut self, data: &[u8]) -> Result<Vec<u8>, ()> {
        let [which, at, size] = [2, 4, 6].map(|at| half(data, at));
        assert_eq!((data[0], data[1], size), (0, 0, 2048));
        let Some(part) = self.parts.get(&which) else {
            // It does not have it.
            return Ok([at, 0, which, 1].map(u16::to_le_bytes).concat());
        };
        let rest = part.get(usize::from(at)..).unwrap_or(&[]);
        if rest.is_empty() {
            return Err(());
        }
        let rest = &rest[..rest.len().min(2048)];
        let head = [at, rest.len() as u16, which, 0];
        Ok([&head.map(u16::to_le_bytes).concat(), rest].concat())
    }

    fn measure(&mut self) {
        // Its groups do not come in order.
        for (kind, data) in MEASURED.iter().rev() {
            let head = [*kind, data.len() as u16].map(u16::to_le_bytes).concat();
            self.say(0, 0x6B, &[&head[..], data].concat());
        }
        self.say(0, 0x04, &[]);
    }

    fn obey_peer(&mut self, data: &[u8]) -> Result<(), ()> {
        let changes = data[0] == 1;
        if data[16] == 1 {
            // Who asks.
            assert!(!changes && !self.asks && self.opened.contains(&1));
            assert_eq!((half(data, 2), word(data, 4)), (0xFFFF, 4));
            assert_eq!(data[8..16], [0; 8]);
            assert_eq!((data[17], word(data, 40)), (0, 1 << 1));
            assert_eq!(data[35], if self.is_early() { 0 } else { 4 });
            self.asks = true;
            return Ok(());
        }
        assert!(self.is_together && self.opened.contains(&5));
        assert_eq!((data[16], word(data, 4), data[35]), (0, 0, 0));
        let mac = data[8..14].try_into().unwrap();
        match &mut self.peer {
            None => {
                assert!(!changes && data[17] == 0);
                self.peer = Some((mac, data.into()));
            }
            Some(peer) => {
                assert!(changes && mac == [0; 6]);
                peer.1 = data.into();
            }
        }
        // It is sent to by that queue, and never several in a row. When it only stops, that does not
        // change.
        if !changes || data[17] != 0 {
            assert_eq!((half(data, 2), word(data, 40)), (0xFFFF, 1 << 5));
            assert_eq!(data[17], if changes { 1 << 7 | 1 << 1 } else { 0 });
        }
        Ok(())
    }

    fn obey_stay(&mut self, data: &[u8]) -> Result<Vec<u8>, ()> {
        assert!(self.is_together && word(data, 0) == 0);
        let is_new = word(data, 4) == 1;
        if is_new {
            assert!(!self.is_staying);
            let words: Vec<_> = (2..8).map(|at| word(data, at * 4)).collect();
            let interval = word(self.network.as_ref().unwrap(), 29 * 4);
            assert_eq!(words[..5], [0, 0, interval / 2, 0, 1]);
            assert_eq!(words[5], 9 * interval);
            assert_eq!(
                (data[32], data[33], half(data, 34)),
                (1, 0, 0b1000_0000_0011)
            );
            self.stays += 7;
        } else {
            assert_eq!((word(data, 4), word(data, 8)), (3, self.stays));
            assert!(self.is_staying);
        }
        self.is_staying = is_new;
        if is_new {
            self.say_stay(1 << 0);
        }
        Ok([0, 0, self.stays, 0].map(u32::to_le_bytes).concat())
    }

    /// What it says of a frame that it has sent, or lost.
    pub fn answer(&mut self, at: u8, has_arrived: bool, repeated: u8) {
        let mut answer = vec![0; 44];
        (answer[0], answer[3]) = (1, repeated);
        answer[36] = if has_arrived { 1 } else { 0x83 };
        // It counts further than its ring.
        let next = u32::from(at.wrapping_add(1)) | 0x300;
        answer[40..44].copy_from_slice(&next.to_le_bytes());
        self.push([0x1C, 0, at, 5], &answer);
    }

    pub fn let_go(&mut self) {
        for at in std::mem::take(&mut self.held) {
            self.answer(at, true, 0);
        }
    }
}

/// How it has them in order.
fn channels(is_early: bool) -> Box<dyn Iterator<Item = u8>> {
    match is_early {
        true => Box::new(
            (1..=14)
                .chain((36..=64).step_by(4))
                .chain((100..=144).step_by(4))
                .chain((149..=165).step_by(4)),
        ),
        false => Box::new(
            (1..=14)
                .chain((36..=144).step_by(4))
                .chain((149..=181).step_by(4)),
        ),
    }
}

/// What it measures, in the order in which it has to be told it afterwards.
const MEASURED: [(u16, &[u8]); 5] = [
    (1, b"how it is"),
    (2, b"channels"),
    (4, &[0, 0, 5, 5]),
    (4, &[1, 0, 6, 6, 6, 6]),
    (5, &[0, 0, 7, 7]),
];

/// The first ones are the best, and none is of a speed that does not exist.
fn check_speeds(data: &[u8]) {
    let all: Vec<_> = (0..16).map(|at| word(data, 20 + at * 4)).collect();
    let is_both = |speed: u32| speed >> 14 & 3 == 3;
    let both = all.iter().take_while(|&&one| is_both(one)).count();
    assert_eq!(usize::from(data[5]), both);
    assert!(all[both..].iter().all(|&one| !is_both(one)));
    for &one in &all {
        let (is_new, is_oldest) = (one >> 8 & 1 != 0, one >> 9 & 1 != 0);
        let own = (one & 0xFF) as u8;
        assert_ne!(one >> 14 & 3, 0);
        match (is_new, is_oldest) {
            (true, false) => assert!(if is_both(one) { 8..16 } else { 0..8 }.contains(&own)),
            (false, true) => assert!([10, 20, 55, 110].contains(&own)),
            (false, false) => assert!([13, 15, 5, 7, 9, 11, 1, 3].contains(&own)),
            _ => panic!("{one:x}"),
        }
    }
    let speeds: Vec<_> = all.iter().map(|&one| speed(one)).collect();
    assert!(speeds.is_sorted_by(|a, b| a >= b), "{speeds:?}");
}

/// How fast it is, in hundreds of Kb/s.
pub fn speed(one: u32) -> u32 {
    const NEW: [u32; 8] = [65, 130, 195, 260, 390, 520, 585, 650];
    let own = one & 0xFF;
    if one >> 8 & 1 != 0 {
        let short = one >> 13 & 1;
        return NEW[own as usize % 8] * (own / 8 + 1) * (9 + short) / 9;
    }
    match own {
        10 | 20 | 55 | 110 => own,
        13 => 60,
        15 => 90,
        5 => 120,
        7 => 180,
        9 => 240,
        11 => 360,
        1 => 480,
        3 => 540,
        _ => panic!("{one:x}"),
    }
}

/// What is said of a frame.
#[derive(Clone, Copy)]
pub struct Heard {
    pub is_one_of_several: bool,
    pub state: u32,
    pub signal: [u8; 2],
    pub channel: u8,
    pub at: u32,
}

pub const WHOLE: u32 = 0b11;
pub const DECRYPTED: u32 = 2 << 8 | 1 << 5 | 1 << 6 | 1 << 11;

impl Default for Heard {
    fn default() -> Self {
        Self {
            is_one_of_several: false,
            state: WHOLE,
            signal: [50, 0],
            channel: 36,
            at: 1000,
        }
    }
}

pub struct Board {
    pub fake: Rc<RefCell<Fake>>,
    memory: Vec<u8>,
}

impl Board {
    fn at(address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared");
        assert!((at as usize) < MEMORY, "that is not shared");
        at as usize
    }

    fn fake(&self) -> RefMut<'_, Fake> {
        self.fake.borrow_mut()
    }

    fn has_new_arrivals(&self) -> bool {
        self.fake().family() == Family::Fourth
    }

    fn state(&self) -> u32 {
        let fake = self.fake.borrow();
        let state = fake.registers.get(&STATE).copied().unwrap_or(0);
        let works = state >> 2 & 1;
        let is_on = u32::from(!fake.is_switched_off) << 27;
        state | works | is_on
    }

    /// Where the rings of what arrives are: what it is offered, what it has used and its turn.
    fn arrivals(&self) -> [usize; 3] {
        let fake = self.fake.borrow();
        if fake.family() == Family::Fourth {
            assert_eq!(
                fake.inside[&0x0300_9820],
                1 << 31 | 4 << 16 | 7 << 24 | 9 << 20
            );
            assert_eq!(fake.inside[&0x0300_980C], 1 << 16 | 1);
            return [0x0300_8000, 0x0300_8100, 0x0300_8200].map(|one| {
                assert_eq!(fake.inside[&(one + 4)], 0);
                Self::at(fake.inside[&one])
            });
        }
        let expected = 1 << 31 | 8 << 20 | 1 << 12 | 1 << 2 | 0x11 << 4;
        assert_eq!(fake.registers[&0x1C00], expected);
        let own = |register, shift| Self::at(fake.registers[&register] << shift);
        [own(0x1BC4, 8), 0, own(0x1BC0, 4)]
    }

    fn count(&self) -> u32 {
        if self.has_new_arrivals() { 512 } else { 256 }
    }

    fn move_piece(&mut self) {
        let mut fake = self.fake();
        let [target, source, size] = [TARGET, SOURCE, SIZE].map(|one| fake.registers[&one]);
        assert_eq!(fake.registers[&0x1E28], 1 << 20 | 1 << 12 | 0b11);
        assert_eq!(fake.registers[&RESET] & 1 << 7, 0);
        assert!((1..=0x2_0000).contains(&size));
        let is_further = (0x4_0000..0x5_8000).contains(&target);
        assert_eq!(fake.inside[&FURTHER] & 1 != 0, is_further);
        let own = Self::at(source);
        let data = self.memory[own..own + size as usize].to_vec();
        match fake.loaded.last_mut() {
            Some((at, all)) if *at + all.len() as u32 == target && all.len() % 0x2_0000 == 0 => {
                all.extend(data);
            }
            _ => fake.loaded.push((target, data)),
        }
        fake.happened |= 1 << 27;
    }

    /// It has everything, and begins.
    fn run(&mut self) {
        let mut fake = self.fake();
        let loaded = std::mem::take(&mut fake.loaded);
        if fake.fails_to_start > 0 {
            fake.fails_to_start -= 1;
            return;
        }
        let all = programs(fake.family()).map(|sections| {
            let is_mark = |at: u32| [0xFFFF_CCCC, 0xAAAA_BBBB].contains(&at);
            // What it brings from the computer is not loaded.
            let own = sections.into_iter().take_while(|one| one.0 != 0xAAAA_BBBB);
            own.filter(|one| !is_mark(one.0)).collect::<Vec<_>>()
        });
        fake.program = if fake.is_real {
            let measures = !fake.sections.is_empty();
            fake.sections = loaded.iter().map(|one| (one.0, one.1.len())).collect();
            match measures {
                false => Program::Measures,
                true => Program::Usual,
            }
        } else if loaded == all[0] {
            Program::Measures
        } else {
            assert!(loaded == all[1]);
            Program::Usual
        };
        let mut about = vec![0; 64];
        about[..2].copy_from_slice(&0xCAFE_u16.to_le_bytes());
        about[20..24].copy_from_slice(&0x0080_1000_u32.to_le_bytes());
        about[40..44].copy_from_slice(&SHARES.to_le_bytes());
        if !fake.is_early() {
            about[60..64].copy_from_slice(&0x0080_2000_u32.to_le_bytes());
        }
        fake.say(0, 0x01, &about);
    }

    /// Takes the pieces that it has been offered.
    fn take_pieces(&mut self, limit: u32) {
        assert_eq!(limit % 8, 0);
        let count = self.count();
        assert!(limit < count);
        let [ring, _, _] = self.arrivals();
        while self.fake().rings.offered != limit {
            let at = self.fake().rings.offered;
            let (number, address) = if self.has_new_arrivals() {
                let note = ring + at as usize * 8;
                assert_eq!(word(&self.memory, note + 4), 0);
                let note = word(&self.memory, note);
                (note & 0xFFF, note & !0xFFF)
            } else {
                (at + 1, word(&self.memory, ring + at as usize * 4) << 8)
            };
            assert!((1..=count).contains(&number));
            assert_eq!(word(&self.memory, Self::at(address)), NO_MORE);
            let mut fake = self.fake();
            assert!(!fake.pieces.iter().any(|one| one.1 == address));
            fake.pieces.push_back((number, address));
            fake.rings.offered = (at + 1) % count;
        }
    }

    /// Puts what it has to say where there is room for it, as much as fits in each piece.
    fn give(&mut self) {
        let count = self.count();
        while !self.fake().out.is_empty() {
            let mut fake = self.fake();
            let next = (fake.rings.arrived + 1) % count;
            let Some((number, address)) = fake.pieces.pop_front() else {
                return;
            };
            let mut data = Vec::new();
            while let Some(packet) = fake.out.front() {
                if data.len() + packet.len() > PIECE {
                    assert!(!data.is_empty(), "it is too long");
                    break;
                }
                data.extend(fake.out.pop_front().unwrap());
                data.resize(data.len().next_multiple_of(64), 0xEE);
            }
            let at = fake.rings.arrived as usize;
            fake.rings.arrived = next;
            drop(fake);
            data.truncate(PIECE);
            if data.len() < PIECE {
                data.extend(NO_MORE.to_le_bytes());
            }
            let own = Self::at(address);
            self.memory[own..own + data.len()].copy_from_slice(&data);
            let [_, arrived, turn] = self.arrivals();
            if self.has_new_arrivals() {
                let used = arrived + at * 4;
                self.memory[used..used + 4].copy_from_slice(&(number | 0xAB_0000).to_le_bytes());
            }
            let value = next as u16 | 0x4000;
            self.memory[turn..turn + 2].copy_from_slice(&value.to_le_bytes());
        }
    }

    /// The pieces of something that it has been given, with where the first one is.
    fn read_note(&self, queue: u32, at: u32) -> (u32, Vec<Vec<u8>>) {
        let fake = self.fake.borrow();
        assert!(fake.registers[&0x1D00] == 1 << 31 | 1 << 3);
        let ring = Self::at(fake.registers[&(0x19D0 + 4 * queue)] << 8);
        let note = &self.memory[ring + at as usize * 128..][..128];
        assert_eq!(note[..3], [0; 3]);
        let one = |at: usize| {
            let address = word(note, 4 + at * 6);
            let about = half(note, 8 + at * 6);
            assert_eq!(about & 0xF, 0);
            let own = Self::at(address);
            assert!(about > 0);
            self.memory[own..own + usize::from(about >> 4)].to_vec()
        };
        let count = usize::from(note[3]);
        (word(note, 4), (0..count).map(one).collect())
    }

    /// How much there is in a place, as who shares out the queues is told it.
    fn size(&self, queue: u32, at: u32) -> u16 {
        let sizes = Self::at(self.fake.borrow().inside[&SHARES_SIZES] << 10);
        let own = sizes + queue as usize * 640;
        let size = half(&self.memory, own + at as usize * 2);
        if at < 64 {
            assert_eq!(half(&self.memory, own + 512 + at as usize * 2), size);
        }
        size
    }

    fn take(&mut self, queue: u32, limit: u32) {
        assert!(limit < PLACES);
        let own = queue as u8;
        let fake = self.fake();
        let is_open = match queue {
            0 => fake.inside[&ARE_OPEN] & 1 != 0,
            _ => fake.opened.contains(&own),
        };
        drop(fake);
        if !is_open {
            // It is only being told where it starts.
            assert_eq!(limit, 0);
            self.fake().rings.given.insert(own, 0);
            return;
        }
        assert_eq!(self.fake().inside[&SHARES_WORKS], 0xFF);
        loop {
            let at = self.fake().rings.given[&own];
            if at == limit {
                return;
            }
            self.fake().rings.given.insert(own, (at + 1) % PLACES);
            match queue {
                0 => self.take_order(at),
                5 => self.take_frame(at),
                _ => panic!("nobody uses {queue}"),
            }
        }
    }

    fn take_order(&mut self, at: u32) {
        let (_, pieces) = self.read_note(0, at);
        assert_eq!(self.size(0, at), 2);
        let whole = pieces.concat();
        assert_eq!(pieces[0].len(), whole.len().min(20));
        let [code, group, number, queue, low, high, _, version] = whole[..8] else {
            panic!("it is cut");
        };
        assert_eq!((number, queue, version), (at as u8, 0, 0));
        let data = &whole[8..];
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        let mut fake = self.fake();
        assert!(
            !fake.is_early() || fake.registers[&STATE] & 1 << 3 != 0,
            "it sleeps"
        );
        if fake.mute == Some((group, code)) || fake.program == Program::None {
            return;
        }
        if fake.refuses == Some((group, code)) {
            return fake.push([code, group | 0x40, number, 0], &[0; 4]);
        }
        let before = fake.out.len();
        let answer = fake.obey(group, code, data);
        // It answers before saying what happens because of it.
        let news = fake.out.split_off(before);
        match answer {
            Ok(answer) => fake.push([code, group, number, 0], &answer),
            Err(()) => fake.push([code, group | 0x40, number, 0], &[0; 4]),
        }
        fake.out.extend(news);
        let is_real = fake.is_real;
        let brings = std::mem::take(&mut fake.brings);
        drop(fake);
        if let Some((signature, pages)) = brings.split_first()
            && !is_real
        {
            let [own, all] = self.fake().brought();
            let read = |address: &u32, size: usize| {
                assert_eq!(address % 8, 0);
                let at = Self::at(address << 12);
                self.memory[at..at + size].to_vec()
            };
            assert!(read(signature, own.len()) == own);
            assert_eq!(pages.len(), 3);
            for (page, data) in pages.iter().zip(all.chunks(8 * PIECE)) {
                assert!(read(page, data.len()) == data);
            }
        }
    }

    fn take_frame(&mut self, at: u32) {
        const ABOUT: usize = 56;
        const SECRET: usize = 8;
        let (address, pieces) = self.read_note(5, at);
        let whole = pieces.concat();
        assert_eq!(whole[..4], [0x1C, 0, at as u8, 5]);
        let (about, rest) = whole[4..].split_at(ABOUT);
        let header: usize = if rest[0] == 0x88 { 26 } else { 24 };
        let filled = header.next_multiple_of(4);
        let is_filled = filled != header;
        assert_eq!(half(about, 2), u16::from(is_filled) << 13);
        assert_eq!(word(about, 4) >> 20 & 1 != 0, is_filled);
        assert_eq!([pieces[0].len(), pieces[1].len()], [20, 40 + filled]);
        // It has where to write about it.
        assert_eq!((word(about, 44), about[48]), (address + 12, 0));
        assert_eq!((word(about, 8), word(about, 40)), (0, !0));
        let size = header + rest.len() - filled;
        assert_eq!(usize::from(half(about, 0)), size);
        let secret = about[17] != 0;
        let more = 8 + if secret { 8 } else { 0 };
        assert_eq!(usize::from(self.size(5, at)), (size + more).div_ceil(4));

        let mut body = &rest[filled..];
        let mut number = None;
        let mut fake = self.fake();
        assert_eq!(secret, rest[1] & 0x40 != 0);
        if secret {
            let start;
            (start, body) = body.split_at(SECRET);
            assert_eq!((about[17], start[2], start[3]), (2, 0, 1 << 5));
            let own = fake.keys.get(&0).expect("it has no key");
            assert_eq!(about[20..36], own[4..20]);
            let all = [
                start[0], start[1], start[4], start[5], start[6], start[7], 0, 0,
            ];
            let own = u64::from_le_bytes(all);
            // None is used twice.
            assert!(own > fake.number);
            fake.number = own;
            number = Some(own);
        }
        assert!(fake.peer.is_some());
        let frame = [&rest[..header], body].concat();
        let chooses = word(about, 4) & 1 << 4 != 0;
        let first = match chooses {
            true => word(fake.speeds.as_ref().unwrap(), 20),
            false => word(about, 12),
        };
        fake.sent.push(Out {
            about: about.into(),
            frame,
            number,
        });
        if fake.holds {
            fake.held.push(at as u8);
        } else {
            let (has_arrived, repeated) = match fake.air {
                Some(air) if chooses => air(first),
                _ => (true, 0),
            };
            fake.answer(at as u8, has_arrived, repeated);
        }
    }
}

impl Slot for Board {
    fn read(&mut self, register: u32) -> u32 {
        let limit = registers(self.fake().product);
        assert!(register.is_multiple_of(4) && u64::from(register) < limit);
        if self.fake().is_gone {
            return !0;
        }
        let state = self.state();
        let mut fake = self.fake();
        match register {
            STATE => state,
            HAPPENED => fake.happened,
            0x1C44 => 1 << 24,
            0x1EB0 => 0xFF << 16,
            READ => {
                let at = fake.registers[&READ_AT];
                assert!(state & 1 << 3 != 0 || at == KEEPS, "it sleeps");
                match at {
                    0x0300_9808 => 1 << 31,
                    _ => *fake.inside.get(&at).unwrap_or_else(|| panic!("{at:#x}")),
                }
            }
            MEMORY_READ => {
                assert!(state & 1 << 3 != 0);
                let at = fake.registers[&MEMORY_AT];
                fake.registers.insert(MEMORY_AT, at + 4);
                match at {
                    0x0080_1000 | 0x0080_2000 => 1,
                    0x0080_1004 => 0x34,
                    0x0080_2004 => 0x2010_1234,
                    _ => panic!("{at:#x} is not of the faults"),
                }
            }
            RESET => fake.registers.get(&RESET).copied().unwrap_or(0),
            _ => *fake
                .registers
                .get(&register)
                .unwrap_or_else(|| panic!("{register:#x}")),
        }
    }

    fn write(&mut self, register: u32, value: u32) {
        let limit = registers(self.fake().product);
        assert!(register.is_multiple_of(4) && u64::from(register) < limit);
        if self.fake().is_gone {
            return;
        }
        let state = self.state();
        let mut fake = self.fake();
        match register {
            HAPPENED => fake.happened &= !value,
            STATE => {
                assert_eq!(value & !0x0800_000D, 0);
                fake.registers.insert(STATE, value & 0b1100);
            }
            RESET if value & 1 << 7 != 0 => {
                fake.reset();
                fake.registers.insert(RESET, 0);
            }
            RESET if value == 0 => {
                assert!(fake.is_early() && !fake.loaded.is_empty());
                drop(fake);
                self.run();
            }
            RESET => {
                assert_eq!(value, 1 << 9);
                fake.registers.insert(RESET, 1 << 8 | 1 << 9);
            }
            WRITTEN => {
                let at = fake.registers[&WRITE_AT];
                assert!(state & 1 << 3 != 0 || at == KEEPS, "it sleeps");
                fake.inside.insert(at, value);
            }
            MEMORY_WRITTEN => {
                assert!(state & 1 << 3 != 0);
                let at = fake.registers[&MEMORY_WRITE_AT];
                assert!((SHARES + 0x600..SHARES + 0x808).contains(&at));
                fake.registers.insert(MEMORY_WRITE_AT, at + 4);
            }
            MOVES if value != 0 => {
                assert_eq!(value, 1 << 31 | 1 << 20);
                assert!(state & 1 << 3 != 0);
                drop(fake);
                self.move_piece();
            }
            LOADED => {
                assert!(!fake.is_early() && fake.inside[&PROCESSORS] == 1 << 24);
                fake.registers.insert(LOADED, value);
                drop(fake);
                if value == !0 {
                    self.run();
                }
            }
            EARLY_OFFERED | LATE_OFFERED => {
                assert_eq!(register == LATE_OFFERED, fake.family() == Family::Fourth);
                drop(fake);
                if value != 0 {
                    self.take_pieces(value);
                } else {
                    let is_new = self.fake().rings.offered == 0;
                    if !is_new {
                        self.take_pieces(value);
                    }
                }
            }
            SENT => {
                drop(fake);
                self.take(value >> 8, value & 0xFF);
            }
            _ => {
                fake.registers.insert(register, value);
            }
        }
    }

    fn address(&self) -> u32 {
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        assert_eq!(at % 4, 0);
        let has_program = self.fake().program != Program::None;
        if has_program && !self.fake().is_gone {
            self.give();
        }
        word(&self.memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        assert_eq!(at % 4, 0);
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl Clock for Board {
    fn now(&self) -> u64 {
        self.fake.borrow().now
    }

    fn rest(&mut self, _: u64) {
        self.fake().now += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake().now += milliseconds;
    }
}

/// A card that has just been turned on.
pub fn off(product: u16) -> (Chip<Board>, Rc<RefCell<Fake>>) {
    assert_eq!(START as usize % ALIGNMENT, 0);
    let fake = Rc::new(RefCell::new(Fake::new(product)));
    let board = Board {
        fake: fake.clone(),
        memory: vec![0xEE; MEMORY],
    };
    (Chip::new(board, product, true), fake)
}

/// And one that already works.
pub fn started(product: u16) -> (Chip<Board>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(product);
    chip.start(&file_of(product), None).unwrap();
    (chip, fake)
}
