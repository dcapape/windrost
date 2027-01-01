//! The engines that copy what goes and comes between the memory that is shared and that of the chip. Each
//! one goes around a ring of notes, and each note says where something is and how long it is.

use crate::wake::Places;
use crate::{Failure, Gone, Result};
use alloc::vec::Vec;
use wifi_card::Slot;

/// Where everything is in the shared memory. What is not here is of the rings of this file.
pub mod place {
    /// The ring of what comes from the air, and up to where it has been filled.
    pub const AIR: usize = 0x1000;
    pub const FILLED: usize = 0xA80;
    /// Orders for the part of the program that takes care of the frames.
    pub const ORDERS: usize = 0x3000;
    /// What comes from the air.
    pub const HEARD: usize = 0x6_4000;
    /// The frames that go out.
    pub const SAID: usize = 0xE_4000;
    /// What the program of the chip keeps here because it has no room for it.
    pub const LENT: usize = 0x12_4000;
    pub const LENT_SIZE: usize = 0x8_0000;
}

/// How much memory is shared, in a row.
pub const MEMORY: usize = place::LENT + place::LENT_SIZE;

/// The engines, by what they are used for.
pub mod engine {
    /// What is said before there is a program, and to come to an agreement with it.
    pub const START_OUT: usize = 0;
    pub const START_IN: usize = 1;
    pub const ORDERS_IN: usize = 2;
    pub const ORDERS_OUT: usize = 3;
    pub const FRAMES_OUT: usize = 4;
    /// Only in the first chips: the others use that of the start.
    pub const FRAMES_IN: usize = 5;
    /// It reaches the whole memory of the chip.
    pub const WINDOW: usize = 7;
}

/// A ring: which engine goes around it, and where its notes and what they speak of are.
struct Ring {
    engine: usize,
    notes: usize,
    count: u32,
    data: usize,
    /// How much fits in each one.
    each: usize,
}

const NOTE: usize = 8;
const WINDOW: usize = 0x3800;
const WINDOW_SIZE: usize = 2048;

const OUTPUTS: [Ring; 4] = [
    Ring {
        engine: engine::START_OUT,
        notes: 0,
        count: 16,
        data: 0x2000,
        each: 256,
    },
    Ring {
        engine: engine::ORDERS_OUT,
        notes: 0x100,
        count: 32,
        data: 0x1_4000,
        each: 2048,
    },
    // Here each note says of something that is already in its place.
    Ring {
        engine: engine::FRAMES_OUT,
        notes: 0x1800,
        count: 256,
        data: 0,
        each: 256,
    },
    Ring {
        engine: engine::WINDOW,
        notes: 0xA00,
        count: 2,
        data: WINDOW,
        each: WINDOW_SIZE,
    },
];

const INPUTS: [Ring; 4] = [
    Ring {
        engine: engine::START_IN,
        notes: 0x200,
        count: 64,
        data: 0x2_4000,
        each: 2048,
    },
    Ring {
        engine: engine::ORDERS_IN,
        notes: 0x400,
        count: 64,
        data: 0x4_4000,
        each: 2048,
    },
    Ring {
        engine: engine::FRAMES_IN,
        notes: 0x600,
        count: 128,
        data: 0x4000,
        each: 512,
    },
    Ring {
        engine: engine::WINDOW,
        notes: 0xA40,
        count: 2,
        data: WINDOW,
        each: WINDOW_SIZE,
    },
];

/// The registers of an engine.
mod register {
    pub const OUT_START: u32 = 0x00;
    pub const OUT_COUNT: u32 = 0x04;
    pub const IN_START: u32 = 0x08;
    pub const IN_COUNT: u32 = 0x0C;
    pub const HOW: u32 = 0x10;
    pub const CALLS: u32 = 0x2C;
    pub const COMPLAINTS: u32 = 0x34;
    /// Which is the first note that it may not touch.
    pub const OUT_LIMIT: u32 = 0x3C;
    pub const IN_LIMIT: u32 = 0x40;
    /// Which note it is at.
    pub const OUT_TURN: u32 = 0x44;
    pub const IN_TURN: u32 = 0x48;
    pub const OUT_MARKS: u32 = 0x4C;
    pub const IN_MARKS: u32 = 0x50;
}

/// How long it is waited for a ring to have room.
const SOON: u64 = 3000;

fn output(engine: usize) -> &'static Ring {
    let found = OUTPUTS.iter().find(|one| one.engine == engine);
    found.expect("it sends")
}

fn input(engine: usize) -> &'static Ring {
    let found = INPUTS.iter().find(|one| one.engine == engine);
    found.expect("it receives")
}

pub struct Engines<S> {
    pub slot: S,
    pub places: &'static Places,
    /// The next note of each engine, of those that go out and of those that come in.
    sent: [u32; 8],
    received: [u32; 8],
    offered: [u32; 8],
}

impl<S: Slot> Engines<S> {
    pub fn new(slot: S, places: &'static Places) -> Self {
        Self {
            slot,
            places,
            sent: [0; 8],
            received: [0; 8],
            offered: [0; 8],
        }
    }

