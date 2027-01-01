//! The made-up chip in a slot, with the rings of notes.

use super::{
    BY_HEAT, BY_POWER, Card, Fake, HEARERS, INSIDE_ALL, ONLY_TWO, OUTSIDE_ALL, Reach, card,
};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_mediatek_old::pci::{MEMORY, Pci, REGISTERS, Slot};
use wifi_mediatek_old::{CONFIG, Clock};

pub const BY_PCI: [Card; 4] = [
    card(0x7662_0022, OUTSIDE_ALL, BY_HEAT | HEARERS),
    card(0x7612_0044, INSIDE_ALL, BY_POWER),
    card(0x7602_0011, OUTSIDE_ALL | ONLY_TWO, 0),
    card(0x7632_0044, INSIDE_ALL, 0),
];

/// Where the shared memory is.
const START: u32 = 0x3000_0000;

/// What can go wrong in a slot.
#[derive(Default)]
pub struct Extra {
    /// It does not take anything.
    pub holds: bool,
    /// It says that something is there a little before it is.
    pub is_late: bool,
    late: Vec<(usize, u32)>,
    /// The next frame goes in two notes.
    pub is_split: bool,
}

pub struct Board<const SINGLE: bool = false> {
    fake: Rc<RefCell<Fake>>,
    extra: Rc<RefCell<Extra>>,
    memory: Vec<u8>,
}

fn word(memory: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*memory[at..].first_chunk().unwrap())
}

impl<const SINGLE: bool> Board<SINGLE> {
    pub fn new(fake: Rc<RefCell<Fake>>) -> (Self, Rc<RefCell<Extra>>) {
        // Those of PCI have in it that they were made up, and it is not so.
        if !SINGLE {
            fake.borrow_mut().inside[4] |= 0b10;
        }
        fake.borrow_mut().radio.is_slot = true;
        let extra = Rc::new(RefCell::new(Extra::default()));
        let board = Self {
            fake,
            extra: extra.clone(),
            memory: vec![0xEE; MEMORY],
        };
        (board, extra)
    }

    fn at(address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared");
        assert!((at as usize) < MEMORY, "that is not shared");
        at as usize
    }

    fn ring(&self, at: u32) -> [u32; 4] {
        [0, 4, 8, 12].map(|more| self.fake.borrow().register(at + more))
    }

    fn follow(&mut self, queue: u32) {
        let ring = 0x300 + 0x10 * queue;
        if self.extra.borrow().holds {
            return;
        }
        loop {
            let [start, count, host, own] = self.ring(ring);
            assert!(host < count && own < count);
            if host == own {
                return;
            }
            assert_eq!(self.fake.borrow().register(0x208) & 0b101, 0b101);
            let note = Self::at(start) + own as usize * 16;
            let how = word(&self.memory, note + 4);
            assert_eq!(how >> 31, 0, "it was already taken");
            let about = word(&self.memory, note + 12);
            let part = |at: usize, size: u32| {
                let from = Self::at(word(&self.memory, at));
                self.memory[from..from + size as usize].to_vec()
            };
            let mut whole = part(note, how >> 16 & 0x3FFF);
            if queue == 8 {
                assert_eq!(how & 0xC000_FFFF, 1 << 30);
                self.fake.borrow_mut().order(about, &whole);
            } else {
                assert_eq!(how & 0xC000_C000, 1 << 14);
                assert_eq!(about, 1 << 19 | 1 << 24 | 2 << 25);
                whole.extend(part(note + 8, how & 0x3FFF));
                self.fake.borrow_mut().send(queue as usize, &whole);
            }
            self.memory[note + 7] |= 0x80;
            let next = (own + 1) % count;
            self.fake.borrow_mut().registers.insert(ring + 12, next);
        }
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self, ring: u32) {
        loop {
            let [start, count, host, own] = self.ring(ring);
            let mut fake = self.fake.borrow_mut();
            if count == 0 || own == host || fake.register(0x208) & 0b100 == 0 {
                return;
            }
            let (about, data) = if ring == 0x3D0 {
                let Some(answer) = fake.answers.pop_front() else {
                    return;
                };
                answer
            } else {
                let Some((_, packet)) = fake.arrivals.pop_front() else {
                    return;
                };
                // How long it is and what goes after are only said by USB.
                let data = packet.get(4..packet.len().saturating_sub(4));
                (0, data.unwrap_or(&[]).to_vec())
            };
            let note = Self::at(start) + own as usize * 16;
            let room = word(&self.memory, note + 4);
            assert_eq!(room & 0xC000_FFFF, 0, "it is not free");
            assert!(data.len() <= (room >> 16) as usize);
            let place = Self::at(word(&self.memory, note));
            self.memory[place..place + data.len()].copy_from_slice(&data);
            self.memory[note + 12..note + 16].copy_from_slice(&about.to_le_bytes());
            let mut extra = self.extra.borrow_mut();
            let is_split = ring == 0x3C0 && std::mem::take(&mut extra.is_split);
            if is_split {
                fake.arrivals.push_front((0, vec![0xAA; 100]));
            }
            let how = 1 << 31 | u32::from(!is_split) << 30 | (data.len() as u32) << 16;
            fake.registers.insert(ring + 12, (own + 1) % count);
            if extra.is_late {
                extra.late.push((note + 4, how));
                return;
            }
            self.memory[note + 4..note + 8].copy_from_slice(&how.to_le_bytes());
        }
    }

