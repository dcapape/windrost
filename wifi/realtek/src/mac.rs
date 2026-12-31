//! The part of the chip that keeps the frames: how its memory is shared out, how long things wait, and
//! what it lets in.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::{Failure, Model, Result};

/// The register of its beacons and of its clock.
pub(crate) const BEACONS: u16 = 0x550;
pub(crate) const WITH_BEACONS: u8 = 1 << 3;
pub(crate) const WITHOUT_ITS_CLOCK: u8 = 1 << 4;

pub(crate) const FILTER: u16 = 0x608;
/// Only the beacons of its network.
pub(crate) const ITS_BEACONS: u32 = 1 << 7;
/// Those that are for this computer, for a group and for everyone, with what is known of how they have
/// been heard and with everything that the encryption adds.
pub(crate) const LETS_IN: u32 =
    1 << 1 | 1 << 2 | 1 << 3 | 1 << 14 | 1 << 20 | 1 << 26 | 1 << 28 | 1 << 29 | 1 << 30 | 1 << 31;

/// Where each thing is in the memory of what is sent, in pages.
#[derive(Clone, Copy)]
pub(crate) struct Memory {
    /// From here on it is not for the queues.
    pub own: u16,
    pub orders: u16,
    pub program: u16,
}

const PAGE: u32 = 128;

mod register {
    pub const WORKS: u16 = 0x100;
    pub const QUEUES: u16 = 0x10C;
    pub const RECEIVED: u16 = 0x114;
    pub const RECEIVED_END: u16 = 0x11C;
    pub const FREE: u16 = 0x204;
    pub const PREPARES: u16 = 0x208;
    pub const SHARE: u16 = 0x22C;
    pub const SHARES: u16 = 0x230;
    pub const ORDERS_HEAD: u16 = 0x244;
    pub const ORDERS_TAIL: u16 = 0x248;
    pub const ORDERS_READ: u16 = 0x24C;
    pub const ORDERS_HOW: u16 = 0x254;
    pub const SENDING: u16 = 0x420;
    pub const ORDERS_IS_AT: u16 = 0x10D0;
    pub const ORDERS_WRITTEN: u16 = 0x10D4;
    pub const ORDERS: u16 = 0x1330;
}

impl<L: Link> Chip<L> {
    pub(crate) fn memory(&self) -> Memory {
        const ALL: u32 = 52;
        const ORDERS: u32 = 12;
        const PROGRAM: u32 = 4;
        let size = match self.model {
            Model::Rtl8821c => 65536,
            Model::Rtl8822b => 262_144,
        };
        let pages = size / PAGE;
        Memory {
            own: (pages - ALL) as u16,
            orders: (pages - ORDERS) as u16,
            program: (pages - PROGRAM) as u16,
        }
    }

    pub(crate) fn prepare_mac(&mut self) -> Result<(), L::Error> {
        self.prepare_queues()?;
        self.share_memory()?;
        self.open_orders()?;
        self.set_times()?;

        // It says how it has heard each frame.
        const SAYS: u32 = 1 << 28;
        const UNITS: u8 = 4;
        self.link.write_byte(0x60F, UNITS)?;
        self.link.change_byte(register::RECEIVED + 1, 0x0F, 0x0F)?;
        self.link.change(FILTER, 0, SAYS)?;
        self.link.change(0x7D4, 1 << 8 | 1 << 9, 0)?;
        self.link.open()
    }

    /// Through which way each kind of traffic goes.
    fn prepare_queues(&mut self) -> Result<(), L::Error> {
        const EXTRA: u16 = 0;
        const LOW: u16 = 1;
        const NORMAL: u16 = 2;
        const HIGH: u16 = 3;
        // Voice, video, the usual, the background, the management, and the rest.
        let ways = match (L::WAY, self.link.outputs()) {
            (Way::Usb, 2) => [NORMAL, NORMAL, NORMAL, HIGH, HIGH, HIGH],
            (Way::Usb, 3) => [NORMAL, NORMAL, LOW, LOW, HIGH, HIGH],
            (Way::Pci, _) | (Way::Usb, 4) => [NORMAL, NORMAL, LOW, LOW, EXTRA, HIGH],
            _ => return Err(Failure::Nonsense),
        };
        let joined = ways.iter().rev().fold(0, |all, way| all << 2 | way);
        self.link.write_half(register::QUEUES, joined << 4)?;
        const EVERYTHING: u8 = 0xFF;
        const IS_FULL: u32 = 1 << 31;
        self.link.write_byte(register::WORKS, 0)?;
        self.link.write_byte(register::WORKS, EVERYTHING)?;
        self.link.write(register::ORDERS, IS_FULL)?;
        if L::WAY == Way::Usb {
            self.link.change_half(register::QUEUES, 0, 1)?;
        }
        Ok(())
    }

