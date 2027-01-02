//! The wifi cards of Broadcom and Cypress whose own chip takes care of the whole of 802.11: it searches,
//! comes into the networks, encrypts and chooses the speeds, and with the computer it only exchanges
//! Ethernet frames and orders.
//!
//! They are inside the computer, on PCI Express ([`Chip`]), or outside, on USB ([`usb::Stick`]). It does
//! not depend on who takes care of that: whoever uses it brings a [`Slot`] or a [`usb::Bus`].
//!
//! The rest of the system expects a card that sends and receives the frames of 802.11 as they are. This
//! one does not, so what is in between is translated. What the computer says to come into a network is not
//! sent: it makes the chip come in, with the same elements of security, and the answer is only given when
//! the chip says that it is really in. The keys are agreed on by the computer, as with any other card.
//! The chip cannot be lent for WPA3, because its programs only do it on their own and with the password:
//! [`Chip::skills`] says so, and if a network asks for it anyway it is refused at once.
//!
//! Adapted from the `brcmfmac` driver of Linux, copyright (c) Broadcom Corporation and others, under the
//! license that is in `LICENSE-brcmfmac`. What changes: it only comes into networks, one at a time; it is
//! looked at instead of interrupting; it never sleeps to save power; it never moves from one network to
//! another on its own; and it does not speak in 5 GHz or in channels 12 and 13 until it hears a network.

#![no_std]

extern crate alloc;

mod boot;
mod cable;
mod chip;
mod cores;
mod driver;
mod entry;
mod event;
mod files;
mod orders;
pub mod pci;
mod rings;
mod search;
pub mod usb;
mod wireless;

pub use chip::{Chip, Step};
pub use pci::{Board, Computer, Slot};
pub use wifi_card::{Clock, Failure, Gone};

type Result<T, E = Gone> = wifi_card::Result<T, E>;
