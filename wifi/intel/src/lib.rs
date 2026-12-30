//! The wifi cards of Intel of the family of the AX200 and the AX201, which leave to the computer the
//! messages with which one comes into a network and do on their own the search, the encryption and the
//! speeds. They go inside the computer, by PCI Express; the AX201 has its half in the processor's own
//! chip, with another radio.
//!
//! It does not depend on who takes care of the slot: whoever uses it brings a [`Slot`].
//!
//! Adapted from the `iwx` driver of OpenBSD, under the licenses that are in `LICENSE-iwx`. What
//! changes: it only comes into networks, one at a time, with 20 MHz and up to the speeds of 802.11n;
//! it receives without putting frames in order, and because of that it does not let several of them
//! come in a row.

#![no_std]

extern crate alloc;

mod air;
mod card;
mod chip;
mod firmware;
mod orders;
mod power;
mod start;

pub use card::{ALIGNMENT, MEMORY, REGISTERS};
pub use chip::Chip;
pub use start::Step;
pub use wifi_card::{Clock, Failure, Gone, Slot};

type Result<T> = wifi_card::Result<T, Gone>;

/// One of those that are known, with the file that it needs, as it is called in linux-firmware.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Model {
    pub name: &'static str,
    pub file: &'static str,
}

/// How the half of a card that is in the processor's own chip is woken up.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Inside {
    /// How much it has to wait, as its program knows it, and how long its clock takes, in µs.
    delay: u32,
    clock: u32,
    /// Its clock can also start in another faster way.
    is_quick: bool,
}

/// `None` if a card with that maker and product is not one of these, and otherwise what is known of it
/// if it is not whole in its slot.
fn find(vendor: u16, product: u16) -> Option<Option<Inside>> {
    const INTEL: u16 = 0x8086;
    let inside = |delay, clock, is_quick| {
        Some(Some(Inside {
            delay,
            clock,
            is_quick,
        }))
    };
    match product {
        _ if vendor != INTEL => None,
        0x2723 => Some(None),
        0x02F0 | 0x06F0 => inside(1, 500, false),
        0x34F0 | 0x3DF0 | 0x4DF0 => inside(3, 1820, false),
        0x43F0 | 0xA0F0 => inside(2, 12000, true),
        _ => None,
    }
}

/// Whether a card with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    find(vendor, product).is_some()
}

/// The radio that sends one thing at a time, although it has two antennas.
const WITH_ONE: u32 = 0x10C;

fn radio_of(register: u32) -> u32 {
    register >> 12 & 0xFFF
}

/// Which one it is, from what its registers say. `None` if it is not known.
fn model(inside: Option<Inside>, revision: u32, radio: u32) -> Option<Model> {
    const FIRST: u32 = 0x33;
    const SECOND: u32 = 0x35;
    const THIRD_STEP: u32 = 2;
    let one = |name, file| Some(Model { name, file });
    if inside.is_none() {
        return one("Intel AX200", "iwlwifi-cc-a0-77.ucode");
    }
    // The radio is another chip, and it can be from the previous family.
    let (name, is_old) = match radio_of(radio) {
        0x10A => ("Intel AX201", false),
        WITH_ONE => ("Intel AX101", false),
        0x105 => ("Intel 9560", true),
        0x108 => ("Intel 9461", true),
        _ => return None,
    };
    let file = match (revision >> 4 & 0xFFF, revision & 3, is_old) {
        (SECOND, _, false) => "iwlwifi-QuZ-a0-hr-b0-77.ucode",
        (SECOND, _, true) => "iwlwifi-QuZ-a0-jf-b0-77.ucode",
        (FIRST, THIRD_STEP, false) => "iwlwifi-Qu-c0-hr-b0-77.ucode",
        (FIRST, THIRD_STEP, true) => "iwlwifi-Qu-c0-jf-b0-77.ucode",
        (FIRST, _, false) => "iwlwifi-Qu-b0-hr-b0-77.ucode",
        (FIRST, _, true) => "iwlwifi-Qu-b0-jf-b0-77.ucode",
        _ => return None,
    };
    one(name, file)
}
