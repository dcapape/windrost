//! How strongly one of wifi 7 sends: the same that the others are told, in other places, and with the
//! speeds apart by width.

use crate::card::{Card, Done};
use crate::link::Link;
use crate::names::*;

const WIDTHS: usize = 5;
const ANTENNAS: usize = 2;
const ORDERS: usize = 16;
const DOUBLED: usize = 4;

/// How strongly each speed is sent, by width. The faster ones are first by whether the channel is shared
/// out, and then by antennas.
#[derive(Clone, Copy)]
pub(crate) struct ByWidth([OfWidth; WIDTHS]);

#[derive(Clone, Copy)]
struct OfWidth {
    old: [i8; 4],
    usual: [i8; 8],
    faster: [[[i8; ORDERS]; ANTENNAS]; 2],
    doubled: [[[i8; DOUBLED]; ANTENNAS]; 2],
}

impl ByWidth {
    pub const NONE: Self = Self(
        [OfWidth {
            old: [0; 4],
            usual: [0; 8],
            faster: [[[0; ORDERS]; ANTENNAS]; 2],
            doubled: [[[0; DOUBLED]; ANTENNAS]; 2],
        }; WIDTHS],
    );

    /// Where those of a note go, if there is a place for them.
    pub fn of(
        &mut self,
        kind: u32,
        width: u8,
        antennas: u8,
        shared: u8,
        range: core::ops::Range<usize>,
    ) -> Option<&mut [i8]> {
        let one = self.0.get_mut(usize::from(width))?;
        let (antennas, shared) = (usize::from(antennas), usize::from(shared));
        let list: &mut [i8] = match kind {
            RTW89_RS_CCK => &mut one.old,
            RTW89_RS_OFDM => &mut one.usual,
            RTW89_RS_MCS => one.faster.get_mut(shared)?.get_mut(antennas)?,
            RTW89_RS_HEDCM => one.doubled.get_mut(shared)?.get_mut(antennas)?,
            _ => return None,
        };
        list.get_mut(range)
    }
}

/// How many limits there are for each number of antennas.
const LIMITS: usize = 76;
const PARTS: usize = 5;
const EACH_PART: usize = 16;

impl<L: Link> Card<L> {
    fn power_list_seven(&mut self, half: u32, start: u32, list: &[i8]) -> Done<L> {
        let start = self.by_band(start, half as u8);
        self.power_list(start, list)
    }

    pub fn power_by_rate_seven(&mut self, half: u32) -> Done<L> {
        // The last two orders go before the others, and only with one antenna.
        const LAST: usize = 14;
        const FORTY: usize = 1;
        const MOST: usize = 4 + 8 + 2 * (ORDERS + DOUBLED);
        let band = self.power_band();
        let mut at = R_BE_PWR_BY_RATE;
        for width in 0..WIDTHS {
            let old = self.powers.by_width[0].0[width].old;
            for antennas in 0..ANTENNAS {
                let own = self.powers.by_width[band].0[width];
                let mut list = [0; MOST];
                let mut count = 0;
                let mut add = |some: &[i8]| {
                    list[count..count + some.len()].copy_from_slice(some);
                    count += some.len();
                };
                if antennas == 0 {
                    if width <= FORTY {
                        add(&old);
                    }
                    add(&own.usual);
                    for shared in [0, 1] {
                        add(&own.faster[shared][0][LAST..]);
                    }
                }
                for shared in [0, 1] {
                    add(&own.faster[shared][antennas][..LAST]);
                    add(&own.doubled[shared][antennas]);
                }
                self.power_list_seven(half, at, &list[..count])?;
                at += count as u32;
            }
        }
        Ok(())
    }

    pub fn power_offsets_seven(&mut self, half: u32) -> Done<L> {
        const ORDER: [u32; 8] = [
            RTW89_RATE_OFFSET_CCK,
            RTW89_RATE_OFFSET_OFDM,
            RTW89_RATE_OFFSET_HT,
            RTW89_RATE_OFFSET_VHT,
            RTW89_RATE_OFFSET_HE,
            RTW89_RATE_OFFSET_EHT,
            RTW89_RATE_OFFSET_DLRU_HE,
            RTW89_RATE_OFFSET_DLRU_EHT,
        ];
        let offsets = self.power_offset_list();
        let value = ORDER.iter().rev().fold(0, |value, &kind| {
            value << 4 | u32::from(self.scale(offsets[kind as usize]) & 0xF)
        });
        let at = self.by_band(R_BE_PWR_RATE_OFST_CTRL, half as u8);
        self.write(at, value)
    }

    pub fn power_limits_seven(&mut self, half: u32) -> Done<L> {
        for antennas in 0..ANTENNAS {
            let list = self.limits_seven(antennas);
            let start = R_BE_PWR_LMT + (antennas * LIMITS) as u32;
            self.power_list_seven(half, start, &list)?;
        }
        Ok(())
    }

    /// The same limits as the others, with room for wider channels between them.
    fn limits_seven(&self, antennas: usize) -> [i8; LIMITS] {
        // Where each group is there, where it is here, and how many it has. Each limit is twice: aimed
        // and not aimed.
        const MOVED: [(usize, usize, usize); 4] =
            [(0, 0, 11), (11, 19, 4), (15, 27, 2), (18, 34, 1)];
        let known = self.limits(antennas);
        let mut list = [0; LIMITS];
        for (from, to, count) in MOVED {
            list[to * 2..(to + count) * 2].copy_from_slice(&known[from * 2..(from + count) * 2]);
        }
        list
    }

    pub fn power_limits_by_part_seven(&mut self, half: u32) -> Done<L> {
        for antennas in 0..ANTENNAS {
            let list: [i8; PARTS * EACH_PART] = self.limits_by_part(antennas, EACH_PART);
            let start = R_BE_PWR_RU_LMT + (antennas * list.len()) as u32;
            self.power_list_seven(half, start, &list)?;
        }
        Ok(())
    }
}
