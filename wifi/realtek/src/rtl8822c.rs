//! What the radio of the RTL8822C has of its own. It has two, which can be used at once, and before it
//! can be used it has to measure itself: its converters, how much each step of its amplifiers gives, and
//! the curve with which they are kept straight.

mod converters;
mod curve;
mod gains;

use crate::Result;
use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::{inside, middle, piece};
use crate::tables::rtl8822c as tables;
use crate::watch::Average;
use curve::Curve;
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// What is known of this one while it is on.
#[derive(Default)]
pub(crate) struct Care {
    /// Between which gains 802.11b is heard as it is.
    pub bounds: [u8; 2],
    /// Bluetooth did not say that it had finished measuring, and it is no longer waited for.
    is_stuck: bool,
    /// What each step of the amplifiers is told, as the tables leave it.
    gains: Option<gains::Steps>,
    curve: Curve,
    /// The level of 802.11b with one radio, and with two.
    old: [u8; 2],
    warmth: [Average; 2],
    /// How warm it was when its crystal was last adjusted.
    calibrated: Option<u8>,
}

/// The registers of the two radios begin at each of these.
const BASES: [u16; 2] = [0x1800, 0x4100];
const GAIN: u16 = 0x1D70;

impl<L: Link> Chip<L> {
    /// Writes the same in the registers of the two radios.
    fn put_in_both(&mut self, at: u16, mask: u32, value: u32) -> Result<(), L::Error> {
        for base in BASES {
            self.link.put(base + at, mask, value)?;
        }
        Ok(())
    }

    /// Whether some bits come to have that value in a little while.
    fn becomes(&mut self, register: u16, mask: u32, value: u32) -> Result<bool, L::Error> {
        const PATIENCE: u64 = 10;
        let value = value << mask.trailing_zeros() & mask;
        match self.link.until(register, mask, value, PATIENCE) {
            Err(crate::Failure::Silent) => Ok(false),
            result => result.map(|()| true),
        }
    }

    /// Turns on the wires through which the radios are spoken to. Meanwhile, nothing is heard.
    pub(crate) fn connect_wires(&mut self, is_ready: bool) -> Result<(), L::Error> {
        const HEARS: u16 = 0x1C3C;
        for base in BASES {
            self.link.change(base + 0x0C, 0, 0b11)?;
            self.link.change(base + 0x0C, 0, 1 << 28)?;
        }
        self.link.put(HEARS, 0b11, if is_ready { 0b11 } else { 0 })
    }

    fn restart_base(&mut self) -> Result<(), L::Error> {
        const FUNCTIONS: u16 = 0x02;
        const WORKS: u16 = 1 << 0;
        self.link.change_half(FUNCTIONS, 0, WORKS)?;
        self.link.change_half(FUNCTIONS, WORKS, 0)?;
        self.link.change_half(FUNCTIONS, 0, WORKS)
    }

    /// Everything of the radio after its tables.
    pub(crate) fn finish_radio_8822c(&mut self) -> Result<(), L::Error> {
        let crystal = u32::from(self.fuse.crystal);
        self.link.put(0x1040, 0xFF_FC00, crystal << 7 | crystal)?;
        self.connect_wires(true)?;
        self.use_both()?;
        self.watch.start(self.link.get(GAIN, 0x7F)? as u8);
        self.prepare_silence_8822c()?;

        let mut bound = |high, low_at, low| -> Result<u8, L::Error> {
            let high = self.link.get(0x1A98, high)?;
            Ok((high << 4 | self.link.get(low_at, low)?) as u8)
        };
        let upper = bound(0b11 << 14, 0x1AA8, 0xF << 16)?;
        let lower = bound(0b11 << 6, 0x1A70, 0xF << 24)?;
        self.care = Care {
            bounds: [lower, upper],
            calibrated: self.usual_warmth(),
            ..Care::default()
        };

        self.adjust_converters()?;
        self.check_clock()?;
        self.apply_trims()?;
        // How the answers go when several antennas aim, which is not done.
        self.link.write(0x1C94, 0xAFFF_AFFF)
    }

