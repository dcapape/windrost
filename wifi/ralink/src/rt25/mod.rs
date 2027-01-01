//! The first ones, which do not need any program: the RT2570 by USB, which is in the adapters with an
//! RT2571 or an RT2572 without a W, the RT2560 by PCI, and the RT2460, also by PCI and only for
//! 802.11b. By PCI both have nearly the same registers; by USB they are others, of 16 bits.
//!
//! What ends in `_25` is for all of them.

pub(crate) mod air;
pub(crate) mod fuse;
mod tables;

use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::Manners;
use crate::model::Model;
use crate::rates::Rates;
use crate::rt73::Rt73;
use crate::start::Step;
use crate::watch::is_time;
use crate::{Failure, Result};
use alloc::vec::Vec;
use fuse::{Fuse, Radio};
use wifi::element::{self, kind as piece};
use wifi::frame::kind;
use wifi::{Band, Channel, Mac};
use wifi_card::network::{self, Wait};

/// By USB.
mod usb {
    pub const WHO: u16 = 0x400;
    pub const RESETS: u16 = 0x402;
    pub const OWN: u16 = 0x404;
    pub const NETWORK: u16 = 0x40A;
    pub const LARGEST: u16 = 0x410;
    pub const SLOT: u16 = 0x414;
    pub const STATE: u16 = 0x422;
    pub const WAKES_ALONE: u16 = 0x424;
    pub const PINS: u16 = 0x426;
    pub const LIGHTS: u16 = 0x428;
    pub const HEARS: u16 = 0x444;
    pub const ANSWERS: u16 = 0x454;
    pub const RATES: u16 = 0x456;
    pub const INTERVAL: u16 = 0x464;
    pub const BEACONS: u16 = 0x466;
    pub const BASE: u16 = 0x4CE;
    pub const BASE_STATE: u16 = 0x4D0;
    pub const RADIO: u16 = 0x4D2;
    /// Those that arrived at once, those that were sent again, and those that did not arrive.
    pub const SENT: [u16; 3] = [0x4EE, 0x4F0, 0x4F2];
}

/// And by PCI.
mod pci {
    pub const WHO: u16 = 0x00;
    pub const RESETS: u16 = 0x04;
    pub const OWN: u16 = 0x0C;
    pub const NETWORK: u16 = 0x14;
    pub const SILENT: u16 = 0x20;
    pub const LARGEST: u16 = 0x24;
    pub const TRIES: u16 = 0x2C;
    pub const INTERVAL: u16 = 0x30;
    pub const BEACONS: u16 = 0x38;
    pub const PAUSES: u16 = 0x48;
    pub const WAKES_ALONE: u16 = 0x50;
    pub const HEARS: u16 = 0x80;
    pub const RATES: u16 = 0x9C;
    pub const WRONG: u16 = 0xA0;
    pub const NOISE: u16 = 0xB8;
    pub const POWER: u16 = 0xC4;
    pub const STATE: u16 = 0xD8;
    pub const BASE: u16 = 0xF0;
    pub const RADIO: u16 = 0xF4;
    pub const LIGHTS: u16 = 0xF8;
    pub const PINS: u16 = 0x120;
}

/// Stops hearing.
const IS_DEAF: u32 = 1 << 0;
/// How long each part takes at most to do what it is told.
const PATIENCE: u64 = 10;
/// Those of the radio with which it is tuned.
const TUNES_FIRST: u32 = 1 << 17;
const TUNES_THIRD: u32 = 1 << 8;

/// What is known of the chip, apart from what is the same as with the next ones.
pub(crate) struct Rt25 {
    pub fuse: Fuse,
    version: u16,
    /// How much what is heard is amplified when only the noise decides it.
    kept: u8,
    /// How many seconds it has been where it is.
    seconds: u32,
    /// How many times in a row it has not said anything of what was sent.
    mute: u32,
}

impl Rt25 {
    pub const NEW: Self = Self {
        fuse: Fuse::EMPTY,
        version: 0,
        kept: 0x40,
        seconds: 0,
        mute: 0,
    };

    /// It does not seem to count what is sent.
    fn is_mute(&self) -> bool {
        const MANY: u32 = 10;
        self.mute >= MANY
    }
}

/// The fastest one that is usually heard with that strength.
fn speed_for(signal: i8) -> u16 {
    let number = match signal {
        -65.. => 7,
        -67..=-66 => 6,
        -71..=-68 => 5,
        -75..=-72 => 4,
        -79..=-76 => 3,
        -82..=-80 => 2,
        _ => return speed::OLDEST | 1,
    };
    speed::OLD | number
}

