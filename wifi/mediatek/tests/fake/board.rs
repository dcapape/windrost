//! The same chip in a slot: its registers seen from the computer, and the memory that both share. As the
//! real one, it only answers whoever has taken it, and does not touch what it has not been given.

use super::{Fake, Reach, Way, word};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use wifi_mediatek::Clock;
use wifi_mediatek::pci::{ALIGNMENT, MEMORY, Pci, Slot};

/// Where the memory is, for the chip.
const START: u32 = 0x1234_5000;

const OWNER: u32 = 0xE_0010;
const WINDOW: std::ops::Range<u32> = 0x4_0000..0x5_0000;
const WINDOW_PART: u32 = 0xF_E24C;
/// Those of the newer ones. What is seen is said in the upper half, and what it had has to come back.
const NEWER_WINDOW: std::ops::Range<u32> = 0x13_0000..0x14_0000;
const NEWER_WINDOW_PART: u32 = 0x15_5024;
const NEWER_WINDOW_USUAL: u32 = 0x1805_4321;
const QUEUES: u32 = 0xD_4208;
/// Of the one with two halves: its reset, whose it is, what it says when it is new, and the window
/// through which it is seen whose turn it is.
const DOUBLE_RESET: u32 = 0x1F_8600;
const DOUBLE_OWNER: u32 = 0x1F_5034;
const DOUBLE_STATE: u32 = 0x8102_1604;
const TURNS: [u32; 2] = [0x4_0000, 0x4_0400];
const TURNS_PART: u32 = 0x820E_4008;
const CALLS: u32 = 0xD_41F0;
const PROGRAM: u32 = 0x7C06_00F0;
const RESET: u32 = 0x1800_0140;
const NEWER_RESET: u32 = 0x7C00_0140;
const MEMORY_SLEEP: u32 = 0x1801_1100;
const LOADER_OWNER: u32 = 0x1806_0010;

const IS_DONE: u32 = 1 << 31;
const IS_LAST: u32 = 1 << 30;

/// What each part of what is seen is, from the table of the Linux driver.
const SEEN: [(u32, u32, u32); 9] = [
    (0x9_0000, 0x1_0000, 0x0041_0000),
    (0x0_2000, 0x1000, 0x5400_0000),
    (0x1_0000, 0x1_0000, 0x7403_0000),
    (0xD_0000, 0x1_0000, 0x7C02_0000),
    (0xE_0000, 0x1_0000, 0x7C06_0000),
    (0x0_F000, 0x1000, 0x820C_D000),
    (0x3_0000, 0x1_0000, 0x820D_0000),
    (0xF_0000, 0x1_0000, 0x7C00_0000),
    (0x0_C000, 0x2000, 0x820C_8000),
];
/// The same, of the newer ones.
const NEWER_SEEN: [(u32, u32, u32); 9] = [
    (0x0_2000, 0x1000, 0x5400_0000),
    (0x0_C000, 0x2000, 0x820C_8000),
    (0x0_E000, 0x2000, 0x820C_C000),
    (0x1_0000, 0x1000, 0x7403_0000),
    (0x3_0000, 0x1_0000, 0x820D_0000),
    (0x9_0000, 0x1_0000, 0x0041_0000),
    (0xD_0000, 0x1_0000, 0x7C02_0000),
    (0xE_0000, 0x1_0000, 0x7C06_0000),
    (0xF_0000, 0x1_0000, 0x7C00_0000),
];
/// What the last two have besides.
const DOUBLE_SEEN: [(u32, u32, u32); 3] = [
    (0x4_0000, 0x1000, 0x0004_0000),
    (0xC_0000, 0x1_0000, 0x8102_0000),
    (0x1F_0000, 0x1_0000, 0x7002_0000),
];
const LAST_SEEN: [(u32, u32, u32); 3] = [
    (0x10_0000, 0x1_0000, 0x1801_0000),
    (0x1C_0000, 0x1_0000, 0x7001_0000),
    (0x1D_0000, 0x1_0000, 0x7404_0000),
];
/// Those of each radio: where they are seen from the start of the radio, and what they are.
const OF_RADIO: [(u32, u32, u32); 7] = [
    (0x0800, 0x400, 0x2000),
    (0x0C00, 0x400, 0x3000),
    (0x1000, 0x400, 0x4000),
    (0x1400, 0x800, 0x5000),
    (0x1E00, 0x200, 0x7000),
    (0x3400, 0x200, 0x9000),
    (0x4800, 0x800, 0xD000),
];

