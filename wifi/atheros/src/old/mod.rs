//! The chips that came before the AR9300. The radio is another one, what their boards have written is in
//! other places, and so are many registers; but they are used in the same way, and what is the same is
//! not here.

pub mod board;
mod calibration;
mod ini;
mod outside;
mod phy;
mod power;
pub mod registers;
mod reset;
pub mod rings;
mod spur;

pub use calibration::{Amplifier, Sums};
pub use power::GAINS;
