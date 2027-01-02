//! What the fingers on a screen mean, told with a mouse, which is what all programs understand.
//!
//! - A tap is a click, and two in a row, a double one, even if the finger does not come back to the very
//!   same pixel.
//! - Moving the finger drags from where it was put.
//! - Keeping it still, or tapping with two, is a click of the right button.
//! - Two fingers scroll: what is on the screen goes along with them. Pulling them apart or together
//!   zooms, as the wheel does with Control.
//!
//! A window can ask not to have any of this, like a keyboard on the screen. Then each finger presses as
//! soon as it arrives, and another one that comes before it lifts presses in turn: that is how one types
//! with two hands.

use crate::Finger;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Move(i32, i32),
    Press(Button),
    Release(Button),
    /// Away from oneself, in parts of a notch of 120.
    Wheel(i32),
    /// The same, with Control.
    Zoom(i32),
}

/// What the window that is under the first finger wants.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Style {
    #[default]
    Usual,
    /// Keeping the finger still is not a click of the right button.
    NoHold,
    /// Nothing of this: presses as soon as the finger arrives.
    Direct,
}

/// How long, in milliseconds, it has to be still for a click of the right button.
const HOLD: u64 = 600;
/// Longer, two fingers are not a tap.
const TAP: u64 = 350;
/// What can go by between the two taps of a double click, and how far they can be.
const AGAIN: u64 = 450;
const NEAR: i32 = 28;
/// A finger never stays completely still: up to here it does not move, in pixels.
const STILL: i32 = 12;
/// What two fingers have to move for a step of the wheel, and what it is: a line, as there are three in
/// a notch.
const LINE: i32 = 16;
const STEP: i32 = 40;
/// What they have to come apart for a whole notch.
const ZOOM: i32 = 60;
const NOTCH: i32 = 120;

type Point = (i32, i32);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pair {
    /// It is not known yet.
    Waiting,
    Scrolling,
    Zooming,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Nothing,
    /// A finger that may still be anything.
    One {
        number: u32,
        start: Point,
        since: u64,
    },
    Dragging(u32),
    Two {
        numbers: [u32; 2],
        /// Where the middle was, and how far apart they were, the last time that something was told.
        middle: Point,
        apart: i32,
        since: u64,
        what: Pair,
    },
    /// The one that presses now, without gestures.
    Direct(u32),
    /// What there was has already been told: until all of them lift, nothing.
    Over,
}

pub struct Gestures {
    state: State,
    style: Style,
    /// Those that were there the last time.
    before: Vec<u32>,
    /// The last tap: where and when.
    last: Option<(Point, u64)>,
}

fn distance(a: Point, b: Point) -> i32 {
    let (x, y) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    (x * x + y * y).isqrt() as i32
}

fn at(finger: &Finger) -> Point {
    (finger.x, finger.y)
}

impl Default for Gestures {
    fn default() -> Self {
        Self::new()
    }
}

impl Gestures {
    pub const fn new() -> Self {
        Self {
            state: State::Nothing,
            style: Style::Usual,
            before: Vec::new(),
            last: None,
        }
    }

    /// Whether there was nothing on the glass: the next finger needs the style of its window.
    pub fn is_idle(&self) -> bool {
        self.state == State::Nothing
    }

    /// What the window under the finger that is about to arrive wants.
    pub fn set_style(&mut self, style: Style) {
        self.style = style;
    }

    /// When `tick` has to be called, if nothing else happens before.
    pub fn due(&self) -> Option<u64> {
        match self.state {
            State::One { since, .. } if self.style == Style::Usual => Some(since + HOLD),
            _ => None,
        }
    }

    /// Time has gone by.
    pub fn tick(&mut self, now: u64) -> Vec<Action> {
        match self.state {
            State::One { start, .. } if self.due().is_some_and(|due| now >= due) => {
                self.state = State::Over;
                click(start, Button::Right).into()
            }
            _ => Vec::new(),
        }
    }

