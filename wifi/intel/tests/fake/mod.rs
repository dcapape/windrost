//! A made-up card that only does what it is told if it is told as the real one needs it, and that does
//! not touch the memory that it has not been given. What is known of the real one is what the OpenBSD
//! driver does with it: this checks that ours does the same.

// Each test uses a part of it.
#![allow(dead_code)]

use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_intel::{ALIGNMENT, Chip, Clock, MEMORY, Slot, registers};

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
/// Where the memory is, for the card.
const START: u32 = 0x1234_5000;

const HOW: u32 = 0x000;
const HAPPENED: u32 = 0x008;
const RESET: u32 = 0x020;
const STATE: u32 = 0x024;
const REVISION: u32 = 0x028;
const TABLE: u32 = 0x040;
const RADIO: u32 = 0x09C;
const MEMORY_AT: u32 = 0x40C;
const MEMORY_READ: u32 = 0x41C;
const WRITE_AT: u32 = 0x444;
const READ_AT: u32 = 0x448;
const WRITTEN: u32 = 0x44C;
const READ: u32 = 0x450;
const SENT: u32 = 0x460;
const OFFERED: u32 = 0x1C80;

/// Those of the new family.
const NEW_TABLE: u32 = 0x118;
const LOADER: u32 = 0x120;
const LOADER_SIZE: u32 = 0x128;
const LATENCY_SAID: u32 = 0x0DC;
const HAPPENED_APART: u32 = 0x2808;
const NEW_RUN: u32 = 0x03D0_5C44;
const NEW_CALL: u32 = 0x03D0_5C04;
const NEW_RINGS_STATE: u32 = 0x03D0_7824;

/// Those from further inside, as they are asked for.
pub const RUN: u32 = 0x0300_5C44;
pub const KEEPS: u32 = 0x0300_3440;
pub const PROTECTION: u32 = 0x0300_4D00;
const RINGS_STATE: u32 = 0x0300_9808;

const PIECES: u32 = 512;
const PLACES: u32 = 256;
const PIECE: usize = 4096;
const NO_MORE: u32 = 0x5555_0000;

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

/// How it is told things: each one is like the previous one, with something else that is different.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Family {
    /// The AX200 and the AX201.
    #[default]
    First,
    /// The AX210 and the AX211.
    New,
    /// The last ones of the AX211, which are told of a network in several orders.
    Apart,
    /// The BE ones, which also wake up in another way.
    Newest,
}

/// The tests that all the families have in common are gone through several times, and this says which one
/// it is.
pub fn family() -> Family {
    match env!("CARGO_CRATE_NAME") {
        "new_family" => Family::New,
        "apart_family" => Family::Apart,
        "newest_family" => Family::Newest,
        _ => Family::First,
    }
}

/// It uses the frames and the loader of the AX210.
pub fn is_new() -> bool {
    family() >= Family::New
}

/// It is told of a network in several orders.
pub fn is_apart() -> bool {
    family() >= Family::Apart
}

/// It has the orders for the queues and for the keys that only that family has.
pub fn has_others() -> bool {
    family() == Family::New
}

/// The product of the one that is whole in its slot, or of the only one that there is.
pub fn whole() -> u16 {
    match family() {
        Family::First => 0x2723,
        Family::New => 0x2725,
        Family::Apart => 0x7E40,
        Family::Newest => 0x272B,
    }
}

/// Those of the ones that are told of a network in several orders. The orders of the access point do not
/// say theirs.
const APART_VERSIONS: [(u8, u8, u8, u8); 12] = [
    (0x0, 0xC1, 99, 5),
    (0x1, 0x08, 5, 0),
    (0x1, 0x0D, 17, 0),
    (0x1, 0x1C, 10, 7),
    (0x1, 0x77, 7, 0),
    (0x1, 0xC8, 1, 6),
    (0x3, 0x05, 2, 0),
    (0x3, 0x08, 2, 0),
    (0x3, 0x09, 2, 0),
    (0x3, 0xFB, 99, 3),
    (0xC, 0xFE, 99, 1),
    (0x5, 0x18, 1, 0),
];
/// Those that they no longer have.
const GONE: [(u8, u8); 6] = [
    (0x1, 0x17),
    (0x1, 0x18),
    (0x1, 0x19),
    (0x1, 0x1D),
    (0x1, 0x28),
    (0x1, 0x2B),
];

/// Those of the new family that are written in another way, or that are not in the other one.
const NEW_VERSIONS: [(u8, u8, u8, u8); 8] = [
    (0x0, 0xC1, 99, 5),
    (0x1, 0x08, 3, 0),
    (0x1, 0x17, 3, 0),
    (0x1, 0x1C, 10, 7),
    (0x1, 0x1D, 2, 2),
    (0x1, 0xC8, 1, 6),
    (0x5, 0x16, 1, 1),
    (0xC, 0xFE, 99, 1),
];

/// The versions that the real files have.
const VERSIONS: [(u8, u8, u8, u8); 33] = [
    (0x0, 0x01, 99, 6),
    (0x0, 0xC1, 99, 4),
    (0x1, 0x08, 4, 0),
    (0x1, 0x0C, 5, 0),
    (0x1, 0x0D, 15, 0),
    (0x1, 0x0E, 1, 0),
    (0x1, 0x18, 12, 2),
    (0x1, 0x19, 2, 0),
    (0x1, 0x1C, 9, 7),
    (0x1, 0x1E, 2, 1),
    (0x1, 0x28, 5, 0),
    (0x1, 0x2B, 2, 1),
    (0x1, 0x6A, 3, 0),
    (0x1, 0x77, 6, 0),
    (0x1, 0x98, 1, 0),
    (0x1, 0x9B, 6, 0),
    (0x1, 0xA9, 1, 0),
    (0x1, 0xC8, 1, 5),
    (0x1, 0xD0, 1, 0),
    (0x1, 0xD1, 3, 0),
    (0x1, 0xD2, 4, 0),
    (0x1, 0xEE, 3, 0),
    (0x2, 0x01, 2, 0),
    (0x3, 0x05, 1, 0),
    (0x3, 0xFB, 99, 2),
    (0x4, 0x04, 1, 0),
    (0x5, 0x08, 2, 0),
    (0x5, 0x0F, 4, 0),
    (0x5, 0x16, 2, 1),
    (0x5, 0x17, 3, 2),
    (0x5, 0x18, 1, 0),
    (0xC, 0x00, 1, 0),
    (0xC, 0x02, 1, 4),
];

