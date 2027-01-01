//! Tuning a channel: each radio has its own way, and then the rest of the chip follows it.

use crate::chip::Chip;
use crate::link::Link;
use crate::mac::register;
use crate::model::{Kind, Radio, version};
use crate::{Failure, Result, tables};
use wifi::{Band, Channel};

/// The most that the newest radios take, in each band.
const MOST: [u8; 2] = [0x27, 0x2B];

/// Where a channel is in the table of its radio, which is also where its power is in the card.
pub(crate) fn place(radio: Radio, number: u8) -> Option<usize> {
    match radio {
        Radio::Old { .. } => tables::CHANNELS_OLD.iter().position(|one| one.0 == number),
        Radio::Rf5592 => tables::CHANNELS_5592.iter().position(|one| one.0 == number),
        _ => tables::CHANNELS.iter().position(|one| one.0 == number),
    }
}

impl<L: Link> Chip<L> {
    pub(crate) fn tune(&mut self, channel: Channel) -> Result<(), L::Error> {
        let radio = self.radio;
        let is_five = channel.band != Band::Two;
        let number = channel.number;
        let is_possible = !is_five || radio.has_five();
        let Some(place) = place(radio, number).filter(|_| is_possible) else {
            return Err(Failure::Refused);
        };
        self.gain = self.fuse.gain(number);
        if self
            .channel
            .is_none_or(|before| before.band != channel.band)
        {
            self.set_antennas(channel.band)?;
        }
        let powers = self.fuse.powers(place);
        match radio {
            Radio::Old { .. } => self.tune_old(place, is_five, powers)?,
            Radio::Rf3020 { .. } => self.tune_3020(place, powers)?,
            Radio::Rf3052 => self.tune_3052(place, powers)?,
            Radio::Rf3290 => self.tune_3290(place, powers)?,
            Radio::Rf5390 => self.tune_5390(place, powers)?,
            Radio::Rf5592 => self.tune_5592(place, powers)?,
        }
        if matches!(radio, Radio::Rf3290 | Radio::Rf5390) {
            self.change_radio(30, 0x06, 0)?;
            self.change_radio(3, 0, 0x80)?;
        }
        self.follow(number)?;
        self.set_powers(channel.band)
    }

    fn tune_old(&mut self, place: usize, is_five: bool, powers: [i8; 2]) -> Result<(), L::Error> {
        const TUNES: u32 = 1 << 2;
        let [first, mut second, mut third, mut fourth] = tables::CHANNELS_OLD[place].1;
        fourth = fourth & !0x1F_8000 | u32::from(self.fuse.crystal()) << 15 & 0x1F_8000;
        if self.fuse.sends == 1 {
            second |= 1 << 14;
        }
        if self.fuse.hears == 1 {
            second |= 1 << 17;
        }
        second |= 1 << 6;
        if is_five {
            // Those that are below nothing are said without the seven more that it gives.
            let own = |power: i8| {
                let has_more = u32::from(power >= 0);
                let power = if power < 0 { power + 7 } else { power };
                (power.max(0) as u32) << 1 | has_more
            };
            third = third & !0x3E00 | own(powers[0]) << 9 & 0x3E00;
            fourth = fourth & !0x7C0 | own(powers[1]) << 6 & 0x7C0;
        } else {
            third = third & !0x3E00 | (powers[0] as u32) << 9 & 0x3E00;
            fourth = fourth & !0x7C0 | (powers[1] as u32) << 6 & 0x7C0;
        }
        fourth &= !(1 << 21);
        for (at, third) in [third & !TUNES, third | TUNES, third & !TUNES]
            .into_iter()
            .enumerate()
        {
            const SETTLES: u32 = 200;
            if at != 0 {
                self.link.pause(SETTLES)?;
            }
            for value in [first, second, third, fourth] {
                self.write_old_radio(value)?;
            }
        }
        Ok(())
    }

    /// Turns off the parts of the antennas that there are not.
    fn turn_off_antennas(&self) -> u8 {
        const THIRD: u8 = 0xC0;
        let hears = u8::from(self.fuse.hears == 1) << 4;
        let sends = u8::from(self.fuse.sends == 1) << 5;
        THIRD | hears | sends
    }