/// How much what is heard is amplified by the RT2560 from now on, and what it is when only the noise
/// decides it. `signal` is that of the network, if it is in one.
fn next_level(before: u8, kept: u8, signal: Option<i8>, noise: u32, seconds: u32) -> (u8, u8) {
    const MUCH: u32 = 512;
    const LITTLE: u32 = 100;
    /// From here on it is not the noise that has decided it.
    const NEAR: u8 = 0x41;
    match signal {
        // What is heard so weakly would seem to be noise.
        Some(..-80) if seconds > 20 => return (if before >= NEAR { kept } else { before }, kept),
        Some(-58..) => return (0x50, kept),
        Some(-74..) => return (NEAR, kept),
        Some(_) if before >= NEAR => return (kept, kept),
        _ => {}
    }
    let level = match noise {
        _ if noise > MUCH && before < 0x40 => before + 1,
        _ if noise < LITTLE && before > 0x32 => before - 1,
        _ => return (before, kept),
    };
    (level, level.min(0x40))
}

/// What an RT2460 says that it can do: it does not understand what is faster than 802.11b.
pub(crate) fn only_oldest(frame: &mut Vec<u8>) {
    const BEFORE: usize = 24;
    let start = match frame.first() {
        Some(&kind::PROBE) => BEFORE,
        // What it can do and how often it listens, and in the second one, where it was before.
        Some(0x00) => BEFORE + 4,
        Some(0x20) => BEFORE + 10,
        _ => return,
    };
    let Some(elements) = frame.get(start..) else {
        return;
    };
    let mut own = Vec::new();
    for one in element::read(elements) {
        if ![piece::RATES, piece::MORE_RATES].contains(&one.kind) {
            element::write(&mut own, one.kind, one.body);
            continue;
        }
        let is_known = |rate: &u8| [2, 4, 11, 22].contains(&(rate & 0x7F));
        let rates: Vec<u8> = one.body.iter().copied().filter(is_known).collect();
        if !rates.is_empty() {
            element::write(&mut own, one.kind, &rates);
        }
    }
    frame.truncate(start);
    frame.extend(own);
}

impl<L: Link> Chip<L> {
    fn is_usb_25(&self) -> bool {
        self.model == Model::Rt2570
    }

    fn is_oldest(&self) -> bool {
        self.model == Model::Rt2460
    }

    fn hears_at(&self) -> u16 {
        if self.is_usb_25() {
            usb::HEARS
        } else {
            pci::HEARS
        }
    }

    pub(crate) fn identify_25(&mut self) -> Result<(), L::Error> {
        let is_usb = self.is_usb_25();
        let value = self.link.read(if is_usb { usb::WHO } else { pci::WHO })?;
        if value == !0 || [0, 0xFFFF].contains(&(value & 0xFFFF)) {
            return Err(Failure::Silent);
        }
        let version = value as u16;
        let is_known = match self.model {
            Model::Rt2570 => version <= 0xF,
            Model::Rt2560 => (2..=4).contains(&version),
            _ => true,
        };
        if !is_known {
            return Err(Failure::Model(value));
        }
        self.oldest.version = version;
        Ok(())
    }

    pub(crate) fn start_25(&mut self) -> Result<(), L::Error> {
        self.step = Step::FindOut;
        let inside = self.link.read_inside(None)?;
        self.oldest = Rt25 {
            fuse: Fuse::read(&inside, self.spare, self.model)?,
            version: self.oldest.version,
            ..Rt25::NEW
        };
        self.old = Rt73::NEW;
        self.fuse.mac = self.oldest.fuse.mac;
        self.step = Step::Prepare;
        if self.is_usb_25() {
            self.prepare_usb_25()?;
        } else {
            // Nobody would attend to it if it interrupted.
            self.link.change(pci::SILENT, 0, 0x79)?;
            self.link.open()?;
            self.prepare_pci_25()?;
        }
        self.step = Step::Radio;
        self.prepare_baseband_25()?;
        // By PCI the pin does not say anything before.
        if !self.is_allowed_25()? {
            return Err(Failure::SwitchedOff);
        }
        self.introduce_25()?;
        self.light_25(true)?;
        self.go_25(Channel {
            band: Band::Two,
            number: 1,
        })?;
        self.step = Step::Ready;
        Ok(())
    }