#[derive(Default)]
pub struct Extra {
    /// It has been given to its program, and it has been taken from it.
    was_given: bool,
    is_ours: bool,
    /// How many times it does not listen when it is asked for.
    pub deaf: u32,
    /// Nobody is there any more.
    pub is_gone: bool,
    /// It does not say that it has finished with the frames.
    pub holds: bool,
    pub held: Vec<u16>,
    /// It says it with others around, and of whom they are.
    pub releases: u32,
    /// The numbers that it has.
    numbers: HashSet<u16>,
    /// How much it puts in each place, if it is not all that fits.
    pub piece: Option<usize>,
    /// How many times it has been seen whose turn it is.
    pub turns: usize,
}

impl Extra {
    /// It no longer has those numbers.
    pub fn forget(&mut self, numbers: &[u16]) {
        numbers
            .iter()
            .for_each(|one| assert!(self.numbers.remove(one)));
    }
}

pub struct Board {
    pub fake: Rc<RefCell<Fake>>,
    pub extra: Rc<RefCell<Extra>>,
    memory: Vec<u8>,
}

impl Board {
    pub fn new(fake: Rc<RefCell<Fake>>) -> (Self, Rc<RefCell<Extra>>) {
        let extra = Rc::new(RefCell::new(Extra::default()));
        // What it has when the computer is turned on.
        let mut one = fake.borrow_mut();
        one.registers.insert(LOADER_OWNER, 1);
        one.registers.insert(0x7C02_4208, 1 << 27 | 1 << 0);
        one.registers.insert(0x7C02_42B0, 1 << 6);
        one.registers.insert(0x7C02_4204, 0xFFFF);
        one.registers.insert(0x7403_0188, 0xFF);
        if one.is_newer {
            one.registers.insert(NEWER_WINDOW_PART, NEWER_WINDOW_USUAL);
            one.registers.insert(TURNS_PART, 0x1234_5678);
            one.registers.insert(0x7404_0188, 0xFF);
        }
        drop(one);
        let board = Self {
            fake,
            extra: extra.clone(),
            memory: vec![0xEE; MEMORY],
        };
        (board, extra)
    }

    /// Which register is seen in a place.
    fn known(&self, place: u32) -> u32 {
        let is_newer = self.fake.borrow().is_newer;
        if is_newer {
            let part = self.fake.borrow().register(NEWER_WINDOW_PART);
            if NEWER_WINDOW.contains(&place) {
                assert_eq!(part & 0xFFFF, NEWER_WINDOW_USUAL & 0xFFFF);
                return part & 0xFFFF_0000 | (place - NEWER_WINDOW.start);
            }
            assert_eq!(part, NEWER_WINDOW_USUAL, "it is not as it was");
        }
        let more = {
            let fake = self.fake.borrow();
            let more = [(fake.is_double, DOUBLE_SEEN), (fake.is_last, LAST_SEEN)];
            more.into_iter().find(|one| one.0).map(|one| one.1)
        };
        let mut more = more.into_iter().flatten();
        if let Some(found) = more.find(|one| (one.0..one.0 + one.1).contains(&place)) {
            return found.2 + (place - found.0);
        }
        assert!(place < 0x10_0000, "there is not so much");
        if WINDOW.contains(&place) && !is_newer {
            let part = self.fake.borrow().register(WINDOW_PART);
            assert_eq!(part >> 16, 0);
            return part << 16 | (place - WINDOW.start);
        }
        for (radio, start) in [(0x2_0000, 0x820E_0000), (0xA_0000, 0x820F_0000)] {
            for (seen, size, own) in OF_RADIO {
                if (radio + seen..radio + seen + size).contains(&place) {
                    return start + own + (place - radio - seen);
                }
            }
        }
        let mut all = if is_newer { NEWER_SEEN } else { SEEN }.into_iter();
        let found = all.find(|one| (one.0..one.0 + one.1).contains(&place));
        let found = found.unwrap_or_else(|| panic!("{place:#x} is not known"));
        found.2 + (place - found.0)
    }

