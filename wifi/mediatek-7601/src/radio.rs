//! The parts that turn what is sent into waves and back. Both have registers of their own, that are
//! reached one by one through one of the others.

use crate::chip::Chip;
use crate::mac::{register, works};
use crate::tables::{BASEBAND, CHANNELS, RADIO_0, RADIO_4, RADIO_5};
use crate::usb::Bus;
use crate::{Failure, Result};
use wifi_card::Clock;

/// How long each part takes at most to do what it is told.
const PATIENCE: u64 = 10;
const BASE_BUSY: u32 = 1 << 17;
const RADIO: u16 = 0x500;
const RADIO_BUSY: u32 = 1 << 31;

/// Some registers have others behind: which one is said in the first one, and what it has, in the second
/// one.
const BEHIND: [u8; 2] = [195, 196];
const HEARD: [u8; 2] = [158, 159];

impl<B: Bus> Chip<B> {
    fn write_base(&mut self, at: u8, value: u8) -> Result<(), B::Error> {
        self.link.until_clear(register::BASE, BASE_BUSY, PATIENCE)?;
        let order = u32::from(value) | u32::from(at) << 8;
        self.link.write(register::BASE, order | BASE_BUSY)
    }

    fn read_base(&mut self, at: u8) -> Result<u8, B::Error> {
        const READS: u32 = 1 << 16;
        self.link.until_clear(register::BASE, BASE_BUSY, PATIENCE)?;
        let order = u32::from(at) << 8 | READS;
        self.link.write(register::BASE, order | BASE_BUSY)?;
        let value = self.link.until_clear(register::BASE, BASE_BUSY, PATIENCE)?;
        Ok(value as u8)
    }

    fn write_behind(&mut self, [which, what]: [u8; 2], at: u8, value: u8) -> Result<(), B::Error> {
        self.write_base(which, at)?;
        self.write_base(what, value)
    }

    fn write_radio(&mut self, group: u8, at: u8, value: u8) -> Result<(), B::Error> {
        const WRITES: u32 = 1 << 30;
        self.link.until_clear(RADIO, RADIO_BUSY, PATIENCE)?;
        let order = u32::from(group) << 14 | u32::from(at) << 8 | u32::from(value);
        self.link.write(RADIO, order | WRITES | RADIO_BUSY)
    }

    fn read_radio(&mut self, group: u8, at: u8) -> Result<u8, B::Error> {
        self.link.until_clear(RADIO, RADIO_BUSY, PATIENCE)?;
        let order = u32::from(group) << 14 | u32::from(at) << 8;
        self.link.write(RADIO, order | RADIO_BUSY)?;
        Ok(self.link.until_clear(RADIO, RADIO_BUSY, PATIENCE)? as u8)
    }

    /// Everything as it has to be before measuring it.
    pub(crate) fn prepare_radio(&mut self) -> Result<(), B::Error> {
        self.write_groups()?;
        self.wait_for_base()?;
        self.write_base(3, 0)?;
        self.write_base(105, 0)?;
        for (at, value) in BASEBAND {
            self.write_base(at, value)?;
        }
        Ok(())
    }

    fn write_groups(&mut self) -> Result<(), B::Error> {
        for (group, all) in [(0, &RADIO_0[..]), (4, &RADIO_4), (5, &RADIO_5)] {
            for &(at, value) in all {
                self.write_radio(group, at, value)?;
            }
        }
        Ok(())
    }

    fn wait_for_base(&mut self) -> Result<(), B::Error> {
        const TRIES: u32 = 20;
        for _ in 0..TRIES {
            if ![0, 0xFF].contains(&self.read_base(0)?) {
                return Ok(());
            }
            self.link.sleep(1);
        }
        Err(Failure::Silent)
    }

