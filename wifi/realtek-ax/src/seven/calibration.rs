//! Its program calibrates the radios: it is told where they are and what is known of them, and it says
//! when it has finished.

use crate::air::{self, Kind};
use crate::card::{Card, Done};
use crate::link::{Link, Way};
use crate::names::*;
use crate::order::{OUT, bytes};
use crate::parts::Chan;
use crate::rtl8922a::chan_to_rf18_val;
use crate::{phy_be, tables::HEAT_STEPS};
use alloc::vec::Vec;

/// The kind of order of all of them.
const CALIBRATES: u32 = 0xB;
const BOTH: u8 = 3;
/// How hot it can be, for what is said of each degree.
const DEGREES: usize = 128;
type Heats = [i8; HEAT_STEPS];

impl<L: Link> Card<L> {
    /// The ones that are only done when it starts, in each half.
    pub fn calibrate_halves(&mut self, chan: &Chan) -> Done<L> {
        for half in [RTW89_PHY_0, RTW89_PHY_1] {
            self.say_place(half, None)?;
            self.calibration(H2C_FUNC_RFK_DACK_OFFLOAD, &[3, half as u8, 0], 58)?;
            self.calibrate_zero(half, chan, false, 128)?;
        }
        Ok(())
    }

    /// The ones of a channel where it is going to stay.
    pub fn calibrate_place(&mut self) -> Done<L> {
        const ALL: u32 = RTW89_SCH_TX_SEL_ALL;
        const HALF: u32 = RTW89_PHY_0;
        let chan = self.channel;
        let mut before = 0;
        self.hold_sending(HALF as u8, &mut before, ALL)?;
        self.wait_listening()?;
        self.say_place(HALF, Some(&chan))?;
        let [band, width, number] = about(&chan);
        let (half, cut) = (HALF as u8, self.hal.cv);
        let order = [8, 2, half, BOTH, band, width, number, cut];
        self.calibration(H2C_FUNC_RFK_TXGAPK_OFFLOAD, &order, 54)?;
        let which = phy_be::phy_get_kpath(self, HALF)? as u8;
        let order = [8, 0, half, which, band, width, number, cut];
        self.calibration(H2C_FUNC_RFK_IQK_OFFLOAD, &order, 84)?;
        self.calibrate_powers(HALF, &chan, false)?;
        let order = [8, half, 1, BOTH, band, width, number, 0];
        self.calibration(H2C_FUNC_RFK_DPK_OFFLOAD, &order, 34)?;
        self.calibrate_zero(HALF, &chan, true, 32)?;
        self.go_on_sending(HALF as u8, before)
    }

    /// Until none of them is sending. The guide goes on even if one never stops.
    fn wait_listening(&mut self) -> Done<L> {
        const SENDS: u32 = 2;
        for radio in [0, 1] {
            self.poll(2, 5000, |card| {
                Ok(card.rf_get(radio, 0, RR_MOD_MASK)? != SENDS)
            })?;
        }
        Ok(())
    }

    fn calibrate_zero(&mut self, half: u32, chan: &Chan, is_place: bool, most: u32) -> Done<L> {
        let [band, width, number] = about(chan);
        let order = [
            9,
            half as u8,
            0,
            BOTH,
            band,
            width,
            number,
            0,
            is_place.into(),
        ];
        self.calibration(H2C_FUNC_RFK_RXDCK_OFFLOAD, &order, most)
    }

    /// Where it is. At the beginning it has not been anywhere.
    fn say_place(&mut self, half: u32, chan: Option<&Chan>) -> Done<L> {
        // Of each of the two radios it could keep three places. Here there is only one.
        const PLACES: usize = 3;
        let mode = self.mlo_dbcc_mode;
        let is_apart = u32::from(phy_be::is_mlo_1_1(self)?);
        let (number, band, width, whole) = match chan {
            Some(chan) => {
                let whole = chan_to_rf18_val(self, chan)?;
                (chan.channel.into(), chan.band_type, chan.band_width, whole)
            }
            None => (0, 0, 0, 0),
        };
        if self.has_newer_program() {
            let words = [whole, 0, 0, whole, whole, mode, is_apart];
            let mut order = bytes(&words);
            order.extend([half as u8, 0]);
            return self.order(
                [OUT, 0xA, H2C_FUNC_OUTSRC_RF_MCC_INFO],
                false,
                false,
                &order,
            );
        }
        let mut words = Vec::new();
        for one in [number, band] {
            for _ in [0, 1] {
                words.extend([one, 0, 0]);
            }
        }
        words.extend([
            mode, number, number, band, band, half, is_apart, width, width,
        ]);
        self.calibration(H2C_FUNC_RFK_PRE_NOTIFY, &bytes(&words), 5)?;
        let mut words = [0; 2 * PLACES + 3];
        (words[0], words[1]) = (whole, whole);
        words[2 * PLACES..].copy_from_slice(&[whole, whole, mode]);
        self.order(
            [OUT, 0xA, H2C_FUNC_OUTSRC_RF_MCC_INFO],
            false,
            false,
            &bytes(&words),
        )
    }

