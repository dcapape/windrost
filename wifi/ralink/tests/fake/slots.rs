//! The made-up cards of PCI from before 802.11n: their registers seen from the computer, and the memory
//! that both share, with its rings.

use super::old::OLD_BY_PCI;
use super::{Card, Fake, Reach};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_ralink::Clock;
use wifi_ralink::pci::{Pci, Slot, memory, registers};

/// Where the memory is, for the chip.
pub(super) const START: u32 = 0x1234_5000;
const PROGRAM: u16 = 0x4000;
const NOTE: usize = 64;

#[derive(Default)]
pub struct More {
    /// It takes nothing of what it is given.
    pub holds: bool,
    /// How many things have been left in the memory.
    pub given: u32,
}

/// The memory with what is written inside, which is spoken to in series.
#[derive(Default)]
pub(super) struct Serial {
    told: Option<u32>,
    gives: Option<(u16, u32)>,
    pub line: bool,
    pub value: u32,
}

impl Serial {
    /// The other chip looks at what it is told each time that the clock goes up.
    pub fn talk(&mut self, value: u32, inside: &[u8; 512], width: u32) {
        const CLOCK: u32 = 1 << 1;
        const IS_CHOSEN: u32 = 1 << 2;
        let before = std::mem::replace(&mut self.value, value);
        assert_eq!(value & !0b1110, 0);
        if value & IS_CHOSEN == 0 {
            *self = Self::default();
            return;
        }
        if before & CLOCK != 0 || value & CLOCK == 0 {
            return;
        }
        if let Some((word, left)) = &mut self.gives {
            *left = left.checked_sub(1).expect("it has nothing more");
            self.line = *word >> *left & 1 != 0;
            return;
        }
        let bit = value >> 3 & 1;
        let told = match self.told {
            None if bit == 0 => return,
            None => 1,
            Some(told) => told << 1 | bit,
        };
        self.told = Some(told);
        if told >> (width + 2) != 0 {
            assert_eq!(told >> width, 0b110);
            let at = (told & ((1 << width) - 1)) as usize * 2;
            self.gives = Some((u16::from_le_bytes([inside[at], inside[at + 1]]), 16));
        }
    }
}

pub struct Slots {
    fake: Rc<RefCell<Fake>>,
    pub more: Rc<RefCell<More>>,
    memory: Vec<u8>,
    serial: Serial,
    /// The next note of each ring to send, and of the one to receive.
    sent: [usize; 4],
    received: usize,
    /// It has been told where they start.
    is_open: bool,
}

impl Slots {
    pub fn new(fake: Rc<RefCell<Fake>>) -> Self {
        let size = memory(fake.borrow().card.model);
        Self {
            fake,
            more: Rc::default(),
            memory: vec![0xEE; size],
            serial: Serial::default(),
            sent: [0; 4],
            received: 0,
            is_open: false,
        }
    }