    fn share_memory(&mut self) -> Result<(), L::Error> {
        let memory = self.memory();
        // High, low, normal and extra.
        let each = match self.model {
            Model::Rtl8821c => [16, 16, 16, 14],
            Model::Rtl8822b => [64; 4],
        };
        let [high, low, normal, _] = each;
        let shares = match (L::WAY, self.link.outputs()) {
            (Way::Usb, 2) => [high, 0, normal, 0],
            (Way::Usb, 3) => [high, low, normal, 0],
            _ => each,
        };
        const APART: u16 = 1;
        let common = memory.own - shares.iter().sum::<u16>() - APART;
        let shares = shares.into_iter().chain([common]);
        for (share, at) in shares.zip((register::SHARES..).step_by(4)) {
            self.link.write_half(at, share)?;
        }
        const APPLIES: u32 = 1 << 31;
        const DOWNLOADS: u8 = 1 << 4;
        self.link.change(register::SHARE, 0, APPLIES)?;
        self.link.write_half(register::FREE, memory.own)?;
        self.link.change_byte(register::SENDING + 2, 0, DOWNLOADS)?;
        for at in [0x424, register::FREE + 2, 0x456] {
            self.link.write_half(at, memory.own)?;
        }
        const FOR_PROGRAM: u32 = 256;
        let received = match self.model {
            Model::Rtl8821c => 16384,
            Model::Rtl8822b => 24576,
        };
        self.link
            .write(register::RECEIVED_END, received - FOR_PROGRAM - 1)?;
        if L::WAY == Way::Usb {
            // Three things in each transfer.
            const TOGETHER: u8 = 3;
            self.link
                .change_byte(register::PREPARES, 0xF0, TOGETHER << 4)?;
            self.link.write_byte(register::PREPARES + 3, TOGETHER)?;
            self.link.change_byte(register::PREPARES + 5, 0, 1 << 1)?;
        }
        const BEGINS: u8 = 1 << 0;
        self.link.change_byte(register::PREPARES, 0, BEGINS)?;
        self.link.until_byte(register::PREPARES, BEGINS, 0, 50)?;
        self.link.write_byte(register::WORKS + 3, 0)
    }

    /// The place of its memory where the long orders are left.
    fn open_orders(&mut self) -> Result<(), L::Error> {
        const SIZE: u32 = 8 * PAGE;
        const PLACE: u32 = 0x3_FFFF;
        let start = u32::from(self.memory().orders) * PAGE;
        for (register, at) in [
            (register::ORDERS_HEAD, start),
            (register::ORDERS_READ, start),
            (register::ORDERS_TAIL, start + SIZE),
        ] {
            self.link.change(register, PLACE, at)?;
        }
        self.link.change_byte(register::ORDERS_HOW, 0b11, 1)?;
        self.link.change_byte(register::ORDERS_HOW, 0b100, 0b100)?;
        self.link.change_byte(0x20D, 0x80, 0x80)?;
        let written = self.link.read(register::ORDERS_WRITTEN)? & PLACE;
        let read = self.link.read(register::ORDERS_IS_AT)? & PLACE;
        // All of it has to be free.
        match written == read {
            true => Ok(()),
            false => Err(Failure::Nonsense),
        }
    }

    fn set_times(&mut self) -> Result<(), L::Error> {
        let is_first = self.model == Model::Rtl8821c;
        let link = &mut self.link;
        if !is_first {
            link.change_byte(0x4BC, 1 << 6, 0)?;
        }
        link.write_byte(0x455, 0x70)?;
        link.change_byte(0x45E, 0, 1 << 2)?;
        if is_first {
            const COUNT: u16 = 0x1E4 | 1 << 11;
            let [low, high] = COUNT.to_le_bytes();
            link.write_byte(0x4E5, low)?;
            link.write_byte(0x4E6, high)?;
        }
        link.write(0x4C8, 0x2020_08FF)?;
        link.write_half(0x4CE, 0x0801)?;
        for at in [0x1448, 0x144A, 0x144C, 0x144E] {
            link.write_byte(at, 6)?;
        }
        if is_first {
            link.change_byte(0x480, 0, 1 << 5)?;
        }

        // How long it waits before it sends.
        const SLOT: u8 = 9;
        link.change_byte(0x5B4, 0b111 << 4, 0)?;
        link.write_half(0x522, 0)?;
        link.write_byte(0x51B, SLOT)?;
        link.write_byte(0x512, 0x19)?;
        link.write(0x514, 0x1010_0E0A)?;
        link.write_half(0x502, 0x186)?;
        link.write_half(0x506, 0x3BC)?;
        link.write(0x544, 0x001B_0005)?;
        link.write_half(0x55E, 0x3030)?;

        link.write_byte(BEACONS, WITH_BEACONS)?;
        link.write(0x540, 0x6404)?;
        link.write_byte(0x558, 4)?;
        link.write_byte(0x559, 2)?;
        link.change_byte(0x521, 1 << 4, 0)?;

        // Which kinds it lets in, and how.
        link.write_half(0x6A0, 0xFFFF)?;
        link.write_half(0x6A2, 0x0FFF)?;
        link.write_half(0x6A4, 0xFFFF)?;
        link.write(FILTER, 0xE400_220E)?;
        link.write_byte(0x60C, 24)?;
        link.write_byte(0x606, 0x30)?;
        link.write_byte(0x605, 0x30)?;
        const CONFIRMS: u8 = 1 << 6;
        if is_first {
            link.write_byte(0x639, 0x40)?;
            link.change_byte(0x66C, 0, 1 << 1)?;
            link.change_byte(0x718, 0, CONFIRMS)?;
        }
        link.write(0x7D8, 0xB081_0041)?;
        link.write_byte(0x7D4, 0x98)?;
        if !is_first {
            link.change_byte(0x718, 0, CONFIRMS)?;
        }
        Ok(())
    }

    /// The channel, for this part. It is always of 20 MHz.
    pub(crate) fn set_mac_channel(&mut self, has_old: bool) -> Result<(), L::Error> {
        const MICROSECOND: u8 = 80;
        self.link.write_byte(0x483, 0)?;
        self.link.change(0x668, 1 << 7 | 1 << 8, 0)?;
        self.link.change(0x24, 1 << 20 | 1 << 21, 0)?;
        self.link.write_byte(0x55C, MICROSECOND)?;
        self.link.write_byte(0x638, MICROSECOND)?;
        // In 5 GHz there is nothing of 802.11b.
        const WITHOUT_OLD: u8 = 1 << 7;
        let set = if has_old { 0 } else { WITHOUT_OLD };
        self.link.change_byte(0x454, WITHOUT_OLD, set)
    }
}
