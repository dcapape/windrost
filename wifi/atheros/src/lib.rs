//! The wifi cards of Atheros with an AR9xxx, which leave to the computer almost everything: they have no
//! program of their own, so whoever uses them adjusts the radio, reads what each board has written
//! inside, chooses the speeds and listens to how much noise there is.
//!
//! They go inside the computer, by PCI Express or the old PCI, except the AR9271 and those behind an AR7010,
//! which go by USB and have a small computer that needs a program: with it, that one takes care of the
//! speeds and of the turns, and the radio is still adjusted from here. It does not depend on who takes care of reaching them: whoever uses
//! it brings a [`pci::Slot`] or a [`usb::Bus`].
//!
//! Adapted from the `ath9k` driver of Linux, copyright (c) 2008-2011 Atheros Communications Inc., under
//! the license that is in `LICENSE-ath9k`. What changes: it only comes into networks, one at a time,
//! with 20 MHz and up to the speeds of 802.11n; it encrypts here and not in the chip; it chooses the
//! speeds in its own way; and it does not save power.

#![no_std]

extern crate alloc;

mod air;
mod ani;
mod board;
mod calibration;
mod chip;
mod driver;
mod ini;
mod link;
mod mci;
mod noise;
mod old;
pub mod pci;
mod phy;
mod power;
mod queue;
mod radio;
mod rates;
mod registers;
mod reset;
mod retention;
mod row;
mod spur;
mod start;
mod tables;
pub mod usb;
mod written;

pub use chip::Chip;
pub use link::{Answer, Arrival, Link, Outcome, Outgoing, Part, Partner, Way};
pub use start::Step;
pub use wifi_card::{Clock, Failure};

use wifi_card::Result;

/// Those that are known.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Ar5416,
    /// An AR5416 that goes by PCI Express.
    Ar5418,
    Ar9160,
    Ar9280,
    Ar9285,
    /// An AR9285 without 802.11n.
    Ar2427,
    Ar9287,
    Ar9271,
    /// An AR9280 that goes by USB, behind an AR7010.
    Ar9280Usb,
    /// And an AR9287.
    Ar9287Usb,
    Ar9300,
    Ar9580,
    Ar9485,
    Ar9462,
    Ar9565,
}

impl Model {
    /// Those that are not inside the computer.
    pub(crate) fn is_usb(self) -> bool {
        matches!(self, Self::Ar9271 | Self::Ar9280Usb | Self::Ar9287Usb)
    }

    /// The chip with the radio.
    pub(crate) fn chip(self) -> Self {
        match self {
            Self::Ar9280Usb => Self::Ar9280,
            Self::Ar9287Usb => Self::Ar9287,
            other => other,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ar5416 => "Atheros AR5416",
            Self::Ar5418 => "Atheros AR5418",
            Self::Ar9160 => "Atheros AR9160",
            Self::Ar9280 => "Atheros AR9280",
            Self::Ar9285 => "Atheros AR9285",
            Self::Ar2427 => "Atheros AR2427",
            Self::Ar9287 => "Atheros AR9287",
            Self::Ar9271 => "Atheros AR9271",
            Self::Ar9280Usb => "Atheros AR7010 with AR9280",
            Self::Ar9287Usb => "Atheros AR7010 with AR9287",
            Self::Ar9300 => "Atheros AR9300",
            Self::Ar9580 => "Atheros AR9580",
            Self::Ar9485 => "Atheros AR9485",
            Self::Ar9462 => "Atheros AR9462",
            Self::Ar9565 => "Atheros AR9565",
        }
    }
}

/// Which chip it is, and which time it was made: some of them came out with mistakes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Kind {
    /// The chip with the radio, whatever there is in front of it.
    pub model: Model,
    pub revision: u8,
    /// Whether it goes by PCI Express, or by the old PCI.
    pub is_express: bool,
    pub is_usb: bool,
}

impl Kind {
    /// Before the chip has said anything.
    fn expected(model: Model) -> Self {
        Self {
            model: model.chip(),
            revision: 0,
            is_express: !model.is_usb(),
            is_usb: model.is_usb(),
        }
    }

