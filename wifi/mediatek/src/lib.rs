//! The wifi cards of MediaTek of the MT7921 family, which leave to the computer the messages with
//! which one comes into a network and do on their own the search, the encryption and the speeds.
//!
//! They go by USB, like the MT7921AU, or inside the computer, by PCI Express, like the MT7920, the
//! MT7921 and the MT7922. The MT7902, the MT7925 and the MT7927 may go in both ways, and the MT7928 only
//! inside. The last three are newer and are spoken to in another way: what is only of them is in
//! `newer`. It does not depend on who takes care of the way: whoever uses it brings a [`usb::Bus`] or a
//! [`pci::Slot`].
//!
//! Adapted from the `mt76` driver of Linux, copyright (c) MediaTek Inc. and Lorenzo Bianconi, under the
//! license that is in `LICENSE-mt76`. What changes: it only comes into networks, one at a time and
//! through a single link, with up to 80 MHz and the speeds of 802.11ac; it looks now and then instead
//! of being interrupted, and it takes note itself of the beacons that are missing.

#![no_std]

extern crate alloc;

mod air;
mod chip;
mod driver;
mod firmware;
mod link;
mod message;
mod newer;
pub mod pci;
mod records;
mod start;
pub mod usb;

pub use chip::Chip;
pub use link::Link;
pub use start::Step;
pub use wifi_card::{Clock, Failure};

use wifi_card::Result;

/// One of those that are known, with the files that it needs, as they are called in linux-firmware.
pub struct Model {
    number: u32,
    pub name: &'static str,
    pub patch: &'static str,
    pub code: &'static str,
    /// Those that it needs besides, in the order in which [`Chip::start_with`] wants them.
    pub more: &'static [&'static str],
    /// It is spoken to in another way: that of the newer ones.
    is_newer: bool,
}

pub const MODELS: [Model; 7] = [
    Model {
        number: 0x7961,
        name: "MediaTek MT7921",
        patch: "WIFI_MT7961_patch_mcu_1_2_hdr.bin",
        code: "WIFI_RAM_CODE_MT7961_1.bin",
        more: &[],
        is_newer: false,
    },
    Model {
        number: 0x7922,
        name: "MediaTek MT7922",
        patch: "WIFI_MT7922_patch_mcu_1_1_hdr.bin",
        code: "WIFI_RAM_CODE_MT7922_1.bin",
        more: &[],
        is_newer: false,
    },
    // It says that it is an MT7921, except in one bit, and is only inside the computer.
    Model {
        number: 0x7920,
        name: "MediaTek MT7920",
        patch: "WIFI_MT7961_patch_mcu_1a_2_hdr.bin",
        code: "WIFI_RAM_CODE_MT7961_1a.bin",
        more: &[],
        is_newer: false,
    },
    Model {
        number: 0x7902,
        name: "MediaTek MT7902",
        patch: "WIFI_MT7902_patch_mcu_1_1_hdr.bin",
        code: "WIFI_RAM_CODE_MT7902_1.bin",
        more: &[],
        is_newer: false,
    },
    // It also has 802.11be, 6 GHz and more width, which are not used yet.
    Model {
        number: 0x7925,
        name: "MediaTek MT7925",
        patch: "mt7925/WIFI_MT7925_PATCH_MCU_1_1_hdr.bin",
        code: "mt7925/WIFI_RAM_CODE_MT7925_1_1.bin",
        more: &[],
        is_newer: true,
    },
    // It may say that it is an MT6639, which is how its maker calls it.
    Model {
        number: 0x7927,
        name: "MediaTek MT7927",
        patch: "mt7927/WIFI_MT6639_PATCH_MCU_2_1_hdr.bin",
        code: "mt7927/WIFI_RAM_CODE_MT6639_2_1.bin",
        more: &[],
        is_newer: true,
    },
    // The patch of the part that it shares with Bluetooth, and the program of its radio.
    Model {
        number: 0x7928,
        name: "MediaTek MT7928",
        patch: "mt7928/WIFI_MT7935_PATCH_MCU_1_1_hdr.bin",
        code: "mt7928/WIFI_RAM_CODE_MT7935_1_1.bin",
        more: &[
            "mt7928/CBMCU_CODE_MT7935_1_1.bin",
            "mt7928/WIFI_MT7935_PHY_RAM_CODE_1_1.bin",
        ],
        is_newer: true,
    },
];
