//! The chips through PCI. Their registers are in the memory of the computer, and what goes and comes is
//! in memory that both share: it goes around in rings of notes, and each one says where something is
//! and how long it is.
//!
//! They never interrupt: whoever uses them looks now and then.

use crate::firmware::{self, Program};
use crate::link::{Answer, CONFIG, INSIDE, Link, Order, Way};
use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi_card::Clock;
pub use wifi_card::{Gone, Slot};

/// How much there is of registers, in its first window.
pub const REGISTERS: u64 = 0x10_0000;
/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = SENT_DATA + QUEUES * SENT_COUNT as usize * SENT_EACH;
pub const ALIGNMENT: usize = 4096;

/// Which one a card with that maker and product is.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const MEDIATEK: u16 = 0x14C3;
    match (vendor, product) {
        (MEDIATEK, 0x7662 | 0x7612 | 0x7602) => Some(Model::Mt76x2),
        (MEDIATEK, 0x7610 | 0x7630 | 0x7650) => Some(Model::Mt76x0),
        _ => None,
    }
}

/// Whether a card with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    find(vendor, product).is_some()
}

mod register {
    pub const TURNS_RESET: u32 = 0x20C;
    pub const SENT: u32 = 0x300;
    pub const RECEIVED: u32 = 0x3C0;
    pub const SIGNAL: u32 = 0x718;
    pub const WORKS: u32 = 0x730;
    /// Which part of the memory of its program is seen from here.
    pub const WINDOW: u32 = 0x74C;
}

const NOTE: usize = 16;
/// Those of the frames.
const QUEUES: usize = 4;
const SENT_COUNT: u16 = 64;
const RECEIVED_COUNT: u16 = 128;
/// The longest that is sent, with what goes before it.
const SENT_EACH: usize = 0xA00;
/// The longest that is let in, with what is said of it.
const RECEIVED_EACH: usize = 0x1000;

/// The ring where the orders go, and how many fit.
const ORDERS: u32 = 8;
const ORDER_COUNT: u16 = 32;
const ORDER_EACH: usize = 0x40;
const ANSWER_COUNT: u16 = 32;
const ANSWER_EACH: usize = 0x800;

const RECEIVED_NOTES: usize = QUEUES * SENT_COUNT as usize * NOTE;
const ORDER_NOTES: usize = RECEIVED_NOTES + RECEIVED_COUNT as usize * NOTE;
const ANSWER_NOTES: usize = ORDER_NOTES + ORDER_COUNT as usize * NOTE;
const ORDER_DATA: usize = 0x2000;
const ANSWER_DATA: usize = 0x3000;
const RECEIVED_DATA: usize = ANSWER_DATA + ANSWER_COUNT as usize * ANSWER_EACH;
const SENT_DATA: usize = RECEIVED_DATA + RECEIVED_COUNT as usize * RECEIVED_EACH;
const _: () = assert!(ANSWER_NOTES + ANSWER_COUNT as usize * NOTE <= ORDER_DATA);
const _: () = assert!(ORDER_DATA + ORDER_COUNT as usize * ORDER_EACH <= ANSWER_DATA);

/// Of the second number of a note: it has already been filled, or taken.
const IS_DONE: u32 = 1 << 31;
/// There is nothing more of it in the next one, when it has a single part.
const IS_WHOLE: u32 = 1 << 30;
/// The same, when it has two.
const IS_LAST: u32 = 1 << 14;

/// A ring through which something arrives.
#[derive(Clone, Copy)]
struct Ring {
    register: u32,
    count: u16,
    notes: usize,
    data: usize,
    each: usize,
}

const FRAMES: Ring = Ring {
    register: register::RECEIVED,
    count: RECEIVED_COUNT,
    notes: RECEIVED_NOTES,
    data: RECEIVED_DATA,
    each: RECEIVED_EACH,
};

const ANSWERS: Ring = Ring {
    register: register::RECEIVED + 0x10,
    count: ANSWER_COUNT,
    notes: ANSWER_NOTES,
    data: ANSWER_DATA,
    each: ANSWER_EACH,
};