    fn at(&self, address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared") as usize;
        assert!(at < self.memory.len(), "that is not shared");
        at
    }

    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes(*self.memory[at..].first_chunk().unwrap())
    }

    fn follow(&mut self, queue: usize) {
        if self.more.borrow().holds {
            return;
        }
        let register = |at: u16| self.fake.borrow().register(at);
        let start = self.at(register(0x3400 + 4 * queue as u16));
        let count = (register(0x3418) >> (8 * queue) & 0xFF) as usize;
        assert_eq!((count, register(0x341C) >> 16 & 0x3F), (32, 16));
        assert_eq!(register(0x342C) >> (2 * queue) & 3, 2);
        loop {
            let which = self.sent[queue];
            let note = start + which * NOTE;
            let first = self.number(note);
            if first & 1 == 0 {
                return;
            }
            assert_eq!(first & 2, 2);
            let size = (first >> 16 & 0xFFF) as usize;
            assert_eq!(self.number(note + 44) as usize, size);
            let words = [1, 5].map(|at| self.number(note + 4 * at));
            assert_eq!(words[0] >> 29, 1, "it is in one piece");
            let tag = words[1] >> 8 & 0xFF;
            assert_eq!(tag as usize, queue << 5 | which);
            let from = self.at(self.number(note + 24));
            let mut whole = self.memory[note..note + 24].to_vec();
            // What the port does not have.
            whole[0] &= !1;
            whole[7] &= !0x20;
            whole[21] = 0;
            whole.extend(&self.memory[from..from + size]);
            let mut fake = self.fake.borrow_mut();
            fake.tag = tag;
            fake.send_old(queue, &whole);
            self.memory[note] &= !1;
            self.sent[queue] = (which + 1) % count;
        }
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        let register = |at: u16| self.fake.borrow().register(at);
        if !self.is_open || register(0x3458) & 1 == 0 {
            return;
        }
        let start = self.at(register(0x3450));
        let shape = register(0x3454);
        let count = (shape & 0xFF) as usize;
        assert_eq!((count, shape >> 8), (64, 4 << 8 | 16));
        loop {
            let note = start + self.received * NOTE;
            if self.number(note) & 1 == 0 {
                return;
            }
            let Some(packet) = self.fake.borrow_mut().arrivals.pop_front() else {
                return;
            };
            let place = self.at(self.number(note + 20));
            let data = packet.get(24..).unwrap_or(&[]);
            self.memory[place..place + data.len()].copy_from_slice(data);
            let mut about = packet[..packet.len().min(20)].to_vec();
            about.resize(20, 0);
            // Now it belongs to the computer.
            about[0] &= !1;
            self.memory[note..note + 20].copy_from_slice(&about);
            self.received = (self.received + 1) % count;
            self.more.borrow_mut().given += 1;
        }
    }

    fn change(&mut self, register: u32, value: u32) {
        let model = self.fake.borrow().card.model;
        assert!(u64::from(register) < registers(model) && register % 4 == 0);
        let mut fake = self.fake.borrow_mut();
        if fake.is_gone {
            return;
        }
        let at = register as u16;
        match at {
            0x3470 => {
                let inside = fake.inside;
                self.serial.talk(value, &inside, 8);
            }
            0x000C => {
                let before = fake.register(at);
                assert_eq!(value & !0b11, 0);
                if before & 0b11 == 0b10 && value == 0 {
                    assert_eq!((fake.register(0x2100), fake.register(0x0008)), (0, 0));
                    fake.start_from(PROGRAM, 8192);
                    self.is_open = false;
                    let is_working = fake.is_wrong == 0;
                    fake.is_wrong = fake.is_wrong.saturating_sub(1);
                    fake.is_working = is_working;
                    fake.registers.insert(at, u32::from(is_working) << 2);
                    return;
                }
                fake.registers.insert(at, value);
            }
            PROGRAM..0x6000 => {
                assert_eq!(fake.register(0x000C), 0b11);
                fake.memory.extend((at..).zip(value.to_le_bytes()));
            }
            0x0008 if value != 0 => {
                let mail = fake.register(0x2100).to_le_bytes();
                assert!(fake.has_program());
                assert_eq!((mail[3], mail[2], value & 0x80), (1, 0xFF, 0x80));
                fake.told.push((value as u8 & 0x7F, [mail[0], mail[1], 0]));
                fake.registers.insert(0x2100, 0);
                fake.registers.insert(at, value & 0x7F);
            }
            0x3430 => {
                drop(fake);
                for queue in 0..4 {
                    if value & 1 << queue != 0 {
                        assert!(self.is_open);
                        self.follow(queue);
                    }
                }
            }
            0x3434 => {
                assert_eq!(value & 0xF, 0xF);
                self.sent = [0; 4];
            }
            0x3458 => {
                let before = fake.register(at);
                if value & 2 != 0 && before & 2 == 0 || !self.is_open && value & 2 != 0 {
                    assert_eq!(before & 1, 0, "it is still leaving things");
                    self.received = 0;
                    self.is_open = true;
                }
                fake.registers.insert(at, value);
            }
            _ => fake.write_old(at, value),
        }
    }

    fn look(&mut self, register: u32) -> u32 {
        if self.fake.borrow().is_gone {
            return !0;
        }
        match register as u16 {
            0x3470 => self.serial.value | u32::from(self.serial.line) << 4,
            at => self.fake.borrow_mut().read_old(at),
        }
    }
}

impl Slot for Slots {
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
        if !self.fake.borrow().is_gone {
            self.give();
        }
        self.number(at)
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

impl Clock for Slots {
    fn now(&self) -> u64 {
        self.fake.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.sleep(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().wait(milliseconds);
    }
}

impl Reach for Pci<Slots> {
    const CARDS: &[Card] = &OLD_BY_PCI;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Pci::new(Slots::new(fake), false)
    }
}
