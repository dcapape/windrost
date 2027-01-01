//! With how much power each speed is sent: what the board bears without distorting it, and never more than
//! what the strictest of the countries that are written in it allows.

use crate::Result;
use crate::board::{Board, between};
use crate::link::Link;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::tables::boards::at;

/// In half decibels over a milliwatt, as everything here.
pub const MOST: u8 = 63;

/// Of the slow speeds of 802.11b (1 to 5.5, 5.5 short, 11, 11 short), of the usual ones (6 to 24, 36, 48,
/// 54), and of each group of those of 802.11n.
#[derive(Clone, Copy)]
struct Powers {
    old: [u8; 4],
    usual: [u8; 4],
    faster: [u8; 14],
}

/// The place of a list of frequencies.
fn frequency(bin: u8, is_five: bool) -> i32 {
    const NOTHING: u8 = 0xFF;
    match (bin, is_five) {
        (NOTHING, _) => NOTHING.into(),
        (_, false) => 2300 + i32::from(bin),
        (_, true) => 4800 + 5 * i32::from(bin),
    }
}

impl Board {
    /// What is written of some speeds, in the channels where they were measured.
    fn wanted<const N: usize>(
        &self,
        channel: Channel,
        (bins, powers, count): (usize, usize, usize),
    ) -> [u8; N] {
        let is_five = channel.is_five();
        let place = channel.frequency() as i32;
        core::array::from_fn(|rate| {
            let known = (0..count).map(|which| {
                let power = self.byte(powers + which * N + rate);
                (frequency(self.byte(bins + which), is_five), power.into())
            });
            between(place, known) as u8
        })
    }

    /// The most that the strictest country allows in a channel, for one of the ways of speaking.
    fn allowed(&self, channel: Channel, mode: u8) -> u8 {
        const NOTHING: u8 = 0xFF;
        /// What is taken if it says zero in 2.4 GHz.
        const UNWRITTEN: u8 = 60;
        let is_five = channel.is_five();
        let (index, bins, edges, count, places) = if is_five {
            (
                at::CTL_INDEX_5_G,
                at::CTL_FREQBIN_5_G,
                at::CTL_POWER_DATA_5_G,
                9,
                8,
            )
        } else {
            (
                at::CTL_INDEX_2_G,
                at::CTL_FREQBIN_2_G,
                at::CTL_POWER_DATA_2_G,
                12,
                4,
            )
        };
        let place = channel.frequency() as i32;
        let own = |country: usize| {
            for edge in 0..places {
                let bin = self.byte(bins + country * places + edge);
                if bin == NOTHING {
                    break;
                }
                let limit = |edge: usize| self.byte(edges + country * places + edge);
                let start = frequency(bin, is_five);
                if place == start {
                    return limit(edge) & 0x3F;
                }
                if edge > 0 && place < start {
                    let before = self.byte(bins + country * places + edge - 1);
                    let has_begun = frequency(before, is_five) < place;
                    let is_inside = limit(edge - 1) >> 6 != 0;
                    return if has_begun && is_inside {
                        limit(edge - 1) & 0x3F
                    } else {
                        MOST
                    };
                }
            }
            MOST
        };
        let mut most = MOST;
        for country in 0..count {
            let which = self.byte(index + country);
            if which == 0 {
                break;
            }
            if which & 0xF == mode {
                let mut limit = own(country);
                if !is_five && limit == 0 {
                    limit = UNWRITTEN;
                }
                most = most.min(limit);
            }
        }
        most
    }

    fn powers(&self, channel: Channel, most: u8) -> Powers {
        const OLD: u8 = 1;
        let is_five = channel.is_five();
        let (usual, faster, usual_mode, faster_mode) = if is_five {
            (
                (at::CAL_TARGET_FREQBIN_5_G, at::CAL_TARGET_POWER5_G, 8),
                (
                    at::CAL_TARGET_FREQBIN_5_GHT20,
                    at::CAL_TARGET_POWER5_GHT20,
                    8,
                ),
                0,
                6,
            )
        } else {
            (
                (at::CAL_TARGET_FREQBIN_2_G, at::CAL_TARGET_POWER2_G, 3),
                (
                    at::CAL_TARGET_FREQBIN_2_GHT20,
                    at::CAL_TARGET_POWER2_GHT20,
                    3,
                ),
                2,
                5,
            )
        };
        let limit = |mode: u8| {
            let most = most.min(self.allowed(channel, mode));
            move |power: u8| power.min(most)
        };
        let old = if is_five {
            [0; 4]
        } else {
            let places = (at::CAL_TARGET_FREQBIN_CCK, at::CAL_TARGET_POWER_CCK, 2);
            self.wanted(channel, places).map(limit(OLD))
        };
        Powers {
            old,
            usual: self.wanted(channel, usual).map(limit(usual_mode)),
            faster: self.wanted(channel, faster).map(limit(faster_mode)),
        }
    }

