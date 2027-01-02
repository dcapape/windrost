//! The cards of Ralink, inside the computer and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi_driver::pci::Board;
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend, random_mac};
use wifi_ralink::{Chip, pci, usb};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    match found.is_usb() {
        true => start_usb(found),
        false => start_pci(found),
    }
}

fn start_pci(found: &Found) -> bool {
    let (vendor, product) = found.ids();
    let Some(model) = pci::find(vendor, product) else {
        return false;
    };
    let (memory, registers) = (pci::memory(model), pci::registers(model));
    let Some(board) = Board::open(found, memory, 0, registers, None) else {
        return false;
    };
    let link = pci::Pci::new(board, found.about.is_express != 0);
    let make = || Some(Chip::new(link, model, random_mac()));
    attend(found, make, None)
}

fn start_usb(found: &Found) -> bool {
    let (vendor, product) = found.ids();
    let Some(model) = usb::find(vendor, product) else {
        return false;
    };
    let wire = Wire::open(found, 0, usb::ends);
    let Some(wire) = wire else {
        return false;
    };
    let make = || Some(Chip::new(usb::Usb::new(Stick(wire)), model, random_mac()));
    attend(found, make, Some(Failure::Gone))
}

struct Stick(Wire);

wifi_driver::clock!(Stick);

impl usb::Bus for Stick {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.0.ask(request, data)
    }

    fn outputs(&self) -> usize {
        self.0.outputs
    }

    fn packet(&self) -> usize {
        self.0.packet
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.0.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.take()?.map(|(_, data)| data))
    }
}