/// How long each order is, for those that are used.
const SIZES: [(u8, u8, usize); 38] = [
    (0x1, 0x08, 32),
    (0x1, 0x0C, 12),
    (0x1, 0x0D, 1940),
    (0x1, 0x0E, 8),
    (0x1, 0x17, 76),
    (0x1, 0x18, 48),
    (0x1, 0x19, 4),
    (0x1, 0x1D, 24),
    (0x1, 0x1E, 8),
    (0x1, 0x1F, 52),
    (0x1, 0x28, 148),
    (0x1, 0x2B, 28),
    (0x1, 0x6A, 28),
    (0x1, 0x77, 4),
    (0x1, 0x98, 4),
    (0x1, 0x9B, 8),
    (0x1, 0xA9, 40),
    (0x1, 0xC8, 28),
    (0x1, 0xD0, 12),
    (0x1, 0xD1, 92),
    (0x1, 0xD2, 60),
    (0x1, 0xEE, 32),
    (0x2, 0x01, 8),
    (0x2, 0x03, 4),
    (0x3, 0x05, 24),
    (0x3, 0x08, 52),
    (0x3, 0x09, 208),
    (0x3, 0x0A, 96),
    (0x3, 0x0C, 4),
    (0x4, 0x04, 20),
    (0x5, 0x08, 32),
    (0x5, 0x0F, 28),
    (0x5, 0x16, 16),
    (0x5, 0x17, 36),
    (0x5, 0x18, 80),
    (0xC, 0x00, 4),
    (0xC, 0x02, 4),
    (0x0, 0x00, 0),
];

/// The sections of each part, which are not alike.
pub fn program() -> [Vec<Vec<u8>>; 3] {
    let section = |which: usize, at: usize, size: usize| {
        let byte = |place: usize| (place * 7 + at * 31 + which * 101) as u8;
        (0..size).map(byte).collect::<Vec<u8>>()
    };
    let sizes: [&[usize]; 3] = [&[32768, 100, 4096], &[5, 32768], &[32768, 32768, 4097, 12]];
    let mut which = 0;
    sizes.map(|sizes| {
        which += 1;
        let all = sizes.iter().enumerate();
        all.map(|(at, &size)| section(which, at, size)).collect()
    })
}

pub fn part(file: &mut Vec<u8>, kind: u32, body: &[u8]) {
    file.extend(kind.to_le_bytes());
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file.resize(file.len().next_multiple_of(4), 0);
}

/// What is run first in the new family.
pub fn loader() -> Vec<u8> {
    (0..5001).map(|at| (at * 3 + 1) as u8).collect()
}

/// What is said of the radio of several cards: that of the first one is not for this chip, and the
/// second one is, but for another maker of computers.
pub fn radio_file() -> Vec<u8> {
    let mut file = Vec::new();
    let mut one = |allowed: [u32; 3], chips: &[[u16; 2]], what: &[&[u8]]| {
        part(&mut file, 64, &allowed.map(u32::to_le_bytes).concat());
        part(&mut file, 65, b"more");
        for chip in chips {
            part(&mut file, 58, &chip.map(u16::to_le_bytes).concat());
        }
        for what in what {
            part(&mut file, 19, &[&[1, 2, 3, 4], *what].concat());
        }
        part(&mut file, 19, &0xDDDD_EEEE_u32.to_le_bytes());
    };
    let own = match family() {
        Family::Apart => [0x44, 0x10D],
        Family::Newest => [0x47, 0x112],
        _ => [0x42, 0x10D],
    };
    one(ALLOWED, &[[0x37, 0x10D]], &[b"another chip"]);
    one([1, 2, 4], &[own], &[b"another one"]);
    one(ALLOWED, &[[0x37, 0x10D], own], &[b"it is ", b"this one"]);
    one(ALLOWED, &[own], &[b"too late"]);
    file
}

/// What it says that it is allowed to be.
pub const ALLOWED: [u32; 3] = [1, 2, 3];

pub fn file_with(change: impl Fn(&mut (u8, u8, u8, u8))) -> Vec<u8> {
    file_of(family(), change)
}

