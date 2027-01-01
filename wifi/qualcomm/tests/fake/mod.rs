//! A made-up chip that only does what it is told if it is told as the real one needs it. What is known
//! of the real one is what the Linux driver does with it: this checks that ours does the same.

// Each test uses a part of it.
#![allow(dead_code)]

pub mod files;
pub mod orders;
mod program;

#[allow(unused_imports)]
pub use program::{Air, CCMP, How, TKIP};

use files::{BOARD, Files};
use orders::{Dialect, Order};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_qualcomm::pci::{ALIGNMENT, MEMORY, REGISTERS};
use wifi_qualcomm::{Board, Chip, Clock, Slot};

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];

/// Where the shared memory is, for the chip.
pub const START: u32 = 0x1234_5000;
/// Which part of the memory of the chip the engines see.
const PART: u32 = 0x40;

const IS_AWAKE: u32 = 0x8_0000;
const WAKE: u32 = 0x8_0004;
const RESET: u32 = 0x8_0008;

/// Where the first program keeps what the computer has to know, and where the rest is.
const INTEREST: u32 = 0x40_0800;
const STATE: u32 = 0x40_2000;
const PIPES: u32 = 0x40_3000;
const TALKS: u32 = 0x40_3800;
const DATA: u32 = 0x40_8000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// QCA6174 of the revisions 2.1, 3.0 and 3.2.
    New21,
    New30,
    New32,
    /// QCA9377 1.0 and 1.1.
    Small10,
    Small11,
    Old,
    /// QCA9887.
    OldSmall,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::New21,
        Self::New30,
        Self::New32,
        Self::Small10,
        Self::Small11,
        Self::Old,
        Self::OldSmall,
    ];

    pub fn is_old(self) -> bool {
        matches!(self, Self::Old | Self::OldSmall)
    }

    pub fn product(self) -> u16 {
        match self {
            Self::New21 | Self::New30 | Self::New32 => 0x3E,
            Self::Small10 | Self::Small11 => 0x42,
            Self::Old => 0x3C,
            Self::OldSmall => 0x50,
        }
    }

    /// Its version and its revision.
    fn numbers(self) -> (u32, u32) {
        match self {
            Self::New21 => (0x0501_0000, 5),
            Self::New30 => (0x0502_0000, 8),
            Self::New32 => (0x0503_0000, 10),
            Self::Small10 => (0x0502_0000, 0),
            Self::Small11 => (0x0502_0001, 1),
            Self::Old => (0x4100_016C, 2),
            Self::OldSmall => (0x4100_016D, 0),
        }
    }

    fn is_slow(self) -> bool {
        matches!(self, Self::New32 | Self::Small11)
    }

    pub fn dialect(self) -> Dialect {
        match self.is_old() {
            true => Dialect::Plain,
            false => Dialect::Tagged,
        }
    }

    /// Its program protects what is not data.
    pub fn protects(self) -> bool {
        matches!(self, Self::New30 | Self::New32 | Self::Old | Self::OldSmall)
    }

    /// Its program puts in order what comes in a row.
    pub fn puts_in_order(self) -> bool {
        !self.is_old()
    }
}

/// Where its parts are.
struct Places {
    clock: u32,
    radio: u32,
    core: u32,
    engines: u32,
    revision: u32,
    state: u32,
    reset_engines: u32,
}

const NEW: Places = Places {
    clock: 0x800,
    radio: 0x1000,
    core: 0x3_A000,
    engines: 0x3_4400,
    revision: 0x8F0,
    state: 0x3_A028,
    reset_engines: 1,
};
const OLD: Places = Places {
    clock: 0x4000,
    radio: 0x5000,
    core: 0x9000,
    engines: 0x5_7400,
    revision: 0x40EC,
    state: 0x9030,
    reset_engines: 0x4_0000,
};

/// What it is doing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Stage {
    #[default]
    Off,
    /// Its first program starts at that time.
    Starting(u64),
    First,
    /// It has been told that everything is ready for it.
    Called,
    Program,
}