    fn tune_3020(&mut self, place: usize, powers: [i8; 2]) -> Result<(), L::Error> {
        let (_, n, r, k) = tables::CHANNELS[place];
        self.write_radio(2, n)?;
        self.change_radio(3, 0x0F, k & 0x0F)?;
        self.change_radio(6, 0x03, r & 0x03)?;
        self.change_radio(12, 0x1F, powers[0] as u8 & 0x1F)?;
        self.change_radio(13, 0x1F, powers[1] as u8 & 0x1F)?;
        self.change_radio(1, 0xFC, self.turn_off_antennas())?;
        self.change_radio(23, 0x7F, self.fuse.crystal() & 0x7F)?;
        let filter = match self.which.kind {
            Kind::Rt3390 => 0x4F,
            _ => self.filter & 0x7F,
        };
        self.change_radio(24, 0x7F, filter)?;
        self.change_radio(31, 0x7F, filter)?;
        self.change_radio(7, 0, 1)?;
        let value = self.read_radio(30)?;
        self.write_radio(30, value | 0x80)?;
        self.link.sleep(1);
        self.write_radio(30, value & !0x80)
    }

    fn tune_3052(&mut self, place: usize, powers: [i8; 2]) -> Result<(), L::Error> {
        let (number, n, r, k) = tables::CHANNELS[place];
        let is_five = number > 14;
        let saved = if is_five { [0x09, 0xFF] } else { self.saved };
        self.write_base(25, saved[0])?;
        self.write_base(26, saved[1])?;
        self.write_radio(2, n)?;
        self.write_radio(3, k)?;
        let divides = if is_five { 1 } else { 2 };
        self.change_radio(6, 0x0F, divides << 2 | r & 0x03)?;
        self.change_radio(5, 0x0C, if is_five { 0x08 } else { 0x04 })?;
        for (at, power) in [12, 13].into_iter().zip(powers) {
            // There is no way to say those that are below nothing, and they must not become more.
            let power = power.max(0) as u8;
            let value = match is_five {
                true => 7 << 5 | power & 0x03 | (power & 0x0C) << 1,
                false => 3 << 5 | power & 0x1F,
            };
            self.write_radio(at, value)?;
        }
        let off = match (self.fuse.is_shared, is_five) {
            (true, true) => 0xC0,
            (true, false) => 0xCC,
            (false, _) => self.turn_off_antennas(),
        };
        self.change_radio(1, 0xFC, off)?;
        self.change_radio(23, 0x7F, self.fuse.crystal() & 0x7F)?;
        self.write_radio(24, self.filter)?;
        self.write_radio(31, self.filter)?;

        let [mixer_two, mixer_five] = self.fuse.mixers;
        if is_five {
            self.change_radio(7, 0xDC, 0x14)?;
            self.write_radios(&[(9, 0xC0), (10, 0xF1), (11, 0x00), (15, 0x43)])?;
            self.write_radio(16, 0x78 | mixer_five)?;
            let [a, b, c] = match number {
                0..=64 => [0xB7, 0xF6, 0x3D],
                65..=128 => [0x74, 0xF4, 0x01],
                _ => [0x72, 0xF3, 0x01],
            };
            self.write_radios(&[(17, 0x23), (19, a), (20, b), (25, c)])?;
            self.write_radios(&[(26, 0x87), (27, 0x01), (29, 0x9F)])?;
        } else {
            self.write_radios(&[(7, 0xD8), (9, 0xC3), (10, 0xF1), (11, 0xB9), (15, 0x53)])?;
            self.write_radio(16, 0x48 | mixer_two)?;
            self.write_radios(&[(17, 0x23), (19, 0x93), (20, 0xB3), (25, 0x15)])?;
            self.write_radios(&[(26, 0x85), (27, 0x00), (29, 0x9B)])?;
        }
        const IS_TWO: u32 = 1 << 7;
        let band = if is_five { 0 } else { IS_TWO };
        self.link
            .change(register::PINS, IS_TWO << 8 | IS_TWO, band)?;
        self.change_radio(7, 0, 1)
    }

    /// What the last radios have in common.
    fn tune_new(&mut self, place: usize) -> Result<u8, L::Error> {
        let (number, n, r, k) = tables::CHANNELS[place];
        self.write_radio(8, n)?;
        self.write_radio(9, k)?;
        self.change_radio(11, 0x03, r & 0x03)?;
        Ok(number)
    }