pub fn file_of(family: Family, change: impl Fn(&mut (u8, u8, u8, u8))) -> Vec<u8> {
    let is_new = family >= Family::New;
    let mut file = vec![0; 4];
    file.extend(0x0A4C_5749_u32.to_le_bytes());
    file.resize(88, 0);
    part(&mut file, 23, &0x0033_0018_u32.to_le_bytes());
    part(&mut file, 6, &512_u32.to_le_bytes());
    part(
        &mut file,
        22,
        &[0, 0x51, 0x52].map(u32::to_le_bytes).concat(),
    );
    part(&mut file, 30, &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
    // Those that are told of a network in several orders are also told of their radio in parts.
    let takes_parts = u8::from(family >= Family::Apart);
    let abilities = [0xEE | takes_parts, 0xFA, 0x7F, 0xBF];
    part(&mut file, 30, &[&[1, 0, 0, 0], &abilities[..]].concat());
    if is_new {
        part(&mut file, 52, &loader());
    }
    let mut versions = Vec::new();
    let mut all = Vec::from(VERSIONS);
    let (own, gone): (&[_], &[_]) = match family {
        Family::First => (&[], &[]),
        Family::New => (&NEW_VERSIONS, &[(5, 0x17), (5, 0x18)]),
        _ => (&APART_VERSIONS, &GONE),
    };
    let same = |one: &(u8, u8, u8, u8), at: (u8, u8)| (one.0, one.1) == at;
    all.retain(|one| {
        let is_other = own.iter().any(|new| same(new, (one.0, one.1)));
        !is_other && !gone.iter().any(|&gone| same(one, gone))
    });
    all.extend(own);
    if family == Family::Newest {
        let laws = all.iter_mut().find(|one| same(one, (1, 0xC8)));
        laws.unwrap().3 = 8;
    }
    for mut one in all {
        change(&mut one);
        versions.extend([one.1, one.0, one.2, one.3]);
    }
    part(&mut file, 48, &versions);
    for (which, sections) in program().iter().enumerate() {
        if which > 0 {
            let mark = [0xFFFF_CCCC_u32, 0xAAAA_BBBB][which - 1];
            part(&mut file, 19, &[mark.to_le_bytes(), [0; 4]].concat());
        }
        for section in sections {
            part(&mut file, 19, &[&[0, 0, 0x40, 0][..], section].concat());
        }
    }
    file
}

pub fn file() -> Vec<u8> {
    file_with(|_| {})
}

/// What it has already been told, in order.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default)]
enum Program {
    #[default]
    None,
    /// It has its program, but it still has nowhere to say it.
    Loaded,
    Works,
    Begun,
    Ready,
}

#[derive(Default)]
struct Rings {
    offered: u32,
    arrived: u32,
    turn: u32,
    orders: u32,
}

/// One of the queues of the frames: where its notes and its sizes are, and up to which one it has read.
#[derive(Clone, Copy)]
pub struct Queue {
    notes: u32,
    sizes: u32,
    turn: u32,
}

#[derive(Default)]
pub struct Fake {
    is_new: bool,
    family: Family,
    pub registers: HashMap<u32, u32>,
    pub inside: HashMap<u32, u32>,
    pub now: u64,
    happened: u32,
    pub resets: u32,
    pub is_gone: bool,
    pub is_switched_off: bool,
    /// How many times it does not get ready when it is asked to.
    pub deaf: u32,
    /// How many times it is asked before it says that it has its program.
    pub late: u32,
    /// The next ones to start do not start.
    pub fails_to_start: u32,
    /// Its program is a real one, and it is only counted.
    pub is_real: bool,
    /// What it is allowed to be, and what it has been told of its radio, if it has already been told to
    /// go on.
    pub allowed_to_be: [u32; 3],
    pub radio: Option<Vec<u8>>,
    waits: bool,
    /// It does not say that it has its loader, which it is asked all the time.
    pub hides_loader: bool,
    pub asked: u32,
    pub sections: [usize; 3],

    program: Program,
    has_said: bool,
    rings: Rings,
    /// The pieces that it has and has not used, by their number and where they are.
    pieces: VecDeque<(u32, u32)>,
    pub has_own_memory: bool,
    /// It uses the last one that it has been given, and not the first one.
    pub is_messy: bool,
    /// It puts several things in each piece.
    pub is_together: bool,
    out: VecDeque<Vec<u8>>,

    pub orders: Vec<((u8, u8), Vec<u8>)>,
    /// It does not answer to this one, or it does not want it.
    pub mute: Option<(u8, u8)>,
    pub refuses: Option<(u8, u8)>,
    /// It only knows this, and what is allowed where it is.
    pub about: u32,
    pub allowed: Vec<u8>,
    pub place: Option<Vec<u8>>,
    pub reception: Vec<u8>,
    pub network: Option<Vec<u8>>,
    pub is_together_with: bool,
    /// How it met the access point, and what it has been told of it later.
    pub peer: Option<(Mac, Vec<u8>)>,
    /// What joins the card to the network, for those that are told it apart.
    pub join: Option<Vec<u8>>,
    /// By the priority of what goes through them: that of the rest is the fifteenth.
    pub queues: HashMap<u8, Queue>,
    /// Those that come in a row, by the number that it has given them, and their priority.
    pub rows: HashMap<u32, u8>,
    /// Where the next queue starts.
    pub starts_at: u32,
    pub is_staying: bool,
    /// Those of each kind and number: what they protect, and what they are.
    pub keys: HashMap<(u32, u32), Vec<u8>>,
    /// The search in progress ends when it is told so.
    pub search: Option<Vec<u8>>,

    /// The frames that have gone out, with what was said of them.
    pub sent: Vec<(Vec<u8>, Vec<u8>)>,
    /// It does not say that it has finished with them.
    pub holds: bool,
}

impl Fake {
    fn new(family: Family) -> Self {
        let is_new = family >= Family::New;
        let mut fake = Self {
            is_new,
            family,
            // The two bands, 802.11n, and what it knows of the laws.
            about: 0b111,
            allowed: (1..=13)
                .chain((36..=64).step_by(4))
                .chain((100..=140).step_by(4))
                .collect(),
            ..Self::default()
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
        ];
        fake.registers.extend(registers);
        let (revision, radio) = match family {
            Family::First => (0x341, 0x10A),
            Family::New => (0x420, 0x10D),
            Family::Apart => (0x441, 0x10D),
            Family::Newest => (0x472, 0x112),
        };
        // It has not been given another address, whose place is the second one.
        let own = if family == Family::Newest {
            0x30
        } else {
            0x380
        };
        let registers = [
            (REVISION, revision),
            (RADIO, radio << 12),
            (own + 8, 0),
            (own + 12, 0),
            (own, 0x0211_2233),
            (own + 4, 0x0000_4455),
        ];
        fake.registers.extend(registers);
        // The new one is not asked about any of this.
        if !is_new {
            let inside = [(KEEPS, 0), (PROTECTION, 0), (0x0300_3458, 0)];
            fake.inside.extend(inside);
        }
        fake
    }

    /// After how many its counts of what is sent start again.
    fn lap(&self) -> u32 {
        if self.is_new { 1 << 16 } else { PLACES }
    }

    /// It says something on its own.
    pub fn say(&mut self, group: u8, code: u8, data: &[u8]) {
        self.push([code, group, 0, 0x80], data);
    }

    fn push(&mut self, what: [u8; 4], data: &[u8]) {
        // The upper bits are its own.
        let size = (4 + data.len()) as u32 | 1 << 26;
        self.out
            .push_back([&size.to_le_bytes()[..], &what, data].concat());
    }

    pub fn push_raw(&mut self, packet: Vec<u8>) {
        self.out.push_back(packet);
    }

    /// A frame that has arrived, with what is said of it: whether it is filled or comes with others,
    /// which one of them it is, how it was encrypted, the signal and the channel.
    pub fn hear(&mut self, heard: &Heard, frame: &[u8]) {
        let (size, signal, time) = if self.is_new {
            (64, 40, 44)
        } else {
            (48, 32, 36)
        };
        let mut about = vec![0xEE; size];
        let size = frame.len() as u16;
        about[..2].copy_from_slice(&size.to_le_bytes());
        about[2] = heard.checks << 4;
        about[3] = heard.flags;
        about[4] = heard.which;
        about[12..16].copy_from_slice(&heard.state.to_le_bytes());
        let [first, second] = heard.signal;
        about[signal..signal + 3].copy_from_slice(&[first, second, heard.channel]);
        about[time..time + 4].copy_from_slice(&heard.at.to_le_bytes());
        about.extend(frame);
        self.say(0, 0xC1, &about);
    }

    pub fn finish_search(&mut self) {
        assert!(self.search.take().is_some());
        self.say(1, 0x0F, &[0; 16]);
    }

    pub fn stop_staying(&mut self) {
        assert!(std::mem::take(&mut self.is_staying));
        self.say(3, 0xFB, &stays(0));
    }

    /// Its program fails.
    pub fn fall(&mut self) {
        self.happened |= 1 << 25;
        self.program = Program::None;
    }

    pub fn switch(&mut self, is_on: bool) {
        self.is_switched_off = !is_on;
        self.happened |= 1 << 7;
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
        self.happened = 0;
        self.program = Program::None;
        self.rings = Rings::default();
        self.pieces.clear();
        self.out.clear();
        (self.place, self.network, self.peer) = (None, None, None);
        self.join = None;
        self.search = None;
        self.queues.clear();
        self.rows.clear();
        (self.is_together_with, self.is_staying) = (false, false);
        self.keys.clear();
        (self.waits, self.radio, self.asked) = (false, None, 0);
    }

    /// Opens the queue of the frames, and says which one it is and where it starts.
    fn open(&mut self, traffic: u8, notes: u32, sizes: u32) -> Vec<u8> {
        assert!(self.peer.is_some() && !self.queues.contains_key(&traffic));
        assert_eq!((sizes % 64, notes % 256), (0, 0));
        let turn = self.starts_at;
        self.queues.insert(traffic, Queue { notes, sizes, turn });
        let [low, high] = (turn as u16).to_le_bytes();
        vec![number_of(traffic), 0, 0, 0, low, high, 0, 0]
    }

    /// What it answers to each order.
    fn obey(&mut self, group: u8, code: u8, data: &[u8]) -> Vec<u8> {
        let size = SIZES.iter().find(|one| (one.0, one.1) == (group, code));
        let size = size.unwrap_or_else(|| panic!("nobody uses {group:x}.{code:x}"));
        assert_eq!(size.2, data.len(), "{group:x}.{code:x}");
        self.orders.push(((group, code), data.into()));
        let needed = match (group, code) {
            (2, 3) => Program::Works,
            (0xC, 0) => Program::Begun,
            _ => Program::Ready,
        };
        assert!(
            self.program >= needed,
            "it is not ready for {group:x}.{code:x}"
        );
        const FINE: u32 = 0;
        const DONE: u32 = 1;
        let number = |value: u32| value.to_le_bytes().to_vec();
        let action = |at: usize| word(data, at);
        let is_apart = self.family >= Family::Apart;
        match (group, code) {
            (1, 0x18 | 0x19 | 0x28 | 0x2B) if is_apart => panic!("it no longer has it"),
            (3, 0x08 | 0x09 | 0x0A | 0x0C) if !is_apart => panic!("it does not have it yet"),
            (3, 0x08) => {
                assert_eq!(word(data, 0), 0);
                assert_eq!(self.network.is_some(), action(4) != 1);
                assert!(action(4) != 3 || self.join.is_none());
                self.network = (action(4) != 3).then(|| data.into());
            }
            (3, 0x09) => {
                assert!(self.network.is_some());
                assert_eq!([word(data, 4), word(data, 8)], [0; 2]);
                let action = action(0);
                assert_eq!(self.join.is_some(), action != 1);
                assert_eq!(word(data, 12), if action == 2 { 0 } else { !0 });
                assert!(action != 2 || self.place.is_some());
                // It can only be forgotten once it is not used, and used once it has a channel.
                let was_open = self.join.as_ref().is_some_and(|one| word(one, 28) == 1);
                assert!(action != 3 || !was_open && self.peer.is_none());
                let changes = word(data, 24);
                assert!(changes & 1 != 0 || (word(data, 28) == 1) == was_open);
                assert_eq!(changes & !0b1_1111, 0);
                self.join = (action != 3).then(|| data.into());
                self.is_together_with = action == 2 && word(data, 28) == 1;
            }
            (3, 0x0A) => {
                assert!(self.is_together_with);
                assert_eq!([word(data, 0), word(data, 4), word(data, 24)], [0; 3]);
                assert_eq!(data[8..16], data[16..24]);
                let mac = data[8..14].try_into().unwrap();
                self.peer = Some((mac, data.into()));
            }
            (3, 0x0C) => {
                assert_eq!(data, [0; 4]);
                assert!(self.queues.is_empty() && self.rows.is_empty());
                self.peer.take().unwrap();
                self.keys.clear();
            }
            (2, 3) => {
                assert_eq!(data, [2, 0, 0, 0]);
                assert!(!self.waits);
                self.program = Program::Begun;
            }
            (0xC, 0) => {
                self.say(1, 0x04, &[0; 4]);
                self.program = Program::Ready;
            }
            (0xC, 2) => return self.tell_all(),
            (1, 0xC8) => return self.tell_laws(data),
            (1, 0x08) => {
                assert_eq!(word(data, 0), 0);
                assert_eq!(self.place.is_some(), action(4) != 1);
                assert!(action(4) != 3 || self.network.is_none());
                self.place = (action(4) != 3).then(|| data.into());
            }
            (5, 0x08) => {
                assert!(self.place.is_some());
                self.reception = data.into();
            }
            (1, 0x28) => {
                assert_eq!(self.network.is_some(), action(4) != 1);
                assert!(action(4) != 3 || !self.is_together_with);
                self.network = (action(4) != 3).then(|| data.into());
            }
            (1, 0x2B) => {
                assert!(self.place.is_some() && self.network.is_some());
                assert_eq!(self.is_together_with, action(4) == 3);
                assert!(action(4) != 3 || self.peer.is_none());
                assert_eq!([word(data, 8), word(data, 20)], [0; 2]);
                assert_eq!([word(data, 12), word(data, 16)], [!0; 2]);
                self.is_together_with = action(4) == 1;
                return number(FINE);
            }
            (1, 0x18) => {
                assert!(self.is_together_with);
                let mac = data[8..14].try_into().unwrap();
                match (&mut self.peer, data[0]) {
                    (peer @ None, 0) => *peer = Some((mac, data.into())),
                    (Some(peer), 1) => peer.1 = data.into(),
                    _ => panic!("there is one already, or none"),
                }
                return number(DONE);
            }
            (1, 0x19) => {
                assert!(self.queues.is_empty() && self.rows.is_empty());
                self.peer.take().unwrap();
                self.keys.clear();
                return number(DONE);
            }
            (1, 0x1E) => {
                assert_eq!(data[..6], [0, 0, 0, 0, 0xFF, 0xFF]);
                // It is only emptied when nothing else can come in, if it can be told so.
                let peer = &self.peer.as_ref().unwrap().1;
                assert!(is_apart || peer[20..28] == [0, 16, 0, 0, 0, 16, 0, 0]);
            }
            (5, 0x17 | 0x18) if self.family == Family::New => panic!("it has others"),
            (1, 0x17 | 0x1D | 0x1F) if self.family != Family::New => panic!("it has others"),
            (1, 0x1D) => {
                // Only for the access point.
                assert!(data[0] == 0 && [0, 15].contains(&data[1]));
                if half(data, 2) == 0 {
                    assert_eq!(data[4..], [0; 20]);
                    assert!(self.queues.remove(&data[1]).is_some());
                    return vec![0; 8];
                }
                assert_eq!([half(data, 2), half(data, 4), half(data, 6)], [1, 5, 0]);
                assert_eq!([word(data, 12), word(data, 20)], [0; 2]);
                return self.open(data[1], word(data, 16), word(data, 8));
            }
            // They are kept as the other family is told them, to look at them in the same way.
            (1, 0x17) => {
                assert!(self.peer.is_some());
                let how = u32::from(half(data, 2));
                let which = how >> 8 & 3;
                // Only that of everyone can be of TKIP.
                let cipher = how & 7;
                assert!(cipher == 2 || cipher == 3 && how >> 14 & 1 == 1);
                assert_eq!(how & 0x3CF8, 1 << 3);
                let is_for_all = how >> 14 & 1;
                assert_eq!(data[..2], [0, is_for_all as u8]);
                assert!(data[36..52].iter().all(|&one| one == 0));
                assert!(data[68..].iter().all(|&one| one == 0));
                assert!(cipher == 3 || data[52..68] == [0; 16]);
                let kind = cipher | is_for_all << 6 | (how >> 15) << 5;
                self.keys.insert(
                    (kind, which),
                    [&data[4..36], &data[52..68], &[0; 16]].concat(),
                );
                return number(DONE);
            }
            (1, 0x1F) => {
                assert!(self.peer.is_some());
                assert_eq!((word(data, 0), word(data, 40)), (2, 0));
                let key = [&data[4..36], &[0; 16], &data[44..52], &[0; 8]].concat();
                self.keys.insert((2 | 1 << 6 | 1 << 5, word(data, 36)), key);
            }
            (5, 0x17) if word(data, 0) == 0 => {
                assert_eq!([word(data, 4), word(data, 12)], [1, 0]);
                assert!([0, 15].contains(&word(data, 8)));
                assert_eq!([word(data, 16), word(data, 24), word(data, 32)], [5, 0, 0]);
                let (sizes, notes) = (word(data, 20), word(data, 28));
                return self.open(data[8], notes, sizes);
            }
            (5, 0x17) => {
                assert_eq!([word(data, 0), word(data, 4)], [1, 1]);
                assert!(self.queues.remove(&data[8]).is_some());
            }
            (5, 0x16) if word(data, 0) == 0 => {
                assert!(self.peer.is_some());
                assert_eq!((word(data, 4), &data[9..12]), (1, &[0; 3][..]));
                let is_there = self.rows.values().any(|&one| one == data[8]);
                assert!(!is_there && self.rows.insert(7, data[8]).is_none());
                return number(7);
            }
            (5, 0x16) => {
                assert_eq!(word(data, 0), 2);
                let row = match self.family == Family::New {
                    true => word(data, 4),
                    false => {
                        assert_eq!(word(data, 4), 1);
                        let mut all = self.rows.iter();
                        *all.find(|one| u32::from(*one.1) == word(data, 8))
                            .unwrap()
                            .0
                    }
                };
                assert!(self.rows.remove(&row).is_some());
            }
            (3, 0x05) => {
                assert!(self.is_together_with);
                assert_eq!(self.is_staying, action(4) == 3);
                self.is_staying = action(4) == 1;
                self.say(3, 0xFB, &stays(self.is_staying.into()));
            }
            (5, 0x18) => {
                assert!(self.peer.is_some());
                assert_eq!([word(data, 0), word(data, 4)], [1, 1]);
                let which = (word(data, 12), word(data, 8));
                self.keys.insert(which, data[16..].into());
            }
            (1, 0x0D) => {
                assert!(self.search.is_none());
                self.search = Some(data.into());
            }
            (1, 0x0E) => self.finish_search(),
            _ => {}
        }
        number(FINE)
    }

    fn tell_all(&mut self) -> Vec<u8> {
        let mut all = vec![0; 468];
        let mut write =
            |at: usize, value: u32| all[at..at + 4].copy_from_slice(&value.to_le_bytes());
        write(8, self.about);
        write(12, 0b11);
        write(16, 0b11);
        write(20, 1);
        write(24, 110);
        for (at, flags) in self.flags().into_iter().enumerate() {
            write(28 + at * 4, flags);
        }
        all
    }

    /// First, what it has written inside; and then, what is allowed in this country.
    fn flags(&self) -> Vec<u32> {
        let order = (1..=14).chain((36..=144).step_by(4));
        let order = order.chain((149..=181).step_by(4));
        let flags = |number| u32::from(self.allowed.contains(&number)) * 0b1001;
        order.map(flags).collect()
    }

    fn tell_laws(&mut self, data: &[u8]) -> Vec<u8> {
        assert_eq!(data[..4], [b'Z', b'Z', 0x10, 0]);
        // Here the one that is in the middle of the first band is not.
        self.allowed.retain(|&number| number != 7);
        let flags = self.flags();
        // It depends on the radio, which has a program of its own.
        let is_newest = self.registers[&RADIO] >> 12 & 0xFFF == 0x112;
        let mut all = vec![0; if is_newest { 20 } else { 16 }];
        // The new one also says those of the third band, after these.
        let flags = [&flags[..], &vec![1; if self.is_new { 59 } else { 0 }]].concat();
        all.extend((flags.len() as u32).to_le_bytes());
        flags.iter().for_each(|one| all.extend(one.to_le_bytes()));
        all
    }
}

/// Which number each queue has.
fn number_of(traffic: u8) -> u8 {
    if traffic == 0 { 2 } else { 1 }
}

fn stays(starts: u32) -> Vec<u8> {
    [0, 1, starts, 0].map(u32::to_le_bytes).concat()
}

/// What is said of a frame.
#[derive(Clone, Copy)]
pub struct Heard {
    pub flags: u8,
    pub which: u8,
    pub checks: u8,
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
            flags: 0,
            which: 0,
            checks: 0,
            state: WHOLE,
            signal: [50, 0],
            channel: 36,
            at: 1000,
        }
    }
}

