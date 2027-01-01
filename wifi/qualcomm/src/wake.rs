//! Waking the chip up and leaving it as new, which goes through its registers.

use crate::engines::Engines;
use crate::pci::Family;
use crate::{Failure, Gone, Result};
use alloc::vec::Vec;
use wifi_card::Slot;

/// Where the parts of the chip are among its registers: they are not in the same place in all of them.
pub struct Places {
    /// The clock of the whole, and that of the radio.
    pub clock: u32,
    pub radio_clock: u32,
    pub core: u32,
    pub engines: u32,
    /// Which revision it is, from `clock` on.
    pub revision: u32,
    /// The bits with which some of its parts are reset.
    pub reset_serial: u32,
    pub reset_engines: u32,
    /// What its program says of itself.
    pub state: u32,
    /// Its memory is always seen from the same place.
    pub is_always_far: bool,
    /// What comes from the air has its own engine.
    pub has_frames_in: bool,
}

pub static NEW: Places = Places {
    clock: 0x800,
    radio_clock: 0x1000,
    core: 0x3_A000,
    engines: 0x3_4400,
    revision: 0xF0,
    reset_serial: 0,
    reset_engines: 1,
    state: 0x3_A028,
    is_always_far: false,
    has_frames_in: false,
};

pub static OLD: Places = Places {
    clock: 0x4000,
    radio_clock: 0x5000,
    core: 0x9000,
    engines: 0x5_7400,
    revision: 0xEC,
    reset_serial: 1,
    reset_engines: 0x4_0000,
    state: 0x9030,
    is_always_far: true,
    has_frames_in: true,
};

/// The part that takes care of the bus, which can always be reached.
const IS_AWAKE: u32 = 0x8_0000;
const WAKE: u32 = 0x8_0004;
const RESET: u32 = 0x8_0008;

/// From `core` on.
const CALLS: u32 = 0x8;
const SEEN_CALLS: u32 = 0x14;
const CALL_PROGRAM: u32 = 1 << 13;

/// What the program says of itself.
const HAS_FALLEN: u32 = 1 << 0;
const IS_READY: u32 = 1 << 1;

/// Where the first program keeps what this computer has to know.
pub const INTEREST: u32 = 0x40_0800;

impl<S: Slot> Engines<S> {
    /// It stays awake until it is stopped.
    fn wake(&mut self) -> Result<()> {
        const PATIENCE: u64 = 30;
        const STATE: u32 = 0b111;
        const IS_ON: u32 = 3;
        self.slot.write(WAKE, 1);
        let is_awake = self.until(PATIENCE, |own| own.slot.read(IS_AWAKE) & STATE == IS_ON);
        match is_awake {
            true => Ok(()),
            false if self.slot.read(IS_AWAKE) == u32::MAX => Err(Gone.into()),
            false => Err(Failure::Silent),
        }
    }

    /// Which revision of its family it is.
    fn revision(&mut self) -> Result<u32> {
        match self.slot.read(self.places.clock + self.places.revision) {
            u32::MAX => Err(Gone.into()),
            said => Ok(said >> 8 & 0xF),
        }
    }

    fn silence(&mut self) {
        const ANY: u32 = 0x7_FC00;
        const CALLS_BUS: u32 = 1 << 11;
        let core = self.places.core;
        self.slot.write(core + CALLS, 0);
        self.slot.write(core + SEEN_CALLS, ANY);
        // It has not arrived until it is read.
        self.slot.read(core + CALLS);
        self.change(core, CALLS_BUS, 0);
    }

    /// Waits until its first program is there.
    fn wait_ready(&mut self) -> Result<()> {
        const PATIENCE: u64 = 3000;
        let state = self.places.state;
        let mut last = 0;
        let has_said = self.until(PATIENCE, |own| {
            last = own.slot.read(state);
            last != u32::MAX && last & (HAS_FALLEN | IS_READY) != 0
        });
        self.silence();
        match last {
            _ if !has_said && last == u32::MAX => Err(Gone.into()),
            _ if !has_said => Err(Failure::Silent),
            _ if last & HAS_FALLEN != 0 => Err(Failure::Fallen),
            _ => Ok(()),
        }
    }

    /// Everything starts again, as when the computer is turned on.
    fn reset_whole(&mut self) -> Result<()> {
        const TIME: u64 = 20;
        self.change(RESET, 0, 1);
        self.slot.sleep(TIME);
        self.change(RESET, 1, 0);
        self.slot.sleep(TIME);
        self.wake()
    }

