//! What the radio has to find out of itself each time, because it changes with the heat and is not the
//! same in two of them: from where zero is, how much one half of the signal is stronger than the other,
//! and what gets out when it should be quiet.

use crate::Result;
use crate::link::Link;
use crate::phy::PATIENCE;
use crate::radio::{Channel, Radio};
use crate::registers::*;

/// How many strengths it tries at most.
const STEPS: usize = 8;

/// How much the signal is delayed when it compares its halves.
const DELAY: u32 = 32;

/// The sums of the difference between the two halves of what is heard, for each antenna.
#[derive(Default)]
pub struct Samples {
    first: [u32; 3],
    second: [u32; 3],
    both: [i32; 3],
}

/// Where the strongest that it bears is, in the register of the way that comes in of each antenna.
pub fn peak(channel: Channel) -> u32 {
    if channel.is_five() {
        AR_PHY_65NM_RXRF_AGC_AGC5G_CALDAC_OVR
    } else {
        AR_PHY_65NM_RXRF_AGC_AGC2G_CALDAC_OVR
    }
}

impl<L: Link> Radio<L> {
    /// Everything that is done after a reset. `false` if there was too much noise to finish.
    pub fn calibrate(&mut self, channel: Channel) -> Result<bool, L::Error> {
        const ALL: u32 = AR_PHY_AGC_CONTROL_OFFSET_CAL
            | AR_PHY_AGC_CONTROL_FLTR_CAL
            | AR_PHY_AGC_CONTROL_PKDET_CAL;
        self.set_chains(self.hears, self.speaks)?;
        let retains = self.retains();
        let is_new = retains && !self.restore_kept(channel)?;
        let mut skipped = None;
        if is_new {
            self.open_kept()?;
            self.choose_kept(0)?;
            self.empty_kept()?;
        } else if retains {
            // It has just been given back: only the rest is found out.
            let before = self.link.read(AR_PHY_AGC_CONTROL)?;
            self.link.write(AR_PHY_AGC_CONTROL, before & !ALL)?;
            skipped = Some(before);
        }

        let kind = self.kind;
        if kind.is_9300() {
            return self.calibrate_first(channel);
        }
        let link = &mut self.link;
        // What gets out when it should be quiet, in those that know how to look for it.
        let has_leak = link.read(AR_PHY_CL_CAL_CTL)? & AR_PHY_CL_CAL_ENABLE != 0;
        let evens = AR_PHY_TX_IQCAL_CONTROL_0(kind);
        let does_even =
            kind.is_9485() || link.read(evens)? & AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL != 0;
        if does_even {
            link.put(
                AR_PHY_TX_IQCAL_CONTROL_1(kind),
                AR_PHY_TX_IQCAL_CONTROL_1_IQCORR_I_Q_COFF_DELPT,
                DELAY,
            )?;
            link.set(evens, AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL)?;
        }

        // The antenna may be of Bluetooth in this moment.
        let asks = self.has_mci() && !channel.is_five();
        let is_reusable = if asks { self.ask_for_quiet()? } else { true };
        let link = &mut self.link;
        let mut delay = 0;
        if has_leak {
            delay = link.read(AR_PHY_RX_DELAY)?;
            link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_DIS)?;
            link.pause(5)?;
            link.write(AR_PHY_RX_DELAY, AR_PHY_RX_DELAY_DELAY)?;
            link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_EN)?;
        }
        link.set(AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_CAL)?;
        let is_done = link.settles(AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_CAL, 0, PATIENCE)?;
        if !retains || is_new {
            self.find_peaks(channel)?;
        }
        let link = &mut self.link;
        if has_leak {
            link.write(AR_PHY_RX_DELAY, delay)?;
            link.pause(5)?;
        }
        if asks {
            self.end_quiet()?;
        }
        if let Some(before) = skipped {
            self.link.write(AR_PHY_AGC_CONTROL, before)?;
        }
        if !is_done {
            if is_new {
                self.close_kept()?;
            }
            return Ok(false);
        }
        if does_even {
            self.even_sent()?;
        }
        if is_new {
            if is_reusable {
                if self.take_radio()? {
                    self.save_kept()?;
                    if self.known.kept.peaks.is_some() {
                        self.load_kept()?;
                    }
                }
                self.give_radio_back()?;
            }
            self.close_kept()?;
        }
        self.end_calibration()
    }

    fn end_calibration(&mut self) -> Result<bool, L::Error> {
        self.set_chains(self.hears, self.speaks)?;
        self.known.is_even = false;
        self.begin_samples()?;
        Ok(true)
    }

    /// The AR9300 and the AR9580 find out one thing after another.
    fn calibrate_first(&mut self, channel: Channel) -> Result<bool, L::Error> {
        let kind = self.kind;
        let link = &mut self.link;
        if link.read(AR_PHY_CL_CAL_CTL)? & AR_PHY_CL_CAL_ENABLE != 0 {
            link.set(AR_PHY_CL_CAL_CTL, AR_PHY_CL_CAL_ENABLE)?;
        }
        link.put(
            AR_PHY_TX_IQCAL_CONTROL_1(kind),
            AR_PHY_TX_IQCAL_CONTROL_1_IQCORR_I_Q_COFF_DELPT,
            DELAY,
        )?;
        if link.get(AR_PHY_TX_FORCED_GAIN, AR_PHY_TXGAIN_FORCE)? != 0 {
            link.put(AR_PHY_TX_FORCED_GAIN, AR_PHY_TXGAIN_FORCE, 0)?;
        }
        let begins = AR_PHY_TX_IQCAL_START(kind);
        link.set(begins, AR_PHY_TX_IQCAL_START_DO_CAL)?;
        let does_even = link.settles(begins, AR_PHY_TX_IQCAL_START_DO_CAL, 0, PATIENCE)?;
        link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_DIS)?;
        link.pause(5)?;
        link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_EN)?;
        self.find_peaks(channel)?;
        let link = &mut self.link;
        link.set(AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_CAL)?;
        if !link.settles(AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_CAL, 0, PATIENCE)? {
            return Ok(false);
        }
        if does_even {
            self.even_sent()?;
        }
        self.end_calibration()
    }

    /// The strongest that each antenna bears, looking for it by halves.
    fn find_peaks(&mut self, channel: Channel) -> Result<(), L::Error> {
        let is_five = channel.is_five();
        for chain in Self::chains(self.hears) {
            let link = &mut self.link;
            let gains = AR_PHY_65NM_RXRF_GAINSTAGES(chain);
            let turns = AR_PHY_65NM_RXTX2(chain);
            let agc = AR_PHY_65NM_RXRF_AGC(chain);
            link.put(gains, AR_PHY_65NM_RXRF_GAINSTAGES_RX_OVERRIDE, 1)?;
            link.put(gains, AR_PHY_65NM_RXRF_GAINSTAGES_LNAON_CALDC, 0)?;
            let (gain, base) = if is_five {
                (
                    AR_PHY_65NM_RXRF_GAINSTAGES_LNA5G_GAIN_OVR,
                    AR_PHY_65NM_RXRF_AGC_AGC5G_DBDAC_OVR,
                )
            } else {
                (
                    AR_PHY_65NM_RXRF_GAINSTAGES_LNA2G_GAIN_OVR,
                    AR_PHY_65NM_RXRF_AGC_AGC2G_DBDAC_OVR,
                )
            };
            if !self.kind.is_9300() {
                link.put(gains, gain, 0)?;
            }
            link.put(turns, AR_PHY_65NM_RXTX2_RXON_OVR, 1)?;
            link.put(turns, AR_PHY_65NM_RXTX2_RXON, 0)?;
            link.put(agc, AR_PHY_65NM_RXRF_AGC_AGC_OVERRIDE, 1)?;
            link.put(agc, AR_PHY_65NM_RXRF_AGC_AGC_ON_OVR, 1)?;
            link.put(agc, AR_PHY_65NM_RXRF_AGC_AGC_CAL_OVR, 1)?;
            link.put(agc, base, 0)?;
            let mut found = 0;
            for bit in (0..6).rev() {
                link.put(agc, peak(channel), found | 1 << bit)?;
                link.pause(100)?;
                if link.get(agc, AR_PHY_65NM_RXRF_AGC_AGC_OUT)? == 0 {
                    found |= 1 << bit;
                }
            }
            link.put(agc, peak(channel), found)?;
            link.put(gains, AR_PHY_65NM_RXRF_GAINSTAGES_RX_OVERRIDE, 0)?;
            link.put(turns, AR_PHY_65NM_RXTX2_RXON_OVR, 0)?;
            link.put(agc, AR_PHY_65NM_RXRF_AGC_AGC_CAL_OVR, 0)?;
        }
        if self.retains() {
            let mut peaks = [0; 2];
            for (chain, value) in (0..).zip(&mut peaks) {
                *value = self.link.get(AR_PHY_65NM_RXRF_AGC(chain), peak(channel))?;
            }
            self.known.kept.peaks = Some(peaks);
        }
        Ok(())
    }

    /// Makes the two halves of what is sent the same, from what the chip has measured. If something does
    /// not add up, it stays as it was.
    fn even_sent(&mut self) -> Result<(), L::Error> {
        const MAGNITUDE: i32 = 11;
        const PHASE: i32 = 10;
        const READS: u32 = AR_PHY_CHAN_INFO_TAB_S2_READ;
        let kind = self.kind;
        let link = &mut self.link;
        let mut found = [[(0, 0); STEPS]; 3];
        let steps = link.get(AR_PHY_TX_IQCAL_STATUS(kind, 0), AR_PHY_CALIBRATED_GAINS_0)?;
        let steps = (steps as usize).min(STEPS);
        for chain in Self::chains(self.speaks) {
            let own = &mut found[chain as usize];
            for (step, one) in own.iter_mut().enumerate().take(steps) {
                let status = link.read(AR_PHY_TX_IQCAL_STATUS(kind, chain))?;
                if status & AR_PHY_TX_IQCAL_STATUS_FAILED != 0 {
                    return Ok(());
                }
                let mut measured = [0; 6];
                for (at, pair) in (0..).zip(measured.as_chunks_mut::<2>().0) {
                    let register = AR_PHY_CHAN_INFO_TAB(chain) + 4 * (3 * step as u32 + at);
                    link.put(AR_PHY_CHAN_INFO_MEMORY, READS, 0)?;
                    pair[0] = link.read(register)?;
                    link.put(AR_PHY_CHAN_INFO_MEMORY, READS, 1)?;
                    pair[1] = link.read(register)? & 0xFFFF;
                }
                let Some(pair) = difference(&measured) else {
                    return Ok(());
                };
                *one = pair;
            }
        }
        for chain in Self::chains(self.speaks) {
            let own = &mut found[chain as usize][..steps];
            if steps > 1 {
                let mut magnitudes = [0; STEPS];
                let mut phases = [0; STEPS];
                for (at, &(magnitude, phase)) in own.iter().enumerate() {
                    (magnitudes[at], phases[at]) = (magnitude, phase);
                }
                leave_out_strange(&mut magnitudes[..steps], MAGNITUDE);
                leave_out_strange(&mut phases[..steps], PHASE);
                for (at, pair) in own.iter_mut().enumerate() {
                    *pair = (magnitudes[at], phases[at]);
                }
            }
            for (step, &(magnitude, phase)) in (0..).zip(own.iter()) {
                let value = (phase & 0x7F | (magnitude & 0x7F) << 7) as u32;
                let half = if step % 2 == 0 {
                    AR_PHY_TX_IQCAL_CORR_COEFF_00_COEFF_TABLE
                } else {
                    AR_PHY_TX_IQCAL_CORR_COEFF_01_COEFF_TABLE
                };
                let register = AR_PHY_TX_IQCAL_CORR_COEFF(kind, chain, step / 2);
                link.put(register, half, value)?;
            }
        }
        link.put(
            AR_PHY_TX_IQCAL_CONTROL_3,
            AR_PHY_TX_IQCAL_CONTROL_3_IQCORR_EN,
            1,
        )?;
        link.put(
            AR_PHY_RX_IQCAL_CORR_B0,
            AR_PHY_RX_IQCAL_CORR_B0_LOOPBACK_IQCORR_EN,
            1,
        )
    }

    /// Begins to measure the two halves of what is heard. It goes on by itself while things arrive.
    pub fn begin_samples(&mut self) -> Result<(), L::Error> {
        const COUNT: u32 = 10;
        if self.kind.is_old() {
            return self.begin_samples_old();
        }
        self.samples = Samples::default();
        let link = &mut self.link;
        link.put(AR_PHY_TIMING4, AR_PHY_TIMING4_IQCAL_LOG_COUNT_MAX, COUNT)?;
        link.write(AR_PHY_CALMODE, AR_PHY_CALMODE_IQ)?;
        link.set(AR_PHY_TIMING4, AR_PHY_TIMING4_DO_CAL)
    }

    /// Whether it has finished with that.
    pub fn look_at_samples(&mut self) -> Result<bool, L::Error> {
        if self.known.is_even {
            return Ok(true);
        }
        if self.kind.is_old() {
            return self.look_at_samples_old();
        }
        if self.link.read(AR_PHY_TIMING4)? & AR_PHY_TIMING4_DO_CAL != 0 {
            return Ok(false);
        }
        for chain in Self::chains(self.speaks) {
            let at = chain as usize;
            let link = &mut self.link;
            let own = &mut self.samples;
            own.first[at] = link.read(AR_PHY_CAL_MEAS(chain, 0))?;
            own.second[at] = link.read(AR_PHY_CAL_MEAS(chain, 1))?;
            own.both[at] = link.read(AR_PHY_CAL_MEAS(chain, 2))? as i32;
        }
        self.even_heard()?;
        self.known.is_even = true;
        Ok(true)
    }

    fn even_heard(&mut self) -> Result<(), L::Error> {
        const MOST: i32 = 63;
        for chain in 0..self.hears.count_ones() {
            let at = chain as usize;
            let (first, second) = (self.samples.first[at], self.samples.second[at]);
            let both = self.samples.both[at];
            let first_part = (first / 2 + second / 2) / 256;
            let second_part = second / 64;
            if first_part == 0 || second_part == 0 {
                continue;
            }
            let size = (both.unsigned_abs() / first_part).min(MOST as u32) as i32;
            let cross = if both < 0 { size } else { -size };
            let own = (first / second_part) as i32 - 64;
            let own = own.clamp(-MOST, MOST);
            // In the AR9565 so much means that it has been measured badly.
            if self.kind.is_9565() && (cross.abs() == MOST || own.abs() == MOST) {
                return Ok(());
            }
            let register = AR_PHY_RX_IQCAL_CORR(chain);
            let link = &mut self.link;
            link.put(
                register,
                AR_PHY_RX_IQCAL_CORR_IQCORR_Q_I_COFF,
                cross as u32 & 0x7F,
            )?;
            link.put(
                register,
                AR_PHY_RX_IQCAL_CORR_IQCORR_Q_Q_COFF,
                own as u32 & 0x7F,
            )?;
        }
        self.link
            .set(AR_PHY_RX_IQCAL_CORR_B0, AR_PHY_RX_IQCAL_CORR_IQCORR_ENABLE)
    }
}

