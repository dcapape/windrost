//! The TAS2563 amplifiers of Texas Instruments, which some laptops have between the sound card and
//! their loudspeakers. They play what the card sends them on their own, without any program, but they
//! start turned off.
//!
//! Their maker protects the loudspeakers with a program for each laptop, which is not free. Without it,
//! they are used at nearly the lowest of their levels.

use crate::Error;
use crate::panel::Bus;

// Their registers, in the first page of the first book.
const PAGE: u8 = 0x00;
const RESET: u8 = 0x01;
const POWER: u8 = 0x02;
const LEVEL: u8 = 0x03;
const HAPPENED: u8 = 0x24;
const INTERRUPTS: u8 = 0x30;
const BOOK: u8 = 0x7F;

/// What `POWER` and `LEVEL` have after a reset: off, without measuring the loudspeaker, and at 16 dBV.
const AT_FIRST: [u8; 2] = [0x0E, 0x20];
const MODE: u8 = 0b11;
const ON: u8 = 0;
const OFF: u8 = 2;
/// 8.5 dBV: 3.8 V at the peak of the loudest sound, less than two watts in 4 ohms.
const QUIET: u8 = 1 << 1;
const FORGET: u8 = 1 << 2;

const TOO_HOT: u8 = 1 << 0;
const TOO_MUCH_CURRENT: u8 = 1 << 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Heat,
    Current,
}

/// One that is known to be there, and at the level that is wanted.
#[derive(Clone, Copy, Debug)]
pub struct Amplifier(u8);

impl Amplifier {
    /// Leaves it ready and turned off. Another system may have left its own program in it: it is reset.
    pub fn start(bus: &mut impl Bus, address: u8) -> Result<Self, Error> {
        let one = Self(address);
        // The page goes first, because the book is in the first one of each book.
        for (register, value) in [(PAGE, 0), (BOOK, 0), (PAGE, 0), (RESET, 1)] {
            one.write(bus, register, value)?;
        }
        // It asks for a tenth of a millisecond.
        bus.pause(2);
        let found = [one.read(bus, POWER)?, one.read(bus, LEVEL)?];
        if found != AT_FIRST {
            return Err(Error::NotTheAmplifier(found));
        }
        one.write(bus, LEVEL, QUIET)?;
        match one.read(bus, LEVEL)? {
            QUIET => Ok(one),
            _ => Err(Error::Strange),
        }
    }

    /// If the sound stops arriving it turns itself off, and it comes back with it.
    pub fn turn_on(self, bus: &mut impl Bus) -> Result<(), Error> {
        let rest = self.read(bus, INTERRUPTS)?;
        self.write(bus, INTERRUPTS, rest | FORGET)?;
        self.set_mode(bus, ON)
    }

    pub fn turn_off(self, bus: &mut impl Bus) -> Result<(), Error> {
        self.set_mode(bus, OFF)
    }

    fn set_mode(self, bus: &mut impl Bus, mode: u8) -> Result<(), Error> {
        self.write(bus, POWER, AT_FIRST[0] & !MODE | mode)
    }

    /// What has made it turn itself off since `turn_on`, if anything has.
    pub fn fault(self, bus: &mut impl Bus) -> Result<Option<Fault>, Error> {
        let happened = self.read(bus, HAPPENED)?;
        Ok(match happened {
            _ if happened & TOO_HOT != 0 => Some(Fault::Heat),
            _ if happened & TOO_MUCH_CURRENT != 0 => Some(Fault::Current),
            _ => None,
        })
    }

    fn write(self, bus: &mut impl Bus, register: u8, value: u8) -> Result<(), Error> {
        bus.exchange(self.0, &[register, value], &mut [])
    }

    fn read(self, bus: &mut impl Bus, register: u8) -> Result<u8, Error> {
        let mut value = [0];
        bus.exchange(self.0, &[register], &mut value)?;
        Ok(value[0])
    }
}