    /// Says with which radios it sends and with which ones it receives: with both, except what only has
    /// one stream, which goes out through the first one.
    fn use_both(&mut self) -> Result<(), L::Error> {
        self.put_in_both(0, 0xF_FFFF, 0x33312)?;
        for (register, mask, value) in [
            (0x1A2C, 0b11 << 21, 1),
            (0x1A2C, 0b11 << 17, 1),
            (0x1A04, 0xF << 24, 1),
            (0x1D30, 0b11 << 8, 1),
            (0x1D30, 0b11 << 21, 1),
            (0xC44, 1 << 17, 1),
            (0xC54, 1 << 20, 1),
            (0xC38, 1 << 24, 1),
            (0x824, 0xF << 24, 0b11),
            (0x824, 0xF << 16, 0b11),
            (0x1A04, 0xF << 28, 8),
        ] {
            self.link.put(register, mask, value)?;
        }
        self.restart_base()?;
        self.link.put(0x820, 0xFF, 0x31)?;
        self.link.put(0x1E2C, 0xFFFF, 0x0400)?;
        self.restart_base()?;
        self.restart_base()?;
        self.shake_gain_8822c()
    }

    fn shake_gain_8822c(&mut self) -> Result<(), L::Error> {
        let gain = self.link.get(GAIN, 0x7F)? as u8;
        self.set_gain(gain.wrapping_sub(2) & 0x7F)?;
        self.set_gain(gain)
    }

    /// Its clock may have got stuck when it was turned on.
    fn check_clock(&mut self) -> Result<(), L::Error> {
        const IS_BUSY: u32 = 1 << 15;
        self.link.sleep(1);
        if self.read_radio(0, inside::CRYSTAL)? & IS_BUSY != 0 {
            self.write_radio(0, inside::CRYSTAL, !0, 0xC4440)?;
            self.write_radio(0, 0xBA, !0, 0x6840D)?;
            self.write_radio(0, inside::CRYSTAL, !0, 0x80440)?;
            self.link.sleep(1);
        }
        Ok(())
    }

    /// What was measured of each radio when it was made.
    fn apply_trims(&mut self) -> Result<(), L::Error> {
        const AMPLIFIER: u8 = 0x60;
        /// Which of the eight measurements is for each row.
        const ROWS: [usize; 15] = [0, 1, 2, 2, 3, 4, 5, 6, 7, 3, 4, 5, 6, 7, 7];
        let trims = self.fuse.trims;
        for (radio, warmth) in (0..).zip(trims.warmth) {
            let Some(warmth) = warmth else {
                break;
            };
            self.write_radio(radio, 0x43, 0xF << 16, warmth.into())?;
        }
        for (radio, power) in (0..).zip(trims.power.iter().flatten()) {
            self.write_radio(radio, inside::TABLE_MORE, 1 << 19, 1)?;
            for (row, which) in (0..).zip(ROWS) {
                self.write_radio(radio, inside::TABLE_AT, !0, row)?;
                self.write_radio(radio, inside::TABLE_LOW, !0, power[which].into())?;
            }
            self.write_radio(radio, inside::TABLE_MORE, 1 << 19, 0)?;
        }
        self.link.put(0xA70, 0x3FF, 0x3FF)?;
        let [two, five] = trims.amplifiers;
        for (radio, one) in (0..).zip(two) {
            let Some(one) = one else {
                return Ok(());
            };
            self.write_radio(radio, AMPLIFIER, 0xF << 12, one.into())?;
        }
        for (radio, one) in (0..).zip(five) {
            self.write_radio(radio, AMPLIFIER, 0xF << 16, one.unwrap_or(0xF).into())?;
        }
        Ok(())
    }

    pub(crate) fn go_8822c(&mut self, place: Place) -> Result<(), L::Error> {
        self.tune_base_8822c(place)?;
        self.set_mac_channel(place)?;
        self.tune_radios(place)?;
        self.shake_gain_8822c()
    }