    /// Changes some bits of a register.
    pub fn change(&mut self, register: u32, clear: u32, set: u32) {
        let value = self.slot.read(register);
        self.slot.write(register, value & !clear | set);
    }

    /// Asks until it is so, and says whether it has been.
    pub fn until(&mut self, patience: u64, mut is_so: impl FnMut(&mut Self) -> bool) -> bool {
        let start = self.slot.now();
        loop {
            if is_so(self) {
                return true;
            }
            let waited = self.slot.now().saturating_sub(start);
            if waited >= patience {
                return false;
            }
            self.slot.rest(waited);
        }
    }

    fn at(&self, engine: usize, register: u32) -> u32 {
        self.places.engines + engine as u32 * 0x400 + register
    }

    /// Which note an engine is at.
    fn turn(&mut self, engine: usize, register: u32, count: u32) -> Result<u32> {
        let place = self.at(engine, register);
        match self.slot.read(place) {
            u32::MAX => Err(Gone.into()),
            turn => Ok(turn & (count - 1)),
        }
    }

    /// Tells every engine where its ring is, with nothing in it.
    pub fn open(&mut self) -> Result<()> {
        const LONGEST: u32 = 0xFFFF;
        /// It turns the bytes around, for computers that count them the other way.
        const TURNS_AROUND: u32 = 0b11 << 16;
        const ANY_CALL: u32 = 0x1F;
        const ANY_COMPLAINT: u32 = 0x7E0;
        let (address, places) = (self.slot.address(), self.places);
        for ring in &OUTPUTS {
            let engine = ring.engine;
            (0..ring.count as usize * 2).for_each(|at| self.slot.set_word(ring.notes + at * 4, 0));
            self.sent[engine] = self.turn(engine, register::OUT_TURN, ring.count)?;
            let registers = [
                (register::OUT_LIMIT, self.sent[engine]),
                (register::OUT_START, address + ring.notes as u32),
                (register::OUT_COUNT, ring.count),
                (register::OUT_MARKS, ring.count),
            ];
            for (register, value) in registers {
                self.slot.write(self.at(engine, register), value);
            }
            let how = self.at(engine, register::HOW);
            self.change(how, LONGEST | TURNS_AROUND, ring.each as u32);
        }
        for ring in &INPUTS {
            let engine = ring.engine;
            if engine == engine::FRAMES_IN && !places.has_frames_in {
                continue;
            }
            (0..ring.count as usize * 2).for_each(|at| self.slot.set_word(ring.notes + at * 4, 0));
            let turn = self.turn(engine, register::IN_TURN, ring.count)?;
            (self.received[engine], self.offered[engine]) = (turn, turn);
            let registers = [
                (register::IN_LIMIT, turn),
                (register::IN_START, address + ring.notes as u32),
                (register::IN_COUNT, ring.count),
                (register::IN_MARKS, ring.count),
            ];
            for (register, value) in registers {
                self.slot.write(self.at(engine, register), value);
            }
            let how = self.at(engine, register::HOW);
            self.change(how, LONGEST | TURNS_AROUND, ring.each as u32);
        }
        for engine in 0..8 {
            let [calls, complaints] =
                [register::CALLS, register::COMPLAINTS].map(|one| self.at(engine, one));
            self.change(calls, ANY_CALL, 0);
            self.change(complaints, ANY_COMPLAINT, 0);
        }
        Ok(())
    }

    /// Leaves places for things to arrive: all of them but one, because if not a full ring would be like
    /// an empty one.
    pub fn listen(&mut self, engine: usize) {
        let ring = input(engine);
        for _ in 1..ring.count {
            self.offer(ring);
        }
        self.show_offered(ring);
    }

    fn offer(&mut self, ring: &Ring) {
        let at = self.offered[ring.engine];
        let data = ring.data + at as usize * ring.each;
        self.give(ring, self.slot.address() + data as u32);
    }

    fn give(&mut self, ring: &Ring, address: u32) {
        let at = self.offered[ring.engine];
        let note = ring.notes + at as usize * NOTE;
        self.slot.set_word(note + 4, 0);
        self.slot.set_word(note, address);
        self.offered[ring.engine] = (at + 1) % ring.count;
    }

    fn show_offered(&mut self, ring: &Ring) {
        let limit = self.at(ring.engine, register::IN_LIMIT);
        self.slot.write(limit, self.offered[ring.engine]);
    }

    /// The next thing that an engine has brought.
    pub fn collect(&mut self, engine: usize) -> Option<Vec<u8>> {
        let ring = input(engine);
        loop {
            let at = self.received[engine];
            let note = ring.notes + at as usize * NOTE;
            let size = (self.slot.word(note + 4) & 0xFFFF) as usize;
            if size == 0 {
                return None;
            }
            let data = (size <= ring.each).then(|| {
                let mut data = alloc::vec![0; size];
                let own = ring.data + at as usize * ring.each;
                self.slot.load(own, &mut data);
                data
            });
            self.slot.set_word(note + 4, 0);
            self.received[engine] = (at + 1) % ring.count;
            self.offer(ring);
            self.show_offered(ring);
            if data.is_some() {
                return data;
            }
        }
    }

