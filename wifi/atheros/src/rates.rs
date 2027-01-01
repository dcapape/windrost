//! With which speed each frame is sent. The chip says how many times it had to try, and from that it is
//! known how many arrive with each speed: the one with which the most gets through in the end is used, and
//! now and then another one is tried, in case things have changed.

use crate::air;
use crate::link::{Outcome, WAYS, Way};
use alloc::vec::Vec;

/// The chance of arriving, when it always does.
const ALWAYS: u32 = 1 << 12;

struct Speed {
    rate: u8,
    has_short_pause: bool,
    /// How long an usual frame takes, with its answer.
    lasts: u32,
    /// Since the last time that it was looked at.
    tried: u32,
    arrived: u32,
    /// How many arrive. `None` if it has never been tried.
    chance: Option<u32>,
}

impl Speed {
    fn gives(&self) -> u32 {
        /// With less than this, it is as if nothing arrived.
        const LEAST: u32 = ALWAYS / 10;
        match self.chance.unwrap_or(0) {
            chance if chance < LEAST => 0,
            chance => chance * 1000 / self.lasts,
        }
    }

    /// The most that it could give.
    fn could_give(&self) -> u32 {
        ALWAYS * 1000 / self.lasts
    }
}

/// From the slowest to the fastest.
pub struct Rates {
    all: Vec<Speed>,
    best: usize,
    second: usize,
    surest: usize,
    /// How many frames until it tries another one, and which was the last one.
    until: u32,
    tried: usize,
    /// When it was last looked at.
    looked: u64,
}

const IS_USUAL: u8 = 0;
const IS_TRIAL: u8 = 1;
const IS_ROW: u8 = 2;
const NONE: u8 = u8::MAX;
/// The tag of what is not counted.
pub const UNCOUNTED: u32 = u32::MAX;

/// Whether a tag is one of those that are given here.
pub fn is_known(tag: u32) -> bool {
    tag.to_le_bytes()[3] <= IS_TRIAL
}

impl Rates {
    /// `speeds` are those that the chip and the network have in common, with whether they have the short
    /// pause. There is always one at least: the slowest one.
    pub fn new(speeds: impl IntoIterator<Item = (u8, bool)>, slowest: u8) -> Self {
        const USUAL: usize = 1200;
        const ANSWER: u32 = 60;
        let mut all: Vec<Speed> = speeds
            .into_iter()
            .chain([(slowest, false)])
            .map(|(rate, has_short_pause)| Speed {
                rate,
                has_short_pause,
                lasts: air::lasts(rate, USUAL, has_short_pause) + ANSWER,
                tried: 0,
                arrived: 0,
                chance: None,
            })
            .collect();
        all.sort_unstable_by_key(|speed| (core::cmp::Reverse(speed.lasts), speed.rate));
        all.dedup_by_key(|speed| speed.rate);
        // They go in eight bits.
        all.truncate(usize::from(NONE));
        Self {
            all,
            best: 0,
            second: 0,
            surest: 0,
            until: 1,
            tried: 0,
            looked: 0,
        }
    }

    /// Another one that is worth trying: it could give more than the best one.
    fn another(&mut self) -> Option<usize> {
        /// It is tried often while nothing is known of some of them.
        const SOON: u32 = 2;
        const LATER: u32 = 16;
        if self.until > 0 {
            self.until -= 1;
            return None;
        }
        let count = self.all.len();
        let best = self.all[self.best].gives();
        let order = (1..=count).map(|more| (self.tried + more) % count);
        let mut worth = order.filter(|&at| at != self.best && self.all[at].could_give() > best);
        let found = worth.next();
        let is_new = |speed: &Speed| speed.chance.is_none() && speed.could_give() > best;
        let is_new = self.all.iter().any(is_new);
        self.until = if is_new { SOON } else { LATER };
        self.tried = found.unwrap_or(self.tried);
        found
    }

    /// The ways of sending the next ones in a row, with their tag, and whether it can be more than one: those
    /// of before cannot, and what is a trial goes alone.
    pub fn choose_row(&mut self) -> ([Way; WAYS], u32, bool) {
        let other = self.another();
        let is_faster = |own: usize| air::is_faster(self.all[own].rate);
        if other.is_some() || !is_faster(self.best) {
            let (ways, tag) = self.choose_with(other);
            return (ways, tag, false);
        }
        let faster = |own: usize| if is_faster(own) { own } else { self.best };
        // The slowest one is not there: everything would have to fit in its time.
        let picked = [self.best, faster(self.second), faster(self.surest)];
        let mut ways = [Way::default(); WAYS];
        let mut tag = [0, 0, 0, IS_ROW];
        for (at, own) in picked.into_iter().enumerate() {
            ways[at] = self.way(own, Self::times(IS_ROW)[at]);
            tag[at] = own as u8;
        }
        (ways, u32::from_le_bytes(tag), true)
    }

    fn way(&self, own: usize, times: u8) -> Way {
        let speed = &self.all[own];
        Way {
            rate: speed.rate,
            times,
            has_short_pause: speed.has_short_pause,
            ..Way::default()
        }
    }

    /// The ways of sending the next frame, and what has to be given back with what happens to it.
    pub fn choose(&mut self) -> ([Way; WAYS], u32) {
        let other = self.another();
        self.choose_with(other)
    }

