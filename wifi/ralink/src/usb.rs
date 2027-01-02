//! The chips through USB. Their registers are read and written with requests to the control endpoint,
//! and the frames go through endpoints of their own: one that comes in, and up to six that go out.

use crate::link::{INSIDE, Link, Way};
use crate::model::{Kind, Model};
use crate::{Failure, Result, adapters};
use alloc::vec::Vec;
use wifi_card::Clock;
use wifi_card::ends::{self, Ends, Setting};

/// How many endpoints they can have to send. To receive they only use the first one.
pub const OUTPUTS: core::ops::RangeInclusive<usize> = 1..=6;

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
    /// says them. If there is no room, it waits for it.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived.
    fn receive(&mut self) -> core::result::Result<Option<Vec<u8>>, Self::Error>;
}

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
pub fn ends(one: &Setting) -> Option<Ends> {
    let ends = Ends::of(one, ends::Way::Bulk);
    let (inputs, outputs) = ends.counts();
    (inputs == 1 && OUTPUTS.contains(&outputs)).then_some(ends)
}

/// Which one an adapter with that maker and product is. One of them was made with two chips, and which
/// one it has is only known when it is identified.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    let own = (vendor, product);
    let is_in = |all: &[(u16, u16)]| all.binary_search(&own).is_ok();
    if is_in(&adapters::RT2800) {
        return Some(Model::Rt2870);
    }
    if is_in(&adapters::RT73) {
        return Some(Model::Rt73);
    }
    is_in(&adapters::RT2500).then_some(Model::Rt2570)
}

mod order {
    pub const MODE: u8 = 1;
    /// Only one register, whose value goes in the request itself.
    pub const WRITE_ONE: u8 = 2;
    pub const WRITE: u8 = 6;
    pub const READ: u8 = 7;
    pub const READ_INSIDE: u8 = 9;
    pub const LIGHTS: u8 = 10;
    pub const HEARS: u8 = 12;
}

mod mode {
    pub const RESET: u16 = 1;
    pub const TEST: u16 = 4;
    pub const PROGRAM: u16 = 8;
    pub const AWAKE: u16 = 9;
    /// To ask whether it starts on its own.
    pub const STARTS_ALONE: u16 = 0x11;
}

/// How much goes in each request.
const EACH: usize = 64;

pub struct Usb<B> {
    bus: B,
    /// How many bytes each register has, and how much is written inside.
    each: usize,
    inside: usize,
}

impl<B: Bus> Usb<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            each: 4,
            inside: INSIDE,
        }
    }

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
            self.sleep(5);
        }
    }

    fn tell(&mut self, order: u8, value: u16, at: u16, data: &[u8]) -> Result<(), B::Error> {
        let ([a, b], [c, d]) = (value.to_le_bytes(), at.to_le_bytes());
        let [low, high] = (data.len() as u16).to_le_bytes();
        let mut own = [0; EACH];
        let Some(own) = own.get_mut(..data.len()) else {
            return Err(Failure::Nonsense);
        };
        own.copy_from_slice(data);
        self.request([0x40, order, a, b, c, d, low, high], own)?;
        Ok(())
    }

    fn ask(&mut self, order: u8, value: u16, at: u16, data: &mut [u8]) -> Result<(), B::Error> {
        let ([a, b], [c, d]) = (value.to_le_bytes(), at.to_le_bytes());
        let [low, high] = (data.len() as u16).to_le_bytes();
        let size = self.request([0xC0, order, a, b, c, d, low, high], data)?;
        if size == data.len() {
            Ok(())
        } else {
            Err(Failure::Nonsense)
        }
    }
}

impl<B: Bus> Link for Usb<B> {
    type Error = B::Error;
    const WAY: Way = Way::Usb;

    fn know(&mut self, model: Model) {
        (self.each, self.inside) = match model {
            Model::Rt2570 => (2, 110),
            Model::Rt73 => (4, crate::rt73::fuse::SIZE),
            _ => (4, INSIDE),
        };
    }

    fn read(&mut self, register: u16) -> Result<u32, B::Error> {
        let mut value = [0; 4];
        let each = self.each;
        self.ask(order::READ, 0, register, &mut value[..each])?;
        Ok(u32::from_le_bytes(value))
    }

    fn write(&mut self, register: u16, value: u32) -> Result<(), B::Error> {
        let each = self.each;
        self.tell(order::WRITE, 0, register, &value.to_le_bytes()[..each])
    }

