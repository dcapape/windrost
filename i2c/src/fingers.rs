//! What the fingers on a touchpad mean: moving, clicking, dragging and scrolling.
//!
//! - One moves the pointer.
//! - Two scroll: what is on the screen goes along with them, as Windows does unless told otherwise.
//! - A tap is a click, and with two fingers, one of the right button. A tap and then, without waiting,
//!   the finger again drags.
//! - If the whole touchpad is a button, it is the right one with two fingers, or with one in its corner.
//! - With a finger resting, another one that comes later clicks by itself, as if it were alone: one hand
//!   points and the other one presses. So do two that are too far apart to be of the same hand.

use crate::report::{Movement, NOTCH};
use alloc::vec::Vec;

/// Where it is, in thousandths of a millimetre. The number is the same while it does not lift.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Finger {
    pub number: u32,
    pub x: i32,
    pub y: i32,
}

/// What the pointer is told that it has moved, for each thousandth of a millimetre: as much as a mouse
/// of 300 points per inch.
const POINT: i32 = 83;
/// What two fingers have to move for a notch of the wheel.
const TURN: i32 = 7_500;
/// It has to move this much from where it was put to be moving: one that taps is never still.
const STILL: i32 = 500;
const STILL_TOGETHER: i32 = 1_000;
/// Longer, in milliseconds, it is not a tap.
const TAP: u64 = 250;
/// How long the finger has to come back to drag.
const RETURN: u64 = 160;

/// Two fingers of the same hand are not farther apart than this.
const HAND: i32 = 40_000;

const LEFT: u8 = 1;
const RIGHT: u8 = 2;

/// The last finger that was put while another one was already resting.
struct Guest {
    /// Where it was put, and when.
    put: Finger,
    since: u64,
    is_no_tap: bool,
}

pub struct Fingers {
    /// The size of the touchpad, and whether its button is the whole of it.
    area: (i32, i32),
    is_whole_button: bool,
    last: Vec<Finger>,
    /// Since when there is any, and how many there have been.
    since: u64,
    most: usize,
    guest: Option<Guest>,
    /// What they have moved since the last one was put or lifted, until they count as moving.
    moved: (i32, i32),
    is_moving: bool,
    /// Those of now are not a tap.
    is_no_tap: bool,
    /// What is left over that is not a whole point, or a whole part of a notch.
    rest: (i32, i32),
    turned: i32,
    /// The buttons of the touchpad that are pressed, and what they are.
    real: u8,
    pressed: u8,
    /// The left one is pressed because of a tap, and until when.
    is_tapped: bool,
    until: Option<u64>,
}

impl Fingers {
    pub fn new(area: (i32, i32), is_whole_button: bool) -> Self {
        Self {
            area,
            is_whole_button,
            last: Vec::new(),
            since: 0,
            most: 0,
            guest: None,
            moved: (0, 0),
            is_moving: false,
            is_no_tap: false,
            rest: (0, 0),
            turned: 0,
            real: 0,
            pressed: 0,
            is_tapped: false,
            until: None,
        }
    }

    fn say(&self, x: i32, y: i32, wheel: i32) -> Movement {
        Movement {
            x,
            y,
            buttons: self.pressed | if self.is_tapped { LEFT } else { 0 },
            wheel,
        }
    }

    /// The time goes by, in milliseconds, whether they say something or not.
    pub fn wait(&mut self, now: u64) -> Option<Movement> {
        self.until.take_if(|until| now >= *until)?;
        self.is_tapped = false;
        Some(self.say(0, 0, 0))
    }

    /// The fingers that there are now, and the buttons of the touchpad.
    pub fn follow(&mut self, now: Vec<Finger>, buttons: u8, time: u64) -> Vec<Movement> {
        let mut said = Vec::new();
        said.extend(self.wait(time));
        if self.last.is_empty() && !now.is_empty() {
            self.since = time;
            self.most = 0;
            self.is_no_tap = false;
            // It has come back in time: the button stays pressed while it is there.
            self.until = None;
        }
        self.most = self.most.max(now.len());
        if self.is_tapped && now.len() > 1 {
            self.is_tapped = false;
            said.push(self.say(0, 0, 0));
        }
        self.welcome(&now, time);
        if self.press(&now, buttons) {
            self.is_no_tap = true;
            if let Some(guest) = &mut self.guest {
                guest.is_no_tap = true;
            }
            said.push(self.say(0, 0, 0));
        }

        let before = |finger: &Finger| self.last.iter().find(|one| one.number == finger.number);
        let by: Vec<(i32, i32)> = now
            .iter()
            .filter_map(|finger| before(finger).map(|one| (finger.x - one.x, finger.y - one.y)))
            .collect();
        if by.len() == now.len() && by.len() == self.last.len() {
            said.extend(self.shift(&by));
        } else {
            if self.is_guest_tap(&now, time) {
                let up = self.say(0, 0, 0);
                let down = Movement {
                    buttons: up.buttons | LEFT,
                    ..up
                };
                said.extend([down, up]);
            }
            // With another finger, or without one, it starts again: nothing jumps.
            (self.moved, self.is_moving) = ((0, 0), false);
        }

        if now.is_empty() && !self.last.is_empty() {
            self.lift(time, &mut said);
        }
        self.last = now;
        said
    }

