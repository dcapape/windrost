//! What was written in an MT76x0 when it was made. Who it is and which bands it has are where the other
//! ones have them, but not what was measured of its radio.

use crate::fuse::{Fuse, Hears};
use wifi::Band;
use wifi_card::wide::Width;

mod place {
    pub const MODE: usize = 0x24;
    pub const KIND: usize = 0x22;
    pub const FIRST_CONFIG: usize = 0x34;
    pub const SECOND_CONFIG: usize = 0x36;
    pub const CRYSTAL: usize = 0x3A;
    /// How much what is heard is amplified: in 2.4 GHz, and in each of the three parts of 5 GHz.
    pub const GAIN_TWO: usize = 0x44;
    pub const GAINS_FIVE: [usize; 3] = [0x45, 0x49, 0x4D];
    pub const HEARD_TWO: usize = 0x46;
    pub const HEARD_FIVE: usize = 0x4A;
    pub const WIDER_TWO: usize = 0x50;
    pub const WIDER_FIVE: usize = 0x51;
    pub const WIDEST: usize = 0xD3;
    pub const POWERS_TWO: usize = 0x52;
    pub const POWERS_FIVE: usize = 0x78;
    pub const HEAT: usize = 0xD1;
    /// Where the second and the third parts of 5 GHz begin.
    pub const MIDDLE: usize = 0xDC;
    pub const HIGH: usize = 0xDD;
    /// Up to which channel the first table of the heat in 5 GHz is, and how hot it was when the power
    /// was measured.
    pub const HEAT_BOUND: usize = 0x10C;
    pub const HEAT_MEASURED: usize = 0x10D;
    pub const FASTEST: usize = 0x12C;
}

/// The channels of 5 GHz whose power was measured, in the order in which it is written. Those that are
/// in the middle of 40 MHz are there too.
const MEASURED: [u8; 39] = [
    36, 38, 40, 44, 46, 48, 52, 54, 56, 60, 62, 64, 100, 102, 104, 108, 110, 112, 116, 118, 120,
    124, 126, 128, 132, 134, 136, 140, 149, 151, 153, 157, 159, 161, 165, 167, 169, 171, 173,
];

/// A number of six bits with its sign, in halves of dB.
pub(super) fn six(value: u8) -> i32 {
    i32::from((value << 2) as i8 >> 2)
}

/// And back. What does not fit stays at the end.
pub(super) fn to_six(value: i32) -> u8 {
    value.clamp(-32, 31) as u8 & 0x3F
}

/// From which degrees on the power changes, as the sensor says them: below and above. The first one of
/// each is where nothing changes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Heat {
    below: [i32; 8],
    above: [i32; 8],
}

impl Heat {
    /// How much has to be added to the power, in halves of dB.
    pub fn level(&self, heat: i32) -> i32 {
        const EACH: i32 = 2;
        let steps = |is_there: &dyn Fn(usize) -> bool| {
            let found = (1..8).find(|&at| is_there(at)).unwrap_or(8);
            EACH * (found as i32 - 1)
        };
        if heat < self.below[1] {
            -steps(&|at| heat >= self.below[at])
        } else if heat > self.above[1] {
            steps(&|at| heat <= self.above[at])
        } else {
            0
        }
    }
}

/// The registers with the power of each speed, and what they have before anything is known.
pub(super) const POWERS: [(u32, u32); 8] = [
    (0x1314, 0x3A3A_3A3A),
    (0x1318, 0x3A3A_3A3A),
    (0x131C, 0x3A3A_3A3A),
    (0x1320, 0x3A3A_3A3A),
    (0x1324, 0x3A3A_3A3A),
    (0x13D4, 0x3A3A_3A3A),
    (0x13D8, 0x003A),
    (0x13DC, 0x003A),
];

pub(super) struct Written<'a>(pub &'a Fuse);