#[derive(Default)]
struct Download {
    is_open: bool,
    data: Vec<u8>,
    /// How many times it has run what looks at what was recorded in it.
    runs: u32,
}

impl Download {
    /// It arrives in groups of four bytes.
    fn is(&self, file: &[u8]) -> bool {
        let rest = self.data.strip_prefix(file);
        rest.is_some_and(|rest| rest.len() < 4 && rest.iter().all(|&one| one == 0))
    }
}

/// Something that it has to say: through which engine, and what.
type Said = (usize, Vec<u8>);

pub struct Fake {
    pub kind: Kind,
    places: Places,
    pub files: Files,
    pub registers: HashMap<u32, u32>,
    memory: Vec<u8>,
    /// Its own memory.
    own: HashMap<u32, u32>,
    pub now: u64,
    is_awake: bool,
    stage: Stage,
    pub resets: u32,
    download: Download,
    pub out: VecDeque<Said>,

    pub is_gone: bool,
    /// It goes away after so many accesses.
    pub goes_after: Option<u64>,
    /// The next times it does not get to start.
    pub fails_to_start: u32,
    /// What it says of its board, if it does.
    pub board_number: u32,
    /// What it had measured, one byte at a time.
    pub measured: Vec<u8>,
    /// It says that it is of another revision, and where.
    pub revision: Option<(u32, u32)>,
    /// What it says of its version.
    pub version: u32,

    pub how: How,
    pub program: program::Program,
}

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

pub fn words(data: &[u8]) -> Vec<u32> {
    assert_eq!(data.len() % 4, 0, "{data:x?}");
    data.chunks(4).map(|one| word(one, 0)).collect()
}

pub fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|one| one.to_le_bytes()).collect()
}

/// Its memory is seen in two places.
fn key(address: u32) -> u32 {
    assert_eq!(address % 4, 0);
    let far = if address >= 0x10_0000 { 0x10_0000 } else { 0 };
    far | address & 0xF_FFFF
}

impl Fake {
    pub fn new(kind: Kind) -> Self {
        let places = if kind.is_old() { OLD } else { NEW };
        let mut fake = Self {
            kind,
            places,
            files: Files::new(kind),
            registers: HashMap::new(),
            memory: vec![0xEE; MEMORY],
            own: HashMap::new(),
            now: 0,
            is_awake: false,
            stage: Stage::Off,
            resets: 0,
            download: Download::default(),
            out: VecDeque::new(),
            is_gone: false,
            goes_after: None,
            fails_to_start: 0,
            board_number: 0,
            measured: Vec::new(),
            revision: None,
            version: kind.numbers().0,
            how: How::default(),
            program: program::Program::new(kind),
        };
        fake.reset();
        fake
    }

    /// As when it is turned on.
    fn reset(&mut self) {
        self.registers.clear();
        let revision = kind_revision(self.kind);
        self.registers.insert(self.places.revision, revision << 8);
        self.registers.insert(self.places.core, PART | 1 << 11);
        self.own.clear();
        self.restart();
    }

    /// Only its processor.
    fn restart(&mut self) {
        self.resets += 1;
        self.stage = Stage::Starting(self.now + 5);
        self.out.clear();
        self.download = Download::default();
        self.program = program::Program::new(self.kind);
        self.registers.insert(self.places.state, 0);
    }

    /// Its first program leaves where it is known what the computer needs.
    fn first(&mut self) {
        self.stage = Stage::First;
        let known = [
            (INTEREST + 0xF8, STATE),
            (INTEREST + 0x54, DATA),
            (INTEREST + 0x10, 1 << 5),
            (STATE, PIPES),
            (STATE + 4, TALKS),
            (STATE + 0x20, 0b11),
        ];
        for (place, value) in known {
            self.own.insert(key(place), value);
        }
        let state = if self.fails_to_start > 0 {
            self.fails_to_start -= 1;
            1
        } else {
            2
        };
        self.registers.insert(self.places.state, state);
    }

    fn register(&self, register: u32) -> u32 {
        self.registers.get(&register).copied().unwrap_or(0)
    }

