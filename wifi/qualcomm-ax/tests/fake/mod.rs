//! A made-up chip that only does what it is told if it is told as the real one needs it. What is known
//! of the real one is what the drivers of OpenBSD and Linux do with it: this checks that ours does the
//! same.

// Each test uses a part of it.
#![allow(dead_code)]

pub mod files;
pub mod orders;
mod program;
mod rings;
mod start;

#[allow(unused_imports)]
pub use program::{Air, CCMP, How, TKIP};
pub use rings::Name;

use files::{BOARD, Files};
use orders::Order;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use wifi::Mac;
use wifi_qualcomm_ax::pci::{ALIGNMENT, MEMORY, REGISTERS};
use wifi_qualcomm_ax::{Board, Chip, Clock, Slot};

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];

/// Where the shared memory is, for the chip.
pub const START: u32 = 0x1234_5000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// WCN6855 2.0 and 2.1, and the two that say that they are the same.
    New20,
    New21,
    Qca2066,
    Qca6698,
    /// QCA6390.
    First,
    /// WCN7850.
    Last,
}

/// Where the memory of the last one that the computer can use starts.
pub const INSIDE: u32 = 0x0110_0000;

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::New20,
        Self::New21,
        Self::Qca2066,
        Self::Qca6698,
        Self::First,
        Self::Last,
    ];
    /// One of each family.
    pub const EACH: [Self; 3] = [Self::New21, Self::First, Self::Last];

    pub fn product(self) -> u16 {
        match self {
            Self::First => 0x1101,
            Self::Last => 0x1107,
            _ => 0x1103,
        }
    }

    fn version(self) -> u32 {
        match self {
            Self::New20 => 0x400C_1200,
            Self::First => 0x4010_0200,
            Self::Last => 0x1017_0200,
            _ => 0x400C_1211,
        }
    }

    fn which(self) -> u32 {
        match self {
            Self::Qca2066 => 0x1019_B0E1,
            Self::Qca6698 => 0x001E_60E1,
            _ => 0,
        }
    }
}

pub struct Fake {
    pub kind: Kind,
    pub files: Files,
    /// By their whole address.
    pub registers: HashMap<u32, u32>,
    memory: Vec<u8>,
    pub now: u64,

    pub is_gone: bool,
    /// It goes away after so many accesses.
    pub goes_after: Option<u64>,
    /// The next times its first program does not want the second one.
    pub fails_to_start: u32,
    pub version: u32,

    pub how: How,
    pub start: start::Start,
    pub rings: HashMap<Name, rings::Ring>,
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

const WINDOW: u32 = 0x310C;

impl Fake {
    pub fn new(kind: Kind) -> Self {
        let mut fake = Self {
            kind,
            files: Files::new(kind.product()),
            registers: HashMap::new(),
            memory: vec![0xEE; MEMORY],
            now: 0,
            is_gone: false,
            goes_after: None,
            fails_to_start: 0,
            version: kind.version(),
            how: How::default(),
            start: start::Start::default(),
            rings: HashMap::new(),
            program: program::Program::default(),
        };
        fake.reset();
        fake
    }

    pub fn register(&self, register: u32) -> u32 {
        self.registers.get(&register).copied().unwrap_or(0)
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

    pub fn known(&self, address: u32) -> u32 {
        word(&self.memory, Self::at(address))
    }

    pub fn save(&mut self, address: u32, data: &[u8]) {
        let at = Self::at(address);
        self.memory[at..at + data.len()].copy_from_slice(data);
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

    /// Which register is seen there now.
    fn seen(&self, register: u32) -> u32 {
        assert!(register % 4 == 0 && u64::from(register) < REGISTERS);
        if register < 0x8_0000 {
            return register;
        }
        assert!(register < 0x10_0000, "the window ends before");
        let window = self.register(WINDOW);
        assert_ne!(window & 1 << 30, 0, "the window is closed");
        (window & 0x3F) * 0x8_0000 + register % 0x8_0000
    }

    fn read(&mut self, register: u32) -> u32 {
        if self.count() {
            return !0;
        }
        let register = self.seen(register);
        self.go_on();
        match register {
            0x224 if self.kind != Kind::Last => self.version,
            0x1B0_0000 if self.kind == Kind::Last => self.version,
            0x224 | 0x1B0_0000 => panic!("here there is another thing"),
            0x191_0010 => self.kind.which(),
            _ => self.read_start(register),
        }
    }

    fn write(&mut self, register: u32, value: u32) {
        if self.count() {
            return;
        }
        let register = self.seen(register);
        if register == WINDOW {
            assert_eq!(value & !0x3F, 1 << 30);
            self.registers.insert(register, value);
            return;
        }
        // Those that are copied go where they belong.
        let seen = register.wrapping_sub(0x8FC) / 4;
        if register >= 0x8FC && (seen as usize) < 36 {
            let seen = self.program.seen.get(seen as usize);
            let register = *seen.expect("nobody knows which one it is");
            return self.write_ring(register, value);
        }
        if (0xA0_0000..0xA8_0000).contains(&register) || register >> 16 == 0x1B8 {
            return self.write_ring(register, value);
        }
        self.write_start(register, value);
    }

    pub fn asked(&self, is_one: impl Fn(&Order) -> bool) -> Vec<Order> {
        let all = self.program.orders.iter();
        all.filter(|one| is_one(one)).cloned().collect()
    }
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
            fake.go_on();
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
pub fn are_different<T: Eq + std::hash::Hash>(all: &[T]) -> bool {
    all.iter().collect::<HashSet<_>>().len() == all.len()
}
