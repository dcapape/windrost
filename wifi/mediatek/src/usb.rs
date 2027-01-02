//! The chip through USB. Its registers are read and written with requests to the control endpoint, and
//! the rest goes through several endpoints of its own.

use crate::air::Before;
use crate::link::{Link, SOON, register as common};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Clock;
use wifi_card::ends::{Ends, Setting, Way};

mod register {
    pub use super::common::*;

    pub const RESET: u32 = 0x7000_2600;
    pub const NEWER_RESET: u32 = 0x7002_8600;
    pub const NEWER_RESET_STATE: u32 = 0x184C_1604;
    pub const ENDPOINTS: u32 = 0x7401_1890;

    pub const DOWNLOAD: u32 = 0x7400_0008;
    pub const USB_LIMITS: u32 = 0x7400_000C;
    pub const USB: u32 = 0x7400_0018;
    pub const RESET_STATE: u32 = 0x7400_0A20;
    pub const RESET_CHOICE: u32 = 0x7400_0A24;

    pub const ORDER: u32 = 0x7C02_600C;
    pub const REFILL: u32 = 0x7C02_6010;
    pub const LARGEST: u32 = 0x7C02_601C;
    pub const SHARE: u32 = 0x7C02_6020;
    pub const GROUPS: u32 = 0x7C02_6060;
    pub const TURNS: u32 = 0x7C02_6070;
    pub const HOST: u32 = 0x7C02_7030;
}

/// What is sent through each output.
mod output {
    pub const ORDERS: usize = 0;
    /// Also its program.
    pub const DATA: usize = 1;
    pub const MANAGEMENT: usize = 5;
}

/// What it has: two endpoints to receive, and six to send.
pub const INPUTS: usize = 2;
pub const OUTPUTS: usize = 6;
/// The most that is sent at once.
pub const LONGEST: usize = 4096;

/// What goes before a frame: the same as with the other way, and as much again.
const BEFORE: usize = 64;

/// How the adapter is reached.
pub trait Bus: Clock {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// Sends something through one of the outputs, which are numbered in the order in which the card
    /// says them. If there is no room, it waits for it.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived, through any of the inputs.
    fn receive(&mut self) -> core::result::Result<Option<Vec<u8>>, Self::Error>;
}

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
pub fn ends(one: &Setting) -> Option<Ends> {
    Ends::of(one, Way::Bulk).first(INPUTS, OUTPUTS)
}

/// Whether an adapter with that maker and product is one of these. They do not say it in any other
/// way: their class is that of each manufacturer.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const ALL: [(u16, u16); 10] = [
        (0x0E8D, 0x7961),
        (0x0E8D, 0x7902),
        // Comfast CF-952AX.
        (0x3574, 0x6211),
        // Netgear A8000 and A7500.
        (0x0846, 0x9060),
        (0x0846, 0x9065),
        // TP-Link TXE50UH.
        (0x35BC, 0x0107),
        (0x0E8D, 0x7925),
        // The MT7927.
        (0x0E8D, 0x6639),
        // Netgear A8500 and A9000.
        (0x0846, 0x9050),
        (0x0846, 0x9072),
    ];
    ALL.contains(&(vendor, product))
}

/// With what USB needs around it: the size at the start, and zeros at the end up to a multiple of
/// four and four more.
fn wrap(parts: &[&[u8]]) -> Vec<u8> {
    let size: usize = parts.iter().map(|part| part.len()).sum();
    let mut whole = Vec::with_capacity(size + 12);
    whole.extend((size as u32).to_le_bytes());
    parts.iter().for_each(|part| whole.extend(*part));
    whole.resize(whole.len().next_multiple_of(4) + 4, 0);
    whole
}

pub struct Usb<B> {
    bus: B,
    /// It is one of the newer ones, which are reset in another way.
    is_newer: bool,
    /// Everything goes out through the same output, except for the orders.
    is_single: bool,
}

