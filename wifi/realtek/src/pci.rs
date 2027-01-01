//! The chip through PCI Express. Its registers are in the memory of the computer, and what goes and
//! comes is in memory that both share: it goes around in rings of notes, and each one says where
//! something is and how long it is.
//!
//! It never interrupts: whoever uses it looks now and then.

use crate::link::{BEFORE, Link, Queue, Way};
use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi_card::Clock;
pub use wifi_card::Gone;

/// What it needs of the computer: some of its registers have to be written in pieces.
pub trait Slot: wifi_card::Slot {
    fn read_byte(&mut self, register: u32) -> u8;
    fn read_half(&mut self, register: u32) -> u16;
    fn write_byte(&mut self, register: u32, value: u8);
    fn write_half(&mut self, register: u32, value: u16);
}

/// Which of its windows has the registers, and how much there is of them.
pub const WINDOW: u8 = 2;
pub const REGISTERS: u64 = 0x1_0000;
/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = 0x1D_4000;
pub const ALIGNMENT: usize = 4096;

/// Which one a card with that maker and product is.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    match (vendor, product) {
        (0x10EC, 0xC821 | 0xB821) => Some(Model::Rtl8821c),
        (0x10EC, 0xB822) => Some(Model::Rtl8822b),
        (0x10EC, 0xC822 | 0xC82F) => Some(Model::Rtl8822c),
        (0x10EC, 0xD723) => Some(Model::Rtl8723d),
        (0x10EC, 0x8813) => Some(Model::Rtl8814a),
        _ => None,
    }
}

mod register {
    pub const HOW: u16 = 0x300;
    pub const MEMORY: u16 = 0x383;
    pub const TURNS_RESET: u16 = 0x39C;
    pub const RECEIVED: u16 = 0x338;
    pub const RECEIVED_COUNT: u16 = 0x382;
    pub const RECEIVED_TURN: u16 = 0x3B4;
    pub const PART: u16 = 0x3F4;
    pub const PART_AT: u16 = 0x3F8;
    pub const ORDERS: u16 = 0x1330;
}

/// A ring of what is sent: its registers, and where its notes and what they speak of are in the shared
/// memory.
struct Place {
    start: u16,
    /// How many there are, and where each one is, which that of its memory does not have.
    count_at: Option<u16>,
    turn_at: Option<u16>,
    count: u16,
    notes: usize,
    data: usize,
}

/// How much fits in each one, except in that of its memory.
const EACH: usize = 2048;
const NOTE: usize = 16;
const RECEIVED_NOTE: usize = 8;
const RECEIVED_COUNT: u16 = 128;
const RECEIVED_NOTES: usize = 0x1000;
const RECEIVED_DATA: usize = 0x5_4000;
/// The longest frame, with what the chip says of it.
const RECEIVED_EACH: usize = 0x3000;
const LONGEST: usize = 11454 + 24;

const fn place(registers: (u16, u16, u16), count: u16, notes: usize, data: usize) -> Place {
    Place {
        start: registers.0,
        count_at: Some(registers.1),
        turn_at: Some(registers.2),
        count,
        notes,
        data,
    }
}

const MEMORY_RING: usize = 0;
const ORDERS_RING: usize = 1;
const PLACES: [Place; 8] = [
    Place {
        start: 0x308,
        count_at: None,
        turn_at: None,
        count: 1,
        notes: 0,
        data: 0x2000,
    },
    place((0x1320, 0x1328, 0x132C), 16, 0x100, 0x4000),
    place((0x310, 0x380, 0x3B0), 16, 0x200, 0xC000),
    place((0x318, 0x384, 0x3A0), 16, 0x300, 0x1_4000),
    place((0x320, 0x386, 0x3A4), 16, 0x400, 0x1_C000),
    place((0x330, 0x38A, 0x3AC), 16, 0x500, 0x2_4000),
    place((0x328, 0x388, 0x3A8), 64, 0x600, 0x2_C000),
    // Nothing is sent through this one, but it has to be somewhere.
    place((0x340, 0x38C, 0x3B8), 16, 0xA00, 0x4_C000),
];