    /// Those that are below nothing are left at nothing.
    fn set_power(&mut self, at: u8, power: i8, most: u8) -> Result<(), L::Error> {
        self.change_radio(at, 0x3F, (power.max(0) as u8).min(most))
    }

    fn tune_3290(&mut self, place: usize, powers: [i8; 2]) -> Result<(), L::Error> {
        let number = self.tune_new(place)?;
        self.set_power(49, powers[0], MOST[0])?;
        self.set_crystal()?;
        self.write_base(68, if number == 6 { 0x0C } else { 0x0B })?;
        let value = match number {
            0..=6 => 0x0F,
            7..=11 => 0x0E,
            _ => 0x0D,
        };
        self.write_base(59, value)
    }

    fn tune_5390(&mut self, place: usize, powers: [i8; 2]) -> Result<(), L::Error> {
        // What each of the first fourteen channels wants.
        const SHARED_55: [u8; 14] = [
            0x83, 0x83, 0x83, 0x73, 0x73, 0x63, 0x53, 0x53, 0x53, 0x43, 0x43, 0x43, 0x43, 0x43,
        ];
        const SHARED_59: [u8; 14] = [
            0x0E, 0x0E, 0x0E, 0x0E, 0x0E, 0x0B, 0x0A, 0x09, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07,
        ];
        const OLD_SHARED_59: [u8; 14] = [
            0x8B, 0x8B, 0x8B, 0x8B, 0x8B, 0x8B, 0x8B, 0x8A, 0x89, 0x88, 0x88, 0x86, 0x85, 0x84,
        ];
        const ALONE_55: [u8; 14] = [
            0x23, 0x23, 0x23, 0x23, 0x13, 0x13, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03,
        ];
        const ALONE_59: [u8; 14] = [
            0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x06, 0x05, 0x04, 0x04,
        ];
        const OLD_ALONE_59: [u8; 14] = [
            0x8F, 0x8F, 0x8F, 0x8F, 0x8F, 0x8F, 0x8F, 0x8D, 0x8A, 0x88, 0x88, 0x87, 0x87, 0x86,
        ];
        let is_5392 = self.which.kind == Kind::Rt5392;
        self.tune_new(place)?;
        self.set_power(49, powers[0], MOST[0])?;
        if is_5392 {
            self.set_power(50, powers[1], MOST[0])?;
        }
        self.change_radio(1, 0, if is_5392 { 0x3F } else { 0x0F })?;
        self.set_crystal()?;
        let is_late = self.which.is_from(Kind::Rt5390, version::RT5390_F);
        let is_shared = self.fuse.is_shared;
        if is_late {
            let all = if is_shared { SHARED_55 } else { ALONE_55 };
            self.write_radio(55, all[place])?;
        }
        let all = match (is_shared, is_late) {
            (true, true) => SHARED_59,
            (true, false) => OLD_SHARED_59,
            (false, true) => ALONE_59,
            (false, false) => OLD_ALONE_59,
        };
        self.write_radio(59, all[place])
    }

    fn tune_5592(&mut self, place: usize, powers: [i8; 2]) -> Result<(), L::Error> {
        let table = match self.is_fast_crystal {
            true => &tables::CHANNELS_5592_FAST,
            false => &tables::CHANNELS_5592,
        };
        let (number, n, k, modulo, r) = table[place];
        let is_five = number > 14;
        let core = if is_five { 5 } else { 0 };
        self.link.put(register::VOLTAGE, 0b111 << 26, core)?;
        self.write_radio(8, n as u8)?;
        let (modulo, high) = (modulo.wrapping_sub(8), (n >> 8) as u8 & 1);
        self.change_radio(9, 0x9F, k & 0x0F | high << 4 | (modulo >> 2 & 1) << 7)?;
        let r = r.wrapping_sub(1) & 0x03;
        self.change_radio(11, 0xC3, r | (modulo & 0x03) << 6)?;
        if is_five {
            self.write_radios(&FIVE_5592)?;
            self.write_radios(&part_5592(number))?;
        } else {
            self.write_radios(&TWO_5592)?;
            let value = if number <= 10 { 0x07 } else { 0x06 };
            self.write_radios(&[(23, value), (59, value), (55, 0x43)])?;
        }
        for (at, power) in [49, 50].into_iter().zip(powers) {
            self.set_power(at, power, MOST[usize::from(is_five)])?;
        }
        let second = u8::from(self.fuse.hears == 2) << 4 | u8::from(self.fuse.sends == 2) << 5;
        self.write_radio(1, 0x0F | second)?;
        self.write_radios(&[(6, 0xE4), (30, 0x10), (31, 0x80), (32, 0x80)])?;
        self.set_crystal()?;
        self.change_radio(3, 0, 0x80)?;
        self.set_gains()?;
        let pick = |two: u8, five: u8| if is_five { five } else { two };
        for (at, two, five) in [
            (79, 0x1C, 0x18),
            (80, 0x0E, 0x08),
            (81, 0x3A, 0x38),
            (82, 0x62, 0x92),
        ] {
            self.write_base(at, pick(two, five))?;
        }
        for (at, two, five) in [
            (128, 0xE0, 0xF0),
            (129, 0x1F, 0x1E),
            (130, 0x38, 0x28),
            (131, 0x32, 0x20),
            (133, 0x28, 0x7F),
            (124, 0x19, 0x7F),
        ] {
            self.write_second(at, pick(two, five))?;
        }
        Ok(())
    }