    fn is_allowed_25(&mut self) -> Result<bool, L::Error> {
        if !self.oldest.fuse.has_switch {
            return Ok(true);
        }
        let (at, pin) = match self.is_usb_25() {
            true => (usb::PINS, 1 << 7),
            false => (pci::PINS, 1 << 0),
        };
        Ok(self.link.read(at)? & pin != 0)
    }

    fn light_25(&mut self, is_on: bool) -> Result<(), L::Error> {
        let (at, light) = match self.is_usb_25() {
            true => (usb::LIGHTS, 1 << 1),
            false => (pci::LIGHTS, 1 << 16),
        };
        self.link.change(at, light, if is_on { light } else { 0 })
    }

    fn prepare_usb_25(&mut self) -> Result<(), L::Error> {
        const RESETS: u32 = 0b11;
        const IS_READY: u32 = 1 << 2;
        const LARGEST: u32 = 2432;
        const VERSION_C: u16 = 3;
        // The pin of the switch.
        self.link.change(usb::PINS, 1 << 8, 0)?;
        self.link.begin()?;
        self.link.change(usb::HEARS, 0, IS_DEAF)?;
        self.link.write(0x41A, 0x1111)?;
        self.link.write(0x41C, 0x1E11)?;
        self.link.change(usb::RESETS, IS_READY, RESETS)?;
        self.link.change(usb::RESETS, IS_READY | RESETS, 0)?;
        // Which registers of the baseband say what is written before each frame.
        for (at, [first, second]) in [
            (0x44A, [13 | 0x80, 12 | 0x80]),
            (0x44C, [10 | 0x80, 11 | 0x80]),
            (0x44E, [7 | 0x80, 6 | 0x80]),
            (0x450, [5 | 0x80, 0]),
        ] {
            self.link.write(at, first | second << 8)?;
        }
        self.link.change(usb::BEACONS, 0x1F, 0)?;
        self.link.write(0x46A, 0xE78F)?;
        self.link.write(0x412, 0xFF1D)?;
        self.wake_25()?;
        self.link.change(usb::RESETS, RESETS, IS_READY)?;
        match self.oldest.version {
            VERSION_C.. => self.link.change(0x4C4, 1 << 1, 0)?,
            _ => self.link.write(0x4C4, 3 << 12 | 1 << 1)?,
        }
        self.link.write(0x416, 2)?;
        self.link.write(0x42C, 0x53)?;
        self.link.write(0x41E, 0x1EE)?;
        self.link.write(0x420, 0)?;
        self.link.put(usb::LARGEST, 0xFFF, LARGEST)?;
        // It does not know any key.
        self.link.change(0x440, 0x1FFF, 24 << 3)?;
        self.link.put(usb::WAKES_ALONE, 0xFF, 90)?;
        self.link.change(0x4C8, 0, 1)?;
        self.link.change(0x442, 0, 1 << 15)
    }

