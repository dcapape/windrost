//! With how much power each speed is sent in the older chips. The chip looks at how much goes out, and it is
//! given a table that says what it has to see for each power; some do not look, and are told how much
//! amplification to start from.

use super::board::Old;
use super::registers::*;
use crate::link::Link;
use crate::power::MOST;
use crate::radio::{Channel, Radio};
use crate::{Failure, Model, Result};
use alloc::vec::Vec;

const UNUSED: u8 = 0xFF;
/// How many entries the table has.
const ENTRIES: usize = 128;
/// In how many powers each amplification was measured.
const POINTS: usize = 5;
/// The steps of amplification that the AR9280 has.
pub const GAINS: usize = 22;

/// How the boards write the number of a channel.
pub fn bin(channel: Channel) -> i32 {
    let frequency = channel.frequency() as i32;
    if channel.is_five() {
        (frequency - 4800) / 5
    } else {
        frequency - 2300
    }
}

fn between(place: i32, left: i32, right: i32, first: i32, last: i32) -> i32 {
    if left == right {
        first
    } else {
        ((place - left) * last + (right - place) * first) / (right - left)
    }
}

/// Which two places of a list, which goes up, something is between. The same one twice if it is there, or
/// outside.
fn around(place: i32, list: &[i32]) -> Option<(usize, usize)> {
    let (&first, &last) = (list.first()?, list.last()?);
    let end = list.len() - 1;
    if place <= first {
        return Some((0, 0));
    }
    if place >= last {
        return Some((end, end));
    }
    let after = list.iter().position(|&own| own >= place)?;
    if list[after] == place {
        Some((after, after))
    } else {
        Some((after - 1, after))
    }
}

/// What the chip has to see for each power, and up to which one each amplification is used.
struct Curve {
    limits: [i32; 4],
    table: [u8; ENTRIES],
}

/// What was measured with an amplification.
struct Step {
    least: i32,
    most: i32,
    seen: Vec<i32>,
}

/// What was seen for each power from one to another, two by two.
fn fill(least: i32, most: i32, powers: [i32; POINTS], seen: [i32; POINTS]) -> Vec<i32> {
    (least..=most)
        .step_by(2)
        .map(|power| {
            let (left, right) = around(power, &powers).unwrap_or((0, 0));
            let (left, right) = (left.min(POINTS - 2), right.max(1));
            let value = between(power, powers[left], powers[right], seen[left], seen[right]);
            value & 0xFF
        })
        .collect()
}

impl Old {
    /// The places where it was measured.
    fn piers(&self, is_five: bool) -> Vec<i32> {
        let (first, count) = self.layout.piers[usize::from(is_five)];
        let all = (first..first + count).map(|at| self.byte(at));
        all.take_while(|&own| own != UNUSED)
            .map(i32::from)
            .collect()
    }

    /// What was measured in one of them: how much power, and what was seen, with each amplification.
    fn measured(
        &self,
        is_five: bool,
        chain: usize,
        pier: usize,
        step: usize,
    ) -> [[i32; POINTS]; 2] {
        let (first, count) = self.layout.measures[usize::from(is_five)];
        let steps = if self.has_one_chain() { 2 } else { 4 };
        let own = first + (chain * count + pier) * steps * 2 * POINTS;
        [step, steps + step]
            .map(|row| core::array::from_fn(|at| i32::from(self.byte(own + row * POINTS + at))))
    }

    fn has_one_chain(&self) -> bool {
        self.layout.chains == 1
    }

    /// In the chips that do not look at what goes out: with how much power it was measured, and with how much
    /// amplification.
    fn measured_open(&self, channel: Channel, chain: usize) -> Option<(i32, i32)> {
        /// There is place for two in each one of these.
        const EACH: usize = 40;
        const AMPLIFICATION: usize = 20;
        let is_five = channel.is_five();
        let (first, count) = self.layout.measures[usize::from(is_five)];
        let (left, right) = around(bin(channel), &self.piers(is_five))?;
        let at = |pier: usize| first + (chain * count + pier) * EACH;
        let signed = self.layout.chains == 2;
        let power = |pier: usize| {
            let own = self.byte(at(pier));
            if signed {
                i32::from(own as i8)
            } else {
                own.into()
            }
        };
        let power = if left == right {
            power(left)
        } else {
            (power(left) + power(right)) / 2
        };
        Some((power, self.byte(at(right) + AMPLIFICATION).into()))
    }

