//! Their radio: how its numbers are read, how it goes to a channel, and with how much power it sends.

use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::{RADIOS, SCALE, SCALE_PART, inside, middle, piece};
use crate::tables::{rtl8812a, rtl8821a};
use crate::watch::ANSWERS;
use crate::{Failure, Model, Result};
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// The third version of the RTL8812A, which is said and read in another way.
const THIRD: u8 = 2;
/// Which things of 802.11b it listens to, and through which antennas.
const LISTENS: u16 = 0x808;
const PINS: u16 = 0xCB0;
const TURNED: u16 = 0xCB4;
/// Without things of 802.11b.
const CHECKS: u16 = 0x454;
const IS_FIVE: u8 = 1 << 7;
const CLOCKS: u16 = 0x8AC;
const FINE_CLOCK: u16 = 0x8C4;

impl<L: Link> Chip<L> {
    pub(crate) fn read_older_radio(&mut self, radio: u8, at: u8) -> Result<u32, L::Error> {
        const LISTENING: u16 = 0x838;
        const QUIET: u32 = 1 << 3;
        const IS_PARALLEL: u32 = 1 << 2;
        let more = u16::from(radio) * RADIOS;
        let is_third = self.cut == THIRD;
        let is_quiet = at != 0 && self.model == Model::Rtl8812a && !is_third;
        if is_quiet {
            self.link.change(LISTENING, 0, QUIET)?;
        }
        let is_parallel = self.link.read(0xC00 + more)? & IS_PARALLEL != 0;
        self.link.put(0x8B0, 0xFF, at.into())?;
        if self.model == Model::Rtl8821a || is_third {
            self.link.pause(20)?;
        }
        let from = if is_parallel { 0xD04 } else { 0xD08 };
        let value = self.link.read(from + u16::from(radio) * 0x40)? & 0xF_FFFF;
        if is_quiet {
            self.link.change(LISTENING, QUIET, 0)?;
        }
        Ok(value)
    }

    pub(super) fn prepare_older_radio(&mut self) -> Result<(), L::Error> {
        const FUNCTIONS: u16 = 0x02;
        const OF_USB: u8 = 1 << 2;
        self.link.change_byte(FUNCTIONS, 0, OF_USB)?;
        self.link.change_byte(FUNCTIONS, 0, 0b11)?;
        self.link.write_byte(0x1F, 0b111)?;
        self.link.write_byte(0x76, 0b111)?;
        let none: &[u32] = &[];
        let (base, gain, radios, crystal) = match self.model {
            Model::Rtl8812a => (
                rtl8812a::BASEBAND,
                rtl8812a::GAIN,
                [rtl8812a::RADIO_A, rtl8812a::RADIO_B],
                0x7FF8_0000,
            ),
            _ => (
                rtl8821a::BASEBAND,
                rtl8821a::GAIN,
                [rtl8821a::RADIO_A, none],
                0x00FF_F000,
            ),
        };
        self.load_base(base)?;
        self.load_base(gain)?;
        let own = u32::from(self.fuse.crystal);
        self.link.put(0x2C, crystal, own | own << 6)?;
        for (radio, list) in (0..self.radios).zip(radios) {
            self.load_radio(radio, list)?;
        }
        if self.model == Model::Rtl8812a && self.radios == 1 {
            self.leave_one_radio()?;
        }
        self.change_band(Band::Two, Width::Twenty)
    }

    fn leave_one_radio(&mut self) -> Result<(), L::Error> {
        for (at, mask, value) in [
            (LISTENS, 0xFF, 0x11),
            (0x80C, 0xFFFF, 0x1111),
            (0xA04, 0x0C00_0000, 0),
            (0x8BC, 0xC000_0060, 4),
            (0xE00, 0xF, 4),
            (0xE90, !0, 0),
            (0xE60, !0, 0),
            (0xE64, !0, 0),
        ] {
            self.link.put(at, mask, value)?;
        }
        Ok(())
    }

