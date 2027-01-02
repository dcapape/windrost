//! The wifi cards of Realtek that leave to the computer almost everything: the messages with which one
//! comes into a network, the search, and looking after the radio. Their program chooses the speeds, and
//! they encrypt the data on their own. They are the RTL8821C, RTL8822B, RTL8822C, RTL8723D and
//! RTL8814A, by USB or inside the computer, by PCI Express, and the RTL8812A and RTL8821A, only by USB.
//!
//! It does not depend on who takes care of the bus: whoever uses it brings a [`usb::Bus`] or a
//! [`pci::Slot`], and [`usb::find`] and [`pci::find`] say which one it is.
//!
//! Adapted from the `rtw88` driver of Linux, copyright (c) 2018-2025 Realtek Corporation, and for the
//! RTL8723D also copyright 2024 Fiona Klute, under the license that is in `LICENSE-rtw88`. What
//! changes: it only comes into networks, one at a time. With 802.11ac it uses up to 80 MHz and two
//! streams, also with the four radios of the RTL8814A, and it is never wider than 20 MHz in 2.4 GHz.
//! It does not save power, nor aim at whom it speaks to, nor follow the small differences between its
//! crystal and that of the network. With Bluetooth it takes turns, but it never sends at the same time.
//!
//! The RTL8723B and the RTL8703B, which `rtw88` only knows by SDIO, are not here.

#![no_std]

extern crate alloc;

mod air;
mod chip;
mod coex;
mod driver;
mod firmware;
mod fuse;
mod link;
mod mac;
mod model;
mod older;
mod order;
pub mod pci;
mod power;
mod radio;
mod rtl8723d;
mod rtl8814a;
mod rtl8821c;
mod rtl8822b;
mod rtl8822c;
mod start;
mod strength;
mod tables;
mod turns;
pub mod usb;
mod watch;

pub use chip::Chip;
pub use link::{Link, Queue, Way};
pub use model::Model;
pub use start::Step;
pub use wifi_card::{Clock, Failure};

use wifi_card::Result;