    /// What was measured of an antenna in the factory: how far it is from what it should be, and how hot it
    /// was.
    fn measured(&self, channel: Channel, chain: usize) -> (i32, i32) {
        const EACH: usize = 6;
        const HEAT: usize = 2;
        let is_five = channel.is_five();
        let (bins, data, count) = if is_five {
            (at::CAL_FREQ_PIER5_G, at::CAL_PIER_DATA5_G, 8)
        } else {
            (at::CAL_FREQ_PIER2_G, at::CAL_PIER_DATA2_G, 3)
        };
        const TOO_FAR: i32 = 1000;
        let place = channel.frequency() as i32;
        let known = |value: fn(&Self, usize) -> i32| {
            let all = (0..count).filter_map(|which| {
                let start = frequency(self.byte(bins + which), is_five);
                let own = data + (chain * count + which) * EACH;
                ((start - place).abs() < TOO_FAR).then(|| (start, value(self, own)))
            });
            between(place, all)
        };
        (
            known(Self::signed),
            known(|board, own| board.byte(own + HEAT).into()),
        )
    }
}

fn join(parts: [u8; 4]) -> u32 {
    u32::from_le_bytes(parts.map(|part| part & 0x3F))
}

impl<L: Link> Radio<L> {
    pub fn set_power(&mut self, channel: Channel) -> Result<(), L::Error> {
        if self.kind.is_old() {
            return self.set_power_old(channel);
        }
        // What all of the antennas do together is what counts.
        let less = match self.speaks.count_ones() {
            0 | 1 => 0,
            2 => 6,
            _ => 10,
        };
        let most = self.limit.saturating_sub(less).min(MOST);
        let Powers { old, usual, faster } = self.board.powers(channel, most);
        let [slow, short, eleven, eleven_short] = old;
        let [first, thirty_six, forty_eight, last] = usual;
        let [
            f0,
            f1,
            f4,
            f5,
            f6,
            f7,
            f12,
            f13,
            f14,
            f15,
            f20,
            f21,
            f22,
            f23,
        ] = faster;
        let link = &mut self.link;
        link.write(AR_PHY_TX_FORCED_GAIN, 0)?;
        // Those of 40 MHz stay at zero: nothing is sent with them.
        let rows = [
            (0, [first; 4]),
            (1, [first, thirty_six, forty_eight, last]),
            (2, [slow, 0, slow, slow]),
            (3, [slow, short, eleven, eleven_short]),
            (8, [slow, first, slow, first]),
            (4, [f0, f1, f4, f5]),
            (5, [f6, f7, f12, f13]),
            (9, [f14, f15, f20, f21]),
            (10, [f22, f23, 0, 0]),
            (6, [0; 4]),
            (7, [0; 4]),
            (11, [0; 4]),
        ];
        for (row, parts) in rows {
            link.write(AR_PHY_POWER_TX_RATE(row), join(parts))?;
        }
        self.correct_power(channel)?;
        const FULL: u32 = 0x3F;
        let answers = u32::from(if channel.is_five() { first } else { slow });
        let link = &mut self.link;
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        link.write(
            AR_TPC,
            part(AR_TPC_ACK, answers)
                | part(AR_TPC_CTS, answers)
                | part(AR_TPC_CHIRP, FULL)
                | part(AR_TPC_RPT, FULL),
        )?;
        link.write(AR_PHY_PWRTX_MAX, 0)
    }

    /// With what was measured in the factory.
    fn correct_power(&mut self, channel: Channel) -> Result<(), L::Error> {
        const CORRECTS: [u32; 3] = [AR_PHY_TPC_11_B0, AR_PHY_TPC_11_B1, AR_PHY_TPC_11_B2];
        const HOW: [u32; 3] = [AR_PHY_TPC_6_B0, AR_PHY_TPC_6_B1, AR_PHY_TPC_6_B2];
        const BY_HEAT: u32 = 3;
        let measured = [0, 1, 2].map(|chain| self.board.measured(channel, chain));
        // The first one is always written.
        let chains = self.speaks | 1;
        let link = &mut self.link;
        for chain in Self::chains(chains) {
            let own = chain as usize;
            let value = measured[own].0 as u32;
            link.put(CORRECTS[own], AR_PHY_TPC_OLPC_GAIN_DELTA, value)?;
        }
        for chain in Self::chains(chains) {
            let register = HOW[chain as usize];
            link.put(register, AR_PHY_TPC_6_ERROR_EST_MODE, BY_HEAT)?;
        }
        let slope = self.board.slope(channel) as u32;
        link.put(AR_PHY_TPC_19, AR_PHY_TPC_19_ALPHA_THERM, slope)?;
        if self.kind.is_9462() {
            link.put(AR_PHY_TPC_19_B1, AR_PHY_TPC_19_B1_ALPHA_THERM, slope)?;
        }
        let heat = measured[0].1 as u32;
        link.put(AR_PHY_TPC_18, AR_PHY_TPC_18_THERM_CAL_VALUE, heat)
    }
}
