//! How the chip is reached. Its registers are read and written with requests to the control endpoint.
//! The frames and the orders go through endpoints of their own: two that come in, one for the frames
//! and another one for the answers of its program, and six that go out, the first one for the orders.

use crate::firmware::Program;
use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi_card::Clock;
use wifi_card::ends::{Ends, Setting, Way};

/// How many bulk endpoints there have to be.
pub const INPUTS: usize = 2;
pub const OUTPUTS: usize = 6;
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
    Ends::of(one, Way::Bulk).first(INPUTS, OUTPUTS)
}

/// Whether an adapter with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const ALL: [(u16, u16); 13] = [
        // Asus USB-N10 v2.
        (0x0B05, 0x17D3),
        (0x0E8D, 0x760A),
        (0x0E8D, 0x760B),
        // AzureWave.
        (0x13D3, 0x3431),
        (0x13D3, 0x3434),
        // Those of Ralink, which is how most of them say who they are.
        (0x148F, 0x7601),
        (0x148F, 0x760A),
        (0x148F, 0x760B),
        (0x148F, 0x760C),
        (0x148F, 0x760D),
        // D-Link DWA-127 B1.
        (0x2001, 0x3D04),
        // Xiaomi.
        (0x2717, 0x4106),
        // Edimax EW-7711UAn v2.
        (0x7392, 0x7710),
    ];
    ALL.binary_search(&(vendor, product)).is_ok()
}

mod request {
    pub const MODE: u8 = 0x01;
    pub const WRITE_HALF: u8 = 0x02;
    pub const WRITE_MANY: u8 = 0x06;
    pub const READ: u8 = 0x07;
    pub const WRITE_CONFIG: u8 = 0x46;
    pub const READ_CONFIG: u8 = 0x47;
}

mod mode {
    pub const RESET: u16 = 0x01;
    pub const PROGRAM: u16 = 0x12;
}

/// How much goes in each request.
const EACH: usize = 64;

/// The outputs: the first one is for the orders and for what is not data, and those of each kind of
/// traffic begin at the next one.
const ORDERS: usize = 0;
const DATA: usize = 1;
/// The input of the answers. That of the frames is the one before.
const ANSWERS: usize = 1;

/// In which of the outputs a frame goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Queue {
    /// Those with which the networks are managed.
    Management,
    /// The usual traffic is 0, that of the background is 1, that of video is 2 and that of voice is 3.
    Data(u8),
}

/// An order for its program.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Order<'a> {
    pub number: u8,
    /// To recognise its answer, or 0 if it does not have one.
    pub turn: u8,
    /// Whole words.
    pub data: &'a [u8],
}

/// Its program is behind that port.
const PROGRAM: u32 = 2 << 27;

/// How things go and come through the port.
pub(crate) mod port {
    pub const PORT: u16 = 0x238;
    pub const SENDS: u32 = 1 << 23;
    pub const RECEIVES: u32 = 1 << 22;
    /// What is on its way is thrown away.
    pub const EMPTIES: u32 = 1 << 19 | 1 << 20 | 1 << 25;
    /// How long it waits for more to come together, and how much, if it was told to join them.
    pub const LIMITS: u32 = 2 << 8 | 128;
}
use port::{PORT, RECEIVES, SENDS};

pub(crate) struct Usb<B> {
    bus: B,
    /// What has arrived while something else was waited for.
    frames: VecDeque<Vec<u8>>,
    answers: VecDeque<u32>,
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
            self.bus.sleep(5);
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

    fn ask(&mut self, order: u8, at: u16) -> Result<u32, B::Error> {
        let [c, d] = at.to_le_bytes();
        let mut value = [0; 4];
        let size = self.request([0xC0, order, 0, 0, c, d, 4, 0], &mut value)?;
        if size != value.len() {
            return Err(Failure::Nonsense);
        }
        Ok(u32::from_le_bytes(value))
    }

    pub fn read(&mut self, register: u16) -> Result<u32, B::Error> {
        self.ask(request::READ, register)
    }

    /// In two halves, each one in its request.
    pub fn write(&mut self, register: u16, value: u32) -> Result<(), B::Error> {
        self.tell(request::WRITE_HALF, value as u16, register, &[])?;
        self.tell(request::WRITE_HALF, (value >> 16) as u16, register + 2, &[])
    }

