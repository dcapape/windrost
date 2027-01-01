//! Some channels have a tone that the board itself makes. It is written in the board which ones, and the
//! chip is told not to pay attention to it.

use super::registers::*;
use crate::Result;
use crate::link::Link;
use crate::radio::{Channel, Radio};

/// How many are written at most.
pub const SPURS: usize = 5;

/// What the chip does not have to hear, below the middle of the channel and above it.
struct Mask {
    below: [bool; 62],
    above: [bool; 62],
}

impl Mask {
    /// `bin` is where the tone is, in parts of a carrier.
    fn new(bin: i32) -> Self {
        const NEAR: i32 = 75;
        let mut mask = Self {
            below: [false; 62],
            above: [false; 62],
        };
        for (at, (below, above)) in (0..).zip(mask.below.iter_mut().zip(&mut mask.above)) {
            *below = at != 0 && (-100 * at - bin).abs() < NEAR;
            *above = (100 * at - bin).abs() < NEAR;
        }
        mask
    }
}

/// Two bits for each one, the last one in the lowest.
fn pack(all: impl Iterator<Item = bool>) -> u32 {
    all.fold(0, |word, one| word << 2 | u32::from(one))
}

impl<L: Link> Radio<L> {
    pub fn avoid_spurs_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        let is_outside = self.kind.has_radio_outside();
        let near = if is_outside { 95 } else { 100 };
        const STRENGTH: u32 = 40;
        const HOW: u32 = AR_PHY_TIMING_CTRL4_ENABLE_SPUR_RSSI
            | AR_PHY_TIMING_CTRL4_ENABLE_SPUR_FILTER
            | AR_PHY_TIMING_CTRL4_ENABLE_CHAN_MASK
            | AR_PHY_TIMING_CTRL4_ENABLE_PILOT_MASK;
        const WHAT: u32 = AR_PHY_SPUR_REG_MASK_RATE_CNTL
            | AR_PHY_SPUR_REG_ENABLE_MASK_PPM
            | AR_PHY_SPUR_REG_MASK_RATE_SELECT
            | AR_PHY_SPUR_REG_ENABLE_VIT_SPUR_RSSI
            | STRENGTH;
        if !is_outside {
            self.link
                .clear(AR_PHY_FORCE_CLKEN_CCK, AR_PHY_FORCE_CLKEN_CCK_MRC_MUX)?;
        }
        // Everything in tenths of a megahertz.
        let place = channel.frequency() as i32 * 10;
        let away = self.board.old.as_ref().and_then(|own| {
            let mut all = own.tones(channel.is_five()).map(|tone| tone - place);
            all.find(|away| away.abs() < near)
        });
        let Some(away) = away else {
            return Ok(());
        };
        let bin = away * 32;
        let clock = if channel.is_five() { 400 } else { 440 };
        let turn = (away * 2048 / clock) as u32 & 0x3FF;
        let phase = (away * 0x8_0000 / 100) as u32 & AR_PHY_TIMING11_SPUR_DELTA_PHASE;
        let link = &mut self.link;
        link.set(AR_PHY_TIMING_CTRL4(0), HOW)?;
        link.write(AR_PHY_SPUR_REG, WHAT)?;
        link.write(
            AR_PHY_TIMING11,
            AR_PHY_TIMING11_USE_SPUR_IN_AGC | turn << 20 | phase,
        )?;
        if !is_outside {
            link.write(AR_PHY_SFCORR_EXT, 0)?;
        }
        self.mask_old(bin)
    }

    fn mask_old(&mut self, bin: i32) -> Result<(), L::Error> {
        const NEAR: i32 = 100;
        const PLACES: [([u32; 2], i32); 4] = [
            ([AR_PHY_TIMING7, AR_PHY_TIMING9], -6000),
            ([AR_PHY_TIMING8, AR_PHY_TIMING10], -3000),
            // The one of the middle carries nothing.
            ([AR_PHY_PILOT_MASK_01_30, AR_PHY_CHANNEL_MASK_01_30], 100),
            ([AR_PHY_PILOT_MASK_31_60, AR_PHY_CHANNEL_MASK_31_60], 3100),
        ];
        for (registers, first) in PLACES {
            let is_near = |bit: i32| (first + 100 * bit - bin).abs() < NEAR;
            let mask = (0..30).fold(0, |mask, bit| mask | u32::from(is_near(bit)) << bit);
            for register in registers {
                self.link.write(register, mask)?;
            }
        }
        let Mask { below, above } = Mask::new(bin);
        let below = |all: [usize; 16]| pack(all.into_iter().map(|at| below[at]));
        let above = |last: usize, count: usize| pack((0..count).map(|back| above[last - back]));
        // The maker repeats some, and has one in the place of another: it is done as they do it.
        let first: [usize; 16] = core::array::from_fn(|at| 46 + at);
        let mut second: [usize; 16] = core::array::from_fn(|at| 30 + at);
        second[8] = 48;
        let third = [
            16, 16, 18, 18, 20, 20, 22, 22, 24, 24, 25, 26, 27, 28, 29, 30,
        ];
        let rows = [
            ([AR_PHY_BIN_MASK_1, AR_PHY_VIT_MASK2_M_46_61], below(first)),
            (
                [AR_PHY_BIN_MASK_2, AR_PHY_MASK2_M_31_45],
                below(second) & 0x3FFF_FFFF,
            ),
            ([AR_PHY_BIN_MASK_3, AR_PHY_MASK2_M_16_30], below(third)),
            (
                [AR_PHY_MASK_CTL, AR_PHY_MASK2_M_00_15],
                below(core::array::from_fn(|at| at)),
            ),
            ([AR_PHY_BIN_MASK2_1, AR_PHY_MASK2_P_15_01], above(15, 15)),
            ([AR_PHY_BIN_MASK2_2, AR_PHY_MASK2_P_30_16], above(30, 15)),
            ([AR_PHY_BIN_MASK2_3, AR_PHY_MASK2_P_45_31], above(45, 15)),
            ([AR_PHY_BIN_MASK2_4, AR_PHY_MASK2_P_61_45], above(61, 16)),
        ];
        for (registers, mask) in rows {
            for register in registers {
                self.link.write(register, mask)?;
            }
        }
        Ok(())
    }
}
