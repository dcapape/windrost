//! The chips through USB. Their registers are read and written with requests to the control endpoint.
//! The frames and the orders go through endpoints of their own: two that come in, one for the frames
//! and another one for the answers of its program, and six that go out, the first one for the orders.

use crate::firmware::{self, Program};
use crate::link::{Answer, CONFIG, INSIDE, Link, Order, Way};
use crate::{Failure, Model, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi_card::Clock;
use wifi_card::ends::{self, Ends, Setting};

/// How many endpoints there have to be, at least.
pub const INPUTS: usize = 2;
pub const OUTPUTS: usize = 5;
/// The longest that arrives at once.
pub const RECEIVED: usize = 4096;

/// How the adapter is reached.
pub trait Bus: Clock {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// Sends something through one of the bulk outputs, which are numbered from 0 in the order in which
    /// the card says them. If there is no room, it waits for it.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived, and through which one of the bulk inputs, which are numbered in
    /// the same way.
    fn receive(&mut self) -> core::result::Result<Option<(usize, Vec<u8>)>, Self::Error>;
}

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
pub fn ends(one: &Setting) -> Option<Ends> {
    Ends::of(one, ends::Way::Bulk).first(INPUTS, OUTPUTS)
}

/// Which one an adapter with that maker and product is.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const ALL: [(u16, u16); 16] = [
        // Xbox One, of Microsoft.
        (0x045E, 0x02E6),
        (0x045E, 0x02FE),
        (0x0471, 0x2126),
        (0x0471, 0x7600),
        // Elecom WDC-867SU3S.
        (0x056E, 0x400A),
        // FRITZ!WLAN Stick AC 860.
        (0x057C, 0x8503),
        // Netgear WNDA3100v3 and A6210.
        (0x0846, 0x9014),
        (0x0846, 0x9053),
        // Asus USB-AC55, USB-N53 and USB-AC54.
        (0x0B05, 0x17EB),
        (0x0B05, 0x180B),
        (0x0B05, 0x1833),
        (0x0E8D, 0x7612),
        (0x0E8D, 0x7632),
        // TP-Link TL-WDN6200.
        (0x2357, 0x0137),
        (0x2C4E, 0x0103),
        // Edimax EW-7722UAC.
        (0x7392, 0xB711),
    ];
    match (vendor, product) {
        (0x0E8D, 0x7610) | (0x148F, 0x7610 | 0x761A) => Some(Model::Mt76x0),
        both if ALL.binary_search(&both).is_ok() => Some(Model::Mt76x2),
        _ => None,
    }
}

/// Whether an adapter with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    find(vendor, product).is_some()
}

mod request {
    pub const MODE: u8 = 0x01;
    pub const WRITE_MANY: u8 = 0x06;
    pub const READ: u8 = 0x07;
    pub const READ_INSIDE: u8 = 0x09;
    pub const WRITE_HALF: u8 = 0x42;
    pub const WRITE_CONFIG: u8 = 0x46;
    pub const READ_CONFIG: u8 = 0x47;
}

mod mode {
    pub const RESET: u16 = 0x01;
    pub const PROGRAM: u16 = 0x12;
}

mod how {
    pub const WRITES: u8 = 0x40;
    pub const READS: u8 = 0xC0;
    /// It is not for the chip, but for what gives it its program.
    pub const TELLS_LOADER: u8 = 0x20;
}

/// How much goes in each request.
const EACH: usize = 64;

/// The first output is for the orders, and the frames begin at the next one.
const ORDERS: usize = 0;
/// The input of the answers. That of the frames is the one before.
const ANSWERS: usize = 1;

pub struct Usb<B> {
    bus: B,
    /// What has arrived while something else was waited for.
    frames: VecDeque<Vec<u8>>,
    answers: VecDeque<Answer>,
}

