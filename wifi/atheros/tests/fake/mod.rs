//! A made-up chip that only does what it is told if it is told as the real one needs it. What is known
//! of the real one is what the Linux driver does with it: this checks that ours does the same.

// Each test uses a part of it.
#![allow(dead_code)]

pub mod around;
pub mod old;
pub mod rows;
pub mod usb;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_atheros::pci::{ALIGNMENT, Gone, MEMORY, Pci, Slot, registers};
use wifi_atheros::usb::{self as cable, Usb};
use wifi_atheros::{Arrival, Chip, Clock, Failure, Link, Model, Outcome, Outgoing, Part, Partner};
use wifi_card::air::header;

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
/// By chance. Its first bit would say that it is for many.
pub const SPARE: Mac = [0x41, 1, 2, 3, 4, 5];
/// Where the chip sees the shared memory.
const START: u32 = 0x1234_5000;

pub const MODELS: [Model; 15] = [
    Model::Ar5416,
    Model::Ar5418,
    Model::Ar9160,
    Model::Ar9280,
    Model::Ar9285,
    Model::Ar2427,
    Model::Ar9287,
    Model::Ar9271,
    Model::Ar9280Usb,
    Model::Ar9287Usb,
    Model::Ar9300,
    Model::Ar9580,
    Model::Ar9485,
    Model::Ar9462,
    Model::Ar9565,
];

pub const ASLEEP: u32 = 0xDEAD_BEEF;

/// A frame that has gone out, with what was said of it.
#[derive(Clone, Debug)]
pub struct Sent {
    pub queue: usize,
    pub words: [u32; 32],
    /// Without what goes between the header and the rest.
    pub frame: Vec<u8>,
    /// How many went with it, in a row, and which one it was.
    pub row: (usize, usize),
    pub has_arrived: bool,
    /// Where the radio was.
    pub channel: u32,
}

pub struct Fake {
    pub model: Model,
    pub version: u32,
    pub registers: HashMap<u32, u32>,
    pub memory: Vec<u8>,
    /// In microseconds.
    time: u64,
    /// When something was last written in the radio of the older ones.
    slow: u64,
    /// The memory of its board, and the one that it has inside.
    pub beside: Vec<u8>,
    pub inside: Vec<u8>,
    pub is_gone: bool,
    /// It hears nothing until it is emptied.
    pub is_deaf: bool,
    pub old: old::Rings,
    pub rows: rows::Rows,
    pub inside_usb: usb::Inside,

    /// The places for what arrives: the urgent, and the rest.
    pub places: [VecDeque<usize>; 2],
    said: usize,
    pub sent: Vec<Sent>,
    /// The speeds that nobody hears.
    pub unheard: HashSet<u8>,
    /// Nothing goes out.
    pub is_stuck: bool,
    stuck: [u32; 10],
    /// Its memory has been spoiled: what it reads there is not looked at.
    pub is_broken: bool,
    /// The channels where it has been, by their frequency, and how many times it has been emptied.
    pub channels: Vec<u32>,
    pub resets: u32,
    /// What is found out never ends.
    pub is_noisy: bool,
    pub calibrations: u32,

    /// Bluetooth answers. And what it has been told, with how.
    pub has_bluetooth: bool,
    pub told: Vec<(u8, [u32; 4])>,
    note: u32,
}

pub fn is_usb(model: Model) -> bool {
    model == Model::Ar9271 || is_7010(model)
}

/// Those with an AR7010 in front.
pub fn is_7010(model: Model) -> bool {
    matches!(model, Model::Ar9280Usb | Model::Ar9287Usb)
}

fn is_deep(register: u32) -> bool {
    !(0x4000..0x8000).contains(&register)
}

