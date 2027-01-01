//! What the chip needs of the way through which it is reached. There are two, USB and PCI Express, and
//! they differ in how it is turned on and in how things go and come; what is said to it is the same.

use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

/// What goes before each thing that is sent.
pub(crate) const BEFORE: usize = 48;
/// Some chips do not have the last two words of it.
pub(crate) const SHORT_BEFORE: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Usb,
    Pci,
}

/// Where what is sent waits, with the number that the chip gives to each queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Queue {
    Usual = 0,
    Background = 1,
    Video = 4,
    Voice = 6,
    /// What stays in its memory. Its program also comes in through here.
    Memory = 16,
    Management = 18,
    Orders = 19,
}

pub trait Link: Clock {
    type Error;
    const WAY: Way;

    fn read_byte(&mut self, register: u16) -> Result<u8, Self::Error>;
    fn read_half(&mut self, register: u16) -> Result<u16, Self::Error>;
    fn read(&mut self, register: u16) -> Result<u32, Self::Error>;
    fn write_byte(&mut self, register: u16, value: u8) -> Result<(), Self::Error>;
    fn write_half(&mut self, register: u16, value: u16) -> Result<(), Self::Error>;
    fn write(&mut self, register: u16, value: u32) -> Result<(), Self::Error>;

    /// Which chip there is behind, from the start: the older ones are spoken to in another way.
    fn know(&mut self, _model: Model) {}
    /// Whether it goes at the speed of USB 3.
    fn is_super(&self) -> bool {
        false
    }
    /// Writes one after another the bytes of a program, from a register on.
    fn write_page(&mut self, register: u16, page: &[u8]) -> Result<(), Self::Error> {
        for (at, four) in (register..).step_by(4).zip(page.chunks(4)) {
            let mut word = [0; 4];
            word[..four.len()].copy_from_slice(four);
            self.write(at, u32::from_le_bytes(word))?;
        }
        Ok(())
    }

    /// How many outputs it has, which decides how its memory is shared out.
    fn outputs(&self) -> usize;
    /// What was going and coming no longer matters: it begins from nothing.
    fn restart(&mut self) -> Result<(), Self::Error>;
    /// What its way needs once the chip has power.
    fn adjust(&mut self, model: Model, cut: u8, board: u8) -> Result<(), Self::Error>;
    /// Asks it to go faster, if its way can. If it does, it goes away and comes back as if it had just
    /// been plugged in.
    fn speed_up(&mut self, _model: Model) -> Result<bool, Self::Error> {
        Ok(false)
    }
    /// What its way needs once the chip knows how to receive.
    fn open(&mut self) -> Result<(), Self::Error>;

    fn send(&mut self, queue: Queue, before: &[u8; BEFORE], data: &[u8])
    -> Result<(), Self::Error>;
    /// The next thing that has arrived, if there is any. There may be several in a row.
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Waits for so many microseconds, at least.
    fn pause(&mut self, microseconds: u32) -> Result<(), Self::Error>;

    /// Clears some of the bits of a register and sets others.
    fn change_byte(&mut self, register: u16, cleared: u8, set: u8) -> Result<(), Self::Error> {
        let value = self.read_byte(register)?;
        self.write_byte(register, value & !cleared | set)
    }

    fn change_half(&mut self, register: u16, cleared: u16, set: u16) -> Result<(), Self::Error> {
        let value = self.read_half(register)?;
        self.write_half(register, value & !cleared | set)
    }

    fn change(&mut self, register: u16, cleared: u32, set: u32) -> Result<(), Self::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
    }

    /// Writes a number in the part of a register that the mask says.
    fn put(&mut self, register: u16, mask: u32, number: u32) -> Result<(), Self::Error> {
        self.change(register, mask, number << mask.trailing_zeros() & mask)
    }

    /// Reads the number that is in a part of a register.
    fn get(&mut self, register: u16, mask: u32) -> Result<u32, Self::Error> {
        Ok((self.read(register)? & mask) >> mask.trailing_zeros())
    }

    /// Waits until some of its bits have that value.
    fn until(
        &mut self,
        register: u16,
        mask: u32,
        value: u32,
        milliseconds: u64,
    ) -> Result<(), Self::Error> {
        let start = self.now();
        loop {
            // It is looked at once more after the time has run out.
            let waited = self.now().saturating_sub(start);
            if self.read(register)? & mask == value {
                return Ok(());
            }
            if waited >= milliseconds {
                return Err(Failure::Silent);
            }
            self.rest(waited);
        }
    }

    /// The same with one of a byte, which has nothing to do with those next to it.
    fn until_byte(
        &mut self,
        register: u16,
        mask: u8,
        value: u8,
        milliseconds: u64,
    ) -> Result<(), Self::Error> {
        let start = self.now();
        loop {
            let waited = self.now().saturating_sub(start);
            if self.read_byte(register)? & mask == value {
                return Ok(());
            }
            if waited >= milliseconds {
                return Err(Failure::Silent);
            }
            self.rest(waited);
        }
    }
}