    /// The channel, once the rest knows it: `set_powers` comes after.
    pub(crate) fn go_older(&mut self, place: Place) -> Result<(), L::Error> {
        const CLOCK: u16 = 0x860;
        const PART: u32 = 1 << 18 | 1 << 17 | 1 << 16 | 1 << 9 | 1 << 8;
        const NUMBER: u32 = 0xFF;
        const WIDTH: u32 = 0b11 << 10;
        let channel = middle(place);
        let was_five = self.link.read_byte(CHECKS)? & IS_FIVE != 0;
        if was_five != (channel.band != Band::Two) {
            self.change_band(channel.band, place.width)?;
        }
        self.link.put(CLOCK, 0x1FFE_0000, Self::clock_of(channel))?;
        let part = match (channel.band, channel.number) {
            (Band::Two, _) => 0,
            (_, ..=64) => 0x101,
            (_, ..=140) => 0x301,
            _ => 0x501,
        };
        for radio in 0..self.radios {
            self.write_radio(radio, inside::CHANNEL, PART, part)?;
            self.avoid_spur(place)?;
            self.write_radio(radio, inside::CHANNEL, NUMBER, channel.number.into())?;
        }
        self.set_older_width(place)?;
        self.avoid_spur(place)?;
        let width = [3, 1, 0][place.width as usize];
        for radio in 0..self.radios {
            self.write_radio(radio, inside::CHANNEL, WIDTH, width)?;
        }
        Ok(())
    }

    /// Two channels are disturbed by the clocks of the chip itself.
    fn avoid_spur(&mut self, place: Place) -> Result<(), L::Error> {
        const FIRST: u32 = 0b11 << 8;
        const SECOND: u32 = 0b11 << 10;
        const IS_FINE: u32 = 1 << 30;
        if self.model != Model::Rtl8812a {
            return Ok(());
        }
        let is_two = place.channel.band == Band::Two;
        let is_disturbed = is_two && place.channel.number >= 13;
        let first = if is_disturbed { 3 } else { 2 };
        if self.cut == THIRD {
            self.link.put(CLOCKS, SECOND, 2)?;
            if place.width != Width::Eighty {
                self.link.put(CLOCKS, FIRST, first)?;
                self.link.put(FINE_CLOCK, IS_FINE, is_disturbed.into())?;
            }
        } else if is_two {
            self.link.put(CLOCKS, FIRST, first)?;
        }
        Ok(())
    }

    fn set_older_width(&mut self, place: Place) -> Result<(), L::Error> {
        const WIDTHS: u32 = 0x0030_03C3;
        const PIECE: u32 = 0xF << 2;
        const OF_NOISE: u32 = 0xF << 28;
        const PEAK: u16 = 0x848;
        const PEAKS: u32 = 0xF << 22;
        /// The half of 80 MHz where the network speaks: above, or below.
        const HALVES: [u32; 2] = [9, 10];
        let piece = piece(place);
        let width = place.width as u32;
        let is_widest = place.width == Width::Eighty;
        let half = match is_widest {
            true => HALVES[usize::from(piece % 2 == 0)],
            false => 0,
        };
        self.link
            .change_half(0x668, 0b11 << 7, (width << 7) as u16)?;
        self.link.write_byte(0x483, (half << 4 | piece) as u8)?;
        let is_low = self.link.read_byte(0x837)? & 1 << 2 != 0;
        self.link.put(CLOCKS, WIDTHS, 0x0030_0200 | width)?;
        self.link.put(FINE_CLOCK, 1 << 30, is_widest.into())?;
        let has_one = u32::from(self.radios == 1);
        let peak = match place.width {
            Width::Twenty => 7 + has_one,
            Width::Forty if is_low => 6,
            Width::Forty => 7 + has_one,
            Width::Eighty if is_low => 5,
            Width::Eighty => 6 + has_one,
        };
        if place.width > Width::Twenty {
            self.link.put(CLOCKS, PIECE, piece)?;
            self.link.put(0x838, OF_NOISE, piece)?;
        }
        self.link.put(PEAK, PEAKS, peak)?;
        if place.width == Width::Forty {
            const IS_ABOVE: u32 = 1 << 4;
            let above = if piece == 1 { IS_ABOVE } else { 0 };
            self.link.change(0xA00, IS_ABOVE, above)?;
        }
        Ok(())
    }

