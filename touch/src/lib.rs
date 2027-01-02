//! Touch screens: where the fingers are, according to the reports of the device, and what they mean.
//!
//! It neither opens devices nor moves the pointer: whoever uses it gives it the reports and does what
//! it says. That is why `touchscreen.exe` uses it with real ones and the tests with made-up ones.
//!
//! Written from the public specifications: HID 1.11, its usage tables, and what Microsoft publishes of
//! how the reports of a touch screen have to be.

#![no_std]

extern crate alloc;

pub mod gestures;
pub mod screen;

/// A finger. Its number is the same while it does not lift.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Finger {
    pub number: u32,
    pub x: i32,
    pub y: i32,
}

/// What the whole of the screen measures, on each side, in what `screen` gives.
pub const WHOLE: i32 = 1 << 16;

/// How many quarters of a turn the picture has been given, as in `dmDisplayOrientation`.
pub type Turn = u32;

impl Finger {
    /// From a part of the glass to a pixel of a screen of that size, with its picture turned.
    pub fn on(self, size: (i32, i32), turn: Turn) -> Self {
        let last = WHOLE - 1;
        let (x, y) = (self.x.clamp(0, last), self.y.clamp(0, last));
        let (x, y) = match turn & 3 {
            0 => (x, y),
            1 => (last - y, x),
            2 => (last - x, last - y),
            _ => (y, last - x),
        };
        // To the nearest one: the screens that count in parts of their own, such as that of VirtualBox,
        // have already rounded down, and doing it again would give the pixel before.
        let pixel = |at: i32, size: i32| {
            let (whole, size) = (i64::from(WHOLE), i64::from(size));
            ((i64::from(at) * size + whole / 2) / whole).min((size - 1).max(0)) as i32
        };
        Self {
            x: pixel(x, size.0),
            y: pixel(y, size.1),
            ..self
        }
    }
}