    fn change(&mut self, register: u32, value: u32) {
        assert!(u64::from(register) < REGISTERS && register.is_multiple_of(4));
        let mut fake = self.fake.borrow_mut();
        if fake.is_gone {
            return;
        }
        match register {
            0x24 if value & 1 << 30 != 0 => {
                assert_eq!(value >> 6 & 0b11, 0);
                let at = (value >> 16 & 0x3FF) as usize;
                assert_eq!(at % 16, 0);
                let four: Vec<u8> = fake.inside[at..at + 16].to_vec();
                let is_empty = four.iter().all(|&byte| byte == 0xFF);
                for (register, four) in (0x28..).step_by(4).zip(four.as_chunks().0) {
                    fake.registers.insert(register, u32::from_le_bytes(*four));
                }
                let is_empty = if is_empty { 0x3F } else { 0 };
                let kept = value & !(1 << 30) & !0x3F;
                fake.registers.insert(register, kept | is_empty);
            }
            0x20C => {
                assert_eq!(value, !0);
                assert_eq!(fake.register(0x208) & 0b101, 0, "it is still moving things");
                for ring in (0x30C..=0x3DC).step_by(0x10) {
                    fake.registers.insert(ring, 0);
                }
            }
            0x70C if SINGLE => {
                assert_eq!((value, fake.register(0x74C)), (0x300, 0));
                assert!(!fake.card.is_shared());
                fake.start_single(None);
            }
            0x718 => match value {
                1 => fake.is_working = false,
                3 if SINGLE => {
                    assert!(fake.register(0x74C) == 0 && fake.card.is_shared());
                    fake.start_single(None);
                }
                2 => {
                    assert_eq!(fake.register(0x74C), 0);
                    fake.start_program();
                }
                4 => {
                    assert_eq!(fake.register(0x74C), 0);
                    fake.correct();
                }
                other => panic!("{other}"),
            },
            0x8_0000.. => {
                let part = fake.register(0x74C);
                assert!(part != 0 || SINGLE);
                let at = part + (register - 0x8_0000);
                fake.memory.extend((at..).zip(value.to_le_bytes()));
            }
            0x1_0000..0x1_D000 => fake.write(CONFIG | (register - 0x1_0000), value),
            _ => {
                fake.write(register, value);
                drop(fake);
                if let 0x308..0x3A0 = register
                    && register % 16 == 8
                {
                    let queue = (register - 0x308) / 16;
                    if self.ring(register - 8)[1] != 0 {
                        self.follow(queue);
                    }
                }
            }
        }
    }

    fn look(&mut self, register: u32) -> u32 {
        assert!(u64::from(register) < REGISTERS);
        if self.fake.borrow().is_gone {
            return !0;
        }
        if let 0x3CC | 0x3DC = register {
            self.give(register - 12);
        }
        let mut fake = self.fake.borrow_mut();
        match register {
            0x1_0000..0x1_D000 => fake.read(CONFIG | (register - 0x1_0000)),
            _ => fake.read(register),
        }
    }
}

impl<const SINGLE: bool> Slot for Board<SINGLE> {
    fn read(&mut self, register: u32) -> u32 {
        self.look(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.change(register, value);
    }

    fn address(&self) -> u32 {
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        word(&self.memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl<const SINGLE: bool> Clock for Board<SINGLE> {
    fn now(&self) -> u64 {
        self.fake.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.sleep(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().wait(milliseconds);
        for (note, how) in self.extra.borrow_mut().late.drain(..) {
            self.memory[note..note + 4].copy_from_slice(&how.to_le_bytes());
        }
    }
}

impl Reach for Pci<Board<true>> {
    const CARDS: &[Card] = &super::single::SINGLE_BY_PCI;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Pci::new(Board::new(fake).0)
    }
}

impl Reach for Pci<Board> {
    const CARDS: &[Card] = &BY_PCI;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Pci::new(Board::new(fake).0)
    }
}
