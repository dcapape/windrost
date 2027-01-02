//! The cards of MediaTek with an MT79xx, inside the computer and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi::apart::need;
use wifi_driver::pci::Board;
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend};
use wifi_mediatek::{Chip, pci, usb};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    match found.is_usb() {
        true => start_usb(found),
        false => start_pci(found),
    }
}

fn start_pci(found: &Found) -> bool {
    /// The MT7927, which gets lost if its connection sleeps.
    const RESTLESS: [u16; 3] = [0x7927, 0x6639, 0x0738];
    let (vendor, product) = found.ids();
    let Some(registers) = pci::registers(vendor, product) else {
        return false;
    };
    let Some(board) = Board::open(found, pci::MEMORY, 0, registers, None) else {
        return false;
    };
    if RESTLESS.contains(&product) {
        board.prepare(need::LINK_AWAKE);
    }
    let make = || Some(Chip::new(pci::Pci::of(board, product)));
    attend(found, make, None)
}

fn start_usb(found: &Found) -> bool {
    let wire = Wire::open(found, 0, usb::ends);
    let Some(wire) = wire else {
        return false;
    };
    let make = || Some(Chip::new(usb::Usb::new(Stick(wire))));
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

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.take()?.map(|(_, data)| data))
    }
}
