//! The registers of the RT2800 family: those that are common, and how the parts that are behind them
//! are reached.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::model::{Kind, version};
use crate::{Failure, Result};
use wifi::station::Network;
use wifi::{Band, Mac};
use wifi_card::network::Wait;

pub(crate) mod register {
    pub const DMA: u16 = 0x208;
    pub const PINS: u16 = 0x228;
    pub const SWITCHES: u16 = 0x5DC;
    pub const VOLTAGE: u16 = 0x5D4;
    pub const WHO: u16 = 0x1000;
    pub const WORKS: u16 = 0x1004;
    pub const LARGEST: u16 = 0x1018;
    pub const LIGHTS: u16 = 0x102C;
    pub const BEACONS: u16 = 0x1114;
    pub const POWERS: u16 = 0x1314;
    pub const SENDING_PINS: u16 = 0x1328;
    pub const BAND: u16 = 0x132C;
    pub const SENT: u16 = 0x1718;
}

pub(crate) mod works {
    pub const SENDS: u32 = 1 << 2;
    pub const HEARS: u32 = 1 << 3;
}

/// What the program inside the chip is told.
pub(crate) mod order {
    pub const SLEEP: u8 = 0x30;
    pub const WAKE: u8 = 0x31;
    pub const CURRENT: u8 = 0x36;
    pub const LIGHTS: [u8; 3] = [0x52, 0x53, 0x54];
    pub const START: u8 = 0x72;
    pub const ANTENNA: u8 = 0x73;
    pub const CRYSTAL: u8 = 0x74;
    pub const BAND: u8 = 0x91;
}

const TABLE: u16 = 0x1800;
/// Which one of those that the chip knows is the network. The first ones are for others.
pub(crate) const NETWORK: u8 = 33;
/// How long each part takes at most to do what it is told.
const PATIENCE: u64 = 10;

impl<L: Link> Chip<L> {
    pub(crate) fn write_base(&mut self, at: u8, value: u8) -> Result<(), L::Error> {
        self.base(at, value, false)
    }

    pub(crate) fn read_base(&mut self, at: u8) -> Result<u8, L::Error> {
        self.base(at, 0, true)?;
        Ok(self.link.until(BASE, BASE_BUSY, 0, PATIENCE)? as u8)
    }

    fn base(&mut self, at: u8, value: u8, reads: bool) -> Result<(), L::Error> {
        const READS: u32 = 1 << 16;
        const IS_FAST: u32 = 1 << 19;
        self.link.until(BASE, BASE_BUSY, 0, PATIENCE)?;
        let order = u32::from(value) | u32::from(at) << 8 | if reads { READS } else { 0 };
        self.link.write(BASE, order | IS_FAST | BASE_BUSY)
    }

    pub(crate) fn change_base(&mut self, at: u8, cleared: u8, set: u8) -> Result<(), L::Error> {
        let value = self.read_base(at)?;
        self.write_base(at, value & !cleared | set)
    }

    pub(crate) fn write_radio(&mut self, at: u8, value: u8) -> Result<(), L::Error> {
        const WRITES: u32 = 1 << 16;
        self.link.until(RADIO, RADIO_BUSY, 0, PATIENCE)?;
        let order = u32::from(value) | u32::from(at) << 8;
        self.link.write(RADIO, order | WRITES | RADIO_BUSY)
    }

    pub(crate) fn read_radio(&mut self, at: u8) -> Result<u8, L::Error> {
        self.link.until(RADIO, RADIO_BUSY, 0, PATIENCE)?;
        self.link.write(RADIO, u32::from(at) << 8 | RADIO_BUSY)?;
        Ok(self.link.until(RADIO, RADIO_BUSY, 0, PATIENCE)? as u8)
    }

    pub(crate) fn change_radio(&mut self, at: u8, cleared: u8, set: u8) -> Result<(), L::Error> {
        let value = self.read_radio(at)?;
        self.write_radio(at, value & !cleared | set)
    }

    /// The radios of the first chips have a few large registers, each one with its number inside.
    pub(crate) fn write_old_radio(&mut self, value: u32) -> Result<(), L::Error> {
        const OLD: u16 = 0x1020;
        const BUSY: u32 = 1 << 31;
        self.link.until(OLD, BUSY, 0, PATIENCE)?;
        self.link.write(OLD, value & 0x1FFF_FFFF | BUSY)
    }