    fn prepare_pci_25(&mut self) -> Result<(), L::Error> {
        const RESETS: u32 = 1 << 0;
        const RESETS_BASE: u32 = 1 << 1;
        const IS_READY: u32 = 1 << 2;
        const LARGEST: u32 = 2432 / 128;
        let is_oldest = self.is_oldest();
        let or = |oldest: u32, other: u32| if is_oldest { oldest } else { other };
        let which = |all: [u8; 4]| u32::from_le_bytes(all.map(|one| one | 0x80));
        self.link.write(0xC8, 0x0002_0002)?;
        self.link.write(0xCC, 2)?;
        self.link.write(0xD0, or(0x0002_3F20, 0x0002_0002))?;
        self.link.write(0xD4, 2)?;
        self.link.change(0xDC, 0x7_FFFF, 63 << 8 | 33)?;
        self.link.put(pci::LARGEST, 0xF80, LARGEST)?;
        if !is_oldest {
            // What each frame waits goes with it.
            self.link.change(pci::TRIES, 1 << 13, 0)?;
        }
        self.link.change(pci::BEACONS, 0xFFFF_FF7F, 0)?;
        self.link.write(pci::NOISE, or(0x3F08_0000, 0))?;
        if is_oldest {
            self.link
                .write(0x98, u32::from_le_bytes([133, 134, 136, 135]))?;
            self.link
                .change(0x90, 0xFF_FFFF, which([3, 32, 36, 0]) & 0xFF_FFFF)?;
        } else {
            self.link.write(0x98, which([10, 11, 13, 12]))?;
            // How long the answers to each speed last.
            for (at, own) in [
                (0x14C, [10, 20, 56, 112]),
                (0x150, [45, 37, 33, 29]),
                (0x154, [29, 25, 25, 25]),
            ] {
                self.link.write(at, u32::from_le_bytes(own))?;
            }
            self.link.write(0x90, which([47, 51, 42, 51]))?;
            // How it uses the bus.
            self.link.change(0x8C, 0x3FF, 0x3B8)?;
        }
        self.link.write(pci::POWER, 0x3F3B_3100)?;
        if is_oldest {
            self.link.change(pci::PINS, 0, 1 << 8)?;
        } else {
            self.link.write(pci::PINS, 0xFF00)?;
            self.link.write(0x138, 0xF0)?;
        }
        self.wake_25()?;
        self.link.write(0xE0, or(0x0021_7223, 0x0021_3223))?;
        self.link.write(0xE4, 0x0023_5518)?;
        self.link.put(0x134, 0xFF, 64)?;
        self.link
            .write(0xE8, u32::from_le_bytes([17, 154, 0, 154]))?;
        if !is_oldest {
            self.link.write(0x15C, 0x8218_8200)?;
            self.link.write(0x110, 0x20)?;
        }
        self.link
            .change(pci::RESETS, RESETS_BASE | IS_READY, RESETS)?;
        self.link.change(pci::RESETS, RESETS, IS_READY)?;
        // What it has counted is lost when it is read.
        self.link.read(pci::WRONG)?;
        self.link.read(0xBC)?;
        Ok(())
    }

    fn wake_25(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        const AWAKE: u32 = 0b1111 << 1;
        const NOW: u32 = 1 << 0;
        const SLEEPS: u32 = 1 << 9;
        const IS_AWAKE: u32 = 0b1111 << 5;
        let (at, order, each) = if self.is_usb_25() {
            self.link.write(usb::STATE, AWAKE)?;
            (usb::STATE, AWAKE | NOW, 30)
        } else {
            let before = self.link.read(pci::STATE)?;
            (pci::STATE, before & !SLEEPS | AWAKE | NOW, 10)
        };
        self.link.write(at, order)?;
        for _ in 0..TRIES {
            if self.link.read(at)? & IS_AWAKE == IS_AWAKE {
                return Ok(());
            }
            self.link.write(at, order)?;
            self.link.sleep(each);
        }
        Err(Failure::Silent)
    }

    fn write_base_25(&mut self, at: u8, value: u8) -> Result<(), L::Error> {
        let order = u32::from(at) << 8 | u32::from(value);
        if self.is_usb_25() {
            self.link.until(usb::BASE_STATE, 1, 0, PATIENCE)?;
            return self.link.write(usb::BASE, order);
        }
        const IS_BUSY: u32 = 1 << 15;
        const WRITES: u32 = 1 << 16;
        self.link.until(pci::BASE, IS_BUSY, 0, PATIENCE)?;
        self.link.write(pci::BASE, order | IS_BUSY | WRITES)
    }

    fn read_base_25(&mut self, at: u8) -> Result<u8, L::Error> {
        /// By PCI this same one says that it is busy.
        const READS: u32 = 1 << 15;
        let order = u32::from(at) << 8 | READS;
        if self.is_usb_25() {
            self.link.until(usb::BASE_STATE, 1, 0, PATIENCE)?;
            self.link.write(usb::BASE, order)?;
            self.link.until(usb::BASE_STATE, 1, 0, PATIENCE)?;
            return Ok(self.link.read(usb::BASE)? as u8);
        }
        self.link.until(pci::BASE, READS, 0, PATIENCE)?;
        self.link.write(pci::BASE, order)?;
        Ok(self.link.until(pci::BASE, READS, 0, PATIENCE)? as u8)
    }

    fn write_radio_25(&mut self, value: u32) -> Result<(), L::Error> {
        const BITS: u32 = 20;
        if self.is_usb_25() {
            const IS_BUSY: u32 = 1 << 15;
            let more = usb::RADIO + 2;
            self.link.until(more, IS_BUSY, 0, PATIENCE)?;
            self.link.write(usb::RADIO, value & 0xFFFF)?;
            let high = value >> 16 & 0xFF;
            return self.link.write(more, high | BITS << 8 | IS_BUSY);
        }
        const IS_BUSY: u32 = 1 << 31;
        self.link.until(pci::RADIO, IS_BUSY, 0, PATIENCE)?;
        self.link
            .write(pci::RADIO, value & 0xFF_FFFF | BITS << 24 | IS_BUSY)
    }

