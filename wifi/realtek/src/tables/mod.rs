//! The numbers of the radio, and how they are read. Some rows of the lists are conditions: what follows
//! them is only for a certain board, or for a certain way of reaching it.

mod countries;
pub(crate) mod rtl8821c;
pub(crate) mod rtl8822b;

pub(crate) use countries::COUNTRIES;
use wifi::{Band, Channel};

/// For each band, for each radio and for each speed: the power that the board gives by itself.
pub(crate) type PowerByRate = [[[i8; 28]; 2]; 2];

/// For each region, for each kind of speed and for each channel: the most that it is allowed.
pub(crate) struct Limits {
    pub two: [[[i8; 14]; 4]; 13],
    pub five: [[[i8; 25]; 4]; 13],
}

/// How the power is corrected for each degree that the chip is warmer, or colder, than when it was
/// measured: at 802.11b, at the rest of 2.4 GHz, and in the three parts of 5 GHz.
pub(crate) struct Warmth {
    pub more: [[u8; 30]; 5],
    pub less: [[u8; 30]; 5],
}

/// Whose rules are followed, in the order of the limits.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Region {
    Fcc,
    Mkk,
    Etsi,
    Ic,
    Kcc,
    Acma,
    Chile,
    Ukraine,
    Mexico,
    China,
    Qatar,
    Uk,
    World,
}

/// The scales of the power, in half decibels: the one in the middle leaves it as it is.
pub(crate) const SCALES: [u32; 37] = [
    0x081, 0x088, 0x090, 0x099, 0x0A2, 0x0AC, 0x0B6, 0x0C0, 0x0CC, 0x0D8, 0x0E5, 0x0F2, 0x101,
    0x110, 0x120, 0x131, 0x143, 0x156, 0x16A, 0x180, 0x197, 0x1AF, 0x1C8, 0x1E3, 0x200, 0x21E,
    0x23E, 0x261, 0x285, 0x2AB, 0x2D3, 0x2FE, 0x32B, 0x35C, 0x38E, 0x3C4, 0x3FE,
];

/// The rules of a country, by its two letters. Those that are not known have those that are allowed
/// everywhere.
pub(crate) fn region(country: [u8; 2], band: Band) -> Region {
    let found = COUNTRIES.iter().find(|one| one.0 == country);
    match (found, band) {
        (None, _) => Region::World,
        (Some(one), Band::Two) => one.1,
        (Some(one), _) => one.2,
    }
}

impl Limits {
    /// Among 0, 802.11b; 1, 802.11g; 2, one stream of 802.11n; and 3, two.
    pub fn most(&self, region: Region, kind: usize, channel: Channel) -> Option<i8> {
        let region = region as usize;
        match channel.band {
            Band::Two => {
                let at = usize::from(channel.number).checked_sub(1)?;
                self.two[region][kind].get(at).copied()
            }
            _ => {
                let own = wifi_card::air::channels(true).filter(|one| one.band == Band::Five);
                let at = own.into_iter().position(|one| one == channel)?;
                self.five[region][kind].get(at).copied()
            }
        }
    }
}

/// What the conditions ask about.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Own {
    pub board: u8,
    /// 1 by PCI Express, and 2 by USB.
    pub way: u8,
    pub package: u8,
    pub cut: u8,
}

impl Own {
    fn meets(self, condition: u32) -> bool {
        // Those that are not said are for any.
        let is = |said: u32, own: u8| said == 0 || said == u32::from(own);
        let or_any = |own: u8| if own == 0 { 15 } else { own };
        condition & 0xFF == u32::from(self.board)
            && is(condition >> 8 & 0xF, self.way)
            && is(condition >> 12 & 0xF, or_any(self.package))
            && is(condition >> 24 & 0xF, or_any(self.cut))
    }

    /// The rows of a list that are for this one, without the conditions: a place and its number.
    pub fn rows(self, list: &'static [u32]) -> impl Iterator<Item = (u32, u32)> {
        const ASKS: u32 = 1 << 31;
        const DECIDES: u32 = 1 << 30;
        const OTHERWISE: u32 = 2;
        const END: u32 = 3;
        let mut condition = 0;
        let (mut applies, mut is_chosen) = (true, false);
        list.as_chunks::<2>()
            .0
            .iter()
            .filter_map(move |&[at, value]| {
                if at & ASKS != 0 {
                    match at >> 28 & 0b11 {
                        END => (applies, is_chosen) = (true, false),
                        OTHERWISE => applies = !is_chosen,
                        _ => condition = at,
                    }
                } else if at & DECIDES != 0 {
                    applies = !is_chosen && self.meets(condition);
                    is_chosen |= applies;
                } else if applies {
                    return Some((at, value));
                }
                None
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IF: u32 = 1 << 31;
    const OR_IF: u32 = 1 << 31 | 1 << 28;
    const THEN: u32 = 1 << 30;
    const OTHERWISE: u32 = 1 << 31 | 2 << 28;
    const END: u32 = 1 << 31 | 3 << 28;

    fn read(own: Own, list: &'static [u32]) -> Vec<u32> {
        own.rows(list).map(|(at, _)| at).collect()
    }

    extern crate std;
    use std::vec::Vec;

    #[test]
    fn only_what_is_for_the_board_is_read() {
        const LIST: &[u32] = &[
            1,
            0,
            IF | 2,
            0,
            THEN,
            0,
            2,
            0,
            OR_IF | 3 | 2 << 8,
            0,
            THEN,
            0,
            3,
            0,
            OTHERWISE,
            0,
            4,
            0,
            END,
            0,
            5,
            0,
        ];
        let own = |board, way| Own {
            board,
            way,
            package: 0,
            cut: 1,
        };
        assert_eq!(read(own(2, 1), LIST), [1, 2, 5]);
        assert_eq!(read(own(3, 2), LIST), [1, 3, 5]);
        assert_eq!(read(own(3, 1), LIST), [1, 4, 5]);
        assert_eq!(read(own(9, 2), LIST), [1, 4, 5]);
    }

    #[test]
    fn the_rules_are_those_of_the_country() {
        assert_eq!(region(*b"ES", Band::Two), Region::Etsi);
        assert_eq!(region(*b"US", Band::Five), Region::Fcc);
        assert_eq!(region([0xFF; 2], Band::Two), Region::World);
        let channel = Channel {
            band: Band::Five,
            number: 165,
        };
        let limits = &rtl8822b::LIMITS_0;
        assert_eq!(
            limits.most(Region::Fcc, 1, channel),
            Some(limits.five[0][1][24])
        );
    }
}