    fn choose_with(&self, other: Option<usize>) -> ([Way; WAYS], u32) {
        let picked = match other {
            Some(other) => [other, self.best, self.surest, 0],
            None => [self.best, self.second, self.surest, 0],
        };
        let mut ways = [Way::default(); WAYS];
        // The last one is always the slowest: in its place it says what it is.
        let what = if other.is_some() { IS_TRIAL } else { IS_USUAL };
        let mut tag = [0, 0, 0, what];
        let times = Self::times(what);
        for (at, own) in picked.into_iter().enumerate() {
            ways[at] = self.way(own, times[at]);
            if at < WAYS - 1 {
                tag[at] = own as u8;
            }
        }
        (ways, u32::from_le_bytes(tag))
    }

    fn times(what: u8) -> [u8; WAYS] {
        match what {
            IS_ROW => [2, 2, 3, 0],
            IS_TRIAL => [1, 2, 3, 4],
            _ => [3, 2, 3, 4],
        }
    }

    pub fn learn(&mut self, outcome: &Outcome) {
        self.learn_row(outcome, 1, outcome.is_sent.into());
    }

    /// The same of several that went together, and how many of them arrived.
    pub fn learn_row(&mut self, outcome: &Outcome, count: u32, arrived: u32) {
        if outcome.tag == UNCOUNTED {
            return;
        }
        let [first, second, third, what] = outcome.tag.to_le_bytes();
        let times = Self::times(what);
        for (at, own) in [first, second, third, 0]
            .into_iter()
            .enumerate()
            .take(outcome.way + 1)
        {
            let Some(speed) = self.all.get_mut(usize::from(own)) else {
                continue;
            };
            if at < outcome.way {
                speed.tried += u32::from(times[at]) * count;
            } else {
                let times = u32::from(outcome.failures) + u32::from(outcome.is_sent);
                speed.tried += times * count;
                speed.arrived += arrived;
            }
        }
    }

    /// Now and then, with what has been learnt.
    pub fn look(&mut self, now: u64) {
        const EACH: u64 = 100;
        if now.saturating_sub(self.looked) < EACH {
            return;
        }
        self.looked = now;
        for speed in &mut self.all {
            if speed.tried == 0 {
                continue;
            }
            let own = (speed.arrived * ALWAYS / speed.tried).min(ALWAYS);
            speed.chance = Some(match speed.chance {
                None => own,
                Some(before) => (before * 3 + own) / 4,
            });
            (speed.tried, speed.arrived) = (0, 0);
        }
        let most = |all: &[Speed], skipped: Option<usize>, value: fn(&Speed) -> u32| {
            let all = all.iter().enumerate();
            let known = all.filter(|&(at, speed)| Some(at) != skipped && speed.chance.is_some());
            known
                .max_by_key(|(_, speed)| value(speed))
                .map_or(0, |(at, _)| at)
        };
        self.best = most(&self.all, None, Speed::gives);
        self.second = most(&self.all, Some(self.best), Speed::gives);
        // Of those that almost always arrive, the fastest.
        self.surest = most(&self.all, None, |speed| {
            const ENOUGH: u32 = ALWAYS * 19 / 20;
            match speed.chance.unwrap_or(0) {
                chance if chance >= ENOUGH => ALWAYS + speed.could_give(),
                chance => chance,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends many frames to a network that hears only the speeds up to one.
    fn use_it(rates: &mut Rates, frames: u32, hears: impl Fn(u8) -> bool, now: &mut u64) -> u32 {
        let mut firsts = 0;
        for _ in 0..frames {
            let (ways, tag) = rates.choose();
            let way = ways.iter().position(|way| hears(way.rate));
            firsts += u32::from(way == Some(0));
            let outcome = Outcome {
                tag,
                is_sent: way.is_some(),
                way: way.unwrap_or(WAYS - 1),
                failures: if way.is_some() { 0 } else { 4 },
                answer: None,
            };
            rates.learn(&outcome);
            *now += 5;
            rates.look(*now);
        }
        firsts
    }

    #[test]
    fn it_finds_the_fastest_that_arrives_and_follows_it() {
        let speeds = (0..8).map(|which| (air::faster(which), true));
        let mut rates = Rates::new(speeds, 0x0B);
        let mut now = 1000;
        let (first, _) = rates.choose();
        assert_eq!(first[0].rate, 0x0B, "nothing is known yet");
        use_it(
            &mut rates,
            1000,
            |rate| rate == 0x0B || rate <= 0x85,
            &mut now,
        );
        assert_eq!(rates.all[rates.best].rate, 0x85);
        let firsts = use_it(&mut rates, 1000, |rate| rate <= 0x85, &mut now);
        assert!(firsts > 900, "almost all arrive the first time: {firsts}");
        // It goes away, and comes back.
        use_it(&mut rates, 1000, |rate| rate <= 0x81, &mut now);
        assert_eq!(rates.all[rates.best].rate, 0x81);
        use_it(&mut rates, 3000, |_| true, &mut now);
        assert_eq!(rates.all[rates.best].rate, 0x87);
    }

    #[test]
    fn with_nothing_in_common_there_is_the_slowest() {
        let mut rates = Rates::new([], 0x1B);
        let mut now = 1000;
        use_it(&mut rates, 100, |_| false, &mut now);
        let (ways, _) = rates.choose();
        assert!(ways.iter().all(|way| way.rate == 0x1B && way.times > 0));
    }
}
