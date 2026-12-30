//! The wifi cards of MediaTek of the MT7921 family, which leave to the computer the messages with
//! which one comes into a network and do on their own the search, the encryption and the speeds.
//!
//! It does not depend on how the card is reached: whoever uses it brings a [`Bus`]. For now there is
//! only what those that go by USB need, with the MT7921AU.
//!
//! Adapted from the `mt76` driver of Linux, copyright (c) MediaTek Inc. and Lorenzo Bianconi, under the
//! license that is in `LICENSE-mt76`. What changes: it only comes into networks, one at a time, with
//! 20 MHz and up to the speeds of 802.11n; it receives without putting frames in order, and because of
//! that it does not let several of them come in a row.

#![no_std]

extern crate alloc;

mod air;
mod chip;
mod firmware;
mod message;
mod records;
mod registers;
mod start;

use alloc::vec::Vec;

pub use chip::Chip;

/// The files that it needs, as they are called in linux-firmware.
pub const PATCH: &str = "WIFI_MT7961_patch_mcu_1_2_hdr.bin";
pub const CODE: &str = "WIFI_RAM_CODE_MT7961_1.bin";

/// What a USB one has: two endpoints to receive, and six to send.
pub const INPUTS: usize = 2;
pub const OUTPUTS: usize = 6;
/// The most that is sent at once.
pub const LONGEST: usize = 4096;

/// How the card is reached.
pub trait Bus {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// Sends something through one of the outputs, which are numbered in the order in which the card
    /// says them. If there is no room, it waits for it.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived, through any of the inputs.
    fn receive(&mut self) -> core::result::Result<Option<Vec<u8>>, Self::Error>;
    /// In milliseconds, from any moment.
    fn now(&self) -> u64;
    /// The time between two questions, when so many milliseconds have already been waited.
    fn rest(&mut self, waited: u64);
    fn sleep(&mut self, milliseconds: u64);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure<E> {
    Bus(E),
    /// A model that is not known, or whose firmware is another one.
    Model(u32),
    /// The file is not a firmware, or is cut.
    File,
    /// It does not do what it is told, or does not say so.
    Silent,
    /// It answers something that does not fit.
    Nonsense,
    /// It does not want the firmware.
    Refused,
    /// Its own program has failed.
    Fallen,
}

impl<E> From<E> for Failure<E> {
    fn from(error: E) -> Self {
        Self::Bus(error)
    }
}

type Result<T, E> = core::result::Result<T, Failure<E>>;

/// Whether an adapter with that maker and product is one of these. They do not say it in any other
/// way: their class is that of each manufacturer.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const ALL: [(u16, u16); 5] = [
        (0x0E8D, 0x7961),
        // Comfast CF-952AX.
        (0x3574, 0x6211),
        // Netgear A8000 and A7500.
        (0x0846, 0x9060),
        (0x0846, 0x9065),
        // TP-Link TXE50UH.
        (0x35BC, 0x0107),
    ];
    ALL.contains(&(vendor, product))
}
