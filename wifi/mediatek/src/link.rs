//! What the chip needs of the way through which it is reached. There are two, USB and PCI Express, and
//! they differ in how it is turned on and in how things go and come; what is said to it is the same.

use crate::air::Before;
use crate::{Failure, Result};
use alloc::vec::Vec;

/// How long it can take to change a register, in general.
pub(crate) const SOON: u64 = 1000;

/// The registers that both ways use.
pub(crate) mod register {
    pub const MODEL: u32 = 0x7001_0200;
    /// What its program says of itself.
    pub const PROGRAM: u32 = 0x7C06_00F0;
    pub const PROGRAM_MODE: u32 = 0x0041_F23C;
    /// How the queues of what goes and comes work.
    pub const QUEUES: u32 = 0x7C02_4208;
    pub const QUEUE: u32 = 0x7C02_4600;
    pub const IS_NEW: u32 = 0x5400_0120;
}

/// The time, for whoever has to wait for the chip.
pub trait Clock {
    /// In milliseconds, from any moment.
    fn now(&self) -> u64;
    /// The time between two questions, when so many milliseconds have already been waited.
    fn rest(&mut self, waited: u64);
    fn sleep(&mut self, milliseconds: u64);
}

pub trait Link: Clock {
    type Error;

    fn read(&mut self, register: u32) -> Result<u32, Self::Error>;
    fn write(&mut self, register: u32, value: u32) -> Result<(), Self::Error>;
    /// Which chip it is. Before this, nothing else can be asked of it.
    fn model(&mut self) -> Result<u32, Self::Error>;
    /// Leaves it without a program, and ready to be given one. `is_again` if it has just failed.
    fn open(&mut self, is_again: bool) -> Result<(), Self::Error>;
    /// Its program already works.
    fn loaded(&mut self) -> Result<(), Self::Error>;

    /// Gives it an order, already written.
    fn order(&mut self, message: &[u8]) -> Result<(), Self::Error>;
    /// Gives it a piece of its program.
    fn load(&mut self, piece: &[u8]) -> Result<(), Self::Error>;
    fn send(&mut self, before: &Before, frame: &[u8]) -> Result<(), Self::Error>;
    /// The next thing that has arrived, if there is any.
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Clears some of the bits of a register and sets others.
    fn change(&mut self, register: u32, cleared: u32, set: u32) -> Result<(), Self::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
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
