//! The wifi cards of MediaTek of the MT7921 family, which leave to the computer the messages with
//! which one comes into a network and do on their own the search, the encryption and the speeds.
//!
//! They go by USB, like the MT7921AU, or inside the computer, by PCI Express, like the MT7921 and the
//! MT7922. It does not depend on who takes care of that: whoever uses it brings a [`usb::Bus`] or a
//! [`pci::Slot`].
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
mod link;
mod message;
pub mod pci;
mod records;
mod start;
pub mod usb;

pub use chip::Chip;
pub use link::{Clock, Link};
pub use start::Step;

/// One of those that are known, with the files that it needs, as they are called in linux-firmware.
pub struct Model {
    number: u32,
    pub name: &'static str,
    pub patch: &'static str,
    pub code: &'static str,
}

pub const MODELS: [Model; 2] = [
    Model {
        number: 0x7961,
        name: "MediaTek MT7921",
        patch: "WIFI_MT7961_patch_mcu_1_2_hdr.bin",
        code: "WIFI_RAM_CODE_MT7961_1.bin",
    },
    Model {
        number: 0x7922,
        name: "MediaTek MT7922",
        patch: "WIFI_MT7922_patch_mcu_1_1_hdr.bin",
        code: "WIFI_RAM_CODE_MT7922_1.bin",
    },
];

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