    /// How strongly it really sends, and how that changes with the heat. In a search it is done faster.
    pub fn calibrate_powers(&mut self, half: u32, chan: &Chan, is_search: bool) -> Done<L> {
        const SIZE: u16 = 300;
        const UNKNOWN: u8 = 0xFF;
        const USUAL_HEAT: u8 = 0x38;
        let [band, width, number] = about(chan);
        let radios = [0, 1];
        let old = radios.map(|radio| self.tssi.tssi_cck[radio][old_group(number)]);
        let usual = radios.map(|radio| {
            let (one, other) = usual_groups(number);
            let list = &self.tssi.tssi_mcs[radio];
            ((i16::from(list[one]) + i16::from(list[other])) / 2) as i8
        });
        let (old, usual) = (old.map(|one| one as u8), usual.map(|one| one as u8));
        let mut order = Vec::with_capacity(SIZE.into());
        order.extend(SIZE.to_le_bytes());
        order.extend([half as u8, number, width, band, 1, self.hal.cv]);
        let none = [0; 2];
        for two in [
            none, old, old, old, none, usual, usual, usual, usual, usual, usual,
        ] {
            order.extend(two);
        }
        order.extend([0; 5 * 2]);
        let heats = radios.map(|radio| self.tssi.thermal[radio]);
        order.extend(heats.map(|heat| if heat == UNKNOWN { USUAL_HEAT } else { heat }));
        for (radio, heat) in heats.into_iter().enumerate() {
            let list = self.heat_steps(radio, chan.subband_type);
            order.extend(match heat {
                UNKNOWN => [0; DEGREES],
                _ => by_degree(list),
            });
        }
        order.extend([is_search.into(), self.efuse.rfe_type]);
        let most = if is_search { 6 } else { 20 };
        self.calibration(H2C_FUNC_RFK_TSSI_OFFLOAD, &order, most)
    }

    /// How much the power of a radio changes with each degree, above and below the one at which it was
    /// measured.
    fn heat_steps(&self, radio: usize, part: u32) -> [&Heats; 2] {
        const TWO: [[u32; 2]; 2] = [
            [RTW89_FW_TXPWR_TRK_TYPE_2GA_P, RTW89_FW_TXPWR_TRK_TYPE_2GA_N],
            [RTW89_FW_TXPWR_TRK_TYPE_2GB_P, RTW89_FW_TXPWR_TRK_TYPE_2GB_N],
        ];
        const FIVE: [[u32; 2]; 2] = [
            [RTW89_FW_TXPWR_TRK_TYPE_5GA_P, RTW89_FW_TXPWR_TRK_TYPE_5GA_N],
            [RTW89_FW_TXPWR_TRK_TYPE_5GB_P, RTW89_FW_TXPWR_TRK_TYPE_5GB_N],
        ];
        let (kinds, part) = match part {
            RTW89_CH_5G_BAND_1 => (FIVE[radio], 0),
            RTW89_CH_5G_BAND_3 => (FIVE[radio], 1),
            RTW89_CH_5G_BAND_4 => (FIVE[radio], 2),
            _ => (TWO[radio], 0),
        };
        kinds.map(|kind| &self.swing.delta[kind as usize][part])
    }

    /// Orders one of them and waits until it says that it has finished, so many milliseconds at most.
    /// What arrives meanwhile is kept. If it does not finish, the guide goes on all the same.
    fn calibration(&mut self, which: u32, order: &[u8], most: u32) -> Done<L> {
        // By USB everything takes longer.
        let most = if L::WAY == Way::Usb { most * 4 } else { most };
        self.order([OUT, CALIBRATES, which], false, false, order)?;
        for _ in 0..=most {
            while let Some(packet) = self.wire.receive()? {
                let (is_done, has_more) = is_report(&packet);
                if has_more {
                    self.keep(packet);
                }
                if is_done {
                    return Ok(());
                }
            }
            self.wire.sleep(1);
        }
        Ok(())
    }

    fn keep(&mut self, packet: Vec<u8>) {
        /// They are not worth more than this: those that come later will do.
        const MOST: usize = 256;
        if self.arrived.len() < MOST {
            self.arrived.push_back(packet);
        }
    }

    /// The next thing that has arrived, even if it did while something else was being waited for.
    pub fn next_packet(&mut self) -> Done<L, Option<Vec<u8>>> {
        match self.arrived.pop_front() {
            Some(packet) => Ok(Some(packet)),
            None => self.wire.receive(),
        }
    }
}

