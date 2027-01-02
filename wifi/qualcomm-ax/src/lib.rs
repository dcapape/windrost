//! The wifi cards of Qualcomm from the QCA6390 to the WCN7850, such as the WCN6855 that many laptops
//! bring. They have a whole computer inside, with its own program: it does the search, the encryption,
//! the speeds and what goes in a row, and it is told what to do with messages.
//!
//! They are inside the computer, on PCI Express. It does not depend on who takes care of that: whoever
//! uses it brings a [`Slot`].
//!
//! Adapted from the `qwx` and `qwz` drivers of OpenBSD, copyright (c) 2023 Stefan Sperling and others,
//! copyright (c) The Linux Foundation and Qualcomm Innovation Center, Inc., under the licenses that are
//! in `LICENSE-qwx`, and from the `ath11k` and `ath12k` drivers of Linux, copyright (c) The Linux
//! Foundation and Qualcomm Technologies, Inc., under the licenses that are in `LICENSE-ath11k` and
//! `LICENSE-ath12k`. What changes: it only comes into networks, one at a time; it is looked at instead
//! of interrupting; it never sleeps to save power; it uses neither 802.11ax, nor 802.11be, nor 6 GHz;
//! and a board that its file does not know is not used.

#![no_std]

extern crate alloc;

mod boot;
mod bus;
mod chip;
mod country;
mod driver;
mod engines;
mod files;
mod frames;
mod last;
mod link;
mod messages;
pub mod pci;
mod place;
mod rings;
mod start;
mod talk;
mod wmi;

pub use chip::Chip;
pub use pci::Board;
pub use start::Step;
pub use wifi_card::{Clock, Failure, Gone, Slot};

type Result<T> = wifi_card::Result<T, Gone>;
