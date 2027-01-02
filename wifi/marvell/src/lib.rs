//! The wifi cards of Marvell, now of NXP, whose own chip takes care of the whole of 802.11: it searches,
//! comes into the networks, encrypts and chooses the speeds, and with the computer it only exchanges
//! Ethernet frames, orders and news.
//!
//! They are inside the computer, on PCI Express ([`Chip`]), or outside, on USB ([`usb::Stick`]). It does
//! not depend on who takes care of that: whoever uses it brings a [`Slot`] or a [`usb::Bus`].
//!
//! The rest of the system expects a card that sends and receives the frames of 802.11 as they are. This
//! one does not, so what is in between is translated. What the computer says to come into a network is not
//! sent: it makes the chip come in, with the same elements of security, and the answer is only given when
//! the chip says that it is really in. The keys are agreed on by the computer, as with any other card.
//!
//! WPA3 needs the chip to lend itself to carry the messages of the computer. Only the 88W8997 is offered
//! for that, because the same program is known to do it in another kind of card; nobody has seen it work
//! here. With the others it is not supported: [`Chip::skills`] says so, and if a network asks for it anyway
//! it is refused at once.
//!
//! This is our own code. It is written from a description of how the chips work (their registers, the
//! layouts of what goes through them and the order of the steps), and nothing in it is copied or adapted
//! from another driver. What it does: it only comes into networks, one at a time; it is looked at instead of
//! interrupting; it never sleeps to save power; and it does not speak in 5 GHz or in channels 12 and 13
//! until it hears a network. Nobody has tried it with a real card yet.

#![no_std]

extern crate alloc;

mod cable;
mod card;
mod chip;
mod driver;
mod entry;
mod files;
mod found;
mod keys;
mod orders;
mod packet;
pub mod pci;
mod places;
mod rings;
mod rows;
mod search;
pub mod usb;
mod wireless;

pub use chip::{Chip, Step};
pub use pci::Slot;
pub use wifi_card::{Clock, Failure, Gone};

/// With the error of each bus. That of PCI Express only has one: that the card is gone.
pub type Result<T, E = Gone> = wifi_card::Result<T, E>;
