//! The touchpads of laptops that are connected through I2C, in the mode in which all of them start:
//! as a mouse.
//!
//! It neither maps memory nor waits on its own: whoever uses it gives it the registers. That is why
//! the kernel uses it with real ones and the tests with made-up ones.
//!
//! Written from the public specifications: ACPI, HID over I2C 1.0 and HID 1.11. The registers of the
//! controller are those that `dwiic` of OpenBSD uses.

#![no_std]

extern crate alloc;

pub mod acpi;
pub mod controller;
pub mod panel;
pub mod report;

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
}

/// Two bytes, the low one first. Whoever calls it knows that they are there.
fn pair(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}