    pub fn known(&self, address: u32) -> u32 {
        self.own.get(&key(address)).copied().unwrap_or(0)
    }

    /// Its program breaks.
    pub fn fall(&mut self) {
        self.registers.insert(self.places.state, 1);
    }

    fn at(address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared");
        assert!((at as usize) < MEMORY, "that is not shared");
        at as usize
    }

    pub fn load(&self, address: u32, size: usize) -> Vec<u8> {
        let at = Self::at(address);
        self.memory[at..at + size].to_vec()
    }

    pub fn save(&mut self, address: u32, data: &[u8]) {
        let at = Self::at(address);
        self.memory[at..at + data.len()].copy_from_slice(data);
    }

    fn engine(&self, engine: usize, register: u32) -> u32 {
        self.places.engines + engine as u32 * 0x400 + register
    }

    /// The next note of a ring, if it has been given one: where it is, and what it says.
    fn note(&mut self, engine: usize, [start, limit, turn]: [u32; 3]) -> Option<(u32, u32, u32)> {
        let [start, count, limit_now, turn_now] =
            [start, start + 4, limit, turn].map(|one| self.register(self.engine(engine, one)));
        if count == 0 || turn_now == limit_now {
            return None;
        }
        assert!(count.is_power_of_two() && limit_now < count);
        assert_eq!(start % 8, 0);
        let note = start + turn_now * 8;
        let about = self.load(note, 8);
        let place = self.engine(engine, turn);
        self.registers.insert(place, (turn_now + 1) % count);
        Some((note, word(&about, 0), word(&about, 4)))
    }

    fn next_out(&mut self, engine: usize) -> Option<(u32, u32, u32)> {
        self.note(engine, [0, 0x3C, 0x44])
    }

    fn next_in(&mut self, engine: usize) -> Option<(u32, u32, u32)> {
        let note = self.note(engine, [8, 0x40, 0x48])?;
        assert_eq!(note.2, 0, "it had not been read");
        Some(note)
    }

    /// Everything that it has been given through an engine.
    fn take(&mut self, engine: usize) {
        const HAS_MORE: u32 = 1 << 16;
        while let Some((_, address, about)) = self.next_out(engine) {
            let most = self.register(self.engine(engine, 0x10)) & 0xFFFF;
            assert!(about & 0xFFFF <= most && about & 0xFFFF != 0);
            if engine == 7 {
                self.copy(address, (about & 0xFFFF) as usize);
                continue;
            }
            let mut data = self.load(address, (about & 0xFFFF) as usize);
            let mut last = about;
            while last & HAS_MORE != 0 {
                let (_, address, about) = self.next_out(engine).expect("it is cut");
                data.extend(self.load(address, (about & 0xFFFF) as usize));
                last = about;
            }
            match (engine, self.stage) {
                (0, Stage::Called) => self.obey_first(&data),
                (_, Stage::Program) => self.obey(engine, &data),
                _ => panic!("nobody listens to {engine} in {:?}", self.stage),
            }
        }
    }

    fn seen(&self, address: u32) -> Option<u32> {
        (address >> 21 == PART).then(|| {
            // The first ones always see it in the same place.
            assert!(!self.kind.is_old() || address & 0x10_0000 != 0);
            address & 0x1F_FFFF
        })
    }

    fn copy(&mut self, from: u32, size: usize) {
        assert_eq!(size % 4, 0);
        assert!(!matches!(self.stage, Stage::Off | Stage::Starting(_)));
        let data = match self.seen(from) {
            Some(own) => {
                let all = (0..size as u32).step_by(4);
                bytes(&all.map(|at| self.known(own + at)).collect::<Vec<_>>())
            }
            None => self.load(from, size),
        };
        let (note, to, _) = self.next_in(7).expect("there is nowhere to leave it");
        match self.seen(to) {
            Some(own) => {
                for (at, value) in words(&data).into_iter().enumerate() {
                    self.own.insert(own + at as u32 * 4, value);
                }
            }
            None => self.save(to, &data),
        }
        self.save(note + 4, &(size as u32).to_le_bytes());
    }

