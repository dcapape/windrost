//! What the chips need of the way through which they are reached. There are two, USB and PCI, and they
//! differ in how the program comes in and in how things go and come; what is said to the chip is the
//! same.

use crate::firmware::Program;
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Usb,
    Pci,
}

/// How much is written inside each card.
pub const INSIDE: usize = 512;

/// Added to the number of a register, it is one of those that turn the chip on. They are in a place of
/// their own in each way.
pub const CONFIG: u32 = 1 << 30;

/// An order for its program.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub number: u8,
    /// To recognise its answer, or 0 if it does not have one.
    pub turn: u8,
    pub data: &'a [u8],
}

impl Order<'_> {
    /// What goes before it.
    pub(crate) fn about(&self) -> u32 {
        const IS_ORDER: u32 = 1 << 30;
        /// Its program is behind that port.
        const PORT: u32 = 2 << 27;
        let size = self.data.len().next_multiple_of(4) as u32;
        IS_ORDER
            | PORT
            | u32::from(self.number & 0x7F) << 20
            | u32::from(self.turn & 0xF) << 16
            | size
    }
}

/// What its program says when it has done something.
#[derive(Clone, PartialEq, Debug)]
pub struct Answer {
    /// To which order it answers.
    pub about: u32,
    pub data: Vec<u8>,
}

pub trait Link: Clock {
    type Error;
    const WAY: Way;

    fn read(&mut self, register: u32) -> Result<u32, Self::Error>;
    fn write(&mut self, register: u32, value: u32) -> Result<(), Self::Error>;
    /// Writes one after another, from a register on. There have to be whole words.
    fn write_many(&mut self, register: u32, data: &[u8]) -> Result<(), Self::Error> {
        for (at, four) in (register..).step_by(4).zip(data.as_chunks().0) {
            self.write(at, u32::from_le_bytes(*four))?;
        }
        Ok(())
    }

    /// What was written in it when it was made.
    fn read_inside(&mut self) -> Result<[u8; INSIDE], Self::Error>;
    /// The same, asking for it in its registers.
    fn read_through(&mut self) -> Result<[u8; INSIDE], Self::Error> {
        const REGISTER: u32 = 0x24;
        const DATA: u32 = 0x28;
        const EACH: usize = 16;
        const ASKS: u32 = 1 << 30;
        const HOW: u32 = 0b11 << 6;
        const WHERE: u32 = 0x3FF << 16;
        const NOTHING: u32 = 0x3F;
        let mut all = [0xFF; INSIDE];
        for (at, part) in (0..).step_by(EACH).zip(all.as_chunks_mut::<EACH>().0) {
            self.change(REGISTER, HOW | WHERE, ASKS | at << 16)?;
            self.until(REGISTER, ASKS, 0, 1000)?;
            self.pause(2)?;
            if self.read(REGISTER)? & NOTHING == NOTHING {
                continue;
            }
            for (four, at) in part.as_chunks_mut().0.iter_mut().zip((DATA..).step_by(4)) {
                *four = self.read(at)?.to_le_bytes();
            }
        }
        Ok(all)
    }
    /// What was going and coming no longer matters.
    fn restart(&mut self) -> Result<(), Self::Error>;
    /// Puts in what corrects the program that the chip has inside.
    fn put_patch(&mut self, patch: &[u8]) -> Result<(), Self::Error>;
    /// Puts the program in and tells it to start. `is_new` is whether it is from the third version of
    /// the chip on.
    fn put_program(&mut self, program: &Program, is_new: bool) -> Result<(), Self::Error>;
    /// The same for those with a single antenna. In those that share the chip with Bluetooth, only one
    /// of the two can do it at once.
    fn put_single(&mut self, program: &Program, is_shared: bool) -> Result<(), Self::Error>;
    /// From now on things can go and come.
    fn open(&mut self) -> Result<(), Self::Error>;

    fn order(&mut self, order: &Order) -> Result<(), Self::Error>;
    /// The next answer.
    fn answer(&mut self) -> Result<Option<Answer>, Self::Error>;

    /// Sends something: the usual queue is 0, that of the background is 1, that of video is 2 and that
    /// of voice is 3.
    fn send(&mut self, queue: u8, before: &[u8], frame: &[u8]) -> Result<(), Self::Error>;
    /// The next frame that has arrived, with what the chip says of it before.
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Waits for so many microseconds, at least.
    fn pause(&mut self, microseconds: u32) -> Result<(), Self::Error>;

    /// Clears some of the bits of a register and sets others.
    fn change(&mut self, register: u32, cleared: u32, set: u32) -> Result<(), Self::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
    }

    /// Writes a number in the part of a register that the mask says.
    fn put(&mut self, register: u32, mask: u32, number: u32) -> Result<(), Self::Error> {
        self.change(register, mask, number << mask.trailing_zeros() & mask)
    }

    /// Waits until some of its bits have that value.
    fn until(
        &mut self,
        register: u32,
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
}