    fn prepare_baseband_25(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        let mut tries = 0;
        while [0, 0xFF].contains(&self.read_base_25(0)?) {
            tries += 1;
            if tries >= TRIES {
                return Err(Failure::Silent);
            }
            self.link.sleep(1);
        }
        let table = match self.model {
            Model::Rt2570 => &tables::BASE_USB[..],
            Model::Rt2560 => &tables::BASE_PCI,
            _ => &tables::BASE_OLDEST,
        };
        let own: Vec<_> = self.oldest.fuse.base().collect();
        for (at, value) in table.iter().copied().chain(own) {
            self.write_base_25(at, value)?;
        }
        Ok(())
    }

    /// Who it is and what it hears, and how it speaks until it is in a network.
    fn introduce_25(&mut self) -> Result<(), L::Error> {
        /// The broken ones, those of control, those for others, those for the network and those of
        /// another version.
        const OUT: u32 = 0b11_1111 << 1;
        const FOR_MANY: u32 = 0b11 << 9;
        const FOLLOWS: u32 = 1 << 1;
        /// How long the beginning of a beacon and its header last.
        const BEACON: u32 = 144 + 96;
        self.write_address_25(true, self.oldest.fuse.mac)?;
        self.set_network_25(None)?;
        let hears = self.hears_at();
        self.link.change(hears, FOR_MANY, OUT)?;
        if self.is_usb_25() {
            self.link.change(usb::WAKES_ALONE, 1 << 15, 0)?;
            self.link.write(0x468, BEACON >> 6)?;
            self.link.change(usb::INTERVAL, 0xF, 0)?;
            self.link.change(usb::BEACONS, 0b11 << 1, FOLLOWS)?;
        } else {
            const LONG: u32 = 4 << 16;
            const SHORT: u32 = 7 << 24;
            self.link.change(pci::WAKES_ALONE, 1 << 24, 0)?;
            self.link.put(0x130, 0xFFFF, BEACON)?;
            if !self.is_oldest() {
                self.link.put(0x130, 0xF << 16, 5)?;
            }
            self.link.change(pci::BEACONS, 0b11 << 1, FOLLOWS)?;
            self.link.change(pci::TRIES, 0xFFFF << 16, SHORT | LONG)?;
        }
        let manners = Manners {
            has_short_start: false,
            is_mixed: false,
            needed: 0,
            slot: 20,
            protection: 0,
        };
        self.set_manners_25(&manners, 0)?;
        self.set_waits_25(network::waits(&[], false))
    }

    fn write_address_25(&mut self, is_own: bool, mac: Mac) -> Result<(), L::Error> {
        let [a, b, c, d, e, f] = mac;
        if self.is_usb_25() {
            let at = if is_own { usb::OWN } else { usb::NETWORK };
            return self.link.write_many(at, &mac);
        }
        let at = if is_own { pci::OWN } else { pci::NETWORK };
        self.link.write(at, u32::from_le_bytes([a, b, c, d]))?;
        self.link.write(at + 4, u32::from_le_bytes([e, f, 0, 0]))
    }

    pub(crate) fn set_network_25(&mut self, mac: Option<Mac>) -> Result<(), L::Error> {
        self.write_address_25(false, mac.unwrap_or_default())?;
        self.old.forget_speed();
        self.oldest.mute = 0;
        let at = if self.is_usb_25() {
            usb::RATES
        } else {
            pci::RATES
        };
        self.link.write(at, KNOWN_BY_ALL)
    }