    /// Tells something to its program. If it is still with the previous thing, it is not told: nothing
    /// of this is needed for the rest to work.
    pub(crate) fn tell(&mut self, order: u8, number: u8, about: [u8; 2]) -> Result<(), L::Error> {
        const MAIL: u16 = 0x7010;
        const IS_FULL: u32 = 0xFF << 24;
        const ORDER: u16 = 0x404;
        match self.link.until(MAIL, IS_FULL, 0, PATIENCE) {
            Ok(_) => {}
            Err(Failure::Silent) => return Ok(()),
            Err(failure) => return Err(failure),
        }
        let [a, b] = about;
        self.link
            .write(MAIL, u32::from_le_bytes([a, b, number, 1]))?;
        self.link.write(ORDER, order.into())
    }

    /// Waits until the memory is not moving anything.
    pub(crate) fn wait_for_dma(&mut self) -> Result<(), L::Error> {
        const IS_BUSY: u32 = 1 << 1 | 1 << 3;
        const LONG: u64 = 1000;
        self.link.until(register::DMA, IS_BUSY, 0, LONG)?;
        Ok(())
    }

    pub(crate) fn stop_dma(&mut self) -> Result<(), L::Error> {
        const ALL: u32 = 0b1111;
        const WRITES_BACK: u32 = 1 << 6;
        self.link.change(register::DMA, ALL, WRITES_BACK)
    }

    /// Waits until the chip answers.
    pub(crate) fn wait_for_chip(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        for _ in 0..TRIES {
            if ![0, !0].contains(&self.link.read(register::WHO)?) {
                return Ok(());
            }
            self.link.sleep(1);
        }
        Err(Failure::Silent)
    }

    /// How the registers have to be before anything else.
    pub(crate) fn prepare_mac(&mut self) -> Result<(), L::Error> {
        let kind = self.which.kind;
        self.stop_dma()?;
        self.wait_for_chip()?;
        self.link.reset(kind)?;
        self.link.write(0x1408, 0x13F)?;
        self.link.write(0x140C, 0x8003)?;
        self.link.write(register::WORKS, 0)?;
        self.link.change(register::BEACONS, 0xF01F_FFFF, 1600)?;
        self.set_filter()?;
        self.link.change(0x1104, 0xFFFF, 2 << 8 | 9)?;
        if kind == Kind::Rt3290 {
            self.prepare_3290()?;
        }
        self.prepare_switches()?;
        self.link.change(0x1350, 0xFFFF_1FFF, 1 << 12 | 32)?;
        self.link.change(0x1348, 0xFF_FFF0, 0x0A_2090)?;
        self.set_row(3)?;
        self.link
            .change(register::LARGEST, 0xF_CFFF, 10 << 16 | 0x8000 | 3840)?;
        self.link
            .change(register::LIGHTS, 0x7F3F_FFFF, 0x7F03_1E46)?;
        self.link.write(0x40C, 0x1F3F_BF9F)?;
        // How many times the short ones and the long ones are tried, each time with a slower speed.
        self.link.change(0x134C, 0x7FFF_FFFF, 0x47D0_0407)?;
        self.link.change(0x1404, 0xDF, 0b111)?;
        // How what is sent is protected, by its kind: 802.11b, 802.11g, and 802.11n in four ways.
        const PROTECTION: [(u16, u32); 6] = [
            (0x1364, 0x0174_0003),
            (0x1368, 0x0174_0003),
            (0x136C, 0x0165_4004),
            (0x1370, 0x03E5_4084),
            (0x1374, 0x0165_4004),
            (0x1378, 0x03E5_4084),
        ];
        for (at, value) in PROTECTION {
            self.link.change(at, 0x07F7_FFFF, value)?;
        }
        if L::WAY == Way::Usb {
            self.link.write(0x408, 0xF4_0006)?;
            self.link.write(register::DMA, 3 << 4)?;
        }
        self.link.change(0x1340, 0xF_FFFF, 88 << 8 | 0x3F)?;
        let more = if kind == Kind::Rt5592 { 0x80 } else { 0 };
        self.link.write(0x1608, more | 2)?;
        self.link.change(0x1344, 0x1FF_FFFF, 0x0109_3107)?;
        self.link.write(0x1380, 0x0024_00CA)?;
        self.link.change(0x1100, 0x3FFF_FFFF, 0x33A4_1010)?;
        self.link.write(0x1204, 0b11)?;
        self.forget_others()?;
        match (L::WAY, kind) {
            (Way::Usb, _) => self.link.change(0x2A4, 0xFF, 30)?,
            // The first ones are not by PCI Express.
            (Way::Pci, _) if self.link.is_express() => self.link.change(0x2A4, 0xFF, 125)?,
            _ => {}
        }
        // Which speed is tried after each one: the previous one.
        self.link.write(0x1354, 0x6543_2100)?;
        self.link.write(0x1358, 0xEDCB_A988)?;
        self.link.write(0x135C, 0xEDCB_A988)?;
        self.link.change(0x1360, 0xFFFF, 0x2100)?;
        self.link.change(0x1040, 0x3F, 0)?;
        // They are emptied when they are read.
        for at in (0x1700..=0x1714).step_by(4) {
            self.link.read(at)?;
        }
        self.link.change(0x1128, 0xFFFF, 6 << 4)?;
        self.link.change(0x110C, 0x1F, 0x1F)
    }