    /// Waits until there is room in a ring for so many notes.
    fn make_room(&mut self, ring: &Ring, wanted: u32) -> Result<()> {
        let start = self.slot.now();
        loop {
            let turn = self.turn(ring.engine, register::OUT_TURN, ring.count)?;
            let busy = (ring.count + self.sent[ring.engine] - turn) % ring.count;
            if busy + wanted < ring.count {
                return Ok(());
            }
            let waited = self.slot.now().saturating_sub(start);
            if waited >= SOON {
                return Err(Failure::Silent);
            }
            self.slot.rest(waited);
        }
    }

    /// Sends together several things that are already in the memory.
    pub fn hand_over(&mut self, engine: usize, pieces: &[(usize, usize)]) -> Result<()> {
        self.hand_over_as(engine, pieces, 0)
    }

    fn hand_over_as(&mut self, engine: usize, pieces: &[(usize, usize)], of: u32) -> Result<()> {
        let address = self.slot.address();
        let ring = output(engine);
        self.make_room(ring, pieces.len() as u32)?;
        for (at, &(place, size)) in pieces.iter().enumerate() {
            let has_more = at + 1 < pieces.len();
            self.note(ring, address + place as u32, size, has_more, of);
        }
        let limit = self.at(engine, register::OUT_LIMIT);
        self.slot.write(limit, self.sent[engine]);
        Ok(())
    }

    fn note(&mut self, ring: &Ring, address: u32, size: usize, has_more: bool, of: u32) {
        const HAS_MORE: u32 = 1 << 16;
        let at = self.sent[ring.engine];
        let note = ring.notes + at as usize * NOTE;
        let more = if has_more { HAS_MORE } else { 0 };
        self.slot.set_word(note, address);
        self.slot.set_word(note + 4, size as u32 | more | of << 18);
        self.sent[ring.engine] = (at + 1) % ring.count;
    }

    /// Sends something of which a copy is made. It says of what conversation it is.
    pub fn put(&mut self, engine: usize, data: &[u8], of: u8) -> Result<()> {
        let ring = output(engine);
        if data.len() > ring.each {
            return Err(Failure::Nonsense);
        }
        self.make_room(ring, 1)?;
        let own = ring.data + self.sent[engine] as usize * ring.each;
        self.slot.store(own, data);
        self.hand_over_as(engine, &[(own, data.len())], of.into())
    }

    /// Where an engine sees an address of the chip.
    fn seen(&mut self, address: u32) -> u32 {
        const HAS_MEMORY: u32 = 0x10_0000;
        let part = self.slot.read(self.places.core) & 0x7FF;
        let bit = self.places.is_always_far || address >= HAS_MEMORY;
        part << 21 | if bit { HAS_MEMORY } else { 0 } | address & 0xF_FFFF
    }

    /// Copies between two places, of the chip or of here, as the engines see them.
    fn copy(&mut self, from: u32, to: u32, size: usize) -> Result<()> {
        const PATIENCE: u64 = 50;
        let (output, input) = (output(engine::WINDOW), input(engine::WINDOW));
        self.make_room(output, 1)?;
        let note = input.notes + self.offered[engine::WINDOW] as usize * NOTE;
        self.give(input, to);
        self.show_offered(input);
        self.note(output, from, size, false, 0);
        let limit = self.at(engine::WINDOW, register::OUT_LIMIT);
        self.slot.write(limit, self.sent[engine::WINDOW]);
        let is_there = self.until(PATIENCE, |own| own.slot.word(note + 4) & 0xFFFF != 0);
        if !is_there {
            // It says whether there is anybody.
            self.turn(engine::WINDOW, register::OUT_TURN, output.count)?;
            return Err(Failure::Silent);
        }
        let copied = self.slot.word(note + 4) & 0xFFFF;
        self.slot.set_word(note + 4, 0);
        self.received[engine::WINDOW] = self.offered[engine::WINDOW];
        match copied as usize == size {
            true => Ok(()),
            false => Err(Failure::Nonsense),
        }
    }

    /// A number of the memory of the chip.
    pub fn peek(&mut self, address: u32) -> Result<u32> {
        let (from, to) = (self.seen(address), self.slot.address() + WINDOW as u32);
        self.copy(from, to, 4)?;
        Ok(self.slot.word(WINDOW))
    }

    pub fn poke(&mut self, address: u32, value: u32) -> Result<()> {
        self.poke_all(address, &[value])
    }

    pub fn poke_all(&mut self, address: u32, values: &[u32]) -> Result<()> {
        for (at, some) in values.chunks(WINDOW_SIZE / 4).enumerate() {
            for (at, &value) in some.iter().enumerate() {
                self.slot.set_word(WINDOW + at * 4, value);
            }
            let to = self.seen(address.wrapping_add((at * WINDOW_SIZE) as u32));
            let from = self.slot.address() + WINDOW as u32;
            self.copy(from, to, some.len() * 4)?;
        }
        Ok(())
    }
}
