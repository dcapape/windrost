//! What was written inside the card when it was made: who it is, which radio and how many antennas it
//! has, and what was measured of it.

use crate::link::INSIDE;
use crate::model::{Kind, Radio, Which};
use wifi::{Band, Mac};

mod place {
    pub const CHIP: usize = 0x00;
    pub const MAC: usize = 0x02;
    pub const ANTENNAS: usize = 0x1A;
    pub const PARTS: usize = 0x1B;
    pub const CRYSTAL: usize = 0x1D;
    pub const LIGHTS: usize = 0x1E;
    pub const GAIN: usize = 0x22;
    pub const HEARD_TWO: usize = 0x23;
    pub const HEARD_FIVE: usize = 0x25;
    pub const LIMIT: usize = 0x27;
    pub const POWER_TWO: [usize; 2] = [0x29, 0x30];
    pub const POWER_FIVE: [usize; 2] = [0x3C, 0x53];
    pub const WARMTH_TWO: usize = 0x37;
    pub const WARMTH_FIVE: usize = 0x6A;
    pub const POWERS: usize = 0x6F;
    pub const BASE: usize = 0x78;
}

pub(crate) struct Fuse {
    words: [u16; INSIDE / 2],
    pub mac: Mac,
    /// Which part is tuned, or the number of one that is not known.
    pub radio: Result<Radio, u16>,
    /// With how many antennas it sends and with how many it hears.
    pub sends: u8,
    pub hears: u8,
    /// It hears with the second one, although it only hears with one.
    pub hears_with_second: bool,
    pub chooses_antenna: bool,
    pub has_switch: bool,
    /// It shares the antennas with Bluetooth.
    pub is_shared: bool,
    /// An amplifier outside for what is heard, in each band.
    pub amplifies: [bool; 2],
    /// The first version of some had another converter.
    pub is_tested: bool,
    /// Something that is taken from the first amplifier when sending, in each band.
    pub mixers: [u8; 2],
    pub has_limit: bool,
}

const fn low(word: u16) -> u8 {
    word as u8
}

const fn high(word: u16) -> u8 {
    (word >> 8) as u8
}

/// The address that it has, or the other one if it does not have a good one.
pub(crate) fn own_mac(inside: &[u8], spare: Mac) -> Mac {
    match inside.first_chunk() {
        Some(own) if own[0] & 1 == 0 && *own != [0; 6] => *own,
        _ => spare,
    }
}

impl Fuse {
    pub const EMPTY: Self = Self {
        words: [0; INSIDE / 2],
        mac: [0; 6],
        radio: Err(0),
        sends: 1,
        hears: 1,
        hears_with_second: false,
        chooses_antenna: false,
        has_switch: false,
        is_shared: false,
        amplifies: [false; 2],
        is_tested: false,
        mixers: [0; 2],
        has_limit: false,
    };

    /// `spare` is for one that does not have an address of its own.
    pub fn read(inside: &[u8; INSIDE], which: Which, spare: Mac) -> Self {
        let mut words = [0; INSIDE / 2];
        for (word, two) in words.iter_mut().zip(inside.as_chunks().0) {
            *word = u16::from_le_bytes(*two);
        }
        if words[place::ANTENNAS] == !0 {
            words[place::ANTENNAS] = 1 << 8 | 1 << 4 | 2;
        }
        if words[place::PARTS] == !0 {
            words[place::PARTS] = 0;
        }
        if low(words[place::CRYSTAL]) == 0xFF {
            words[place::CRYSTAL] &= 0xFF00;
        }
        if high(words[place::CRYSTAL]) == 0xFF {
            const USUAL: [u16; 3] = [0x5555, 0x2221, 0xA9F8];
            const BLINKS: u16 = 1 << 8;
            words[place::CRYSTAL] = words[place::CRYSTAL] & 0xFF | BLINKS;
            words[place::LIGHTS..][..3].copy_from_slice(&USUAL);
        }
        let mixer = |word: u16| if low(word) == 0xFF { 0 } else { low(word) & 7 };
        let mixers = [
            mixer(words[place::HEARD_TWO + 1]),
            mixer(words[place::HEARD_FIVE + 1]),
        ];
        // What cannot be is not believed.
        let usual = words[place::GAIN] & 0xFF00;
        for at in [place::HEARD_TWO, place::HEARD_FIVE] {
            const MOST: u8 = 10;
            let [first, second] = &mut words[at..at + 2] else {
                continue;
            };
            let own = |byte: u8| if byte > MOST { 0 } else { u16::from(byte) };
            *first = own(high(*first)) << 8 | own(low(*first));
            let gain = match high(*second) {
                0 | 0xFF => usual,
                _ => *second & 0xFF00,
            };
            *second = gain | own(low(*second));
        }

        let (antennas, parts) = (words[place::ANTENNAS], words[place::PARTS]);
        let radio = match which.kind {
            Kind::Rt3290 | Kind::Rt5390 | Kind::Rt5392 => words[place::CHIP],
            Kind::Rt5592 => 0x5592,
            _ => antennas >> 8 & 0xF,
        };
        let has = |bit: u16| parts & 1 << bit != 0;
        let diversity = parts >> 11 & 0b11;
        let old = [Kind::Rt3070, Kind::Rt3090, Kind::Rt3390].contains(&which.kind);
        let mac = own_mac(&inside[place::MAC * 2..], spare);
        const NOBODY_NEEDS: u8 = 0x50;
        Self {
            mac,
            radio: Radio::read(radio).ok_or(radio),
            // The third one that a few have to hear is not used.
            sends: (antennas >> 4 & 0xF).clamp(1, 2) as u8,
            hears: (antennas & 0xF).clamp(1, 2) as u8,
            hears_with_second: diversity == 3,
            chooses_antenna: old && diversity != 0,
            has_switch: has(0),
            is_shared: has(14),
            amplifies: [has(2), has(3)],
            is_tested: has(15),
            mixers,
            has_limit: low(words[place::LIMIT]) < NOBODY_NEEDS,
            words,
        }
    }

