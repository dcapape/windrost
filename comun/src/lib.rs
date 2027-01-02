//! What the kernel, the system DLLs and the test programs share.

#![no_std]

pub mod access;
pub mod audit;
// The kernel uses the ones from its own target.
#[cfg(windows)]
pub mod crt;
pub mod date;
pub mod device;
pub mod driver;
pub mod etl;
pub mod firewall;
pub mod firmware_variable;
pub mod font;
pub mod holes;
pub mod keeper;
pub mod keyboard;
pub mod language;
pub mod libraries;
pub mod lpc;
pub mod mof;
pub mod mouse;
pub mod nation;
pub mod notification;
pub mod nt;
pub mod pointer;
pub mod privilege;
pub mod profile;
pub mod random;
pub mod redirector;
pub mod service;
pub mod sort;
pub mod trace;
pub mod transaction;
pub mod unwind;
pub mod usb;
#[cfg(windows)]
pub mod user;
pub mod utf7;
pub mod window;
pub mod wow64;
pub mod zone;

/// The name of the computer.
pub const COMPUTER: &str = "WINDROST";
