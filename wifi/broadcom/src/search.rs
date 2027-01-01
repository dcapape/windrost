//! Looking for networks: how the chip is told, and what it says of each one.

use crate::orders::{half, word};
use alloc::vec::Vec;
use wifi::element;
use wifi::frame::{self, kind};
use wifi::{Band, Channel, EVERYONE, Mac};

/// How the chip writes a channel in two bytes. There are two ways, one for each generation.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Dialect {
    /// The ones of 802.11n.
    Old,
    New,
}

impl Dialect {
    pub fn of(number: u32) -> Self {
        if number == 1 { Self::Old } else { Self::New }
    }

    /// The channel alone, of 20 MHz.
    pub fn write(self, channel: Channel) -> u16 {
        let in_five = channel.band != Band::Two;
        let how = match (self, in_five) {
            (Self::Old, false) => 0x2000 | 0x0800 | 0x0300,
            (Self::Old, true) => 0x1000 | 0x0800 | 0x0300,
            (Self::New, false) => 0x1000,
            (Self::New, true) => 0xC000 | 0x1000,
        };
        how | u16::from(channel.number)
    }

    /// The channel of 20 MHz where the beacons are, and whether there is nothing else.
    pub fn read(self, number: u16) -> Option<(Channel, bool)> {
        let center = (number & 0xFF) as u8;
        let which = usize::from(number >> 8 & 7);
        let (band, moved, is_narrow) = match self {
            Self::Old => {
                let band = match number & 0xF000 {
                    0x1000 => Band::Five,
                    0x2000 => Band::Two,
                    _ => return None,
                };
                let moved = match (number & 0x0C00, number & 0x0300) {
                    (0x0C00, 0x0100) => -2,
                    (0x0C00, 0x0200) => 2,
                    (0x0C00, _) => return None,
                    _ => 0,
                };
                (band, moved, number & 0x0C00 != 0x0C00)
            }
            Self::New => {
                let band = match number & 0xC000 {
                    0xC000 => Band::Five,
                    0 => Band::Two,
                    _ => return None,
                };
                let moved = match number & 0x3800 {
                    0x1000 => 0,
                    0x1800 => *[-2, 2].get(which)?,
                    0x2000 => *[-6, -2, 2, 6].get(which)?,
                    0x2800 => [-14, -10, -6, -2, 2, 6, 10, 14][which],
                    _ => return None,
                };
                (band, moved, number & 0x3800 == 0x1000)
            }
        };
        let number = center.checked_add_signed(moved)?;
        Some((Channel { band, number }, is_narrow))
    }
}

/// The number with which the chip says that something is of a search.
const OWN: u16 = 0x1234;

/// How the chip wants to be told, which depends on its version.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Way(pub u32);

impl Way {
    pub const KNOWN: core::ops::RangeInclusive<u32> = 1..=4;

    /// Searches in those channels. It asks if there are names, and the empty one is for whoever wants to
    /// answer. If there are none, it only listens.
    pub fn begin(self, channels: &[u16], names: &[&[u8]]) -> Vec<u8> {
        const BEGIN: u16 = 1;
        let mut order = Vec::from(self.0.to_le_bytes());
        order.extend(BEGIN.to_le_bytes());
        order.extend(OWN.to_le_bytes());
        order.extend(self.how(channels, names));
        order
    }

    /// Stops the one that there is.
    pub fn stop(self) -> Vec<u8> {
        let mut order = self.how(&[!0], &[&[]]);
        // Neither the names nor what fills up to them.
        order.truncate(order.len() - NAME - 2);
        let count = order.len() - 2 - 4;
        order[count..count + 4].copy_from_slice(&1u32.to_le_bytes());
        if self.0 > 1 {
            let size = order.len() as u16;
            order[2..4].copy_from_slice(&size.to_le_bytes());
        }
        order
    }

    fn how(self, channels: &[u16], names: &[&[u8]]) -> Vec<u8> {
        const ANY_KIND: u8 = 2;
        const USUAL: [u8; 4] = [0xFF; 4];
        let only_listens = u8::from(names.is_empty());
        let mut how = Vec::new();
        if self.0 > 1 {
            how.extend((self.0 as u16).to_le_bytes());
            how.extend([0; 2]);
        }
        how.extend([0; NAME]);
        how.extend(EVERYONE);
        how.push(ANY_KIND);
        if self.0 > 1 {
            how.extend([0, only_listens, 0, 0, 0]);
        } else {
            how.push(only_listens);
        }
        if self.0 > 3 {
            how.extend([0; 4]);
        }
        for _ in 0..4 {
            how.extend(USUAL);
        }
        let count = (names.len() as u32) << 16 | channels.len() as u32;
        how.extend(count.to_le_bytes());
        for channel in channels {
            how.extend(channel.to_le_bytes());
        }
        if channels.len() % 2 != 0 {
            how.extend([0; 2]);
        }
        for one in names {
            how.extend(name(one));
        }
        if self.0 > 1 {
            let size = how.len() as u16;
            how[2..4].copy_from_slice(&size.to_le_bytes());
        }
        how
    }
}

/// What a name takes, with its size.
const NAME: usize = 36;

pub(crate) fn name(name: &[u8]) -> [u8; NAME] {
    let mut all = [0; NAME];
    let name = &name[..name.len().min(NAME - 4)];
    all[0] = name.len() as u8;
    all[4..4 + name.len()].copy_from_slice(name);
    all
}

