//! Channels wider than 20 MHz, and 802.11ac, which only exists in 5 GHz.
//!
//! In 2.4 GHz nothing wider than 20 MHz is used: there is no room for it without disturbing others.

use crate::network::{Body, Faster};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::{Band, Channel};

/// How wide a channel is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Width {
    #[default]
    Twenty,
    Forty,
    Eighty,
}

/// Where a network is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    /// The one where it speaks to everyone, which is inside the whole one.
    pub channel: Channel,
    pub width: Width,
}

/// The first channel of each group of four.
const GROUPS: [u8; 7] = [36, 52, 100, 116, 132, 149, 165];

impl Place {
    /// Only its own channel.
    pub fn narrow(channel: Channel) -> Self {
        Self {
            channel,
            width: Width::Twenty,
        }
    }

    /// Where the network says that it is, up to that width. What does not fit together is not
    /// believed, and only its own channel is used.
    pub fn read(channel: Channel, elements: &[u8], most: Width) -> Self {
        let width = said(channel, elements).map_or(Width::Twenty, |width| width.min(most));
        Self { channel, width }
    }

    /// Where its channel is in the group of four, which starts at the first number.
    fn group(self) -> Option<(u8, u8)> {
        let number = self.channel.number;
        let is_in = |&first: &u8| (first..first + 16).contains(&number);
        let first = GROUPS.into_iter().find(is_in)?;
        Some((first, (number - first) / 4))
    }

    /// The number of the channel that is in the middle of the whole of it.
    pub fn center(self) -> u8 {
        self.center_with(self.width)
    }

    /// The one that would be in the middle if it had that width.
    pub fn center_with(self, width: Width) -> u8 {
        let number = self.channel.number;
        match (width, self.group()) {
            (Width::Forty, Some((first, at))) => first + at / 2 * 8 + 2,
            (Width::Eighty, Some((first, _))) => first + 6,
            _ => number,
        }
    }

    /// Whether the other half of its 40 MHz goes after its channel. `None` if there is none.
    pub fn is_other_above(self) -> Option<bool> {
        let (_, at) = self.group()?;
        (self.width >= Width::Forty).then_some(at % 2 == 0)
    }

    /// Which of the pieces of 20 MHz its channel is, counting from the lowest one.
    pub fn piece(self) -> u8 {
        let at = self.group().map_or(0, |(_, at)| at);
        match self.width {
            Width::Twenty => 0,
            Width::Forty => at % 2,
            Width::Eighty => at,
        }
    }
}

fn said(channel: Channel, elements: &[u8]) -> Option<Width> {
    const WHERE: u8 = 0b11;
    const ABOVE: u8 = 1;
    const BELOW: u8 = 3;
    const IS_WIDER: u8 = 1 << 2;
    /// This one and channel 169 on are not used in groups everywhere.
    const LAST: u8 = 161;
    if channel.band != Band::Five || channel.number > LAST {
        return None;
    }
    let &[own, how, ..] = element::find(elements, piece::HT_OPERATION)?.body else {
        return None;
    };
    let wide = Place {
        channel,
        width: Width::Forty,
    };
    let other = if wide.is_other_above()? { ABOVE } else { BELOW };
    if own != channel.number || how & IS_WIDER == 0 || how & WHERE != other {
        return None;
    }
    // Those with more than 80 MHz also say here where the 80 of their channel are, and the first ones
    // that had them, where the whole is.
    let width = element::find(elements, piece::VHT_OPERATION).and_then(|one| one.body.first());
    Some(match width {
        Some(1..=3) => Width::Eighty,
        _ => Width::Forty,
    })
}

/// What an access point can do with 802.11ac, or this card, or both.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fastest {
    pub abilities: u32,
    /// Up to which speed they receive and send with each number of antennas, two bits for each.
    pub receives: u16,
    pub sends: u16,
}

/// Those of 802.11ac.
pub mod ability {
    /// The good correction of errors.
    pub const CORRECTION: u32 = 1 << 4;
    /// Short pauses with 80 MHz.
    pub const SHORT_PAUSE: u32 = 1 << 5;
    /// How much it takes in a row, as an exponent.
    pub const IN_A_ROW: u32 = 0b111 << 23;
}

/// There are none with that number of antennas.
const NONE: u16 = 3;

/// The lowest of both, for each number of antennas.
fn lowest(one: u16, other: u16) -> u16 {
    (0..8).fold(0, |all, at| {
        let [one, other] = [one, other].map(|both| both >> (at * 2) & 3);
        let lowest = match one == NONE || other == NONE {
            true => NONE,
            false => one.min(other),
        };
        all | lowest << (at * 2)
    })
}

