//! Wifi, for the cards that leave to the computer everything that is not the radio itself: the
//! networks that there are around, coming into one, and the frames.
//!
//! It neither waits nor reads anything on its own: whoever uses it brings what the card receives and
//! what time it is, and does what it is told. That is why the kernel uses it with real cards and the
//! tests with a made-up one. The passwords and the keys are not here, but in `wifi/keys`.
//!
//! Written from the standard, IEEE 802.11-2020.

#![no_std]

extern crate alloc;

pub mod apart;
pub mod element;
pub mod frame;
pub mod profile;
pub mod security;
pub mod service;
pub mod station;
pub mod wire;

/// The address of a card.
pub type Mac = [u8; 6];

pub const EVERYONE: Mac = [0xFF; 6];

/// The parts of the air that are used. The channels have the same number in two of them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Band {
    /// 2.4 GHz.
    Two,
    /// 5 GHz.
    Five,
    /// 6 GHz.
    Six,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Channel {
    pub band: Band,
    pub number: u8,
}

impl Channel {
    /// In the middle, in MHz. `None` if there is no such channel.
    pub fn frequency(self) -> Option<u16> {
        let number = u16::from(self.number);
        match (self.band, number) {
            (Band::Two, 1..=13) => Some(2407 + 5 * number),
            (Band::Two, 14) => Some(2484),
            (Band::Five, 36..=64 | 100..=144) if number % 4 == 0 => Some(5000 + 5 * number),
            (Band::Five, 149..=177) if number % 4 == 1 => Some(5000 + 5 * number),
            (Band::Six, 1..=233) if number % 4 == 1 => Some(5950 + 5 * number),
            _ => None,
        }
    }

    /// Whether anything can be sent there without a network having been heard first. What each
    /// country allows is not known, so it is only done where all of them do.
    pub fn is_free(self) -> bool {
        self.band == Band::Two && (1..=11).contains(&self.number)
    }
}
