//! With which speed each frame is sent. The chip tries again on its own, each time with the speed
//! before, and says with which one it ended: from that it is known how many arrive with each one. The
//! one with which the most gets through in the end is used, and now and then another one is tried, in
//! case things have changed.

use crate::air::{self, Outcome, speed};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// The chance of arriving, when it always does.
const ALWAYS: u32 = 1 << 12;

struct Speed {
    speed: u16,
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

    fn is(&self, speed: u16) -> bool {
        (self.speed ^ speed) & (speed::KIND | speed::NUMBER) == 0
    }
}

/// From the slowest to the fastest.
pub(crate) struct Rates {
    all: Vec<Speed>,
    best: usize,
    /// How many frames until it tries another one, and which was the last one.
    until: u32,
    tried: usize,
    /// When it was last looked at.
    looked: u64,
}

impl Rates {
    /// `speeds` are those that the chip and the network have in common. There is always one at least:
    /// the slowest one.
    pub fn new(speeds: impl IntoIterator<Item = u16>, slowest: u16) -> Self {
        const USUAL: usize = 1200;
        const ANSWER: u32 = 60;
        let all = speeds.into_iter().chain([slowest]);
        let mut all: Vec<Speed> = all
            .map(|speed| Speed {
                speed,
                lasts: air::lasts(speed, USUAL, speed & speed::SHORT_PAUSE != 0) + ANSWER,
                tried: 0,
                arrived: 0,
                chance: None,
            })
            .collect();
        // The other way of sorting needs too much of the stack.
        all.sort_unstable_by_key(|speed| (core::cmp::Reverse(speed.lasts), speed.speed));
        all.dedup_by_key(|speed| speed.speed);
        Self {
            all,
            best: 0,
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
        self.until = if self.all.iter().any(is_new) {
            SOON
        } else {
            LATER
        };
        self.tried = found.unwrap_or(self.tried);
        found
    }

    /// The speed of the next frame, and whether it is only to see how it goes.
    pub fn choose(&mut self) -> (u16, bool) {
        let other = self.another();
        (self.all[other.unwrap_or(self.best)].speed, other.is_some())
    }

    /// The fastest one that is not faster than that one.
    pub fn up_to(&self, speed: u16) -> u16 {
        let lasts = |speed| air::lasts(speed, 1200, false);
        let mut all = self.all.iter().map(|own| own.speed);
        let slower = all.rfind(|&own| lasts(own) >= lasts(speed));
        slower.unwrap_or(self.all[0].speed)
    }

    /// So many frames began with a speed and ended with another one.
    pub fn learn(&mut self, first: u16, last: u16, is_sent: bool, count: u32) {
        /// So that the sums never overflow.
        const MANY: u32 = 1 << 12;
        let count = count.min(MANY);
        const MOST: usize = 16;
        let whole = |speed: u16| speed & (speed::KIND | speed::NUMBER);
        let (first, last) = (whole(first), whole(last));
        let steps = || {
            let after = |&speed: &u16| Some(speed::next(speed)).filter(|&next| next != speed);
            core::iter::successors(Some(first), after).take(MOST)
        };
        let is_reached = steps().any(|speed| speed == last);
        for speed in steps() {
            // If it did not go through there, something else decided the speed.
            let speed = if is_reached { speed } else { last };
            let is_last = speed == last;
            if let Some(own) = self.all.iter_mut().find(|own| own.is(speed)) {
                own.tried += count;
                own.arrived += if is_last && is_sent { count } else { 0 };
            }
            if is_last {
                break;
            }
        }
    }

    /// One frame, that was sent again so many times. `goes_down` is whether it was each time with the
    /// speed before.
    pub fn learn_one(&mut self, first: u16, retries: u8, is_sent: bool, goes_down: bool) {
        let mut now = first;
        for _ in 0..retries.min(15) {
            self.learn(now, now, false, 1);
            // Those of 802.11b are always tried again with the same one.
            if goes_down && now & speed::KIND != speed::OLDEST {
                now = speed::next(now);
            }
        }
        self.learn(now, now, is_sent, 1);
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
        let all = self.all.iter().enumerate();
        let known = all.filter(|(_, speed)| speed.chance.is_some());
        let best = known.max_by_key(|(_, speed)| speed.gives());
        self.best = match best {
            Some((at, speed)) if speed.gives() > 0 => at,
            _ => 0,
        };
    }
}

/// What has been sent, until the chip says what became of it.
#[derive(Default)]
pub(crate) struct Waiting {
    queues: [VecDeque<One>; 4],
    /// How many have been sent, to tell some from others.
    count: u8,
    pub asked: u64,
}

struct One {
    tag: u8,
    speed: u16,
    is_in_row: bool,
    sent: u64,
}

impl Waiting {
    /// Returns the tag that the frame has to carry.
    pub fn add(&mut self, queue: u8, speed: u16, is_in_row: bool, now: u64) -> u8 {
        /// The chip does not keep as many.
        const MOST: usize = 64;
        self.count = (self.count + 1) % 3;
        let queue = queue & 0b11;
        let tag = queue | (self.count + 1) << 2;
        let all = &mut self.queues[usize::from(queue)];
        if all.len() >= MOST {
            all.pop_front();
        }
        all.push_back(One {
            tag,
            speed,
            is_in_row,
            sent: now,
        });
        tag
    }

