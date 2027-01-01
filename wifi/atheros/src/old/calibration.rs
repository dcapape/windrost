//! What the radio of the older chips has to find out of itself: from where zero is, what gets out of the
//! amplifier when it should be quiet, and how much one half of the signal is stronger than the other.

use super::registers::*;
use crate::Result;
use crate::link::Link;
use crate::phy::PATIENCE;
use crate::radio::Radio;

/// What is known of the amplifier of those that have it inside.
#[derive(Clone, Copy, Default)]
pub struct Amplifier {
    offset: u32,
    /// If it does not change, it is looked at less often.
    most: u32,
    until: u32,
}

/// How strong each half of what an antenna hears is, and how alike they are.
#[derive(Clone, Copy, Default)]
struct Sum {
    first: u32,
    second: u32,
    both: i32,
}

/// What has been measured of them, and how many times.
#[derive(Clone, Copy, Default)]
pub struct Sums {
    count: u8,
    all: [Sum; 3],
}

/// The parts of the radio that are put in another way while the amplifier is looked at.
const PARTS: [u32; 7] = [
    AR9285_AN_TOP3,
    AR9285_AN_RXTXBB1,
    AR9285_AN_RF2G1,
    AR9285_AN_RF2G2,
    AR9285_AN_TOP2,
    AR9285_AN_RF2G8,
    AR9285_AN_RF2G7,
];
const USES_AMPLIFIER: u32 = 1 << 0;
const MEASURES_AMPLIFIER: u32 = 1 << 27;
const LOOKING: u32 = 0xCA03_58A0;

impl<L: Link> Radio<L> {
    /// Everything that is done after a reset. `false` if there was too much noise to finish.
    pub fn calibrate_old(&mut self) -> Result<bool, L::Error> {
        let kind = self.kind;
        let is_done = if kind.has_radio_outside() {
            self.run_old()?
        } else if kind.is_9271() {
            self.find_zero()?
        } else if kind.has_small_board() {
            self.find_zero_twice()?
        } else {
            self.find_zero_simply()?
        };
        if !is_done {
            return Ok(false);
        }
        self.look_at_amplifier(true)?;
        // If something is arriving it is left for the next time.
        self.tell_noise()?;
        self.measure_noise(true)?;
        self.known.is_even = false;
        self.begin_samples_old()?;
        Ok(true)
    }

    fn run_old(&mut self) -> Result<bool, L::Error> {
        let link = &mut self.link;
        link.set(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_CAL)?;
        link.settles(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_CAL, 0, PATIENCE)
    }

    /// The AR9280 and the AR9287.
    fn find_zero_simply(&mut self) -> Result<bool, L::Error> {
        let has_converter = self.kind.model == crate::Model::Ar9280;
        let link = &mut self.link;
        if has_converter {
            link.clear(AR_PHY_ADC_CTL, AR_PHY_ADC_CTL_OFF_PWDADC)?;
        }
        link.set(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_FLTR_CAL)?;
        let is_done = self.run_old()?;
        let link = &mut self.link;
        if is_done && has_converter {
            link.set(AR_PHY_ADC_CTL, AR_PHY_ADC_CTL_OFF_PWDADC)?;
        }
        if is_done {
            link.clear(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_FLTR_CAL)?;
        }
        Ok(is_done)
    }