impl<B: Bus> Usb<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            frames: VecDeque::new(),
            answers: VecDeque::new(),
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

    fn tell(&mut self, [how, order]: [u8; 2], at: u32, data: &[u8]) -> Result<(), B::Error> {
        let [a, b, c, d] = at.to_le_bytes();
        let [low, high] = (data.len() as u16).to_le_bytes();
        let mut own = [0; EACH];
        let Some(own) = own.get_mut(..data.len()) else {
            return Err(Failure::Nonsense);
        };
        own.copy_from_slice(data);
        self.request([how, order, c, d, a, b, low, high], own)?;
        Ok(())
    }

    fn ask(&mut self, order: u8, at: u32) -> Result<u32, B::Error> {
        let [a, b, c, d] = at.to_le_bytes();
        let mut value = [0; 4];
        let size = self.request([how::READS, order, c, d, a, b, 4, 0], &mut value)?;
        if size != value.len() {
            return Err(Failure::Nonsense);
        }
        Ok(u32::from_le_bytes(value))
    }

    fn set_mode(&mut self, how: u8, mode: u16, data: &[u8]) -> Result<(), B::Error> {
        self.tell([how, request::MODE], u32::from(mode) << 16, data)
    }

    /// Two halves, each one on its own and without anything more than the request.
    fn write_halves(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        for (at, half) in [(register, value & 0xFFFF), (register + 2, value >> 16)] {
            self.tell([how::WRITES, request::WRITE_HALF], half << 16 | at, &[])?;
        }
        Ok(())
    }

    /// What has to be so for a program to come in through the output of the orders.
    fn prepare_loading(&mut self) -> Result<(), B::Error> {
        self.write(0x800, 1)?;
        self.write(0x9A0, 0x40_0230)?;
        self.write(0x9A4, 1)?;
        self.write(0x9C4, 0x44)?;
        self.write(0xA6C, 0b11)
    }

    fn open_port(&mut self) -> Result<(), B::Error> {
        const WAITS: u32 = 0x20;
        self.write(PORT, SENDS | RECEIVES | WAITS)
    }

    fn reset(&mut self) -> Result<(), B::Error> {
        self.set_mode(how::WRITES, mode::RESET, &[])?;
        self.sleep(5);
        Ok(())
    }

    /// Puts something in the memory of its program, in pieces.
    fn load(&mut self, place: u32, data: &[u8], most: usize) -> Result<(), B::Error> {
        const PLACE: u32 = 0x230;
        const SIZE: u32 = 0x234;
        const COUNT: u32 = 0x9A8;
        const IS_ORDER: u32 = 1 << 30;
        const PORT: u32 = 2 << 27;
        /// What goes before and after each piece.
        const AROUND: usize = 8;
        let each = most - AROUND;
        for (at, piece) in (place..).step_by(each).zip(data.chunks(each)) {
            let size = piece.len().next_multiple_of(4);
            let mut whole = Vec::with_capacity(size + AROUND);
            whole.extend((IS_ORDER | PORT | piece.len() as u32).to_le_bytes());
            whole.extend(piece);
            whole.resize(size + AROUND, 0);
            self.write_halves(PLACE, at)?;
            self.write_halves(SIZE, (size as u32) << 16)?;
            self.bus.send(ORDERS, &whole)?;
            let count = self.read(COUNT)?;
            self.write(COUNT, count.wrapping_add(1))?;
            self.sleep(5);
        }
        Ok(())
    }

    /// Takes the next thing that has arrived to its place. False if there is nothing.
    fn sort(&mut self) -> Result<bool, B::Error> {
        /// If nobody asks for them, the oldest ones are lost.
        const MOST: usize = 512;
        let Some((input, data)) = self.bus.receive()? else {
            return Ok(false);
        };
        if input != ANSWERS {
            self.frames.push_back(data);
            if self.frames.len() > MOST {
                self.frames.pop_front();
            }
        } else if let Some((about, data)) = data.split_first_chunk() {
            self.answers.push_back(Answer {
                about: u32::from_le_bytes(*about),
                data: data.into(),
            });
            if self.answers.len() > MOST {
                self.answers.pop_front();
            }
        }
        Ok(true)
    }
}

/// How things go and come through the port.
const PORT: u32 = CONFIG | 0x9018;
const SENDS: u32 = 1 << 23;
const RECEIVES: u32 = 1 << 22;

impl<B: Bus> Link for Usb<B> {
    type Error = B::Error;
    const WAY: Way = Way::Usb;

    fn read(&mut self, register: u32) -> Result<u32, B::Error> {
        match register & CONFIG {
            0 => self.ask(request::READ, register),
            _ => self.ask(request::READ_CONFIG, register & !CONFIG),
        }
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        let order = match register & CONFIG {
            0 => request::WRITE_MANY,
            _ => request::WRITE_CONFIG,
        };
        let register = register & !CONFIG;
        self.tell([how::WRITES, order], register, &value.to_le_bytes())
    }

    fn write_many(&mut self, register: u32, data: &[u8]) -> Result<(), B::Error> {
        for (at, part) in (register..).step_by(EACH).zip(data.chunks(EACH)) {
            self.tell([how::WRITES, request::WRITE_MANY], at, part)?;
        }
        Ok(())
    }

    fn read_inside(&mut self) -> Result<[u8; INSIDE], B::Error> {
        let mut all = [0; INSIDE];
        for (at, four) in (0..).step_by(4).zip(all.as_chunks_mut().0) {
            *four = self.ask(request::READ_INSIDE, at)?.to_le_bytes();
        }
        Ok(all)
    }

    fn restart(&mut self) -> Result<(), B::Error> {
        // What it had to say belongs to before.
        const MOST: usize = 1024;
        for _ in 0..MOST {
            if !self.sort()? {
                break;
            }
        }
        self.frames.clear();
        self.answers.clear();
        Ok(())
    }

    fn put_patch(&mut self, patch: &[u8]) -> Result<(), B::Error> {
        const PLACE: u32 = 0x9_0000;
        const EACH: usize = 2048;
        const USE_IT: [u8; 11] = [0x6F, 0xFC, 8, 1, 0x20, 4, 0, 0, 0, 9, 0];
        const RESET: [u8; 8] = [0x6F, 0xFC, 5, 1, 7, 1, 0, 4];
        self.open_port()?;
        self.reset()?;
        self.prepare_loading()?;
        self.load(PLACE, patch, EACH)?;
        for order in [&USE_IT[..], &RESET] {
            self.set_mode(how::TELLS_LOADER, mode::PROGRAM, order)?;
        }
        self.sleep(20);
        Ok(())
    }

