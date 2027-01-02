//! Against whoever tries passwords: after a few wrong ones, it has to wait longer each time.

use alloc::collections::BTreeMap;

/// How many can be wrong without having to wait.
const FREE: u32 = 5;
const LONGEST: u64 = 300;

/// The wrong ones of an account, in seconds of any clock that does not go back.
#[derive(Clone, Copy, Default)]
struct Failures {
    count: u32,
    until: u64,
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

    pub fn failed(&mut self, who: (u32, bool), now: u64) {
        let one = self.0.entry(who).or_default();
        one.count = one.count.saturating_add(1);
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

    #[test]
    fn each_time_longer() {
        const WHO: (u32, bool) = (1001, false);
        let mut guard = Guard::default();
        (1..FREE).for_each(|_| guard.failed(WHO, 100));
        assert!(!guard.is_closed(WHO, 100));
        guard.failed(WHO, 100);
        assert!(guard.is_closed(WHO, 100) && !guard.is_closed(WHO, 101));
        guard.failed(WHO, 101);
        assert!(guard.is_closed(WHO, 102) && !guard.is_closed(WHO, 103));
        (0..200).for_each(|_| guard.failed(WHO, 200));
        assert!(guard.is_closed(WHO, 499) && !guard.is_closed(WHO, 500));
        // At the computer itself, and for the others, nothing has happened.
        assert!(!guard.is_closed((1001, true), 200) && !guard.is_closed((1000, false), 200));
        guard.passed(WHO);
        assert!(!guard.is_closed(WHO, 200));
    }
}
