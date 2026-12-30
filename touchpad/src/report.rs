//! What the reports of a HID device are like, according to itself, and those of its mouse mode.

use alloc::vec::Vec;

/// To the right, down, the buttons and the wheel, upwards.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Movement {
    pub x: i32,
    pub y: i32,
    pub buttons: u8,
    pub wheel: i32,
}

/// Where a number is inside a report, in bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Field {
    at: usize,
    size: usize,
}

impl Field {
    fn read(self, report: &[u8]) -> u32 {
        (0..self.size).fold(0, |value, bit| {
            let at = self.at + bit;
            let byte = report.get(at / 8).copied().unwrap_or(0);
            value | u32::from(byte >> (at % 8) & 1) << bit
        })
    }

    fn read_signed(self, report: &[u8]) -> i32 {
        let unused = 32 - self.size;
        (self.read(report) << unused) as i32 >> unused
    }
}

/// The reports of a mouse.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mouse {
    /// The number that comes first, if there are several kinds.
    id: Option<u8>,
    buttons: [Option<Field>; 3],
    x: Field,
    y: Field,
    wheel: Option<Field>,
}

/// A page and, within it, what it is.
const fn usage(page: u32, id: u32) -> u32 {
    page << 16 | id
}

const MOUSE: u32 = usage(1, 2);
const X: u32 = usage(1, 0x30);
const Y: u32 = usage(1, 0x31);
const WHEEL: u32 = usage(1, 0x38);
const BUTTONS: [u32; 3] = [usage(9, 1), usage(9, 2), usage(9, 3)];

/// What holds until it is changed.
#[derive(Clone, Copy, Default)]
struct State {
    page: u32,
    size: usize,
    count: usize,
    id: Option<u8>,
}

impl Mouse {
    /// Looks for the first mouse that says how much it has moved.
    pub fn find(description: &[u8]) -> Option<Self> {
        const APPLICATION: u32 = 1;
        const CONSTANT: u32 = 1;
        const VARIABLE: u32 = 2;
        const RELATIVE: u32 = 4;
        /// Longer than this there are none, and it could be a mistake.
        const MOST_BITS: usize = 1 << 16;
        let mut state = State::default();
        let mut kept = Vec::new();
        let mut usages: Vec<u32> = Vec::new();
        let mut first = 0;
        // How deep it is, and where the mouse starts.
        let (mut depth, mut mouse) = (0_usize, None);
        // How many bits each report has so far.
        let mut sizes: Vec<(Option<u8>, usize)> = Vec::new();
        let mut found: Vec<(Option<u8>, u32, Field)> = Vec::new();

        let mut rest = description;
        while let [head, after @ ..] = rest {
            const LONG: u8 = 0xFE;
            if *head == LONG {
                let length = usize::from(*after.first()?);
                rest = after.get(2 + length..)?;
                continue;
            }
            let length = [0, 1, 2, 4][usize::from(head & 3)];
            let data = after.get(..length)?;
            rest = &after[length..];
            let value = data
                .iter()
                .rev()
                .fold(0, |n, &byte| n << 8 | u32::from(byte));
            // Those of four bytes already have the page.
            let whole = if length == 4 {
                value
            } else {
                usage(state.page, value)
            };
            match head & 0xFC {
                0x04 => state.page = value,
                0x74 => state.size = value as usize,
                0x94 => state.count = value as usize,
                0x84 => state.id = Some(value as u8),
                0xA4 => kept.push(state),
                0xB4 => state = kept.pop()?,
                0x08 => usages.push(whole),
                0x18 => first = whole,
                0x28 => usages.extend((first..=whole).take(256)),
                0xA0 => {
                    depth += 1;
                    if mouse.is_none() && value == APPLICATION && usages.last() == Some(&MOUSE) {
                        mouse = Some(depth);
                    }
                }
                0xC0 => {
                    if mouse == Some(depth) {
                        if let Some(whole) = Self::from(&found) {
                            return Some(whole);
                        }
                        found.clear();
                        mouse = None;
                    }
                    depth = depth.checked_sub(1)?;
                }
                0x80 => {
                    let index = sizes.iter().position(|(id, _)| *id == state.id);
                    let index = index.unwrap_or_else(|| {
                        sizes.push((state.id, 0));
                        sizes.len() - 1
                    });
                    let start = &mut sizes[index].1;
                    let at = *start;
                    *start = at + state.size.checked_mul(state.count)?;
                    if *start > MOST_BITS {
                        return None;
                    }
                    let is_data = mouse.is_some()
                        && value & (CONSTANT | VARIABLE) == VARIABLE
                        && (1..=32).contains(&state.size);
                    // If there are fewer than numbers, the last one is that of the rest.
                    for number in 0..if is_data { state.count } else { 0 } {
                        let Some(&what) = usages.get(number).or(usages.last()) else {
                            break;
                        };
                        let is_movement = [X, Y, WHEEL].contains(&what) && value & RELATIVE != 0;
                        if is_movement || BUTTONS.contains(&what) {
                            let at = at + number * state.size;
                            let size = state.size;
                            found.push((state.id, what, Field { at, size }));
                        }
                    }
                }
                _ => {}
            }
            // The usages are only for the next item of the main ones.
            if head & 0x0C == 0 {
                usages.clear();
            }
        }
        None
    }

    fn from(found: &[(Option<u8>, u32, Field)]) -> Option<Self> {
        let &(id, ..) = found.iter().find(|(_, what, _)| *what == X)?;
        let field = |which: u32| {
            let mut same = found.iter().filter(|one| one.0 == id && one.1 == which);
            same.next().map(|one| one.2)
        };
        Some(Self {
            id,
            buttons: BUTTONS.map(field),
            x: field(X)?,
            y: field(Y)?,
            wheel: field(WHEEL),
        })
    }

    /// How many bytes a report takes up, at least.
    pub fn size(&self) -> usize {
        let fields = self.buttons.iter().flatten().chain(&self.wheel);
        let ends = fields
            .chain([&self.x, &self.y])
            .map(|field| field.at + field.size);
        ends.max().unwrap_or(0).div_ceil(8) + usize::from(self.id.is_some())
    }

    /// What a report says, unless it is not one of the mouse.
    pub fn read(&self, report: &[u8]) -> Option<Movement> {
        if report.len() < self.size() {
            return None;
        }
        let report = match self.id {
            Some(id) => report.strip_prefix(&[id])?,
            None => report,
        };
        let buttons = self
            .buttons
            .iter()
            .enumerate()
            .fold(0, |all, (which, field)| {
                let is_down = field.is_some_and(|field| field.read(report) != 0);
                all | u8::from(is_down) << which
            });
        Some(Movement {
            x: self.x.read_signed(report),
            y: self.y.read_signed(report),
            buttons,
            wheel: self.wheel.map_or(0, |wheel| wheel.read_signed(report)),
        })
    }
}