fn ring_of(queue: Queue) -> usize {
    match queue {
        Queue::Memory => MEMORY_RING,
        Queue::Orders => ORDERS_RING,
        Queue::Management => 2,
        Queue::Voice => 3,
        Queue::Video => 4,
        Queue::Background => 5,
        Queue::Usual => 6,
    }
}

pub struct Pci<S> {
    slot: S,
    /// It has a small processor: it knows nothing of long orders, and it is told less.
    is_small: bool,
    /// How much goes before each thing.
    before: usize,
    sent: [u16; 8],
    received: u16,
    /// Each thing that arrives has the next number, up to 8192.
    number: u16,
    /// When there was last room to send something.
    moved: u64,
}

/// A register that does not exist reads like this, and so does any of them if there is nobody there.
const NOTHING: u32 = !0;
/// Of where each ring is: the lower half, for this computer, and the upper one, for the chip.
const TURN: u32 = 0xFFF;

impl<S: Slot> Pci<S> {
    pub fn new(slot: S) -> Self {
        Self {
            slot,
            is_small: false,
            before: BEFORE,
            sent: [0; 8],
            received: 0,
            number: 0,
            moved: 0,
        }
    }

    /// At which note of a ring the chip is.
    fn turn(&mut self, register: u16, count: u16) -> Result<u16, Gone> {
        let turn = self.slot.read(register.into()) >> 16 & TURN;
        match u16::try_from(turn) {
            Ok(turn) if turn < count => Ok(turn),
            _ => Err(Gone.into()),
        }
    }

    /// Leaves a place for something to arrive.
    fn offer(&mut self, at: u16) {
        let note = RECEIVED_NOTES + usize::from(at) * RECEIVED_NOTE;
        let data = RECEIVED_DATA + usize::from(at) * RECEIVED_EACH;
        let address = self.slot.address() + data as u32;
        self.slot.set_word(note + 4, address);
        self.slot.set_word(note, LONGEST as u32);
    }

    /// Whether there is room, or there is soon.
    fn has_room(&mut self, place: &Place, at: u16) -> Result<bool, Gone> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        let Some(turn_at) = place.turn_at else {
            return Ok(true);
        };
        let start = self.now();
        loop {
            let now = self.now();
            if self.turn(turn_at, place.count)? != (at + 1) % place.count {
                self.moved = now;
                return Ok(true);
            }
            if now.saturating_sub(self.moved) >= TOO_LONG {
                return Err(Failure::Silent);
            }
            let waited = now.saturating_sub(start);
            if waited >= PATIENCE {
                return Ok(false);
            }
            self.rest(waited);
        }
    }

    /// Writes a byte of what the chip tells the computer of itself.
    fn adjust_link(&mut self, at: u16, value: u8) -> Result<(), Gone> {
        const VALUE: u16 = 0x3E8;
        const PLACE: u16 = 0x3F0;
        const WRITES: u8 = 1 << 0;
        let which = at & 0b11;
        self.write_byte(VALUE + which, value)?;
        self.write_half(PLACE, at & 0xFFC | 1 << (12 + which))?;
        self.write_byte(PLACE + 2, WRITES)?;
        // It is only so that it goes better.
        match self.until_byte(PLACE + 2, 0xFF, 0, 2) {
            Err(Failure::Silent) => Ok(()),
            result => result,
        }
    }

    /// Writes one of the adjustments of its link, for one of the two speeds that it can have.
    fn adjust_part(&mut self, is_second: bool, at: u8, value: u16) -> Result<(), Gone> {
        const WRITES: u8 = 1 << 5;
        const PART: u8 = 0x20;
        let page = u8::from(at >= PART) + if is_second { 2 } else { 0 };
        self.write_half(register::PART, value)?;
        self.write_byte(register::PART_AT, at & 0x1F)?;
        self.write_byte(register::PART_AT + 3, page)?;
        self.change_byte(register::PART_AT, 0, WRITES)?;
        // It is only so that it goes better.
        match self.until_byte(register::PART_AT, WRITES, 0, 2) {
            Err(Failure::Silent) => Ok(()),
            result => result,
        }
    }
}

impl<S: Slot> Link for Pci<S> {
    type Error = Gone;
    const WAY: Way = Way::Pci;