    /// How hot it was then.
    pub fn first_heat(&self) -> i32 {
        const HEAT: usize = 10;
        self.byte(self.layout.measures[0].0 + HEAT).into()
    }

    fn step(&self, channel: Channel, chain: usize, step: usize) -> Option<Step> {
        const LAST: usize = POINTS - 1;
        let is_five = channel.is_five();
        let place = bin(channel);
        let piers = self.piers(is_five);
        let (left, right) = around(place, &piers)?;
        let [low, low_seen] = self.measured(is_five, chain, left, step);
        let [high, high_seen] = self.measured(is_five, chain, right, step);
        let (least, most) = (low[0].max(high[0]), low[LAST].min(high[LAST]));
        if most <= least {
            return None;
        }
        let first = fill(least, most, low, low_seen);
        let last = fill(least, most, high, high_seen);
        let (left, right) = (piers[left], piers[right]);
        let both = first.into_iter().zip(last);
        let seen = both.map(|(first, last)| between(place, left, right, first, last));
        let seen: Vec<i32> = seen.collect();
        // With fewer than two it is not known how it goes on.
        (seen.len() >= 2).then_some(Step { least, most, seen })
    }

    fn curve(&self, channel: Channel, chain: usize, overlap: i32) -> Option<Curve> {
        let steps = 0..self.steps(channel.is_five()).len();
        let steps: Option<Vec<Step>> = steps.map(|step| self.step(channel, chain, step)).collect();
        let steps = steps?;
        let mut limits = [0; 4];
        let mut table: Vec<i32> = Vec::with_capacity(ENTRIES);
        for (at, own) in steps.iter().enumerate() {
            let limit = match steps.get(at + 1) {
                Some(next) => (own.most + next.least) / 4,
                None => own.most / 2,
            };
            limits[at] = limit.min(MOST.into());
            let start = match at {
                // The first chips start with the least that was measured.
                0 if self.has_radio_outside() => 0,
                0 => -(own.least / 2),
                _ => limits[at - 1] - own.least / 2 - overlap + 1,
            };
            let mut place = start;
            let mut add = |value: i32| {
                let has_room = table.len() < ENTRIES - 1;
                if has_room {
                    table.push(value.clamp(0, 0xFF));
                }
                has_room
            };
            let slope = (own.seen[1] - own.seen[0]).max(1);
            while place < 0 && add(own.seen[0] + place * slope) {
                place += 1;
            }
            let size = own.seen.len();
            let target = (limits[at] + overlap - own.least / 2) & 0xFF;
            let end = target.min(size as i32);
            while place < end && add(own.seen[place.max(0) as usize]) {
                place += 1;
            }
            let last = own.seen[size - 1];
            let slope = (last - own.seen[size - 2]).max(1);
            if target >= end {
                while place <= target && add(last + (place - end + 1) * slope) {
                    place += 1;
                }
            }
        }
        // Of those that are not used.
        const FAR: i32 = 58;
        let rest = if self.has_one_chain() {
            FAR
        } else {
            limits[steps.len() - 1]
        };
        limits[steps.len()..].fill(rest);
        let last = *table.last()?;
        table.resize(ENTRIES, last);
        Some(Curve {
            limits,
            table: core::array::from_fn(|at| table[at] as u8),
        })
    }

    /// What is written of some speeds, in the channels where they were measured.
    fn wanted<const N: usize>(&self, channel: Channel, (first, count): (usize, usize)) -> [u8; N] {
        let place = bin(channel);
        let rows = (0..count).map(|which| first + which * (N + 1));
        let rows: Vec<usize> = rows.take_while(|&at| self.byte(at) != UNUSED).collect();
        let bins: Vec<i32> = rows.iter().map(|&at| self.byte(at).into()).collect();
        let Some((left, right)) = around(place, &bins) else {
            return [0; N];
        };
        core::array::from_fn(|rate| {
            let own = |which: usize| i32::from(self.byte(rows[which] + 1 + rate));
            between(place, bins[left], bins[right], own(left), own(right)) as u8
        })
    }