    fn register(&self, place: u32) -> u32 {
        self.fake.borrow().register(self.known(place))
    }

    fn set(&self, place: u32, value: u32) {
        let known = self.known(place);
        self.fake.borrow_mut().registers.insert(known, value);
    }

    fn is_window(&self, place: u32) -> bool {
        let is_newer = self.fake.borrow().is_newer;
        place
            == if is_newer {
                NEWER_WINDOW_PART
            } else {
                WINDOW_PART
            }
    }

    /// Whether it has a single ring for everything that it tells, and that of the orders elsewhere.
    fn is_single(&self) -> bool {
        let fake = self.fake.borrow();
        fake.is_newer || fake.register(0x7001_0200) & 0xFFFF == 0x7902
    }

    /// The rings of what it tells, of what comes from the air, and of what it has finished with.
    fn rings(&self) -> [u32; 3] {
        let fake = self.fake.borrow();
        match (fake.is_double, fake.is_last) {
            (true, _) => [0xD_4560, 0xD_4540, 0xD_4570],
            (_, true) => [0xD_4530, 0xD_4500, 0xD_4510],
            _ => [0xD_4500, 0xD_4520, 0xD_4520],
        }
    }

    fn is_open(&self, bit: u32) -> bool {
        self.register(QUEUES) & bit != 0
    }

    fn at(address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared");
        assert!((at as usize) < MEMORY, "that is not shared");
        at as usize
    }

    /// Everything that it has been given to send.
    fn take(&mut self, ring: u32) {
        let (start, count) = (self.register(ring), self.register(ring + 4));
        let limit = self.register(ring + 8);
        assert_eq!(start as usize % ALIGNMENT, 0);
        assert!(limit < count);
        while self.register(ring + 12) != limit {
            let turn = self.register(ring + 12);
            let note = Self::at(start) + turn as usize * 16;
            let about = word(&self.memory, note + 4);
            assert_eq!(about & (IS_DONE | IS_LAST), IS_LAST, "it is not new");
            assert_eq!(
                (word(&self.memory, note + 8), word(&self.memory, note + 12)),
                (0, 0)
            );
            let own = Self::at(word(&self.memory, note));
            let data = self.memory[own..own + (about >> 16 & 0x3FFF) as usize].to_vec();
            self.memory[note + 4..note + 8].copy_from_slice(&(about | IS_DONE).to_le_bytes());
            self.set(ring + 12, (turn + 1) % count);
            match ring {
                0xD_4410 if !self.is_single() => self.fake.borrow_mut().obey(&data),
                0xD_43F0 if self.is_single() => self.fake.borrow_mut().obey(&data),
                0xD_4400 => self.fake.borrow_mut().load(&data),
                0xD_4300 => self.carry(&data),
                _ => panic!("nobody uses {ring:#x}"),
            }
        }
    }

    fn carry(&mut self, before: &[u8]) {
        assert_eq!(before.len(), 64);
        let words: Vec<u32> = (0..16).map(|at| word(before, at * 4)).collect();
        // A single number, and a single piece.
        assert_eq!(
            (words[8] >> 16, words[9], words[12..].to_vec()),
            (0, 0, vec![0; 4])
        );
        let (number, size) = (words[8] as u16, words[11]);
        assert_eq!((number >> 15, size >> 15), (1, 1), "{words:x?}");
        let number = number & 0x7FFF;
        let own = Self::at(words[10]);
        let frame = self.memory[own..own + (size & 0xFFF) as usize].to_vec();
        assert_eq!(words[0] & 0xFFFF, 32 + frame.len() as u32);
        self.fake.borrow_mut().carry(0, words[..8].into(), &frame);
        let mut extra = self.extra.borrow_mut();
        assert!(extra.numbers.insert(number), "it already has {number}");
        if extra.holds {
            extra.held.push(number);
            return;
        }
        drop(extra);
        self.release(&[number]);
    }

