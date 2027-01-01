//! What was written in each card when it was made: who it is, which bands it has, and what was measured
//! of its radio.

use crate::link::INSIDE;
use wifi::{Band, Channel, Mac};
use wifi_card::wide::Width;

/// Something that was measured, or not.
fn is_written(byte: u8) -> bool {
    byte != 0 && byte != 0xFF
}

/// A number with its sign apart: in the last bit, which is one if it is positive.
fn signed(value: u8, bits: u32) -> i32 {
    let sign = 1 << (bits - 1);
    let number = i32::from(value & (sign - 1));
    if value & sign != 0 { number } else { -number }
}

/// The same, but one more bit says whether it counts.
fn signed_if_used(value: u8) -> i32 {
    match value & 1 << 7 {
        0 => 0,
        _ => signed(value, 7),
    }
}

fn signed_if_written(value: u8) -> i32 {
    match is_written(value) {
        true => signed_if_used(value),
        false => 0,
    }
}

mod place {
    pub const MAC: usize = 0x04;
    pub const CARD: usize = 0x0A;
    pub const FIRST_CONFIG: usize = 0x34;
    pub const SECOND_CONFIG: usize = 0x36;
    pub const CRYSTAL: usize = 0x3A;
    pub const THIRD_CONFIG: usize = 0x42;
    pub const GAINS: usize = 0x44;
    pub const HEARD_TWO: usize = 0x46;
    pub const HEARD_FIVE: usize = 0x4A;
    pub const WIDER: usize = 0x50;
    pub const WIDEST: usize = 0x52;
    pub const OUTSIDE: usize = 0x54;
    pub const POWERS_TWO: [usize; 2] = [0x56, 0x5C];
    pub const POWERS_FIVE: [usize; 2] = [0x62, 0x80];
    pub const OTHER_CRYSTAL: usize = 0x9E;
    pub const SLOPE_FIVE: usize = 0xF2;
    pub const SLOPE_TWO: usize = 0xF4;
    pub const TARGET_TWO: usize = 0xF6;
    pub const HIGH_TWO: usize = 0xF8;
    pub const HIGH_FIVE: usize = 0xFA;
    pub const RESISTOR: usize = 0x138;
}

/// The powers of each speed, in halves of dB: those of 802.11b, those of 802.11g, those of 802.11n and
/// the two last ones of 802.11ac.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Powers {
    pub all: [i32; 30],
}

impl Powers {
    pub fn oldest(&self) -> &[i32] {
        &self.all[..4]
    }

    pub fn old(&self) -> &[i32] {
        &self.all[4..12]
    }

    pub fn faster(&self) -> &[i32] {
        &self.all[12..28]
    }

    pub fn fastest(&self) -> &[i32] {
        &self.all[28..]
    }
}

/// What was measured of what an antenna sends.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Sender {
    pub slope: u8,
    pub offset: u8,
    pub target: i32,
    pub more: i32,
}

/// What was measured of what is sent in a channel.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Sends {
    pub target: i32,
    /// How much more with that width.
    pub more: i32,
    pub senders: [Sender; 2],
}

/// How what is heard is amplified in a channel.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Hears {
    /// What is added when the signal is weak, in each antenna.
    pub high: [i32; 2],
    pub offsets: [i32; 2],
    /// It has a single antenna, and what it says of the other one is not anything.
    pub is_single: bool,
    /// How much is taken from what the chip says of the signal.
    pub gain: i32,
    /// All of them, as its program wants them.
    pub all: u32,
}

/// How the power changes with the heat.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Heat {
    /// What the sensor said at 25 degrees.
    pub usual: i32,
    pub least: i32,
    pub most: i32,
    /// How many degrees each step is, above and below.
    pub above: i32,
    pub below: i32,
}

pub(crate) struct Fuse([u8; INSIDE]);

/// The groups of channels of 5 GHz in which it was measured.
fn group(channel: u8) -> usize {
    match channel {
        184..=196 => 0,
        0..=48 => 1,
        49..=64 => 2,
        65..=114 => 3,
        115..=144 => 4,
        _ => 5,
    }
}

impl Fuse {
    pub const EMPTY: Self = Self([0xFF; INSIDE]);

    pub fn read(all: [u8; INSIDE]) -> Self {
        Self(all)
    }

    pub fn byte(&self, at: usize) -> u8 {
        self.0.get(at).copied().unwrap_or(0xFF)
    }

