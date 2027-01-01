//! How the card is left as when it is turned on, and how its first program takes the second one. The
//! part of the chip that does it is the one that takes care of the bus, which always works.

use crate::bus::Bus;
use crate::pci::Family;
use crate::place;
use crate::{Failure, Result};
use wifi_card::Slot;

/// The registers of the conversations that go through the bus.
pub mod at {
    /// How many lists of news there are.
    pub const LISTS: u32 = 0x10;
    /// Where the bells of the conversations and of the lists of news are, and the registers with which
    /// programs are given.
    pub const BELLS: u32 = 0x18;
    pub const NEWS_BELLS: u32 = 0x20;
    pub const FIRST: u32 = 0x28;
    pub const SECOND: u32 = 0x2C;
    pub const CONTROL: u32 = 0x38;
    pub const STATUS: u32 = 0x48;
    /// Where what there is of each conversation, each list of news and the list of orders is.
    pub const ABOUT: [u32; 3] = [0x58, 0x60, 0x68];
    /// From where to where the card can read and write.
    pub const FROM: [u32; 2] = [0x80, 0x98];
    pub const TO: [u32; 2] = [0x88, 0xA0];
}

/// How it is, as it says and as it is told.
pub mod state {
    pub const READY: u32 = 1;
    pub const WORKING: u32 = 2;
    pub const RESTING: u32 = 3;
    pub const HALF_ASLEEP: u32 = 4;
    pub const ASLEEP: u32 = 5;
    pub const FAILED: u32 = 0xFF;
}

/// Which of its programs is working.
pub mod program {
    pub const FIRST: u32 = 0;
    pub const SECOND: u32 = 1;
    pub const LAST: u32 = 2;
    /// The last one has failed, and this one tells why.
    pub const TELLS: u32 = 3;
    pub const PASSES: u32 = 5;
    pub const EMERGENCY: u32 = 6;
}

/// How much of the start of the file the first program takes.
const START: usize = 512 << 10;
/// The registers for that, counted from where it says.
mod first {
    pub const ADDRESS: u32 = 0x08;
    pub const SIZE: u32 = 0x10;
    pub const BELL: u32 = 0x18;
    pub const VECTOR: u32 = 0x20;
    pub const PROGRAM: u32 = 0x28;
    pub const STATUS: u32 = 0x2C;
}

/// And those with which the second one takes the rest.
mod second {
    pub const ADDRESS: u32 = 0x2C;
    pub const SIZE: u32 = 0x34;
    pub const BELL: u32 = 0x3C;
    pub const STATUS: u32 = 0x44;
    /// What it would leave if it failed.
    pub const LEFT: core::ops::Range<u32> = 0x60..0x74;
}

/// How something that has been given is: in the two highest bits.
const DONE: u32 = 2;
const REFUSED: u32 = 3;

impl<S: Slot> Bus<S> {
    /// Leaves it as when it is turned on. If it is going to work, it is also prepared for it.
    pub fn restart(&mut self, family: Family, is_to_work: bool) -> Result<()> {
        const RESET: u32 = 0x3008;
        const IS_RESET: u32 = 1;
        self.forget_window();
        self.slot.sleep(100);
        if is_to_work {
            self.prepare_bus(family)?;
        }
        // What the second program was given.
        for register in [0x360, 0x368, 0x394, 0x39C] {
            self.write(register, 0);
        }
        self.forget_reasons()?;

        let old = self.read(RESET)?;
        self.write(RESET, old | IS_RESET);
        self.slot.sleep(10);
        self.write(RESET, old & !IS_RESET);
        self.slot.sleep(10);
        self.forget_window();
        self.read(RESET)?;
        self.calm(false)
    }

    /// What there is to do with its side of the bus.
    fn prepare_bus(&mut self, family: Family) -> Result<()> {
        const LINK: u32 = 0x1E0_81B0;
        const LINK_WORKS: u32 = 0x111;
        const INTERRUPTS: u32 = 0x1E0_8228;
        const POWER: u32 = 0x1F8_031C;
        const CAN_BURN: u32 = 1 << 2;
        let hot_reset = match family {
            Family::Qca6390 | Family::Wcn6855 => 0x1E4_02BC,
            // In `qwz` it is another one, which in `ath12k` is that of the QCN9274.
            Family::Wcn7850 => 0x1E4_0304,
        };
        // The bus may need a while.
        for _ in 0..5 {
            match self.peek(LINK) {
                LINK_WORKS => break,
                u32::MAX => self.slot.sleep(5),
                _ => {}
            }
            self.write(LINK, LINK_WORKS);
        }
        self.change(hot_reset, 0, 1 << 4)?;
        self.read(hot_reset)?;
        self.slot.sleep(5);
        self.write(INTERRUPTS, !0);
        self.change(POWER, CAN_BURN, 0)?;
        if family == Family::Qca6390 {
            // It does not come back well from the deepest rest of the bus.
            for (register, value, mask) in [
                (0x1E0_C0AC, 0x10, !0),
                (0x1E0_C628, 0x02, 0xFF),
                (0x1E0_C62C, 0x52, 0xFF),
                (0x1E0_C634, 0xFF, 0xFF),
            ] {
                let mut tries = 0..10;
                while self.read(register)? & mask != value && tries.next().is_some() {
                    self.change(register, mask, value)?;
                    self.slot.sleep(2);
                }
            }
        }
        Ok(())
    }