    /// It is told that it can look at what has been written for it.
    fn call(&mut self) {
        assert_eq!(self.stage, Stage::First);
        let is_old = self.kind.is_old();
        let read = |place: u32, count: u32| -> Vec<u32> {
            (0..count).map(|at| self.known(place + at * 4)).collect()
        };
        // Which engine goes where, seen from the computer.
        let expected = [
            [0, 2, 32, 256],
            [1, 1, 32, 2048],
            [2, 1, 64, 2048],
            [3, 2, 32, 2048],
            [4, 2, 256, 256],
            if is_old {
                [5, 1, 32, 512]
            } else {
                [5, 2, 32, 2048]
            },
            [6, 3, 32, 4096],
        ];
        for (at, expected) in expected.iter().enumerate() {
            let own = read(PIPES + at as u32 * 24, 6);
            assert_eq!((&own[..4], &own[4..]), (&expected[..], &[0, 0][..]));
        }
        let talks = read(TALKS, 17 * 3);
        let talks: Vec<[u32; 3]> = talks.chunks(3).map(|one| one.try_into().unwrap()).collect();
        let frames = if is_old { 5 } else { 1 };
        for one in [
            [1, 2, 0],
            [1, 1, 1],
            [0x100, 2, 3],
            [0x100, 1, 2],
            [0x300, 2, 4],
            [0x300, 1, frames],
        ] {
            assert!(talks.contains(&one), "{one:x?}");
        }
        assert_eq!(talks.last(), Some(&[0; 3]));
        assert_eq!(self.known(STATE + 0x20), 0b10);
        let banks = match self.kind {
            Kind::Old | Kind::OldSmall => 1,
            Kind::New21 => 3,
            _ => 9,
        };
        assert_eq!(self.known(INTEREST + 0x100), 0x6D8A_0000 | banks);
        assert_eq!(self.known(INTEREST + 0xCC), 1 << 4);
        self.stage = Stage::Called;
    }

    fn answer(&mut self, data: &[u32]) {
        self.out.push_back((1, bytes(data)));
        self.give();
        assert!(self.out.is_empty(), "nobody waits for the answer");
    }

    /// What is told to its first program.
    fn obey_first(&mut self, data: &[u8]) {
        assert!(data.len() <= 256 && data.len().is_multiple_of(4));
        let (order, rest) = (word(data, 0), &data[4..]);
        let argument = |at: usize| word(rest, at * 4);
        match order {
            1 => {
                assert_eq!(rest.len(), 0);
                self.start_program();
            }
            2 => {
                assert_eq!((rest.len(), argument(1)), (8, 4));
                self.answer(&[self.known(argument(0))]);
            }
            3 => {
                assert_eq!(rest.len(), 8 + argument(1) as usize);
                for (at, value) in words(&rest[8..]).into_iter().enumerate() {
                    self.own.insert(key(argument(0) + at as u32 * 4), value);
                }
            }
            4 => {
                assert_eq!((rest.len(), argument(0)), (8, 0x1234));
                assert!(!self.download.is_open);
                assert!(self.download.is(&self.files.first), "it is another one");
                let result = match argument(1) {
                    0x10 => self.board_number,
                    0 => {
                        self.download.runs += 1;
                        0
                    }
                    how => panic!("{how:x}"),
                };
                self.answer(&[result]);
            }
            6 => {
                let value = self.slow_register(argument(0));
                self.answer(&[value]);
            }
            7 => {
                assert_eq!(rest.len(), 8);
                self.registers.insert(argument(0), argument(1));
            }
            8 => {
                assert_eq!(rest.len(), 0);
                self.answer(&[12, self.version, 7]);
            }
            13 => {
                assert_eq!(rest.len(), 4);
                match argument(0) {
                    0 => self.download.is_open = false,
                    place => {
                        assert_eq!(place, 0x1234);
                        self.download.is_open = true;
                        self.download.data.clear();
                    }
                }
            }
            14 => {
                assert!(self.download.is_open);
                assert_eq!(rest.len(), 4 + argument(0) as usize);
                self.download.data.extend(&rest[4..]);
            }
            _ => panic!("{order}"),
        }
    }

