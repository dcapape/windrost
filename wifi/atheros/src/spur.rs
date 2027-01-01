//! Each board has some frequencies where it makes noise itself. If one falls inside the channel, the chip
//! is told where, so that it does not pay attention to it.

use crate::link::Link;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::{Model, Result};

/// How many frequencies a board can say, for each band.
pub const SPURS: usize = 5;

/// From how the board writes a frequency to how it is.
pub fn frequency(written: u8, is_five: bool) -> i32 {
    match (written, is_five) {
        // This one is said when there is none.
        (0xFF, _) => 0xFF,
        (written, true) => 4800 + 5 * i32::from(written),
        (written, false) => 2300 + i32::from(written),
    }
}

impl<L: Link> Radio<L> {
    pub fn avoid_spurs(&mut self, channel: Channel) -> Result<(), L::Error> {
        if self.kind.model != Model::Ar9565 {
            self.avoid_slow_spurs(channel)?;
        }
        self.avoid_fast_spurs(channel)
    }

    /// For the speeds of 802.11b.
    fn avoid_slow_spurs(&mut self, channel: Channel) -> Result<(), L::Error> {
        const OWN: [i32; 4] = [2420, 2440, 2464, 2480];
        let written = self.board.spurs(channel.is_five());
        let (count, range) = match self.kind.model {
            Model::Ar9485 if written[0] == 0 => return Ok(()),
            Model::Ar9485 => (SPURS, 10),
            Model::Ar9462 => (OWN.len(), 5),
            _ => (OWN.len(), 10),
        };
        for at in 0..count {
            let spur = match self.kind.model {
                Model::Ar9462 if at == 0 || at == 3 => continue,
                Model::Ar9485 => frequency(written[at], channel.is_five()),
                _ => OWN[at],
            };
            let distance = spur - channel.frequency() as i32;
            if distance.abs() >= range {
                continue;
            }
            let size = (distance.abs() << 19) / 11;
            let place = if distance < 0 { -size } else { size } & 0xF_FFFF;
            let link = &mut self.link;
            link.put(AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_YCOK_MAX, 7)?;
            for (mask, value) in [
                (AR_PHY_CCK_SPUR_MIT_SPUR_RSSI_THR, 0x7F),
                (AR_PHY_CCK_SPUR_MIT_SPUR_FILTER_TYPE, 2),
                (AR_PHY_CCK_SPUR_MIT_USE_CCK_SPUR_MIT, 1),
                (AR_PHY_CCK_SPUR_MIT_CCK_SPUR_FREQ, place as u32),
            ] {
                link.put(AR_PHY_CCK_SPUR_MIT, mask, value)?;
            }
            return Ok(());
        }
        let link = &mut self.link;
        link.put(AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_YCOK_MAX, 5)?;
        link.put(AR_PHY_CCK_SPUR_MIT, AR_PHY_CCK_SPUR_MIT_USE_CCK_SPUR_MIT, 0)?;
        link.put(AR_PHY_CCK_SPUR_MIT, AR_PHY_CCK_SPUR_MIT_CCK_SPUR_FREQ, 0)
    }

    /// For all the others.
    fn avoid_fast_spurs(&mut self, channel: Channel) -> Result<(), L::Error> {
        const RANGE: i32 = 10;
        let written = self.board.spurs(channel.is_five());
        if written[0] == 0 {
            return Ok(());
        }
        self.forget_spurs()?;
        let distance_of =
            |spur: u8| frequency(spur, channel.is_five()) - channel.frequency() as i32;
        for (at, &spur) in written
            .iter()
            .enumerate()
            .take_while(|(_, spur)| **spur != 0)
        {
            let distance = distance_of(spur);
            if distance.abs() >= RANGE {
                continue;
            }
            self.avoid_one(distance, channel)?;
            if self.kind.is_9565()
                && let Some(&next) = written.get(at + 1)
                && distance_of(next).abs() < RANGE
            {
                self.avoid_second(distance_of(next))?;
            }
            break;
        }
        Ok(())
    }