    fn set_gains(&mut self) -> Result<(), L::Error> {
        let value = 0x37_u8.wrapping_sub(self.gain);
        (62..=64).try_for_each(|at| self.write_base(at, value))
    }

    /// The rest of the chip, for the channel that the radio has.
    fn follow(&mut self, number: u8) -> Result<(), L::Error> {
        let is_five = number > 14;
        let kind = self.which.kind;
        self.set_gains()?;
        self.write_base(86, 0)?;
        let amplifies = self.fuse.amplifies[usize::from(is_five)];
        if is_five {
            self.write_base(82, if kind == Kind::Rt3572 { 0x94 } else { 0xF2 })?;
            self.write_base(75, if amplifies { 0x46 } else { 0x50 })?;
        } else if ![Kind::Rt5390, Kind::Rt5392].contains(&kind) {
            self.write_base(82, if amplifies { 0x62 } else { 0x84 })?;
            self.write_base(75, if amplifies { 0x46 } else { 0x50 })?;
        }
        let band = if is_five { 0b010 } else { 0b100 };
        self.link.change(register::BAND, 0b111, band)?;
        if kind == Kind::Rt3572 {
            self.write_radio(8, 0)?;
        }
        self.link
            .write(register::SENDING_PINS, self.sending_pins(is_five))?;
        let gain = self.gain;
        if kind == Kind::Rt3572 {
            self.write_radio(8, 0x80)?;
            let value = match is_five {
                false => gain.wrapping_mul(2).wrapping_add(0x1C),
                true => (u16::from(gain) * 5 / 3 + 0x22) as u8,
            };
            self.write_each(66, value)?;
        }
        if kind == Kind::Rt5592 {
            self.write_second(141, 0x1A)?;
            let least: u8 = if is_five { 0x24 } else { 0x1C };
            self.write_each(66, least.wrapping_add(gain.wrapping_mul(2)))?;
            self.correct_halves(number)?;
        }
        self.change_base(4, 0b11 << 3, 0)?;
        self.change_base(3, 1 << 5, 0)?;
        if kind == Kind::Rt2860 && self.which.version == version::RT2860_C {
            for (at, value) in [(69, 0x16), (70, 0x08), (73, 0x11)] {
                self.write_base(at, value)?;
            }
        }
        self.link.sleep(1);
        // They are emptied when they are read.
        for at in [0x1130, 0x1134, 0x1138] {
            self.link.read(at)?;
        }
        Ok(())
    }

    /// Which amplifiers work: those that send in this band, and all those that hear.
    fn sending_pins(&self, is_five: bool) -> u32 {
        const TURNS: u32 = 1 << 16 | 1 << 18;
        let mut pins = TURNS | 0x300 | self.sending_antennas(is_five);
        if self.fuse.is_shared {
            pins |= 1 << 1;
        }
        if self.fuse.hears == 2 {
            pins |= 0xC00;
        }
        pins
    }

    fn sending_antennas(&self, is_five: bool) -> u32 {
        let first = if is_five { 0b01 } else { 0b10 };
        match self.fuse.sends {
            1 => first,
            _ => first | first << 2,
        }
    }