impl Fake {
    pub fn new(model: Model) -> Self {
        let version = match model {
            Model::Ar5416 => 0xD2,
            Model::Ar5418 => 0xC2,
            // It goes by the old PCI.
            Model::Ar9160 => 0x0004_21FF,
            Model::Ar9280 | Model::Ar9280Usb => 0x0008_02FF,
            Model::Ar9285 | Model::Ar2427 => 0x000C_02FF,
            Model::Ar9271 => 0x0014_01FF,
            Model::Ar9287 | Model::Ar9287Usb => 0x0018_03FF,
            Model::Ar9300 => 0x001C_03FF,
            Model::Ar9580 => 0x001C_04FF,
            Model::Ar9485 => 0x0024_01FF,
            Model::Ar9462 => 0x0028_03FF,
            Model::Ar9565 => 0x002C_02FF,
        };
        let mut fake = Self {
            model,
            version,
            registers: HashMap::new(),
            memory: vec![0xA5; MEMORY],
            time: 1_000_000,
            slow: 0,
            beside: vec![0xFF; 0x2000],
            inside: vec![0; 0x1000],
            is_gone: false,
            is_deaf: false,
            old: Default::default(),
            rows: Default::default(),
            inside_usb: usb::Inside::new(),
            places: Default::default(),
            said: 0,
            sent: Vec::new(),
            unheard: HashSet::new(),
            is_stuck: false,
            stuck: [0; 10],
            is_broken: false,
            channels: Vec::new(),
            resets: 0,
            is_noisy: false,
            calibrations: 0,
            has_bluetooth: true,
            told: Vec::new(),
            note: 0,
        };
        if fake.is_old() {
            fake.write_old_board(|_| {});
        } else {
            fake.write_board(&board(model));
        }
        fake
    }

    /// Leaves in the memory of the board some changes over one of the usual ones.
    pub fn write_board(&mut self, changes: &[(usize, Vec<u8>)]) {
        self.beside.fill(0xFF);
        let last = self.first_place();
        write_back(&mut self.beside, last, 2, changes);
    }

    pub fn is_old(&self) -> bool {
        old::is_old(self.model)
    }

    /// One bit of what the board has written is another.
    pub fn spoil(&mut self) {
        let at = if self.is_old() {
            old::old_start(self.model) * 2 + 60
        } else {
            self.first_place() - 8
        };
        self.beside[at] ^= 1;
    }

    pub fn first_place(&self) -> usize {
        if self.model == Model::Ar9485 {
            0x3FF
        } else {
            0xFFF
        }
    }

    pub fn now(&self) -> u64 {
        self.time / 1000
    }

    pub fn wait(&mut self, milliseconds: u64) {
        self.time += milliseconds * 1000;
    }

    pub fn register(&self, register: u32) -> u32 {
        self.registers.get(&register).copied().unwrap_or(0)
    }

    fn status(&self) -> u32 {
        const SHUT_DOWN: u32 = 1;
        const ON: u32 = 2;
        const SLEEPS: u32 = 4;
        if self.register(0x7040) & 1 == 0 {
            SHUT_DOWN
        } else if self.register(0x704C) & 1 != 0 {
            ON
        } else {
            SLEEPS
        }
    }

    pub fn is_awake(&self) -> bool {
        self.status() == 2 && self.register(0x7000) & 3 == 0
    }