/// Whether it says that a calibration has finished, and whether it says something else.
fn is_report(packet: &[u8]) -> (bool, bool) {
    const WHICH: u32 = 0xFFFF;
    const REPORT: u32 = 2 | 9 << 2;
    let (mut is_done, mut has_more) = (false, false);
    let mut rest = packet;
    while let Some((arrived, next)) = air::read(RTL8922A, rest) {
        match arrived.kind {
            Kind::Message => {
                let first = arrived.data.first_chunk();
                let first = first.map_or(0, |four| u32::from_le_bytes(*four));
                is_done |= first & WHICH == REPORT;
            }
            Kind::Other => {}
            _ => has_more = true,
        }
        rest = match rest.get(next..) {
            Some(more) if next > 0 => more,
            _ => break,
        };
    }
    (is_done, has_more)
}

/// The band, the width and the number of the channel, as the orders say them.
fn about(chan: &Chan) -> [u8; 3] {
    [chan.band_type as u8, chan.band_width as u8, chan.channel]
}

/// What was measured of the sending of 802.11b is by groups of channels.
fn old_group(channel: u8) -> usize {
    match channel {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        9..=11 => 3,
        12..=13 => 4,
        14 => 5,
        // In 5 GHz it is not used.
        _ => 0,
    }
}

/// And that of the others too. The channels that are between two have half of each one.
fn usual_groups(channel: u8) -> (usize, usize) {
    let by_eight = |first: u8, group: usize| {
        let away = channel - first;
        let group = group + usize::from(away / 8);
        match away % 8 {
            0..=4 => (group, group),
            _ => (group, group + 1),
        }
    };
    match channel {
        0..=2 => (0, 0),
        3..=5 => (1, 1),
        6..=8 => (2, 2),
        9..=11 => (3, 3),
        12..=14 => (4, 4),
        36..=64 => by_eight(36, 5),
        100..=144 => by_eight(100, 9),
        149..=177 => by_eight(149, 15),
        _ => (0, 0),
    }
}

/// The steps for each degree of difference: first above, and from the end, below. In each four, the last
/// goes first.
fn by_degree([above, below]: [&Heats; 2]) -> [u8; DEGREES] {
    let step = |list: &Heats, at: usize| list[at.min(HEAT_STEPS - 1)];
    let mut steps = [0; DEGREES];
    for (degree, place) in steps.iter_mut().enumerate() {
        *place = match degree {
            0..64 => step(above, degree),
            _ => step(below, DEGREES - degree).wrapping_neg(),
        } as u8;
    }
    for four in steps.as_chunks_mut::<4>().0 {
        four.reverse();
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_groups_of_the_channels() {
        let of =
            |channels: &[u8]| -> Vec<_> { channels.iter().map(|&one| usual_groups(one)).collect() };
        assert_eq!(of(&[1, 5, 13]), [(0, 0), (1, 1), (4, 4)]);
        assert_eq!(
            of(&[36, 40, 42, 44, 64]),
            [(5, 5), (5, 5), (5, 6), (6, 6), (8, 8)]
        );
        assert_eq!(
            of(&[100, 106, 140, 144]),
            [(9, 9), (9, 10), (14, 14), (14, 14)]
        );
        assert_eq!(
            of(&[149, 155, 165, 177]),
            [(15, 15), (15, 16), (17, 17), (18, 18)]
        );
        assert_eq!([1, 3, 11, 13, 14].map(old_group), [0, 1, 3, 4, 5]);
    }

    #[test]
    fn what_changes_with_each_degree() {
        let above = core::array::from_fn(|at| at as i8);
        let below = core::array::from_fn(|at| 2 * at as i8);
        let steps = by_degree([&above, &below]);
        assert_eq!(steps[..8], [3, 2, 1, 0, 7, 6, 5, 4]);
        assert_eq!(steps[60..64], [29; 4]);
        // One degree below is the last one, and it is the first one of its four.
        assert_eq!(steps[124], -2i8 as u8);
        assert_eq!(steps[64..68], [-58i8 as u8; 4]);
    }

    #[test]
    fn when_it_has_finished() {
        let message = |first: u32| {
            let mut all = bytes(&[12 | 10 << 24, 0, 0, 0, 0, 0]);
            all.extend(bytes(&[first, 0, 1]));
            all
        };
        assert_eq!(is_report(&message(0x0026)), (true, false));
        assert_eq!(is_report(&message(0x0126)), (false, false));
        assert_eq!(is_report(&[]), (false, false));
        let mut frame = bytes(&[4, 0, 0, 0, 0, 0, 0]);
        assert_eq!(is_report(&frame), (false, true));
        frame.extend(message(0x0026));
        assert_eq!(is_report(&frame), (true, true));
    }
}