    /// Finds out whether one has come while another one was resting, or whether that one has gone.
    fn welcome(&mut self, now: &[Finger], time: u64) {
        let is_in = |all: &[Finger], number| all.iter().any(|one| one.number == number);
        let (old, new): (Vec<Finger>, Vec<Finger>) =
            now.iter().partition(|one| is_in(&self.last, one.number));
        if let Some(&put) = new.last() {
            // Sooner than that, both may be put together.
            let is_guest = !old.is_empty() && time.saturating_sub(self.since) > TAP;
            self.guest = is_guest.then_some(Guest {
                put,
                since: time,
                is_no_tap: false,
            });
        } else if let Some(guest) = &self.guest
            && !is_in(now, guest.put.number)
            && !is_in(&self.last, guest.put.number)
        {
            self.guest = None;
        }
    }

    /// It has just lifted, after a tap, and the one that was resting is still there.
    fn is_guest_tap(&self, now: &[Finger], time: u64) -> bool {
        let Some(guest) = &self.guest else {
            return false;
        };
        let is_it = |one: &&Finger| one.number == guest.put.number;
        let (1, 2, None, Some(end)) = (
            now.len(),
            self.last.len(),
            now.iter().find(is_it),
            self.last.iter().find(is_it),
        ) else {
            return false;
        };
        let by = (end.x - guest.put.x).abs().max((end.y - guest.put.y).abs());
        // If they were moving, they were scrolling.
        !guest.is_no_tap
            && !self.is_moving
            && self.pressed == 0
            && by <= STILL
            && time.saturating_sub(guest.since) <= TAP
    }

    /// The one that presses the whole button. None, if two do it together.
    fn presser<'a>(&self, now: &'a [Finger]) -> Option<&'a Finger> {
        if let Some(guest) = &self.guest
            && let Some(finger) = now.iter().find(|one| one.number == guest.put.number)
        {
            return Some(finger);
        }
        match now {
            [one] => Some(one),
            // It is pressed from below: the other one points.
            [one, other] if (one.x - other.x).abs().max((one.y - other.y).abs()) > HAND => {
                Some(if one.y > other.y { one } else { other })
            }
            _ => None,
        }
    }

    /// Returns whether the buttons have changed.
    fn press(&mut self, now: &[Finger], buttons: u8) -> bool {
        let old = core::mem::replace(&mut self.real, buttons);
        if old == buttons {
            return false;
        }
        self.pressed = match self.is_whole_button && buttons & LEFT != 0 {
            // What it is does not change until it is let go of.
            true if old & LEFT != 0 => self.pressed,
            true if now.is_empty() => buttons,
            true if self
                .presser(now)
                .is_none_or(|finger| self.is_corner(finger)) =>
            {
                RIGHT
            }
            _ => buttons,
        };
        true
    }

    fn is_corner(&self, finger: &Finger) -> bool {
        finger.x > self.area.0 / 2 && finger.y > self.area.1 / 5 * 4
    }

    /// The same fingers have moved.
    fn shift(&mut self, by: &[(i32, i32)]) -> Option<Movement> {
        let farthest = |by: &(i32, i32)| by.0.abs().max(by.1.abs());
        let is_scroll = by.len() == 2 && self.pressed == 0;
        let (x, y) = match by.len() {
            0 => return None,
            1 => by[0],
            2 if is_scroll => ((by[0].0 + by[1].0) / 2, (by[0].1 + by[1].1) / 2),
            // One presses and the other one drags.
            _ if self.pressed != 0 => *by.iter().max_by_key(|by| farthest(by))?,
            _ => {
                self.is_no_tap |= by.iter().any(|by| farthest(by) > STILL);
                return None;
            }
        };
        if !self.is_moving {
            self.moved = (self.moved.0 + x, self.moved.1 + y);
            let still = if is_scroll { STILL_TOGETHER } else { STILL };
            if farthest(&self.moved) > still {
                (self.is_moving, self.is_no_tap) = (true, true);
                (self.rest, self.turned) = ((0, 0), 0);
            }
            return None;
        }
        if is_scroll {
            let all = self.turned + y * NOTCH;
            let wheel = all / TURN;
            self.turned = all % TURN;
            return (wheel != 0).then(|| self.say(0, 0, wheel));
        }
        let all = (self.rest.0 + x, self.rest.1 + y);
        self.rest = (all.0 % POINT, all.1 % POINT);
        let (x, y) = (all.0 / POINT, all.1 / POINT);
        ((x, y) != (0, 0)).then(|| self.say(x, y, 0))
    }

    /// There is none left.
    fn lift(&mut self, time: u64, said: &mut Vec<Movement>) {
        // It was dragging, or it is a second tap.
        if self.is_tapped {
            self.is_tapped = false;
            said.push(self.say(0, 0, 0));
        }
        if self.is_no_tap || time.saturating_sub(self.since) > TAP {
            return;
        }
        match self.most {
            1 => {
                self.is_tapped = true;
                self.until = Some(time + RETURN);
                said.push(self.say(0, 0, 0));
            }
            2 => {
                let up = self.say(0, 0, 0);
                let down = Movement {
                    buttons: up.buttons | RIGHT,
                    ..up
                };
                said.extend([down, up]);
            }
            _ => {}
        }
    }
}
