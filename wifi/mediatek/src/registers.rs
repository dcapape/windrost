//! The registers of the chip, which are read and written through the control endpoint.

use crate::chip::Chip;
use crate::{Bus, Failure, Result};

/// How long it can take to change one, in general.
pub const SOON: u64 = 1000;

impl<B: Bus> Chip<B> {
    /// Some are not answered the first time.
    fn request(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, B::Error> {
        const TRIES: u32 = 10;
        let mut tries = 1;
        loop {
            match self.bus.control(request, data) {
                Ok(size) => return Ok(size),
                Err(_) if tries < TRIES => tries += 1,
                Err(error) => return Err(error.into()),
            }
            self.bus.sleep(5);
        }
    }

    fn ask_register(&mut self, how: [u8; 2], register: u32) -> Result<u32, B::Error> {
        let ([kind, request], [a, b, c, d]) = (how, register.to_le_bytes());
        let mut value = [0; 4];
        match self.request([kind, request, c, d, a, b, 4, 0], &mut value)? {
            4 => Ok(u32::from_le_bytes(value)),
            _ => Err(Failure::Nonsense),
        }
    }

    fn tell_register(&mut self, how: [u8; 2], register: u32, value: u32) -> Result<(), B::Error> {
        let ([kind, request], [a, b, c, d]) = (how, register.to_le_bytes());
        let mut value = value.to_le_bytes();
        self.request([kind, request, c, d, a, b, 4, 0], &mut value)?;
        Ok(())
    }

    pub fn read(&mut self, register: u32) -> Result<u32, B::Error> {
        self.ask_register([0xC0, 0x63], register)
    }

    pub fn write(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        self.tell_register([0x40, 0x66], register, value)
    }

    /// Reads one of those of its USB side, which answer even if the rest does not.
    pub fn peek(&mut self, register: u32) -> Result<u32, B::Error> {
        self.ask_register([0xDE, 0x01], register)
    }

    pub fn poke(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        self.tell_register([0x5E, 0x02], register, value)
    }

    /// Clears some of its bits and sets others.
    pub fn change(&mut self, register: u32, cleared: u32, set: u32) -> Result<(), B::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
    }

    /// Turns it on, which is not a register but a request of its own.
    pub fn give_power(&mut self) -> Result<(), B::Error> {
        self.request([0x40, 0x04, 0, 0, 1, 0, 0, 0], &mut [])?;
        Ok(())
    }

    /// Waits until some of its bits have that value.
    pub fn until(
        &mut self,
        register: u32,
        mask: u32,
        value: u32,
        milliseconds: u64,
    ) -> Result<(), B::Error> {
        let start = self.bus.now();
        loop {
            // It is looked at once more after the time has run out.
            let waited = self.bus.now().saturating_sub(start);
            if self.read(register)? & mask == value {
                return Ok(());
            }
            if waited >= milliseconds {
                return Err(Failure::Silent);
            }
            self.bus.rest(waited);
        }
    }
}