/// Where each ring is, and which piece is the next one that it is going to use.
struct Used {
    offered: usize,
    arrived: usize,
    turn: usize,
    orders: usize,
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

    /// An address of those that it is given, which are twice as long.
    fn long(&self, at: usize) -> u32 {
        assert_eq!(word(&self.memory, at + 4), 0);
        word(&self.memory, at)
    }

    fn state(&self) -> u32 {
        let fake = self.fake.borrow();
        let state = fake.registers.get(&STATE).copied().unwrap_or(0);
        if fake.family == Family::Newest {
            let is_awake = u32::from(state & (1 << 6 | 1 << 21) == 1 << 6 | 1 << 21) << 20;
            let is_still = (state >> 29 & 1) << 28;
            return state | is_awake | is_still | u32::from(!fake.is_switched_off) << 27;
        }
        let works = state >> 2 & 1;
        let is_on = u32::from(!fake.is_switched_off) << 27;
        state | works | is_on
    }

    fn table(&self) -> usize {
        let fake = self.fake.borrow();
        let table = if fake.is_new { NEW_TABLE } else { TABLE };
        assert_eq!(fake.registers[&(table + 4)], 0);
        Self::at(fake.registers[&table])
    }

    fn used(&self) -> Used {
        let table = self.table();
        let at = |at: usize| Self::at(self.long(at));
        if self.fake.borrow().is_new {
            return Used {
                offered: at(at(table + 88) + 48),
                arrived: at(table + 60),
                turn: at(table + 16),
                orders: at(table + 52),
            };
        }
        Used {
            offered: at(table + 24),
            arrived: at(table + 32),
            turn: at(table + 40),
            orders: at(table + 48),
        }
    }

