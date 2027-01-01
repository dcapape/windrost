//! The chips through PCI. Their registers are in the memory of the computer, and what goes and comes is
//! in memory that both share: it goes around in rings of notes, and each one says where something is
//! and how long it is.
//!
//! They never interrupt: whoever uses them looks now and then.

use crate::link::{Became, INSIDE, Link, Way};
use crate::model::{Kind, Model};
use crate::rings::{self, Rings};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Clock;
pub use wifi_card::{Gone, Slot};

/// How much there is of registers, in its only window.
pub const REGISTERS: u64 = 0x1_0000;
/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = SENT_DATA + QUEUES * SENT_COUNT as usize * SENT_EACH;
pub const ALIGNMENT: usize = 4096;

/// How much there is of registers in each one.
pub fn registers(model: Model) -> u64 {
    match model {
        _ if model.is_61() => 0x8000,
        Model::Rt2560 => 0x2000,
        Model::Rt2460 => 0x1000,
        _ => REGISTERS,
    }
}

/// How much memory each one shares. `MEMORY` is enough for all of them.
pub fn memory(model: Model) -> usize {
    match Rings::new(model) {
        Some(_) => rings::MEMORY,
        None => MEMORY,
    }
}

const _: () = assert!(rings::MEMORY <= MEMORY);

/// Which one a card with that maker and product is.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const RALINK: u16 = 0x1814;
    const EDIMAX: u16 = 0x1432;
    match (vendor, product) {
        (RALINK, 0x0101) => Some(Model::Rt2460),
        (RALINK, 0x0201) => Some(Model::Rt2560),
        (RALINK, 0x0301) => Some(Model::Rt2561s),
        (RALINK, 0x0302) => Some(Model::Rt2561),
        (RALINK, 0x0401) => Some(Model::Rt2661),
        (RALINK, 0x3290) => Some(Model::Rt3290),
        (RALINK, 0x0601 | 0x0681 | 0x0701 | 0x0781)
        | (RALINK, 0x3060 | 0x3062 | 0x3090..=0x3092 | 0x3390 | 0x3562 | 0x3592)
        | (RALINK, 0x5360 | 0x5362 | 0x5390 | 0x5392 | 0x539A | 0x539B | 0x539F)
        | (EDIMAX, 0x7708 | 0x7711 | 0x7722 | 0x7727 | 0x7728 | 0x7738)
        | (EDIMAX, 0x7748 | 0x7758 | 0x7768)
        | (0x1462, 0x891A)
        | (0x1A3B, 0x1059) => Some(Model::Rt2860),
        _ => None,
    }
}

/// Whether a card with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    find(vendor, product).is_some()
}

mod register {
    pub const INSIDE: u16 = 0x04;
    /// Of the RT3290: the voltages and the clocks, and the part that is for wifi.
    pub const CLOCKS: u16 = 0x20;
    pub const PLL: u16 = 0x58;
    pub const FUNCTION: u16 = 0x80;
    pub const EXPRESS: u16 = 0x10C;
    pub const EVENTS: u16 = 0x200;
    pub const INTERRUPTS: u16 = 0x204;
    pub const TURNS_RESET: u16 = 0x20C;
    pub const DELAYS: u16 = 0x210;
    /// Of each ring: where it starts, how many there are, where the computer is and where the chip is.
    pub const SENT: u16 = 0x230;
    pub const RECEIVED: u16 = 0x290;
    pub const MEMORY: u16 = 0x400;
    pub const WHO: u16 = 0x1000;
    pub const WORKS: u16 = 0x1004;
    pub const POWER: u16 = 0x1204;
}

const NOTE: usize = 16;
const QUEUES: usize = 4;
const SENT_COUNT: u16 = 64;
const RECEIVED_COUNT: u16 = 128;
/// The longest that is sent, with what goes before it.
const SENT_EACH: usize = 0xA00;
/// The longest that the chip lets in, with what it says of it.
const RECEIVED_EACH: usize = 0x1000;
const RECEIVED_NOTES: usize = QUEUES * SENT_COUNT as usize * NOTE;
const RECEIVED_DATA: usize = 0x2000;
const SENT_DATA: usize = RECEIVED_DATA + RECEIVED_COUNT as usize * RECEIVED_EACH;

/// Of the second number of a note: it has already been filled, or taken.
const IS_DONE: u32 = 1 << 31;

/// How the memory with what is written inside is reached, when it is outside the chip.
struct Serial {
    register: u16,
    clock: u32,
    is_chosen: u32,
    takes: u32,
    gives: u32,
}