    /// First what gets out of the carrier, and then the filters.
    fn find_zero(&mut self) -> Result<bool, L::Error> {
        let link = &mut self.link;
        link.set(AR_PHY_CL_CAL_CTL, AR_PHY_CL_CAL_ENABLE)?;
        link.set(AR_PHY_CL_CAL_CTL, AR_PHY_PARALLEL_CAL_ENABLE)?;
        link.set(AR_PHY_TURBO, AR_PHY_FC_DYN2040_EN)?;
        link.clear(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_FLTR_CAL)?;
        link.clear(AR_PHY_TPCRG1, AR_PHY_TPCRG1_PD_CAL_ENABLE)?;
        if !self.run_old()? {
            return Ok(false);
        }
        let link = &mut self.link;
        link.clear(AR_PHY_TURBO, AR_PHY_FC_DYN2040_EN)?;
        link.clear(AR_PHY_CL_CAL_CTL, AR_PHY_PARALLEL_CAL_ENABLE)?;
        link.clear(AR_PHY_CL_CAL_CTL, AR_PHY_CL_CAL_ENABLE)?;

        link.clear(AR_PHY_ADC_CTL, AR_PHY_ADC_CTL_OFF_PWDADC)?;
        link.set(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_FLTR_CAL)?;
        link.set(AR_PHY_TPCRG1, AR_PHY_TPCRG1_PD_CAL_ENABLE)?;
        if !self.run_old()? {
            return Ok(false);
        }
        let link = &mut self.link;
        link.set(AR_PHY_ADC_CTL, AR_PHY_ADC_CTL_OFF_PWDADC)?;
        link.clear(AR_PHY_CL_CAL_CTL, AR_PHY_CL_CAL_ENABLE)?;
        link.clear(AR9002_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_FLTR_CAL)?;
        Ok(true)
    }

    /// In the AR9285 what gets out may not be found the first time: then it is done again with more current.
    fn find_zero_twice(&mut self) -> Result<bool, L::Error> {
        const ENOUGH: u32 = 1;
        const PLACES: usize = 16;
        if !self.find_zero()? {
            return Ok(false);
        }
        let link = &mut self.link;
        let last = link.get(AR_PHY_TX_PWRCTRL7, AR_PHY_TX_PWRCTRL_TX_GAIN_TAB_MAX)?;
        // Which of the places are used by the steps of amplification.
        let mut is_used = [false; PLACES];
        for register in (AR_PHY_TX_GAIN_TBL1..).step_by(4).take(last as usize + 1) {
            let place = link.get(register, AR_PHY_TX_GAIN_CLC)?;
            is_used[place as usize % PLACES] = true;
        }
        let count = is_used.into_iter().filter(|&own| own).count();
        let mut empty = 0;
        for register in (AR_PHY_CLC_TBL1..).step_by(4).take(count) {
            let found = link.read(register)?;
            empty += u32::from(found & AR_PHY_CLC_I0 == 0);
            // As the maker looks at it, without its lowest part.
            empty += u32::from((found & AR_PHY_CLC_Q0) >> 5 == 0);
        }
        if empty <= ENOUGH {
            return Ok(true);
        }
        let more = if self.kind.is_9285e() {
            AR9285_RF2G5_IC50TX_XE_SET
        } else {
            AR9285_RF2G5_IC50TX_SET
        };
        let before = self.link.read(AR9285_RF2G5)?;
        self.link
            .write(AR9285_RF2G5, before & AR9285_RF2G5_IC50TX | more)?;
        let is_done = self.find_zero()?;
        self.link.write(AR9285_RF2G5, before)?;
        Ok(is_done)
    }

