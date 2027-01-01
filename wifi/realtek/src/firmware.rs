//! How its program is given to it. The file has three parts, and each one goes in pieces: a piece is
//! sent as if it were a beacon, it stays in the memory of what is sent, and the chip itself takes it
//! from there to its place.

use crate::air;
use crate::chip::Chip;
use crate::link::{Link, Queue, Way};
use crate::mac::{BEACONS, WITH_BEACONS, WITHOUT_ITS_CLOCK};
use crate::{Failure, Model, Result};

mod register {
    pub const FUNCTIONS: u16 = 0x02;
    pub const CLOCKS: u16 = 0x08;
    pub const LOCK: u16 = 0x1C;
    pub const PROGRAM: u16 = 0x80;
    pub const WORKS: u16 = 0x100;
    pub const QUEUES: u16 = 0x10C;
    pub const MEMORY_STATE: u16 = 0x204;
    pub const SENDING_STATE: u16 = 0x210;
    pub const SHARE: u16 = 0x22C;
    pub const HIGH_SHARE: u16 = 0x230;
    pub const SENDING: u16 = 0x422;
    pub const MEMORY: u16 = 0x1080;
    pub const COPY_FROM: u16 = 0x1200;
    pub const COPY_TO: u16 = 0x1204;
    pub const COPY: u16 = 0x1208;
    pub const ORDERS: u16 = 0x1330;
}

/// Bits of the register of its program.
mod state {
    pub const LOADS: u16 = 1 << 0;
    /// That each part has arrived, and that its sum is right.
    pub const CODE: u16 = 0b11 << 3;
    pub const DATA: u16 = 0b11 << 5;
    pub const SUMS: u16 = 1 << 4 | 1 << 6;
    pub const IS_LOADED: u16 = 1 << 14;
    pub const IS_READY: u16 = 1 << 15 | IS_LOADED | CODE | DATA;
    pub const CLOCK: u16 = 0b11 << 12;
}

/// From here on it is memory of data, and before it, of code.
const DATA: u32 = 0x0020_0000;
/// Where the chip sees the memory of what is sent.
const SENT: u32 = 0x1878_0000;
const HEADER: usize = 64;

