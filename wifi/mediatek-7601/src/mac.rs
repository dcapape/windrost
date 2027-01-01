//! The registers of the part that sends and receives the frames.

use crate::chip::Chip;
use crate::tables::REGISTERS;
use crate::usb::{Bus, port};
use crate::{Failure, Result};
use wifi::Mac;
use wifi_card::Clock;
use wifi_card::network::Wait;

pub(crate) mod register {
    pub const DMA: u16 = 0x208;
    pub const MICROSECOND: u16 = 0x2A4;
    pub const WHO: u16 = 0x1000;
    pub const WORKS: u16 = 0x1004;
    pub const NETWORK: u16 = 0x1010;
    pub const BASE: u16 = 0x101C;
    pub const SLOTS: u16 = 0x1104;
    pub const BEACONS: u16 = 0x1114;
    pub const STATE: u16 = 0x1200;
    pub const TRIES: u16 = 0x1344;
    pub const FILTER: u16 = 0x1400;
    pub const ANSWERS: u16 = 0x1404;
    pub const SENT: u16 = 0x1718;
}

/// Of `WORKS`.
pub(crate) mod works {
    pub const RESETS: u32 = 0b11;
    pub const SENDS: u32 = 1 << 2;
    pub const HEARS: u32 = 1 << 3;
}

/// Of `DMA`.
const MOVES: u32 = 1 << 0 | 1 << 2;
const IS_MOVING: u32 = 1 << 1 | 1 << 3;
const WRITES_BACK: u32 = 1 << 6;

/// Lets in what is for this computer and for everyone. The short frames, only when they say that others
/// are not going to be sent again.
const FILTER: u32 = 0x1_7F97;

/// Who each one is, and how it is known.
const TABLE: u16 = 0x1800;
const KINDS: u16 = 0xA800;
/// Which one of those that the chip knows is the network.
pub(crate) const NETWORK: u8 = 1;
/// The one for those that it does not know.
pub(crate) const NOBODY: u8 = 0xFF;

/// Of `BEACONS`: how often they come, and what is done with them.
const BEACONS: u32 = 0x1F_FFFF;
const COUNTS: u32 = 1 << 16 | 1 << 19;
const ANNOUNCES: u32 = 1 << 20;

impl<B: Bus> Chip<B> {
    /// Waits until the memory is not moving anything.
    fn wait_for_dma(&mut self) -> Result<u32, B::Error> {
        self.link.until_clear(register::DMA, IS_MOVING, 200)
    }

    /// How the registers have to be before anything else.
    pub(crate) fn prepare(&mut self) -> Result<(), B::Error> {
        const KEPT: u32 = 0xFF0;
        const IS_BUSY: u32 = 0b11;
        let dma = self.wait_for_dma()?;
        self.link.write(register::DMA, dma & KEPT | WRITES_BACK)?;
        self.link.write(register::WORKS, works::RESETS)?;
        self.link.write(port::PORT, 0)?;
        self.link.write(register::WORKS, 0)?;
        for (at, value) in REGISTERS {
            self.link.write(at, value)?;
        }
        self.link.until_clear(register::STATE, IS_BUSY, 100)?;
        self.introduce()?;

        const SHARED_KEYS: u16 = 0xAC00;
        const NUMBERS: u16 = 0xA000;
        const SHARED_KINDS: u16 = 0xB000;
        const WRITES_SIZE: u32 = 1 << 4;
        // When it is turned on, there is anything in the memory of the chip.
        self.link.fill(KINDS, 1, 256)?;
        self.link.write(0x1648, 0x0083_0083)?;
        self.link.change(0x80C, WRITES_SIZE, 0)?;
        // How large something has to be to ask for the air first.
        self.link.put(register::TRIES, 0xFFFF << 8, 0x1000)?;
        self.link.write(register::BASE, 0)?;
        self.link.write(0x7010, 0)?;
        self.link.fill(TABLE, !0, 512)?;
        self.forget_beacons()?;
        self.link.put(register::MICROSECOND, 0xFF, 0x1E)?;
        self.link.fill(SHARED_KEYS, 0, 256)?;
        self.link.fill(NUMBERS, 0, 256)?;
        self.link.write(SHARED_KINDS, 0)?;
        self.link.write(SHARED_KINDS + 4, 0)?;
        self.link.write(0x1340, 0x583F)?;
        // Each speed of 802.11n is tried again with the one before.
        self.link.write(0x1354, 0x6543_2100)?;
        // And the older ones.
        self.link.write(0x135C, 0xEDCB_A988)?;
        self.link.write(0x1360, 0x2100)?;
        for (at, speed) in (0x1314..).step_by(4).zip(self.fuse.speeds) {
            if let Some(speed) = speed {
                self.link.write(at, speed)?;
            }
        }
        self.link.write(0x13D4, 0)?;
        self.link.write(0x13DC, 0)?;
        self.link.change(0x20, 1 << 18 | 1 << 14, 0)?;
        self.empty_port()
    }