    /// Says that it has finished with some.
    pub fn release(&self, numbers: &[u16]) {
        let mut extra = self.extra.borrow_mut();
        extra.releases += 1;
        numbers
            .iter()
            .for_each(|one| assert!(extra.numbers.remove(one)));
        // Half of the times it says it through each way.
        let way = [Way::Program, Way::Air][extra.releases as usize % 2];
        let mut fake = self.fake.borrow_mut();
        let packet = match fake.is_newer {
            true => newer_released(numbers),
            false => released(numbers),
        };
        fake.out.push_back((way, packet));
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        let piece = self.extra.borrow().piece;
        while self.is_open(1 << 2) {
            let Some((way, packet)) = self.fake.borrow_mut().out.pop_front() else {
                return;
            };
            let ring = match way {
                Way::Loader | Way::Program if self.is_single() => self.rings()[0],
                Way::Loader => 0xD_4500,
                Way::Program => 0xD_4540,
                Way::Air if packet.get(3).is_some_and(|one| one >> 3 == 6) => self.rings()[2],
                Way::Air => self.rings()[1],
            };
            let (start, count) = (self.register(ring), self.register(ring + 4));
            let (limit, turn) = (self.register(ring + 8), self.register(ring + 12));
            let first = word(&self.memory, Self::at(start) + 4) >> 16 & 0x3FFF;
            let piece = piece.unwrap_or(first as usize);
            let pieces: Vec<_> = packet.chunks(piece).collect();
            if ((limit + count - turn) % count) < pieces.len() as u32 {
                self.fake.borrow_mut().out.push_front((way, packet));
                return;
            }
            for (at, data) in pieces.iter().enumerate() {
                let turn = (turn + at as u32) % count;
                let note = Self::at(start) + turn as usize * 16;
                let about = word(&self.memory, note + 4);
                assert_eq!(about & (IS_DONE | IS_LAST), 0, "it is not free");
                assert!(data.len() <= (about >> 16) as usize);
                let own = Self::at(word(&self.memory, note));
                self.memory[own..own + data.len()].copy_from_slice(data);
                let last = if at + 1 == pieces.len() { IS_LAST } else { 0 };
                let about = (data.len() as u32) << 16 | last | IS_DONE;
                self.memory[note + 4..note + 8].copy_from_slice(&about.to_le_bytes());
                self.set(ring + 12, (turn + 1) % count);
            }
        }
    }
}

pub fn released(numbers: &[u16]) -> Vec<u8> {
    let mut packet = vec![0; 2];
    packet.extend((numbers.len() as u16 | 6 << 11).to_le_bytes());
    packet.extend([0; 4]);
    for (at, &number) in numbers.iter().enumerate() {
        if at % 3 == 0 {
            packet.extend((1_u32 << 31 | 1 << 14).to_le_bytes());
        }
        packet.extend((u32::from(number) << 16 | 1).to_le_bytes());
    }
    let size = packet.len() as u16;
    packet[..2].copy_from_slice(&size.to_le_bytes());
    packet
}