    pub fn half(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.byte(at), self.byte(at + 1)])
    }

    /// Of which chip it says that it is.
    pub fn card(&self) -> u16 {
        match self.half(0) {
            0 => self.half(place::CARD),
            card => card,
        }
    }

    /// Its address, if it is one.
    pub fn mac(&self) -> Option<Mac> {
        const IS_FOR_MANY: u8 = 1 << 0;
        let mac: Mac = *self.0[place::MAC..].first_chunk()?;
        (mac[0] & IS_FOR_MANY == 0 && mac != [0; 6]).then_some(mac)
    }

    fn first_config(&self) -> u16 {
        self.half(place::FIRST_CONFIG)
    }

    fn second_config(&self) -> u16 {
        self.half(place::SECOND_CONFIG)
    }

    /// Those that tell its program how the card is.
    pub fn configs(&self) -> u32 {
        const IS_SAID: u32 = 1 << 31;
        let first = u32::from(self.first_config() >> 8);
        IS_SAID | first | u32::from(self.second_config() & 0xFF) << 8
    }

    pub fn has(&self, band: Band) -> bool {
        const ONLY_TWO: u16 = 1;
        const ONLY_FIVE: u16 = 2;
        match (self.first_config() >> 12 & 0b11, band) {
            (ONLY_TWO, Band::Two) | (ONLY_FIVE, Band::Five) => true,
            (ONLY_TWO | ONLY_FIVE, _) => false,
            (_, Band::Two | Band::Five) => true,
            _ => false,
        }
    }

    /// Which of the two kinds of crystal it has. The others do not need anything.
    pub fn crystal(&self) -> u16 {
        self.half(place::THIRD_CONFIG) >> 9 & 0b11
    }

    /// How the crystal has to be tuned to give what it says.
    pub fn trim(&self) -> u32 {
        const USUAL: u8 = 0x14;
        const IS_NEGATIVE: u8 = 0x80;
        let [more, trim] = self.half(place::OTHER_CRYSTAL).to_le_bytes();
        let offset = i32::from(more & 0x7F);
        let offset = match more {
            0xFF => 0,
            _ if more & IS_NEGATIVE != 0 => -offset,
            _ => offset,
        };
        let known = [trim, self.byte(place::CRYSTAL)];
        let trim = known.into_iter().find(|&one| is_written(one));
        (i32::from(trim.unwrap_or(USUAL) & 0x7F) + offset) as u32 & 0x7F
    }

    /// Its resistor has to be measured when it is turned on.
    pub fn measures_resistor(&self) -> bool {
        self.byte(place::RESISTOR) != 0xFF
    }

    /// There is an amplifier outside the chip for what is sent.
    pub fn has_sender_outside(&self, band: Band) -> bool {
        let inside = if band == Band::Two { 1 << 8 } else { 1 << 9 };
        self.first_config() & inside == 0
    }

    /// And for what is heard.
    pub fn has_hearer_outside(&self, band: Band) -> bool {
        let outside = if band == Band::Two { 1 << 2 } else { 1 << 3 };
        self.second_config() & outside != 0
    }

    /// The power is corrected with the heat.
    fn follows_heat(&self) -> bool {
        const IS_MEASURED: u16 = 1 << 15;
        const FOLLOWS: u16 = 1 << 1;
        self.half(place::OUTSIDE) & IS_MEASURED != 0 && self.second_config() & FOLLOWS != 0
    }

    /// The power is corrected with what goes out.
    pub fn follows_power(&self) -> bool {
        const FOLLOWS: u16 = 1 << 13;
        !self.follows_heat() && self.second_config() & FOLLOWS != 0
    }

    pub fn heat(&self, band: Band) -> Option<Heat> {
        if !self.follows_heat() || !self.has_sender_outside(band) {
            return None;
        }
        let [five, usual] = self.half(place::OUTSIDE).to_le_bytes();
        let (slope, bounds) = match band {
            Band::Two => (place::SLOPE_TWO, self.byte(place::WIDEST + 1)),
            _ => (place::SLOPE_FIVE, five),
        };
        let [above, below] = self.half(slope).to_le_bytes();
        if above == 0 || below == 0 {
            return None;
        }
        Some(Heat {
            usual: i32::from(usual & 0x7F),
            least: -i32::from(bounds & 0xF),
            most: i32::from(bounds >> 4),
            above: above.into(),
            below: below.into(),
        })
    }

    pub fn powers(&self, band: Band) -> Powers {
        const OLDEST: usize = 0xA0;
        const OLD_TWO: [usize; 2] = [0xA2, 0xA4];
        const OLD_FIVE: [usize; 2] = [0xB2, 0xB4];
        const FASTER: [usize; 4] = [0xA6, 0xA8, 0xAA, 0xAC];
        const FASTEST: usize = 0xBF;
        let old = if band == Band::Two { OLD_TWO } else { OLD_FIVE };
        let places = [OLDEST].into_iter().chain(old).chain(FASTER);
        // Each one is that of two speeds.
        let bytes = places.flat_map(|at| [at, at, at + 1, at + 1]);
        let mut all = [0; 30];
        for (power, at) in all.iter_mut().zip(bytes) {
            *power = signed_if_written(self.byte(at));
        }
        if band != Band::Two {
            all[28..].fill(signed_if_written(self.byte(FASTEST)));
        }
        Powers { all }
    }

    pub fn sends(&self, channel: Channel, width: Width) -> Sends {
        let is_two = channel.band == Band::Two;
        let number = channel.number;
        let (places, more, target) = if is_two {
            let more = match number {
                0..6 => 3,
                6..11 => 4,
                _ => 5,
            };
            (place::POWERS_TWO, more, self.byte(place::TARGET_TWO + 1))
        } else {
            const EACH: usize = 5;
            // Each group has two halves.
            let is_first = match number {
                184.. => number < 192,
                0..52 => number < 44,
                52..98 => number < 58,
                98..116 => number < 106,
                116..149 => number < 130,
                _ => number < 157,
            };
            let places = place::POWERS_FIVE.map(|at| at + group(number) * EACH);
            let more = if is_first { 3 } else { 4 };
            (places, more, self.byte(place::HIGH_TWO))
        };
        let senders = places.map(|at| Sender {
            slope: self.byte(at),
            offset: self.byte(at + 1),
            // One that was not measured speaks as low as it can.
            target: match self.byte(at + 2) {
                target if is_written(target) && target < 0x80 => target.into(),
                _ => 0,
            },
            more: signed_if_used(self.byte(at + more)),
        });
        let is_one = !self.follows_power() && is_written(target) && target < 0x80;
        let target = if is_one {
            target.into()
        } else {
            senders[0].target
        };
        let more = match width {
            Width::Twenty => 0,
            Width::Forty => signed_if_written(self.byte(place::WIDER + usize::from(!is_two))),
            Width::Eighty => signed_if_written(self.byte(place::WIDEST)),
        };
        Sends {
            target,
            more,
            senders,
        }
    }

    pub fn hears(&self, channel: Channel) -> Hears {
        let is_two = channel.band == Band::Two;
        let high = match is_two {
            true => self.byte(place::HIGH_TWO + 1),
            false => self.byte(place::HIGH_FIVE + group(channel.number)),
        };
        let [two, first] = self.half(place::GAINS).to_le_bytes();
        let others = [place::HEARD_TWO + 3, place::HEARD_FIVE + 3].map(|at| self.byte(at));
        let others = others.map(|gain| if is_written(gain) { gain } else { first });
        let offsets = if is_two {
            place::HEARD_TWO
        } else {
            place::HEARD_FIVE
        };
        let own = match channel.number {
            _ if is_two => two,
            0..=64 => first,
            65..=128 => others[0],
            _ => others[1],
        };
        let is_outside = self.has_hearer_outside(channel.band);
        let gain = if is_outside || own == 0xFF { 0 } else { own };
        Hears {
            is_single: false,
            high: match is_written(high) {
                true => [signed(high & 0xF, 4), signed(high >> 4, 4)],
                false => [0; 2],
            },
            offsets: [0, 1].map(|at| signed_if_written(self.byte(offsets + at))),
            gain: signed(gain, 8),
            all: u32::from_le_bytes([two, first, others[0], others[1]]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(band: Band, number: u8) -> Channel {
        Channel { band, number }
    }

    #[test]
    fn numbers_with_their_sign() {
        assert_eq!([0b1011, 0b0011, 0].map(|one| signed(one, 4)), [3, -3, 0]);
        let all = [0, 0xFF, 0xC3, 0x83, 0x43].map(signed_if_written);
        assert_eq!(all, [0, 0, 3, -3, 0]);
    }

    #[test]
    fn a_card_without_anything_written_speaks_low() {
        let fuse = Fuse::EMPTY;
        for band in [Band::Two, Band::Five] {
            let sends = fuse.sends(channel(band, 1), Width::Eighty);
            assert_eq!((sends.target, sends.more), (0, 0));
            assert_eq!(sends.senders.map(|one| one.target), [0; 2]);
            assert_eq!(fuse.powers(band).all, [0; 30]);
        }
        assert_eq!(fuse.mac(), None);
        assert_eq!(fuse.trim(), 0x14);
        assert_eq!(fuse.hears(channel(Band::Two, 1)).high, [0; 2]);
    }

    #[test]
    fn where_each_channel_was_measured() {
        let mut all = [0; INSIDE];
        // The place of each byte, up to 127, says where it was read from.
        for (at, byte) in all.iter_mut().enumerate() {
            *byte = at as u8 & 0x7F;
        }
        let fuse = Fuse::read(all);
        let target = |number| {
            let channel = channel(Band::Five, number);
            fuse.sends(channel, Width::Twenty).senders[0].target
        };
        assert_eq!(
            [36, 48, 52, 64, 100].map(target),
            [0x69, 0x69, 0x6E, 0x6E, 0x73]
        );
        assert_eq!([116, 149, 165, 184].map(target), [0x78, 0x7D, 0x7D, 0x64]);
    }
}
