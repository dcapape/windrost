//! What the chip needs of the way through which it is reached.

use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi::Mac;
use wifi_card::Clock;

/// How many ways of sending a frame it is given at once: when one fails, it goes on with the next one.
pub const WAYS: usize = 4;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Way {
    /// As the chip counts the speeds.
    pub rate: u8,
    /// How many times it is tried.
    pub times: u8,
    /// How long it takes to go out, in microseconds.
    pub lasts: u16,
    /// With which antennas.
    pub chains: u8,
    pub has_short_pause: bool,
    /// Before it, the old cards are told to be quiet.
    pub warns: bool,
}

pub struct Outgoing<'a> {
    pub queue: usize,
    /// With what the chip wants between the header and the rest.
    pub frame: &'a [u8],
    /// How long it is in the air.
    pub size: usize,
    pub ways: [Way; WAYS],
    pub is_answered: bool,
    pub has_correction: bool,
    /// The speed of the warning.
    pub warning: u8,
    /// Comes back with what happened to it.
    pub tag: u32,
}

/// What happened to a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub tag: u32,
    pub is_sent: bool,
    /// In which of the ways it ended, and how many times that one failed.
    pub way: usize,
    pub failures: u8,
    /// What the network says of those that went in a row.
    pub answer: Option<Answer>,
}

/// Which ones have arrived, of the 64 that start with a number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    pub priority: u8,
    pub first: u16,
    pub which: u64,
}

/// One of those that go in a row.
#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub frame: &'a [u8],
    /// How long it is in the air.
    pub size: usize,
    /// How much nothing goes after it, of four bytes each.
    pub gaps: u8,
}

/// The network, for those that choose the speeds by themselves.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Partner {
    pub mac: Mac,
    /// Those that both have, in units of 500 kb/s.
    pub speeds: Vec<u8>,
    /// And those of 802.11n, by their number.
    pub faster: Vec<u8>,
    pub has_short_pause: bool,
}

/// Something that was heard, as it came: with what the chip leaves after the header.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrival {
    pub frame: Vec<u8>,
    /// In decibels over the noise, if it says it.
    pub strength: Option<i8>,
}

pub trait Link: Clock {
    type Error;

    fn read(&mut self, register: u32) -> Result<u32, Self::Error>;
    fn write(&mut self, register: u32, value: u32) -> Result<(), Self::Error>;
    /// Waits for so many microseconds, at least.
    fn pause(&mut self, microseconds: u32) -> Result<(), Self::Error>;

    /// The chip has just been emptied: nothing of what was going out or coming in is left.
    fn prepare(&mut self) -> Result<(), Self::Error>;
    /// Gives it where to leave what it hears.
    fn open(&mut self) -> Result<(), Self::Error>;
    fn receive(&mut self) -> Result<Option<Arrival>, Self::Error>;
    /// False if there is no room for it.
    fn send(&mut self, outgoing: &Outgoing) -> Result<bool, Self::Error>;
    /// How many frames can be sent in a row now. Zero in those that do it by themselves, or not at all.
    fn room(&self, _queue: usize) -> usize {
        0
    }

    /// Sends several in a row, in the same way as one. Of that one, its frame is not looked at, and its size
    /// is that of everything. There is one outcome for all of them. False if there is no room.
    fn send_row(&mut self, _: &Outgoing, _: &[Part]) -> Result<bool, Self::Error> {
        Ok(false)
    }

    fn outcome(&mut self) -> Result<Option<Outcome>, Self::Error>;
    /// How many have not gone out yet.
    fn waiting(&self) -> usize;

    /// Which one is going to be reached through it.
    fn is_for(&mut self, _: Model) {}

    /// Before anything else, in those that need a program.
    fn begin(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// In which band it is going to listen, and with which antennas it speaks.
    fn goes_to(&mut self, _is_five: bool, _speaks: u8) {}

    /// The four that come are for those with somebody inside, who has to know what is being done. Nothing
    /// has to go out nor come in.
    fn quiet(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// It is in a channel again. With which address it speaks.
    fn go_on(&mut self, _: Mac) -> Result<(), Self::Error> {
        Ok(())
    }

    /// It is going to speak to a network, or it already knows how.
    fn meet(&mut self, _: &Partner) -> Result<(), Self::Error> {
        Ok(())
    }

    fn part(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Where the chip leaves the long messages of Bluetooth.
    fn notes(&mut self) -> u32 {
        0
    }

    /// One of them, which then is empty again.
    fn take_note(&mut self, _: u32) -> [u32; 4] {
        [!0; 4]
    }

    /// Clears some of the bits of a register and sets others.
    fn change(&mut self, register: u32, cleared: u32, set: u32) -> Result<(), Self::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
    }

    fn set(&mut self, register: u32, bits: u32) -> Result<(), Self::Error> {
        self.change(register, 0, bits)
    }

    fn clear(&mut self, register: u32, bits: u32) -> Result<(), Self::Error> {
        self.change(register, bits, 0)
    }

    /// Writes a number in the part of a register that the mask says.
    fn put(&mut self, register: u32, mask: u32, number: u32) -> Result<(), Self::Error> {
        self.change(register, mask, number << mask.trailing_zeros() & mask)
    }

    /// Reads the number that is in a part of a register.
    fn get(&mut self, register: u32, mask: u32) -> Result<u32, Self::Error> {
        Ok((self.read(register)? & mask) >> mask.trailing_zeros())
    }

    /// Whether some of its bits have that value before the time runs out.
    fn settles(
        &mut self,
        register: u32,
        mask: u32,
        value: u32,
        milliseconds: u64,
    ) -> Result<bool, Self::Error> {
        let start = self.now();
        loop {
            // It is looked at once more after the time has run out.
            let waited = self.now().saturating_sub(start);
            if self.read(register)? & mask == value {
                return Ok(true);
            }
            if waited >= milliseconds {
                return Ok(false);
            }
            self.rest(waited);
        }
    }

    /// The same, when nothing can be done without it.
    fn until(
        &mut self,
        register: u32,
        mask: u32,
        value: u32,
        milliseconds: u64,
    ) -> Result<(), Self::Error> {
        if self.settles(register, mask, value, milliseconds)? {
            Ok(())
        } else {
            Err(Failure::Silent)
        }
    }

    fn write_all(&mut self, rows: &[[u32; 2]]) -> Result<(), Self::Error> {
        for &[register, value] in rows {
            self.write(register, value)?;
        }
        Ok(())
    }
}