impl Fastest {
    /// Those of the card.
    pub fn own(antennas: u8, has_correction: bool) -> Self {
        /// Up to the fastest one.
        const ALL: u16 = 2;
        let speeds = |at: u8| if at < antennas { ALL } else { NONE };
        let speeds = (0..8).fold(0, |all, at| all | speeds(at) << (at * 2));
        let correction = if has_correction {
            ability::CORRECTION
        } else {
            0
        };
        Self {
            // 64 KB in a row, like with 802.11n: more needs more room.
            abilities: ability::SHORT_PAUSE | correction | 3 << 23,
            receives: speeds,
            sends: speeds,
        }
    }

    /// As it is said to the network.
    pub fn element(&self) -> Vec<u8> {
        let body = Body::default().word(self.abilities);
        let body = body.half(self.receives).half(0).half(self.sends).half(0);
        let mut element = Vec::new();
        element::write(&mut element, piece::VHT, &body.0);
        element
    }

    /// What this card and the network have in common: what is sent is what the other one receives.
    pub fn shared(&self, elements: &[u8]) -> Option<Self> {
        let theirs = element::find(elements, piece::VHT)?.body;
        let &[a, b, c, d, e, f, _, _, g, h, ..] = theirs else {
            return None;
        };
        let theirs = u32::from_le_bytes([a, b, c, d]);
        let kept = ability::CORRECTION | ability::SHORT_PAUSE;
        let shared = Self {
            abilities: theirs & self.abilities & kept | theirs & ability::IN_A_ROW,
            receives: lowest(self.receives, u16::from_le_bytes([g, h])),
            sends: lowest(self.sends, u16::from_le_bytes([e, f])),
        };
        (shared.sends & 3 != NONE && shared.receives & 3 != NONE).then_some(shared)
    }

    /// With how many antennas it can send at the same time.
    pub fn antennas(&self) -> u8 {
        let has = |at: &u8| self.sends >> (at * 2) & 3 != NONE;
        (0..8).take_while(has).count() as u8
    }

    /// The speeds that it can send with that number of antennas, as bits. With 20 MHz the last one
    /// does not exist.
    pub fn speeds(&self, antennas: u8, width: Width) -> u16 {
        let most = match self.sends >> ((antennas - 1) * 2) & 3 {
            0 => 0xFF,
            1 => 0x1FF,
            2 => 0x3FF,
            _ => 0,
        };
        let is_narrow = width == Width::Twenty;
        most & if is_narrow { 0x1FF } else { 0x3FF }
    }
}

/// All that a card can do in a band beyond 802.11g.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Own {
    pub faster: Faster,
    pub fastest: Option<Fastest>,
    pub width: Width,
}

/// And what it does in a network.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Used {
    pub faster: Option<Faster>,
    pub fastest: Option<Fastest>,
    pub place: Place,
}

impl Used {
    /// As before 802.11n.
    pub fn little(channel: Channel) -> Self {
        Self {
            faster: None,
            fastest: None,
            place: Place::narrow(channel),
        }
    }
}

impl Own {
    /// What a card can do in that band. Without `is_wide`, neither 802.11ac nor more than 20 MHz.
    pub fn new(band: Band, faster: Faster, has_correction: bool, is_wide: bool) -> Self {
        const FORTY: u16 = 1 << 1;
        const SHORT_PAUSE: u16 = 1 << 6;
        let mut own = Self {
            faster,
            fastest: None,
            width: Width::Twenty,
        };
        if is_wide && band == Band::Five {
            let antennas = faster.speeds.iter().take_while(|&&one| one != 0).count();
            own.faster.abilities |= FORTY | SHORT_PAUSE;
            own.fastest = Some(Fastest::own(antennas as u8, has_correction));
            own.width = Width::Eighty;
        }
        own
    }

    pub fn elements(&self) -> Vec<u8> {
        let mut elements = self.faster.element();
        elements.extend(self.fastest.iter().flat_map(Fastest::element));
        elements
    }

