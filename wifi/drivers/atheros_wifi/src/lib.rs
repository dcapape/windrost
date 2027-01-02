//! The cards of Atheros with an AR9xxx, inside the computer and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi::apart::need;
use wifi_atheros::{Chip, pci, usb};
use wifi_driver::pci::Board;
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend, random_mac};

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
    let registers = pci::registers(model);
    let Some(board) = Board::open(found, pci::MEMORY, pci::WINDOW, registers, None) else {
        return false;
    };
    if found.about.is_express == 0 {
        board.prepare(need::TURNS);
    }
    let make = || Some(Chip::new(pci::Pci::new(board), model, random_mac()));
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

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.0.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
        self.0.take()
    }
}
