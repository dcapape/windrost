//! Bluetooth, from what a radio understands (HCI) up to keyboards, mice and loudspeakers.
//!
//! It neither waits nor reads anything on its own: whoever uses it brings what the radio sends and
//! what time it is, and takes what has to be sent. That is why the kernel uses it with real radios and
//! the tests with a made-up one (`simulator`).
//!
//! Written from the public specifications: Bluetooth Core 5.4, and the profiles SDP, HID, HOGP,
//! AVDTP and A2DP.

#![no_std]

extern crate alloc;
#[cfg(feature = "simulator")]
extern crate std;

pub mod avdtp;
pub mod crypto;
pub mod gatt;
pub mod hci;
pub mod hid;
pub mod host;
pub mod l2cap;
pub mod mediatek;
pub mod saved;
pub mod sbc;
pub mod sdp;
#[cfg(feature = "simulator")]
pub mod simulator;
pub mod smp;
pub mod wire;

/// `BTH_ADDR`: the 48 bits of an address, written from the highest one.
pub type Address = u64;

/// The service classes that mean something here, by their short number.
pub mod service {
    pub const SERIAL_PORT: u16 = 0x1101;
    pub const OBJECT_PUSH: u16 = 0x1105;
    pub const HEADSET: u16 = 0x1108;
    pub const AUDIO_SOURCE: u16 = 0x110A;
    pub const AUDIO_SINK: u16 = 0x110B;
    pub const REMOTE_CONTROL: u16 = 0x110E;
    pub const NETWORK_ACCESS_POINT: u16 = 0x1116;
    pub const HANDS_FREE: u16 = 0x111E;
    pub const HUMAN_INTERFACE: u16 = 0x1124;
    /// The same, in the low energy ones.
    pub const HUMAN_INTERFACE_LOW: u16 = 0x1812;
}