    pub(crate) fn set_manners_25(&mut self, how: &Manners, interval: u16) -> Result<(), L::Error> {
        /// Before an answer.
        const PAUSE: u32 = 10;
        let is_oldest = self.is_oldest();
        let needed = match how.needed & if is_oldest { KNOWN_BY_ALL } else { !0 } {
            0 => KNOWN_BY_ALL,
            needed => needed,
        };
        let interval = u32::from(interval);
        // What it waits before it speaks, and after something that was not understood.
        let usual = PAUSE + 2 * how.slot;
        let long = PAUSE + usual + 304;
        if self.is_usb_25() {
            let start = u32::from(how.has_short_start) << 2;
            self.link.change(usb::ANSWERS, 1 << 2, start)?;
            self.link.write(usb::RATES, needed)?;
            self.link.put(usb::INTERVAL, 0xFFF0, interval * 4)?;
            self.link.write(usb::SLOT, how.slot)?;
            self.link.write(usb::SLOT + 2, PAUSE)?;
            return self.link.write(usb::SLOT + 4, long);
        }
        const TIME_PLACE: u32 = 24 << 18;
        const ANSWERS: u32 = 1 << 24;
        let [patience, lasts] = if is_oldest {
            [0x1FF, 0x13A]
        } else {
            [0x162, 0xA2]
        };
        self.link.change(
            0x64,
            0x1FF_FFFF,
            patience | lasts << 9 | TIME_PLACE | ANSWERS,
        )?;
        // How its answers are announced with each speed, and how long they last.
        let start = u32::from(how.has_short_start) << 3;
        for (at, signal, service, lasts) in [
            (0x13C, 0, 0x04, 112),
            (0x140, 1 | start, 0x04, 56),
            (0x144, 2 | start, 0x04, 20),
            (0x148, 3 | start, 0x84, 10),
        ] {
            self.link.write(at, signal | service << 8 | lasts << 16)?;
        }
        self.link.write(pci::RATES, needed)?;
        self.link.put(pci::TRIES, 0x1F00, how.slot)?;
        let two = (PAUSE + how.slot) << 16 | PAUSE;
        self.link.change(pci::PAUSES, 0x1F_01FF, two)?;
        self.link.write(pci::PAUSES + 4, long << 16 | usual)?;
        let half = (interval * 16) & 0xFFFF;
        self.link.write(pci::INTERVAL, half << 16 | half)
    }

    /// In the order in which the network says them. They go with each frame, except with the RT2460,
    /// where all of them wait as the usual ones.
    pub(crate) fn set_waits_25(&mut self, waits: [Wait; 4]) -> Result<(), L::Error> {
        const USUAL: u8 = 2;
        self.old.keep_waits(waits);
        if !self.is_oldest() {
            return Ok(());
        }
        let [_, least, longest] = self.old.waits(USUAL).map(u32::from);
        self.link.change(pci::TRIES, 0xFF, longest << 4 | least)
    }

    /// Goes to a channel. Meanwhile it does not hear.
    pub(crate) fn go_25(&mut self, channel: Channel) -> Result<(), L::Error> {
        let hears = self.hears_at();
        self.link.change(hears, 0, IS_DEAF)?;
        self.tune_25(channel)?;
        self.set_antenna_25()?;
        self.channel = Some(channel);
        self.level_25()?;
        self.link.change(hears, IS_DEAF, 0)
    }

    pub(crate) fn can_tune_25(&self, number: u8) -> bool {
        (1..=14).contains(&number)
    }

    /// How much what is heard is amplified at first.
    fn level_25(&mut self) -> Result<(), L::Error> {
        const USUAL: u8 = 0x48;
        self.oldest.seconds = 0;
        match self.model {
            Model::Rt2570 => {
                let starts = self.oldest.fuse.starts;
                for (at, value) in [24, 25, 61, 17].into_iter().zip(starts) {
                    self.write_base_25(at, value)?;
                }
                Ok(())
            }
            Model::Rt2560 => {
                (self.old.level, self.oldest.kept) = (USUAL, Rt25::NEW.kept);
                self.write_base_25(17, USUAL)
            }
            _ => self.write_base_25(13, 0x08),
        }
    }