    /// Finds with how much current the amplifier inside is at rest.
    pub fn look_at_amplifier(&mut self, is_first: bool) -> Result<(), L::Error> {
        const IS_LOUD: u8 = 1;
        const MOST: u32 = 8;
        let is_9271 = self.kind.is_9271();
        // Those with one outside do not use it.
        if !self.kind.has_small_board() || !is_9271 && self.board.sent_gain() == IS_LOUD {
            return Ok(());
        }
        if !is_first && self.amplifier.until > 0 {
            self.amplifier.until -= 1;
            return Ok(());
        }
        let mut before = [0; PARTS.len()];
        for (value, register) in before.iter_mut().zip(PARTS) {
            *value = self.link.read(register)?;
        }
        let third = self.link.read(AR9285_AN_RF2G3)?;
        let compensation = self.link.get(AR9285_AN_RF2G6, AR9285_AN_RF2G6_CCOMP)?;
        let link = &mut self.link;
        link.clear(AR9285_AN_RF2G6, USES_AMPLIFIER)?;
        link.set(AR_PHY_TEST2, MEASURES_AMPLIFIER)?;
        for (register, mask, value) in [
            (AR9285_AN_TOP3, AR9285_AN_TOP3_PWDDAC, 1),
            (AR9285_AN_RXTXBB1, AR9285_AN_RXTXBB1_PDRXTXBB1, 1),
            (AR9285_AN_RXTXBB1, AR9285_AN_RXTXBB1_PDV2I, 1),
            (AR9285_AN_RXTXBB1, AR9285_AN_RXTXBB1_PDDACIF, 1),
            (AR9285_AN_RF2G2, AR9285_AN_RF2G2_OFFCAL, 0),
            (AR9285_AN_RF2G7, AR9285_AN_RF2G7_PWDDB, 0),
            (AR9285_AN_RF2G1, AR9285_AN_RF2G1_ENPACAL, 0),
            (AR9285_AN_RF2G1, AR9285_AN_RF2G1_PDPADRV1, 0),
            (AR9285_AN_RF2G1, AR9285_AN_RF2G1_PDPADRV2, 0),
            (AR9285_AN_RF2G1, AR9285_AN_RF2G1_PDPAOUT, 0),
            (AR9285_AN_RF2G8, AR9285_AN_RF2G8_PADRVGN2TAB0, 7),
            (AR9285_AN_RF2G7, AR9285_AN_RF2G7_PADRVGN2TAB0, 0),
        ] {
            link.put(register, mask, value)?;
        }
        let offset = if is_9271 {
            self.search_9271()?
        } else {
            self.search_9285()?
        };
        let own = &mut self.amplifier;
        if !is_first && own.offset == offset {
            own.most = (own.most * 2).clamp(1, MOST);
            own.until = own.most;
        } else {
            *own = Amplifier {
                offset,
                most: 1,
                until: 0,
            };
        }
        let link = &mut self.link;
        link.set(AR9285_AN_RF2G6, USES_AMPLIFIER)?;
        link.clear(AR_PHY_TEST2, MEASURES_AMPLIFIER)?;
        for (value, register) in before.into_iter().zip(PARTS) {
            link.write(register, value)?;
        }
        if is_9271 {
            link.write(AR9285_AN_RF2G3, third)
        } else {
            link.put(AR9285_AN_RF2G6, AR9285_AN_RF2G6_CCOMP, compensation)
        }
    }

    /// From the largest part to the smallest, each one stays if with it there is still not too much.
    fn search_9271(&mut self) -> Result<u32, L::Error> {
        const PLACE: u32 = 20;
        let link = &mut self.link;
        link.put(AR9285_AN_RF2G3, AR9271_AN_RF2G3_CCOMP, 0xFFF)?;
        link.write(AR9285_AN_TOP2, LOOKING)?;
        link.pause(30)?;
        link.put(AR9285_AN_RF2G6, AR9271_AN_RF2G6_OFFS, 0)?;
        let mut value = link.read(AR9285_AN_RF2G6)?;
        for part in (1..=6).rev() {
            let bit = 1 << (PLACE + part);
            link.write(AR9285_AN_RF2G6, value | bit)?;
            link.pause(1)?;
            let is_kept = link.get(AR9285_AN_RF2G9, AR9285_AN_RXTXBB1_SPARE9)? != 0;
            value = if is_kept { value | bit } else { value & !bit };
            link.write(AR9285_AN_RF2G6, value)?;
        }
        Ok(value >> PLACE & 0x7F)
    }

    fn search_9285(&mut self) -> Result<u32, L::Error> {
        const PLACE: u32 = 19;
        let link = &mut self.link;
        link.put(AR9285_AN_RF2G6, AR9285_AN_RF2G6_CCOMP, 0xF)?;
        link.write(AR9285_AN_TOP2, LOOKING)?;
        link.pause(30)?;
        link.put(AR9285_AN_RF2G6, AR9285_AN_RF2G6_OFFS, 0)?;
        link.put(AR9285_AN_RF2G3, AR9285_AN_RF2G3_PDVCCOMP, 0)?;
        for part in (1..=6).rev() {
            let bit = 1 << (PLACE + part);
            link.set(AR9285_AN_RF2G6, bit)?;
            link.pause(1)?;
            let is_kept = link.get(AR9285_AN_RF2G9, AR9285_AN_RXTXBB1_SPARE9)?;
            link.put(AR9285_AN_RF2G6, bit, is_kept)?;
        }
        link.put(AR9285_AN_RF2G3, AR9285_AN_RF2G3_PDVCCOMP, 1)?;
        link.pause(1)?;
        let last = link.get(AR9285_AN_RF2G9, AR9285_AN_RXTXBB1_SPARE9)?;
        link.put(AR9285_AN_RF2G3, AR9285_AN_RF2G3_PDVCCOMP, last)?;
        let first = link.get(AR9285_AN_RF2G6, AR9285_AN_RF2G6_OFFS)?;
        Ok(first << 1 | last)
    }

