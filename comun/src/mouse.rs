//! How the pointer and the buttons behave.

/// The speeds are those of Windows, from 1 to 20.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseOptions {
    pub speed: u32,
    /// Moving it fast takes the pointer further than moving it the same slowly.
    pub is_precise: u32,
    /// That of the touchpad, which is always like that: a finger has much less room than a mouse.
    pub touchpad_speed: u32,
    /// The left button is the right one, and the other way round.
    pub is_swapped: u32,
    /// How many lines, or characters if it is to the sides, a notch of the wheel moves.
    pub lines: u32,
    pub characters: u32,
    /// In milliseconds, how long after a click another one makes a double one.
    pub double_click: u32,
    /// Whether there is a touchpad. It is not chosen.
    pub has_touchpad: u32,
    /// Nor whether there is a touch screen.
    pub has_touch_screen: u32,
}

/// Those of them that are chosen, which go first.
pub const CHOICES: usize = 7;
/// How many numbers there are in `MouseOptions`.
pub const OPTIONS: usize = 9;

pub const SLOWEST: u32 = 1;
pub const FASTEST: u32 = 20;
/// Instead of lines, a whole page.
pub const PAGE: u32 = u32::MAX;
pub const LONGEST_DOUBLE_CLICK: u32 = 5000;

impl MouseOptions {
    pub const USUAL: Self = Self {
        speed: 10,
        is_precise: 0,
        touchpad_speed: 10,
        is_swapped: 0,
        lines: 3,
        characters: 3,
        double_click: 500,
        has_touchpad: 0,
        has_touch_screen: 0,
    };

    pub const fn numbers(&self) -> [u32; OPTIONS] {
        [
            self.speed,
            self.is_precise,
            self.touchpad_speed,
            self.is_swapped,
            self.lines,
            self.characters,
            self.double_click,
            self.has_touchpad,
            self.has_touch_screen,
        ]
    }

    pub const fn from_numbers(numbers: [u32; OPTIONS]) -> Self {
        let [
            speed,
            is_precise,
            touchpad_speed,
            is_swapped,
            lines,
            characters,
            double_click,
            has_touchpad,
            has_touch_screen,
        ] = numbers;
        Self {
            speed,
            is_precise,
            touchpad_speed,
            is_swapped,
            lines,
            characters,
            double_click,
            has_touchpad,
            has_touch_screen,
        }
    }

    pub fn is_valid(&self) -> bool {
        const MOST_LINES: u32 = 100;
        let is_speed = |speed| (SLOWEST..=FASTEST).contains(&speed);
        is_speed(self.speed)
            && is_speed(self.touchpad_speed)
            && self.is_precise <= 1
            && self.is_swapped <= 1
            && (self.lines <= MOST_LINES || self.lines == PAGE)
            && (self.characters <= MOST_LINES || self.characters == PAGE)
            && (1..=LONGEST_DOUBLE_CLICK).contains(&self.double_click)
    }
}

/// How the pointers of the system are drawn.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerLook {
    /// How many times its usual size, from 1 to `LARGEST_POINTER`.
    pub size: u32,
    /// The colors have red in the high bits.
    pub fill: u32,
    pub line: u32,
}

/// How many numbers there are in `PointerLook`.
pub const LOOK: usize = 3;
pub const LARGEST_POINTER: u32 = 6;

impl PointerLook {
    pub const USUAL: Self = Self {
        size: 1,
        fill: 0xFF_FFFF,
        line: 0,
    };

    pub const fn numbers(&self) -> [u32; LOOK] {
        [self.size, self.fill, self.line]
    }

    pub const fn from_numbers([size, fill, line]: [u32; LOOK]) -> Self {
        Self { size, fill, line }
    }

    /// With both colors the same, the pointer could not be made out.
    pub fn is_valid(&self) -> bool {
        const LAST_COLOR: u32 = 0xFF_FFFF;
        (1..=LARGEST_POINTER).contains(&self.size)
            && self.fill <= LAST_COLOR
            && self.line <= LAST_COLOR
            && self.fill != self.line
    }
}

/// What a notch of the wheel measures.
pub const NOTCH: i32 = 120;

/// What a touchpad turns the wheel, little by little, given a line at a time: many programs would take
/// less than that as nothing.
pub struct Wheel {
    rest: i32,
}

impl Wheel {
    pub const NONE: Self = Self { rest: 0 };

    /// What the programs are told that it has turned, in parts of a notch.
    pub fn apply(&mut self, by: i32, options: &MouseOptions) -> i32 {
        /// With more lines per notch they are given together, so that it does not stutter.
        const MOST: u32 = 3;
        let step = match options.lines {
            lines @ 1..=MOST => NOTCH / lines as i32,
            PAGE | 0 => NOTCH,
            _ => NOTCH / MOST as i32,
        };
        // Changing direction starts again.
        if by.signum() * self.rest < 0 {
            self.rest = 0;
        }
        self.rest += by;
        let whole = self.rest / step * step;
        self.rest -= whole;
        whole
    }
}

const ONE: i32 = 256;

/// What each speed multiplies by, as in Windows: 10 leaves it as it is, 1 is a thirty-second and 20,
/// three and a half times.
const fn factor(speed: u32) -> i32 {
    let speed = speed as i32;
    match speed {
        ..=2 => speed * ONE / 32,
        3..=10 => (speed - 2) * ONE / 8,
        _ => ONE + (speed - 10) * ONE / 4,
    }
}