    fn forget_spurs(&mut self) -> Result<(), L::Error> {
        for (register, mask) in [
            (AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_FILTER),
            (AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_FREQ_SD),
            (AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_DELTA_PHASE),
            (AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_SPUR_SUBCHANNEL_SD),
            (AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC),
            (AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_SELFCOR),
            (AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_RSSI),
            (AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_EN_VIT_SPUR_RSSI),
            (AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_NF_RSSI_SPUR_MIT),
            (AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_MASK_PPM),
            (AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_PILOT_MASK),
            (AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_CHAN_MASK),
            (
                AR_PHY_PILOT_SPUR_MASK,
                AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_A,
            ),
            (AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A),
            (
                AR_PHY_CHAN_SPUR_MASK,
                AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_A,
            ),
            (
                AR_PHY_PILOT_SPUR_MASK,
                AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_A,
            ),
            (AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_A),
            (AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A),
            (AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_MASK_RATE_CNTL),
        ] {
            self.link.clear(register, mask)?;
        }
        Ok(())
    }

    fn avoid_one(&mut self, distance: i32, channel: Channel) -> Result<(), L::Error> {
        let step = (((distance << 9) / 11) & 0x3FF) as u32;
        let turn = (((distance << 18) / 5) & 0xF_FFFF) as u32;
        let link = &mut self.link;
        link.put(AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_FILTER, 1)?;
        link.put(AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_FREQ_SD, step)?;
        link.put(AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_DELTA_PHASE, turn)?;
        link.put(AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_SPUR_SUBCHANNEL_SD, 0)?;
        link.put(AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC, 1)?;
        if !(self.kind.is_9565() && channel.frequency() == 2437) {
            link.put(
                AR_PHY_TIMING11,
                AR_PHY_TIMING11_USE_SPUR_FILTER_IN_SELFCOR,
                1,
            )?;
        }
        link.put(AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_RSSI, 1)?;
        link.put(AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_SPUR_RSSI_THRESH, 34)?;
        link.put(AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_EN_VIT_SPUR_RSSI, 1)?;
        if link.get(AR_PHY_MODE, AR_PHY_MODE_DYNAMIC)? == 1 {
            link.put(AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_NF_RSSI_SPUR_MIT, 1)?;
        }
        let at = mask_place(distance);
        for (register, mask, value) in [
            (AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_MASK_PPM, 1),
            (AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_PILOT_MASK, 1),
            (AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_CHAN_MASK, 1),
            (
                AR_PHY_PILOT_SPUR_MASK,
                AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_A,
                at,
            ),
            (
                AR_PHY_SPUR_MASK_A,
                AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A,
                at,
            ),
            (
                AR_PHY_CHAN_SPUR_MASK,
                AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_A,
                at,
            ),
            (
                AR_PHY_PILOT_SPUR_MASK,
                AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_A,
                0xC,
            ),
            (
                AR_PHY_CHAN_SPUR_MASK,
                AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_A,
                0xC,
            ),
            (AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0xA0),
            (AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_MASK_RATE_CNTL, 0xFF),
        ] {
            link.put(register, mask, value)?;
        }
        Ok(())
    }

    fn avoid_second(&mut self, distance: i32) -> Result<(), L::Error> {
        let at = mask_place(distance);
        for (register, mask, value) in [
            (
                AR_PHY_PILOT_SPUR_MASK,
                AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_B,
                at,
            ),
            (
                AR_PHY_SPUR_MASK_B,
                AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A,
                at,
            ),
            (
                AR_PHY_CHAN_SPUR_MASK,
                AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_B,
                at,
            ),
            (
                AR_PHY_PILOT_SPUR_MASK,
                AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_B,
                0xE,
            ),
            (
                AR_PHY_CHAN_SPUR_MASK,
                AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_B,
                0xE,
            ),
            (AR_PHY_SPUR_MASK_B, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0xA0),
        ] {
            self.link.put(register, mask, value)?;
        }
        Ok(())
    }
}

/// Which of the pieces of the channel it falls in.
fn mask_place(distance: i32) -> u32 {
    let at = (distance << 4) / 5;
    (if at < 0 { at - 1 } else { at } & 0x7F) as u32
}
