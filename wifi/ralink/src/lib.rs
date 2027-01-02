//! Driver of the wifi cards with chips of Ralink, before MediaTek bought it, through USB and through
//! PCI. It is given the way to reach the card and, if it needs it, the file with its program, and it
//! does what the `wifi` crate asks for.
//!
//! Adapted from the `rt2x00` driver of Linux, whose authors are in `LICENSE-rt2x00`, with the license
//! that is there too. What changes: it is used by a single network and only as a guest, in 20 MHz; it
//! does not save power; what arrives is asked for instead of being announced; the frames are encrypted
//! and numbered here, not by the chip; the power is never above what was measured for each card; and
//! the speed of each frame is chosen here.
//!
//! There are three families that have little more than the maker in common: the RT2800, up to 802.11n;
//! before it, the RT73 and the RT61, which are in the module `rt73`; and the first ones, the RT2500 and
//! the RT2400, which are in `rt25` and do not need any program.

#![no_std]

extern crate alloc;

mod adapters;
mod air;
mod baseband;
mod channel;
mod chip;
mod driver;
mod firmware;
mod fuse;
mod link;
mod mac;
mod model;
pub mod pci;
mod radio;
mod rates;
mod rings;
mod rt25;
mod rt73;
mod start;
mod strength;
mod tables;
pub mod usb;
mod watch;

pub use chip::Chip;
pub use link::{Became, INSIDE, Link, Way};
pub use model::{Kind, Model};
pub use start::Step;
use wifi_card::Result;
pub use wifi_card::{Clock, Failure};
