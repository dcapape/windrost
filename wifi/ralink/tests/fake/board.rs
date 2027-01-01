//! The same chips in a slot: their registers seen from the computer, and the memory that both share.

use super::{Card, Fake, Reach, card};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_ralink::pci::{MEMORY, Pci, REGISTERS, Slot};
use wifi_ralink::{Clock, Model};

pub const BY_PCI: [Card; 8] = [
    card(Model::Rt2860, 0x2860_0101, 1, 1, 2),
    card(Model::Rt2860, 0x2872_0200, 4, 2, 2),
    card(Model::Rt2860, 0x3090_0210, 5, 1, 1),
    card(Model::Rt2860, 0x3390_0211, 0xB, 1, 1),
    card(Model::Rt2860, 0x3090_0211, 8, 2, 2),
    card(Model::Rt2860, 0x3572_0221, 9, 2, 2),
    card(Model::Rt3290, 0x3290_0010, 0x3290, 1, 1),
    card(Model::Rt2860, 0x5392_0222, 0x5392, 2, 2),
];

/// Where the memory is, for the chip.
const START: u32 = 0x1234_5000;
const PROGRAM: u16 = 0x2000;
const RECEIVED: u16 = 0x290;

#[derive(Default)]
pub struct Extra {
    /// It takes nothing of what it is given.
    pub holds: bool,
    /// Each thing that it leaves arrives a little after it says it.
    pub is_late: bool,
    late: Option<(usize, u32)>,
}

/// The memory with what is written inside, when it is another chip: it is spoken to in series.
#[derive(Default)]
struct Serial {
    /// What it has been told since it was chosen, with a one before.
    told: Option<u32>,
    gives: Option<(u16, u32)>,
    line: bool,
}

pub struct Board {
    fake: Rc<RefCell<Fake>>,
    extra: Rc<RefCell<Extra>>,
    memory: Vec<u8>,
    serial: Serial,
}

fn word(memory: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*memory[at..].first_chunk().unwrap())
}

impl Board {
    pub fn new(fake: Rc<RefCell<Fake>>) -> (Self, Rc<RefCell<Extra>>) {
        let extra = Rc::new(RefCell::new(Extra::default()));
        let board = Self {
            fake,
            extra: extra.clone(),
            memory: vec![0xEE; MEMORY],
            serial: Serial::default(),
        };
        (board, extra)
    }

    fn at(address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared");
        assert!((at as usize) < MEMORY, "that is not shared");
        at as usize
    }

    fn kind(&self) -> u32 {
        self.fake.borrow().card.kind()
    }

    /// The first ones have what is written inside in another chip.
    fn has_serial(&self) -> bool {
        [0x2860, 0x2872].contains(&self.kind())
    }

    fn follow(&mut self, queue: u16) {
        let ring = 0x230 + 0x10 * queue;
        if self.extra.borrow().holds {
            return;
        }
        loop {
            let mut fake = self.fake.borrow_mut();
            let [start, count, host, own] = [0, 4, 8, 12].map(|more| fake.register(ring + more));
            assert_eq!(count, 64);
            assert!(host < count);
            if host == own {
                return;
            }
            let note = Self::at(start) + own as usize * 16;
            let how = word(&self.memory, note + 4);
            let [first, last] = [how >> 16 & 0x3FFF, how & 0x3FFF];
            // The second part is the last one, and it has not been taken yet.
            assert_eq!(how & 0xC000_C000, 0x4000);
            assert_eq!(word(&self.memory, note + 12), 0x0500_0000);
            assert_eq!(first as usize, fake.card.about().0);
            let part = |memory: &[u8], at: usize, size: u32| {
                let from = Self::at(word(memory, at));
                memory[from..from + size as usize].to_vec()
            };
            let about = part(&self.memory, note, first);
            let whole = part(&self.memory, note + 8, last);
            fake.send(queue.into(), &about, &whole);
            self.memory[note + 7] |= 0x80;
            fake.registers.insert(ring + 12, (own + 1) % count);
        }
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        loop {
            let mut fake = self.fake.borrow_mut();
            let [start, count, host, own] =
                [0, 4, 8, 12].map(|more| fake.register(RECEIVED + more));
            if count == 0 || own == host || !fake.moves() {
                return;
            }
            let Some(packet) = fake.arrivals.pop_front() else {
                return;
            };
            // As by USB: how long it is, what it is, and what is said of it.
            let size = packet
                .first_chunk()
                .map_or(0, |four| u32::from_le_bytes(*four)) as usize;
            let size = size.min(packet.len().saturating_sub(4)).min(4096);
            let data = &packet[packet.len().min(4)..][..size];
            let about = packet.get(4 + size..).and_then(|rest| rest.first_chunk());
            let note = Self::at(start) + own as usize * 16;
            assert_eq!(word(&self.memory, note + 4) >> 31, 0, "it is not free");
            let place = Self::at(word(&self.memory, note));
            self.memory[place..place + size].copy_from_slice(data);
            self.memory[note + 12..note + 16].copy_from_slice(about.unwrap_or(&[0; 4]));
            let how = 1 << 31 | 1 << 30 | (size as u32) << 16;
            fake.registers.insert(RECEIVED + 12, (own + 1) % count);
            let mut extra = self.extra.borrow_mut();
            if extra.is_late {
                extra.late = Some((note + 4, how));
                return;
            }
            self.memory[note + 4..note + 8].copy_from_slice(&how.to_le_bytes());
        }
    }