    /// The one that everyone else knows.
    fn announced(self) -> Model {
        match (self.model, self.is_usb) {
            (Model::Ar9280, true) => Model::Ar9280Usb,
            (Model::Ar9287, true) => Model::Ar9287Usb,
            (model, _) => model,
        }
    }

    /// The AR7010 is in front of the chip.
    pub(crate) fn is_behind(self) -> bool {
        self.is_usb && !self.is_9271()
    }

    /// From what the chip says of itself. Only those that `ath9k` has numbers for.
    fn of(value: u32) -> Option<Self> {
        const IS_NEW: u32 = 0xFF;
        const GOES_BY_PCI: u32 = 1 << 13;
        if value & 0xFF != IS_NEW {
            // The first ones have less place for it.
            let model = match value >> 4 & 0xF {
                0xC => Model::Ar5418,
                0xD => Model::Ar5416,
                _ => return None,
            };
            return Some(Self {
                model,
                revision: (value & 7) as u8,
                is_express: model == Model::Ar5418,
                is_usb: false,
            });
        }
        let revision = (value >> 8 & 0xF) as u8;
        let model = match ((value & 0xFFFC_0000) >> 12, revision) {
            (0x040, _) => Model::Ar9160,
            (0x080, 1..) => Model::Ar9280,
            (0x0C0, 2..) => Model::Ar9285,
            (0x140, _) => Model::Ar9271,
            (0x180, 1..) => Model::Ar9287,
            (0x1C0, 2 | 3) => Model::Ar9300,
            (0x1C0, 4..) => Model::Ar9580,
            (0x240, 1..) => Model::Ar9485,
            (0x280, 2 | 3) => Model::Ar9462,
            (0x2C0, 0..=2) => Model::Ar9565,
            _ => return None,
        };
        Some(Self {
            model,
            revision,
            is_express: value & GOES_BY_PCI == 0,
            is_usb: false,
        })
    }

    /// How the last ones of the AR9285 are known: the chip only says it of its radio.
    pub(crate) const LATER_9285: u8 = 0x80;

    /// Those that came before the AR9300.
    pub(crate) fn is_old(self) -> bool {
        self.has_small_board() || self.has_whole_board() || self.model == Model::Ar9287
    }

    /// The AR5418 is one of them too.
    pub(crate) fn is_5416(self) -> bool {
        matches!(self.model, Model::Ar5416 | Model::Ar5418)
    }

    /// Those that came before the AR9280, with the radio in another chip.
    pub(crate) fn has_radio_outside(self) -> bool {
        self.is_5416() || self.model == Model::Ar9160
    }

    /// Those whose boards have everything written.
    pub(crate) fn has_whole_board(self) -> bool {
        self.has_radio_outside() || self.model == Model::Ar9280
    }

    /// The AR2427 is one of them too.
    pub(crate) fn is_9285(self) -> bool {
        matches!(self.model, Model::Ar9285 | Model::Ar2427)
    }

    pub(crate) fn is_9285e(self) -> bool {
        self.is_9285() && self.revision == Self::LATER_9285
    }

    /// The one that has everything in one chip, USB too.
    pub(crate) fn is_9271(self) -> bool {
        self.model == Model::Ar9271
    }

    /// Those with one antenna, whose boards have little written.
    pub(crate) fn has_small_board(self) -> bool {
        self.is_9285() || self.is_9271()
    }

    /// The last ones of the AR9287 have a queue between the part of the signal and the rest, which then go
    /// each one with its own clock.
    pub(crate) fn has_queue_between(self) -> bool {
        self.model == Model::Ar9287 && self.revision >= 3
    }

    /// The AR9580 is one of them too.
    fn is_9300(self) -> bool {
        matches!(self.model, Model::Ar9300 | Model::Ar9580)
    }

    /// Without the AR9580.
    fn is_9300_itself(self) -> bool {
        self.model == Model::Ar9300
    }

    fn is_9485(self) -> bool {
        self.model == Model::Ar9485
    }

    fn is_9462(self) -> bool {
        self.model == Model::Ar9462
    }

    fn is_9565(self) -> bool {
        self.model == Model::Ar9565
    }

    /// Those that have Bluetooth in the same chip, with which they speak.
    fn has_bluetooth(self) -> bool {
        self.is_9462() || self.is_9565()
    }
}