    /// What is only measured once each time that it is turned on. What each part is, that driver does
    /// not say.
    pub(crate) fn measure_all(&mut self) -> Result<(), B::Error> {
        const TRIM: u8 = 12;
        const VOLTAGE: u16 = 0x6C;
        // Once more, now that the other part is ready.
        self.write_groups()?;
        self.write_radio(0, TRIM, self.fuse.trim)?;
        self.measure(1, 0)?;
        self.link.sleep(100);
        self.tune_oscillator()?;
        self.measure(9, 0)?;
        self.measure_offset()?;
        for (part, about) in [(FILTER, 1), (FILTER, 0), (4, 0), (5, 0)] {
            self.measure(part, about)?;
        }
        self.link.change(VOLTAGE, 1 << 4, 1 << 2)?;
        self.measure(8, 0)?;
        self.measure_offset()
    }

    fn tune_oscillator(&mut self) -> Result<(), B::Error> {
        const BEGINS: u8 = 1 << 7;
        self.write_radio(0, 4, 0x0A)?;
        self.write_radio(0, 5, 0x20)?;
        let value = self.read_radio(0, 4)?;
        self.write_radio(0, 4, value | BEGINS)
    }

    /// How far from zero what it hears is when there is nothing.
    fn measure_offset(&mut self) -> Result<(), B::Error> {
        const TRIES: u32 = 20;
        const DONE: u8 = 0x0C;
        let before = self.link.read(register::WORKS)?;
        self.link.write(register::WORKS, works::HEARS)?;
        self.write_behind(HEARD, 0x8D, 0xFC)?;
        self.write_behind(HEARD, 0x8C, 0x4C)?;
        let mut is_done = false;
        for _ in 0..TRIES {
            self.link.sleep(1);
            self.write_base(HEARD[0], 0x8C)?;
            is_done = self.read_base(HEARD[1])? == DONE;
            if is_done {
                break;
            }
        }
        if !is_done {
            return Err(Failure::Silent);
        }
        self.link.write(register::WORKS, 0)?;
        self.write_behind(HEARD, 0x8D, 0xE0)?;
        self.link.write(register::WORKS, before)
    }

    fn be_narrow(&mut self) -> Result<(), B::Error> {
        const WIDTH: u8 = 4;
        let value = self.read_base(WIDTH)?;
        self.write_base(WIDTH, value & !0x18 | 0x40)
    }

    /// Tunes the radio to a channel of 2.4 GHz, with 20 MHz.
    pub(crate) fn tune(&mut self, number: u8) -> Result<(), B::Error> {
        const BANDS: u16 = 0x132C;
        const IS_TWO: u32 = 1 << 2;
        const POWER: u16 = 0x13B0;
        const POWERS: u32 = 0x3F3F;
        let place = usize::from(number).wrapping_sub(1);
        let (Some(channel), Some(&power)) = (CHANNELS.get(place), self.fuse.powers.get(place))
        else {
            return Err(Failure::Nonsense);
        };
        self.link.change(BANDS, 0b111, IS_TWO)?;
        self.be_narrow()?;
        self.write_base(69, 0x12)?;
        self.write_base(91, 0x07)?;
        for (at, value) in [(0x23, 0x17), (0x24, 0x06), (0x81, 0x12), (0x83, 0x17)] {
            self.write_behind(BEHIND, at, value)?;
        }
        self.write_radio(5, 8, 0)?;
        self.measure(FILTER, 0x1_0001)?;
        // How much what is heard is amplified.
        const GAIN: u8 = 0x14;
        self.write_base(66, GAIN)?;
        self.write_behind(BEHIND, 0x87, GAIN & 0xF0 | 8)?;

        for (at, &value) in (17..).zip(channel) {
            self.write_radio(0, at, value)?;
        }
        self.link.change(POWER, POWERS, power.into())?;
        let gain = 0x37_u8.saturating_sub(self.fuse.gain);
        for at in [62, 63, 64] {
            self.write_base(at, gain)?;
        }
        self.tune_oscillator()?;
        self.be_narrow()?;
        self.write_base(178, 0xFF)?;
        self.link.sleep(1);
        Ok(())
    }
}

/// The part that lets through only what is of its channel.
const FILTER: u32 = 6;