/// Something that has arrived.
struct Arrival {
    about: u32,
    data: Vec<u8>,
    /// There is nothing more of it in the next note.
    is_whole: bool,
}

pub struct Pci<S> {
    slot: S,
    sent: [u16; QUEUES],
    ordered: u16,
    received: u16,
    answered: u16,
    /// The next thing that arrives is the rest of one that did not fit in a note.
    is_rest: bool,
    /// When there was last room to send something.
    moved: u64,
}

impl<S: Slot> Pci<S> {
    pub fn new(slot: S) -> Self {
        Self {
            slot,
            sent: [0; QUEUES],
            ordered: 0,
            received: 0,
            answered: 0,
            is_rest: false,
            moved: 0,
        }
    }

    /// At which note of a ring the chip is.
    fn turn(&mut self, register: u32, count: u16) -> Result<u16, Gone> {
        match u16::try_from(self.slot.read(register + 12)) {
            Ok(turn) if turn < count => Ok(turn),
            _ => Err(Gone.into()),
        }
    }

    /// Whether there is room, or there is soon.
    fn has_room(&mut self, register: u32, count: u16, at: u16) -> Result<bool, Gone> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        let start = self.now();
        loop {
            let now = self.now();
            if self.turn(register, count)? != (at + 1) % count {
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

    /// Leaves a place for something to arrive.
    fn offer(&mut self, ring: Ring, at: u16) {
        let note = ring.notes + usize::from(at) * NOTE;
        let data = ring.data + usize::from(at) * ring.each;
        let address = self.slot.address() + data as u32;
        self.slot.set_word(note, address);
        self.slot.set_word(note + 4, (ring.each as u32) << 16);
        self.slot.set_word(note + 12, 0);
    }

    fn set_ring(&mut self, at: u32, notes: usize, count: u16, host: u16) -> Result<(), Gone> {
        let address = self.slot.address() + notes as u32;
        self.write(at, address)?;
        self.write(at + 4, count.into())?;
        self.write(at + 8, host.into())?;
        self.write(at + 12, 0)
    }

    /// Puts in the program of those with a single antenna, when nobody else is doing it.
    fn put_alone(&mut self, program: &Program, is_shared: bool) -> Result<(), Gone> {
        const PLACE: u32 = 0x8_0000;
        const DATA_PART: u32 = 0x8_0000;
        /// Where what it does first is, in those that are shared: at the end of the code.
        const FIRST: u32 = PLACE + 0x5_4000 - firmware::FIRST as u32;
        const HAS_PROGRAM: u32 = 3;
        const STARTS: u32 = 0x70C;
        self.write(register::WINDOW, 0)?;
        if is_shared {
            let (first, code) = program
                .code
                .split_at(firmware::FIRST.min(program.code.len()));
            self.write_many(PLACE + firmware::FIRST as u32, code)?;
            self.write_many(FIRST, first)?;
        } else {
            self.write_many(PLACE, program.code)?;
        }
        self.write(register::WINDOW, DATA_PART)?;
        self.write_many(PLACE, program.data)?;
        self.write(register::WINDOW, 0)?;
        match is_shared {
            true => self.write(register::SIGNAL, HAS_PROGRAM)?,
            false => self.write(STARTS, 0x300)?,
        }
        self.until(register::WORKS, 1, 1, 1000)
    }

    fn take(&mut self, ring: Ring, at: u16) -> Result<Option<Arrival>, Gone> {
        if self.turn(ring.register, ring.count)? == at {
            return Ok(None);
        }
        let note = ring.notes + usize::from(at) * NOTE;
        let how = self.slot.word(note + 4);
        if how & IS_DONE == 0 {
            // The chip says that it is there a little before it is.
            return Ok(None);
        }
        let about = self.slot.word(note + 12);
        let size = (how >> 16 & 0x3FFF) as usize;
        let mut data = Vec::new();
        if size <= ring.each {
            data.resize(size, 0);
            let from = ring.data + usize::from(at) * ring.each;
            self.slot.load(from, &mut data);
        }
        self.offer(ring, at);
        // The last one that is free.
        self.write(ring.register + 8, at.into())?;
        Ok(Some(Arrival {
            about,
            data,
            is_whole: how & IS_WHOLE != 0,
        }))
    }
}

impl<S: Slot> Link for Pci<S> {
    type Error = Gone;
    const WAY: Way = Way::Pci;

    fn read(&mut self, register: u32) -> Result<u32, Gone> {
        Ok(self.slot.read(place(register)))
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), Gone> {
        self.slot.write(place(register), value);
        Ok(())
    }

    fn read_inside(&mut self) -> Result<[u8; INSIDE], Gone> {
        self.read_through()
    }

    /// Its memory is prepared again when it is opened. If its program was working, it stops.
    fn restart(&mut self) -> Result<(), Gone> {
        const INTERRUPTS: u32 = 0x204;
        self.write(INTERRUPTS, 0)
    }

    fn put_patch(&mut self, patch: &[u8]) -> Result<(), Gone> {
        const PART: u32 = 0x8_0000;
        const PLACE: u32 = 0x9_0000;
        const HAS_PATCH: u32 = 4;
        self.write(register::WINDOW, PART)?;
        self.write_many(PLACE, patch)?;
        self.write(register::WINDOW, 0)?;
        self.write(register::SIGNAL, HAS_PATCH)
    }

    fn put_program(&mut self, program: &Program, is_new: bool) -> Result<(), Gone> {
        const CODE_PART: u32 = 0x8_0000;
        const DATA_PART: u32 = 0x10_0000;
        const CODE: u32 = 0x8_0000;
        const DATA: u32 = 0x9_0000;
        const HAS_PROGRAM: u32 = 2;
        const OTHER_CRYSTAL: u32 = 1 << 30;
        self.write(register::WINDOW, CODE_PART)?;
        self.write_many(CODE, program.code)?;
        self.write(register::WINDOW, DATA_PART)?;
        let data = DATA + if is_new { 0x800 } else { 0 };
        self.write_many(data, program.data)?;
        self.write(register::WINDOW, 0)?;
        if program.has_other_crystal {
            self.change(register::WORKS, 0, OTHER_CRYSTAL)?;
        }
        self.write(register::SIGNAL, HAS_PROGRAM)?;
        self.until(register::WORKS, 1, 1, 200)
    }

    fn put_single(&mut self, program: &Program, is_shared: bool) -> Result<(), Gone> {
        const TURN: u32 = 0x7B0;
        const IS_FREE: u32 = 1;
        if !is_shared {
            return self.put_alone(program, false);
        }
        self.until(TURN, IS_FREE, IS_FREE, 600)?;
        let result = self.put_alone(program, true);
        self.write(TURN, IS_FREE)?;
        result
    }

    fn open(&mut self) -> Result<(), Gone> {
        const ALL_RINGS: u32 = 10;
        for at in (0..ORDER_DATA).step_by(4) {
            self.slot.set_word(at, 0);
        }
        for notes in [0..RECEIVED_NOTES, ORDER_NOTES..ANSWER_NOTES] {
            for note in notes.step_by(NOTE) {
                self.slot.set_word(note + 4, IS_DONE);
            }
        }
        self.write(register::TURNS_RESET, !0)?;
        for ring in 0..ALL_RINGS {
            let at = register::SENT + 0x10 * ring;
            match ring as usize {
                ring @ 0..QUEUES => {
                    let notes = ring * usize::from(SENT_COUNT) * NOTE;
                    self.set_ring(at, notes, SENT_COUNT, 0)?;
                }
                _ if ring == ORDERS => self.set_ring(at, ORDER_NOTES, ORDER_COUNT, 0)?,
                _ => {}
            }
        }
        for ring in [FRAMES, ANSWERS] {
            for at in 0..ring.count {
                self.offer(ring, at);
            }
            self.set_ring(ring.register, ring.notes, ring.count, ring.count - 1)?;
        }
        self.sent = [0; QUEUES];
        (self.ordered, self.received, self.answered) = (0, 0, 0);
        self.is_rest = false;
        self.moved = self.now();
        Ok(())
    }

    fn order(&mut self, order: &Order) -> Result<(), Gone> {
        const RING: u32 = register::SENT + 0x10 * ORDERS;
        let at = self.ordered;
        let size = order.data.len().next_multiple_of(4);
        if size > ORDER_EACH {
            return Err(Failure::Nonsense);
        }
        if !self.has_room(RING, ORDER_COUNT, at)? {
            return Err(Failure::Silent);
        }
        let note = ORDER_NOTES + usize::from(at) * NOTE;
        let data = ORDER_DATA + usize::from(at) * ORDER_EACH;
        let mut whole = [0; ORDER_EACH];
        whole[..order.data.len()].copy_from_slice(order.data);
        self.slot.store(data, &whole[..size]);
        let address = self.slot.address() + data as u32;
        self.slot.set_word(note, address);
        self.slot.set_word(note + 8, 0);
        self.slot.set_word(note + 12, order.about());
        self.slot.set_word(note + 4, (size as u32) << 16 | IS_WHOLE);
        self.ordered = (at + 1) % ORDER_COUNT;
        self.write(RING + 8, self.ordered.into())
    }

    fn answer(&mut self) -> Result<Option<Answer>, Gone> {
        let Some(arrival) = self.take(ANSWERS, self.answered)? else {
            return Ok(None);
        };
        self.answered = (self.answered + 1) % ANSWERS.count;
        let Arrival { about, data, .. } = arrival;
        Ok(Some(Answer { about, data }))
    }

    fn send(&mut self, queue: u8, before: &[u8], frame: &[u8]) -> Result<(), Gone> {
        const IS_FRAME: u32 = 1 << 19;
        /// It brings its own number of encryption, if it is encrypted.
        const HAS_NUMBER: u32 = 1 << 24;
        const USUAL: u32 = 2 << 25;
        let which = usize::from(queue & 0b11);
        let ring = register::SENT + 0x10 * which as u32;
        let at = self.sent[which];
        // No frame is so long: it would be a mistake of whoever writes it.
        if before.len() + frame.len() > SENT_EACH || !self.has_room(ring, SENT_COUNT, at)? {
            return Ok(());
        }
        let place = which * usize::from(SENT_COUNT) + usize::from(at);
        let (note, data) = (place * NOTE, SENT_DATA + place * SENT_EACH);
        self.slot.store(data, before);
        self.slot.store(data + before.len(), frame);
        let address = self.slot.address() + data as u32;
        let sizes = (before.len() as u32) << 16 | frame.len() as u32;
        self.slot.set_word(note, address);
        self.slot.set_word(note + 8, address + before.len() as u32);
        self.slot.set_word(note + 12, IS_FRAME | HAS_NUMBER | USUAL);
        self.slot.set_word(note + 4, sizes | IS_LAST);
        self.sent[which] = (at + 1) % SENT_COUNT;
        self.write(ring + 8, self.sent[which].into())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Gone> {
        let Some(mut arrival) = self.take(FRAMES, self.received)? else {
            return Ok(None);
        };
        self.received = (self.received + 1) % FRAMES.count;
        // Nothing so long is asked for.
        if self.is_rest || !arrival.is_whole {
            arrival.data.clear();
        }
        self.is_rest = !arrival.is_whole;
        Ok(Some(arrival.data))
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), Gone> {
        const LONG: u32 = 1000;
        if microseconds >= LONG {
            self.sleep(microseconds.div_ceil(LONG).into());
            return Ok(());
        }
        // Each one goes to the card and comes back, which takes about half of one.
        for _ in 0..microseconds * 2 {
            self.slot.read(0);
        }
        Ok(())
    }
}

/// Where a register is in the window.
fn place(register: u32) -> u32 {
    const CONFIG_PLACE: u32 = 0x1_0000;
    match register & CONFIG {
        0 => register,
        _ => (register & !CONFIG) + CONFIG_PLACE,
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
