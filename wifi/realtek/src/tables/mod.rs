//! The numbers of the radio, and how they are read. Some rows of the lists are conditions: what follows
//! them is only for a certain board, or for a certain way of reaching it.

mod countries;
pub(crate) mod rtl8723d;
pub(crate) mod rtl8812a;
pub(crate) mod rtl8814a;
pub(crate) mod rtl8821a;
pub(crate) mod rtl8821c;
pub(crate) mod rtl8822b;
pub(crate) mod rtl8822c;
pub(crate) mod turns;

pub(crate) use countries::COUNTRIES;
use wifi::{Band, Channel};
use wifi_card::wide::{Place, Width};

/// The power that the board gives by itself.
pub(crate) struct PowerByRate {
    /// For each band, for each radio and for each speed.
    pub speeds: [[[i8; 28]; 2]; 2],
    /// Those of 802.11ac, which are only in 5 GHz: for each radio, ten with one stream and ten with two.
    pub fast: [[i8; 20]; 2],
}

/// For each region, for each kind of speed and for each channel: the most that it is allowed. The kinds
/// are 802.11b, 802.11g, 802.11n with one and with two streams, and the same two of 802.11ac.
pub(crate) struct Limits {
    pub two: [[[i8; 14]; 4]; 13],
    pub five: [[[i8; 25]; 6]; 13],
    /// With 40 MHz, without the first two kinds; and with 80, only those of 802.11ac.
    pub forty: [[[i8; 12]; 4]; 13],
    pub eighty: [[[i8; 6]; 2]; 13],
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
    /// The least that is allowed in any of the channels that are inside one, each one as wide as it is.
    /// What is of before 802.11n is never wider than 20 MHz, nor that wider than 40.
    pub fn most(&self, region: Region, kind: usize, place: Place) -> Option<i8> {
        let widest = match kind {
            0 | 1 => Width::Twenty,
            2 | 3 => Width::Forty,
            _ => Width::Eighty,
        };
        let used = place.width.min(widest);
        let all = [Width::Twenty, Width::Forty, Width::Eighty].into_iter();
        all.take_while(|&width| width <= used)
            .map(|width| match width {
                Width::Twenty => self.narrow(region, kind, place.channel),
                _ => self.wide(region, kind, width, place.center_with(width)),
            })
            .try_fold(i8::MAX, |least, one| one.map(|one| least.min(one)))
    }

    fn wide(&self, region: Region, kind: usize, width: Width, center: u8) -> Option<i8> {
        const FORTY: [u8; 12] = [38, 46, 54, 62, 102, 110, 118, 126, 134, 142, 151, 159];
        const EIGHTY: [u8; 6] = [42, 58, 106, 122, 138, 155];
        let own = |all: &[u8]| all.iter().position(|&one| one == center);
        let region = region as usize;
        match width {
            Width::Eighty => Some(self.eighty[region][kind.checked_sub(4)?][own(&EIGHTY)?]),
            _ => Some(self.forty[region][kind.checked_sub(2)?][own(&FORTY)?]),
        }
    }

    /// Among 0, 802.11b; 1, 802.11g; 2, one stream of 802.11n; 3, two; and the same two of 802.11ac.
    fn narrow(&self, region: Region, kind: usize, channel: Channel) -> Option<i8> {
        let region = region as usize;
        match channel.band {
            Band::Two => {
                let at = usize::from(channel.number).checked_sub(1)?;
                self.two[region].get(kind)?.get(at).copied()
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
    /// Those of the older ones do not ask about the board, but about its amplifiers: which there are, and
    /// of what kind.
    pub amplifiers: Option<(u8, u32)>,
}

impl Own {
    fn meets(self, condition: u32, kinds: u32) -> bool {
        // Those that are not said are for any.
        let is = |said: u32, own: u8| said == 0 || said == u32::from(own);
        let or_any = |own: u8| if own == 0 { 15 } else { own };
        let has_board = match self.amplifiers {
            None => condition & 0xFF == u32::from(self.board),
            Some(own) => has_amplifiers(condition & 0xFF, kinds, own),
        };
        has_board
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
        // Several conditions in a row are for any of them.
        let mut meets = false;
        let (mut applies, mut is_chosen) = (true, false);
        list.as_chunks::<2>()
            .0
            .iter()
            .filter_map(move |&[at, value]| {
                if at & ASKS != 0 {
                    match at >> 28 & 0b11 {
                        END => (applies, is_chosen) = (true, false),
                        OTHERWISE => applies = !is_chosen,
                        _ => meets |= self.meets(at, value),
                    }
                } else if at & DECIDES != 0 {
                    applies = core::mem::take(&mut meets) && !is_chosen;
                    is_chosen |= applies;
                } else if applies {
                    return Some((at, value));
                }
                None
            })
    }
}

/// Whether there are all those that are asked for, and of the same kind.
fn has_amplifiers(asked: u32, kinds: u32, (own, own_kinds): (u8, u32)) -> bool {
    const AMPLIFIERS: u32 = 0xF;
    let is_same = |at: u32| {
        let kind = |all: u32| all >> (at * 8) & 0xFF;
        asked >> at & 1 == 0 || kind(kinds) == kind(own_kinds)
    };
    asked & AMPLIFIERS == 0 || asked & !u32::from(own) == 0 && (0..4).all(is_same)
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
            IF | 2,
            0,
            OR_IF | 9,
            0,
            THEN,
            0,
            6,
            0,
            END,
            0,
        ];
        let own = |board, way| Own {
            board,
            way,
            package: 0,
            cut: 1,
            amplifiers: None,
        };
        assert_eq!(read(own(2, 1), LIST), [1, 2, 5, 6]);
        assert_eq!(read(own(3, 2), LIST), [1, 3, 5]);
        assert_eq!(read(own(3, 1), LIST), [1, 4, 5]);
        assert_eq!(read(own(9, 2), LIST), [1, 4, 5, 6]);
    }

    #[test]
    fn the_older_ones_ask_about_the_amplifiers() {
        let own = (0b0_1011, 0x0100_0005);
        assert!(has_amplifiers(0, !0, own) && has_amplifiers(0x10, !0, own));
        assert!(has_amplifiers(0b0001, 5, own) && !has_amplifiers(0b0001, 4, own));
        assert!(has_amplifiers(0b1001, 0x0100_0005, own));
        // One that is not there, whatever its kind; and Bluetooth, which is not either.
        assert!(!has_amplifiers(0b0100, 0, own) && !has_amplifiers(0b1_0001, 5, own));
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
            limits.most(Region::Fcc, 1, Place::narrow(channel)),
            Some(limits.five[0][1][24])
        );
        // In a wide one, the strictest of all.
        let place = Place {
            channel: Channel {
                band: Band::Five,
                number: 40,
            },
            width: Width::Eighty,
        };
        let all = [
            limits.five[0][4][1],
            limits.forty[0][2][0],
            limits.eighty[0][0][0],
        ];
        let least = |count: usize| all[..count].iter().min().copied();
        assert_eq!(limits.most(Region::Fcc, 4, place), least(3));
        let of_forty = limits.five[0][2][1].min(limits.forty[0][0][0]);
        assert_eq!(limits.most(Region::Fcc, 2, place), Some(of_forty));
        let of_twenty = Some(limits.five[0][1][1]);
        assert_eq!(limits.most(Region::Fcc, 1, place), of_twenty);
    }
}