    fn tune_radios(&mut self, place: Place) -> Result<(), L::Error> {
        const WIRES: u16 = 0x1C90;
        const IS_ON: u32 = 1 << 8;
        const TAKES_NOTE: u32 = 1 << 29;
        const BAND: u32 = 1 << 16 | 1 << 9 | 1 << 8;
        const FIVE: u32 = 1 << 16 | 1 << 8;
        const NUMBER: u32 = 0xFF;
        const PART: u32 = 1 << 18 | 1 << 17;
        const WIDTH: u32 = 1 << 13 | 1 << 12;
        let (width, filter) = match place.width {
            Width::Twenty => (WIDTH, 0x18),
            Width::Forty => (1 << 13, 0x10),
            Width::Eighty => (1 << 12, 0x08),
        };
        let channel = middle(place);
        let before = self.read_radio(0, inside::CHANNEL)?;
        let band = if channel.band == Band::Two { 0 } else { FIVE };
        let part = match Self::part(channel) {
            2 => 1 << 17,
            3 => 1 << 18,
            _ => 0,
        };
        let number = u32::from(channel.number);
        let tuned = before & !(BAND | NUMBER | PART | WIDTH) | band | number | part | width;

        self.link.change(WIRES, IS_ON, 0)?;
        for radio in 0..self.radios {
            self.write_radio(radio, inside::TABLE_MORE, 1 << 2, 1)?;
            self.write_radio(radio, inside::TABLE_AT, 0x1F, 0x12)?;
            self.write_radio(radio, inside::TABLE_LOW, !0, filter)?;
            self.write_radio(radio, inside::TABLE_MORE, 1 << 2, 0)?;
        }
        for radio in 0..self.radios {
            self.write_radio(radio, inside::CHANNEL, !0, tuned)?;
        }
        self.link.change(WIRES, 0, IS_ON)?;
        self.put_in_both(0x30, TAKES_NOTE, 1)
    }

    fn tune_base_8822c(&mut self, place: Place) -> Result<(), L::Error> {
        let channel = middle(place);
        const OLD: u32 = 0xF << 12;
        const REST: u32 = 0x1F << 4;
        const WEIGHTS: u32 = 0b11 << 8;
        const CHECKS: u8 = 1 << 7;
        const CHECKS_TOO: u32 = 1 << 18;
        const FILTERS: [(u16, u32, u32); 8] = [
            (0x1A20, 0xFFFF_0000, 0x5284),
            (0x1A24, !0, 0x3E18_FEC8),
            (0x1A28, 0xFFFF, 0x0A88),
            (0x1A98, 0xFFFF_0000, 0xACC4),
            (0x1A9C, 0xFFFF, 0xC8B2),
            (0x1AA0, !0, 0x00FA_F0DE),
            (0x1AAC, !0, 0x0012_2344),
            (0x1AB0, !0, 0x0FFF_FFFF),
        ];
        let number = channel.number;
        if channel.band == Band::Two {
            self.link.change(0x1A14, WEIGHTS, 0)?;
            self.link.change(0x1A9C, 0, 1 << 20)?;
            self.link.change_byte(0x454, CHECKS, 0)?;
            self.link.change(0x1A80, CHECKS_TOO, 0)?;
            self.link.put(0x1C80, 0x3F00_0000, 0xF)?;
            self.put_in_both(0xAC, OLD, 5)?;
            self.put_in_both(0xAC, REST, 6)?;
            for (register, mask, value) in FILTERS {
                self.link.put(register, mask, value)?;
            }
            let edge = if number == 13 { 3 } else { 1 };
            self.link.put(0x808, 0x70, edge)?;
        } else {
            self.link.change(0x1A80, 0, CHECKS_TOO)?;
            self.link.change_byte(0x454, 0, CHECKS)?;
            self.link.change(0x1A14, 0, WEIGHTS)?;
            self.link.change(0x1A9C, 1 << 20, 0)?;
            self.link.put(0x1C80, 0x3F00_0000, 0x22)?;
            self.link.put(0x808, 0x70, 3)?;
            self.put_in_both(0xAC, REST, Self::part(channel))?;
        }
        let clock = match (channel.band, number) {
            (Band::Two, 13..) => 0x969,
            (Band::Two, 11..) => 0x96A,
            (Band::Two, _) => 0x9AA,
            (_, ..=51) => 0x494,
            (_, ..=55) => 0x493,
            (_, ..=111) => 0x453,
            (_, ..=119) => 0x452,
            (_, ..=172) => 0x412,
            _ => 0x411,
        };
        self.link.put(0xC30, 0xFFF, clock)?;

        let which = piece(place);
        let of_width: &[(u16, u32, u32)] = match place.width {
            Width::Twenty => &[
                (0x810, 0x3FF0, 0x19B),
                (0x9B0, 0xF, 0),
                (0x9B0, 0xFFC0, 0),
                (0x9B4, 0x700, 7),
                (0x9B4, 0x70_0000, 6),
                (0x1ABC, 1 << 30, 0),
                (0x88C, 0xF000, 1),
                (0xCBC, 1 << 21, 0),
            ],
            Width::Forty => &[
                (0x1A00, 1 << 4, (which == 1).into()),
                (0x9B0, 0xF, 0x5),
                (0x9B0, 0xC0, 0),
                (0x9B0, 0xFF00, which | which << 4),
                (0x1ABC, 1 << 30, 1),
                (0x88C, 0xF000, 1),
                (0xCBC, 1 << 21, 1),
            ],
            Width::Eighty => &[
                (0x9B0, 0xF, 0xA),
                (0x9B0, 0xC0, 0),
                (0x9B0, 0xFF00, which | which << 4),
                (0x88C, 0xF000, 6),
                (0xCBC, 1 << 21, 1),
            ],
        };
        for &(register, mask, value) in of_width {
            self.link.put(register, mask, value)?;
        }
        Ok(())
    }