    fn byte(&self, at: usize) -> u8 {
        let word = self.words.get(at / 2).copied().unwrap_or(0);
        word.to_le_bytes()[at % 2]
    }

    /// How far its crystal is from where it should be.
    pub fn crystal(&self) -> u8 {
        low(self.words[place::CRYSTAL])
    }

    /// Who controls the lights, if it is the chip.
    pub fn light(&self) -> u8 {
        high(self.words[place::CRYSTAL]) & 0x7F
    }

    pub fn lights(&self) -> [u16; 3] {
        let first = place::LIGHTS;
        [first, first + 1, first + 2].map(|at| self.words[at])
    }

    /// How much what is heard in a channel is amplified.
    pub fn gain(&self, channel: u8) -> u8 {
        match channel {
            0..=14 => low(self.words[place::GAIN]),
            15..=64 => high(self.words[place::GAIN]),
            65..=128 => high(self.words[place::HEARD_TWO + 1]),
            _ => high(self.words[place::HEARD_FIVE + 1]),
        }
    }

    /// What each antenna hears less than it should.
    pub fn heard(&self, band: Band) -> [u8; 3] {
        let at = match band {
            Band::Two => place::HEARD_TWO,
            _ => place::HEARD_FIVE,
        };
        let (first, second) = (self.words[at], self.words[at + 1]);
        [low(first), high(first), low(second)]
    }

    /// The power of each antenna in a channel, by the place that it has in its table.
    pub fn powers(&self, at: usize) -> [i8; 2] {
        const TWO: usize = 14;
        match at.checked_sub(TWO) {
            None => place::POWER_TWO.map(|first| (self.byte(first * 2 + at) as i8).clamp(0, 31)),
            Some(at) => {
                place::POWER_FIVE.map(|first| (self.byte(first * 2 + at) as i8).clamp(-7, 15))
            }
        }
    }

    /// The power of each speed, four in each word.
    pub fn speeds(&self) -> [u16; 9] {
        let mut all = [0; 9];
        all.copy_from_slice(&self.words[place::POWERS..][..9]);
        all
    }

    /// How much leaves the antenna at the slowest speed.
    pub fn limit(&self, band: Band) -> u8 {
        let word = self.words[place::LIMIT];
        match band {
            Band::Two => low(word),
            _ => high(word),
        }
    }

    /// Between which measures of what is sent the power is right, and how much it is changed in each
    /// step beyond them. `None` if the card does not measure it.
    pub fn warmth(&self, band: Band) -> Option<([u8; 9], u8)> {
        const MEASURES: u16 = 1 << 1;
        if self.words[place::PARTS] & MEASURES == 0 {
            return None;
        }
        let first = 2 * match band {
            Band::Two => place::WARMTH_TWO,
            _ => place::WARMTH_FIVE,
        };
        let mut bounds = [0; 9];
        for (at, bound) in bounds.iter_mut().enumerate() {
            *bound = self.byte(first + at);
        }
        let step = self.byte(first + 9);
        (bounds[4] != 0xFF && step != 0xFF).then_some((bounds, step))
    }

    /// What this card wants in its baseband, instead of what everyone has.
    pub fn base(&self) -> impl Iterator<Item = (u8, u8)> + use<> {
        let mut all = [0; 16];
        all.copy_from_slice(&self.words[place::BASE..][..16]);
        let all = all.into_iter().filter(|word| ![0, !0].contains(word));
        all.map(|word| (high(word), low(word)))
    }

    /// How the two halves of the signal differ, for the RT5592: the size and the phase of the first
    /// antenna, and those of the second one.
    pub fn halves(&self, channel: u8) -> [u8; 4] {
        let (first, second) = match channel {
            ..=14 => (0x130, 0x133),
            36..=64 => (0x144, 0x14A),
            100..=138 => (0x146, 0x14C),
            140..=165 => (0x148, 0x14E),
            _ => return [0; 4],
        };
        [first, first + 1, second, second + 1].map(|at| self.byte(at))
    }

    /// How that is corrected.
    pub fn halves_control(&self) -> [u8; 2] {
        [0x13C, 0x13D].map(|at| match self.byte(at) {
            0xFF => 0,
            byte => byte,
        })
    }
}