impl Written<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.0.byte(at)
    }

    fn signed(&self, at: usize) -> i32 {
        i32::from(self.byte(at) as i8)
    }

    /// It says how the amplifiers around the chip are. Without that it cannot be used: with the numbers
    /// of others, the radio could be damaged.
    pub fn says_amplifiers(&self) -> bool {
        ![0, 0xFFFF].contains(&self.0.half(place::FIRST_CONFIG))
    }

    /// The current of its last amplifier is already measured.
    pub fn has_current(&self) -> bool {
        self.0.half(place::FIRST_CONFIG) & 1 << 10 != 0
    }

    /// What is sent and what is heard share the antenna through a switch outside.
    pub fn has_switch(&self) -> bool {
        self.byte(place::MODE) >> 4 & 0b11 == 0b11
    }

    /// It has an antenna for each band, or for Bluetooth.
    pub fn has_two_antennas(&self) -> bool {
        self.0.half(place::KIND) & 1 << 15 != 0
    }

    /// Which antenna is used is chosen with what is around the chip.
    pub fn chooses_outside(&self) -> bool {
        const HAS_SEVERAL: u16 = 1 << 11;
        const IS_INSIDE: u16 = 1 << 12;
        self.0.half(place::SECOND_CONFIG) & (HAS_SEVERAL | IS_INSIDE) == HAS_SEVERAL
    }

    /// How the crystal has to be tuned to give what it says.
    pub fn trim(&self) -> u8 {
        const MOST: u8 = 0xBF;
        match self.byte(place::CRYSTAL) {
            0xFF => 0,
            trim => trim.min(MOST),
        }
    }

    /// How much what is heard is amplified before the chip, by the channel in the middle.
    pub fn gain(&self, band: Band, center: u8) -> u8 {
        let known = |at| Some(self.byte(at)).filter(|&gain| gain != 0xFF);
        if band == Band::Two {
            return known(place::GAIN_TWO).unwrap_or(0);
        }
        let bound = |at, usual| known(at).unwrap_or(usual);
        let (middle, high) = (bound(place::MIDDLE, 100), bound(place::HIGH, 137));
        let part = match center {
            _ if center < middle => 0,
            _ if center < high => 1,
            _ => 2,
        };
        let own = known(place::GAINS_FIVE[part]).filter(|&gain| gain != 0);
        own.or(known(place::GAINS_FIVE[0])).unwrap_or(0)
    }

    pub fn hears(&self, band: Band, center: u8) -> Hears {
        let at = match band {
            Band::Two => place::HEARD_TWO,
            _ => place::HEARD_FIVE,
        };
        let offset = Some(self.signed(at)).filter(|offset| (-10..=10).contains(offset));
        Hears {
            offsets: [offset.unwrap_or(0), 0],
            is_single: true,
            gain: self.gain(band, center).into(),
            ..Hears::default()
        }
    }

    /// The power of a channel by the one in the middle, in halves of dB. One where nothing was measured
    /// speaks as low as it can.
    pub fn power(&self, band: Band, center: u8) -> u8 {
        const USUAL: u8 = 5;
        const MOST: u8 = 0x3F;
        let at = match band {
            Band::Two => (1..=14)
                .contains(&center)
                .then(|| place::POWERS_TWO + usize::from(center) - 1),
            _ => {
                // With 80 MHz there is nobody in the middle: it is that of the second one.
                let near = match center {
                    42 | 58 | 106 | 122 | 155 => center - 2,
                    _ => center,
                };
                let found = MEASURED.iter().position(|&one| one == near);
                found.map(|at| place::POWERS_FIVE + at)
            }
        };
        match at.map(|at| self.byte(at)) {
            Some(power @ 0..=MOST) => power,
            Some(_) => USUAL,
            None => 0,
        }
    }

    /// How much more with that width, in halves of dB.
    fn more(&self, at: usize) -> i32 {
        const IS_USED: u8 = 1 << 7;
        const IS_MORE: u8 = 1 << 6;
        let value = self.byte(at);
        let amount = i32::from(value & 0x1F);
        match value {
            0xFF => 0,
            _ if value & IS_USED == 0 => 0,
            _ if value & IS_MORE != 0 => amount,
            _ => -amount,
        }
    }

    /// What is written in each one of the registers of `POWERS`.
    pub fn powers(&self, band: Band, width: Width) -> [u32; 8] {
        const NOTHING: usize = usize::MAX;
        // Where each half is.
        let places = match band {
            Band::Two => [
                [0xDE, 0xE0],
                [0xE2, 0xE4],
                [0xE6, 0xE8],
                [0xEA, 0xEC],
                [0xEE, NOTHING],
            ],
            _ => [
                [NOTHING, 0x120],
                [0x122, 0x124],
                [0x126, NOTHING],
                [NOTHING, 0xEC],
                [0xEE, NOTHING],
            ],
        };
        let more = match (width, band) {
            (Width::Twenty, _) => 0,
            (_, Band::Two) => self.more(place::WIDER_TWO),
            _ => self.more(place::WIDER_FIVE),
        };
        let mut all = POWERS.map(|(_, usual)| usual);
        for (power, halves) in all.iter_mut().zip(places) {
            let is_there = |&at: &usize| at != NOTHING && self.0.half(at) != 0xFFFF;
            if !halves.iter().any(is_there) {
                // Nobody measured it: it stays low.
                continue;
            }
            let mut bytes = [0; 4];
            for (two, at) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(halves) {
                if at != NOTHING {
                    *two = [at, at + 1].map(|at| to_six(six(self.byte(at)) + more));
                }
            }
            *power = u32::from_le_bytes(bytes);
        }
        // The last speed of each kind is apart.
        let second = |power: u32| power >> 8 & 0x3F;
        let fastest = match self.byte(place::FASTEST) {
            0xFF => 0x3A,
            own => to_six(six(own) + self.more(place::WIDEST)),
        };
        let fastest = u32::from(fastest);
        all[5] = second(all[1]) | second(all[2]) << 16;
        all[6] = fastest << 24 | fastest << 16 | second(all[3]);
        all[7] = second(all[4]);
        all
    }

    /// What the sensor says at 25 degrees.
    pub fn usual_heat(&self) -> i32 {
        const USUAL: i32 = -10;
        match self.byte(place::HEAT) {
            0xFF => USUAL,
            _ => self.signed(place::HEAT),
        }
    }

    fn heats(&self, below: usize, above: usize) -> Option<Heat> {
        let mut heat = Heat {
            below: [0; 8],
            above: [0; 8],
        };
        for step in 1..8 {
            heat.below[step] = self.signed(below - (step - 1));
            heat.above[step] = self.signed(above + step - 1);
        }
        // With a table that nobody has filled, it would speak 7 dB louder.
        let all = || heat.below[1..].iter().chain(&heat.above[1..]);
        let is_empty = [0, -1].iter().any(|one| all().all(|other| other == one));
        let usual = self.signed(place::HEAT);
        for one in heat.below.iter_mut().chain(&mut heat.above) {
            *one = (*one + usual).clamp(-128, 127);
        }
        (!is_empty).then_some(heat)
    }

    /// How the power changes with the heat, and how much of that it already had when it was measured.
    pub fn heat(&self, band: Band, channel: u8) -> Option<(Heat, i32)> {
        const FOLLOWS: u16 = 1 << 1;
        if self.0.half(place::SECOND_CONFIG) & FOLLOWS == 0 {
            return None;
        }
        let two = self.heats(0x1B6, 0x1B7);
        let own = match band {
            Band::Two => two,
            _ if channel <= self.byte(place::HEAT_BOUND) => self.heats(0xF6, 0xF7),
            _ => self.heats(0x104, 0x105),
        };
        // That is looked for in the table of 2.4 GHz for both.
        let measured = self.signed(place::HEAT_MEASURED);
        Some((own?, two.map_or(0, |two| two.level(measured))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::INSIDE;

    fn fuse(known: &[(usize, u8)]) -> Fuse {
        let mut all = [0xFF; INSIDE];
        for &(at, value) in known {
            all[at] = value;
        }
        Fuse::read(all)
    }

    #[test]
    fn numbers_of_six_bits() {
        assert_eq!([0, 0x1F, 0x3F, 0x20, 0x3A].map(six), [0, 31, -1, -32, -6]);
        for value in -32..32 {
            assert_eq!(six(to_six(value)), value);
        }
        assert_eq!([-100, 100].map(to_six), [0x20, 0x1F]);
    }

    #[test]
    fn a_card_without_anything_written_speaks_low() {
        let fuse = fuse(&[]);
        let own = Written(&fuse);
        assert!(!own.says_amplifiers());
        for band in [Band::Two, Band::Five] {
            for center in 0..=255 {
                assert!(own.power(band, center) <= 5);
                assert_eq!(own.gain(band, center), 0);
            }
            let powers = own.powers(band, Width::Eighty);
            let low = [0x3A3A_3A3A, 0x003A_003A, 0x3A3A_003A, 0x3A];
            assert!(powers.iter().all(|one| low.contains(one)), "{powers:x?}");
            assert_eq!(own.heat(band, 1), None);
        }
        assert_eq!((own.trim(), own.usual_heat()), (0, -10));
    }

    #[test]
    fn where_each_channel_was_measured() {
        let mut all = [0; INSIDE];
        for (at, byte) in all[0x52..0xA0].iter_mut().enumerate() {
            *byte = at as u8 & 0x3F;
        }
        let fuse = Fuse::read(all);
        let own = Written(&fuse);
        assert_eq!([1, 14].map(|one| own.power(Band::Two, one)), [0, 13]);
        let first = 0x78 - 0x52;
        for (center, at) in [(36, 0), (38, 1), (64, 11), (100, 12), (140, 27), (173, 38)] {
            assert_eq!(
                own.power(Band::Five, center),
                (first + at) & 0x3F,
                "{center}"
            );
        }
        // Those of 80 MHz are like that of the one below the middle.
        for (center, near) in [(42, 40), (58, 56), (106, 104), (122, 120), (155, 153)] {
            assert_eq!(own.power(Band::Five, center), own.power(Band::Five, near));
        }
        assert_eq!(own.power(Band::Five, 138), 0);
    }

    #[test]
    fn the_power_with_the_width() {
        let known = [
            (0x50, 0xC4),
            (0xDE, 0x3E),
            (0xDF, 0x1E),
            (0xE0, 0x02),
            (0xE1, 0x20),
        ];
        let fuse = fuse(&known);
        let own = Written(&fuse);
        // Two of each, with its sign.
        assert_eq!(own.powers(Band::Two, Width::Twenty)[0], 0x2002_1E3E);
        // 2 dB more, without going around.
        assert_eq!(own.powers(Band::Two, Width::Forty)[0], 0x2406_1F02);
    }

    #[test]
    fn steps_of_heat() {
        let mut known = vec![(0x36, 2), (0xD1, 10), (0x10D, 10)];
        for step in 0..7 {
            known.push((0x1B6 - step, (-10 * (step as i8 + 1)) as u8));
            known.push((0x1B7 + step, 10 * (step as u8 + 1)));
        }
        known.push((0x37, 0));
        let fuse = fuse(&known);
        let (heat, before) = Written(&fuse).heat(Band::Two, 6).unwrap();
        assert_eq!(before, 0);
        // It was at 10 when everything was as usual.
        let said = [10, 0, 20, -1, 21, 31, -11, 127, -128];
        let levels = said.map(|said| heat.level(said));
        assert_eq!(levels, [0, 0, 0, -2, 2, 4, -4, 14, -14]);
        // Nobody filled those of 5 GHz.
        assert_eq!(Written(&fuse).heat(Band::Five, 36), None);
    }

    extern crate std;
    use std::vec;
}