impl Serial {
    const NEW: Self = Self {
        register: register::INSIDE,
        clock: 1 << 0,
        is_chosen: 1 << 1,
        takes: 1 << 2,
        gives: 1 << 3,
    };
    /// That of all those from before 802.11n, except the register.
    const OLD: Self = Self {
        register: 0x3470,
        clock: 1 << 1,
        is_chosen: 1 << 2,
        takes: 1 << 3,
        gives: 1 << 4,
    };
}

pub struct Pci<S> {
    pub(crate) slot: S,
    /// Those of the ones from before 802.11n.
    rings: Option<Rings>,
    /// A register that can be read at any time.
    who: u16,
    is_express: bool,
    sent: [u16; QUEUES],
    received: u16,
    /// When there was last room to send something.
    moved: u64,
}

impl<S: Slot> Pci<S> {
    /// `is_express` is whether the card has the capability of PCI Express: the first ones are of plain
    /// PCI, with the same numbers in part.
    pub fn new(slot: S, is_express: bool) -> Self {
        Self {
            slot,
            rings: None,
            who: register::WHO,
            is_express,
            sent: [0; QUEUES],
            received: 0,
            moved: 0,
        }
    }

    /// `None` if it is not one of those that have them.
    fn with_rings<T>(&mut self, does: impl FnOnce(&mut Self, &mut Rings) -> T) -> Option<T> {
        let mut rings = self.rings.take()?;
        let result = does(self, &mut rings);
        self.rings = Some(rings);
        Some(result)
    }

    /// At which note of a ring the chip is.
    fn turn(&mut self, register: u16, count: u16) -> Result<u16, Gone> {
        match u16::try_from(self.slot.read(register.into())) {
            Ok(turn) if turn < count => Ok(turn),
            _ => Err(Gone.into()),
        }
    }