    pub fn count(&self) -> usize {
        self.queues.iter().map(VecDeque::len).sum()
    }

    /// Those of which nothing has been said for too long are not going to be heard of.
    pub fn forget_old(&mut self, now: u64) {
        const PATIENCE: u64 = 2000;
        for all in &mut self.queues {
            while all
                .front()
                .is_some_and(|one| now.saturating_sub(one.sent) > PATIENCE)
            {
                all.pop_front();
            }
        }
    }

    /// With which speed began the frame of which something is said.
    pub fn find(&mut self, outcome: &Outcome) -> Option<u16> {
        let all = &mut self.queues[usize::from(outcome.tag & 0b11)];
        if !outcome.is_in_row {
            // What was said of the ones before may have been lost.
            let place = all.iter().position(|one| one.tag == outcome.tag);
            all.drain(..place.unwrap_or(0));
        }
        let one = all.pop_front()?;
        // The chip may put in a row one that was not going to go in it, with the speed of the others.
        let is_other = outcome.is_in_row && !one.is_in_row;
        Some(if is_other { outcome.speed } else { one.speed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use air::speed::{FASTER, OLDEST, SHORT_PAUSE};

    /// Sends many frames to a network that hears only the speeds up to one, as the chip does it.
    fn use_it(rates: &mut Rates, frames: u32, hears: impl Fn(u16) -> bool, now: &mut u64) {
        for _ in 0..frames {
            let (first, _) = rates.choose();
            let mut speed = first & !SHORT_PAUSE;
            for _ in 0..7 {
                if !hears(speed) {
                    speed = speed::next(speed);
                }
            }
            rates.learn(first, speed, hears(speed), 1);
            *now += 5;
            rates.look(*now);
        }
    }

    #[test]
    fn it_finds_the_fastest_that_arrives_and_follows_it() {
        let speeds = (0..8).map(|number| FASTER | SHORT_PAUSE | number);
        let mut rates = Rates::new(speeds, OLDEST);
        let mut now = 1000;
        assert_eq!(rates.choose(), (OLDEST, false), "nothing is known yet");
        let best = |rates: &Rates| rates.all[rates.best].speed & !SHORT_PAUSE;
        let up_to = |last: u16| move |speed: u16| speed & FASTER == 0 || speed <= FASTER | last;
        use_it(&mut rates, 1000, up_to(5), &mut now);
        assert_eq!(best(&rates), FASTER | 5);
        // It goes away, and comes back.
        use_it(&mut rates, 1000, up_to(1), &mut now);
        assert_eq!(best(&rates), FASTER | 1);
        use_it(&mut rates, 3000, up_to(7), &mut now);
        assert_eq!(best(&rates), FASTER | 7);
        use_it(&mut rates, 1000, |_| false, &mut now);
        assert_eq!(best(&rates), OLDEST);
    }

    #[test]
    fn what_is_said_is_of_whom_it_is() {
        let mut waiting = Waiting::default();
        let tags: Vec<u8> = (0..5)
            .map(|speed| waiting.add(2, speed, false, 0))
            .collect();
        assert!(tags.iter().all(|&tag| tag & 0b11 == 2 && tag >> 2 != 0));
        let outcome = |tag, is_in_row| Outcome {
            tag,
            is_sent: true,
            is_in_row,
            speed: 77,
        };
        assert_eq!(waiting.find(&outcome(tags[0], false)), Some(0));
        // What was said of the second one was lost.
        assert_eq!(waiting.find(&outcome(tags[2], false)), Some(2));
        assert_eq!(waiting.find(&outcome(tags[0], true)), Some(77));
        assert_eq!(waiting.find(&outcome(0b0100, false)), None);
        assert_eq!(waiting.count(), 1);
        waiting.forget_old(3000);
        assert_eq!(waiting.count(), 0);
        for at in 0..1000 {
            waiting.add(0, at, true, 0);
        }
        assert_eq!(waiting.count(), 64);
    }
}