    /// The fingers that there are now, in pixels.
    pub fn touch(&mut self, fingers: &[Finger], now: u64) -> Vec<Action> {
        // If it took long to be told, the time goes first.
        let mut actions = self.tick(now);
        let find = |number: u32| fingers.iter().find(|one| one.number == number);
        let new = fingers
            .iter()
            .rfind(|one| !self.before.contains(&one.number));
        let mut next = self.state;
        match self.state {
            State::Nothing => {
                if let Some(first) = fingers.first() {
                    next = State::One {
                        number: first.number,
                        start: at(first),
                        since: now,
                    };
                    if self.style == Style::Direct {
                        let (x, y) = at(first);
                        actions.extend([Action::Move(x, y), Action::Press(Button::Left)]);
                        next = State::Direct(first.number);
                    } else if let [one, other, ..] = fingers {
                        next = pair(one, other, now);
                    }
                }
            }
            State::One {
                number,
                start,
                since,
            } => match (find(number), new) {
                (None, _) => {
                    actions.extend(self.tap(start, now));
                    next = State::Nothing;
                }
                (Some(one), Some(other)) => next = pair(one, other, since),
                (Some(one), None) if distance(at(one), start) > STILL => {
                    actions.extend([
                        Action::Move(start.0, start.1),
                        Action::Press(Button::Left),
                        Action::Move(one.x, one.y),
                    ]);
                    next = State::Dragging(number);
                }
                _ => {}
            },
            State::Dragging(number) => match find(number) {
                Some(one) => actions.push(Action::Move(one.x, one.y)),
                None => {
                    actions.push(Action::Release(Button::Left));
                    next = State::Over;
                }
            },
            State::Two {
                numbers: [a, b],
                middle,
                apart,
                since,
                what,
            } => match (find(a), find(b)) {
                (Some(one), Some(other)) => {
                    let (now_middle, now_apart) = measure(one, other);
                    let mut state = (middle, apart, what);
                    actions.extend(follow(&mut state, now_middle, now_apart));
                    next = State::Two {
                        numbers: [a, b],
                        middle: state.0,
                        apart: state.1,
                        since,
                        what: state.2,
                    };
                }
                _ => {
                    if what == Pair::Waiting && now.saturating_sub(since) <= TAP {
                        actions.extend(click(middle, Button::Right));
                    }
                    next = State::Over;
                }
            },
            State::Direct(number) => match (new, find(number)) {
                (Some(other), _) => {
                    actions.extend([
                        Action::Release(Button::Left),
                        Action::Move(other.x, other.y),
                        Action::Press(Button::Left),
                    ]);
                    next = State::Direct(other.number);
                }
                (None, Some(one)) => actions.push(Action::Move(one.x, one.y)),
                (None, None) => {
                    actions.push(Action::Release(Button::Left));
                    // Another one that was resting presses nothing when it lifts, but a new one does.
                    next = State::Over;
                }
            },
            State::Over => {
                if let (Some(new), Style::Direct) = (new, self.style) {
                    let (x, y) = at(new);
                    actions.extend([Action::Move(x, y), Action::Press(Button::Left)]);
                    next = State::Direct(new.number);
                }
            }
        }
        self.state = match fingers.is_empty() {
            true => State::Nothing,
            false => next,
        };
        self.before.clear();
        self.before.extend(fingers.iter().map(|one| one.number));
        actions
    }

    fn tap(&mut self, mut place: Point, now: u64) -> [Action; 3] {
        let is_again = |(before, when): &(Point, u64)| {
            now.saturating_sub(*when) <= AGAIN && distance(*before, place) <= NEAR
        };
        match self.last.filter(is_again) {
            Some((before, _)) => {
                place = before;
                // A third one is not the second of another pair.
                self.last = None;
            }
            None => self.last = Some((place, now)),
        }
        click(place, Button::Left)
    }
}

fn click(place: Point, button: Button) -> [Action; 3] {
    [
        Action::Move(place.0, place.1),
        Action::Press(button),
        Action::Release(button),
    ]
}

fn measure(one: &Finger, other: &Finger) -> (Point, i32) {
    let middle = ((one.x + other.x) / 2, (one.y + other.y) / 2);
    (middle, distance(at(one), at(other)))
}

fn pair(one: &Finger, other: &Finger, since: u64) -> State {
    let (middle, apart) = measure(one, other);
    State::Two {
        numbers: [one.number, other.number],
        middle,
        apart,
        since,
        what: Pair::Waiting,
    }
}

/// What two fingers do. What is not enough for a step is left for the next time.
fn follow(state: &mut (Point, i32, Pair), middle: Point, apart: i32) -> Vec<Action> {
    let (before, before_apart, what) = state;
    let (down, out) = (middle.1 - before.1, apart - *before_apart);
    let mut actions = Vec::new();
    if *what == Pair::Waiting {
        let moved = distance(middle, *before);
        *what = match () {
            () if out.abs() > 2 * STILL && out.abs() > moved => Pair::Zooming,
            () if moved > STILL => Pair::Scrolling,
            () => return actions,
        };
        // The wheel is for what is under the pointer.
        actions.push(Action::Move(before.0, before.1));
    }
    let (steps, action): (i32, fn(i32) -> Action) = match *what {
        Pair::Scrolling => {
            let lines = down / LINE;
            before.1 += lines * LINE;
            (lines * STEP, Action::Wheel)
        }
        _ => {
            let notches = out / ZOOM;
            *before_apart += notches * ZOOM;
            (notches * NOTCH, Action::Zoom)
        }
    };
    if steps != 0 {
        actions.push(action(steps));
    }
    actions
}
