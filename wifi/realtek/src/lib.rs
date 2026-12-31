//! The wifi cards of Realtek with an RTL8821C or an RTL8822B, which leave to the computer almost
//! everything: the messages with which one comes into a network, the search, and looking after the
//! radio. Their program chooses the speeds, and they encrypt the data on their own.
//!
//! They go by USB, like the RTL8821CU and the RTL8822BU, or inside the computer, by PCI Express, like
//! the RTL8821CE and the RTL8822BE. It does not depend on who takes care of that: whoever uses it
//! brings a [`usb::Bus`] or a [`pci::Slot`].
//!
//! Adapted from the `rtw88` driver of Linux, copyright (c) 2018-2019 Realtek Corporation, under the
//! license that is in `LICENSE-rtw88`. What changes: it only comes into networks, one at a time, with
//! 20 MHz and up to the speeds of 802.11n; it receives without putting frames in order, and because of
//! that it does not let several of them come in a row; it does not save power, and with Bluetooth it
//! only shares the antenna, without taking turns according to what each one is doing.

#![no_std]

extern crate alloc;

mod air;
mod chip;
mod coex;
mod firmware;
mod fuse;
mod link;
mod mac;
mod order;
pub mod pci;
mod power;
mod radio;
mod rtl8821c;
mod rtl8822b;
mod start;
mod strength;
mod tables;
pub mod usb;
mod watch;

pub use chip::Chip;
pub use link::{Link, Queue, Way};
pub use start::Step;
pub use wifi_card::{Clock, Failure};

use wifi_card::Result;

/// Those that are known. Each one is told by the maker and the product that its bus says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Rtl8821c,
    Rtl8822b,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rtl8821c => "Realtek RTL8821C",
            Self::Rtl8822b => "Realtek RTL8822B",
        }
    }

    /// The file that it needs, as it is called in linux-firmware.
    pub fn firmware(self) -> &'static str {
        match self {
            Self::Rtl8821c => "rtw8821c_fw.bin",
            Self::Rtl8822b => "rtw8822b_fw.bin",
        }
    }
}