    fn change_band(&mut self, band: Band, width: Width) -> Result<(), L::Error> {
        const BOTH: u32 = 0b11 << 28;
        const HELPS: u16 = 0x830;
        const OLD: u32 = 0b1111;
        const SLOW: u32 = 1 << 4 | 1 << 6 | 1 << 8;
        let is_two = band == Band::Two;
        let is_smaller = self.model == Model::Rtl8821a;
        if is_smaller && !self.fuse.has_bluetooth {
            self.turn_switch(is_two)?;
        }
        if !is_two {
            const EMPTY: u32 = 0x30;
            if is_smaller {
                self.set_smaller_pins(false)?;
            }
            self.link.change_byte(CHECKS, 0, IS_FIVE)?;
            // What was going out has to be finished. If it is not, it goes on all the same.
            match self.link.until_byte(0x41A, EMPTY as u8, EMPTY as u8, 3) {
                Ok(()) | Err(Failure::Silent) => {}
                Err(error) => return Err(error),
            }
        }
        self.link.change(LISTENS, 0, BOTH)?;
        if is_smaller {
            if is_two {
                self.set_smaller_pins(true)?;
            }
            self.link.put(SCALE, 0xF00, (!is_two).into())?;
        } else {
            let has_little = is_two
                && width == Width::Twenty
                && self.radios == 1
                && !self.fuse.amplifiers.has(super::HEARS_TWO);
            self.link.put(0x834, 0b11, if is_two { 1 } else { 2 })?;
            self.link
                .put(HELPS, 0x1F << 13, if is_two { 0x17 } else { 0x15 })?;
            self.link
                .put(HELPS, 0b111 << 1, if has_little { 2 } else { 4 })?;
            self.link.put(0x82C, 0b11, (!is_two).into())?;
            self.set_pins(is_two)?;
        }
        self.link.put(0x80C, 0xF0, is_two.into())?;
        self.link
            .put(0xA04, 0x0F00_0000, if is_two { 1 } else { 0xF })?;
        let answers = if is_two { SLOW | OLD } else { SLOW };
        self.link.put(ANSWERS, 0xF_FFFF, answers)?;
        if is_two {
            self.link.change_byte(CHECKS, IS_FIVE, 0)?;
        }

        // What was measured says how much it has to be scaled.
        const SCALES: [u32; 4] = [0x200, 0x16A, 0x101, 0x0B6];
        let own = self.fuse.swings[usize::from(!is_two)];
        for (radio, at) in [(0, SCALE), (1, SCALE + RADIOS)] {
            let scale = SCALES[usize::from(own >> (radio * 2) & 0b11)];
            self.link.put(at, SCALE_PART, scale)?;
        }
        self.forget_warmth()
    }

    /// The switch of the antenna, in one without Bluetooth.
    fn turn_switch(&mut self, is_two: bool) -> Result<(), L::Error> {
        self.link.change(0x4C, 1 << 23, 1 << 24)?;
        self.link.put(TURNED, 0xFF, 0x77)?;
        self.link
            .put(TURNED, 0b11 << 28, if is_two { 1 } else { 2 })
    }

    fn set_smaller_pins(&mut self, is_two: bool) -> Result<(), L::Error> {
        let has_amplifier = is_two && self.fuse.amplifiers.has(super::HEARS_TWO);
        let (own, other) = if is_two { (7, 7) } else { (5, 4) };
        let gain = if has_amplifier { 2 } else { 7 };
        self.link.put(PINS, 0xF000, own)?;
        self.link.put(PINS, 0xF0, other)?;
        self.link.put(TURNED, 1 << 20, has_amplifier.into())?;
        self.link.put(TURNED, 1 << 22, 0)?;
        self.link.put(PINS, 0b111, gain)?;
        self.link.put(PINS, 0b111 << 8, gain)
    }

