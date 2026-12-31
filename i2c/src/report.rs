//! What the reports of a HID device are like, according to itself, and those of its mouse mode.

use alloc::vec::Vec;

/// What a notch of the wheel measures, as in Windows.
pub const NOTCH: i32 = 120;

/// To the right, down, the buttons and the wheel, upwards and in parts of a notch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Movement {
    pub x: i32,
    pub y: i32,
    pub buttons: u8,
    pub wheel: i32,
}

/// Where a number is inside a report, in bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Field {
    pub at: usize,
    pub size: usize,
}

impl Field {
    pub fn read(self, report: &[u8]) -> u32 {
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
pub(crate) const fn usage(page: u32, id: u32) -> u32 {
    page << 16 | id
}

const MOUSE: u32 = usage(1, 2);
pub(crate) const X: u32 = usage(1, 0x30);
pub(crate) const Y: u32 = usage(1, 0x31);
const WHEEL: u32 = usage(1, 0x38);
pub(crate) const BUTTONS: [u32; 3] = [usage(9, 1), usage(9, 2), usage(9, 3)];

/// What holds until it is changed.
#[derive(Clone, Copy, Default)]
struct State {
    page: u32,
    size: usize,
    count: usize,
    id: Option<u8>,
    /// The largest number, and what it is in the real world: how much, in which unit and by which power
    /// of ten.
    most: u32,
    real: u32,
    unit: u32,
    exponent: u32,
}

impl State {
    /// How long what the largest number says is, in thousandths of a millimetre.
    fn length(&self) -> Option<u32> {
        let unit = match self.unit {
            0x11 => 10_000,
            0x13 => 25_400,
            _ => return None,
        };
        // Four bits, with their sign.
        let exponent = (self.exponent as i32) << 28 >> 28;
        let power = 10_u64.pow(exponent.unsigned_abs());
        let all = self.real as u64 * unit;
        let all = if exponent < 0 {
            all / power
        } else {
            all * power
        };
        u32::try_from(all).ok()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Way {
    /// What it says.
    Input,
    /// What it is told to be.
    Feature,
}

/// One of the numbers of the reports.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found {
    pub way: Way,
    pub report: Option<u8>,
    pub what: u32,
    pub field: Field,
    pub is_relative: bool,
    pub most: u32,
    /// In thousandths of a millimetre, if it says so.
    pub length: Option<u32>,
    /// Which collections it is in, from the outermost one to the innermost one.
    application: usize,
    pub group: usize,
}

struct Collection {
    usage: u32,
    is_application: bool,
    is_whole: bool,
}

/// What a device says about its reports.
#[derive(Default)]
pub(crate) struct Description {
    collections: Vec<Collection>,
    found: Vec<Found>,
    /// How many bits each report has.
    sizes: Vec<(Way, Option<u8>, usize)>,
}

impl Description {
    /// If there is something wrong in it, what goes before is still good.
    pub fn read(description: &[u8]) -> Self {
        let mut all = Self::default();
        _ = all.fill(description);
        all
    }

    /// The numbers of each application of that kind.
    pub fn applications(&self, usage: u32) -> impl Iterator<Item = Vec<Found>> {
        let all = self.collections.iter().enumerate();
        let same =
            all.filter(move |(_, one)| one.is_application && one.is_whole && one.usage == usage);
        same.map(|(which, _)| {
            let inside = self.found.iter().filter(|one| one.application == which);
            inside.copied().collect()
        })
    }

    pub fn usage_of(&self, group: usize) -> u32 {
        self.collections[group].usage
    }

    /// How many bytes a report has, without its number.
    pub fn size(&self, way: Way, report: Option<u8>) -> usize {
        let mut same = self.sizes.iter();
        let same = same.find(|one| (one.0, one.1) == (way, report));
        same.map_or(0, |one| one.2.div_ceil(8))
    }

    fn fill(&mut self, description: &[u8]) -> Option<()> {
        const APPLICATION: u32 = 1;
        const CONSTANT: u32 = 1;
        const VARIABLE: u32 = 2;
        const RELATIVE: u32 = 4;
        /// Longer than this there are none, and it could be a mistake.
        const MOST_BITS: usize = 1 << 16;
        /// More than any has.
        const MOST_FOUND: usize = 1 << 12;
        let mut state = State::default();
        let mut kept = Vec::new();
        let mut usages: Vec<u32> = Vec::new();
        let mut first = 0;
        // Those that it is inside of now.
        let mut open: Vec<usize> = Vec::new();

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
                0x24 => state.most = value,
                0x44 => state.real = value,
                0x54 => state.exponent = value,
                0x64 => state.unit = value,
                0x74 => state.size = value as usize,
                0x94 => state.count = value as usize,
                0x84 => state.id = Some(value as u8),
                0xA4 => kept.push(state),
                0xB4 => state = kept.pop()?,
                0x08 => usages.push(whole),
                0x18 => first = whole,
                0x28 => usages.extend((first..=whole).take(256)),
                0xA0 => {
                    open.push(self.collections.len());
                    self.collections.push(Collection {
                        usage: usages.last().copied().unwrap_or(0),
                        is_application: value == APPLICATION,
                        is_whole: false,
                    });
                }
                0xC0 => self.collections[open.pop()?].is_whole = true,
                kind @ (0x80 | 0xB0) => {
                    let way = if kind == 0x80 {
                        Way::Input
                    } else {
                        Way::Feature
                    };
                    let index = self.sizes.iter();
                    let index = index
                        .clone()
                        .position(|one| (one.0, one.1) == (way, state.id));
                    let index = index.unwrap_or_else(|| {
                        self.sizes.push((way, state.id, 0));
                        self.sizes.len() - 1
                    });
                    let start = &mut self.sizes[index].2;
                    let at = *start;
                    let end = at.checked_add(state.size.checked_mul(state.count)?)?;
                    if end > MOST_BITS {
                        return None;
                    }
                    *start = end;
                    let mut outer = open.iter().rev();
                    let application = outer.find(|&&one| self.collections[one].is_application);
                    let is_data = value & (CONSTANT | VARIABLE) == VARIABLE
                        && (1..=32).contains(&state.size)
                        && self.found.len() < MOST_FOUND;
                    if let (Some(&application), Some(&group), true) =
                        (application, open.last(), is_data)
                    {
                        // If there are fewer than numbers, the last one is that of the rest, but it
                        // is not another one.
                        for (number, &what) in usages.iter().enumerate().take(state.count) {
                            self.found.push(Found {
                                way,
                                report: state.id,
                                what,
                                field: Field {
                                    at: at + number * state.size,
                                    size: state.size,
                                },
                                is_relative: value & RELATIVE != 0,
                                most: state.most,
                                length: state.length(),
                                application,
                                group,
                            });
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
        Some(())
    }
}

impl Mouse {
    /// Looks for the first mouse that says how much it has moved.
    pub fn find(description: &[u8]) -> Option<Self> {
        Self::find_in(&Description::read(description))
    }

    pub(crate) fn find_in(description: &Description) -> Option<Self> {
        let mut all = description.applications(MOUSE);
        all.find_map(|found| {
            let is_its = |one: &Found| {
                let is_movement = [X, Y, WHEEL].contains(&one.what) && one.is_relative;
                one.way == Way::Input && (is_movement || BUTTONS.contains(&one.what))
            };
            let found: Vec<_> = found
                .into_iter()
                .filter(is_its)
                .map(|one| (one.report, one.what, one.field))
                .collect();
            Self::from(&found)
        })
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
            wheel: self
                .wheel
                .map_or(0, |wheel| wheel.read_signed(report) * NOTCH),
        })
    }
}
