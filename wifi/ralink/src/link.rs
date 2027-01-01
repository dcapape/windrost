//! What the chips need of the way through which they are reached. There are two, USB and PCI, and they
//! differ in how the program comes in and in how things go and come; what is said to the chip is the
//! same.

use crate::model::{Kind, Model};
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

/// What became of something that was sent with a mark.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Became {
    pub mark: u16,
    pub is_sent: bool,
    /// How many times it was sent again.
    pub retries: u8,
}

pub trait Link: Clock {
    type Error;
    const WAY: Way;

    /// Which one is at the other end. It is said once, before anything else.
    fn know(&mut self, _model: Model) {}

    /// It is plugged into PCI Express.
    fn is_express(&self) -> bool {
        false
    }

    fn read(&mut self, register: u16) -> Result<u32, Self::Error>;
    fn write(&mut self, register: u16, value: u32) -> Result<(), Self::Error>;
    /// Writes one after another, from a register on. There have to be whole words.
    fn write_many(&mut self, register: u16, data: &[u8]) -> Result<(), Self::Error> {
        for (at, four) in (register..).step_by(4).zip(data.as_chunks().0) {
            self.write(at, u32::from_le_bytes(*four))?;
        }
        Ok(())
    }

    /// What was written in it when it was made. `kind` is `None` with those from before
    /// 802.11n.
    fn read_inside(&mut self, kind: Option<Kind>) -> Result<[u8; INSIDE], Self::Error>;
    /// What was going and coming no longer matters.
    fn restart(&mut self) -> Result<(), Self::Error>;
    /// Turns it on, if something else can have it off.
    fn wake(&mut self, _kind: Kind) -> Result<(), Self::Error> {
        Ok(())
    }
    /// What its way needs before the program comes in.
    fn prepare(&mut self, _kind: Kind) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Puts the program in and tells it to start.
    fn load(&mut self, code: &[u8], is_rt73: bool) -> Result<(), Self::Error>;
    /// From now on things can go and come.
    fn open(&mut self) -> Result<(), Self::Error>;
    /// Leaves the registers as when it was turned on.
    fn reset(&mut self, kind: Kind) -> Result<(), Self::Error>;
    /// Has the chip start again only what controls its port.
    fn reset_port(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// How much fits in a packet of its port. Only the RT73 needs it, and the next ones.
    fn packet(&self) -> usize {
        512
    }
    /// What its port is told before the registers of those without a program.
    fn begin(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Its program does not have to put it to sleep.
    fn stay_awake(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    /// How its lights have to be.
    fn light(&mut self, _lights: u16) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Nothing more is going to come.
    fn stop_hearing(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Sends something, from the queue of voice, which is 0, to that of the background, which is 3.
    fn send(&mut self, queue: u8, before: &[u8], frame: &[u8]) -> Result<(), Self::Error>;
    /// What is sent next goes with this mark, to know later what became of it.
    fn mark(&mut self, _mark: u16) {}
    /// What became of something that went with a mark. Only some say it here.
    fn became(&mut self) -> Result<Option<Became>, Self::Error> {
        Ok(None)
    }
    /// The next thing that has arrived, as it comes by USB.
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Waits for so many microseconds, at least.
    fn pause(&mut self, microseconds: u32) -> Result<(), Self::Error>;

    /// Clears some of the bits of a register and sets others.
    fn change(&mut self, register: u16, cleared: u32, set: u32) -> Result<(), Self::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
    }

    /// Writes a number in the part of a register that the mask says.
    fn put(&mut self, register: u16, mask: u32, number: u32) -> Result<(), Self::Error> {
        self.change(register, mask, number << mask.trailing_zeros() & mask)
    }

    /// Waits until some of its bits have that value, and returns the whole of it.
    fn until(
        &mut self,
        register: u16,
        mask: u32,
        value: u32,
        milliseconds: u64,
    ) -> Result<u32, Self::Error> {
        let start = self.now();
        loop {
            // It is looked at once more after the time has run out.
            let waited = self.now().saturating_sub(start);
            let read = self.read(register)?;
            if read & mask == value {
                return Ok(read);
            }
            if waited >= milliseconds {
                return Err(Failure::Silent);
            }
            self.rest(waited);
        }
    }
}
