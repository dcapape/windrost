//! The USB adapters with an MT7601U, of MediaTek.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend, random_mac};
use wifi_mediatek_7601::{Bus, Chip, ends};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    let wire = Wire::open(found, 0, ends);
    let Some(wire) = wire else {
        return false;
    };
    let make = || Some(Chip::new(Stick(wire), random_mac()));
    attend(found, make, Some(Failure::Gone))
}

struct Stick(Wire);

wifi_driver::clock!(Stick);

impl Bus for Stick {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.0.ask(request, data)
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.0.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
        self.0.take()
    }
}
