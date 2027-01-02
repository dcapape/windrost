//! Driver of the MediaTek wifi cards before the MT7615, those of the MT76x2 family, through USB and
//! through PCI. It is given the way to reach the card and the two files with its program, and it does
//! what the `wifi` crate asks for.
//!
//! Adapted from the `mt76` driver of Linux, whose authors are in `LICENSE-mt76`, with the license that
//! is there too. What changes: it is used by a single network and only as a guest; it does not save
//! power; what arrives is asked for instead of being announced; the frames are encrypted and numbered
//! here, not by the chip; and the speed of each frame is chosen here.
//!
//! The MT76x0 are close relatives. What they share with the others, and how their program comes in, is
//! from the same files of Linux. How they are turned on, their registers, their radio and what is
//! written in them is only, in Linux, with a license that does not allow it to be used here: all of
//! that, which is in `x0`, is adapted from the driver of the manufacturer for the MT7610U, whose notice
//! and license are in `LICENSE-mt7610u`. Its tables were taken out of it with a program.

#![no_std]

extern crate alloc;

mod air;
mod chip;
mod driver;
mod firmware;
mod fuse;
mod link;
mod mac;
mod order;
pub mod pci;
mod radio;
mod rates;
mod start;
mod tables;
pub mod usb;
mod x0;

pub use chip::Chip;
pub use firmware::{NAMES, Program};
pub use link::{Answer, CONFIG, INSIDE, Link, Order, Way};
pub use start::Step;
use wifi_card::Result;
pub use wifi_card::{Clock, Failure};

/// Which family a card is of, by its maker and product. The chip says the rest when it is asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    /// The MT7602, the MT7612, the MT7632 and the MT7662. All of them need the files of [`NAMES`].
    Mt76x2,
    /// The MT7610, and by PCI also the MT7630 and the MT7650. Each one needs a single file, which
    /// [`Chip::names`] says.
    Mt76x0,
}
