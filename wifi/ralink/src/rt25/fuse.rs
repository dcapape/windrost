//! What was written inside the card when it was made.

use super::tables::{self, Channels};
use crate::Failure;
use crate::fuse::own_mac;
use crate::link::INSIDE;
use crate::model::Model;
use wifi::Mac;

/// Where each thing is, in words. The address is always in the same place.
struct Places {
    antennas: usize,
    parts: usize,
    base: usize,
    base_count: usize,
    power: usize,
    heard: usize,
    /// How much the numbers of what is heard are above the dBm when nothing is written.
    usual: u8,
}

const BY_USB: Places = Places {
    antennas: 0x0B,
    parts: 0x0C,
    base: 0x0E,
    base_count: 16,
    power: 0x1E,
    heard: 0x36,
    usual: 120,
};

const BY_PCI: Places = Places {
    antennas: 0x10,
    parts: 0x11,
    base: 0x13,
    base_count: 16,
    power: 0x23,
    heard: 0x3E,
    usual: 121,
};

/// The RT2460 does not have some of them.
const OLDEST: Places = Places {
    antennas: 0x0B,
    parts: INSIDE,
    base: 0x0C,
    base_count: 7,
    power: 0x13,
    heard: INSIDE,
    usual: 100,
};

/// The part that is tuned to each channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Radio {
    Rf2522,
    Rf2523,
    Rf2524,
    Rf2525,
    Rf2525E,
    Rf5222,
    /// These two are only with the RT2460.
    Rf2420,
    Rf2421,
}

impl Radio {
    pub fn channels(self, model: Model) -> &'static Channels {
        match self {
            Self::Rf2522 => &tables::RF2522,
            Self::Rf2523 => &tables::RF2523,
            Self::Rf2524 => &tables::RF2524,
            Self::Rf2525 => &tables::RF2525,
            Self::Rf2525E if model == Model::Rt2570 => &tables::RF2525E_USB,
            Self::Rf2525E => &tables::RF2525E_PCI,
            Self::Rf5222 => &tables::RF5222,
            Self::Rf2420 | Self::Rf2421 => &tables::RF2420,
        }
    }
}

/// Which antenna is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Antenna {
    First,
    Second,
    /// The chip chooses it.
    Any,
}

impl Antenna {
    /// As the chips want it.
    pub fn number(self) -> u8 {
        match self {
            Self::First => 0,
            Self::Any => 1,
            Self::Second => 2,
        }
    }
}

pub(crate) struct Fuse {
    pub mac: Mac,
    pub radio: Radio,
    pub sends: Antenna,
    pub hears: Antenna,
    pub has_switch: bool,
    /// How much what is heard is amplified is not to be changed.
    pub is_fixed: bool,
    base: [u16; 16],
    power: [u8; 14],
    /// How much the numbers of what is heard are above the dBm.
    pub heard: u8,
    /// By USB, what these registers of the baseband have in each channel: 24, 25, 61 and 17.
    pub starts: [u8; 4],
}

impl Fuse {
    pub const EMPTY: Self = Self {
        mac: [0; 6],
        radio: Radio::Rf2522,
        sends: Antenna::Second,
        hears: Antenna::Second,
        has_switch: false,
        is_fixed: false,
        base: [0; 16],
        power: [0; 14],
        heard: 0,
        starts: [0; 4],
    };

    /// `spare` is for one that does not have an address of its own.
    pub fn read<E>(inside: &[u8; INSIDE], spare: Mac, model: Model) -> Result<Self, Failure<E>> {
        const MAC: usize = 2;
        let word = |at: usize| {
            let two = inside.get(at * 2..).and_then(|rest| rest.first_chunk());
            two.map_or(!0, |two| u16::from_le_bytes(*two))
        };
        let places = match model {
            Model::Rt2570 => BY_USB,
            Model::Rt2560 => BY_PCI,
            _ => OLDEST,
        };
        let is_oldest = model == Model::Rt2460;
        let antennas = match word(places.antennas) {
            // Nothing says what that one has.
            0xFFFF if is_oldest => return Err(Failure::Model(0xFFFF)),
            0xFFFF => 0,
            word => word,
        };
        let radio = match (antennas >> 11, model) {
            _ if is_oldest && antennas & 1 << 6 == 0 => Radio::Rf2420,
            _ if is_oldest => Radio::Rf2421,
            (0, _) => Radio::Rf2522,
            (1, _) => Radio::Rf2523,
            (2, _) => Radio::Rf2524,
            (3, _) => Radio::Rf2525,
            (4, Model::Rt2560) | (5, Model::Rt2570) => Radio::Rf2525E,
            (0x10, _) => Radio::Rf5222,
            (other, _) => return Err(Failure::Model(other.into())),
        };
        let antenna = |bits: u16| match bits & 0b11 {
            1 => Antenna::First,
            2 => Antenna::Second,
            // The RT2560 does not choose by itself.
            _ if model == Model::Rt2560 => Antenna::Second,
            _ => Antenna::Any,
        };
        let mac = [0, 1, 2].map(|more| word(MAC + more).to_le_bytes());
        let parts = word(places.parts);
        let mut base = [0; 16];
        for (place, own) in base.iter_mut().enumerate().take(places.base_count) {
            *own = word(places.base + place);
        }
        let mut power = [0; 14];
        for (place, own) in power.iter_mut().enumerate() {
            *own = word(places.power + place / 2).to_le_bytes()[place % 2];
        }
        let or = |word: u16, usual: u8| if word == !0 { usual } else { word as u8 };
        Ok(Self {
            mac: own_mac(mac.as_flattened(), spare),
            radio,
            sends: antenna(antennas >> 2),
            hears: antenna(antennas >> 4),
            has_switch: antennas & 1 << 10 != 0,
            is_fixed: parts != !0 && parts & 1 << 1 != 0,
            base,
            power,
            heard: or(word(places.heard), places.usual),
            starts: [
                or(word(0x31), 0x40),
                or(word(0x32), 0x40),
                or(word(0x33), 0x60),
                or(word(0x34), 0x40),
            ],
        })
    }

    /// What the baseband of this one needs apart from what all of them do.
    pub fn base(&self) -> impl Iterator<Item = (u8, u8)> {
        let used = self.base.iter().filter(|word| ![0, !0].contains(*word));
        used.map(|word| ((word >> 8) as u8 & 0x7F, *word as u8))
    }

    /// What was measured for a channel, by its place in the table.
    pub fn power(&self, place: usize) -> u8 {
        const MOST: u8 = 31;
        const USUAL: u8 = 24;
        match self.power.get(place).copied().unwrap_or(0) {
            power if power > MOST => USUAL,
            power => power,
        }
    }

    /// With the RT2460 it is the other way round: the largest number is the lowest power, and that is
    /// what it speaks with if nothing was measured.
    pub fn power_oldest(&self, place: usize) -> u8 {
        const LOWEST: u8 = 62;
        match self.power.get(place).copied() {
            Some(power @ 31..=LOWEST) => power,
            _ => LOWEST,
        }
    }
}