    /// Everything that sleeps goes back to how it was at the start.
    fn empty(&mut self) {
        const KEYS: std::ops::Range<u32> = 0x8800..0x9800;
        self.registers
            .retain(|register, _| !is_deep(*register) || KEYS.contains(register));
        self.places = Default::default();
        self.stuck = [0; 10];
        self.is_deaf = false;
        self.slow = 0;
        self.resets += 1;
        // Something of what there is in the real one.
        self.registers.insert(0x8004, 0xFFFF);
        self.registers.insert(0x10B0, 365 * 44);
        self.registers.insert(0x801C, 0x2B);
        self.said = 0;
        if self.is_old() {
            return self.empty_old();
        }
        for chain in 0..3 {
            self.registers.insert(0x9E1C + chain * 0x1000, 0x192 << 20);
        }
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.memory[at..at + 4].try_into().unwrap())
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.memory[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Where something is in the shared memory, from how the chip sees it.
    fn place(&self, address: u32, size: usize) -> usize {
        assert_eq!(address % 4, 0);
        let at = address.checked_sub(START).expect("before the memory") as usize;
        assert!(at + size <= self.memory.len(), "after the memory");
        at
    }

    fn read(&mut self, register: u32) -> u32 {
        self.time += 1;
        assert!(self.is_there(register) && register % 4 == 0, "{register:x}");
        if self.is_gone {
            return !0;
        }
        if is_deep(register) && !self.is_awake() {
            return ASLEEP;
        }
        self.check_slow(register);
        if self.is_old()
            && let Some(value) = self.read_old(register)
        {
            return value;
        }
        match register {
            0x4020 => self.version,
            0x7044 => self.status(),
            0x2000..0x4000 => {
                let at = (register - 0x2000) as usize / 2;
                let word = u16::from_le_bytes([self.beside[at], self.beside[at + 1]]);
                self.registers.insert(0x4084, word.into());
                0
            }
            0x1_4000..0x1_5000 => {
                let at = (register - 0x1_4000) as usize;
                let word = u32::from_le_bytes(self.inside[at..at + 4].try_into().unwrap());
                self.registers.insert(0x1_5F1C, word);
                self.registers.insert(0x1_5F18, 4);
                0
            }
            // It says by itself when it has stopped listening.
            0x08 => {
                let has_places = self.places.iter().any(|one| !one.is_empty());
                let is_told = self.register(0x08) & 0x20 != 0;
                if has_places && !is_told { 0xC } else { 0 }
            }
            0xA00..0xA28 => self.stuck[(register - 0xA00) as usize / 4],
            0x840 => (0..10).fold(0, |all, at| all | u32::from(self.stuck[at] != 0) << at),
            // The permission of who uses the radio.
            0xA240 => self.register(0xA23C) & 1,
            _ => self.register(register),
        }
    }

    fn is_there(&self, register: u32) -> bool {
        // Whoever is inside the one of USB reaches everything.
        let clocks = 0x5_0000..0x6_0000;
        u64::from(register) < registers(self.model)
            || is_usb(self.model) && clocks.contains(&register)
    }

    /// What is written in the radio of the older ones takes a while to get there.
    fn check_slow(&self, register: u32) {
        // What it finds out by itself is not in a hurry.
        let is_there = self.time >= self.slow + 100 || self.register(0x981C) == 1;
        assert!(is_there || register == 0x4020, "{register:x} too soon");
    }

    fn write(&mut self, register: u32, value: u32) {
        assert!(self.is_there(register) && register % 4 == 0, "{register:x}");
        if self.is_gone {
            return;
        }
        assert!(
            !is_deep(register) || self.is_awake(),
            "{register:x} while it sleeps"
        );
        self.check_slow(register);
        if self.is_old() {
            if (0x7800..0x78A0).contains(&register) && !is_usb(self.model) {
                self.slow = self.time;
            }
            if let Some(value) = self.write_old(register, value) {
                self.registers.insert(register, value);
                return;
            }
        }
        let before = self.register(register);
        let is_active = self.register(0xA20C) & 1 != 0;
        let mut value = value;
        match register {
            0x7000 => {
                assert!(self.register(0x704C) & 1 != 0, "emptied while it sleeps");
                if value & 3 != 0 && matches!(self.model, Model::Ar9300 | Model::Ar9580) {
                    // It has been asked to stop before.
                    assert_eq!(self.register(0x14) & 0x800, 0, "still stopped");
                }
                if value & 3 != 0 {
                    self.empty();
                }
            }
            0x7040 => {
                if value & 1 == 0 {
                    self.empty();
                    // Nobody knows with what the keys wake up.
                    let keys = (0x8800..0x9800).step_by(4);
                    self.registers.extend(keys.map(|key| (key, 0x5555_5555)));
                }
            }
            0x14 if !self.is_old() => {
                value &= !0x1000;
                value |= (value & 0x800) << 1;
            }
            // Those that are cleared by writing what they say.
            0x80 | 0x8C | 0x4028 | 0x1828 | 0x1838 => value = before & !value,
            0x24 | 0xA0 if !is_usb(self.model) => {
                assert_eq!(value, 0, "nobody attends to interrupts");
            }
            0x74 | 0x78 => {
                let which = (register - 0x74) as usize / 4;
                let at = self.place(value, self.register(0x60) as usize + 48);
                assert!(self.places[which].len() < [16, 128][which], "it is full");
                assert!(at.is_multiple_of(4096));
                assert!((0..12).all(|word| self.word(at + word * 4) == 0));
                self.places[which].push_back(at);
            }
            0x800..0x828 => self.send((register - 0x800) as usize / 4, value),
            // What was going out does not go out any more.
            0x880 if value != 0 => self.stuck = [0; 10],
            0xA20C => assert!(value <= 1),
            0xA2C4 => {
                if value & 1 != 0 {
                    assert!(is_active, "found out while it rests");
                    self.calibrations += 1;
                }
                if value & 3 != 0 && !self.is_noisy {
                    value &= !3;
                }
            }
            0xA640 => value &= !1,
            // The two halves of what is heard are measured at once.
            0x980C => value &= !0x1_0000,
            0x1_6098 => {
                if value & 1 << 31 != 0 && before & 1 << 31 == 0 {
                    assert!(!is_active, "it moves while it listens");
                    let frequency = self.frequency(value);
                    // Its first numbers leave it nowhere.
                    let is_one = (2400..6000).contains(&frequency);
                    if is_one && self.channels.last() != Some(&frequency) {
                        self.channels.push(frequency);
                    }
                }
            }
            0x1800 => self.hear_message(value),
            // The place of the next message is of the chip.
            0x1824 => value = value & 0xFFFF | self.note << 16,
            _ => {}
        }
        self.registers.insert(register, value);
    }

    fn frequency(&self, value: u32) -> u32 {
        let select = u64::from((value & 0x3FFF_FFFF) >> 2);
        let is_two = self.register(0xA340) >> 29 & 1 != 0;
        let round = |value: u64, by: u64| ((value + by / 2) / by) as u32;
        match (is_two, self.model) {
            (false, _) => round(select * 2 * 15, 0x8000),
            (true, Model::Ar9485 | Model::Ar9565) => round(select * 30, 0x2_0000),
            (true, _) => round(select * 15, 0x1_0000),
        }
    }

    /// The address of some frames, one after another.
    fn send(&mut self, queue: usize, address: u32) {
        assert_eq!(self.register(0x1000 + 4 * queue as u32), 1 << queue);
        assert_ne!(self.register(0x1040 + 4 * queue as u32), 0);
        assert_eq!(self.register(0xA44), 1);
        assert_eq!(self.register(0xA20C), 1, "it rests");
        assert_ne!(self.register(0x830), 0);
        if self.is_stuck {
            self.stuck[queue] += 1;
            assert!(self.stuck[queue] <= 8, "too many at once");
            return;
        }
        let mut next = address;
        let mut count = 0;
        while next != 0 {
            count += 1;
            assert!(count < 100, "without end");
            next = self.send_one(queue, next);
        }
    }

    fn send_one(&mut self, queue: usize, address: u32) -> u32 {
        let mut next = address;
        let mut row = Vec::new();
        loop {
            let (words, frame) = self.read_one(queue, next);
            next = words[1];
            let has_more = words[12] >> 29 & 1 != 0;
            row.push((words, frame));
            if !has_more {
                break;
            }
            assert_ne!(next, 0, "the rest of them are not there");
        }
        // What happened to all of them is only said once.
        let ended = self.fly_all(queue, row);
        let status = self.place(self.register(0x830), 36) + self.said * 36;
        let end = self.place(self.register(0x834), 0);
        assert_eq!(self.word(status + 32), 0, "what it says is not read");
        self.set_word(status, 0x168C_8000 | (queue as u32) << 8 | 9);
        self.set_word(status + 2 * 4, ended.says);
        let how = if ended.is_sent { 1 } else { 2 };
        self.set_word(status + 3 * 4, ended.failures << 8 | how | ended.more);
        self.set_word(status + 5 * 4, ended.which as u32);
        self.set_word(status + 6 * 4, (ended.which >> 32) as u32);
        self.set_word(status + 8 * 4, ended.end | ended.way << 21 | 1);
        self.said += 1;
        if status + 36 >= end {
            self.said = 0;
        }
        next
    }

    fn read_one(&mut self, queue: usize, address: u32) -> ([u32; 32], Vec<u8>) {
        let at = self.place(address, 128);
        let words: [u32; 32] = std::array::from_fn(|word| self.word(at + word * 4));
        // It does not believe what does not add up.
        let sum = words[..10]
            .iter()
            .fold(0_i32, |sum, &word| sum.wrapping_add(word as i32));
        assert_eq!(words[10], ((sum & 0xFFFF) + (sum >> 16)) as u32 & 0xFFFF);
        let size = match self.model {
            Model::Ar9462 | Model::Ar9565 => 0x18,
            _ => 0x17,
        };
        assert_eq!(words[0], 0x168C_C000 | (queue as u32) << 8 | size);
        let length = (words[3] >> 16) as usize;
        assert_eq!((words[3] & 0xFFFF, &words[4..10]), (0, &[0; 6][..]));
        let from = self.place(words[2], length);
        let frame = self.memory[from..from + length].to_vec();
        (words, frame)
    }

    /// Whether the filter lets it in.
    fn lets_in(&self, frame: &[u8]) -> bool {
        let filter = self.register(0x803C);
        let own = [0x8004, 0x8000].map(|register| self.register(register));
        let low = own[1].to_le_bytes();
        let high = own[0].to_le_bytes();
        let own = [low[0], low[1], low[2], low[3], high[0], high[1]];
        let network = self.register(0x8008).to_le_bytes();
        if frame[0] == 0x80 {
            let is_its = frame[16..20] == network;
            filter & 0x10 != 0 || filter & 0x200 != 0 && is_its
        } else if frame[4] & 1 != 0 {
            filter & 6 == 6
        } else {
            filter & 1 != 0 && frame[4..10] == own
        }
    }

    /// Something has arrived, so many decibels over the noise.
    pub fn hear(&mut self, strength: i8, frame: &[u8]) {
        const OK: u32 = 1 | 1 << 1;
        if frame.len() >= 20 && !self.lets_in(frame) {
            return;
        }
        let mut whole = frame.to_vec();
        if let Some(start) = header(frame)
            && frame.len() > start
        {
            whole.splice(start..start, vec![0; start % 4]);
        }
        whole.extend([0xCC; 4]);
        self.leave(1, &whole, strength, OK, 0);
    }

    /// Leaves it as it is where it was told.
    pub fn leave(&mut self, which: usize, whole: &[u8], strength: i8, end: u32, more: u32) {
        let is_listening = self.is_awake()
            && !self.is_deaf
            && self.register(if self.is_old() { 0x981C } else { 0xA20C }) == 1
            && self.register(0x8048) & 0x0200_0020 == 0
            && self.register(0x08) & 0x20 == 0;
        if !is_listening || self.is_gone {
            return;
        }
        if is_usb(self.model) {
            return self.leave_usb(whole, strength, end, more);
        }
        if self.is_old() {
            self.leave_old(whole, strength, end, more);
            return;
        }
        // If there is no place, it is lost.
        let Some(at) = self.places[which].pop_front() else {
            return;
        };
        assert!(whole.len() <= self.register(0x60) as usize);
        self.memory[at + 48..at + 48 + whole.len()].copy_from_slice(whole);
        self.set_word(at, 0x168C_000B);
        self.set_word(at + 4, 0x0B << 24);
        self.set_word(at + 2 * 4, whole.len() as u32 | more);
        self.set_word(at + 5 * 4, u32::from(strength as u8) << 24);
        self.set_word(at + 11 * 4, end);
    }

    /// A message for Bluetooth.
    fn hear_message(&mut self, how: u32) {
        assert!(self.register(0x18AC) & 1 << 0 != 0 || self.register(0x18AC) != 0);
        let kind = how as u8;
        let data = [0, 4, 8, 12].map(|at| self.register(0x1898 + at));
        self.told.push((kind, data));
        let done = self.register(0x1828) | 1;
        self.registers.insert(0x1828, done);
        if !self.has_bluetooth {
            self.registers.insert(0x1844, 0x1000);
            return;
        }
        if kind == 0xC0 {
            let heard = self.register(0x1838) | 0x800;
            self.registers.insert(0x1838, heard);
        }
        // It says that it is quiet.
        if kind == 0x80 && data[1] as u8 == 3 {
            self.tell([0, 1, 0, 0]);
        }
    }

    /// A long message from Bluetooth.
    pub fn tell(&mut self, note: [u32; 4]) {
        let at = self.place(self.register(0x1820), 256) + self.note as usize * 16;
        assert_eq!(self.word(at + 4), 0xFEFE_FEFE, "the last one is not read");
        for (word, value) in note.into_iter().enumerate() {
            self.set_word(at + word * 4, value);
        }
        self.note = (self.note + 1) % 16;
        let how = self.register(0x1824) & 0xFFFF | self.note << 16;
        self.registers.insert(0x1824, how);
        let heard = self.register(0x1838) | 0x100;
        self.registers.insert(0x1838, heard);
    }
}

/// What makes each board different from the usual one.
pub fn board(model: Model) -> Vec<(usize, Vec<u8>)> {
    let antennas = match model {
        Model::Ar9300 | Model::Ar9580 => 0x77,
        Model::Ar9462 => 0x33,
        _ => 0x11,
    };
    // With one antenna there is only 2.4 GHz.
    let bands = if matches!(model, Model::Ar9485 | Model::Ar9565) {
        2
    } else {
        3
    };
    vec![
        (2, OWN.to_vec()),
        (32, vec![antennas, bands]),
        (48, vec![0]),
    ]
}

/// Writes a piece as the maker does: backwards from a place, with its sum.
pub fn write_back(memory: &mut [u8], last: usize, from: u8, changes: &[(usize, Vec<u8>)]) -> usize {
    let mut body = Vec::new();
    let mut at = 0;
    for (place, data) in changes {
        let mut skips = place - at;
        while skips > 255 {
            body.extend([255, 0]);
            skips -= 255;
        }
        body.extend([skips as u8, data.len() as u8]);
        body.extend(data);
        at = place + data.len();
    }
    const CHANGES: u8 = 3;
    let sum = body.iter().map(|&byte| u16::from(byte)).sum::<u16>();
    let size = body.len();
    let start = [CHANGES << 5 | from, (size >> 4) as u8, (size << 4) as u8, 0];
    let whole = [&start[..], &body, &sum.to_le_bytes()].concat();
    for (back, byte) in whole.iter().enumerate() {
        memory[last - back] = *byte;
    }
    last - whole.len()
}

/// The place where the card is.
#[derive(Clone)]
pub struct Wire(pub Rc<RefCell<Fake>>);

impl Clock for Wire {
    fn now(&self) -> u64 {
        self.0.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        self.0.borrow_mut().time += if waited > 5 { 1000 } else { 100 };
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().wait(milliseconds);
    }
}

impl Slot for Wire {
    fn read(&mut self, register: u32) -> u32 {
        self.0.borrow_mut().read(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.0.borrow_mut().write(register, value);
    }

    fn address(&self) -> u32 {
        assert!((START as usize).is_multiple_of(ALIGNMENT));
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        self.0.borrow().word(at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.0.borrow_mut().set_word(at, value);
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.0.borrow().memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.0.borrow_mut().memory[at..at + data.len()].copy_from_slice(data);
    }
}

/// The two ways of reaching them.
#[allow(clippy::large_enum_variant)]
pub enum Way {
    Inside(Pci<Wire>),
    Outside(Usb<usb::Cable>),
}

macro_rules! either {
    ($own:expr, $one:ident => $what:expr) => {
        match $own {
            Way::Inside($one) => $what,
            Way::Outside($one) => $what,
        }
    };
}

impl Clock for Way {
    fn now(&self) -> u64 {
        either!(self, one => one.now())
    }

    fn rest(&mut self, waited: u64) {
        either!(self, one => one.rest(waited));
    }

    fn sleep(&mut self, milliseconds: u64) {
        either!(self, one => one.sleep(milliseconds));
    }
}

type Answer<T = ()> = Result<T, Failure<Gone>>;

impl Link for Way {
    type Error = Gone;

    fn read(&mut self, register: u32) -> Answer<u32> {
        either!(self, one => one.read(register))
    }

    fn write(&mut self, register: u32, value: u32) -> Answer {
        either!(self, one => one.write(register, value))
    }

    fn pause(&mut self, microseconds: u32) -> Answer {
        either!(self, one => one.pause(microseconds))
    }

    fn prepare(&mut self) -> Answer {
        either!(self, one => one.prepare())
    }

    fn open(&mut self) -> Answer {
        either!(self, one => one.open())
    }

    fn receive(&mut self) -> Answer<Option<Arrival>> {
        either!(self, one => one.receive())
    }

    fn send(&mut self, outgoing: &Outgoing) -> Answer<bool> {
        either!(self, one => one.send(outgoing))
    }

    fn outcome(&mut self) -> Answer<Option<Outcome>> {
        either!(self, one => one.outcome())
    }

    fn room(&self, queue: usize) -> usize {
        either!(self, one => one.room(queue))
    }

    fn send_row(&mut self, outgoing: &Outgoing, parts: &[Part]) -> Answer<bool> {
        either!(self, one => one.send_row(outgoing, parts))
    }

    fn waiting(&self) -> usize {
        either!(self, one => one.waiting())
    }

    fn is_for(&mut self, model: Model) {
        either!(self, one => one.is_for(model));
    }

    fn goes_to(&mut self, is_five: bool, speaks: u8) {
        either!(self, one => one.goes_to(is_five, speaks));
    }

    fn begin(&mut self) -> Answer {
        either!(self, one => one.begin())
    }

    fn quiet(&mut self) -> Answer {
        either!(self, one => one.quiet())
    }

    fn go_on(&mut self, mac: Mac) -> Answer {
        either!(self, one => one.go_on(mac))
    }

    fn meet(&mut self, partner: &Partner) -> Answer {
        either!(self, one => one.meet(partner))
    }

    fn part(&mut self) -> Answer {
        either!(self, one => one.part())
    }

    fn notes(&mut self) -> u32 {
        either!(self, one => one.notes())
    }

    fn take_note(&mut self, which: u32) -> [u32; 4] {
        either!(self, one => one.take_note(which))
    }
}

pub type Card = Chip<Way>;

/// The real one, if there is one, or something that takes as much.
pub fn program(model: Model) -> Vec<u8> {
    match std::env::var("WIFI_FIRMWARE") {
        Ok(place) => std::fs::read(format!("{place}/{}", cable::program(model))).unwrap(),
        Err(_) => {
            let some = (0..51_009_u32).map(|at| ((at * 7) >> 3) as u8);
            let name = if is_7010(model) { "magpie" } else { "" };
            some.chain(name.bytes()).collect()
        }
    }
}

pub fn off(model: Model) -> (Card, Rc<RefCell<Fake>>) {
    let fake = Rc::new(RefCell::new(Fake::new(model)));
    let way = if is_usb(model) {
        let mut link = Usb::new(usb::Cable(fake.clone()));
        link.give(program(model));
        Way::Outside(link)
    } else {
        Way::Inside(Pci::new(Wire(fake.clone())))
    };
    (Chip::new(way, model, SPARE), fake)
}

pub fn started(model: Model) -> (Card, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(model);
    chip.start().unwrap();
    (chip, fake)
}