    /// The new one reads first its loader, and that one the rest.
    fn run_new(&mut self) {
        let table = self.table();
        let registers = self.fake().registers.clone();
        assert_eq!(registers[&HOW] >> 1 & 1, 1);
        assert_eq!(registers[&(LOADER + 4)], 0);
        let (own, size) = (
            Self::at(registers[&LOADER]),
            registers[&LOADER_SIZE] as usize,
        );
        let is_real = self.fake().is_real;
        assert!(is_real || self.memory[own..own + size] == loader());
        assert_eq!(
            [word(&self.memory, table), word(&self.memory, table + 4)],
            [0; 2]
        );
        assert_eq!(word(&self.memory, table + 40), 0);
        // 256 orders and 512 pieces.
        assert_eq!(word(&self.memory, table + 68), 5 | 9 << 16);
        assert!(
            self.memory[table + 72..table + 88]
                .iter()
                .all(|&one| one == 0)
        );
        assert_eq!(word(&self.memory, table + 96), 1660);
        let about = Self::at(self.long(table + 8));
        assert!(self.memory[about..about + 4096].iter().all(|&one| one == 0));
        assert_eq!(Self::at(self.long(table + 24)), about + 2048);
        assert_eq!(Self::at(self.long(table + 32)), about + 3072);
        let used = self.used();
        for (address, by) in [
            (used.offered, 256),
            (used.arrived, 256),
            (used.turn, 16),
            (used.orders, 256),
        ] {
            assert_eq!(address % by, 0);
        }
        assert_eq!(word(&self.memory, used.turn), 0);

        let more = Self::at(self.long(table + 88));
        let how = [0, 4].map(|at| word(&self.memory, more + at));
        // The halves of the newest ones only say inside of which batch they are.
        let batch = match registers[&REVISION] >> 4 {
            0x46 | 0x4B => 1,
            _ => 0,
        };
        assert_eq!(how, [registers[&REVISION] & 0xFFFF | batch, 415]);
        let has_own = self.fake().has_own_memory;
        let expected = 1 << 16 | 1 << 17 | 3 << 18 | u32::from(has_own) << 1;
        assert_eq!(word(&self.memory, more + 8), expected);
        for at in (12..48).chain(56..124).step_by(4) {
            assert_eq!(word(&self.memory, more + at), 0, "{at}");
        }
        self.check_program(more, [636, 124, 1148]);
    }

