//! The wifi cards of Intel: the families of the AX200 and the AX201, and of the AX210 and the AX211,
//! which leave to the computer the messages with which one comes into a network and do on their own the
//! search, the encryption and the speeds. They go inside the computer, by PCI Express; the AX201 and
//! the AX211 have their half in the processor's own chip, with another radio.
//!
//! The second family is started in another way, with a loader and with a second file, and its rings and
//! what is said of each frame are longer. The rest is the same. The next ones, which are the last of
//! the AX211, the BE200 and the BE201, are told of a network in several orders instead of
//! in one, which are in [`apart`]; and the BE ones, besides, wake up in another way. What is different in
//! those from before the AX200 is in [`old`].
//!
//! It does not depend on who takes care of the slot: whoever uses it brings a [`Slot`].
//!
//! Adapted from the `iwx` driver of OpenBSD, under the licenses that are in `LICENSE-iwx`, and for what
//! that one does not know, from the `iwlwifi` driver of Linux, under its BSD license. What changes: it
//! only comes into networks, one at a time, up to the speeds of 802.11ac with 80 MHz. Those from before
//! the AX200 stay in 20 MHz and in 802.11n, and without frames in a row.

#![no_std]

extern crate alloc;

mod air;
mod apart;
mod card;
mod chip;
mod driver;
mod firmware;
mod old;
mod orders;
mod power;
mod start;

pub use card::{ALIGNMENT, MEMORY};
pub use chip::Chip;
pub use start::Step;
pub use wifi_card::{Clock, Failure, Gone, Slot};

type Result<T> = wifi_card::Result<T, Gone>;

/// One of those that are known, with the files that it needs, as they are called in linux-firmware.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Model {
    pub name: &'static str,
    /// Its program.
    pub file: &'static str,
    /// And what its radio is told besides, if it is one of those that need it.
    pub more: Option<&'static str>,
}

/// What is known of a card by its product.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Kind {
    /// It is of the family of the AX210 and the AX211, or a later one.
    is_new: bool,
    /// Its program is told the card, the network and the access point apart, each in its own order.
    is_apart: bool,
    /// It is one of the BE ones, which wake up in another way.
    is_newest: bool,
    /// How long its clock takes, in µs.
    clock: u32,
    /// `None` if it is whole in its slot.
    inside: Option<Inside>,
    /// It is from before the AX200.
    old: Option<old::Old>,
}

impl Kind {
    /// The programs of the AX210 and the AX211 that are used have different orders for the queues and
    /// for the keys. Those before and after them have the same ones.
    fn has_other_orders(&self) -> bool {
        self.is_new && !self.is_apart
    }
}

/// How the half of a card that is in the processor's own chip is woken up.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Inside {
    /// How much it has to wait, as its program knows it.
    delay: u32,
    /// Its clock can also start in another faster way.
    is_quick: bool,
    /// The processor keeps for it a part of the memory that nobody else sees.
    has_own_memory: bool,
}

/// `None` if a card with that maker and product is not one of these.
fn find(vendor: u16, product: u16) -> Option<Kind> {
    const INTEL: u16 = 0x8086;
    let kind = |is_new, clock, inside| {
        Some(Kind {
            is_new,
            clock,
            inside,
            ..Kind::default()
        })
    };
    let apart = |is_newest, clock, inside| {
        Some(Kind {
            is_new: true,
            is_apart: true,
            is_newest,
            clock,
            inside,
            old: None,
        })
    };
    let inside = |delay, is_quick, has_own_memory| {
        Some(Inside {
            delay,
            is_quick,
            has_own_memory,
        })
    };
    match product {
        _ if vendor != INTEL => None,
        0x2723 => kind(false, 0, None),
        0x02F0 | 0x06F0 => kind(false, 500, inside(1, false, false)),
        0x34F0 | 0x3DF0 | 0x4DF0 => kind(false, 1820, inside(3, false, false)),
        0x43F0 | 0xA0F0 => kind(false, 12000, inside(2, true, false)),
        0x2725 => kind(true, 500, None),
        0x7AF0 | 0x7F70 => kind(true, 500, inside(1, false, false)),
        0x51F0 | 0x54F0 => kind(true, 12000, inside(2, true, false)),
        0x51F1 | 0x7A70 => kind(true, 12000, inside(2, true, true)),
        0x2729 | 0x7E40 => apart(false, 0, inside(0, false, false)),
        0x272B => apart(true, 12000, None),
        0xA840 | 0x4D40 => apart(true, 12000, inside(2, true, false)),
        _ => old::find(product),
    }
}

/// Whether a card with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    find(vendor, product).is_some()
}

/// How much there is of the registers of the one that has that product.
pub fn registers(product: u16) -> u64 {
    const EARLY: u64 = 0x2000;
    let old = old::find(product).and_then(|kind| kind.old);
    match old {
        Some(old) if old.age < old::Age::Fourth => EARLY,
        _ => card::REGISTERS,
    }
}

/// The radio that sends one thing at a time, although it has two antennas.
const WITH_ONE: u32 = 0x10C;

fn radio_of(register: u32) -> u32 {
    register >> 12 & 0xFFF
}

/// Which chip it is, besides its radio.
fn chip_of(revision: u32) -> u32 {
    revision >> 4 & 0xFFF
}

