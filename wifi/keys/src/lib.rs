//! What the password of a wifi network becomes: the keys of WPA2 and WPA3, and the messages in which
//! the network and this computer show each other that they know it.
//!
//! It goes apart from `wifi`, which the kernel uses, because it needs other people's libraries, and
//! the kernel has none. It neither sends nor waits: it is given what arrives and says what to answer.
//!
//! Written from the standard, IEEE 802.11-2020, and tested with its published examples.

#![no_std]

extern crate alloc;

#[cfg(feature = "simulator")]
pub mod access_point;
pub mod crypto;
pub mod guest;
pub mod handshake;
#[cfg(feature = "simulator")]
pub mod network;
pub mod sae;

pub use wifi::Mac;
pub use wifi::security::Method;