    /// Begins to compare the two halves of what is heard.
    pub fn begin_samples_old(&mut self) -> Result<(), L::Error> {
        self.sums = Sums::default();
        self.measure_halves()
    }

    fn measure_halves(&mut self) -> Result<(), L::Error> {
        // The first ones do not know how to do it, and the AR9160 has to do it many times.
        if self.kind.is_5416() {
            return Ok(());
        }
        let count = if self.kind.has_radio_outside() { 2 } else { 10 };
        let link = &mut self.link;
        let register = AR_PHY_TIMING_CTRL4(0);
        link.put(register, AR_PHY_TIMING_CTRL4_IQCAL_LOG_COUNT_MAX, count)?;
        link.write(AR_PHY_CALMODE, AR_PHY_CALMODE_IQ)?;
        link.set(register, AR_PHY_TIMING_CTRL4_DO_CAL)
    }

    /// Whether it has finished, and then makes up for the difference.
    pub fn look_at_samples_old(&mut self) -> Result<bool, L::Error> {
        const MANY: u8 = 64;
        /// Of those, so many each time: what it hears changes.
        const AT_ONCE: u8 = 8;
        if self.kind.is_5416() {
            self.known.is_even = true;
            return Ok(true);
        }
        let wanted = if self.kind.has_radio_outside() {
            MANY
        } else {
            1
        };
        for _ in 0..AT_ONCE {
            if self.link.read(AR_PHY_TIMING_CTRL4(0))? & AR_PHY_TIMING_CTRL4_DO_CAL != 0 {
                return Ok(false);
            }
            for (chain, sum) in (0..).zip(&mut self.sums.all) {
                let link = &mut self.link;
                sum.first = sum.first.wrapping_add(link.read(AR_PHY_CAL_MEAS_0(chain))?);
                sum.second = sum
                    .second
                    .wrapping_add(link.read(AR_PHY_CAL_MEAS_1(chain))?);
                let both = link.read(AR_PHY_CAL_MEAS_2(chain))? as i32;
                sum.both = sum.both.wrapping_add(both);
            }
            self.sums.count += 1;
            if self.sums.count >= wanted {
                self.even_heard_old()?;
                return Ok(true);
            }
            self.measure_halves()?;
        }
        Ok(false)
    }

    fn even_heard_old(&mut self) -> Result<(), L::Error> {
        let sums = self.sums;
        let count = self.hears.count_ones() as usize;
        for (chain, sum) in (0..).zip(sums.all.iter().take(count)) {
            let Some((i, q)) = even(sum.first, sum.second, sum.both) else {
                continue;
            };
            let register = AR_PHY_TIMING_CTRL4(chain);
            let link = &mut self.link;
            link.put(register, AR_PHY_TIMING_CTRL4_IQCORR_Q_I_COFF, i)?;
            link.put(register, AR_PHY_TIMING_CTRL4_IQCORR_Q_Q_COFF, q)?;
        }
        self.link
            .set(AR_PHY_TIMING_CTRL4(0), AR_PHY_TIMING_CTRL4_IQCORR_ENABLE)?;
        self.known.is_even = true;
        Ok(())
    }
}

/// What makes the two halves the same, from how strong each one is and how alike they are.
fn even(first: u32, second: u32, both: i32) -> Option<(u32, u32)> {
    let sizes = (first / 2 + second / 2) / 128;
    let part = second / 64;
    if sizes == 0 || part == 0 {
        return None;
    }
    let i = (both.unsigned_abs() / sizes) & 0x3F;
    let i = if both < 0 { i } else { (0x40 - i) & 0x3F };
    let q = (first / part) as i32 - 64;
    Some((i, q.clamp(-16, 15) as u32 & 0x1F))
}
