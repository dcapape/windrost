//! What was written inside the card when it was made.

use crate::Failure;
use crate::fuse::own_mac;
use crate::link::INSIDE;
use crate::model::Model;
use wifi::Mac;

/// How much of what can be read there is in these.
pub(crate) const SIZE: usize = 256;

mod place {
    pub const MAC: usize = 0x02;
    pub const ANTENNAS: usize = 0x10;
    pub const PARTS: usize = 0x11;
    pub const BASE: usize = 0x13;
    pub const POWER_TWO: usize = 0x23;
    pub const CRYSTAL: usize = 0x2F;
    pub const LIGHTS: usize = 0x30;
    pub const POWER_FIVE: usize = 0x31;
    pub const HEARD_TWO: usize = 0x4D;
    pub const HEARD_FIVE: usize = 0x4E;
}

/// The part that is tuned to each channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Radio {
    Rf5226,
    Rf2528,
    Rf5225,
    Rf2527,
    /// These two are only with the RT61.
    Rf5325,
    Rf2529,
}

impl Radio {
    pub fn has_five(self) -> bool {
        matches!(self, Self::Rf5226 | Self::Rf5225 | Self::Rf5325)
    }

    /// The last ones, whose numbers are longer.
    pub fn is_new(self) -> bool {
        matches!(self, Self::Rf5225 | Self::Rf2527)
    }
}

/// With which antenna it hears.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Antenna {
    First,
    Second,
    /// The chip chooses it for each frame.
    Any,
}

pub(crate) struct Fuse {
    words: [u16; SIZE / 2],
    pub mac: Mac,
    pub radio: Radio,
    pub antenna: Antenna,
    /// It tells the kind of a frame by itself.
    pub knows_kind: bool,
    pub has_switch: bool,
    /// There is an amplifier outside for what is heard, in 2.4 GHz and in 5 GHz.
    pub amplifies: [bool; 2],
    /// It only has one antenna for everything, and pins of the chip choose it.
    pub is_single: bool,
    /// Its channels are written in the other way.
    pub is_other: bool,
    has_61: bool,
    pub crystal: u8,
}

impl Fuse {
    pub const EMPTY: Self = Self {
        words: [0; SIZE / 2],
        mac: [0; 6],
        radio: Radio::Rf2528,
        antenna: Antenna::Second,
        knows_kind: false,
        has_switch: false,
        amplifies: [false; 2],
        is_single: false,
        is_other: false,
        has_61: false,
        crystal: 0,
    };

    /// `spare` is for one that does not have an address of its own.
    pub fn read<E>(inside: &[u8; INSIDE], spare: Mac, model: Model) -> Result<Self, Failure<E>> {
        let mut words = [0; SIZE / 2];
        for (word, two) in words.iter_mut().zip(inside.as_chunks().0) {
            *word = u16::from_le_bytes(*two);
        }
        let antennas = match words[place::ANTENNAS] {
            0xFFFF => 1 << 11 | 2 << 4 | 2 << 2 | 2,
            word => word,
        };
        let has_61 = model.is_61();
        let radio = match (antennas >> 11, has_61) {
            (1, false) => Radio::Rf5226,
            (2, false) => Radio::Rf2528,
            (3, false) | (1, true) => Radio::Rf5225,
            (4, false) | (3, true) => Radio::Rf2527,
            (2, true) => Radio::Rf5325,
            (4, true) => Radio::Rf2529,
            (other, _) => return Err(Failure::Model(other.into())),
        };
        let [parts, crystal, lights] = [place::PARTS, place::CRYSTAL, place::LIGHTS]
            .map(|at| if words[at] == !0 { 0 } else { words[at] });
        words[place::LIGHTS] = lights;
        let has = |bit: u16| parts & 1 << bit != 0;
        let is_single = radio == Radio::Rf2529 && antennas & 0b11 != 2;
        let antenna = match antennas >> 4 & 0b11 {
            // Then it is said in another place.
            _ if is_single && !has(0) && !has(2) => Antenna::First,
            _ if is_single => Antenna::Second,
            1 => Antenna::First,
            3 => Antenna::Any,
            _ => Antenna::Second,
        };
        let mac = [0, 1, 2].map(|more| words[place::MAC + more].to_le_bytes());
        Ok(Self {
            mac: own_mac(mac.as_flattened(), spare),
            radio,
            antenna,
            knows_kind: antennas & 1 << 6 != 0,
            has_switch: antennas & 1 << 10 != 0,
            amplifies: [has(4), has(if has_61 { 6 } else { 4 })],
            is_single,
            is_other: has_61 && crystal >> 8 & 0b11 != 0,
            has_61,
            crystal: crystal as u8,
            words,
        })
    }

    /// What the baseband of this one needs apart from what all of them do.
    pub fn base(&self) -> impl Iterator<Item = (u8, u8)> {
        let all = self.words.iter().skip(place::BASE).take(16);
        let used = all.filter(|word| ![0, !0].contains(*word));
        used.map(|word| ((word >> 8) as u8 & 0x7F, *word as u8))
    }

    /// What was measured for a channel, by its place in the table.
    pub fn power(&self, place: usize) -> u8 {
        const MOST: u8 = 31;
        const USUAL: u8 = 24;
        const IN_TWO: usize = 14;
        let (start, place) = match place.checked_sub(IN_TWO) {
            None => (place::POWER_TWO, place),
            Some(place) => (place::POWER_FIVE, place),
        };
        let word = self.words.get(start + place / 2).copied().unwrap_or(0);
        match word.to_le_bytes()[place % 2] {
            power if power > MOST => USUAL,
            power => power,
        }
    }

    /// How much what is heard has been amplified before it is measured.
    pub fn gain(&self, is_five: bool) -> i32 {
        let place = if is_five {
            place::HEARD_FIVE
        } else {
            place::HEARD_TWO
        };
        let own = match self.words[place] {
            0xFFFF => 0,
            word => word as i8,
        };
        let own = if (-10..=10).contains(&own) { own } else { 0 };
        // With the RT73, that of 5 GHz is counted in another place.
        let counts = self.amplifies[usize::from(is_five)] && (self.has_61 || !is_five);
        let more = if counts { 14 } else { 0 };
        more - i32::from(own)
    }

    /// How its lights are, as its program is told.
    pub fn lights(&self) -> u16 {
        let own = self.words[place::LIGHTS];
        let bit = |from: u16, to: u16| (own >> from & 1) << to;
        let pins = (own >> 3 & 0x1F) << 8;
        own >> 8 & 0x1F | pins | bit(2, 13) | bit(0, 14) | bit(1, 15)
    }
}