    fn read_byte(&mut self, register: u16) -> Result<u8, Gone> {
        Ok(self.slot.read_byte(register.into()))
    }

    fn read_half(&mut self, register: u16) -> Result<u16, Gone> {
        Ok(self.slot.read_half(register.into()))
    }

    fn read(&mut self, register: u16) -> Result<u32, Gone> {
        Ok(self.slot.read(register.into()))
    }

    fn write_byte(&mut self, register: u16, value: u8) -> Result<(), Gone> {
        self.slot.write_byte(register.into(), value);
        Ok(())
    }

    fn write_half(&mut self, register: u16, value: u16) -> Result<(), Gone> {
        self.slot.write_half(register.into(), value);
        Ok(())
    }

    fn write(&mut self, register: u16, value: u32) -> Result<(), Gone> {
        self.slot.write(register.into(), value);
        Ok(())
    }

    fn know(&mut self, model: Model) {
        (self.is_small, self.before) = (model.has_small_processor(), model.before());
    }

    fn outputs(&self) -> usize {
        1
    }

    fn restart(&mut self) -> Result<(), Gone> {
        const STOPS: u8 = 0xF7;
        const INTERRUPTS: [u16; 2] = [0xB0, 0xB8];
        const MORE_INTERRUPTS: u16 = 0x10B8;
        const BEGINS_AGAIN: u32 = 1 << 20;
        const NUMBERS: u32 = 1 << 15;
        const ORDERS_AGAIN: u32 = 1 << 16 | 1 << 8;
        for at in INTERRUPTS {
            self.write(at, 0)?;
        }
        if !self.is_small {
            self.write(MORE_INTERRUPTS, 0)?;
        }
        self.change_byte(register::HOW + 3, 0, STOPS)?;
        let address = self.slot.address();
        for (which, place) in PLACES.iter().enumerate() {
            if self.is_small && which == ORDERS_RING {
                continue;
            }
            for at in 0..usize::from(place.count) * NOTE / 4 {
                self.slot.set_word(place.notes + at * 4, 0);
            }
            if let Some(count_at) = place.count_at {
                self.write_half(count_at, place.count)?;
            }
            self.write(place.start, address + place.notes as u32)?;
        }
        for at in 0..RECEIVED_COUNT {
            self.offer(at);
        }
        self.write_half(register::RECEIVED_COUNT, RECEIVED_COUNT)?;
        self.write(register::RECEIVED, address + RECEIVED_NOTES as u32)?;
        self.write(register::TURNS_RESET, !0)?;
        if !self.is_small {
            self.change(register::ORDERS, 0, ORDERS_AGAIN)?;
        }
        self.change(register::HOW, 0, BEGINS_AGAIN | NUMBERS)?;
        (self.sent, self.received, self.number) = Default::default();
        self.moved = self.now();
        Ok(())
    }

    fn adjust(&mut self, model: Model, cut: u8, board: u8) -> Result<(), Gone> {
        const THIRD: u8 = 2;
        const FOURTH: u8 = 3;
        const FIRST: [(u8, u16); 1] = [(0x09, 0x6380)];
        const SECOND: [(u8, u16, u16); 10] = [
            (0x01, 0xA841, 0xA841),
            (0x02, 0x60C6, 0x60C6),
            (0x08, 0x3596, 0x3597),
            (0x09, 0x321C, 0x321C),
            (0x0A, 0x9623, 0x9623),
            (0x20, 0x94FF, 0x94FF),
            (0x21, 0xFFCF, 0xFFCF),
            (0x26, 0xC006, 0xC006),
            (0x29, 0xFF0E, 0xFF0E),
            (0x2A, 0x1840, 0x3040),
        ];
        match model {
            Model::Rtl8821c => {
                for (at, value) in FIRST {
                    self.adjust_part(false, at, value)?;
                }
            }
            Model::Rtl8822c => {
                if cut >= FOURTH {
                    self.change(0x3FC, 0, 1 << 26)?;
                }
                // It already adjusts its clock by itself, and it does not need to wait for it.
                const DELAY: u16 = 0x725;
                self.adjust_link(DELAY, 0)?;
                if board == 5 {
                    self.put(0x1010, 0b11 << 28, 1)?;
                }
            }
            Model::Rtl8822b if cut == THIRD => {
                for (at, slow, fast) in SECOND {
                    self.adjust_part(false, at, slow)?;
                    self.adjust_part(true, at, fast)?;
                }
            }
            Model::Rtl8723d => {
                self.adjust_part(false, 0x08, 0x4A22)?;
                if cut >= THIRD {
                    self.adjust_part(false, 0x09, 0x1000)?;
                }
            }
            // Nothing is said of the last one, and the older ones are only known by USB.
            Model::Rtl8822b | Model::Rtl8814a | Model::Rtl8812a | Model::Rtl8821a => {}
        }
        Ok(())
    }