    /// Writes one after another, from a register on. There have to be whole words.
    pub fn write_many(&mut self, register: u16, data: &[u8]) -> Result<(), B::Error> {
        /// OpenBSD does not write more than this at once either.
        const PART: usize = 16;
        for (at, part) in (register..).step_by(PART).zip(data.chunks(PART)) {
            self.tell(request::WRITE_MANY, 0, at, part)?;
        }
        Ok(())
    }

    /// The same word, so many times.
    pub fn fill(&mut self, register: u16, value: u32, count: u16) -> Result<(), B::Error> {
        let four = [value; 4].map(u32::to_le_bytes);
        for at in (register..).step_by(16).take(usize::from(count / 4)) {
            self.write_many(at, four.as_flattened())?;
        }
        Ok(())
    }

    /// Clears some of the bits of a register and sets others.
    pub fn change(&mut self, register: u16, cleared: u32, set: u32) -> Result<(), B::Error> {
        let value = self.read(register)?;
        self.write(register, value & !cleared | set)
    }

    /// Writes a number in the part of a register that the mask says.
    pub fn put(&mut self, register: u16, mask: u32, number: u32) -> Result<(), B::Error> {
        self.change(register, mask, number << mask.trailing_zeros() & mask)
    }

    /// Waits until those bits are clear, and returns the register.
    pub fn until_clear(
        &mut self,
        register: u16,
        mask: u32,
        milliseconds: u64,
    ) -> Result<u32, B::Error> {
        self.until(milliseconds, |own| {
            let value = own.read(register)?;
            Ok((value & mask == 0).then_some(value))
        })
    }

    fn until<T>(
        &mut self,
        milliseconds: u64,
        mut look: impl FnMut(&mut Self) -> Result<Option<T>, B::Error>,
    ) -> Result<T, B::Error> {
        let start = self.now();
        loop {
            // It is looked at once more after the time has run out.
            let waited = self.now().saturating_sub(start);
            if let Some(value) = look(self)? {
                return Ok(value);
            }
            if waited >= milliseconds {
                return Err(Failure::Silent);
            }
            self.rest(waited);
        }
    }