/// A network that the chip has found.
#[derive(Debug, PartialEq)]
pub(crate) struct Found {
    pub channel: Channel,
    pub signal: i8,
    pub mac: Mac,
    interval: [u8; 2],
    abilities: [u8; 2],
    elements: Vec<u8>,
}

impl Found {
    /// What comes with a piece of news of the search.
    pub fn read(data: &[u8], dialect: Dialect) -> Option<Self> {
        /// What goes before the network, and the least that is said of it.
        const BEFORE: usize = 12;
        const LEAST: usize = 128;
        const IS_BETWEEN_COMPUTERS: u8 = 1 << 1;
        const VERSIONS: core::ops::RangeInclusive<u32> = 109..=112;
        let size = usize::try_from(word(data, 0)?).ok()?;
        if half(data, 8)? != OWN || half(data, 10)? != 1 {
            return None;
        }
        let one = data.get(BEFORE..size)?;
        if one.len() < LEAST
            || word(one, 4)? as usize != one.len()
            || !VERSIONS.contains(&word(one, 0)?)
        {
            return None;
        }
        // Those that some computers make up among themselves are not for this.
        if one[16] & IS_BETWEEN_COMPUTERS != 0 {
            return None;
        }
        let (mut channel, _) = dialect.read(half(one, 72)?)?;
        if one[88] != 0 {
            channel.number = one[88];
        }
        let start = usize::from(half(one, 116)?);
        let end = start.checked_add(usize::try_from(word(one, 120)?).ok()?)?;
        let said = one.get(start..end)?;
        let mut elements = Vec::new();
        // Some do not give the name among the elements.
        if element::find(said, element::kind::NAME).is_none() {
            let name = one.get(19..19 + usize::from(one[18]).min(32))?;
            element::write(&mut elements, element::kind::NAME, name);
        }
        if channel.band == Band::Two && element::find(said, element::kind::CHANNEL).is_none() {
            element::write(&mut elements, element::kind::CHANNEL, &[channel.number]);
        }
        elements.extend(said);
        let signal = half(one, 78)? as i16;
        Some(Self {
            channel,
            signal: signal.clamp(-128, 0) as i8,
            mac: *one[8..].first_chunk()?,
            interval: [one[14], one[15]],
            abilities: [one[16], one[17]],
            elements,
        })
    }

    /// The beacon that it could have been.
    pub fn beacon(&self) -> Vec<u8> {
        let mut body = Vec::from([0; 8]);
        body.extend(self.interval);
        body.extend(self.abilities);
        body.extend(&self.elements);
        frame::management(kind::BEACON, EVERYONE, self.mac, self.mac, &body)
    }
}

/// What part of a search is being done.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stage {
    /// Asking in the channels where anyone can.
    Ask,
    /// Listening in the others.
    Listen,
    /// Asking by its name for one that hides, in those of the others where there is somebody.
    AskThere,
}

pub(crate) struct Search {
    pub name: Vec<u8>,
    pub stage: Stage,
    pub since: u64,
    /// The channels where something has been heard.
    pub heard: Vec<Channel>,
}

impl Search {
    /// Goes to the next part, if there is one.
    pub fn advance(&mut self) -> bool {
        self.stage = match self.stage {
            Stage::Ask => Stage::Listen,
            Stage::Listen if !self.name.is_empty() => Stage::AskThere,
            _ => return false,
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIVE: Channel = Channel {
        band: Band::Five,
        number: 36,
    };
    const TWO: Channel = Channel {
        band: Band::Two,
        number: 6,
    };

    #[test]
    fn channels() {
        for dialect in [Dialect::Old, Dialect::New] {
            for channel in [TWO, FIVE] {
                assert_eq!(dialect.read(dialect.write(channel)), Some((channel, true)));
            }
            for number in 0..=u16::MAX {
                dialect.read(number);
            }
        }
        assert_eq!(Dialect::New.write(FIVE), 0xD024);
        assert_eq!(Dialect::New.write(TWO), 0x1006);
        assert_eq!(Dialect::Old.write(FIVE), 0x1B24);
        assert_eq!(Dialect::Old.write(TWO), 0x2B06);
        // Of 80 MHz around 42, the first and the last one; of 40 around 38, the first one.
        assert_eq!(Dialect::New.read(0xE02A), Some((FIVE, false)));
        assert_eq!(Dialect::New.read(0xE32A).unwrap().0.number, 48);
        assert_eq!(Dialect::New.read(0xD826), Some((FIVE, false)));
        assert_eq!(Dialect::Old.read(0x1D26), Some((FIVE, false)));
    }

    #[test]
    fn orders() {
        let sizes = [64, 72, 72, 76];
        for (way, fixed) in (1..=4).map(Way).zip(sizes) {
            let order = way.begin(&[1, 2, 3], &[b"", b"ab"]);
            assert_eq!(order.len(), 8 + fixed + 8 + 2 * 36);
            assert_eq!(word(&order, 8 + fixed - 4), Some(0x2_0003));
            assert_eq!(order[8 + fixed + 8 + 36..][..6], [2, 0, 0, 0, b'a', b'b']);
            let stop = way.stop();
            assert_eq!(stop.len(), fixed + 2);
            assert_eq!(stop[fixed - 4..], [1, 0, 0, 0, 0xFF, 0xFF]);
            if way.0 > 1 {
                assert_eq!(half(&order, 8), Some(way.0 as u16));
                assert_eq!(half(&order, 10), Some(order.len() as u16 - 8));
                assert_eq!(half(&stop, 2), Some(stop.len() as u16));
            }
        }
    }
}
