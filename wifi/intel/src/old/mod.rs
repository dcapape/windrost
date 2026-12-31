//! The cards from before the AX200: from the 7260 to the 9560. What they are told is almost the same,
//! but not how: the computer writes their program inside them, piece by piece, and starts their rings;
//! they need two programs, one that measures the radio and the one that is used afterwards; and it is
//! the computer that chooses the speeds and that keeps the count of what it encrypts.
//!
//! Adapted from the `iwm` driver of OpenBSD, under the licenses that are in `LICENSE-iwx`.

pub mod air;
pub mod chip;
pub mod firmware;
pub mod orders;
mod power;
mod rings;
pub mod speeds;
mod start;

pub use chip::Own;
pub use rings::FRAMES;

use crate::{Inside, Kind, Model, older_radio};

/// The families, from the oldest one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Age {
    /// The 7260 and the 3160.
    First,
    /// The 7265, the 3165 and the 3168, which are almost the same.
    Second,
    /// The 8260 and the 8265, which have a second processor.
    Third,
    /// The 9260 and the 9560, whose ring of what arrives is already that of the AX200.
    Fourth,
}

/// What is known of one of these by its product.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Old {
    pub age: Age,
    name: &'static str,
    file: &'static str,
    /// It has the good correction of errors.
    pub corrects: bool,
    /// Its radio uses the clock of the processor.
    pub shares_clock: bool,
    /// It keeps the channels where it can be in a place of its own.
    pub has_channels_apart: bool,
}

pub fn find(product: u16) -> Option<Kind> {
    let old = |age, name, file, corrects| Old {
        age,
        name,
        file,
        corrects,
        shares_clock: false,
        has_channels_apart: false,
    };
    let kind = |old| Kind {
        old: Some(old),
        ..Kind::default()
    };
    let inside = |clock, shares_clock| {
        const FILE: &str = "iwlwifi-9000-pu-b0-jf-b0-46.ucode";
        let old = old(Age::Fourth, "Intel 9560", FILE, true);
        Kind {
            clock,
            inside: Some(Inside {
                delay: 0,
                is_quick: false,
                has_own_memory: false,
            }),
            old: Some(Old {
                shares_clock,
                ..old
            }),
            ..Kind::default()
        }
    };
    let first = |name, file| kind(old(Age::First, name, file, false));
    let second = |name, file, corrects| kind(old(Age::Second, name, file, corrects));
    let third = |name, file| kind(old(Age::Third, name, file, true));
    Some(match product {
        0x08B1 | 0x08B2 => first("Intel 7260", "iwlwifi-7260-17.ucode"),
        0x08B3 | 0x08B4 => first("Intel 3160", "iwlwifi-3160-17.ucode"),
        0x3165 | 0x3166 => second("Intel 3165", LATER_7265, false),
        0x24FB => {
            let own = old(Age::Second, "Intel 3168", "iwlwifi-3168-29.ucode", false);
            kind(Old {
                has_channels_apart: true,
                ..own
            })
        }
        0x095A | 0x095B => second("Intel 7265", "iwlwifi-7265-17.ucode", true),
        0x24F3..=0x24F6 => third("Intel 8260", "iwlwifi-8000C-36.ucode"),
        0x24FD => third("Intel 8265", "iwlwifi-8265-36.ucode"),
        0x2526 | 0x271B | 0x271C => {
            const FILE: &str = "iwlwifi-9260-th-b0-jf-b0-46.ucode";
            kind(old(Age::Fourth, "Intel 9260", FILE, true))
        }
        0x30DC => inside(2820, false),
        0x31DC => inside(670, true),
        0x9DF0 | 0xA370 => inside(650, false),
        _ => return None,
    })
}

/// The 7265 of the second batch and the 3165 use the same one.
const LATER_7265: &str = "iwlwifi-7265D-29.ucode";

impl Old {
    /// Whether its registers and its power are those of the first two families.
    pub fn is_early(&self) -> bool {
        self.age < Age::Third
    }

    pub fn model(&self, is_whole: bool, revision: u32, radio: u32) -> Model {
        /// The 7265 of the second batch, which has the same product.
        const LATER: u32 = 0x210;
        const FIRST_7265: &str = "iwlwifi-7265-17.ucode";
        let is_later = self.file == FIRST_7265 && revision & 0xFFF0 == LATER;
        // The radio of the half that is in the processor's chip can be another one.
        let known = (!is_whole).then(|| older_radio(radio)).flatten();
        Model {
            name: match known {
                Some((name, true)) => name,
                _ => self.name,
            },
            file: if is_later { LATER_7265 } else { self.file },
            more: None,
        }
    }
}
