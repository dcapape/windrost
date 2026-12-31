//! `usp10.dll` of windrost (Uniscribe): placing texts in several scripts and directions. The direction
//! is real (`unicode-bidi`); the letters are one for each character, taken from `gdi32.dll`: Arabic
//! letters are not joined nor are the syllables of India composed.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

comun::runtime!();

mod positions;
mod scripts;
mod shape;
mod string;

use core::slice;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_PENDING: i32 = 0x8000_000A_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// `USP_E_SCRIPT_NOT_IN_FONT`: programs try with another font.
const NOT_IN_FONT: i32 = 0x8004_0200_u32 as i32;

/// `SCRIPT_ANALYSIS`: two groups of bits, the script with its direction and `SCRIPT_STATE`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Analysis {
    script: u16,
    state: u16,
}

impl Analysis {
    const SCRIPT: u16 = 0x3FF;
    const RIGHT_TO_LEFT: u16 = 1 << 10;
    const LAYOUT_RIGHT_TO_LEFT: u16 = 1 << 11;
    /// The glyphs come in the order of the text even if it goes from right to left.
    const LOGICAL_ORDER: u16 = 1 << 14;
    const LEVEL: u16 = 0x1F;

    fn number(self) -> u16 {
        self.script & Self::SCRIPT
    }

    fn is_backward(self) -> bool {
        self.script & Self::RIGHT_TO_LEFT != 0
    }

    /// Do the glyphs come in the opposite order to the text?
    fn is_reversed(self) -> bool {
        self.is_backward() && self.script & Self::LOGICAL_ORDER == 0
    }
}

/// `SCRIPT_ITEM`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Item {
    start: i32,
    analysis: Analysis,
}

/// `SCRIPT_VISATTR`.
mod attribute {
    pub const JUSTIFY_CHARACTER: u16 = 2;
    pub const JUSTIFY_SPACE: u16 = 4;
    pub const CLUSTER_START: u16 = 1 << 4;
    pub const DIACRITIC: u16 = 1 << 5;
    pub const ZERO_WIDTH: u16 = 1 << 6;
}

/// `GOFFSET`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Offset {
    right: i32,
    up: i32,
}

/// `ABC`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Widths {
    before: i32,
    black: u32,
    after: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

unsafe fn list<'a, T>(data: *const T, count: i32) -> &'a [T] {
    if data.is_null() || count <= 0 {
        return &[];
    }
    // SAFETY: the caller guarantees it.
    unsafe { slice::from_raw_parts(data, count as usize) }
}

unsafe fn fill<T: Copy>(target: *mut T, values: &[T]) {
    if !target.is_null() {
        // SAFETY: the caller guarantees the room.
        unsafe { target.copy_from_nonoverlapping(values.as_ptr(), values.len()) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_usp10(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
