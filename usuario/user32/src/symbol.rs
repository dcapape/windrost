//! The symbol of a message: a circle or a triangle with a sign. It is shared by `MessageBox` and
//! the `TaskDialog` of `comctl32`.

use crate::theme::{accent, text_on};

pub const SIZE: i32 = 32;

/// The numbers are those of `MessageBox`.
pub const WRONG: u32 = 0x10;
pub const QUESTION: u32 = 0x20;
pub const WARNING: u32 = 0x30;
pub const NOTE: u32 = 0x40;

pub struct Symbol {
    pub color: u32,
    pub sign: u16,
    pub sign_color: u32,
    /// How far down the sign is.
    pub sign_top: i32,
    /// Half of what each row takes up, from the center.
    pub halves: [i32; SIZE as usize],
}

/// Anything unknown is a note.
pub fn symbol(kind: u32) -> Symbol {
    let (color, sign) = match kind {
        WRONG => (0x23_11E8, b'x'),
        QUESTION => (accent(), b'?'),
        WARNING => (0x00_B9FF, b'!'),
        _ => (accent(), b'i'),
    };
    let is_triangle = kind == WARNING;
    Symbol {
        color,
        sign: sign as u16,
        sign_color: text_on(color),
        sign_top: if is_triangle { 5 } else { 0 },
        halves: core::array::from_fn(|row| {
            let row = row as i32;
            match is_triangle {
                true => row / 2,
                // Of the circle, half the chord of that row.
                false => {
                    let from_middle = 2 * row - (SIZE - 1);
                    ((SIZE * SIZE - from_middle * from_middle).max(0) as u32).isqrt() as i32 / 2
                }
            }
        }),
    }
}
