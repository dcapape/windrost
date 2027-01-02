//! Where each key is. It is that of a keyboard of 105 keys without its numeric pad: what each one types
//! is up to the layout in use.

use crate::icons::Icon;

/// One of those that go with others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modifier {
    Shift,
    Control,
    Alt,
    /// AltGr.
    Third,
    Windows,
}

impl Modifier {
    pub const ALL: [Self; 5] = [
        Self::Control,
        Self::Windows,
        Self::Alt,
        Self::Third,
        Self::Shift,
    ];

    pub fn code(self) -> Code {
        match self {
            Self::Shift => Code(0x2A, false),
            Self::Control => Code(0x1D, false),
            Self::Alt => Code(0x38, false),
            Self::Third => Code(0x38, true),
            Self::Windows => Code(0x5B, true),
        }
    }
}

/// What a keyboard says that a key is, and whether it is one of the extended ones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Code(pub u8, pub bool);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// It gives a letter, or whatever the layout says.
    Letter(u8),
    /// It always does the same.
    Fixed(Code, Face),
    Modifier(Modifier),
    /// The function keys, instead of the numbers.
    Functions,
    /// The next layout.
    Language,
    /// The next size.
    Size,
    Close,
}

/// What is seen on a key that does not give letters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Icon(Icon),
    /// In Spanish and in English.
    Text(&'static str, &'static str),
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    pub what: What,
    pub area: Area,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    fn has(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    fn inside(self, by: f32) -> Self {
        Self {
            x: self.x + by,
            y: self.y + by,
            width: self.width - 2.0 * by,
            height: self.height - 2.0 * by,
        }
    }
}

const CAPS: Code = Code(0x3A, false);
const fn same(text: &'static str) -> Face {
    Face::Text(text, text)
}
const fn icon(code: u8, is_extended: bool, icon: Icon) -> What {
    What::Fixed(Code(code, is_extended), Face::Icon(icon))
}
const fn text(code: u8, is_extended: bool, spanish: &'static str, english: &'static str) -> What {
    What::Fixed(Code(code, is_extended), Face::Text(spanish, english))
}

pub fn is_caps(what: What) -> bool {
    matches!(what, What::Fixed(CAPS, _))
}

/// How many keys wide it is, and how high the strip on top is, in rows.
const COLUMNS: f32 = 15.5;
const ROWS: f32 = 5.0;
const STRIP: f32 = 0.72;
/// The row of a key is this part of its width.
const SHAPE: f32 = 0.82;

fn letters(codes: std::ops::RangeInclusive<u8>) -> impl Iterator<Item = (What, f32)> {
    codes.map(|code| (What::Letter(code), 1.0))
}

/// Each key and how wide it is, from left to right.
fn rows(has_functions: bool) -> [Vec<(What, f32)>; 5] {
    use What::Modifier as With;
    let back = (icon(0x0E, false, Icon::Back), 1.5);
    let mut first = vec![(text(0x01, false, "Esc", "Esc"), 1.0)];
    if has_functions {
        const NAMES: [&str; 12] = [
            "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
        ];
        const CODES: [u8; 12] = [
            0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58,
        ];
        let names = CODES.into_iter().zip(NAMES);
        first.extend(names.map(|(code, name)| (What::Fixed(Code(code, false), same(name)), 1.0)));
        first.push((text(0x52, true, "Ins", "Ins"), 1.0));
    } else {
        first.push((What::Letter(0x29), 1.0));
        first.extend(letters(0x02..=0x0D));
    }
    first.push(back);

    let mut second = vec![(icon(0x0F, false, Icon::Tab), 1.5)];
    second.extend(letters(0x10..=0x1B));
    second.push((text(0x53, true, "Supr", "Del"), 2.0));

    let caps = What::Fixed(CAPS, Face::Icon(Icon::Caps));
    let mut third = vec![(caps, 1.75)];
    third.extend(letters(0x1E..=0x28));
    third.push((What::Letter(0x2B), 1.0));
    third.push((icon(0x1C, false, Icon::Enter), 1.75));

    // With the function keys, the arrows go farther.
    let arrow = |code: u8, face: Icon, other: u8, name: [&'static str; 2]| match has_functions {
        true => (text(other, true, name[0], name[1]), 1.0),
        false => (icon(code, true, face), 1.0),
    };
    let mut fourth = vec![(With(Modifier::Shift), 1.5), (What::Letter(0x56), 1.0)];
    fourth.extend(letters(0x2C..=0x35));
    fourth.push(arrow(0x48, Icon::Up, 0x49, ["Re", "PgUp"]));
    fourth.push((With(Modifier::Shift), 2.0));

    let fifth = vec![
        (With(Modifier::Control), 1.25),
        (With(Modifier::Windows), 1.25),
        (With(Modifier::Alt), 1.25),
        (What::Fixed(Code(0x39, false), Face::Nothing), 6.5),
        (With(Modifier::Third), 1.25),
        arrow(0x4B, Icon::Left, 0x47, ["Ini", "Home"]),
        arrow(0x50, Icon::Down, 0x51, ["Av", "PgDn"]),
        arrow(0x4D, Icon::Right, 0x4F, ["Fin", "End"]),
        (What::Language, 1.0),
    ];
    [first, second, third, fourth, fifth]
}