impl<B: Bus> Usb<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            is_newer: false,
            is_single: false,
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

    /// Reads one of those of its USB side, which answer even if the rest does not.
    fn peek(&mut self, register: u32) -> Result<u32, B::Error> {
        self.ask_register([0xDE, 0x01], register)
    }

    fn poke(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        self.tell_register([0x5E, 0x02], register, value)
    }

    /// Turns it on, which is not a register but a request of its own.
    fn give_power(&mut self) -> Result<(), B::Error> {
        self.request([0x40, 0x04, 0, 0, 1, 0, 0, 0], &mut [])?;
        Ok(())
    }

    /// Resets the half of the wifi, which leaves that of Bluetooth as it is.
    fn reset(&mut self) -> Result<(), B::Error> {
        const THROWS_AWAY: u32 = 1 << 19;
        const IS_BUSY: u32 = 0b11 << 30;
        const IS_DONE: u32 = 1 << 22;
        self.change(register::USB, 0, THROWS_AWAY)?;
        match self.until(register::USB, IS_BUSY, 0, SOON) {
            // It is reset all the same.
            Ok(()) | Err(Failure::Silent) => {}
            Err(error) => return Err(error),
        }
        self.keep_endpoints()?;
        if self.is_newer {
            /// What it says when it has finished, whole.
            const IS_STARTED: u32 = 0x1D1E;
            self.reset_with(register::NEWER_RESET, 20)?;
            self.wait_for_reset(register::NEWER_RESET_STATE, !0, IS_STARTED)?;
        } else {
            self.reset_with(register::RESET, 1)?;
            self.poke(register::RESET_CHOICE, 0)?;
            self.wait_for_reset(register::RESET_STATE, IS_DONE, IS_DONE)?;
        }
        // What it had to say belongs to before.
        while self.receive()?.is_some() {}
        Ok(())
    }

    fn reset_with(&mut self, register: u32, milliseconds: u64) -> Result<(), B::Error> {
        const WHOLE: u32 = 1 << 0;
        let value = self.peek(register)?;
        self.poke(register, value | WHOLE)?;
        self.sleep(milliseconds);
        let value = self.peek(register)?;
        self.poke(register, value & !WHOLE)
    }

    fn wait_for_reset(&mut self, register: u32, mask: u32, value: u32) -> Result<(), B::Error> {
        const PATIENCE: u64 = 1000;
        let start = self.now();
        loop {
            let waited = self.now().saturating_sub(start);
            if self.peek(register)? & mask == value {
                return Ok(());
            }
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            self.sleep(20);
        }
    }

    /// The endpoints are not reset with the rest.
    fn keep_endpoints(&mut self) -> Result<(), B::Error> {
        const ALL: u32 = 0b11_1111 << 4 | 0b111 << 20;
        let value = self.peek(register::ENDPOINTS)?;
        self.poke(register::ENDPOINTS, value & !ALL)
    }

    /// How what goes and comes through USB is shared out inside.
    fn open_ways(&mut self) -> Result<(), B::Error> {
        /// The queues that are used, and where the notes of each one start.
        const QUEUES: [(u32, u32); 7] = [
            (0, 0x080),
            (1, 0x0C0),
            (2, 0x100),
            (3, 0x140),
            (4, 0x180),
            (16, 0x280),
            (17, 0x2C0),
        ];
        const EACH: u32 = 4;
        for (queue, start) in QUEUES {
            let (register, all) = (register::QUEUE + queue * 4, 0xFFFF_00FF);
            self.change(register, all, start << 16 | EACH)?;
        }
        const SENDS: u32 = 1 << 0;
        const RECEIVES: u32 = 1 << 2;
        const IS_RECEIVING: u32 = 1 << 3;
        const LOADS_DIRECTLY: u32 = 1 << 9;
        const WITHOUT_NOTES: u32 = 1 << 21 | 1 << 28;
        const WITHOUT_RECEIVED_NOTES: u32 = 1 << 27;
        let set = WITHOUT_NOTES | LOADS_DIRECTLY | SENDS | RECEIVES;
        self.change(register::QUEUES, WITHOUT_RECEIVED_NOTES, 0)?;
        self.change(register::QUEUES, 0, set)?;
        self.change(register::REFILL, 0xFFFF_0000, 0xFFE0_0000)?;
        self.change(register::ORDER, 1 << 16, 0)?;
        self.change(register::LARGEST, 0x0FFF_0FFF, 1)?;
        for group in 0..16 {
            let share = if group < 5 { 0x0FFF_0003 } else { 0 };
            self.write(register::SHARE + group * 4, share)?;
        }
        const GROUPS: [u32; 4] = [0x3201_3201, 0x3201_3201, 0x5555_5444, 0x5555_5444];
        for (at, groups) in (0..).zip(GROUPS) {
            self.write(register::GROUPS + at * 4, groups)?;
        }
        self.write(register::TURNS, 0x7654_0132)?;
        self.write(register::TURNS + 4, 0xFEDC_BA98)?;
        self.change(register::IS_NEW, 0, 1 << 1)?;

        const THROWS_AWAY: u32 = 1 << 19;
        const WORKS: u32 = 1 << 22 | 1 << 23;
        const WITHOUT_FILLING: u32 = 1 << 18;
        const HAS_CLOCK: u32 = 1 << 20;
        const GIVES_UP: u32 = 1 << 16;
        const WHEN: u32 = 50_000 << 8;
        /// What it would wait for to send several things at once.
        const TOGETHER: u32 = 0xFFFF;
        self.change(register::USB, THROWS_AWAY, 0)?;
        self.change(register::USB, 0, WORKS | WITHOUT_FILLING | HAS_CLOCK)?;
        self.change(register::USB_LIMITS, 0x0FFF_FF00, WHEN)?;
        self.change(register::USB, 0, GIVES_UP)?;
        self.change(register::USB, TOGETHER, 0)?;
        self.change(register::USB_LIMITS, 0xFF, 0)?;

        // What its program tells comes through its own endpoint.
        const HAS_OWN: u32 = 1 << 6;
        self.until(register::QUEUES, IS_RECEIVING, 0, SOON)?;
        self.change(register::QUEUES, RECEIVES, 0)?;
        self.change(register::HOST, 0, HAS_OWN)?;
        self.change(register::QUEUES, 0, RECEIVES)?;
        self.keep_endpoints()
    }
}