    /// Its parts, one after another, and nothing after the last one.
    fn check_program(&mut self, table: usize, lists: [usize; 3]) {
        let is_real = self.fake().is_real;
        let expected = program();
        for (which, list) in lists.into_iter().enumerate() {
            let all: Vec<_> = (0..64).map(|at| self.long(table + list + at * 8)).collect();
            let count = all.iter().take_while(|&&address| address != 0).count();
            assert!(all[count..].iter().all(|&address| address == 0));
            assert!(all[..count].is_sorted());
            self.fake().sections[which] = count;
            if is_real {
                continue;
            }
            assert_eq!(count, expected[which].len());
            for (section, address) in expected[which].iter().zip(all) {
                assert_eq!(address as usize % ALIGNMENT, 0);
                let own = Self::at(address);
                assert!(self.memory[own..own + section.len()] == section[..]);
            }
        }
    }

    /// It goes on with what it has been told of its radio, or without it.
    fn go_on(&mut self) {
        let more = Self::at(self.long(self.table() + 88));
        let size = word(&self.memory, more + 24) as usize;
        let family = self.fake().family;
        let radio = (size > 0).then(|| {
            let own = Self::at(self.long(more + 16));
            if family < Family::Apart {
                return self.memory[own..own + size].to_vec();
            }
            // Where each part is. How long each one is, is not said: only all of them together.
            let all = (0..64).map(|at| self.long(own + at * 8));
            let all: Vec<_> = all.take_while(|&one| one != 0).collect();
            assert!((1..64).contains(&all.len()) && all.is_sorted());
            if self.fake().is_real {
                return vec![0; size];
            }
            let sizes: Vec<_> = [6, 8].into_iter().chain([0; 62]).collect();
            let parts = all.into_iter().zip(sizes);
            let parts = parts.map(|(at, size)| &self.memory[Self::at(at)..Self::at(at) + size]);
            let all = parts.collect::<Vec<_>>().concat();
            assert_eq!(all.len(), size);
            all
        });
        let mut fake = self.fake();
        assert!(std::mem::take(&mut fake.waits));
        fake.radio = radio;
        fake.say(0xC, 0xFE, &[0; 4]);
    }

    /// Reads its program, if everything that it needs is where it says.
    fn run(&mut self) {
        let is_new = self.fake().is_new;
        if is_new {
            self.run_new();
        } else {
            self.run_old();
        }
        let mut fake = self.fake();
        if fake.fails_to_start > 0 {
            fake.fails_to_start -= 1;
            return;
        }
        fake.program = Program::Loaded;
        fake.has_said = false;
    }

    fn run_old(&mut self) {
        let table = self.table();
        let revision = self.fake().registers[&REVISION];
        assert_eq!(word(&self.memory, table), revision & 0xFFFF);
        assert_eq!(word(&self.memory, table + 4), 448);
        // Long notes, 512 places and pieces of 4 KB.
        assert_eq!(word(&self.memory, table + 8), 1 << 8 | 9 << 4 | 4 << 9);
        assert_eq!(self.memory[table + 56], 5);
        let used = [24, 32, 40, 48].map(|at| self.long(table + at));
        for (address, by) in used.into_iter().zip([256, 256, 16, 256]) {
            assert_eq!(address % by, 0);
        }
        let turn = Self::at(used[2]);
        assert_eq!(word(&self.memory, turn), 0);
        self.check_program(table, [704, 192, 1216]);
    }