    /// The registers of its clock, which take a while.
    fn slow_register(&mut self, register: u32) -> u32 {
        let (clock, radio) = (self.places.clock, self.places.radio);
        let known = [
            clock + 0x32C,
            clock + 0x2F4,
            clock + 0x114,
            clock + 0x20,
            radio + 0x18,
            radio + 0x14,
            radio + 0x244,
        ];
        assert!(known.contains(&register), "{register:x}");
        self.register(register)
    }

    fn start_program(&mut self) {
        assert_eq!(self.known(INTEREST), 2);
        assert_eq!(self.known(INTEREST + 0x58), 1, "it does not know its board");
        let options = 1 << 3 | 1 << 5 | 1 << 9 | 2 << 12;
        assert_eq!(self.known(INTEREST + 0x10), options);
        assert_eq!(self.known(INTEREST + 0xBC), self.kind.product().into());
        let clock = u32::from(self.kind == Kind::OldSmall);
        assert_eq!(self.known(INTEREST + 0x20), clock);
        assert!(self.download.is(&self.files.code), "it is another one");
        let is_measured = self.kind == Kind::OldSmall && !self.measured.is_empty();
        assert_eq!(self.download.runs, u32::from(!is_measured));
        let board = match is_measured {
            true => &self.measured,
            false => &self.files.board,
        };
        let size = if self.kind.is_old() { 7168 } else { 8192 };
        let board = &board[..board.len().min(size)];
        for (at, one) in board.chunks(4).enumerate() {
            let mut four = [0; 4];
            four[..one.len()].copy_from_slice(one);
            let own = self.known(DATA + at as u32 * 4);
            assert_eq!(own, u32::from_le_bytes(four), "at {at}");
        }
        if self.kind.is_slow() {
            assert_eq!(self.known(0x40_4020), 1);
            assert_eq!(self.known(0x40_4024), 176_000_000);
        }
        self.stage = Stage::Program;
        self.begin();
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        while let Some(&(engine, _)) = self.out.front() {
            let Some((note, place, _)) = self.next_in(engine) else {
                return;
            };
            let (_, data) = self.out.pop_front().unwrap();
            let most = self.register(self.engine(engine, 0x10)) & 0xFFFF;
            assert!(data.len() <= most as usize, "{} of {most}", data.len());
            self.save(place, &data);
            self.save(note + 4, &(data.len() as u32).to_le_bytes());
        }
    }

    fn count(&mut self) -> bool {
        if let Some(left) = &mut self.goes_after {
            match left.checked_sub(1) {
                Some(rest) => *left = rest,
                None => self.is_gone = true,
            }
        }
        self.is_gone
    }

    fn read(&mut self, register: u32) -> u32 {
        assert!(register % 4 == 0 && u64::from(register) < REGISTERS);
        if self.count() {
            return !0;
        }
        if register == IS_AWAKE {
            // It takes a while.
            let state = if self.is_awake { 3 } else { 0 };
            self.is_awake |= self.register(WAKE) == 1;
            return state;
        }
        if register == RESET {
            return self.register(RESET);
        }
        assert!(self.is_awake, "{register:#x} is asleep");
        assert_eq!(self.register(RESET) & 1, 0, "{register:#x} without power");
        if let Stage::Starting(when) = self.stage
            && self.now >= when
            && self.register(self.places.clock) & 1 << 6 == 0
        {
            self.first();
        }
        if register == 0x1_0010 {
            let [_, _, high, low] = self.register(0x1_0008).to_be_bytes();
            assert_eq!(low, 0xA0);
            let place = self.register(0x1_0008) >> 16 & 0xFF | u32::from(high) << 8;
            return self.measured[place as usize].into();
        }
        match self.revision {
            Some((place, value)) if place == register => value,
            _ => self.register(register),
        }
    }