    /// What is used in a network that has said those things: what it has answered, and what it
    /// announces, which is what is believed first of where it is.
    pub fn shared(&self, channel: Channel, said: [&[u8]; 2]) -> Used {
        const FORTY: u16 = 1 << 1;
        let Some(faster) = said.iter().find_map(|one| self.faster.shared(one)) else {
            return Used::little(channel);
        };
        let own = self.fastest.as_ref();
        let fastest = own.and_then(|own| said.iter().find_map(|one| own.shared(one)));
        let most = match fastest {
            _ if faster.abilities & FORTY == 0 => Width::Twenty,
            Some(_) => self.width,
            None => self.width.min(Width::Forty),
        };
        let has_place = |one: &&&[u8]| element::find(one, piece::HT_OPERATION).is_some();
        let place = said.iter().rev().find(has_place).copied().unwrap_or(&[]);
        Used {
            faster: Some(faster),
            fastest,
            place: Place::read(channel, place, most),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn five(number: u8) -> Channel {
        Channel {
            band: Band::Five,
            number,
        }
    }

    fn own() -> Own {
        Own::new(Band::Five, Faster::own(2, true), true, true)
    }

    /// What a network with that width says, with its number of 802.11ac.
    fn network(number: u8, how: u8, width: u8) -> Vec<u8> {
        let mut said = own().elements();
        said.extend([61, 3, number, how, 0, 192, 5, width, 0, 0, 0, 0]);
        said
    }

    #[test]
    fn where_a_network_is() {
        let of = |number, width| Place {
            channel: five(number),
            width,
        };
        let all = [36, 40, 44, 48].map(|one| of(one, Width::Forty));
        assert_eq!(all.map(Place::center), [38, 38, 46, 46]);
        assert_eq!(all.map(Place::piece), [0, 1, 0, 1]);
        let above = all.map(Place::is_other_above);
        assert_eq!(above, [true, false, true, false].map(Some));
        let all = [36, 64, 104, 128, 144, 149, 161].map(|one| of(one, Width::Eighty));
        assert_eq!(all.map(Place::center), [42, 58, 106, 122, 138, 155, 155]);
        assert_eq!(all.map(Place::piece), [0, 3, 1, 3, 3, 0, 3]);
        assert_eq!(all[1].center_with(Width::Forty), 62);
        assert_eq!(of(40, Width::Twenty).center(), 40);
        assert_eq!(of(40, Width::Twenty).is_other_above(), None);
    }

    #[test]
    fn what_is_believed() {
        let width = |number: u8, how: u8, wide: u8| {
            let said = network(number, how, wide);
            own().shared(five(number), [&[], &said]).place.width
        };
        assert_eq!(width(36, 5, 1), Width::Eighty);
        assert_eq!(width(40, 7, 2), Width::Eighty);
        assert_eq!(width(40, 7, 0), Width::Forty);
        // The other half is where it cannot be, or there is none, or it is not allowed.
        for how in [7, 4, 1] {
            assert_eq!(width(36, how, 1), Width::Twenty);
        }
        assert_eq!(width(165, 5, 1), Width::Twenty);
        // It says that it is somewhere else.
        let said = network(44, 5, 1);
        let place = own().shared(five(36), [&said, &[]]).place;
        assert_eq!(place, Place::narrow(five(36)));
        // One of 802.11n.
        let mut said = own().faster.element();
        said.extend([61, 3, 36, 5, 0, 192, 5, 1, 0, 0, 0, 0]);
        let used = own().shared(five(36), [&said, &[]]);
        assert_eq!((used.fastest, used.place.width), (None, Width::Forty));
        assert_eq!(own().shared(five(36), [&[], &[]]), Used::little(five(36)));
    }

    #[test]
    fn what_both_have() {
        let own = Fastest::own(2, true);
        assert_eq!(own.receives, 0xFFFA);
        let element = own.element();
        assert_eq!(element[..2], [191, 12]);
        assert_eq!(element[2..6], [0x30, 0, 0x80, 1]);
        assert_eq!(own.shared(&element), Some(own));
        // One that receives more than it sends, and the other way round.
        let other = Fastest {
            abilities: !0,
            receives: 0xFFFC,
            sends: 0xFFE5,
        };
        let both = own.shared(&other.element()).unwrap();
        assert_eq!((both.sends, both.receives), (0xFFFC, 0xFFF5));
        assert_eq!(both.abilities, 0b11 << 4 | 7 << 23);
        assert_eq!(both.antennas(), 1);
        assert_eq!(own.antennas(), 2);
        assert_eq!(own.speeds(2, Width::Twenty), 0x1FF);
        assert_eq!(own.speeds(2, Width::Eighty), 0x3FF);
        assert_eq!(both.speeds(1, Width::Eighty), 0xFF);
        assert_eq!(both.speeds(2, Width::Eighty), 0);
        assert_eq!(own.shared(&element[..8]), None);
        let nothing = Fastest {
            receives: !0,
            ..own
        };
        assert_eq!(own.shared(&nothing.element()), None);
    }

    #[test]
    fn only_in_five() {
        let faster = Faster::own(2, true);
        let two = Own::new(Band::Two, faster, true, true);
        assert_eq!((two.faster, two.fastest), (faster, None));
        let channel = Channel {
            band: Band::Two,
            number: 6,
        };
        let place = two.shared(channel, [&network(6, 5, 1), &[]]).place;
        assert_eq!(place.width, Width::Twenty);
    }
}