    fn tune_25(&mut self, channel: Channel) -> Result<(), L::Error> {
        let place = usize::from(channel.number).wrapping_sub(1);
        let fuse = &self.oldest.fuse;
        let table = fuse.radio.channels(self.model);
        let known = table.get(place).filter(|_| channel.band == Band::Two);
        let own = *known.ok_or(Failure::Nonsense)?;
        if self.is_oldest() {
            return self.tune_oldest(place, own);
        }
        /// In dBm, which is what the numbers of these chips are more or less.
        const ALLOWED: u8 = 20;
        const POWER: u32 = 0x3E00;
        let radio = fuse.radio;
        let power = u32::from(fuse.power(place).min(ALLOWED));
        let [first, second, third, fourth] = own;
        let third = third & !POWER | power << 9;
        if self.is_usb_25() {
            // The one of channel 11 does not look like the others, but that is how the maker has it.
            if radio == Radio::Rf2525E {
                self.write_radio_25(tables::HALF_USB[place])?;
                self.write_radio_25(fourth)?;
            }
            return self.write_all_25([first, second, third, fourth]);
        }
        // The first number of the RF2523 stays as it is.
        let changes = radio != Radio::Rf2523;
        let tuning = if changes { first | TUNES_FIRST } else { first };
        if radio == Radio::Rf2525 {
            let half = tables::HALF_PCI[place];
            self.write_all_25([tuning, half, third | TUNES_THIRD, fourth])?;
        }
        self.write_all_25([tuning, second, third | TUNES_THIRD, fourth])?;
        // The last one, which is only used in Japan, has a filter of its own.
        const IN_JAPAN: u8 = 1 << 3;
        let filter = if channel.number == 14 { IN_JAPAN } else { 0 };
        self.write_base_25(70, 0x46 | filter)?;
        self.link.sleep(1);
        if changes {
            self.write_radio_25(first & !TUNES_FIRST)?;
        }
        self.write_radio_25(third & !TUNES_THIRD)?;
        self.link.read(pci::WRONG)?;
        Ok(())
    }

    fn write_all_25(&mut self, all: [u32; 4]) -> Result<(), L::Error> {
        for value in all.into_iter().filter(|&value| value != 0) {
            self.write_radio_25(value)?;
        }
        Ok(())
    }

    fn tune_oldest(&mut self, place: usize, own: [u32; 4]) -> Result<(), L::Error> {
        /// The RF2421 is only tuned after it has been told something that cannot be.
        const WRONG: u32 = 0x000C_2A32;
        let power = self.oldest.fuse.power_oldest(place);
        let [first, second, third, _] = own;
        let tuning = |second| [first | TUNES_FIRST, second, third | TUNES_THIRD, 0];
        self.write_all_25(tuning(second))?;
        if self.oldest.fuse.radio == Radio::Rf2421 {
            self.write_all_25(tuning(WRONG))?;
            self.link.sleep(1);
            self.write_all_25(tuning(second))?;
            self.link.sleep(1);
            self.write_radio_25(first & !TUNES_FIRST)?;
            self.write_radio_25(third & !TUNES_THIRD)?;
            self.link.read(pci::WRONG)?;
        }
        self.write_base_25(3, power)
    }

    fn set_antenna_25(&mut self) -> Result<(), L::Error> {
        let fuse = &self.oldest.fuse;
        let [sends, hears] = [fuse.sends, fuse.hears].map(|one| one.number());
        let radio = fuse.radio;
        if self.is_oldest() {
            let fourth = self.read_base_25(4)? & !0b110 | hears << 1;
            let first = self.read_base_25(1)? & !0b11 | sends;
            self.write_base_25(4, fourth)?;
            return self.write_base_25(1, first);
        }
        // These two have the halves of what they send the other way round.
        const IS_TURNED: u8 = 1 << 2;
        let is_turned = matches!(radio, Radio::Rf2525E | Radio::Rf5222);
        let turned = if is_turned { IS_TURNED } else { 0 };
        let mut sending = self.read_base_25(2)? & !0b11 | sends;
        sending |= turned;
        let mut hearing = self.read_base_25(14)? & !0b11 | hears;
        if radio == Radio::Rf2525E {
            hearing &= !IS_TURNED;
        }
        self.write_base_25(2, sending)?;
        self.write_base_25(14, hearing)?;
        let own = u32::from(sends | turned);
        if self.is_usb_25() {
            self.link.change(0x4CA, 0b111, own)?;
            return self.link.change(0x4CC, 0b111, own);
        }
        self.link
            .change(0x15C, 0b111 << 16 | 0b111, own << 16 | own)
    }

    pub(crate) fn look_after_25(&mut self) -> Result<(), L::Error> {
        let now = self.link.now();
        if is_time(&mut self.watch.switched, now, 1000) && !self.is_allowed_25()? {
            return Err(Failure::SwitchedOff);
        }
        if self.model != Model::Rt2560 || self.oldest.fuse.is_fixed || self.is_searching() {
            return Ok(());
        }
        if !is_time(&mut self.watch.tuned, now, 1000) {
            return Ok(());
        }
        const VERSION_D: u16 = 4;
        self.oldest.seconds = self.oldest.seconds.saturating_add(1);
        let seconds = self.oldest.seconds;
        let noise = self.link.read(pci::NOISE)? & 0xFFFF;
        let is_last = self.oldest.version >= VERSION_D;
        // If the first ones went on with it, the chip would get stuck.
        if !is_last && self.is_in() && seconds > 20 {
            return Ok(());
        }
        let is_there = is_last && self.is_in();
        let signal = is_there.then(|| self.watch.signal().unwrap_or(-128));
        let before = self.old.level;
        let (level, kept) = next_level(before, self.oldest.kept, signal, noise, seconds);
        self.oldest.kept = kept;
        if level != before {
            self.write_base_25(17, level)?;
            self.old.level = level;
        }
        Ok(())
    }

