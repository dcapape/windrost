//! What happens when a key is pressed: which ones have to be simulated, and which ones stay pressed
//! until the next one.

use crate::layout::{Code, Modifier, What};

/// A key that goes down or up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stroke(pub Code, pub bool);

/// A finger does not hold Shift while another one types: it is touched before.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Latch {
    #[default]
    Free,
    /// For the next key.
    Once,
    /// Until it is touched again.
    Locked,
}

/// Two touches in less than this, in milliseconds, lock it.
const QUICK: u64 = 450;

#[derive(Default)]
pub struct Keys {
    latches: [Latch; Modifier::ALL.len()],
    /// The last one that was touched, and when.
    last: Option<(Modifier, u64)>,
    /// The one that is down, and those that went down with it.
    down: Option<(Code, Vec<Modifier>)>,
}

fn place(which: Modifier) -> usize {
    Modifier::ALL
        .iter()
        .position(|one| *one == which)
        .unwrap_or(0)
}

impl Keys {
    pub fn latch(&self, which: Modifier) -> Latch {
        self.latches[place(which)]
    }

    pub fn has(&self, which: Modifier) -> bool {
        self.latch(which) != Latch::Free
    }

    /// The finger has come to a key. Those that are only of the keyboard itself do nothing here.
    pub fn press(&mut self, what: What, now: u64) -> Vec<Stroke> {
        // Of two fingers, one may have been lost.
        let mut strokes = self.release();
        let code = match what {
            What::Letter(scan) => Code(scan, false),
            What::Fixed(code, _) => code,
            What::Modifier(which) => {
                strokes.extend(self.touch(which, now));
                return strokes;
            }
            _ => return strokes,
        };
        let with = Modifier::ALL.into_iter().filter(|one| self.has(*one));
        let with: Vec<Modifier> = with.collect();
        strokes.extend(with.iter().map(|one| Stroke(one.code(), true)));
        strokes.push(Stroke(code, true));
        self.down = Some((code, with));
        self.last = None;
        strokes
    }

    /// It is still there: it writes again.
    pub fn repeat(&self) -> Option<Stroke> {
        self.down.as_ref().map(|(code, _)| Stroke(*code, true))
    }

    pub fn release(&mut self) -> Vec<Stroke> {
        let Some((code, with)) = self.down.take() else {
            return Vec::new();
        };
        for latch in &mut self.latches {
            if *latch == Latch::Once {
                *latch = Latch::Free;
            }
        }
        let with = with.iter().rev().map(|one| Stroke(one.code(), false));
        [Stroke(code, false)].into_iter().chain(with).collect()
    }

    fn touch(&mut self, which: Modifier, now: u64) -> Vec<Stroke> {
        let is_quick = |(one, when): (Modifier, u64)| one == which && now - when <= QUICK;
        let is_quick = self.last.is_some_and(is_quick);
        self.last = Some((which, now));
        let latch = &mut self.latches[place(which)];
        // That of Windows also does something alone.
        let is_alone = which == Modifier::Windows && *latch == Latch::Once;
        *latch = match *latch {
            Latch::Free => Latch::Once,
            Latch::Once if is_quick && !is_alone => Latch::Locked,
            _ => Latch::Free,
        };
        match is_alone {
            true => vec![Stroke(which.code(), true), Stroke(which.code(), false)],
            false => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: What = What::Letter(0x1E);
    const A_CODE: Code = Code(0x1E, false);
    const SHIFT: What = What::Modifier(Modifier::Shift);

    #[test]
    fn a_letter() {
        let mut keys = Keys::default();
        assert_eq!(keys.press(A, 0), [Stroke(A_CODE, true)]);
        assert_eq!(keys.repeat(), Some(Stroke(A_CODE, true)));
        assert_eq!(keys.release(), [Stroke(A_CODE, false)]);
        assert_eq!(keys.repeat(), None);
        assert!(keys.release().is_empty());
    }

    #[test]
    fn a_capital_and_then_not() {
        let mut keys = Keys::default();
        let shift = Modifier::Shift.code();
        assert!(keys.press(SHIFT, 0).is_empty());
        assert_eq!(
            keys.press(A, 1000),
            [Stroke(shift, true), Stroke(A_CODE, true)]
        );
        assert_eq!(
            keys.release(),
            [Stroke(A_CODE, false), Stroke(shift, false)]
        );
        assert_eq!(keys.press(A, 2000), [Stroke(A_CODE, true)]);
    }

    #[test]
    fn locked() {
        let mut keys = Keys::default();
        keys.press(SHIFT, 0);
        keys.press(SHIFT, 200);
        assert_eq!(keys.latch(Modifier::Shift), Latch::Locked);
        for _ in 0..3 {
            assert_eq!(keys.press(A, 900).len(), 2);
            keys.release();
        }
        keys.press(SHIFT, 1000);
        assert!(!keys.has(Modifier::Shift));
        // Slowly, the second one takes it back.
        keys.press(SHIFT, 5000);
        keys.press(SHIFT, 9000);
        assert!(!keys.has(Modifier::Shift));
    }

    #[test]
    fn several_together_and_windows_alone() {
        let mut keys = Keys::default();
        keys.press(What::Modifier(Modifier::Alt), 0);
        keys.press(What::Modifier(Modifier::Control), 100);
        let order = keys.press(A, 200);
        assert_eq!(order[0], Stroke(Modifier::Control.code(), true));
        assert_eq!(order.len(), 3);
        assert_eq!(keys.release().len(), 3);
        let windows = What::Modifier(Modifier::Windows);
        assert!(keys.press(windows, 300).is_empty());
        assert_eq!(keys.press(windows, 400).len(), 2);
        assert!(!keys.has(Modifier::Windows));
    }

    #[test]
    fn another_key_before_releasing() {
        let mut keys = Keys::default();
        keys.press(A, 0);
        let both = keys.press(What::Letter(0x1F), 10);
        assert_eq!(
            both,
            [Stroke(A_CODE, false), Stroke(Code(0x1F, false), true)]
        );
    }
}