/// A file, already checked, with where each of its parts goes.
pub(crate) struct Firmware<'a> {
    parts: [(u32, &'a [u8]); 3],
}

impl<'a> Firmware<'a> {
    pub fn read<E>(file: &'a [u8]) -> Result<Self, E> {
        const SUM: usize = 8;
        const HAS_THIRD: u8 = 1 << 4;
        let header = file.first_chunk::<HEADER>().ok_or(Failure::File)?;
        let word = |at: usize| {
            u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        // First the data, then the code, and perhaps a third one.
        let has_third = header[0x18] & HAS_THIRD != 0;
        let third = if has_third { word(0x34) } else { 0 };
        let places = [
            (word(0x20), word(0x24)),
            (word(0x3C), word(0x30)),
            (word(0x38), third),
        ];
        let mut rest = &file[HEADER..];
        let mut parts = [(0, &[][..]); 3];
        for (part, (place, size)) in parts.iter_mut().zip(places) {
            if size == 0 {
                continue;
            }
            let size = (size as usize).checked_add(SUM).ok_or(Failure::File)?;
            let (own, more) = rest.split_at_checked(size).ok_or(Failure::File)?;
            *part = (place & !(1 << 31), own);
            rest = more;
        }
        if !rest.is_empty() || parts[0].1.is_empty() || parts[1].1.is_empty() {
            return Err(Failure::File);
        }
        Ok(Self { parts })
    }
}

impl<L: Link> Chip<L> {
    /// Its processor stops, or goes on.
    fn let_think(&mut self, thinks: bool) -> Result<(), L::Error> {
        const THINKS: u8 = 1 << 2;
        const IS_REACHED: u8 = 1 << 0;
        if thinks {
            self.link.change_byte(register::LOCK + 1, 0, IS_REACHED)?;
            self.link.change_byte(register::FUNCTIONS + 1, 0, THINKS)
        } else {
            self.link.change_byte(register::FUNCTIONS + 1, THINKS, 0)?;
            self.link.change_byte(register::LOCK + 1, IS_REACHED, 0)
        }
    }

    pub(crate) fn load(&mut self, firmware: &Firmware) -> Result<(), L::Error> {
        let result = self.load_all(firmware);
        if result.is_err() {
            const THINKS: u8 = 1 << 2;
            // What matters is what has failed before.
            let _ = self.link.change_byte(register::PROGRAM, 1, 0);
            let _ = self.link.change_byte(register::FUNCTIONS + 1, 0, THINKS);
        }
        result
    }

    fn load_all(&mut self, firmware: &Firmware) -> Result<(), L::Error> {
        const ANTENNA: u16 = 0x38;
        const SENDS: u8 = 1 << 0 | 1 << 2;
        const IS_FULL: u32 = 1 << 31;
        const APPLIES: u32 = 1 << 31;
        const HIGH: u8 = 3 << 6;
        const ALL: u16 = 0x200;

        // The one with four radios has nothing to share.
        let antenna = match self.model.has_four() {
            true => None,
            false => Some(self.read_shared(ANTENNA)?),
        };
        self.let_think(false)?;

        // Meanwhile, the queue through which it goes has all the memory that it needs.
        let queues = self.link.read_byte(register::QUEUES + 1)?;
        self.link.write_byte(register::QUEUES + 1, HIGH)?;
        let works = self.link.read_byte(register::WORKS)?;
        self.link.write_byte(register::WORKS, SENDS)?;
        self.link.write(register::ORDERS, IS_FULL)?;
        let share = self.link.read_half(register::HIGH_SHARE)?;
        let shares = self.link.read(register::SHARE)? | APPLIES;
        self.link.write_half(register::HIGH_SHARE, ALL)?;
        self.link.write(register::SHARE, shares)?;
        let beacons = self.link.read_byte(BEACONS)?;
        self.link
            .write_byte(BEACONS, beacons & !WITH_BEACONS | WITHOUT_ITS_CLOCK)?;

        self.reset_platform()?;
        self.link
            .change_half(register::PROGRAM, !0x3800, state::LOADS)?;
        for (place, part) in firmware.parts {
            if !part.is_empty() {
                self.load_part(place, part)?;
            }
        }

        self.link.write_byte(register::QUEUES + 1, queues)?;
        self.link.write_byte(register::WORKS, works)?;
        self.link.write(register::ORDERS, IS_FULL)?;
        self.link.write_half(register::HIGH_SHARE, share)?;
        self.link.write(register::SHARE, shares)?;
        self.link.write_byte(BEACONS, beacons)?;

        const OVERFLOW: u32 = 1 << 2;
        self.link.write(register::SENDING_STATE, OVERFLOW)?;
        let state = self.link.read_half(register::PROGRAM)?;
        if state & state::SUMS != state::SUMS {
            return Err(Failure::Refused);
        }
        self.link.write_half(
            register::PROGRAM,
            (state | state::IS_LOADED) & !state::LOADS,
        )?;
        self.let_think(true)?;
        if let Some(antenna) = antenna {
            self.write_shared(ANTENNA, antenna)?;
        }

        const PATIENCE: u64 = 500;
        let mask = u32::from(!state::CLOCK);
        self.link
            .until(register::PROGRAM, mask, state::IS_READY.into(), PATIENCE)?;
        self.link.restart()?;
        self.forget_orders();
        if L::WAY == Way::Pci && self.model == Model::Rtl8821c {
            const WAKES_BLUETOOTH: u8 = 0xD1;
            self.order(WAKES_BLUETOOTH, &[1])?;
        }
        Ok(())
    }

    fn reset_platform(&mut self) -> Result<(), L::Error> {
        const WORKS: u8 = 1 << 0;
        const CLOCK: u8 = 1 << 6;
        self.link.change_byte(register::MEMORY + 2, WORKS, 0)?;
        self.link.change_byte(register::CLOCKS + 1, CLOCK, 0)?;
        self.link.change_byte(register::MEMORY + 2, 0, WORKS)?;
        self.link.change_byte(register::CLOCKS + 1, 0, CLOCK)
    }

    fn load_part(&mut self, place: u32, part: &[u8]) -> Result<(), L::Error> {
        // With what goes before, it fits in a page.
        const PIECE: usize = 0xF00;
        const IS_BUSY: u32 = 1 << 31;
        const ADDS: u32 = 1 << 29;
        const IS_WRONG: u32 = 1 << 27;
        const FORGETS_SUM: u32 = 1 << 25;
        const FOLLOWS: u32 = 1 << 24;
        const PATIENCE: u64 = 20;
        let start = SENT + self.model.before() as u32;
        self.link.change(register::COPY, 0, FORGETS_SUM)?;
        for (at, piece) in part.chunks(PIECE).enumerate() {
            self.store(0, piece)?;
            self.link.until(register::COPY, IS_BUSY, 0, PATIENCE)?;
            let follows = if at > 0 { FOLLOWS } else { 0 };
            let order = IS_BUSY | ADDS | follows | piece.len() as u32;
            let target = place + (at * PIECE) as u32;
            self.link.write(register::COPY_FROM, start)?;
            self.link.write(register::COPY_TO, target)?;
            self.link.write(register::COPY, order)?;
            self.link.until(register::COPY, IS_BUSY, 0, PATIENCE)?;
        }
        let is_right = self.link.read(register::COPY)? & IS_WRONG == 0;
        let own = if place < DATA {
            state::CODE
        } else {
            state::DATA
        };
        let state = self.link.read_half(register::PROGRAM)?;
        // That it has arrived is said in any case.
        const ARRIVED: u16 = 1 << 3 | 1 << 5;
        let set = if is_right { own } else { own & ARRIVED };
        let state = state & !own | set;
        self.link.write_half(register::PROGRAM, state)?;
        match is_right {
            true => Ok(()),
            false => Err(Failure::Refused),
        }
    }

    /// Leaves something in the memory of what is sent, starting at one of its pages.
    fn store(&mut self, page: u16, data: &[u8]) -> Result<(), L::Error> {
        const HAS_ARRIVED: u16 = 1 << 15;
        const PAGE: u16 = 0xFFF;
        const BY_PROGRAM: u8 = 1 << 0;
        const DOWNLOADS_BEACONS: u8 = 1 << 6;
        let beacons = self.link.read_byte(BEACONS)?;
        self.link
            .write_half(register::MEMORY_STATE, page & PAGE | HAS_ARRIVED)?;
        let works = self.link.read_byte(register::WORKS + 1)?;
        self.link
            .write_byte(register::WORKS + 1, works | BY_PROGRAM)?;
        self.link
            .write_byte(BEACONS, beacons & !WITH_BEACONS | WITHOUT_ITS_CLOCK)?;
        let mut sending = 0;
        if L::WAY == Way::Pci {
            sending = self.link.read_byte(register::SENDING)?;
            self.link
                .write_byte(register::SENDING, sending & !DOWNLOADS_BEACONS)?;
        }

        // An exact number of packets confuses it.
        const PACKET: usize = 512;
        let is_exact = (data.len() + self.model.before()).is_multiple_of(PACKET);
        let mut longer;
        let data = if L::WAY == Way::Usb && is_exact {
            longer = alloc::vec::Vec::from(data);
            longer.push(0);
            &longer
        } else {
            data
        };
        let before = air::stored(data, (L::WAY, self.model));
        self.link.send(Queue::Memory, &before, data)?;

        const PATIENCE: u64 = 50;
        let arrived = u32::from(HAS_ARRIVED);
        self.link
            .until(register::MEMORY_STATE, arrived, arrived, PATIENCE)?;
        let start = self.memory().own;
        self.link
            .write_half(register::MEMORY_STATE, start | HAS_ARRIVED)?;
        self.link.write_byte(BEACONS, beacons)?;
        if L::WAY == Way::Pci {
            self.link.write_byte(register::SENDING, sending)?;
        }
        self.link.write_byte(register::WORKS + 1, works)
    }
}