    /// Whether there is room, or there is soon.
    fn has_room(&mut self, turn_at: u16, at: u16) -> Result<bool, Gone> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        let start = self.now();
        loop {
            let now = self.now();
            if self.turn(turn_at, SENT_COUNT)? != (at + 1) % SENT_COUNT {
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
    fn offer(&mut self, at: u16) {
        let note = RECEIVED_NOTES + usize::from(at) * NOTE;
        let data = RECEIVED_DATA + usize::from(at) * RECEIVED_EACH;
        let address = self.slot.address() + data as u32;
        self.slot.set_word(note, address);
        self.slot.set_word(note + 4, 0);
    }

    fn set_ring(&mut self, at: u16, notes: usize, count: u16, host: u16) -> Result<(), Gone> {
        let address = self.slot.address() + notes as u32;
        self.write(at, address)?;
        self.write(at + 4, count.into())?;
        self.write(at + 8, host.into())?;
        self.write(at + 12, 0)
    }

    /// The registers with what is written inside the chip, eight words each time. `None` if it does not
    /// have it there.
    fn read_fuses(&mut self, kind: Option<Kind>) -> Result<Option<[u8; INSIDE]>, Gone> {
        const EACH: usize = 16;
        const IS_THERE: u32 = 1 << 31;
        const ASKS: u32 = 1 << 30;
        const HOW: u32 = 0b11 << 6;
        const WHERE: u32 = 0x3FF << 17;
        const PATIENCE: u64 = 20;
        // What comes first is in the last one.
        let (control, data) = match kind {
            Some(Kind::Rt3290) => (0x24, [0x28, 0x2C, 0x30, 0x34]),
            _ => (0x580, [0x59C, 0x598, 0x594, 0x590]),
        };
        if self.read(control)? & IS_THERE == 0 {
            return Ok(None);
        }
        let mut all = [0; INSIDE];
        for (which, part) in all.as_chunks_mut::<EACH>().0.iter_mut().enumerate() {
            let place = (which * EACH / 2) as u32;
            self.change(control, HOW | WHERE, ASKS | place << 17)?;
            self.until(control, ASKS, 0, PATIENCE)?;
            for (four, at) in part.as_chunks_mut().0.iter_mut().zip(data) {
                *four = self.read(at)?.to_le_bytes();
            }
        }
        Ok(Some(all))
    }

    /// Moves the clock of the memory that is outside the chip, which gives one bit each time.
    fn tick(&mut self, serial: &Serial, value: u32) -> Result<bool, Gone> {
        self.write(serial.register, value | serial.clock)?;
        self.pause(1)?;
        let is_one = self.read(serial.register)? & serial.gives != 0;
        self.write(serial.register, value)?;
        self.pause(1)?;
        Ok(is_one)
    }

    /// The memory is a 93C46 or one of the larger ones: it is chosen, it is told in series what is
    /// wanted, and it answers in the same way.
    fn read_memory(
        &mut self,
        serial: &Serial,
        is_small: bool,
        words: u32,
    ) -> Result<[u8; INSIDE], Gone> {
        /// A one to begin with, and the order.
        const READS: u32 = 0b110;
        let (at, is_chosen) = (serial.register, serial.is_chosen);
        let width = if is_small { 6 } else { 8 };
        let count = words.min(1 << width);
        // What does not fit is as if nobody had written it.
        let mut all = [0xFF; INSIDE];
        for (place, two) in (0..count).zip(all.as_chunks_mut::<2>().0) {
            self.write(at, is_chosen)?;
            self.tick(serial, is_chosen)?;
            let order = READS << width | place;
            for bit in (0..width + 3).rev() {
                let takes = if order & 1 << bit != 0 {
                    serial.takes
                } else {
                    0
                };
                self.write(at, is_chosen | takes)?;
                self.tick(serial, is_chosen | takes)?;
            }
            let mut word = 0;
            for _ in 0..16 {
                word = word << 1 | u16::from(self.tick(serial, is_chosen)?);
            }
            *two = word.to_le_bytes();
            self.write(at, 0)?;
            self.tick(serial, 0)?;
        }
        Ok(all)
    }

    fn read_old_memory(&mut self) -> Result<[u8; INSIDE], Gone> {
        const IS_SMALL: u32 = 1 << 5;
        const OF_THE_FIRST: u16 = 0x54;
        let model = self.rings.as_ref().map(Rings::model);
        let (register, words) = match model {
            Some(Model::Rt2560) => (OF_THE_FIRST, 256),
            Some(Model::Rt2460) => (OF_THE_FIRST, 128),
            _ => (Serial::OLD.register, 128),
        };
        let serial = Serial {
            register,
            ..Serial::OLD
        };
        let is_small = self.read(serial.register)? & IS_SMALL != 0;
        self.read_memory(&serial, is_small, words)
    }

    /// Gives its program an order. If it is still busy with another one, it is not told.
    fn tell(&mut self, order: u32, value: u16) -> Result<(), Gone> {
        const MAIL: u16 = 0x2100;
        const ORDERS: u16 = 0x0008;
        const IS_FOR_IT: u32 = 1 << 24;
        const WITHOUT_NUMBER: u32 = 0xFF << 16;
        const INTERRUPTS: u32 = 1 << 7;
        match self.until(MAIL, 0xFF << 24, 0, 10) {
            Err(Failure::Silent) => return Ok(()),
            result => result?,
        };
        self.write(MAIL, IS_FOR_IT | WITHOUT_NUMBER | u32::from(value))?;
        self.change(ORDERS, 0x7F, INTERRUPTS | order)
    }

    fn load_61(&mut self, code: &[u8]) -> Result<(), Gone> {
        const PROGRAM: u16 = 0x000C;
        const FOR_COMPUTER: u32 = 1 << 0;
        const IS_STOPPED: u32 = 1 << 1;
        const IS_READY: u32 = 1 << 2;
        const PLACE: u16 = 0x4000;
        const PATIENCE: u64 = 100;
        self.write(PROGRAM, IS_STOPPED)?;
        // The answers to the orders, the mail and the orders.
        self.write(0x2104, !0)?;
        self.write(0x2100, 0)?;
        self.write(0x0008, 0)?;
        self.write(PROGRAM, IS_STOPPED | FOR_COMPUTER)?;
        self.write_many(PLACE, code)?;
        self.write(PROGRAM, IS_STOPPED)?;
        self.write(PROGRAM, 0)?;
        self.until(PROGRAM, IS_READY, IS_READY, PATIENCE)?;
        self.sleep(1);
        Ok(())
    }

    /// Its clock has to be awake while it is spoken to.
    fn keep_awake(&mut self) -> Result<(), Gone> {
        self.change(register::EXPRESS, 0, 1 << 10 | 1 << 1)
    }
}

impl<S: Slot> Link for Pci<S> {
    type Error = Gone;
    const WAY: Way = Way::Pci;

    fn know(&mut self, model: Model) {
        self.rings = Rings::new(model);
        self.who = self.rings.as_ref().map_or(register::WHO, Rings::who);
    }

    fn is_express(&self) -> bool {
        self.is_express
    }

    fn read(&mut self, register: u16) -> Result<u32, Gone> {
        Ok(self.slot.read(register.into()))
    }

    fn write(&mut self, register: u16, value: u32) -> Result<(), Gone> {
        self.slot.write(register.into(), value);
        Ok(())
    }

    fn read_inside(&mut self, kind: Option<Kind>) -> Result<[u8; INSIDE], Gone> {
        const KIND: u32 = 0b11 << 4;
        if kind.is_none() {
            return self.read_old_memory();
        }
        if let Some(all) = self.read_fuses(kind)? {
            return Ok(all);
        }
        let is_small = self.read(register::INSIDE)? & KIND == 0;
        self.read_memory(&Serial::NEW, is_small, INSIDE as u32 / 2)
    }

    /// Its memory is prepared again when it is opened.
    fn restart(&mut self) -> Result<(), Gone> {
        self.with_rings(Self::stop_rings).unwrap_or(Ok(()))
    }

    /// The RT3290 shares everything with Bluetooth, and the part of wifi may be off.
    fn wake(&mut self, kind: Kind) -> Result<(), Gone> {
        const HAS_CLOCK: u32 = 1 << 23 | 1 << 22;
        const OUTPUTS: u32 = 0xFF << 24;
        const CHOOSES_ANTENNA: u32 = 1 << 5;
        const ASKS_CLOCK: u32 = 1 << 4;
        const RESETS: u32 = 1 << 3;
        const TICKS: u32 = 1 << 1;
        const IS_ON: u32 = 1 << 0;
        const TRIES: u32 = 10;
        const PATIENCE: u64 = 10;
        if kind != Kind::Rt3290 {
            return Ok(());
        }
        self.change(register::FUNCTION, TICKS, OUTPUTS | CHOOSES_ANTENNA | IS_ON)?;
        self.pause(100)?;
        let mut tries = 0;
        loop {
            let has_clock = match self.until(register::CLOCKS, HAS_CLOCK, HAS_CLOCK, PATIENCE) {
                Ok(_) => true,
                Err(Failure::Silent) if tries < TRIES => false,
                Err(failure) => return Err(failure),
            };
            if !has_clock {
                for value in [0x018, 0x418, 0x618] {
                    self.write(register::PLL, value)?;
                    self.pause(100)?;
                }
                tries += 1;
            }
            self.change(register::FUNCTION, ASKS_CLOCK, TICKS | RESETS)?;
            self.pause(10)?;
            self.change(register::FUNCTION, RESETS, 0)?;
            self.pause(10)?;
            self.write(register::EVENTS, 0x7FFF_FFFF)?;
            if has_clock {
                return Ok(());
            }
        }
    }

    fn prepare(&mut self, kind: Kind) -> Result<(), Gone> {
        self.write(register::INTERRUPTS, 0)?;
        if matches!(
            kind,
            Kind::Rt3290 | Kind::Rt3572 | Kind::Rt5390 | Kind::Rt5392
        ) {
            self.keep_awake()?;
        }
        self.write(register::POWER, 0b10)
    }

    fn load(&mut self, code: &[u8], _: bool) -> Result<(), Gone> {
        const PLACE: u16 = 0x2000;
        const FOR_COMPUTER: u32 = 1 << 16;
        const STARTS: u32 = 1 << 0;
        if self.rings.is_some() {
            return self.load_61(code);
        }
        self.write(register::MEMORY, FOR_COMPUTER)?;
        self.write_many(PLACE, code)?;
        self.write(register::MEMORY, 0)?;
        self.write(register::MEMORY, STARTS)
    }

    fn open(&mut self) -> Result<(), Gone> {
        const ALL_RINGS: u16 = 6;
        if let Some(result) = self.with_rings(Self::open_rings) {
            return result;
        }
        for at in (0..RECEIVED_DATA).step_by(4) {
            self.slot.set_word(at, 0);
        }
        for ring in 0..ALL_RINGS {
            let at = register::SENT + 0x10 * ring;
            if usize::from(ring) < QUEUES {
                let notes = usize::from(ring) * usize::from(SENT_COUNT) * NOTE;
                self.set_ring(at, notes, SENT_COUNT, 0)?;
            } else {
                for at in (at..at + 0x10).step_by(4) {
                    self.write(at, 0)?;
                }
            }
        }
        for at in 0..RECEIVED_COUNT {
            self.offer(at);
        }
        self.set_ring(
            register::RECEIVED,
            RECEIVED_NOTES,
            RECEIVED_COUNT,
            RECEIVED_COUNT - 1,
        )?;
        (self.sent, self.received) = Default::default();
        self.moved = self.now();
        self.write(register::DELAYS, 0)
    }

    fn reset(&mut self, kind: Kind) -> Result<(), Gone> {
        const TURNS: u32 = 1 << 16 | 0x3F;
        const RESETS: u32 = 0b11;
        self.change(register::TURNS_RESET, 0, TURNS)?;
        self.write(register::MEMORY, 0xE1F)?;
        self.write(register::MEMORY, 0xE00)?;
        if self.is_express
            && matches!(
                kind,
                Kind::Rt3090
                    | Kind::Rt3390
                    | Kind::Rt3572
                    | Kind::Rt5390
                    | Kind::Rt5392
                    | Kind::Rt5592
            )
        {
            self.keep_awake()?;
        }
        self.write(register::POWER, 0b11)?;
        self.write(register::WORKS, RESETS)?;
        self.write(register::WORKS, 0)
    }

    /// It is not left as when it slept, and its clocks are the usual ones.
    fn stay_awake(&mut self) -> Result<(), Gone> {
        const WAKES: u32 = 0x31;
        self.write(0x0010, 0b111)?;
        self.write(0x3498, 0x18)?;
        self.write(0x001C, 0x20)?;
        self.tell(WAKES, 0)
    }

    fn light(&mut self, lights: u16) -> Result<(), Gone> {
        const LIGHTS: u32 = 0x50;
        self.tell(LIGHTS, lights)
    }

    fn stop_hearing(&mut self) -> Result<(), Gone> {
        self.restart()
    }

    fn mark(&mut self, mark: u16) {
        if let Some(rings) = &mut self.rings {
            rings.mark(mark);
        }
    }

    fn became(&mut self) -> Result<Option<Became>, Gone> {
        self.with_rings(Self::became_note).unwrap_or(Ok(None))
    }

    fn send(&mut self, queue: u8, before: &[u8], frame: &[u8]) -> Result<(), Gone> {
        const IS_LAST: u32 = 1 << 14;
        const HAS_NUMBER: u32 = 1 << 24;
        const USUAL: u32 = 2 << 25;
        let sent = self.with_rings(|link, rings| link.send_note(rings, queue, before, frame));
        if let Some(result) = sent {
            return result;
        }
        let which = usize::from(queue).min(QUEUES - 1);
        let ring = register::SENT + 0x10 * which as u16;
        let at = self.sent[which];
        // No frame is so long: it would be a mistake of whoever writes it.
        if before.len() + frame.len() > SENT_EACH || !self.has_room(ring + 12, at)? {
            return Ok(());
        }
        let place = which * usize::from(SENT_COUNT) + usize::from(at);
        let (note, data) = (place * NOTE, SENT_DATA + place * SENT_EACH);
        self.slot.store(data, before);
        self.slot.store(data + before.len(), frame);
        let address = self.slot.address() + data as u32;
        let sizes = (before.len() as u32) << 16 | frame.len() as u32;
        self.slot.set_word(note, address);
        self.slot.set_word(note + 4, sizes | IS_LAST);
        self.slot.set_word(note + 8, address + before.len() as u32);
        self.slot.set_word(note + 12, HAS_NUMBER | USUAL);
        self.sent[which] = (at + 1) % SENT_COUNT;
        self.write(ring + 8, self.sent[which].into())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Gone> {
        if let Some(result) = self.with_rings(Self::receive_note) {
            return result;
        }
        let at = self.received;
        if self.turn(register::RECEIVED + 12, RECEIVED_COUNT)? == at {
            return Ok(None);
        }
        let note = RECEIVED_NOTES + usize::from(at) * NOTE;
        let how = self.slot.word(note + 4);
        if how & IS_DONE == 0 {
            // The chip says that it is there a little before it is.
            return Ok(None);
        }
        let about = self.slot.word(note + 12);
        let size = (how >> 16 & 0x3FFF) as usize;
        let mut packet = Vec::new();
        if size <= RECEIVED_EACH {
            /// How long it is goes before, and what is said of it after.
            const START: usize = 4;
            packet.extend((size as u32).to_le_bytes());
            packet.resize(START + size, 0);
            let data = RECEIVED_DATA + usize::from(at) * RECEIVED_EACH;
            self.slot.load(data, &mut packet[START..]);
            packet.extend(about.to_le_bytes());
        }
        self.offer(at);
        self.received = (at + 1) % RECEIVED_COUNT;
        // The last one that is free.
        self.write(register::RECEIVED + 8, at.into())?;
        Ok(Some(packet))
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), Gone> {
        const LONG: u32 = 1000;
        if microseconds >= LONG {
            self.sleep(microseconds.div_ceil(LONG).into());
            return Ok(());
        }
        // Each one goes to the card and comes back, which takes about half of one.
        for _ in 0..microseconds * 2 {
            self.slot.read(self.who.into());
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