    /// The other chip looks at what it is told each time that the clock goes up.
    fn talk(&mut self, value: u32) {
        let before = self.fake.borrow().register(4);
        self.fake.borrow_mut().registers.insert(4, value & 0b111);
        if value & 2 == 0 {
            self.serial = Serial::default();
            return;
        }
        if before & 1 != 0 || value & 1 == 0 {
            return;
        }
        if let Some((word, left)) = &mut self.serial.gives {
            *left = left.checked_sub(1).expect("it has nothing more");
            self.serial.line = *word >> *left & 1 != 0;
            return;
        }
        let bit = value >> 2 & 1;
        let told = match self.serial.told {
            // It begins with a one.
            None if bit == 0 => return,
            None => 1,
            Some(told) => told << 1 | bit,
        };
        self.serial.told = Some(told);
        // The one, the order, and eight that say which.
        if told >> 10 != 0 {
            assert_eq!(told >> 8, 0b110);
            let at = (told & 0xFF) as usize * 2;
            let inside = self.fake.borrow().inside;
            let word = u16::from_le_bytes([inside[at], inside[at + 1]]);
            self.serial.gives = Some((word, 16));
        }
    }

    fn read_fuses(&mut self, control: u16, value: u32) {
        let mut fake = self.fake.borrow_mut();
        assert_eq!(value >> 6 & 0b11, 0);
        let at = (value >> 17 & 0x3FF) as usize * 2;
        assert_eq!(at % 16, 0);
        let data = if control == 0x24 {
            [0x28, 0x2C, 0x30, 0x34]
        } else {
            [0x59C, 0x598, 0x594, 0x590]
        };
        for (which, register) in data.into_iter().enumerate() {
            let own = word(&fake.inside, at + which * 4);
            fake.registers.insert(register, own);
        }
        fake.registers.insert(control, value & !(1 << 30));
    }

    /// What it needs before its program.
    fn check_program(&self) {
        let fake = self.fake.borrow();
        assert_eq!(fake.register(0x1204), 0b10);
        if [0x3290, 0x3572, 0x5390, 0x5392].contains(&fake.card.kind()) {
            assert_eq!(fake.register(0x10C) & 0x402, 0x402, "it sleeps");
        }
        if fake.card.kind() == 0x3290 {
            assert_eq!(fake.register(0x80) & 0xFF00_003B, 0xFF00_0023, "it is off");
        }
    }

    fn change(&mut self, register: u32, value: u32) {
        assert!(u64::from(register) < REGISTERS);
        if self.fake.borrow().is_gone {
            return;
        }
        let at = register as u16;
        match at {
            4 if self.has_serial() => self.talk(value),
            0x24 | 0x580 if value & 1 << 30 != 0 => self.read_fuses(at, value),
            0x400 => {
                let mut fake = self.fake.borrow_mut();
                let before = fake.register(at);
                fake.write(at, value);
                if value == 1 {
                    assert_eq!(before, 0);
                    drop(fake);
                    self.check_program();
                    self.fake.borrow_mut().start_program(PROGRAM);
                }
            }
            PROGRAM..0x4000 => {
                let mut fake = self.fake.borrow_mut();
                assert_eq!(fake.register(0x400), 1 << 16);
                fake.memory.extend((at..).zip(value.to_le_bytes()));
            }
            0x20C => {
                let mut fake = self.fake.borrow_mut();
                assert_eq!(value & 0x1_003F, 0x1_003F);
                assert_eq!(fake.register(0x208) & 0b101, 0, "it is still moving things");
                for ring in (0x23C..=0x29C).step_by(0x10) {
                    fake.registers.insert(ring, 0);
                }
            }
            _ => {
                self.fake.borrow_mut().write(at, value);
                if let 0x238 | 0x248 | 0x258 | 0x268 = at
                    && self.fake.borrow().moves()
                {
                    self.follow((at - 0x238) / 0x10);
                }
            }
        }
    }

    fn look(&mut self, register: u32) -> u32 {
        assert!(u64::from(register) < REGISTERS);
        if self.fake.borrow().is_gone {
            return !0;
        }
        let at = register as u16;
        if at == 0x29C {
            self.give();
        }
        let has_serial = self.has_serial();
        let kind = self.kind();
        let mut fake = self.fake.borrow_mut();
        match at {
            4 if has_serial => fake.register(4) | 1 << 4 | u32::from(self.serial.line) << 3,
            0x580 if !has_serial && kind != 0x3290 => fake.register(at) | 1 << 31,
            0x24 if kind == 0x3290 => fake.register(at) | 1 << 31,
            // The clock is not there until it is told how to be.
            0x20 if kind == 0x3290 && fake.register(0x58) == 0x618 => fake.register(at) | 0xC0_0000,
            0x80 if kind == 0x3290 => fake.register(at) & !0x100 | u32::from(fake.is_allowed) << 8,
            _ => fake.read(at),
        }
    }
}

impl Slot for Board {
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

impl Clock for Board {
    fn now(&self) -> u64 {
        self.fake.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.sleep(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().wait(milliseconds);
        if let Some((note, how)) = self.extra.borrow_mut().late.take() {
            self.memory[note..note + 4].copy_from_slice(&how.to_le_bytes());
        }
    }
}

impl Reach for Pci<Board> {
    const CARDS: &[Card] = &BY_PCI;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        let is_express = fake.borrow().card.kind() != 0x2860;
        Pci::new(Board::new(fake).0, is_express)
    }
}