/// What is missing in one half of the signal, in how strong it is and in when it goes, from what comes back
/// when the chip speaks to itself in two ways, each one with and without a delay.
fn difference(measured: &[u32; 6]) -> Option<(i32, i32)> {
    const ONE: i64 = 1 << 15;
    let signed = |value: u32| {
        let value = (value & 0xFFF) as i64;
        if value > 0x800 { value - 0x1000 } else { value }
    };
    let joined = |low: u32, high: u32| low >> 24 | (high & 0xF) << 8;
    let [a, b, c, d, e, f] = *measured;
    // Of each measure: the difference, the sum, and how much one is in the other.
    let all = [
        (signed(a), signed(a >> 12), signed(joined(a, b))),
        (signed(b >> 4), (c & 0xFFF) as i64, signed(c >> 12)),
        (signed(joined(c, d)), signed(d >> 4), signed(e)),
        (signed(e >> 12), signed(joined(e, f)), signed(f >> 4)),
    ];
    if !(1024..=2047).contains(&all[0].1) {
        return None;
    }
    let mut parts = [(0, 0); 4];
    for (part, (less, sum, cross)) in parts.iter_mut().zip(all) {
        if sum <= 0 || sum <= less || sum <= cross {
            return None;
        }
        *part = (less * ONE / sum, cross * ONE / sum);
    }
    let [
        (mag_a, phs_a),
        (mag_a1, phs_a1),
        (mag_b, phs_b),
        (mag_b1, phs_b1),
    ] = parts;
    let unit = |sin: i64, cos: i64| {
        let (sin, cos) = (sin * 256 / 32, cos * 256 / 32);
        let (most, least) = (sin.abs().max(cos.abs()), sin.abs().min(cos.abs()));
        let size = most - most / 32 + least / 8 + least / 4;
        (size != 0).then(|| (sin * ONE / size, cos * ONE / size))
    };
    let (sin_1, cos_1) = unit(mag_a - mag_a1, phs_a1 - phs_a)?;
    let (sin_2, cos_2) = unit(mag_b - mag_b1, phs_b1 - phs_b)?;

    let (f1, f3) = (cos_1 - cos_2, sin_1 - sin_2);
    let f2 = ((f1 >> 3) * (f1 >> 3) + (f3 >> 3) * (f3 >> 3)) >> 9;
    if f2 == 0 {
        return None;
    }
    let mag = (f1 * (mag_a - mag_b) + f3 * (phs_a - phs_b)) / f2;
    let phs = (f3 * (mag_b - mag_a) + f1 * (phs_a - phs_b)) / f2;
    // The other half of the sum is what comes in, which has to be possible too.
    let heard = mag_a - (cos_1 * mag + sin_1 * phs) / ONE;
    if mag == ONE || heard == -ONE {
        return None;
    }
    let magnitude = mag * ONE / (ONE - mag) * 128 / ONE;
    let phase = -phs * 256 / ONE;
    Some((magnitude.clamp(-63, 63) as i32, phase.clamp(-63, 63) as i32))
}

/// If one is very far from the others, it is changed for what they are more or less.
fn leave_out_strange(values: &mut [i32], most: i32) {
    let (mut highest, mut highest_at) = (-64_i32, 0);
    let (mut lowest, mut lowest_at) = (63_i32, 0);
    for (at, &value) in values.iter().enumerate() {
        if value > highest {
            (highest, highest_at) = (value, at);
        } else if value < lowest {
            (lowest, lowest_at) = (value, at);
        }
    }
    let far = highest.abs().max(lowest.abs());
    let near = values.iter().filter(|value| value.abs() < far);
    let count = near.clone().count() as i32;
    let middle = if count > 0 {
        near.sum::<i32>() / count
    } else {
        values.last().copied().unwrap_or(0)
    };
    if (highest - lowest).abs() > most {
        let is_high = (highest - middle).abs() > (lowest - middle).abs();
        values[if is_high { highest_at } else { lowest_at }] = middle;
    }
}