    /// Which pins go to the amplifiers of its board.
    fn set_pins(&mut self, is_two: bool) -> Result<(), L::Error> {
        const PART: u32 = 0x3FF << 20;
        let (pins, turned) = match (self.fuse.board, is_two) {
            (3, true) => (0x5433_7770, 0x010),
            (3, false) => (0x5433_7717, 0x010),
            (_, true) => (0x7777_7777, 0),
            (0, false) => (0x7733_7717, 0x010),
            (1, false) => (0x7733_7717, 0),
            (_, false) => (0x7733_7777, 0x010),
        };
        // On that board, some of those of the first radio are of Bluetooth.
        let is_shared = self.fuse.board == 1 && self.fuse.has_bluetooth;
        let (own_pins, own_part) = match is_shared {
            true => (0x00FF_FFFF, 0x33F0_0000),
            false => (!0, PART),
        };
        self.link.put(PINS, own_pins, pins & own_pins)?;
        self.link.write(PINS + RADIOS, pins)?;
        self.link.put(TURNED, own_part, turned)?;
        self.link.put(TURNED + RADIOS, PART, turned)?;
        if self.fuse.board == 3 {
            self.link.put(0x900, 0x303, 1)?;
        }
        Ok(())
    }

    pub(crate) fn set_older_powers(&mut self, place: Place) -> Result<(), L::Error> {
        const POWERS: u16 = 0xC20;
        const TRAINING: u16 = 0xC54;
        /// The gap that there is before those of 802.11ac.
        const GAP: u8 = 0x10;
        let is_two = place.channel.band == Band::Two;
        let first = if is_two { speed::ONE } else { speed::SIX };
        let (last, fastest_last) = match self.radios {
            1 => (speed::FASTER_LAST, speed::FASTEST_LAST),
            _ => (speed::TWICE_LAST, speed::FASTEST_TWICE_LAST),
        };
        for radio in 0..self.radios {
            let start = POWERS + u16::from(radio) * RADIOS;
            for own in (first..=last).step_by(4) {
                let four = [0, 1, 2, 3].map(|at| self.power(radio, own + at, place));
                self.link
                    .write(start + u16::from(own), u32::from_le_bytes(four))?;
            }
            for own in (speed::FASTEST..=fastest_last).step_by(4) {
                let at = start + u16::from(own - GAP);
                let two = [0, 1].map(|at| self.power(radio, own + at, place));
                if own + 1 == fastest_last {
                    self.link.put(at, 0xFFFF, u16::from_le_bytes(two).into())?;
                    continue;
                }
                let [a, b] = two;
                let [c, d] = [2, 3].map(|at| self.power(radio, own + at, place));
                self.link.write(at, u32::from_le_bytes([a, b, c, d]))?;
            }
            // While it adjusts itself to each frame it goes with less.
            const LEAST: u32 = 2;
            let mut power = u32::from(self.power(radio, speed::FASTER_LAST, place));
            let mut training = 0;
            for (at, less) in [10, 8, 6].into_iter().enumerate() {
                power = power.saturating_sub(less);
                training |= power.max(LEAST) << (at * 8);
            }
            self.link
                .put(TRAINING + u16::from(radio) * RADIOS, 0xFF_FFFF, training)?;
        }
        Ok(())
    }

    /// How much what is of 802.11b has to stand out, from 0 to 4.
    pub(crate) fn set_older_old_level(&mut self, level: u8) -> Result<(), L::Error> {
        const LEVELS: [u8; 5] = [0x40, 0x83, 0xCD, 0xDD, 0xED];
        self.link
            .write_byte(0xA0A, LEVELS[usize::from(level.min(4))])
    }
}