    /// With which speed the next frame goes, if it is an usual one.
    pub(crate) fn choose_25(&mut self, rates: &mut Rates, now: u64) -> u16 {
        if !self.is_usb_25() {
            let (speed, _) = rates.choose();
            self.link.mark(speed);
            return speed;
        }
        let speed = self.old.choose(rates, now);
        if !self.oldest.is_mute() {
            return speed;
        }
        rates.up_to(speed_for(self.watch.signal().unwrap_or(-128)))
    }

    /// By PCI it says it of each frame; by USB it only counts them.
    pub(crate) fn learn_25(&mut self, rates: &mut Rates) -> Result<(), L::Error> {
        const EACH: u64 = 50;
        if !self.is_usb_25() {
            return self.learn_each(rates, false);
        }
        let now = self.link.now();
        let Some((speed, sent)) = self.old.is_over(now, EACH) else {
            return Ok(());
        };
        let mut counts = [0; 3];
        for (count, at) in counts.iter_mut().zip(usb::SENT) {
            *count = self.link.read(at)?.min(sent);
        }
        let [at_once, later, never] = counts;
        if counts == [0; 3] {
            self.oldest.mute = self.oldest.mute.saturating_add(1);
        } else {
            self.oldest.mute = 0;
        }
        // It always tries again with the same one.
        rates.learn(speed, speed, true, at_once + later);
        rates.learn(speed, speed, false, later + never);
        rates.look(now);
        self.old.forget_speed();
        Ok(())
    }

    pub(crate) fn turn_off_25(&mut self) -> Result<(), L::Error> {
        let hears = self.hears_at();
        self.link.change(hears, 0, IS_DEAF)?;
        self.light_25(false)?;
        if self.is_usb_25() {
            self.link.write(0x41A, 0x2121)?;
            self.link.write(0x41C, 0x2121)?;
            self.link.write(usb::BEACONS, 0)?;
        }
        self.link.stop_hearing()?;
        match self.is_usb_25() {
            true => Ok(()),
            false => self.link.write(pci::POWER, 0),
        }
    }
}

/// All those of 802.11b.
const KNOWN_BY_ALL: u32 = 0xF;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_much_is_amplified() {
        let next = |before, signal, noise| next_level(before, 0x40, signal, noise, 5);
        assert_eq!(next(0x48, Some(-40), 0), (0x50, 0x40));
        assert_eq!(next(0x50, Some(-70), 0), (0x41, 0x40));
        assert_eq!(next(0x41, Some(-78), 0), (0x40, 0x40));
        assert_eq!(next(0x40, Some(-78), 0), (0x3F, 0x3F));
        assert_eq!(next(0x38, None, 600), (0x39, 0x39));
        assert_eq!(next(0x40, None, 600), (0x40, 0x40));
        assert_eq!(next(0x32, None, 0), (0x32, 0x40));
        // After a while, one that is very far does not change it.
        assert_eq!(next_level(0x38, 0x38, Some(-90), 0, 21), (0x38, 0x38));
        assert_eq!(next_level(0x41, 0x38, Some(-90), 0, 21), (0x38, 0x38));
    }

    #[test]
    fn it_only_says_the_oldest_ones() {
        let mut frame = alloc::vec![0; 28];
        frame.extend([0, 1, 65, 1, 8, 0x82, 0x84, 11, 22, 12, 0x98, 36, 48]);
        frame.extend([50, 4, 72, 96, 108, 18, 48, 2, 7, 7]);
        only_oldest(&mut frame);
        let left = [0, 1, 65, 1, 4, 0x82, 0x84, 11, 22, 48, 2, 7, 7];
        assert_eq!(frame[28..], left);
        for size in 0..40 {
            only_oldest(&mut alloc::vec![0x20; size]);
        }
    }
}