/// It is told that a program is coming.
const LOADS: u32 = 1 << 3;

impl<B: Bus> Link for Usb<B> {
    type Error = B::Error;

    fn read(&mut self, register: u32) -> Result<u32, B::Error> {
        self.ask_register([0xC0, 0x63], register)
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        self.tell_register([0x40, 0x66], register, value)
    }

    fn model(&mut self) -> Result<u32, B::Error> {
        let model = match self.read(register::MODEL)? & 0xFFFF {
            // How the maker calls it.
            0x6639 => 0x7927,
            // Nobody has seen one of these outside a computer, and it is not known how it would go.
            0x7928 => return Err(Failure::Model(0x7928)),
            model => model,
        };
        self.is_newer = [0x7925, 0x7927].contains(&model);
        self.is_single = model == 0x7927;
        Ok(model)
    }

    fn open(&mut self, is_again: bool) -> Result<(), B::Error> {
        const HAS_POWER: u32 = 1 << 0;
        const IS_READY: u32 = 0b11;
        const USUAL: u32 = 0;
        // Someone may have already used it.
        if is_again || self.read(register::PROGRAM)? & IS_READY != 0 {
            self.reset()?;
        }
        self.give_power()?;
        self.until(register::PROGRAM, HAS_POWER, HAS_POWER, 500)?;
        self.open_ways()?;
        self.write(register::PROGRAM_MODE, USUAL)?;
        self.change(register::DOWNLOAD, 0, LOADS)
    }

    fn loaded(&mut self) -> Result<(), B::Error> {
        self.change(register::DOWNLOAD, LOADS, 0)
    }

    fn order(&mut self, message: &[u8]) -> Result<(), B::Error> {
        Ok(self.bus.send(output::ORDERS, &wrap(&[message]))?)
    }

    fn load(&mut self, piece: &[u8]) -> Result<(), B::Error> {
        Ok(self.bus.send(output::DATA, &wrap(&[piece]))?)
    }

    fn send(&mut self, before: &Before, frame: &[u8]) -> Result<(), B::Error> {
        const IS_WHOLE: u32 = 1 << 23;
        const KIND: usize = 8;
        let mut words = [0; BEFORE / 4];
        words[..before.words.len()].copy_from_slice(&before.words);
        words[0] |= (BEFORE + frame.len()) as u32 | IS_WHOLE;
        words[KIND] = before.kind;
        let message = wrap(&[words.map(u32::to_le_bytes).as_flattened(), frame]);
        let output = match before.is_data || self.is_single {
            true => output::DATA,
            false => output::MANAGEMENT,
        };
        // No frame is so long: it would be a mistake of whoever writes it.
        if message.len() <= LONGEST {
            self.bus.send(output, &message)?;
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, B::Error> {
        Ok(self.bus.receive()?)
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