    /// Takes the pieces that it has been offered.
    fn take_pieces(&mut self, limit: u32) {
        assert_eq!(limit % 8, 0);
        assert!(limit < PIECES);
        let ring = self.used().offered;
        let is_new = self.fake().is_new;
        while self.fake().rings.offered != limit {
            let at = self.fake().rings.offered;
            let (number, address) = if is_new {
                let note = ring + at as usize * 16;
                (self.long(note), self.long(note + 8))
            } else {
                let note = self.long(ring + at as usize * 8);
                (note & 0xFFF, note & !0xFFF)
            };
            assert!((1..=PIECES).contains(&number));
            assert_eq!(word(&self.memory, Self::at(address)), NO_MORE);
            let mut fake = self.fake();
            assert!(
                !fake
                    .pieces
                    .iter()
                    .any(|one| one.0 == number || one.1 == address)
            );
            fake.pieces.push_back((number, address));
            fake.rings.offered = (at + 1) % PIECES;
        }
        let mut fake = self.fake();
        if fake.program == Program::Loaded {
            fake.program = Program::Works;
            let mut about = vec![0; 188];
            about[..2].copy_from_slice(&0xCAFE_u16.to_le_bytes());
            about[20..24].copy_from_slice(&0x0045_0000_u32.to_le_bytes());
            about[108..112].copy_from_slice(&0x0080_0000_u32.to_le_bytes());
            let allowed = fake.allowed_to_be;
            about[116..128].copy_from_slice(&allowed.map(u32::to_le_bytes).concat());
            fake.waits = allowed != [0; 3];
            fake.say(0, 0x01, &about);
        }
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        while !self.fake().out.is_empty() {
            let mut fake = self.fake();
            // A full ring would be like an empty one.
            let next = (fake.rings.arrived + 1) % PIECES;
            let piece = match fake.is_messy {
                true => fake.pieces.pop_back(),
                false => fake.pieces.pop_front(),
            };
            let Some((number, address)) = piece else {
                return;
            };
            let mut data = Vec::new();
            let mut goes_on = false;
            if fake.is_new {
                // Only one in each piece, and what does not fit goes on in the next one.
                data = fake.out.pop_front().unwrap();
                if data.len() > PIECE {
                    let rest = data.split_off(PIECE);
                    fake.out.push_front(rest);
                    goes_on = true;
                }
            }
            while !fake.is_new
                && let Some(packet) = fake.out.front()
            {
                let fits = data.len() + packet.len() <= PIECE;
                if !data.is_empty() && !(fits && fake.is_together) {
                    break;
                }
                assert!(fits, "it is too long");
                data.extend(fake.out.pop_front().unwrap());
                data.resize(data.len().next_multiple_of(64), 0xEE);
            }
            let at = fake.rings.arrived as usize;
            let (is_new, family) = (fake.is_new, fake.family);
            fake.rings.arrived = next;
            drop(fake);
            data.truncate(PIECE);
            if data.len() < PIECE {
                data.extend(NO_MORE.to_le_bytes());
            }
            let own = Self::at(address);
            self.memory[own..own + data.len()].copy_from_slice(&data);
            let Used { arrived, turn, .. } = self.used();
            let (used, note) = match is_new {
                true if family == Family::Newest => (
                    arrived + at * 4,
                    number | u32::from(goes_on) << 16 | 0xAA << 17,
                ),
                true => (
                    arrived + at * 32 + 4,
                    number | u32::from(goes_on) << 16 | 0xAA << 16,
                ),
                false => (arrived + at * 4, number | 0xAB_0000),
            };
            self.memory[used..used + 4].copy_from_slice(&note.to_le_bytes());
            // The upper bits are others.
            let value = next as u16 | 0x4000;
            self.memory[turn..turn + 2].copy_from_slice(&value.to_le_bytes());
        }
    }

    /// The pieces of something that has been given to it.
    fn read_note(&self, note: usize) -> Vec<Vec<u8>> {
        let count = usize::from(half(&self.memory, note));
        let one = |at: usize| {
            let at = note + 2 + at * 10;
            let size = usize::from(half(&self.memory, at));
            assert!(size > 0);
            let own = Self::at(self.long(at + 2));
            self.memory[own..own + size].to_vec()
        };
        (0..count).map(one).collect()
    }

    fn take_orders(&mut self, limit: u32) {
        let ring = self.used().orders;
        let lap = self.fake().lap();
        while self.fake().rings.orders != limit {
            let at = self.fake().rings.orders;
            let pieces = self.read_note(ring + (at % PLACES) as usize * 256);
            assert_eq!(pieces[0].len(), pieces.concat().len().min(20));
            let whole = pieces.concat();
            let [code, group, number, queue, low, high, _, version] = whole[..8] else {
                panic!("it is cut");
            };
            assert_eq!((number, queue, version), (at as u8, 0, 0));
            let data = &whole[8..];
            assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
            let mut fake = self.fake();
            fake.rings.orders = (at + 1) % lap;
            if fake.mute == Some((group, code)) || fake.program < Program::Works {
                continue;
            }
            if fake.refuses == Some((group, code)) {
                fake.push([code, group | 0x40, number, 0], &[0; 4]);
                continue;
            }
            let answer = fake.obey(group, code, data);
            // It has to be before what it says because of it.
            let last = fake.out.pop_back();
            let (is_news, last) = match last {
                Some(last) if last[7] == 0x80 && last[4..6] != [0xC1, 0] => (true, Some(last)),
                last => (false, last),
            };
            if !is_news {
                fake.out.extend(last.clone());
            }
            fake.push([code, group, number, 0], &answer);
            if is_news {
                fake.out.extend(last);
            }
        }
    }

    fn take_frames(&mut self, traffic: u8, limit: u32) {
        let is_new = self.fake().is_new;
        let lap = self.fake().lap();
        loop {
            let queue = *self.fake().queues.get(&traffic).expect("there is no queue");
            let at = queue.turn;
            if at == limit {
                return;
            }
            let pieces = self.read_note(Self::at(queue.notes) + (at % PLACES) as usize * 256);
            let whole = pieces.concat();
            assert_eq!(whole[..4], [0x1C, 0, at as u8, number_of(traffic)]);
            let (about, rest) = whole[4..].split_at(if is_new { 28 } else { 20 });
            // It is kept as the other family is told it, to look at it in the same way.
            let about = match is_new {
                false => about.to_vec(),
                true => {
                    assert_eq!((half(about, 6), &about[20..]), (0, &[0; 8][..]));
                    let flags = [about[2], about[3], 0, 0];
                    [&about[..2], &about[4..6], &flags, &about[8..20]].concat()
                }
            };
            let help = half(&about, 2);
            let header = usize::from(help >> 8 & 0x1F) * 2;
            let filled = header.next_multiple_of(4);
            assert_eq!(help >> 13 & 1 != 0, filled != header);
            assert_eq!(pieces[0].len(), 20);
            assert_eq!(pieces[1].len(), if is_new { 12 } else { 4 } + filled);
            let frame = [&rest[..header], &rest[filled..]].concat();
            // Only the data of the usual priority has its own.
            assert!(traffic == 15 || frame[0] == 0x88 && frame[24] == 0);
            assert_eq!(usize::from(half(&about, 0)), frame.len());
            let sizes = Self::at(queue.sizes);
            let size = half(&self.memory, sizes + (at % PLACES) as usize * 2);
            let each = if is_new { 1 } else { 4 };
            assert_eq!(usize::from(size), frame.len().div_ceil(each));
            let mut fake = self.fake();
            fake.sent.push((about, frame));
            fake.queues.get_mut(&traffic).unwrap().turn = (at + 1) % lap;
            if !fake.holds {
                fake.release_of(traffic, (at + 1) % lap);
            }
        }
    }
}

