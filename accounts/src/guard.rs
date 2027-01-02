//! Against whoever tries passwords: after a few wrong ones, it has to wait longer each time.

use crate::Rules;
use alloc::collections::BTreeMap;

/// How many can be wrong without having to wait.
const FREE: u32 = 5;
const LONGEST: u64 = 300;

/// The wrong ones of an account, in seconds of any clock that does not go back.
#[derive(Clone, Copy, Default)]
struct Failures {
    count: u32,
    until: u64,
    last: u64,
}

/// By account, and by whether it is at the computer itself: otherwise a program could leave whoever
/// is in front of it outside.
#[derive(Default)]
pub struct Guard(BTreeMap<(u32, bool), Failures>);

impl Guard {
    /// Whether it has to wait, and then not even the right one is valid.
    pub fn is_closed(&self, who: (u32, bool), now: u64) -> bool {
        self.0.get(&who).is_some_and(|one| now < one.until)
    }

    /// After those that the local policy says, nobody can use the account for as long as it says,
    /// unless it is from the computer itself: otherwise a program could leave whoever is in front of
    /// it outside for a long time.
    pub fn failed(&mut self, who: (u32, bool), now: u64, rules: &Rules) {
        let one = self.0.entry(who).or_default();
        if now.saturating_sub(one.last) > u64::from(rules.forgotten_after) && now >= one.until {
            one.count = 0;
        }
        one.last = now;
        one.count = one.count.saturating_add(1);
        let (_, is_here) = who;
        if !is_here && rules.tries != 0 && one.count >= rules.tries {
            one.until = match rules.closed_for {
                0 => u64::MAX,
                seconds => now + u64::from(seconds),
            };
            return;
        }
        if let Some(extra) = one.count.checked_sub(FREE) {
            one.until = now + 1u64.checked_shl(extra).unwrap_or(LONGEST).min(LONGEST);
        }
    }

    pub fn passed(&mut self, who: (u32, bool)) {
        self.0.remove(&who);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without closing anything.
    const FREE_RULES: Rules = Rules {
        minimum_length: 0,
        longest_age: 0,
        shortest_age: 0,
        history: 0,
        tries: 0,
        closed_for: 0,
        forgotten_after: 600,
    };

    #[test]
    fn each_time_longer() {
        const WHO: (u32, bool) = (1001, false);
        let mut guard = Guard::default();
        (1..FREE).for_each(|_| guard.failed(WHO, 100, &FREE_RULES));
        assert!(!guard.is_closed(WHO, 100));
        guard.failed(WHO, 100, &FREE_RULES);
        assert!(guard.is_closed(WHO, 100) && !guard.is_closed(WHO, 101));
        guard.failed(WHO, 101, &FREE_RULES);
        assert!(guard.is_closed(WHO, 102) && !guard.is_closed(WHO, 103));
        (0..200).for_each(|_| guard.failed(WHO, 200, &FREE_RULES));
        assert!(guard.is_closed(WHO, 499) && !guard.is_closed(WHO, 500));
        // At the computer itself, and for the others, nothing has happened.
        assert!(!guard.is_closed((1001, true), 200) && !guard.is_closed((1000, false), 200));
        guard.passed(WHO);
        assert!(!guard.is_closed(WHO, 200));
    }

    #[test]
    fn closed_by_the_policy() {
        let rules = Rules {
            tries: 3,
            closed_for: 900,
            ..FREE_RULES
        };
        let (far, here) = ((1001, false), (1001, true));
        let mut guard = Guard::default();
        for who in [far, here] {
            (0..3).for_each(|_| guard.failed(who, 100, &rules));
        }
        assert!(guard.is_closed(far, 999) && !guard.is_closed(far, 1000));
        assert!(!guard.is_closed(here, 100));
        // After a while without any wrong one, it starts again.
        guard.failed(far, 5000, &rules);
        assert!(!guard.is_closed(far, 5000));
        // Until an administrator opens it.
        let rules = Rules {
            closed_for: 0,
            ..rules
        };
        (0..2).for_each(|_| guard.failed(far, 5000, &rules));
        assert!(guard.is_closed(far, u64::MAX - 1));
    }
}
