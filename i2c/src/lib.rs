//! What laptops have connected through I2C: the touchpad, finger by finger if it can and otherwise as
//! the mouse that all of them start as, the amplifiers of some loudspeakers, and the touch screen, of
//! which only its reports are carried.
//!
//! It neither maps memory nor waits on its own: whoever uses it gives it the registers. That is why
//! the kernel uses it with real ones and the tests with made-up ones.
//!
//! Written from the public specifications: ACPI, HID over I2C 1.0, HID 1.11 and the datasheet of the
//! amplifiers. The registers of the controller are those that `dwiic` of OpenBSD uses.

#![no_std]

extern crate alloc;

pub mod acpi;
pub mod amplifier;
pub mod controller;
pub mod fingers;
pub mod hid;
pub mod panel;
pub mod report;
pub mod touch;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// What is in the place of the controller is something else, or it is turned off.
    NotTheController(u32),
    /// Someone else is using the bus, or it is stuck.
    Busy,
    /// There is nobody at that address.
    NoAnswer,
    TimedOut,
    /// It answers, but not what the specification says.
    Strange,
    /// It does not have a mouse mode.
    NotAMouse,
    /// It does not start as the amplifiers that are known do: what two of its registers say.
    NotTheAmplifier([u8; 2]),
}

/// Two bytes, the low one first. Whoever calls it knows that they are there.
fn pair(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}