    fn reset_part(&mut self, bits: u32) {
        const TIME: u64 = 10;
        let place = self.places.clock;
        self.change(place, 0, bits);
        self.slot.read(place);
        self.slot.sleep(TIME);
        self.change(place, bits, 0);
        self.slot.read(place);
        self.slot.sleep(TIME);
    }

    fn reset_program(&mut self) {
        const PROGRAM: u32 = 1 << 6;
        self.slot.write(self.places.state, 0);
        self.change(self.places.clock, 0, PROGRAM);
    }

    /// Resets everything but the bus.
    fn reset_inside(&mut self) -> Result<()> {
        const TIMER: u32 = 0x50;
        const TIMER_WORKS: u32 = 1 << 2;
        self.silence();
        // Its program has to be still before its engines are: otherwise, the whole computer could hang.
        self.reset_part(self.places.reset_serial);
        self.reset_program();
        self.open()?;
        // It could be in any state, and it is not over yet.
        if let Err(Failure::Bus(gone)) = self.wait_ready() {
            return Err(gone.into());
        }
        self.change(self.places.clock + TIMER, TIMER_WORKS, 0);
        self.reset_part(self.places.reset_engines);
        self.reset_program();
        self.open()?;
        self.wait_ready()
    }

    /// Leaves it as new, with its first program running, and says which revision it is.
    pub fn restart(&mut self, family: Family) -> Result<u32> {
        self.wake()?;
        if family == Family::Qca988x {
            // Those before the second revision break when they are reset.
            let revision = self.revision()?;
            if !family.has_revision(revision) {
                return Err(Failure::Model(revision));
            }
        }
        match family.is_old() {
            true => self.reset_old()?,
            false => {
                self.reset_whole()?;
                self.wait_ready()?;
                self.reset_inside()?;
            }
        }
        let revision = self.revision()?;
        if !family.has_revision(revision) {
            return Err(Failure::Model(revision));
        }
        self.open()?;
        self.arrange(family.banks(revision))?;
        // It has to look at what it has been told.
        self.change(self.places.core, 0, CALL_PROGRAM);
        Ok(revision)
    }

    /// The first ones do not always survive a whole reset, and they are only given one if there is no
    /// other way.
    fn reset_old(&mut self) -> Result<()> {
        const TRIES: usize = 3;
        for _ in 0..TRIES {
            let result = self.reset_inside().and_then(|()| {
                self.open()?;
                self.peek(INTEREST).map(|_| ())
            });
            match result {
                Err(Failure::Bus(gone)) => return Err(gone.into()),
                Ok(()) => return Ok(()),
                Err(_) => {}
            }
        }
        self.reset_whole()?;
        self.wait_ready()
    }

    /// Tells the first program how the engines are going to be used.
    fn arrange(&mut self, banks: u32) -> Result<()> {
        const OUT: u32 = 1;
        const IN: u32 = 2;
        const BOTH: u32 = 3;
        // For the chip it is the other way around: what it receives is what goes out from here. Each
        // engine with where it goes, how many notes, and how much fits in each one.
        let last = if self.places.has_frames_in {
            [5, OUT, 32, 512, 0, 0]
        } else {
            [5, IN, 32, 2048, 0, 0]
        };
        let engines = [
            [0, IN, 32, 256, 0, 0],
            [1, OUT, 32, 2048, 0, 0],
            [2, OUT, 64, 2048, 0, 0],
            [3, IN, 32, 2048, 0, 0],
            [4, IN, 256, 256, 0, 0],
            last,
            [6, BOTH, 32, 4096, 0, 0],
        ];
        /// Which engine the conversation about each thing goes through, and where to.
        const TALKS: [(u32, u32, u32); 17] = [
            (0x104, IN, 3),
            (0x104, OUT, 2),
            (0x102, IN, 3),
            (0x102, OUT, 2),
            (0x101, IN, 3),
            (0x101, OUT, 2),
            (0x103, IN, 3),
            (0x103, OUT, 2),
            (0x100, IN, 3),
            (0x100, OUT, 2),
            (0x001, IN, 0),
            (0x001, OUT, 1),
            (0xFE00, IN, 0),
            (0xFE00, OUT, 1),
            (0x300, IN, 4),
            (0x300, OUT, 5),
            // The last one is empty.
            (0, 0, 0),
        ];
        const STATE: u32 = INTEREST + 0xF8;
        const EARLY: u32 = INTEREST + 0x100;
        const OPTIONS: u32 = INTEREST + 0xCC;
        const IS_EARLY: u32 = 0x6D8A_0000;
        const GOES_ON: u32 = 1 << 4;
        const SLEEPS_ON_BUS: u32 = 1 << 0;
        let talks = TALKS.map(|(what, to, engine)| match (what, to) {
            (0x300, OUT) if !self.places.has_frames_in => [what, to, 1],
            _ => [what, to, engine],
        });

        let state = self.known(STATE)?;
        let place = self.known(state)?;
        self.poke_all(place, engines.as_flattened())?;
        let place = self.known(state.wrapping_add(4))?;
        self.poke_all(place, talks.as_flattened())?;
        let place = state.wrapping_add(0x20);
        let flags = self.peek(place)?;
        self.poke(place, flags & !SLEEPS_ON_BUS)?;
        let early = self.peek(EARLY)?;
        self.poke(EARLY, early | IS_EARLY | banks)?;
        let options = self.peek(OPTIONS)?;
        self.poke(OPTIONS, options | GOES_ON)
    }