    fn write_many(&mut self, register: u16, data: &[u8]) -> Result<(), B::Error> {
        for (at, part) in (register..).step_by(EACH).zip(data.chunks(EACH)) {
            self.tell(order::WRITE, 0, at, part)?;
        }
        Ok(())
    }

    fn read_inside(&mut self, _: Option<Kind>) -> Result<[u8; INSIDE], B::Error> {
        // What does not exist is as if nothing was written.
        let mut all = [0xFF; INSIDE];
        let size = self.inside;
        for (at, part) in (0..).step_by(EACH).zip(all[..size].chunks_mut(EACH)) {
            self.ask(order::READ_INSIDE, 0, at, part)?;
        }
        Ok(all)
    }

    fn restart(&mut self) -> Result<(), B::Error> {
        // What it had to say belongs to before.
        const MOST: usize = 1024;
        for _ in 0..MOST {
            if self.bus.receive()?.is_none() {
                break;
            }
        }
        Ok(())
    }

    fn load(&mut self, code: &[u8], is_rt73: bool) -> Result<(), B::Error> {
        const PLACE: u16 = 0x3000;
        const PLACE_73: u16 = 0x800;
        const MAIL: u16 = 0x7010;
        const MAIL_NUMBERS: u16 = 0x7014;
        const MAIL_ANSWERS: u16 = 0x701C;
        if is_rt73 {
            self.write_many(PLACE_73, code)?;
            return self.tell(order::MODE, mode::PROGRAM, 0, &[]);
        }
        let mut how = [0; 4];
        self.ask(order::MODE, mode::STARTS_ALONE, 0, &mut how)?;
        // Some have their program inside.
        if how[0] & 0b11 != 2 {
            self.write_many(PLACE, code)?;
        }
        self.write(MAIL_NUMBERS, !0)?;
        self.write(MAIL_ANSWERS, !0)?;
        self.tell(order::MODE, mode::PROGRAM, 0, &[])?;
        self.sleep(10);
        self.write(MAIL, 0)
    }

    fn open(&mut self) -> Result<(), B::Error> {
        const HOW: u16 = 0x2A0;
        const RECEIVES: u32 = 1 << 22;
        const SENDS: u32 = 1 << 23;
        /// Frames come one by one, so the limits of those that would come together do not matter.
        const TIME: u32 = 128;
        const LIMIT: u32 = (128 * 2432 / 1024 - 3) & 0xFF;
        self.write(HOW, SENDS | RECEIVES | LIMIT << 8 | TIME)
    }

    fn reset(&mut self, _: Kind) -> Result<(), B::Error> {
        const MEMORY: u16 = 0x400;
        const WAITS: u32 = 1 << 13;
        const WORKS: u16 = 0x1004;
        const RESETS: u32 = 0b11;
        self.change(MEMORY, WAITS, 0)?;
        self.write(WORKS, RESETS)?;
        self.reset_port()?;
        self.write(WORKS, 0)
    }

    fn reset_port(&mut self) -> Result<(), B::Error> {
        self.tell(order::MODE, mode::RESET, 0, &[])
    }

    fn packet(&self) -> usize {
        self.bus.packet()
    }

    fn begin(&mut self) -> Result<(), B::Error> {
        self.tell(order::MODE, mode::TEST, 1, &[])?;
        self.tell(order::WRITE_ONE, 0xF0, 0x308, &[])
    }

    fn stay_awake(&mut self) -> Result<(), B::Error> {
        self.tell(order::MODE, mode::AWAKE, 0, &[])
    }

    fn light(&mut self, lights: u16) -> Result<(), B::Error> {
        self.tell(order::LIGHTS, lights, 0, &[])
    }

    fn stop_hearing(&mut self) -> Result<(), B::Error> {
        self.tell(order::HEARS, 0, 0, &[])
    }

    fn send(&mut self, queue: u8, before: &[u8], frame: &[u8]) -> Result<(), B::Error> {
        let output = usize::from(queue).min(self.bus.outputs().saturating_sub(1));
        let whole = [before, frame].concat();
        Ok(self.bus.send(output, &whole)?)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, B::Error> {
        Ok(self.bus.receive()?)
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

impl<B: Bus> Clock for Usb<B> {
    fn now(&self) -> u64 {
        self.bus.now()
    }

    fn rest(&mut self, waited: u64) {
        self.bus.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.bus.sleep(milliseconds);
    }
}