    /// Two of its speeds are written as they are, and the others, by how much they differ from them.
    pub(crate) fn set_powers_8822c(&mut self, place: Place) -> Result<(), L::Error> {
        const DIFFERENCES: u16 = 0x3A00;
        const HOW: u16 = 0x1C90;
        const BY_HAND: u32 = 1 << 15;
        let both = |chip: &Self, speed| [0, 1].map(|radio| chip.power(radio, speed, place));
        let old = both(self, speed::ELEVEN);
        let rest = both(self, speed::FASTER_LAST);
        self.link.change(HOW, BY_HAND, 0)?;
        for (at, base) in BASES.into_iter().enumerate() {
            self.link.put(base + 0xA0, 0x7F << 16, old[at].into())?;
            self.link.put(base + 0xE8, 0x7F << 10, rest[at].into())?;
        }
        for first in (0..=speed::TWICE_LAST)
            .chain(speed::FASTEST..=speed::FASTEST_TWICE_LAST)
            .step_by(4)
        {
            let four: [u8; 4] = core::array::from_fn(|at| {
                let speed = first + at as u8;
                let from = if speed <= speed::ELEVEN { old } else { rest };
                let own = both(self, speed);
                let differs = |radio: usize| own[radio] as i8 - from[radio] as i8;
                differs(0).min(differs(1)) as u8 & 0x7F
            });
            self.link
                .write(DIFFERENCES + u16::from(first), u32::from_le_bytes(four))?;
        }
        Ok(())
    }

    /// The same as in the others, in its own registers.
    pub(crate) fn count_mistakes_8822c(&mut self) -> Result<(u32, u32), L::Error> {
        const HEARS_OLD: u32 = 1 << 1;
        const REST: [u16; 3] = [0x2D08, 0x2D10, 0x2D20];
        const OLD_COUNT: u32 = 0b11 << 14;
        const COUNT: u32 = 0b11 << 12;
        const HAS_CLOCK: u32 = 1 << 31;
        const STARTS_AGAIN: u32 = 1 << 25;
        let has_old = self.link.read(0x1C3C)? & HEARS_OLD != 0;
        let old = u32::from(self.link.read_half(0x1A5C)?);
        let mut all = self.link.read(0x2D04)? >> 16;
        for register in REST {
            let both = self.link.read(register)?;
            all += (both >> 16) + (both & 0xFFFF);
        }
        all += self.link.read(0x2D0C)? & 0xFFFF;
        for (count, value) in [(OLD_COUNT, 0), (OLD_COUNT, 2), (COUNT, 0), (COUNT, 2)] {
            self.link.put(0x1A2C, count, value)?;
        }
        self.link.change(0x1D2C, HAS_CLOCK, 0)?;
        self.link.change(0x1EB4, 0, STARTS_AGAIN)?;
        self.link.change(0x1EB4, STARTS_AGAIN, 0)?;
        self.link.change(0x1D2C, 0, HAS_CLOCK)?;
        Ok((old, all + if has_old { old } else { 0 }))
    }

