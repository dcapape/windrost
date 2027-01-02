//! The wifi cards of Qualcomm Atheros of the QCA988X and QCA6174 families, which have a program of their
//! own that does the search, the encryption, the speeds and what goes in a row.
//!
//! They are inside the computer, on PCI Express. It does not depend on who takes care of that: whoever
//! uses it brings a [`Slot`].
//!
//! Adapted from the `ath10k` driver of Linux, copyright (c) Atheros Communications Inc., Qualcomm
//! Atheros, Inc., The Linux Foundation and Qualcomm Technologies, Inc., under the license that is in
//! `LICENSE-ath10k`. What changes: it only comes into networks, one at a time; it is looked at instead
//! of interrupting; it never sleeps to save power; and a board that its file does not know is not used.

#![no_std]

extern crate alloc;

mod boot;
mod chip;
mod country;
mod driver;
mod engines;
mod files;
mod frames;
mod link;
pub mod pci;
mod start;
mod wake;
mod wmi;

pub use chip::Chip;
pub use pci::Board;
pub use start::Step;
pub use wifi_card::{Clock, Failure, Gone, Slot};

type Result<T> = wifi_card::Result<T, Gone>;