impl Fake {
    /// It has finished with those before that one.
    pub fn release(&mut self, up_to: u32) {
        self.release_of(15, up_to);
    }

    pub fn release_of(&mut self, traffic: u8, up_to: u32) {
        let mut answer = vec![0; 48];
        (answer[0], answer[40]) = (1, 1);
        answer[44..48].copy_from_slice(&up_to.to_le_bytes());
        let number = number_of(traffic);
        self.push([0x1C, 0, up_to.wrapping_sub(1) as u8, number], &answer);
    }
}

impl Slot for Board {
    fn read(&mut self, register: u32) -> u32 {
        assert!(register.is_multiple_of(4) && u64::from(register) < registers(0x2723));
        if self.fake().is_gone {
            return !0;
        }
        let state = self.state();
        let mut fake = self.fake();
        match register {
            STATE => state,
            HAPPENED_APART | LATENCY_SAID => {
                assert!(fake.is_new);
                if register == LATENCY_SAID {
                    // While it is asked, time goes on.
                    (fake.now, fake.asked) = (fake.now + 1, fake.asked + 1);
                }
                let has_loader = fake.asked >= 30 && !fake.hides_loader;
                u32::from(has_loader) << 1
            }
            HAPPENED => {
                if fake.program == Program::Loaded && fake.happened & 1 == 0 && !fake.has_said {
                    fake.has_said = fake.late == 0;
                    fake.happened |= u32::from(fake.has_said);
                    fake.late = fake.late.saturating_sub(1);
                }
                fake.happened
            }
            READ => {
                let at = fake.registers[&READ_AT];
                let awake = if fake.family == Family::Newest {
                    1 << 20
                } else {
                    1 << 3
                };
                let is_awake = state & awake != 0;
                assert!(is_awake || [KEEPS, PROTECTION].contains(&at), "it sleeps");
                match at {
                    RINGS_STATE if !fake.is_new => 1 << 31,
                    NEW_RINGS_STATE if fake.is_new => 1 << 31,
                    _ => *fake.inside.get(&at).unwrap_or_else(|| panic!("{at:#x}")),
                }
            }
            MEMORY_READ => {
                let awake = if fake.family == Family::Newest {
                    1 << 20
                } else {
                    1 << 3
                };
                assert!(state & awake != 0);
                let at = fake.registers[&MEMORY_AT];
                fake.registers.insert(MEMORY_AT, at + 4);
                match at {
                    0x0045_0000 | 0x0080_0000 => 1,
                    0x0045_0004 => 0x34,
                    0x0080_0004 => 0x2010_1234,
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
        assert!(register.is_multiple_of(4) && u64::from(register) < registers(0x2723));
        if self.fake().is_gone {
            return;
        }
        let state = self.state();
        let mut fake = self.fake();
        match register {
            HAPPENED => fake.happened &= !value,
            HOW if value & 1 << 22 != 0 && fake.deaf > 0 => {
                fake.deaf -= 1;
                fake.registers.insert(HOW, value & !(1 << 22));
            }
            STATE if fake.family == Family::Newest => {
                assert_eq!(value & !0xB830_00C0, 0);
                if value >> 31 != 0 {
                    fake.reset();
                    return;
                }
                let had = fake.registers.get(&STATE).copied().unwrap_or(0);
                fake.registers.insert(STATE, value & 0x2020_00C0);
                let runs = value & !had & 1 << 7 != 0;
                assert!(!runs || fake.registers[&0x02C] == 0x0101_0101);
                drop(fake);
                if runs {
                    self.run();
                }
            }
            // There it has the address that it has been given, which cannot be written.
            0x03C if fake.family == Family::Newest => {}
            RESET if fake.family == Family::Newest => panic!("it is not done there"),
            STATE => {
                assert_eq!(value & !0x0800_000D, 0);
                fake.registers.insert(STATE, value & 0b1100);
            }
            RESET if value & 1 << 7 != 0 => {
                fake.reset();
                fake.registers.insert(RESET, 0);
            }
            RESET => {
                assert_eq!(value, 1 << 9);
                fake.registers.insert(RESET, 1 << 8 | 1 << 9);
            }
            WRITTEN => {
                let at = fake.registers[&WRITE_AT];
                let awake = if fake.family == Family::Newest {
                    1 << 20
                } else {
                    1 << 3
                };
                assert!(state & awake != 0 || at == KEEPS, "it sleeps");
                fake.inside.insert(at, value);
                let (run, is_new) = (if fake.is_new { NEW_RUN } else { RUN }, fake.is_new);
                assert!(at != run || fake.family != Family::Newest);
                drop(fake);
                if (at, value) == (run, 1) {
                    self.run();
                }
                if is_new && (at, value) == (NEW_CALL, 1 << 20) {
                    self.go_on();
                }
            }
            SENT if fake.family == Family::Newest && value >> 16 == 512 => {
                assert!(fake.program >= Program::Loaded);
                drop(fake);
                self.take_pieces(value & 0xFFFF);
            }
            OFFERED => {
                assert!(fake.program >= Program::Loaded && fake.family != Family::Newest);
                drop(fake);
                self.take_pieces(value);
            }
            SENT => {
                assert!(value & 0xFFFF < fake.lap());
                drop(fake);
                match value >> 16 {
                    0 => self.take_orders(value & 0xFFFF),
                    1 => self.take_frames(15, value & 0xFFFF),
                    2 => self.take_frames(0, value & 0xFFFF),
                    queue => panic!("nobody uses {queue}"),
                }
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
        let has_program = self.fake().program > Program::Loaded;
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
    let family = match product {
        0x2725 | 0x7AF0 | 0x7F70 | 0x51F0 | 0x54F0 | 0x51F1 | 0x7A70 => Family::New,
        0x2729 | 0x7E40 => Family::Apart,
        0x272B | 0xA840 | 0x4D40 => Family::Newest,
        _ => Family::First,
    };
    let fake = Rc::new(RefCell::new(Fake::new(family)));
    fake.borrow_mut().has_own_memory = [0x51F1, 0x7A70].contains(&product);
    let board = Board {
        fake: fake.clone(),
        memory: vec![0xEE; MEMORY],
    };
    (Chip::new(board, product, true), fake)
}

/// And one that already works.
pub fn started() -> (Chip<Board>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(whole());
    chip.start(&file(), None).unwrap();
    (chip, fake)
}

/// The numbers of the channels where it looks for networks.
pub fn searched(order: &[u8]) -> HashSet<u8> {
    let count = usize::from(order[45]);
    (0..count).map(|at| order[48 + at * 8 + 4]).collect()
}