/// The keyboard with a size.
pub struct Board {
    pub keys: Vec<Key>,
    /// The whole of it, inside the margin for its shadow.
    pub panel: Area,
    /// What it is moved by.
    pub handle: Area,
    /// How wide a key is: everything else is measured by it.
    pub unit: f32,
    pub width: u32,
    pub height: u32,
}

impl Board {
    /// As wide as that, in pixels, or less if it would be higher than `most`.
    pub fn new(width: f32, most: f32, has_functions: bool) -> Self {
        // In keys: the shadow, and what there is between the keys and the border.
        const SHADOW: f32 = 0.3;
        const BORDER: f32 = 0.16;
        const GAP: f32 = 0.05;
        let all = (
            COLUMNS + 2.0 * (SHADOW + BORDER),
            (ROWS + STRIP) * SHAPE + 2.0 * SHADOW + BORDER,
        );
        let unit = (width / all.0).min(most / all.1).max(12.0);
        let row = unit * SHAPE;
        let panel = Area {
            x: SHADOW * unit,
            y: SHADOW * unit,
            width: (COLUMNS + 2.0 * BORDER) * unit,
            height: ((ROWS + STRIP) * SHAPE + BORDER) * unit,
        };
        let left = panel.x + BORDER * unit;
        let strip = STRIP * row;
        let mut keys = Vec::new();
        let button = |what: What, at: f32, width: f32| {
            let area = Area {
                x: left + at * unit,
                y: panel.y + 0.06 * unit,
                width: width * unit,
                height: strip - 0.06 * unit,
            };
            Key {
                what,
                area: area.inside(GAP * unit),
            }
        };
        keys.push(button(What::Functions, 0.0, 1.25));
        keys.push(button(What::Size, COLUMNS - 2.0, 1.0));
        keys.push(button(What::Close, COLUMNS - 1.0, 1.0));
        for (number, all) in rows(has_functions).into_iter().enumerate() {
            let mut x = left;
            for (what, wide) in all {
                let area = Area {
                    x,
                    y: panel.y + strip + number as f32 * row,
                    width: wide * unit,
                    height: row,
                };
                keys.push(Key {
                    what,
                    area: area.inside(GAP * unit),
                });
                x += wide * unit;
            }
        }
        Self {
            keys,
            panel,
            handle: Area {
                x: left + 1.25 * unit,
                y: panel.y,
                width: (COLUMNS - 3.25) * unit,
                height: strip,
            },
            unit,
            width: (all.0 * unit).ceil() as u32,
            height: (all.1 * unit).ceil() as u32,
        }
    }

    /// The key that is there. Between two of them, the nearest one: a finger is not that precise.
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let reach = -0.07 * self.unit;
        let is_it = |key: &Key| key.area.inside(reach).has(x, y);
        let exact = self.keys.iter().position(|key| key.area.has(x, y));
        exact.or_else(|| self.keys.iter().position(is_it))
    }

    pub fn is_handle(&self, x: f32, y: f32) -> bool {
        self.handle.has(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_as_wide_as_the_keyboard() {
        for has_functions in [false, true] {
            for row in rows(has_functions) {
                assert_eq!(row.iter().map(|key| key.1).sum::<f32>(), COLUMNS);
            }
        }
    }

    #[test]
    fn every_key_is_found_and_none_is_over_another() {
        for (width, most) in [(960.0, 400.0), (300.0, 900.0), (3000.0, 500.0)] {
            let board = Board::new(width, most, false);
            for (number, key) in board.keys.iter().enumerate() {
                let (x, y) = (key.area.x, key.area.y);
                let (right, bottom) = (x + key.area.width, y + key.area.height);
                assert!(right <= board.width as f32 && bottom <= board.height as f32);
                let middle = ((x + right) / 2.0, (y + bottom) / 2.0);
                assert_eq!(board.at(middle.0, middle.1), Some(number));
                for other in &board.keys[number + 1..] {
                    let other = other.area;
                    let is_apart = other.x >= right
                        || other.x + other.width <= x
                        || other.y >= bottom
                        || other.y + other.height <= y;
                    assert!(is_apart);
                }
            }
        }
    }

    #[test]
    fn between_two_keys_there_is_one() {
        let board = Board::new(1000.0, 500.0, false);
        let key = board.keys.iter().find(|key| key.what == What::Letter(0x1E));
        let area = key.unwrap().area;
        let edge = area.x + area.width + 0.04 * board.unit;
        assert!(board.at(edge, area.y + 5.0).is_some());
        assert_eq!(board.at(0.0, 0.0), None);
    }
}