    /// What was going and coming no longer matters.
    pub fn restart(&mut self) -> Result<(), B::Error> {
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

    pub fn reset(&mut self) -> Result<(), B::Error> {
        self.tell(request::MODE, mode::RESET, 0, &[])?;
        self.bus.sleep(5);
        Ok(())
    }

    /// Where the next piece of its program goes. Once it works, it says it in the same place.
    const PLACE: u16 = 0x230;

    pub fn is_working(&mut self) -> Result<bool, B::Error> {
        Ok(self.ask(request::READ_CONFIG, Self::PLACE)? == 1)
    }

    /// Puts its program in and tells it to start.
    pub fn load(&mut self, program: &Program) -> Result<(), B::Error> {
        const GOES_ON: u16 = 0x800;
        const MOVES: u16 = 0x9C4;
        const COUNT: u16 = 0x9A8;
        const SIZE: u16 = 0x234;
        const PIECE: usize = 0x2000;
        for (register, value) in [
            (MOVES, 0),
            (GOES_ON, 0),
            (PORT, SENDS | RECEIVES),
            (GOES_ON, 1),
            (0x9A0, 0x40_0230),
            (0x9A4, 1),
            (COUNT, 1),
            (MOVES, 0x44),
            (0xA6C, 3),
        ] {
            self.write(register, value)?;
        }
        // The first part goes at the beginning, and it is given at the end.
        let start = program.first.len() as u32;
        for (at, piece) in (start..).step_by(PIECE).zip(program.rest.chunks(PIECE)) {
            let size = piece.len() as u32;
            self.tell(request::WRITE_CONFIG, 0, Self::PLACE, &at.to_le_bytes())?;
            self.tell(request::WRITE_CONFIG, 0, SIZE, &(size << 16).to_le_bytes())?;
            self.put_in(ORDERS, PROGRAM | size, [piece, &[]])?;
            let count = self.read(COUNT)?;
            self.write(COUNT, count.wrapping_add(1))?;
            self.bus.sleep(5);
        }
        self.tell(request::MODE, mode::PROGRAM, 0, program.first)?;
        self.bus.sleep(10);
        const PATIENCE: u64 = 5000;
        self.until(PATIENCE, |own| {
            let value = own.ask(request::READ_CONFIG, Self::PLACE)?;
            Ok((value & 1 != 0).then_some(()))
        })
    }

    /// Sends something in two parts, with what is said of it before, and what the chip wants after.
    fn put_in(&mut self, output: usize, about: u32, parts: [&[u8]; 2]) -> Result<(), B::Error> {
        const AROUND: usize = 8;
        let size = parts[0].len() + parts[1].len();
        let mut whole = Vec::with_capacity(size + AROUND);
        whole.extend(about.to_le_bytes());
        whole.extend(parts[0]);
        whole.extend(parts[1]);
        whole.resize(size.next_multiple_of(4) + AROUND, 0);
        Ok(self.bus.send(output, &whole)?)
    }

    pub fn order(&mut self, order: &Order) -> Result<(), B::Error> {
        const IS_ORDER: u32 = 1 << 30;
        let about = IS_ORDER
            | PROGRAM
            | u32::from(order.number & 0x7F) << 20
            | u32::from(order.turn & 0xF) << 16
            | order.data.len() as u32;
        self.put_in(ORDERS, about, [order.data, &[]])
    }

    /// What the next answer says of itself.
    pub fn answer(&mut self) -> Result<Option<u32>, B::Error> {
        const MOST: usize = 64;
        for _ in 0..MOST {
            if !self.answers.is_empty() || !self.sort()? {
                break;
            }
        }
        Ok(self.answers.pop_front())
    }

    pub fn send(&mut self, queue: Queue, before: &[u8], frame: &[u8]) -> Result<(), B::Error> {
        const IS_FRAME: u32 = 1 << 19;
        /// It brings its own number of encryption, if it is encrypted.
        const HAS_NUMBER: u32 = 1 << 24;
        const USUAL: u32 = 2 << 25;
        let size = (before.len() + frame.len()).next_multiple_of(4) as u32;
        let output = match queue {
            Queue::Management => ORDERS,
            Queue::Data(which) => DATA + usize::from(which & 0b11),
        };
        let about = size | IS_FRAME | HAS_NUMBER | USUAL;
        self.put_in(output, about, [before, frame])
    }

    /// The next frame that has arrived, with what the chip says of it before.
    pub fn receive(&mut self) -> Result<Option<Vec<u8>>, B::Error> {
        const MOST: usize = 64;
        for _ in 0..MOST {
            if !self.frames.is_empty() || !self.sort()? {
                break;
            }
        }
        Ok(self.frames.pop_front())
    }

    /// Takes the next thing that has arrived to its place. False if there is nothing.
    fn sort(&mut self) -> Result<bool, B::Error> {
        /// If nobody asks for them, the oldest ones are lost.
        const MOST: usize = 512;
        let Some((input, data)) = self.bus.receive()? else {
            return Ok(false);
        };
        if input != ANSWERS {
            for frame in split(&data) {
                self.frames.push_back(frame.into());
                if self.frames.len() > MOST {
                    self.frames.pop_front();
                }
            }
        } else if let Some(first) = data.first_chunk() {
            self.answers.push_back(u32::from_le_bytes(*first));
            if self.answers.len() > MOST {
                self.answers.pop_front();
            }
        }
        Ok(true)
    }
}

/// The frames that have arrived together. How long each one is goes before it, and what is said of how
/// it came, after.
fn split(mut all: &[u8]) -> impl Iterator<Item = &[u8]> {
    const START: usize = 4;
    const END: usize = 4;
    const SIZE: u16 = 0x3FFF;
    core::iter::from_fn(move || {
        let size = usize::from(u16::from_le_bytes(*all.first_chunk()?) & SIZE);
        if size == 0 || !size.is_multiple_of(4) {
            return None;
        }
        let frame = all.get(START..START + size)?;
        all = all.get(START + size + END..)?;
        Some(frame)
    })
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
        for (vendor, product) in [(0x0B05, 0x17D3), (0x148F, 0x7601), (0x7392, 0x7710)] {
            assert!(is_one(vendor, product));
        }
        // An RT5370, and an MT7612.
        assert!(!is_one(0x148F, 0x5370) && !is_one(0x0E8D, 0x7612));
    }

    #[test]
    fn several_that_arrive_together() {
        let one = |fill: u8| [&[8, 0, 0, 0][..], &[fill; 8], &[0; 4]].concat();
        let both = [one(1), one(2)].concat();
        let read = |all: &[u8]| split(all).map(|one| one[0]).collect::<Vec<_>>();
        assert_eq!(read(&both), [1, 2]);
        // The second one is not whole.
        assert_eq!(read(&both[..both.len() - 1]), [1]);
        for size in 0..16 {
            assert!(read(&both[..size]).is_empty());
        }
        assert!(read(&[0; 40]).is_empty() && read(&[0xFF; 40]).is_empty());
    }
}
