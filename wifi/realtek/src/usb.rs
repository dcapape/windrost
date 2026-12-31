//! The chip through USB. Its registers are read and written with requests to the control endpoint, and
//! the rest goes through several endpoints of its own.

use crate::link::{BEFORE, Link, Queue, Way};
use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

/// How many endpoints it can have to send. To receive it only has one.
pub const OUTPUTS: core::ops::RangeInclusive<usize> = 2..=4;

/// How the adapter is reached.
pub trait Bus: Clock {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// How many outputs it has.
    fn outputs(&self) -> usize;
    /// How much fits in a packet of one of its outputs, which depends on how fast the port goes.
    fn packet(&self) -> usize;
    /// Sends something through one of the outputs, which are numbered in the order in which the card
    /// says them. If there is no room, it waits for it. With nothing, it sends an empty packet.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived.
    fn receive(&mut self) -> core::result::Result<Option<Vec<u8>>, Self::Error>;
}

/// Which one an adapter with that maker and product is. They do not say it in any other way: their
/// class is that of each manufacturer.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const RTL8821C: [(u16, u16); 15] = [
        (0x0BDA, 0x2006),
        (0x0BDA, 0x8731),
        (0x0BDA, 0x8811),
        (0x0BDA, 0xB820),
        (0x0BDA, 0xB82B),
        (0x0BDA, 0xC80C),
        (0x0BDA, 0xC811),
        (0x0BDA, 0xC820),
        (0x0BDA, 0xC821),
        (0x0BDA, 0xC82A),
        (0x0BDA, 0xC82B),
        (0x2001, 0x331D),
        (0x7392, 0xC811),
        (0x7392, 0xD811),
        (0x2C4E, 0x0105),
    ];
    const RTL8822B: [(u16, u16); 36] = [
        (0x0BDA, 0xB812),
        (0x0BDA, 0xB82C),
        (0x0BDA, 0x2102),
        (0x0BDA, 0xB81A),
        (0x7392, 0xB822),
        (0x7392, 0xC822),
        (0x7392, 0xD822),
        (0x7392, 0xE822),
        (0x7392, 0xF822),
        (0x0B05, 0x1841),
        (0x0B05, 0x184C),
        (0x0B05, 0x19AA),
        (0x0B05, 0x1870),
        (0x0B05, 0x1874),
        (0x2001, 0x331E),
        (0x2001, 0x331C),
        (0x2001, 0x331F),
        (0x2001, 0x3322),
        (0x13B1, 0x0043),
        (0x13B1, 0x0045),
        (0x2357, 0x012D),
        (0x2357, 0x0138),
        (0x2357, 0x0115),
        (0x2357, 0x012E),
        (0x2357, 0x0116),
        (0x2357, 0x0117),
        (0x0846, 0x9055),
        (0x0E66, 0x0025),
        (0x04CA, 0x8602),
        (0x20F4, 0x808A),
        (0x20F4, 0x805A),
        (0x056E, 0x4011),
        (0x2C4E, 0x0107),
        (0x2C4E, 0x010A),
        (0x0411, 0x03D1),
        (0x0411, 0x03D0),
    ];
    let own = (vendor, product);
    if RTL8821C.contains(&own) {
        Some(Model::Rtl8821c)
    } else {
        RTL8822B.contains(&own).then_some(Model::Rtl8822b)
    }
}

pub struct Usb<B>(B);

impl<B: Bus> Usb<B> {
    pub fn new(bus: B) -> Self {
        Self(bus)
    }

    /// Some are not answered the first time.
    fn request(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, B::Error> {
        const TRIES: u32 = 10;
        let mut tries = 1;
        loop {
            match self.0.control(request, data) {
                Ok(size) => return Ok(size),
                Err(_) if tries < TRIES => tries += 1,
                Err(error) => return Err(error.into()),
            }
            self.sleep(5);
        }
    }

    fn tell(&mut self, register: u16, value: &mut [u8]) -> Result<(), B::Error> {
        let [low, high] = register.to_le_bytes();
        let size = value.len() as u8;
        self.request([0x40, 0x05, low, high, 0, 0, size, 0], value)?;
        Ok(())
    }

    /// Those that always have power need something else written after them, or what is written later
    /// to the others may be lost.
    fn finish(&mut self, register: u16, first: u8) -> Result<(), B::Error> {
        const AFTER: u16 = 0x4E0;
        match register {
            0..=0xFF | 0x1000..=0x10FF => self.tell(AFTER, &mut [first]),
            _ => Ok(()),
        }
    }

    fn ask_register<const N: usize>(&mut self, register: u16) -> Result<[u8; N], B::Error> {
        let ([low, high], mut value) = (register.to_le_bytes(), [0; N]);
        let request = [0xC0, 0x05, low, high, 0, 0, N as u8, 0];
        if self.request(request, &mut value)? != N {
            return Err(Failure::Nonsense);
        }
        self.finish(register, value[0])?;
        Ok(value)
    }

    fn tell_register<const N: usize>(
        &mut self,
        register: u16,
        mut value: [u8; N],
    ) -> Result<(), B::Error> {
        let first = value[0];
        self.tell(register, &mut value)?;
        self.finish(register, first)
    }

    /// Through which of its outputs each thing goes. It has to be the same as what the chip is told
    /// in `mac.rs`.
    fn output(&self, queue: Queue) -> usize {
        const HIGH: usize = 0;
        const NORMAL: usize = 1;
        const LOW: usize = 2;
        const EXTRA: usize = 3;
        match (queue, self.0.outputs()) {
            (Queue::Memory | Queue::Orders, _) => HIGH,
            (Queue::Voice | Queue::Video, _) => NORMAL,
            (Queue::Usual, 2) => NORMAL,
            (Queue::Background, 2) => HIGH,
            (Queue::Usual | Queue::Background, _) => LOW,
            (Queue::Management, 4) => EXTRA,
            (Queue::Management, _) => HIGH,
        }
    }
}

impl<B: Bus> Link for Usb<B> {
    type Error = B::Error;
    const WAY: Way = Way::Usb;