    fn open(&mut self) -> Result<(), Gone> {
        Ok(())
    }

    fn send(&mut self, queue: Queue, before: &[u8; BEFORE], data: &[u8]) -> Result<(), Gone> {
        let which = ring_of(queue);
        let (place, at) = (&PLACES[which], self.sent[which]);
        let start = self.before;
        let size = start + data.len();
        let each = if which == MEMORY_RING {
            2 * EACH + BEFORE
        } else {
            EACH
        };
        // No frame is so long: it would be a mistake of whoever writes it.
        if size > each || !self.has_room(place, at)? {
            return Ok(());
        }
        let own = place.data + usize::from(at) * EACH;
        self.slot.store(own, &before[..start]);
        self.slot.store(own + start, data);
        let address = self.slot.address() + own as u32;
        const PAGE: usize = 128;
        const IS_MEMORY: u32 = 1 << 15;
        let mut pages = size.div_ceil(PAGE) as u32;
        if which == MEMORY_RING {
            pages |= IS_MEMORY;
        }
        let note = place.notes + usize::from(at) * NOTE;
        self.slot.set_word(note, pages << 16 | start as u32);
        self.slot.set_word(note + 4, address);
        self.slot.set_word(note + 8, data.len() as u32);
        self.slot.set_word(note + 12, address + start as u32);
        match place.turn_at {
            Some(turn_at) => {
                self.sent[which] = (at + 1) % place.count;
                self.write_half(turn_at, self.sent[which])
            }
            None => self.change_byte(register::MEMORY, 0, 1 << 4),
        }
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Gone> {
        const START: usize = 24;
        const NUMBERS: u16 = 8192;
        const TRIES: u64 = 10;
        let turn = self.turn(register::RECEIVED_TURN, RECEIVED_COUNT)?;
        let at = self.received;
        if turn == at {
            return Ok(None);
        }
        // The chip may have said that it is there a little before it is.
        let note = RECEIVED_NOTES + usize::from(at) * RECEIVED_NOTE;
        let mut number = 0;
        for _ in 0..TRIES {
            number = (self.slot.word(note) >> 16) as u16;
            if number == self.number {
                break;
            }
            self.rest(0);
        }
        self.number = (number + 1) % NUMBERS;

        let own = RECEIVED_DATA + usize::from(at) * RECEIVED_EACH;
        let first = self.slot.word(own);
        let about = (first >> 16 & 0xF) as usize * 8 + (first >> 24 & 0b11) as usize;
        let size = START + about + (first & 0x3FFF) as usize;
        let mut data = Vec::new();
        if size <= LONGEST {
            data.resize(size, 0);
            self.slot.load(own, &mut data);
        }
        self.offer(at);
        self.received = (at + 1) % RECEIVED_COUNT;
        self.write_half(register::RECEIVED_TURN, self.received)?;
        Ok(Some(data))
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), Gone> {
        const VERSION: u32 = 0xF0;
        const LONG: u32 = 1000;
        if microseconds >= LONG {
            self.sleep(microseconds.div_ceil(LONG).into());
            return Ok(());
        }
        // Each one goes to the card and comes back, which takes about half of one.
        for _ in 0..microseconds * 2 {
            if self.slot.read(VERSION) == NOTHING {
                return Err(Gone.into());
            }
        }
        Ok(())
    }
}

impl<S: Slot> Clock for Pci<S> {
    fn now(&self) -> u64 {
        self.slot.now()
    }

    fn rest(&mut self, waited: u64) {
        self.slot.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.slot.sleep(milliseconds);
    }
}