    fn empty_port(&mut self) -> Result<(), B::Error> {
        const BOTH: u32 = port::SENDS | port::RECEIVES;
        self.link.write(port::PORT, BOTH | port::EMPTIES)?;
        self.link.sleep(50);
        self.link.change(port::PORT, port::EMPTIES, 0)
    }

    /// Who it is.
    fn introduce(&mut self) -> Result<(), B::Error> {
        const OWN: u16 = 0x1008;
        const ALL_OF_IT: u8 = 0xFF;
        let [a, b, c, d, e, f] = self.mac();
        self.link.write(OWN, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .write(OWN + 4, u32::from_le_bytes([e, f, ALL_OF_IT, 0]))
    }

    /// Starts to send and to hear.
    pub(crate) fn let_go(&mut self) -> Result<(), B::Error> {
        self.link.write(register::WORKS, works::SENDS)?;
        let dma = self.wait_for_dma()?;
        self.link.write(register::DMA, dma | MOVES | WRITES_BACK)?;
        // They are asked to come one by one: several together could be larger than what is waited for.
        let how = port::SENDS | port::RECEIVES | port::LIMITS;
        self.link.write(port::PORT, how)?;
        self.link.write(register::FILTER, FILTER)?;
        self.forget_sent()?;
        self.link
            .write(register::WORKS, works::SENDS | works::HEARS)
    }

    /// What it had to say of what was sent before. It is emptied when it is read.
    fn forget_sent(&mut self) -> Result<(), B::Error> {
        for at in [0x170C, 0x1710, 0x1714] {
            self.link.read(at)?;
        }
        for _ in 0..16 {
            self.link.read(register::SENT)?;
        }
        Ok(())
    }

    /// Neither sends nor hears any more. The orders still get to it.
    pub(crate) fn stop_all(&mut self) -> Result<(), B::Error> {
        const QUEUES: u16 = 0x404;
        self.link
            .change(register::WORKS, works::SENDS | works::HEARS, 0)?;
        self.link.change(register::TRIES, 0xFF, 0)?;
        self.link.change(register::MICROSECOND, 0xFF, 0)?;
        self.link.change(QUEUES, 0b11, 0)?;
        self.link.change(register::DMA, MOVES, 0)?;
        // If it does not get to stop, there is nothing else to be done.
        const LEFT: u16 = 0x438;
        const OF_DATA: u32 = 0xFF << 16;
        for (at, mask) in [(register::DMA, IS_MOVING), (LEFT, OF_DATA)] {
            match self.link.until_clear(at, mask, 100) {
                Ok(_) | Err(Failure::Silent) => {}
                Err(failure) => return Err(failure),
            }
        }
        Ok(())
    }

    /// Whose frames it answers, or nobody's.
    pub(crate) fn set_network(&mut self, mac: Option<Mac>) -> Result<(), B::Error> {
        const ENTRY: u16 = TABLE + NETWORK as u16 * 8;
        let [a, b, c, d, e, f] = mac.unwrap_or_default();
        self.link
            .write(register::NETWORK, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .write(register::NETWORK + 4, u32::from_le_bytes([e, f, 0, 0]))?;
        // The last two say that it answers the rows of every priority.
        let mut entry = [0xFF; 8];
        if let Some(mac) = mac {
            entry[..6].copy_from_slice(&mac);
        } else {
            self.forget_beacons()?;
        }
        self.link.write_many(ENTRY, &entry)
    }

    fn forget_beacons(&mut self) -> Result<(), B::Error> {
        self.link.change(register::BEACONS, ANNOUNCES | COUNTS, 0)
    }

    /// How everyone speaks in the network that it comes into.
    pub(crate) fn set_manners(&mut self, how: &Manners) -> Result<(), B::Error> {
        /// All those of 802.11b, and 6, 9, 12 and 24 Mb/s.
        const NEEDED: u32 = 0x17F;
        /// Its clock is that of the network.
        const FOLLOWS: u32 = 1 << 17;
        self.link.put(register::SLOTS, 0xFF, how.slot)?;
        self.link
            .put(register::ANSWERS, 1 << 4, how.has_short_start.into())?;
        self.link.write(0x1408, NEEDED)?;
        let interval = (u32::from(how.interval) * 16) & 0xFFFF;
        self.link
            .change(register::BEACONS, BEACONS, interval | COUNTS | FOLLOWS)?;

        let warns = if how.is_mixed { 2 } else { 0 };
        self.link.put(0x1368, 0b11 << 16, warns)?;
        const NOT_ALL: u16 = 1;
        const SOME_OLD: u16 = 3;
        const WIDE: u16 = 2;
        const SOME_CANNOT: u16 = 1 << 2;
        let kind = how.protection & 0b11;
        let has_old = [NOT_ALL, SOME_OLD].contains(&kind);
        let cannot = how.protection & SOME_CANNOT != 0;
        for (at, rate, is_wide, is_other) in [
            (0x136C, 0x4004, false, false),
            (0x1370, 0x4084, true, false),
            (0x1374, 0x4004, false, true),
            (0x1378, 0x4084, true, true),
        ] {
            const SLOW: u32 = 0x0003;
            const RATE_AND_CARE: u32 = 0x3_FFFF;
            const ASKS: u32 = 1 << 16;
            let rate = if how.is_mixed { SLOW } else { rate };
            let is_protected = has_old || is_wide && kind == WIDE || is_other && cannot;
            let asks = if is_protected { ASKS } else { 0 };
            self.link.change(at, RATE_AND_CARE, rate | asks)?;
        }
        self.forget_sent()
    }

    /// How long each kind of traffic waits: the usual one, that of the background, that of video and
    /// that of voice.
    pub(crate) fn set_waits(&mut self, waits: [Wait; 4]) -> Result<(), B::Error> {
        const MOST: u16 = 0x220;
        const WAITS: u16 = 0x1300;
        for (queue, wait) in (0..).zip(waits) {
            let slots = u32::from(wait.slots) & 0xF;
            let [least, longest] = [wait.least, wait.longest].map(|most| {
                // How many bits it has, because they are one less than a power of two.
                (u16::BITS - most.leading_zeros()) & 0xF
            });
            let most = u32::from(wait.most) & 0xFF;
            self.link.write(
                WAITS + 4 * queue,
                longest << 16 | least << 12 | slots << 8 | most,
            )?;
            let half = 0xFFFF << (queue % 2 * 16);
            self.link
                .put(MOST + 4 * (queue / 2), half, wait.most.into())?;
            let nibble = 0xF << (queue * 4);
            self.link.put(0x214, nibble, slots)?;
            self.link.put(0x218, nibble, least)?;
            self.link.put(0x21C, nibble, longest)?;
        }
        Ok(())
    }
}

/// How a network wants its members to speak.
pub(crate) struct Manners {
    pub has_short_start: bool,
    /// There are some of 802.11b, and what is faster has to be announced.
    pub is_mixed: bool,
    pub slot: u32,
    /// How often it says that it is there.
    pub interval: u16,
    /// What it says of those that do not know 802.11n.
    pub protection: u16,
}