    fn write(&mut self, register: u32, value: u32) {
        assert!(register % 4 == 0 && u64::from(register) < REGISTERS);
        if self.count() {
            return;
        }
        match register {
            WAKE => {
                self.registers.insert(WAKE, value);
                self.is_awake &= value == 1;
                return;
            }
            RESET => {
                if value & 1 != 0 {
                    self.reset();
                    self.is_awake = false;
                } else {
                    self.stage = Stage::Starting(self.now + 5);
                }
                self.registers.insert(RESET, value);
                return;
            }
            _ => {}
        }
        assert!(self.is_awake, "{register:#x} is asleep");
        assert_eq!(self.register(RESET) & 1, 0, "{register:#x} without power");
        let engines = self.places.engines..self.places.engines + 8 * 0x400;
        if engines.contains(&register) {
            let engine = ((register - engines.start) / 0x400) as usize;
            let which = (register - engines.start) % 0x400;
            assert_ne!(which, 0x44, "only it says where it is");
            assert_ne!(which, 0x48, "only it says where it is");
            self.registers.insert(register, value);
            if which == 0x3C && self.register(self.engine(engine, 4)) != 0 {
                self.take(engine);
            }
            return;
        }
        let before = self.register(register);
        self.registers.insert(register, value);
        if register == self.places.clock {
            if value & self.places.reset_engines != 0 {
                // The program has to be still: otherwise the whole computer could hang.
                assert!(matches!(self.stage, Stage::First | Stage::Starting(_)));
                self.registers.retain(|one, _| !engines.contains(one));
            }
            if value & 1 << 6 != 0 {
                self.restart();
                // It lets go of it on its own.
                self.registers.insert(register, value & !(1 << 6));
            }
        }
        if register == self.places.core && value & !before & 1 << 13 != 0 {
            self.registers.insert(register, value & !(1 << 13));
            self.call();
        }
        if register == 0x1_0004 && value & 1 << 8 != 0 {
            // That memory is empty in some.
            let is_wrong = if self.measured.is_empty() { 1 << 10 } else { 0 };
            self.registers.insert(register, 1 << 9 | is_wrong);
        }
    }

    pub fn asked(&self, is_one: impl Fn(&Order) -> bool) -> Vec<Order> {
        let all = self.program.orders.iter();
        all.filter(|one| is_one(one)).cloned().collect()
    }
}

fn kind_revision(kind: Kind) -> u32 {
    kind.numbers().1
}

/// The chip in a slot, as the driver sees it.
pub struct InSlot(pub Rc<RefCell<Fake>>);

impl Slot for InSlot {
    fn read(&mut self, register: u32) -> u32 {
        self.0.borrow_mut().read(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.0.borrow_mut().write(register, value);
    }

    fn address(&self) -> u32 {
        assert_eq!(START as usize % ALIGNMENT, 0);
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        assert_eq!(at % 4, 0);
        let mut fake = self.0.borrow_mut();
        if !fake.is_gone {
            fake.give();
        }
        word(&fake.memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        assert_eq!(at % 4, 0);
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.0.borrow().memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.0.borrow_mut().memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl Clock for InSlot {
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

pub type Shared = Rc<RefCell<Fake>>;

pub fn board(kind: Kind) -> Board {
    Board {
        product: kind.product(),
        maker: BOARD.0,
        model: BOARD.1,
        variant: String::new(),
    }
}

pub fn made(kind: Kind) -> (Chip<InSlot>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(kind)));
    let chip = Chip::new(InSlot(fake.clone()), board(kind)).unwrap();
    (chip, fake)
}

pub fn started(kind: Kind) -> (Chip<InSlot>, Shared) {
    let (mut chip, fake) = made(kind);
    let files = fake.borrow().files.all.clone();
    if let Err(error) = chip.start(&files) {
        panic!("{kind:?}: {error:?} in {:?}", chip.step());
    }
    (chip, fake)
}

/// Numbers that are always the same.
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn bytes(&mut self, size: usize) -> Vec<u8> {
        (0..size).map(|_| self.next() as u8).collect()
    }
}

/// Of a set, whether all are different.
pub fn are_different(all: &[u8]) -> bool {
    all.iter().collect::<HashSet<_>>().len() == all.len()
}