    /// What the RT3290 has for sharing everything with Bluetooth.
    fn prepare_3290(&mut self) -> Result<(), L::Error> {
        const FUNCTION: u16 = 0x80;
        const IS_ON: u32 = 1 << 0;
        const ASKS_CLOCK: u32 = 1 << 4;
        const VOLTAGE: u16 = 0x20;
        const HAS_VOLTAGE: u32 = 1 << 31;
        if self.link.read(FUNCTION)? & IS_ON != 0 {
            self.link.change(FUNCTION, 0, ASKS_CLOCK)?;
        }
        if self.link.read(VOLTAGE)? & HAS_VOLTAGE == 0 {
            self.link.change(VOLTAGE, 0, HAS_VOLTAGE | 3 << 28)?;
        }
        self.link.change(0x38, 0x1FFF, 1 << 31 | 1 << 30 | 0x27)?;
        self.link.change(0x40, 0xFF << 24, 0x5E << 24)?;
        self.link.write(0x48, 0x0017_937F)?;
        self.link.change(0x50, 0b111 << 16, 1 << 16)
    }

    /// When each amplifier is turned on and off around what is sent.
    fn prepare_switches(&mut self) -> Result<(), L::Error> {
        const TIMES: u32 = 0x0008_0606;
        let which = self.which;
        let early = if self.fuse.is_tested { 0x2C } else { 0x0F };
        let (first, second, third) = match which.kind {
            Kind::Rt3290 => (0x404, 0, Some(0)),
            Kind::Rt3071 | Kind::Rt3090 | Kind::Rt3390 if which.is_early() => {
                (0x400, 0, Some(early))
            }
            Kind::Rt3071 | Kind::Rt3090 | Kind::Rt3390 => (0x400, 0, Some(0)),
            Kind::Rt3070 if which.version < version::RT3070_F => (0x400, 0, Some(0x2C)),
            Kind::Rt3070 => (0x400, TIMES, Some(0)),
            Kind::Rt3572 => (0x400, TIMES, None),
            Kind::Rt5390 | Kind::Rt5392 => (0x404, TIMES, Some(0)),
            Kind::Rt5592 => (0x404, 0, Some(0)),
            Kind::Rt2860 | Kind::Rt2872 => (0, TIMES, None),
        };
        self.link.write(0x1330, first)?;
        self.link.write(0x1334, second)?;
        third.map_or(Ok(()), |third| self.link.write(0x1338, third))
    }

    /// The most that goes out in a row, with the exponent that the network says. Each chip has its own
    /// limit.
    pub(crate) fn set_row(&mut self, theirs: u32) -> Result<(), L::Error> {
        const ROW: u32 = 0b11 << 12;
        let which = self.which;
        let own = match L::WAY {
            Way::Usb => 3,
            _ if which.is_from(Kind::Rt2872, version::RT2872_E)
                || which.is_before(Kind::Rt3070, version::RT3070_E) =>
            {
                2
            }
            _ => 1,
        };
        self.link.put(register::LARGEST, ROW, own.min(theirs))
    }

    /// When it is turned on, there is anything in the memory of the chip.
    fn forget_others(&mut self) -> Result<(), L::Error> {
        const ZEROS: [u8; 256] = [0; 256];
        const SHARED_KINDS: u16 = 0x7000;
        const KINDS: u16 = 0x6800;
        const STARTS: u16 = 0x6000;
        const OWN_BEACONS: [u16; 8] = [
            0x7800, 0x7A00, 0x7C00, 0x7E00, 0x7200, 0x7400, 0x5DC0, 0x5BC0,
        ];
        self.link.write_many(SHARED_KINDS, &ZEROS[..16])?;
        for at in (TABLE..).step_by(256).take(8) {
            self.link.write_many(at, &[0xFF; 256])?;
        }
        for at in (KINDS..).step_by(256).take(4) {
            self.link.write_many(at, &ZEROS)?;
        }
        for at in (STARTS..).step_by(256).take(8) {
            self.link.write_many(at, &ZEROS)?;
        }
        let size = crate::air::about(self.which.kind);
        for at in OWN_BEACONS {
            self.link.write_many(at, &ZEROS[..size])?;
        }
        Ok(())
    }