    /// An address that the chip has to have said.
    fn known(&mut self, place: u32) -> Result<u32> {
        match self.peek(place)? {
            0 => Err(Failure::Nonsense),
            address => Ok(address),
        }
    }

    /// Whether its program is still well.
    pub fn check(&mut self) -> Result<()> {
        match self.slot.read(self.places.state) {
            u32::MAX => Err(Gone.into()),
            state if state & HAS_FALLEN != 0 => Err(Failure::Fallen),
            _ => Ok(()),
        }
    }

    /// Leaves it without a program and asleep.
    pub fn close(&mut self) {
        // If it does not even answer to that, there is nothing else to do.
        let _ = self.wake().and_then(|()| self.reset_inside());
        self.slot.write(WAKE, 0);
    }

    /// What was measured of a QCA9887 when it was made, which is in a memory next to it. `None` if there
    /// is nothing that makes sense.
    pub fn read_measured(&mut self, size: usize) -> Result<Option<Vec<u8>>> {
        const PINS: u32 = 0x1_4000;
        const PIN: u32 = PINS + 0x28;
        const ENABLE: u32 = PINS + 0x10;
        const DATA: u32 = 5;
        const CLOCK: u32 = 17;
        const HOW: u32 = 3 << 11 | 1 << 5;
        const SERIAL: u32 = 0x1_0000;
        const STATE: u32 = SERIAL + 4;
        const SENT: u32 = SERIAL + 8;
        const RECEIVED: u32 = SERIAL + 0x10;
        const SPEED: u32 = 1 << 19 | 1 << 18 | 1 << 16 | 1 << 7 | 1 << 5 | 1 << 4 | 8;
        const CLOCKS: u32 = 0x28;
        const ASK: u32 = 0xA100_00A0;
        const GO: u32 = 1 << 8 | 1 << 4 | 4;
        const IS_DONE: u32 = 1 << 9;
        const IS_WRONG: u32 = 1 << 10;
        const PATIENCE: u64 = 1000;
        let registers = [
            (self.places.clock + CLOCKS, 0),
            (PIN + 4 * DATA, HOW),
            (PIN + 4 * CLOCK, HOW),
            (ENABLE, 1 << CLOCK),
            (SERIAL, SPEED),
        ];
        for (register, value) in registers {
            self.slot.write(register, value);
        }
        let mut data = Vec::with_capacity(size);
        for at in 0..size as u32 {
            let place = (at & 0xFF) << 16 | (at >> 8 & 0xFF) << 8;
            self.slot.write(SENT, ASK | place);
            self.slot.write(STATE, GO);
            let mut state = 0;
            let is_done = self.until(PATIENCE, |own| {
                state = own.slot.read(STATE);
                state & IS_DONE != 0
            });
            if state == u32::MAX {
                return Err(Gone.into());
            }
            if !is_done {
                return Ok(None);
            }
            self.slot.write(STATE, state);
            if state & IS_WRONG != 0 {
                return Ok(None);
            }
            data.push(self.slot.read(RECEIVED) as u8);
        }
        let halves = data.as_chunks::<2>().0.iter();
        let sum = halves.fold(0, |sum, &half| sum ^ u16::from_le_bytes(half));
        Ok((sum == u16::MAX).then_some(data))
    }
}