    /// Why it started the last time: with that, it would believe that it is going on.
    fn forget_reasons(&mut self) -> Result<()> {
        const NOTE: u32 = 0x1F8_0500;
        const WAY: u32 = 0x1F8_0504;
        const REASON: u32 = 0x1F8_060C;
        self.read(NOTE)?;
        self.read(WAY)?;
        self.slot.sleep(10);
        self.write(WAY, 0);
        self.slot.sleep(10);
        self.read(WAY)?;
        // It is forgotten when it is read.
        self.read(REASON)?;
        Ok(())
    }

    /// Restarts the part of the conversations, always or only if it has failed.
    pub fn calm(&mut self, is_always: bool) -> Result<()> {
        const HAS_FAILED: u32 = 1 << 2;
        const RESET: u32 = 1 << 1;
        if !is_always && self.read(at::STATUS)? & HAS_FAILED == 0 {
            return Ok(());
        }
        self.write(at::CONTROL, RESET);
        self.is_calm()?;
        let first = self.first()?;
        self.write(first + first::VECTOR, 0);
        Ok(())
    }

    /// Waits until it has finished restarting that part.
    pub fn is_calm(&mut self) -> Result<()> {
        const RESET: u32 = 1 << 1;
        const PATIENCE: u64 = 24;
        match self.until(PATIENCE, |own| Ok(own.read(at::CONTROL)? & RESET == 0))? {
            true => Ok(()),
            false => Err(Failure::Silent),
        }
    }

    /// Where its registers say that others are. They are always in what is seen without the window.
    pub fn whereabouts(&mut self, register: u32) -> Result<u32> {
        const MOST: u32 = 0x7_0000;
        let place = self.read(register)?;
        match place.is_multiple_of(4) && place != 0 && place < MOST {
            true => Ok(place),
            false => Err(Failure::Nonsense),
        }
    }

    fn first(&mut self) -> Result<u32> {
        self.whereabouts(at::FIRST)
    }

    /// Which of its programs is working.
    pub fn program(&mut self) -> Result<u32> {
        let first = self.first()?;
        self.read(first + first::PROGRAM)
    }

    pub fn state(&mut self) -> Result<u32> {
        Ok(self.read(at::STATUS)? >> 8 & 0xFF)
    }

    pub fn set_state(&mut self, state: u32) -> Result<()> {
        self.change(at::CONTROL, 0xFF00, state << 8)
    }

    /// Before giving it anything: whether it can take it.
    pub fn begin(&mut self) -> Result<()> {
        const PATIENCE: u64 = 500;
        let first = self.first()?;
        let second = self.whereabouts(at::SECOND)?;
        for register in second::LEFT.step_by(4) {
            self.write(second + register, 0);
        }
        self.write(first + first::VECTOR, 0);
        let is_ready = |own: &mut Self| {
            let ready = [program::FIRST, program::PASSES, program::EMERGENCY];
            Ok(ready.contains(&own.program()?))
        };
        if !self.until(PATIENCE, is_ready)? {
            // It has not been restarted.
            return Err(Failure::Refused);
        }
        if self.state()? == state::FAILED {
            self.calm(false)?;
            if self.state()? == state::FAILED {
                return Err(Failure::Refused);
            }
        }
        Ok(())
    }

    /// Any number, other than zero.
    fn turn(&mut self) -> u32 {
        const MOST: u32 = 0x3FFF_FFFF;
        (self.slot.now() as u32 & MOST).max(1)
    }

    /// Leaves the program in the memory.
    pub fn leave_program(&mut self, file: &[u8]) -> Result<()> {
        if file.len() < START || file.len() > place::PROGRAM_SIZE {
            return Err(Failure::File);
        }
        self.slot.store(place::PROGRAM, file);
        for (at, piece) in file.chunks(START).enumerate() {
            let entry = place::PIECES + at * 16;
            let address = self.address(place::PROGRAM + at * START);
            self.set_long(entry, address);
            self.set_long(entry + 8, piece.len() as u32);
        }
        Ok(())
    }

    /// Gives the first program the start of the file, that has the second one.
    pub fn give_start(&mut self) -> Result<()> {
        let first = self.first()?;
        let address = self.address(place::PROGRAM);
        self.write(first + first::STATUS, 0);
        self.write(first + first::ADDRESS + 4, 0);
        self.write(first + first::ADDRESS, address);
        self.write(first + first::SIZE, START as u32);
        let turn = self.turn();
        self.write(first + first::BELL, turn);
        Ok(())
    }

    /// Whether it has taken it.
    pub fn has_start(&mut self) -> Result<bool> {
        let first = self.first()?;
        match self.read(first + first::STATUS)? >> 30 {
            DONE => Ok(true),
            REFUSED => Err(Failure::Refused),
            _ => Ok((program::SECOND..=program::LAST).contains(&self.program()?)),
        }
    }

    /// Gives the second program the whole file.
    pub fn give_rest(&mut self, size: usize) -> Result<()> {
        const TURN: u32 = 0x3FFF_FFFF;
        let second = self.whereabouts(at::SECOND)?;
        let address = self.address(place::PIECES);
        self.write(second + second::ADDRESS + 4, 0);
        self.write(second + second::ADDRESS, address);
        let pieces = size.div_ceil(START) as u32;
        self.write(second + second::SIZE, pieces * 16);
        let turn = self.turn();
        self.change(second + second::BELL, TURN, turn)
    }

    pub fn has_rest(&mut self) -> Result<bool> {
        let second = self.whereabouts(at::SECOND)?;
        match self.read(second + second::STATUS)? >> 30 {
            DONE => Ok(true),
            REFUSED => Err(Failure::Refused),
            _ => Ok(false),
        }
    }
}
