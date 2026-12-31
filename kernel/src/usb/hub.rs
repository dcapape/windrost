//! The hubs that are plugged in. What they are told is in the library `usb`.

use super::xhci::{Controller, Failure, Pipe, Result};
use crate::scheduler;
use ::usb::{Place, Speed, Talk, Wrong};

pub struct Hub {
    pub slot: u8,
    pub speed: Speed,
    pub about: ::usb::hub::Hub,
    /// Through where it says what has changed, and in which ports it has been: a bit for each one, and
    /// the first one is the hub itself.
    pub pipe: Pipe,
    pub changed: u32,
}

/// Every one of its ports.
pub const ALL: u32 = 0xFFFE;

impl From<Wrong> for Failure {
    fn from(wrong: Wrong) -> Self {
        match wrong {
            Wrong::Nonsense => Self::Nonsense,
            Wrong::Silent => Self::Silent,
            Wrong::Gone => Self::Gone,
        }
    }
}

/// The way to one of the devices of a controller.
pub struct Way<'a> {
    pub controller: &'a mut Controller,
    pub slot: u8,
}

impl Talk for Way<'_> {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.controller.control(self.slot, request, data)
    }

    fn sleep(&mut self, milliseconds: u64) {
        scheduler::sleep_ms(milliseconds);
    }
}

impl Hub {
    pub fn way<'a>(&self, controller: &'a mut Controller) -> Way<'a> {
        Way {
            controller,
            slot: self.slot,
        }
    }

    /// Where what is in one of its ports is, if the hub is there.
    pub fn place(&self, hub: &Place, port: u8) -> Option<Place> {
        hub.inside(port, self.slot, self.speed)
    }

    /// Takes what it has said. It says it until it is told that it is known, so it may be repeated.
    pub fn listen(&mut self, controller: &mut Controller) -> Result {
        while let Some(data) = self.pipe.receive(controller)? {
            for (at, byte) in data.iter().take(4).enumerate() {
                self.changed |= u32::from(*byte) << (at * 8);
            }
        }
        Ok(())
    }
}