    /// The most that the strictest country allows in a channel, for one of the ways of speaking.
    fn allowed(&self, channel: Channel, mode: u8, chains: usize) -> u8 {
        let layout = self.layout;
        let (index, count) = layout.countries;
        let (edges, places) = layout.edges;
        let place = bin(channel);
        let own = |country: usize| {
            let group = country * layout.chains + chains.clamp(1, layout.chains) - 1;
            let first = edges + group * places * 2;
            let edge = |at: usize| (self.byte(first + at * 2), self.byte(first + at * 2 + 1));
            for at in 0..places {
                let (start, limit) = edge(at);
                if start == UNUSED {
                    break;
                }
                if place == i32::from(start) {
                    return limit & 0x3F;
                }
                if at > 0 && place < i32::from(start) {
                    let (before, limit) = edge(at - 1);
                    let is_inside = i32::from(before) < place && limit >> 6 != 0;
                    return if is_inside { limit & 0x3F } else { MOST };
                }
            }
            MOST
        };
        (0..count)
            .map(|country| (country, self.byte(index + country)))
            .take_while(|&(_, which)| which != 0)
            .filter(|&(_, which)| which & 0xF == mode)
            .map(|(country, _)| own(country))
            .min()
            .unwrap_or(MOST)
    }
}

impl<L: Link> Radio<L> {
    pub fn set_power_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        let Some(old) = self.board.old.take() else {
            return Err(Failure::Model(0));
        };
        let result = self.set_power_of(&old, channel);
        self.board.old = Some(old);
        result
    }

    fn set_power_of(&mut self, old: &Old, channel: Channel) -> Result<(), L::Error> {
        const OLD: u8 = 1;
        self.set_table(old, channel)?;
        let is_five = channel.is_five();
        let band = usize::from(is_five);
        // What all of the antennas do together is what counts.
        let count = self.speaks.count_ones() as usize;
        let less = match count {
            0 | 1 => 0,
            2 => 6,
            _ => 10,
        };
        let most = self.limit.saturating_sub(less).min(MOST);
        let limit = |mode: u8| most.min(old.allowed(channel, mode, count));
        let (usual_mode, faster_mode) = if is_five { (0, 6) } else { (2, 5) };
        let usual: [u8; 4] = old.wanted(channel, old.layout.usual[band]);
        let faster: [u8; 8] = old.wanted(channel, old.layout.faster[band]);
        // Everything counts from where the table starts.
        let start = old.first_power() * 2;
        let place = |power: u8, limit: u8| {
            (i32::from(power.min(limit)) - start).clamp(0, MOST.into()) as u8
        };
        let own = limit(usual_mode);
        let [first, thirty_six, forty_eight, last] = usual.map(|power| place(power, own));
        let own = limit(faster_mode);
        let [f0, f1, f2, f3, f4, f5, f6, f7] = faster.map(|power| place(power, own));
        let link = &mut self.link;
        link.write(AR_PHY_POWER_TX_RATE1, u32::from_le_bytes([first; 4]))?;
        link.write(
            AR_PHY_POWER_TX_RATE2,
            u32::from_le_bytes([first, thirty_six, forty_eight, last]),
        )?;
        if !is_five {
            // The AR9280 goes a bit louder with them than with the others.
            let more = if self.kind.model == Model::Ar9280 && old.is_open() {
                2
            } else {
                0
            };
            let own = limit(OLD);
            let slow: [u8; 4] = old.wanted(channel, old.layout.slow);
            let [one, two, five, eleven] = slow.map(|power| place(power, own).saturating_sub(more));
            link.write(
                AR_PHY_POWER_TX_RATE3,
                u32::from_le_bytes([one, first, two, two]),
            )?;
            link.write(
                AR_PHY_POWER_TX_RATE4,
                u32::from_le_bytes([five, five, eleven, eleven]),
            )?;
        }
        link.write(AR_PHY_POWER_TX_RATE5, u32::from_le_bytes([f0, f1, f2, f3]))?;
        link.write(AR_PHY_POWER_TX_RATE6, u32::from_le_bytes([f4, f5, f6, f7]))?;
        if self.kind.has_whole_board() {
            let (two, three) = old.less(is_five);
            let value = (three & 0x3F) << 6 | two & 0x3F;
            self.link.write(AR_PHY_POWER_TX_SUB, value)?;
        }
        self.link.write(AR_PHY_POWER_TX_RATE_MAX, MOST.into())
    }

    fn set_table(&mut self, old: &Old, channel: Channel) -> Result<(), L::Error> {
        const OVERLAP: u32 = AR_PHY_TPCRG5_PD_GAIN_OVERLAP;
        let is_five = channel.is_five();
        let steps = old.steps(is_five);
        let step = |at: usize| steps.get(at).copied().unwrap_or(0);
        let overlap = match old.overlap(is_five) {
            Some(own) => own,
            None => self.link.get(AR_PHY_TPCRG5, OVERLAP)?,
        };
        let is_small = self.kind.has_small_board();
        let link = &mut self.link;
        let count = (steps.len() as u32).wrapping_sub(1) & 3;
        link.put(AR_PHY_TPCRG1, AR_PHY_TPCRG1_NUM_PD_GAIN, count)?;
        link.put(AR_PHY_TPCRG1, AR_PHY_TPCRG1_PD_GAIN_1, step(0))?;
        link.put(AR_PHY_TPCRG1, AR_PHY_TPCRG1_PD_GAIN_2, step(1))?;
        let third = if is_small { 0 } else { step(2) };
        link.put(AR_PHY_TPCRG1, AR_PHY_TPCRG1_PD_GAIN_3, third)?;
        for chain in Self::chains(self.speaks) {
            if old.is_open() {
                self.set_open(old, channel, chain)?;
                continue;
            }
            let curve = old.curve(channel, chain as usize, overlap as i32);
            let mut curve = curve.ok_or(Failure::Model(4))?;
            // How far the table starts from where it usually does.
            if self.kind.model == Model::Ar9280 {
                let away = (old.first_power() + 5) * 2;
                for limit in curve.limits.iter_mut().take(steps.len()) {
                    let most = i32::from(MOST) - overlap as i32;
                    *limit = (*limit - away).min(most);
                }
                shift(&mut curve.table, away);
            }
            self.write_curve(chain, overlap, &curve)?;
        }
        Ok(())
    }

    fn write_curve(&mut self, chain: u32, overlap: u32, curve: &Curve) -> Result<(), L::Error> {
        const TABLE: u32 = AR_PHY(672);
        const PLACES: [u32; 4] = [
            AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_1,
            AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_2,
            AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_3,
            AR_PHY_TPCRG5_PD_GAIN_BOUNDARY_4,
        ];
        let far = self.far(chain);
        let limits = PLACES.into_iter().zip(curve.limits);
        let value = limits.fold(overlap & 0xF, |all, (mask, limit)| {
            all | (limit as u32) << mask.trailing_zeros() & mask
        });
        self.link.write(AR_PHY_TPCRG5 + far, value)?;
        for (register, own) in (TABLE + far..)
            .step_by(4)
            .zip(curve.table.as_chunks::<4>().0)
        {
            self.link.write(register, u32::from_le_bytes(*own))?;
        }
        Ok(())
    }

    /// Those that do not look at what goes out.
    fn set_open(&mut self, old: &Old, channel: Channel, chain: u32) -> Result<(), L::Error> {
        const ALWAYS: u32 = 3;
        let measured = old.measured_open(channel, chain as usize);
        let (power, gain) = measured.ok_or(Failure::Model(4))?;
        let link = &mut self.link;
        for register in [AR_PHY_TX_PWRCTRL6_0, AR_PHY_TX_PWRCTRL6_1] {
            link.put(register, AR_PHY_TX_PWRCTRL_ERR_EST_MODE, ALWAYS)?;
        }
        if self.kind.model == Model::Ar9287 {
            const REFERENCE: u32 = 0x00FF_0000;
            let register = AR_PHY_CH0_TX_PWRCTRL11 + chain * CHAIN;
            return link.put(register, REFERENCE, power as u32 & 0xFF);
        }
        let first = self.gains.iter().position(|&own| gain <= i32::from(own));
        let first = first.unwrap_or(GAINS - 1) as u32;
        link.put(AR_PHY_TX_PWRCTRL7, AR_PHY_TX_PWRCTRL_INIT_TX_GAIN, first)?;
        let start = (power / 2) as usize;
        let mut table = core::array::from_fn(|at| if at < start { 0 } else { 0xFF });
        shift(&mut table, (old.first_power() + 5) * 2);
        let curve = Curve {
            limits: [0x38; 4],
            table,
        };
        self.write_curve(chain, 6, &curve)
    }

    /// Before the power is set, in those that do not look at it: what makes up for the heat.
    pub fn open_loop(&mut self) -> Result<(), L::Error> {
        const BY_HEAT: u32 = 2;
        self.heat = 0;
        if !self.board.old.as_ref().is_some_and(Old::is_open) {
            return Ok(());
        }
        if self.kind.model == Model::Ar9287 {
            self.link
                .set(AR_PHY_TX_PWRCTRL9, AR_PHY_TX_PWRCTRL9_RES_DC_REMOVAL)?;
            self.put_slow(AR9287_AN_TXPC0, AR9287_AN_TXPC0_TXPCMODE, BY_HEAT)?;
            return self.link.pause(100);
        }
        for (register, gain) in (AR_PHY_TX_GAIN_TBL1..).step_by(4).zip(&mut self.gains) {
            *gain = self.link.get(register, AR_PHY_TX_GAIN)? as u8;
        }
        Ok(())
    }

    /// Now and then: as it gets hot, the same amplification gives less power.
    pub fn follow_heat(&mut self) -> Result<(), L::Error> {
        let Some(old) = self.board.old.as_ref().filter(|own| own.is_open()) else {
            return Ok(());
        };
        let first = old.first_heat();
        let (slope, is_loud) = (old.heat_slope(), old.is_loud_in_five());
        // In 5 GHz the AR9280 has nothing to compare it with.
        if self.kind.model == Model::Ar9280 && self.channel.is_five() {
            return Ok(());
        }
        let link = &mut self.link;
        let now = link.get(AR_PHY_TX_PWRCTRL4, AR_PHY_TX_PWRCTRL_PD_AVG_OUT)? as i32;
        // Zero if nothing has gone out yet.
        if first == 0 || now == 0 {
            return Ok(());
        }
        if self.kind.model == Model::Ar9287 {
            let more = if slope == 0 {
                0
            } else {
                (now - first) * 4 / slope
            };
            for register in [AR_PHY_CH0_TX_PWRCTRL11, AR_PHY_CH1_TX_PWRCTRL11] {
                link.put(register, AR_PHY_TX_PWRCTRL_OLPC_TEMP_COMP, more as u32)?;
            }
            return Ok(());
        }
        let more = if is_loud {
            (now - first + 4) / 8
        } else {
            (now - first + 5) / 10
        };
        if more == self.heat {
            return Ok(());
        }
        self.heat = more;
        let all = (AR_PHY_TX_GAIN_TBL1..).step_by(4).zip(self.gains);
        for (register, gain) in all.skip(1) {
            let value = (i32::from(gain) - more).max(0) as u32;
            self.link.put(register, AR_PHY_TX_GAIN, value)?;
        }
        Ok(())
    }
}

/// Moves the table so that it starts somewhere else. What is left empty has the first one of those that
/// were moved from there.
fn shift(table: &mut [u8; ENTRIES], away: i32) {
    let Ok(away) = usize::try_from(away) else {
        return;
    };
    if away == 0 || away >= ENTRIES {
        return;
    }
    table.copy_within(away.., 0);
    let rest = table[ENTRIES - away];
    table[ENTRIES - away..].fill(rest);
}
