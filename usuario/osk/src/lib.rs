//! The on-screen keyboard, without its window: where each key is, what it types and how it looks. The
//! window, in `main.rs`, gives it the letters of the layout in use and does what it says.

pub mod draw;
pub mod icons;
pub mod keys;
pub mod layout;

/// What each key gives with the layout in use.
pub trait Letters {
    /// An empty text if it gives nothing. `is_capital` is for Shift, `is_third` for AltGr.
    fn give(&self, scan: u8, is_capital: bool, is_third: bool, has_caps: bool) -> String;
    /// The language of the layout, in a few letters.
    fn language(&self) -> String;
}