    fn put_program(&mut self, program: &Program, is_new: bool) -> Result<(), B::Error> {
        const CODE: u32 = 0x8_0000;
        const DATA: u32 = 0x11_0000;
        const EACH: usize = 0x3900;
        const WORKS: u32 = 0x730;
        self.reset()?;
        self.open_port()?;
        self.prepare_loading()?;
        self.load(CODE, program.code, EACH)?;
        let data = DATA + if is_new { 0x800 } else { 0 };
        self.load(data, program.data, EACH)?;
        self.set_mode(how::WRITES, mode::PROGRAM, &[])?;
        self.until(WORKS, 1, 1, 100)?;
        self.change(WORKS, 0, 1 << 1)?;
        self.write(0x800, 1)
    }

    fn put_single(&mut self, program: &Program, _is_shared: bool) -> Result<(), B::Error> {
        const CODE: u32 = 0x40;
        const DATA: u32 = 0x8_0000;
        const EACH: usize = 0x3900;
        const WORKS: u32 = 0x730;
        const DROPS_SENT: u32 = 1 << 16;
        self.write(PORT, SENDS | RECEIVES)?;
        self.write(0x1004, 0x2C)?;
        self.open_port()?;
        self.reset()?;
        self.prepare_loading()?;
        self.change(PORT, 0, DROPS_SENT)?;
        self.change(PORT, DROPS_SENT, 0)?;
        // What it does first goes with the request that starts it.
        let (first, code) = program
            .code
            .split_at(firmware::FIRST.min(program.code.len()));
        self.load(CODE, code, EACH)?;
        self.load(DATA, program.data, EACH)?;
        self.set_mode(how::WRITES, mode::PROGRAM, first)?;
        self.until(WORKS, 1, 1, 1000)?;
        self.write(0x800, 1)
    }

    fn open(&mut self) -> Result<(), B::Error> {
        const DROPS: u32 = 1 << 18;
        const JOINS: u32 = 1 << 21;
        self.change(PORT, JOINS, DROPS | SENDS | RECEIVES)
    }

    fn order(&mut self, order: &Order) -> Result<(), B::Error> {
        let mut whole = Vec::from(order.about().to_le_bytes());
        whole.extend(order.data);
        whole.resize(whole.len().next_multiple_of(4) + 4, 0);
        Ok(self.bus.send(ORDERS, &whole)?)
    }

    fn answer(&mut self) -> Result<Option<Answer>, B::Error> {
        const MOST: usize = 64;
        for _ in 0..MOST {
            if !self.answers.is_empty() || !self.sort()? {
                break;
            }
        }
        Ok(self.answers.pop_front())
    }

    fn send(&mut self, queue: u8, before: &[u8], frame: &[u8]) -> Result<(), B::Error> {
        const IS_FRAME: u32 = 1 << 19;
        /// It brings its own number of encryption, if it is encrypted.
        const HAS_NUMBER: u32 = 1 << 24;
        const USUAL: u32 = 2 << 25;
        let size = (before.len() + frame.len()).next_multiple_of(4);
        let mut whole = Vec::with_capacity(size + 8);
        whole.extend((size as u32 | IS_FRAME | HAS_NUMBER | USUAL).to_le_bytes());
        whole.extend(before);
        whole.extend(frame);
        whole.resize(size + 8, 0);
        let output = ORDERS + 1 + usize::from(queue & 0b11);
        Ok(self.bus.send(output, &whole)?)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, B::Error> {
        const MOST: usize = 64;
        for _ in 0..MOST {
            if !self.frames.is_empty() || !self.sort()? {
                break;
            }
        }
        let Some(mut packet) = self.frames.pop_front() else {
            return Ok(None);
        };
        // How long it is goes before, and what is said of how it came, after.
        const START: usize = 4;
        const END: usize = 4;
        let size = packet
            .first_chunk()
            .map_or(0, |two| u16::from_le_bytes(*two));
        let size = usize::from(size);
        if size == 0 || !size.is_multiple_of(4) || size + START + END > packet.len() {
            return Ok(Some(Vec::new()));
        }
        packet.truncate(START + size);
        packet.drain(..START);
        Ok(Some(packet))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_ones_they_are() {
        for (vendor, product) in [(0x045E, 0x02E6), (0x0E8D, 0x7612), (0x7392, 0xB711)] {
            assert!(is_one(vendor, product));
        }
        for (vendor, product) in [(0x0E8D, 0x7610), (0x148F, 0x7610), (0x148F, 0x761A)] {
            assert_eq!(find(vendor, product), Some(Model::Mt76x0));
        }
        // Of the newer ones, and those that share the chip with Bluetooth.
        for product in [0x7961, 0x7630, 0x7650] {
            assert!(!is_one(0x0E8D, product));
        }
    }
}