/// The same, as the newer ones say it: two together, and among them of whom they are and how it went.
pub fn newer_released(numbers: &[u16]) -> Vec<u8> {
    const NONE: u32 = 0x7FFF;
    let mut words = vec![(numbers.len() as u32) << 16 | 6 << 27, 5 << 16];
    for (at, two) in numbers.chunks(2).enumerate() {
        if at % 3 == 0 {
            words.push(1 << 31 | 1 << 12);
        }
        words.push(1 << 30 | 1 << 24);
        let second = two.get(1).map_or(NONE, |&one| one.into());
        words.push(u32::from(two[0]) | second << 15);
    }
    words[0] |= words.len() as u32 * 4;
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

impl Slot for Board {
    fn read(&mut self, place: u32) -> u32 {
        assert_eq!(place % 4, 0);
        let extra = self.extra.borrow();
        if extra.is_gone {
            return !0;
        }
        assert!(extra.is_ours || place == OWNER, "{place:#x} is not ours");
        drop(extra);
        if self.fake.borrow().is_double && TURNS.contains(&place) {
            let mut extra = self.extra.borrow_mut();
            assert_eq!(place, TURNS[extra.turns % 2]);
            extra.turns += 1;
            assert_eq!(self.fake.borrow().register(TURNS_PART), 0x1234_1807);
        }
        match place {
            WINDOW_PART | NEWER_WINDOW_PART if self.is_window(place) => {
                self.fake.borrow().register(place)
            }
            _ => self.register(place),
        }
    }

    fn write(&mut self, place: u32, value: u32) {
        assert_eq!(place % 4, 0);
        if self.extra.borrow().is_gone {
            return;
        }
        if place == OWNER {
            let mut extra = self.extra.borrow_mut();
            if extra.deaf > 0 {
                extra.deaf -= 1;
                return;
            }
            match value {
                1 => (extra.was_given, extra.is_ours) = (true, false),
                2 => {
                    assert!(extra.was_given, "nobody knows whose it was");
                    extra.is_ours = true;
                }
                _ => panic!("{value:#x}"),
            }
            let state = if extra.is_ours { 0 } else { 1 << 2 };
            drop(extra);
            return self.set(OWNER, state);
        }
        assert!(self.extra.borrow().is_ours, "{place:#x} is not ours");
        if self.is_window(place) {
            self.fake.borrow_mut().registers.insert(place, value);
            return;
        }
        let known = self.known(place);
        let is_newer = self.fake.borrow().is_newer;
        // Each one has its own.
        let known = match known {
            RESET | LOADER_OWNER if is_newer => panic!("that is of the others"),
            NEWER_RESET if self.fake.borrow().is_double => panic!("that is of the others"),
            NEWER_RESET if is_newer => {
                let sleeps = self.fake.borrow().register(MEMORY_SLEEP);
                assert_eq!(sleeps & 2, 2, "its memory may be asleep");
                RESET
            }
            known => known,
        };
        if self.fake.borrow().is_double && [DOUBLE_RESET, DOUBLE_OWNER].contains(&place) {
            let mut fake = self.fake.borrow_mut();
            assert_eq!(
                fake.register(MEMORY_SLEEP) & 2,
                2,
                "its memory may be asleep"
            );
            assert_eq!(
                fake.register(TURNS_PART),
                0x1234_5678,
                "it is not as it was"
            );
            if place == DOUBLE_RESET && value & 1 << 4 != 0 {
                fake.reset();
                fake.out.clear();
                fake.registers.insert(DOUBLE_STATE, 0);
                self.extra.borrow_mut().numbers.clear();
                self.extra.borrow_mut().held.clear();
            }
            if place == DOUBLE_OWNER {
                assert_eq!((value, fake.register(0x7002_8600)), (1, 0));
                fake.registers.insert(DOUBLE_STATE, 0xABCD_1D1E);
            }
            fake.registers.insert(known, value);
            return;
        }
        match known {
            RESET if value & 1 == 0 => {
                let mut fake = self.fake.borrow_mut();
                fake.reset();
                fake.out.clear();
                fake.registers.insert(RESET, 0);
                fake.registers.insert(LOADER_OWNER, 1);
                self.extra.borrow_mut().numbers.clear();
                self.extra.borrow_mut().held.clear();
            }
            RESET => {
                self.set(place, value | 1 << 4);
            }
            LOADER_OWNER => {
                assert_eq!(value, 2);
                // It is told how to work before.
                let fake = self.fake.borrow();
                assert_eq!(fake.registers.get(&0x0041_F23C), Some(&0));
                drop(fake);
                self.set(place, 0);
            }
            PROGRAM => panic!("only it says that"),
            _ => {
                let is_ring = (0xD_4300..0xD_4580).contains(&place);
                if is_ring && place & 0xF != 8 {
                    assert!(!self.is_open(0b101), "it is using it");
                }
                if place == CALLS {
                    let left = self.register(CALLS) & !value;
                    return self.set(CALLS, left);
                }
                self.fake.borrow_mut().write(known, value);
                if is_ring && place & 0xF == 8 && place < 0xD_4500 && self.is_open(1) {
                    self.take(place - 8);
                }
            }
        }
    }

    fn address(&self) -> u32 {
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        assert_eq!(at % 4, 0);
        if !self.extra.borrow().is_gone {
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
        self.fake.borrow_mut().now += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().now += milliseconds;
    }
}

impl Reach for Pci<Board> {
    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        let is_newer = fake.borrow().is_newer;
        let (is_double, is_last) = (fake.borrow().is_double, fake.borrow().is_last);
        let board = Board::new(fake).0;
        match (is_newer, is_double, is_last) {
            (_, true, _) => Pci::of(board, 0x7927),
            (_, _, true) => Pci::of(board, 0x7928),
            (true, ..) => Pci::of(board, 0x7925),
            _ => Pci::new(board),
        }
    }
}
