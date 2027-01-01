//! Where frames wait for their turn, one place for each kind of traffic.

pub const BACKGROUND: usize = 0;
pub const NORMAL: usize = 1;
pub const VIDEO: usize = 2;
pub const VOICE: usize = 3;
pub const COUNT: usize = 4;

/// The one that Bluetooth measures itself against.
pub const USUAL: u32 = NORMAL as u32;

/// The one of a priority.
pub fn of(priority: Option<u8>) -> usize {
    match priority {
        Some(1 | 2) => BACKGROUND,
        Some(4 | 5) => VIDEO,
        Some(6 | 7) => VOICE,
        _ => NORMAL,
    }
}