/// How much further it goes when it is moved fast: from the first gain, up to the first distance, to
/// the last one, from the last distance on. The distances are those of a single report.
struct Curve {
    distances: [i32; 2],
    gains: [i32; 2],
}

const MOUSE: Curve = Curve {
    distances: [4, 20],
    gains: [ONE, 2 * ONE],
};
/// Those that whoever tried it on a real laptop, with a touchpad `06cb:ce44`, chose.
const TOUCHPAD: Curve = Curve {
    distances: [2, 20],
    gains: [ONE * 15 / 16, ONE * 5 / 2],
};

impl Curve {
    fn gain(&self, x: i32, y: i32) -> i32 {
        let (x, y) = (x.abs(), y.abs());
        // Close enough to the real one, without a square root.
        let distance = x.max(y) + x.min(y) / 2;
        let ([near, far], [least, most]) = (self.distances, self.gains);
        least + (distance.clamp(near, far) - near) * (most - least) / (far - near)
    }
}

/// What is left of the movements that are not a whole pixel, for the next ones.
pub struct Scale {
    rest: [i32; 2],
}

impl Scale {
    pub const NONE: Self = Self { rest: [0; 2] };

    /// What the pointer moves when a device says that it has moved.
    pub fn apply(
        &mut self,
        (x, y): (i32, i32),
        is_touchpad: bool,
        options: &MouseOptions,
    ) -> (i32, i32) {
        /// None moves this much at once, and that way the numbers fit.
        const MOST: i32 = 4096;
        let (x, y) = (x.clamp(-MOST, MOST), y.clamp(-MOST, MOST));
        let (speed, gain) = match is_touchpad {
            true => (options.touchpad_speed, TOUCHPAD.gain(x, y)),
            false if options.is_precise != 0 => (options.speed, MOUSE.gain(x, y)),
            false => (options.speed, ONE),
        };
        let by = factor(speed) * gain / ONE;
        let mut moved = |moved: i32, axis: usize| {
            // Changing direction starts again: what was left was for the other side.
            if moved.signum() * self.rest[axis] < 0 {
                self.rest[axis] = 0;
            }
            let whole = moved * by + self.rest[axis];
            self.rest[axis] = whole % ONE;
            whole / ONE
        };
        (moved(x, 0), moved(y, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(moves: &[(i32, i32)], is_touchpad: bool, options: &MouseOptions) -> (i32, i32) {
        let mut scale = Scale::NONE;
        let all = moves
            .iter()
            .map(|&by| scale.apply(by, is_touchpad, options));
        all.fold((0, 0), |sum, by| (sum.0 + by.0, sum.1 + by.1))
    }

    #[test]
    fn a_mouse_is_left_as_it_is() {
        for by in [(1, 0), (-1, 1), (127, -127), (0, 0), (300, 4)] {
            assert_eq!(total(&[by], false, &MouseOptions::USUAL), by);
        }
    }

    #[test]
    fn speeds() {
        for (speed, expected) in [(1, 10), (2, 20), (4, 80), (6, 160), (12, 480), (20, 1120)] {
            let options = MouseOptions {
                speed,
                ..MouseOptions::USUAL
            };
            // Little by little none of it is lost.
            assert_eq!(
                total(&[(1, -1); 320], false, &options),
                (expected, -expected)
            );
        }
        let other = MouseOptions {
            speed: 1,
            ..MouseOptions::USUAL
        };
        assert_eq!(total(&[(31, 0), (-1, 0)], false, &other), (0, 0));
    }

    #[test]
    fn a_line_at_a_time() {
        for (lines, step) in [(1, 120), (2, 60), (3, 40), (10, 40), (PAGE, 120)] {
            let options = MouseOptions {
                lines,
                ..MouseOptions::USUAL
            };
            let mut wheel = Wheel::NONE;
            let said = [1; 240].map(|by| wheel.apply(by, &options));
            assert!(said.iter().all(|&one| one == 0 || one == step), "{lines}");
            assert_eq!(said.iter().sum::<i32>(), 240);
            assert_eq!(wheel.apply(step - 1, &options), 0);
            assert_eq!(wheel.apply(-step, &options), -step);
        }
    }

    #[test]
    fn faster_goes_further() {
        let precise = MouseOptions {
            is_precise: 1,
            ..MouseOptions::USUAL
        };
        assert_eq!(total(&[(1, 0); 40], false, &precise), (40, 0));
        assert_eq!(total(&[(40, 0)], false, &precise), (80, 0));
        // The touchpad does it always, and does not look at the speed of the mouse.
        let options = MouseOptions {
            speed: 1,
            ..MouseOptions::USUAL
        };
        assert_eq!(total(&[(1, 0); 40], true, &options), (37, 0));
        assert_eq!(total(&[(40, 0)], true, &options), (100, 0));
        assert_eq!(
            total(&[(i32::MIN, i32::MAX)], true, &options),
            (-10240, 10240)
        );
    }

    #[test]
    fn looks_of_the_pointer() {
        let usual = PointerLook::USUAL;
        assert!(usual.is_valid());
        assert_eq!(PointerLook::from_numbers(usual.numbers()), usual);
        assert!(!PointerLook { size: 0, ..usual }.is_valid());
        let too_large = LARGEST_POINTER + 1;
        assert!(
            !PointerLook {
                size: too_large,
                ..usual
            }
            .is_valid()
        );
        assert!(
            !PointerLook {
                line: 0xFF_FFFF,
                ..usual
            }
            .is_valid()
        );
        assert!(
            !PointerLook {
                fill: 0x0100_0000,
                ..usual
            }
            .is_valid()
        );
    }
}