    fn correct_halves(&mut self, number: u8) -> Result<(), L::Error> {
        let halves = self.fuse.halves(number);
        let [compensation, imbalance] = self.fuse.halves_control();
        for (at, value) in [0x2C, 0x2D, 0x4A, 0x4B].into_iter().zip(halves) {
            self.write_base(158, at)?;
            self.write_base(159, value)?;
        }
        for (at, value) in [(0x04, compensation), (0x03, imbalance)] {
            self.write_base(158, at)?;
            self.write_base(159, value)?;
        }
        Ok(())
    }

    /// The radio drifts while it warms up, and from time to time it has to be tuned again.
    pub(crate) fn tune_again(&mut self, is_five: bool) -> Result<(), L::Error> {
        const SENDERS: u32 = 0x0300_000F;
        if matches!(self.radio, Radio::Old { .. }) {
            return Ok(());
        }
        self.link.change(register::SENDING_PINS, SENDERS, 0)?;
        match self.radio {
            Radio::Rf3020 { .. } | Radio::Rf3052 => self.change_radio(7, 0, 1)?,
            _ => {
                self.change_radio(3, 0, 0x80)?;
                self.link.sleep(1);
            }
        }
        let own = self.sending_antennas(is_five);
        self.link.change(register::SENDING_PINS, 0, own)
    }
}

const TWO_5592: [(u8, u8); 29] = [
    (10, 0x90),
    (11, 0x4A),
    (12, 0x52),
    (13, 0x42),
    (22, 0x40),
    (24, 0x4A),
    (25, 0x80),
    (27, 0x42),
    (36, 0x80),
    (37, 0x08),
    (38, 0x89),
    (39, 0x1B),
    (40, 0x0D),
    (41, 0x9B),
    (42, 0xD5),
    (43, 0x72),
    (44, 0x0E),
    (45, 0xA2),
    (46, 0x6B),
    (48, 0x10),
    (51, 0x3E),
    (52, 0x48),
    (54, 0x38),
    (56, 0xA1),
    (57, 0x00),
    (58, 0x39),
    (60, 0x45),
    (61, 0x91),
    (62, 0x39),
];

const FIVE_5592: [(u8, u8); 14] = [
    (10, 0x97),
    (11, 0x40),
    (25, 0xBF),
    (27, 0x42),
    (36, 0x00),
    (37, 0x04),
    (38, 0x85),
    (40, 0x42),
    (41, 0xBB),
    (42, 0xD7),
    (45, 0x41),
    (48, 0x00),
    (57, 0x77),
    (60, 0x05),
];

/// What changes inside the band of 5 GHz.
fn part_5592(number: u8) -> [(u8, u8); 18] {
    let pick = |last: u8, low: u8, high: u8| if number <= last { low } else { high };
    match number {
        ..=64 => [
            (61, 0x01),
            (12, 0x2E),
            (13, 0x22),
            (22, 0x60),
            (23, 0x7F),
            (24, pick(50, 0x09, 0x07)),
            (39, 0x1C),
            (43, 0x5B),
            (44, 0x40),
            (46, 0x00),
            (51, 0xFE),
            (52, 0x0C),
            (54, 0xF8),
            (55, pick(50, 0x06, 0x04)),
            (56, pick(50, 0xD3, 0xBB)),
            (58, 0x15),
            (59, 0x7F),
            (62, 0x15),
        ],
        _ => [
            (61, 0x01),
            (12, 0x0E),
            (13, 0x42),
            (22, 0x40),
            (23, pick(153, 0x3C, 0x38)),
            (24, pick(153, 0x06, 0x05)),
            (39, pick(138, 0x1A, 0x18)),
            (43, pick(138, 0x3B, 0x1B)),
            (44, pick(138, 0x20, 0x10)),
            (46, pick(138, 0x18, 0x08)),
            (51, pick(124, 0xFC, 0xEC)),
            (52, 0x06),
            (54, 0xEB),
            (55, pick(138, 0x01, 0x00)),
            (56, pick(128, 0xBB, 0xAB)),
            (58, pick(116, 0x1D, 0x15)),
            (59, pick(138, 0x3F, 0x7C)),
            (62, pick(116, 0x1D, 0x15)),
        ],
    }
}