    /// How much what is of 802.11b has to stand out, from 0 to 4: it is moved from where it is.
    pub(crate) fn set_old_level_8822c(&mut self, level: u8) -> Result<(), L::Error> {
        const FIRST: [i32; 5] = [0, 2, 4, 6, 8];
        const SECOND: [i32; 5] = [0, 2, 2, 2, 4];
        const PLACES: [(u32, u32); 2] = [(0xFF, 0x1F), (0xFF00, 0x3E0)];
        const FIRST_AT: u16 = 0x1AC8;
        const SECOND_AT: u16 = 0x1AD0;
        let radios = self.link.get(0x1A2C, 0b11 << 17)? as usize;
        let Some(&(first, second)) = PLACES.get(radios) else {
            return Ok(());
        };
        let before = usize::from(core::mem::replace(&mut self.care.old[radios], level));
        let level = usize::from(level);
        let moved = |value: u32, by: [i32; 5], most: i32| {
            (value as i32 + by[level] - by[before]).clamp(0, most) as u32
        };
        let own = moved(self.link.get(FIRST_AT, first)?, FIRST, 255);
        self.link.put(FIRST_AT, first, own)?;
        let own = match moved(self.link.get(SECOND_AT, second)?, SECOND, 31) {
            // These two do not work.
            wrong @ (27 | 29) => wrong + 1,
            own => own,
        };
        self.link.put(SECOND_AT, second, own)
    }

    fn prepare_silence_8822c(&mut self) -> Result<(), L::Error> {
        const NEVER: u8 = 0x7F;
        self.set_silence([NEVER; 2])?;
        self.link.change(0x520, 1 << 15, 0)?;
        self.link.change(0x524, 0, 1 << 11)?;
        self.link.change(0x844, 0b11 << 29, 0)
    }

    /// Everything that depends on where the radio is, measured again.
    pub(crate) fn calibrate_8822c(&mut self) -> Result<(), L::Error> {
        self.save_power(false)?;
        self.warn_of_measuring(true)?;
        self.measure_gains()?;
        self.warn_of_measuring(false)?;
        self.balance_by_program()?;
        self.straighten()?;
        self.save_power(true)
    }

    fn save_power(&mut self, is_saved: bool) -> Result<(), L::Error> {
        for radio in 0..self.radios {
            self.choose(radio)?;
            self.link.put(0x1B08, 1 << 7, (!is_saved).into())?;
        }
        Ok(())
    }

    /// Of which radio the registers of what is measured are.
    fn choose(&mut self, radio: u8) -> Result<(), L::Error> {
        self.link.put(0x1B00, 0b11 << 1, radio.into())
    }

    /// Bluetooth and this cannot measure at the same time.
    fn warn_of_measuring(&mut self, begins: bool) -> Result<(), L::Error> {
        const MEASURES: u8 = 0x6D;
        const OF_BLUETOOTH: u32 = 0b11 << 21;
        const LONG: u64 = 600;
        const SHORT: u64 = 100;
        const KNOWS: u8 = 1 << 0;
        if begins && !self.care.is_stuck {
            match self.link.until(0xA8, OF_BLUETOOTH, 0, LONG) {
                Err(crate::Failure::Silent) => self.care.is_stuck = true,
                result => result?,
            }
        }
        self.order(MEASURES, &[begins.into()])?;
        match self.link.until_byte(0x49C, KNOWS, KNOWS, SHORT) {
            Err(crate::Failure::Silent) => Ok(()),
            result => result,
        }
    }

    fn balance_by_program(&mut self) -> Result<(), L::Error> {
        const ANSWER: u16 = 0x2D9C;
        const IS_DONE: u8 = 0xAA;
        const PATIENCE: u64 = 300;
        const EACH: u64 = 20;
        const FROM_NOTHING: u8 = 1 << 0;
        self.order_calibration(FROM_NOTHING)?;
        let start = self.link.now();
        while self.link.read_byte(ANSWER)? != IS_DONE {
            if self.link.now().saturating_sub(start) > PATIENCE {
                // It hears worse, but it hears.
                break;
            }
            self.link.sleep(EACH);
        }
        self.link.write_byte(0x1B10, 0)
    }

    /// Adjusts its crystal again, which moves with how warm it is.
    fn adjust_crystal(&mut self) -> Result<(), L::Error> {
        const PHASE: u8 = 0xB0;
        const CONTROL: u8 = 0xBB;
        const AMPLITUDE: u8 = 0xC9;
        const STATE: u8 = 0xCA;
        const FAST: u8 = 0xCC;
        const IS_BUSY: u32 = 1 << 12;
        const TRIES: u32 = 100;
        self.write_radio(0, CONTROL, !0, 0x80010)?;
        self.write_radio(0, PHASE, !0, 0x1F0FA)?;
        self.link.pause(1)?;
        self.write_radio(0, STATE, !0, 0x80000)?;
        self.write_radio(0, AMPLITUDE, !0, 0x80001)?;
        for _ in 0..TRIES {
            self.link.sleep(1);
            if self.read_radio(0, STATE)? & IS_BUSY == 0 {
                break;
            }
        }
        self.write_radio(0, PHASE, !0, 0x1F0F8)?;
        self.write_radio(1, CONTROL, !0, 0x80010)?;
        self.write_radio(0, FAST, !0, 0x0F000)?;
        self.write_radio(0, FAST, !0, 0x4F000)?;
        self.link.pause(1)?;
        self.write_radio(0, FAST, !0, 0x0F000)
    }

