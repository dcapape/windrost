//! The wifi 6 cards of Realtek, the RTL8851B, RTL8852A, RTL8852B, RTL8852BT and RTL8852C, and one of
//! wifi 7, the RTL8922A, inside the computer, by PCI Express, and all but the RTL8852BT also by USB. They leave to the computer the
//! messages with which one comes into a network, the search, and all that the radio needs to work well;
//! their program chooses the speeds and puts frames together.
//!
//! It does not depend on who takes care of the bus: whoever uses it brings a [`usb::Bus`] or a
//! [`pci::Slot`], and [`usb::find`] and [`pci::find`] say which one it is.
//!
//! Adapted from the `rtw89` driver of Linux, copyright (c) 2019-2026 Realtek Corporation, under the
//! license that is in `LICENSE-rtw89`. The registers of each model, and the calibrations of its radios,
//! are in `mac`, `phy`, `names`, `parts` and the modules with the name of a model: a small program
//! has made them from that C, a function at a time. The rest is written by hand.
//!
//! What changes: it only comes into networks, one at a time, and it speaks as 802.11n and 802.11ac, not
//! as 802.11ax or 802.11be, in 2.4 and 5 GHz and with up to 80 MHz, and in 2.4 GHz never with more than 20. It
//! encrypts and decrypts in the computer. It does not save power. Without a network, and in one of 5 GHz, the
//! Bluetooth of the same card can use the antennas too; in the rest it has to wait, and with the
//! RTL8922A, always. Its powers are those that are allowed
//! everywhere, without those that each country adds.
//!
//! That of wifi 7 is of another generation: its registers, its orders and what goes before each frame
//! are others. What is only for it is in `seven`, `mac_be` and `phy_be`. It has two halves, which could
//! be in two networks at once, and only the first one is used. Its program calibrates the radio.

#![no_std]

extern crate alloc;

mod air;
mod card;
mod chip;
mod driver;
mod firmware;
mod fuse;
mod link;
mod mac;
mod mac_be;
mod model;
mod names;
mod order;
mod parts;
pub mod pci;
mod phy;
mod phy_be;
mod power;
mod radio;
mod rtl8851b;
mod rtl8852a;
mod rtl8852b;
mod rtl8852bt;
mod rtl8852c;
mod rtl8922a;
mod seven;
mod signal;
mod start;
mod tables;
pub mod usb;
mod watch;

pub use chip::Chip;
pub use link::{Link, Queue, Way};
pub use model::Model;
pub use start::Step;
pub use wifi_card::{Clock, Failure};

use wifi_card::Result;
