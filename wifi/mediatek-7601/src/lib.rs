//! Driver of the MediaTek MT7601U, a chip that is in many of the cheapest USB adapters: 802.11n, only
//! in 2.4 GHz and with one antenna. It is given the way to reach the card and the file with its
//! program, and it does what the `wifi` crate asks for.
//!
//! Adapted from the `mtw` driver of OpenBSD, whose authors are in `LICENSE-mtw`, with the license that
//! is there too. What changes: it is used by a single network and only as a guest; what arrives is
//! asked for instead of being announced; the frames are encrypted and numbered here, not by the chip;
//! it also speaks with the speeds of 802.11n, which that driver does not use; and the program of the
//! chip is asked whether it has already done what it is told.
//!
//! Linux has another driver, but its license does not allow it to be used here. Nothing is from it.

#![no_std]

extern crate alloc;

mod air;
mod chip;
mod driver;
mod firmware;
mod fuse;
mod mac;
mod order;
mod radio;
mod rates;
mod start;
mod tables;
mod usb;

pub use chip::Chip;
pub use firmware::NAME;
pub use start::Step;
pub use usb::{Bus, INPUTS, OUTPUTS, RECEIVED, ends, is_one};
use wifi_card::Result;
pub use wifi_card::{Clock, Failure};