/// The half in the processor of the BE ones, when it is in one for computers that are carried around.
const LATER_HALF: u32 = 0x4B;

/// Which one it is, from what its registers say. `None` if it is not known.
fn model(kind: Kind, revision: u32, radio: u32) -> Option<Model> {
    const FIRST: u32 = 0x33;
    const SECOND: u32 = 0x35;
    const THIRD_STEP: u32 = 2;
    let one = |name, file| {
        Some(Model {
            name,
            file,
            more: None,
        })
    };
    if let Some(old) = kind.old {
        return Some(old.model(kind.inside.is_none(), revision, radio));
    }
    if kind.is_apart {
        return apart_model(chip_of(revision), radio);
    }
    if kind.is_new {
        return new_model(chip_of(revision), radio);
    }
    if kind.inside.is_none() {
        return one("Intel AX200", "iwlwifi-cc-a0-77.ucode");
    }
    let (name, is_old) = older_radio(radio)?;
    let file = match (chip_of(revision), revision & 3, is_old) {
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

/// The radio is another chip, and it can be from a family before that of the processor. Says what the
/// two together are called, and whether it is from before the AX200.
fn older_radio(radio: u32) -> Option<(&'static str, bool)> {
    Some(match radio_of(radio) {
        0x10A => ("Intel AX201", false),
        WITH_ONE => ("Intel AX101", false),
        0x105 => ("Intel 9560", true),
        0x108 => ("Intel 9461", true),
        _ => return None,
    })
}

/// The radio of the AX210 and the AX211.
const NEW_RADIO: u32 = 0x10D;
/// What the radio says if it can be in two bands at the same time.
const IS_DOUBLE: u32 = 1 << 28;

fn new_model(chip: u32, radio: u32) -> Option<Model> {
    const WHOLE: u32 = 0x42;
    /// The second one is of the computers that are carried around.
    const HALVES: [u32; 2] = [0x37, 0x43];
    let one = |name, file, more| Some(Model { name, file, more });
    let is_double = radio & IS_DOUBLE != 0;
    match radio_of(radio) {
        NEW_RADIO if chip == WHOLE => one(
            "Intel AX210",
            "iwlwifi-ty-a0-gf-a0-72.ucode",
            Some("iwlwifi-ty-a0-gf-a0.pnvm"),
        ),
        _ if !HALVES.contains(&chip) => None,
        NEW_RADIO if is_double => one(
            "Intel AX411",
            "iwlwifi-so-a0-gf4-a0-72.ucode",
            Some("iwlwifi-so-a0-gf4-a0.pnvm"),
        ),
        NEW_RADIO => one(
            "Intel AX211",
            "iwlwifi-so-a0-gf-a0-72.ucode",
            Some("iwlwifi-so-a0-gf-a0.pnvm"),
        ),
        _ => match older_radio(radio)? {
            (name, false) => one(name, "iwlwifi-so-a0-hr-b0-72.ucode", None),
            (name, true) => one(name, "iwlwifi-so-a0-jf-b0-72.ucode", None),
        },
    }
}

/// Those that are told of a network in several orders. Only the chips that were sold have a program.
fn apart_model(chip: u32, radio: u32) -> Option<Model> {
    const FIRST: u32 = 0x44;
    const WHOLE: u32 = 0x47;
    const HALVES: [u32; 2] = [0x46, LATER_HALF];
    const NEWEST_RADIO: u32 = 0x112;
    let one = |name, file, more| Some(Model { name, file, more });
    let is_double = radio & IS_DOUBLE != 0;
    match (chip, radio_of(radio)) {
        (FIRST, NEW_RADIO) if is_double => one(
            "Intel AX411",
            "iwlwifi-ma-b0-gf4-a0-89.ucode",
            Some("iwlwifi-ma-b0-gf4-a0.pnvm"),
        ),
        (FIRST, NEW_RADIO) => one(
            "Intel AX211",
            "iwlwifi-ma-b0-gf-a0-89.ucode",
            Some("iwlwifi-ma-b0-gf-a0.pnvm"),
        ),
        (FIRST, _) => match older_radio(radio)? {
            (name, false) => one(name, "iwlwifi-ma-b0-hr-b0-89.ucode", None),
            _ => None,
        },
        (WHOLE, NEWEST_RADIO) => one(
            "Intel BE200",
            "iwlwifi-gl-c0-fm-c0-92.ucode",
            Some("iwlwifi-gl-c0-fm-c0.pnvm"),
        ),
        _ if !HALVES.contains(&chip) => None,
        (_, NEWEST_RADIO) => one(
            "Intel BE201",
            "iwlwifi-bz-b0-fm-c0-93.ucode",
            Some("iwlwifi-bz-b0-fm-c0.pnvm"),
        ),
        (_, NEW_RADIO) if !is_double => one(
            "Intel AX211",
            "iwlwifi-bz-b0-gf-a0-92.ucode",
            Some("iwlwifi-bz-b0-gf-a0.pnvm"),
        ),
        _ => match older_radio(radio)? {
            (name, false) => one(
                name,
                "iwlwifi-bz-b0-hr-b0-93.ucode",
                Some("iwlwifi-bz-b0-hr-b0.pnvm"),
            ),
            _ => None,
        },
    }
}