    /// Lets in what is for this computer and for everyone. The short frames, only when they say that
    /// others are not going to be sent again.
    fn set_filter(&mut self) -> Result<(), L::Error> {
        const FILTER: u16 = 0x1400;
        const WRONG: u32 = 0b1_0011;
        const FOR_OTHERS: u32 = 1 << 2;
        const REPEATED: u32 = 1 << 7;
        const SHORT: u32 = 0x3F00 | 1 << 16;
        const ALL: u32 = 0x1_FFFF;
        self.link
            .change(FILTER, ALL, WRONG | FOR_OTHERS | REPEATED | SHORT)
    }

    /// Who it is.
    pub(crate) fn introduce(&mut self) -> Result<(), L::Error> {
        const OWN: u16 = 0x1008;
        const ALL_OF_IT: u8 = 0xFF;
        const TIMES: u16 = 0x1118;
        self.link.put(register::BEACONS, 0b11 << 17, 1)?;
        self.link.change(TIMES, 0xFF_FFFF, 0x42_2010)?;
        let [a, b, c, d, e, f] = self.fuse.mac;
        self.link.write(OWN, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .write(OWN + 4, u32::from_le_bytes([e, f, ALL_OF_IT, 0]))
    }

    /// Whose frames it answers, or nobody's.
    pub(crate) fn set_network(&mut self, mac: Option<Mac>) -> Result<(), L::Error> {
        const OF: u16 = 0x1010;
        const KINDS: u16 = 0x6800 + NETWORK as u16 * 4;
        const IS_ONE: u8 = 0b11;
        let [a, b, c, d, e, f] = mac.unwrap_or_default();
        let last = if mac.is_some() { IS_ONE } else { 0 };
        self.link.write(OF, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .write(OF + 4, u32::from_le_bytes([e, f, last, 0]))?;
        let mut entry = [0xFF; 8];
        if let Some(mac) = mac {
            entry[..6].copy_from_slice(&mac);
            self.link.write(KINDS, 0)?;
        }
        self.link.write_many(TABLE + u16::from(NETWORK) * 8, &entry)
    }

    /// How everyone speaks in the network that it comes into.
    pub(crate) fn set_manners(&mut self, network: &Network, how: &Manners) -> Result<(), L::Error> {
        const OFDM_RATES: u32 = 0xFF0;
        self.link
            .put(0x1404, 1 << 4, u32::from(how.has_short_start))?;
        let care = if how.is_mixed { 2 } else { 0 };
        self.link.put(0x1368, 0b11 << 16, care)?;
        self.link.write(0x1408, OFDM_RATES | how.needed)?;
        self.link.write(0x140C, 0x8003)?;
        self.link.put(0x1104, 0xFF, how.slot)?;
        // The pause after something that was not understood: that before a frame, and an answer.
        let wait = 10 + (10 + 2 * how.slot) + 304;
        self.link.put(0x1100, 0x1FF << 20, wait)?;
        let interval = u32::from(network.interval) * 16;
        self.link.put(register::BEACONS, 0xFFFF, interval)?;

        const NOT_ALL: u16 = 1;
        const SOME_OLD: u16 = 3;
        const WIDE: u16 = 2;
        const SOME_CANNOT: u16 = 1 << 2;
        let kind = how.protection & 0b11;
        let has_old = [NOT_ALL, SOME_OLD].contains(&kind);
        let is_slow = has_old && how.is_mixed;
        let cannot = how.protection & SOME_CANNOT != 0;
        for (at, is_wide, is_other) in [
            (0x136C, false, false),
            (0x1370, true, false),
            (0x1374, false, true),
            (0x1378, true, true),
        ] {
            const SLOW: u32 = 0x0003;
            let rate = match is_wide {
                _ if is_slow => SLOW,
                true => 0x4084,
                false => 0x4004,
            };
            let is_protected = has_old || is_wide && kind == WIDE || is_other && cannot;
            let value = u32::from(is_protected) << 16 | rate;
            self.link.change(at, 0x3_FFFF, value)?;
        }
        Ok(())
    }

    /// How long each kind of traffic waits: the usual one, that of the background, that of video and
    /// that of voice.
    pub(crate) fn set_waits(&mut self, waits: [Wait; 4]) -> Result<(), L::Error> {
        const MOST: u16 = 0x220;
        const WAITS: u16 = 0x1300;
        // Voice goes first, then video, the usual one and that of the background.
        for (queue, wait) in [waits[3], waits[2], waits[0], waits[1]]
            .into_iter()
            .enumerate()
        {
            let at = queue as u16;
            let slots = u32::from(wait.slots) & 0xF;
            let least = (u32::from(wait.least) + 1).ilog2() & 0xF;
            let longest = (u32::from(wait.longest) + 1).ilog2() & 0xF;
            let half = 0xFFFF << (queue % 2 * 16);
            self.link.put(MOST + 4 * (at / 2), half, wait.most.into())?;
            let nibble = 0xF << (queue * 4);
            self.link.put(0x214, nibble, slots)?;
            self.link.put(0x218, nibble, least)?;
            self.link.put(0x21C, nibble, longest)?;
            let most = u32::from(wait.most) & 0xFF;
            self.link.change(
                WAITS + 4 * at,
                0xF_FFFF,
                longest << 16 | least << 12 | slots << 8 | most,
            )?;
        }
        Ok(())
    }

    /// With which antennas it sends and hears.
    pub(crate) fn set_antennas(&mut self, band: Band) -> Result<(), L::Error> {
        const SENDS: u8 = 0b11 << 3;
        const HEARS: u8 = 0b11 << 3;
        const CONVERTER: u8 = 0b11;
        let is_five = band != Band::Two;
        let is_shared = self.which.kind == Kind::Rt3572 && self.fuse.is_shared;
        let (mut first, mut third) = (self.read_base(1)?, self.read_base(3)?);
        if is_shared {
            self.share_antennas(is_five)?;
        }
        let sends = match self.fuse.sends {
            1 => 0,
            _ if is_shared => 1,
            _ => 2,
        };
        first = first & !SENDS | sends << 3;
        third &= !HEARS;
        match self.fuse.hears {
            1 if self.fuse.chooses_antenna => {
                self.choose_antenna(self.fuse.hears_with_second)?;
            }
            1 => {}
            _ if is_shared => {
                third = third & !CONVERTER | 1 | u8::from(is_five) << 3;
                self.choose_antenna(true)?;
            }
            _ => third |= 1 << 3,
        }
        self.write_base(3, third)?;
        self.write_base(1, first)
    }

    /// The RT3572 with Bluetooth has each band in an antenna.
    fn share_antennas(&mut self, is_five: bool) -> Result<(), L::Error> {
        const GREEN: u32 = 0b11 << 26;
        const RED: u32 = 0b11 << 24;
        const IS_POSITIVE: u32 = 1 << 30;
        const LAST_OF_ITS_OWN: u8 = 0x40;
        let both = if is_five { 0b11 } else { 0 };
        self.link.change(register::SWITCHES, 0b11, both)?;
        let lights = self.link.read(register::LIGHTS)?;
        let wanted = if lights & IS_POSITIVE != 0 {
            GREEN
        } else {
            RED
        };
        if lights & (GREEN | RED) == wanted {
            return Ok(());
        }
        match self.fuse.light() {
            1..=LAST_OF_ITS_OWN => {
                let both = (wanted >> 24) as u8;
                self.tell(order::BAND, 0xFF, [both, 1])
            }
            _ => self
                .link
                .write(register::LIGHTS, lights & !(GREEN | RED) | wanted),
        }
    }

    fn choose_antenna(&mut self, is_second: bool) -> Result<(), L::Error> {
        const CLOCK: u32 = 1 << 0;
        const INSIDE: u16 = 0x04;
        match L::WAY {
            Way::Usb => self.tell(order::ANTENNA, 0xFF, [u8::from(!is_second), 0])?,
            Way::Pci => self.link.put(INSIDE, CLOCK, u32::from(!is_second))?,
        }
        self.link
            .change(register::PINS, 1 << 11 | 1 << 3, u32::from(is_second) << 3)
    }
}

const BASE: u16 = 0x101C;
const BASE_BUSY: u32 = 1 << 17;
const RADIO: u16 = 0x500;
const RADIO_BUSY: u32 = 1 << 17;

/// How a network wants its members to speak.
pub(crate) struct Manners {
    pub has_short_start: bool,
    /// There are some of 802.11b, and what is faster has to be announced.
    pub is_mixed: bool,
    /// The speeds that everyone has to know, from those of 802.11b on.
    pub needed: u32,
    pub slot: u32,
    /// What it says of those that do not know 802.11n.
    pub protection: u16,
}