    /// The mean of how warm the two radios were when they were measured.
    fn usual_warmth(&self) -> Option<u8> {
        let [first, second] = self.fuse.warmth;
        Some(((u16::from(first?) + u16::from(second?)) / 2) as u8)
    }

    /// Asks a radio to measure how warm it is.
    fn ask_warmth(&mut self, radio: u8) -> Result<(), L::Error> {
        for value in [1, 0, 1] {
            self.write_radio(radio, inside::WARMTH, 1 << 19, value)?;
        }
        Ok(())
    }

    fn read_warmth(&mut self, radio: u8) -> Result<u8, L::Error> {
        Ok((self.read_radio(radio, inside::WARMTH)? >> 1 & 0x3F) as u8)
    }

    /// `is_asked`: they have already been asked how warm they are.
    pub(crate) fn follow_warmth_8822c(&mut self, is_asked: bool) -> Result<(), L::Error> {
        const WEIGHT: u32 = 4;
        const TOO_DIFFERENT: u8 = 8;
        self.follow_curve()?;
        if !self.fuse.follows_warmth {
            return Ok(());
        }
        if !is_asked {
            return (0..self.radios).try_for_each(|radio| self.ask_warmth(radio));
        }
        for radio in 0..self.radios {
            let now = self.read_warmth(radio)?;
            self.care.warmth[usize::from(radio)].add(now, WEIGHT);
        }
        let average = self.care.warmth.map(|one| one.read().unwrap_or(0));
        let usual = self.fuse.warmth;
        if let (Some(calibrated), [Some(_), _]) = (self.care.calibrated, usual)
            && average[0].abs_diff(calibrated) >= TOO_DIFFERENT
        {
            self.care.calibrated = Some(average[0]);
            self.adjust_crystal()?;
        }
        let Some(channel) = self.place.map(middle) else {
            return Ok(());
        };
        let speed = self.watch.speed.unwrap_or(speed::ONE);
        let part = match Self::part(channel) {
            0 if speed <= speed::ELEVEN => 0,
            part => part as usize + 1,
        };
        for (which, base) in BASES.into_iter().enumerate() {
            let Some(usual) = usual[which] else {
                continue;
            };
            let (now, table) = (average[which], &tables::WARMTH[which]);
            let row = usize::from(now.abs_diff(usual)).min(29);
            let differs = match now > usual {
                true => table.more[part][row] as i8,
                false => -(table.less[part][row] as i8),
            };
            self.link.put(base + 0xA0, 0x7F, u32::from(differs as u8))?;
        }
        Ok(())
    }
}

/// How strongly it has heard something, in dBm. The gain with which 802.11b has been heard only counts
/// outside those bounds.
pub(crate) fn signal(heard: &[u8; 32], [lower, upper]: [u8; 2]) -> Option<i8> {
    let strongest = match heard[0] & 0xF {
        0 => {
            let gain = heard[2] & 0x3F;
            let more = i16::from(lower.saturating_sub(gain));
            let less = i16::from(gain.saturating_sub(upper));
            i16::from(heard[1]) + 2 * (more - less)
        }
        1 => heard[1].max(heard[2]).into(),
        _ => return None,
    };
    Some((strongest - 110).clamp(-120, 0) as i8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signal_depends_on_the_gain() {
        let mut heard = [0; 32];
        (heard[1], heard[2]) = (60, 10);
        assert_eq!(signal(&heard, [5, 20]), Some(-50));
        assert_eq!(signal(&heard, [12, 20]), Some(-46));
        assert_eq!(signal(&heard, [5, 7]), Some(-56));
        heard[0] = 1;
        assert_eq!(signal(&heard, [12, 20]), Some(-50));
        heard[2] = 80;
        assert_eq!(signal(&heard, [12, 20]), Some(-30));
        heard[0] = 4;
        assert_eq!(signal(&heard, [12, 20]), None);
    }
}