    fn read_byte(&mut self, register: u16) -> Result<u8, B::Error> {
        self.ask_register(register).map(u8::from_le_bytes)
    }

    fn read_half(&mut self, register: u16) -> Result<u16, B::Error> {
        self.ask_register(register).map(u16::from_le_bytes)
    }

    fn read(&mut self, register: u16) -> Result<u32, B::Error> {
        self.ask_register(register).map(u32::from_le_bytes)
    }

    fn write_byte(&mut self, register: u16, value: u8) -> Result<(), B::Error> {
        self.tell_register(register, [value])
    }

    fn write_half(&mut self, register: u16, value: u16) -> Result<(), B::Error> {
        self.tell_register(register, value.to_le_bytes())
    }

    fn write(&mut self, register: u16, value: u32) -> Result<(), B::Error> {
        self.tell_register(register, value.to_le_bytes())
    }

    fn outputs(&self) -> usize {
        self.0.outputs()
    }

    fn restart(&mut self) -> Result<(), B::Error> {
        // What it had to say belongs to before.
        while self.0.receive()?.is_some() {}
        Ok(())
    }

    fn adjust(&mut self, model: Model, cut: u8) -> Result<(), B::Error> {
        const D: u8 = 3;
        if model == Model::Rtl8822b && cut == D {
            self.adjust_part(0x01, 0xA841)?;
        }
        Ok(())
    }

    fn open(&mut self) -> Result<(), B::Error> {
        const HOW: u16 = 0x290;
        const IN_BURSTS: u8 = 0b11 << 2 | 1 << 1;
        const SENDING: u16 = 0x20C;
        const DROPS_THE_WRONG: u16 = 1 << 9;
        const QUEUES: u16 = 0x10C;
        const TOGETHER: u8 = 1 << 2;
        const LIMITS: u16 = 0x280;
        /// Each frame comes on its own as soon as it arrives.
        const ONE_BY_ONE: u16 = 1 << 8;
        let size = match self.0.packet() {
            1024 => 0,
            512 => 1,
            _ => 2,
        };
        self.write_byte(HOW, IN_BURSTS | size << 4)?;
        self.change_half(SENDING, 0, DROPS_THE_WRONG)?;
        self.change_byte(QUEUES, 0, TOGETHER)?;
        self.change_byte(LIMITS + 3, 1 << 7, 0)?;
        self.write_half(LIMITS, ONE_BY_ONE)
    }

    fn send(&mut self, queue: Queue, before: &[u8; BEFORE], data: &[u8]) -> Result<(), B::Error> {
        let mut whole = Vec::with_capacity(BEFORE + data.len());
        whole.extend(before);
        whole.extend(data);
        let output = self.output(queue);
        self.0.send(output, &whole)?;
        if whole.len().is_multiple_of(self.0.packet()) {
            // Otherwise it would not know that it has ended.
            self.0.send(output, &[])?;
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, B::Error> {
        Ok(self.0.receive()?)
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), B::Error> {
        // Any request already lasts longer than the short ones.
        const SHORT: u32 = 100;
        if microseconds > SHORT {
            self.sleep(u64::from(microseconds.div_ceil(1000)));
        }
        Ok(())
    }
}

impl<B: Bus> Usb<B> {
    /// Writes one of the adjustments of its USB 3 part.
    fn adjust_part(&mut self, at: u8, value: u16) -> Result<(), B::Error> {
        const PLACE: u16 = 0xFF0C;
        const VALUE: u16 = 0xFF0D;
        const WRITES: u8 = 1 << 7;
        let [low, high] = value.to_le_bytes();
        self.write_byte(VALUE, low)?;
        self.write_byte(VALUE + 1, high)?;
        self.write_byte(PLACE, at | WRITES)
    }
}

impl<B: Bus> Clock for Usb<B> {
    fn now(&self) -> u64 {
        self.0.now()
    }

    fn rest(&mut self, waited: u64) {
        self.0.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.sleep(milliseconds);
    }
}
