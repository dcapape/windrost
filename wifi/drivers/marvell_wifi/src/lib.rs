//! The cards of Marvell, inside the computer and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi::apart::need;
use wifi_driver::pci::Board;
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend};
use wifi_marvell::{Chip, Slot, pci, usb};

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
    let Some(board) = Board::open(found, pci::MEMORY, pci::WINDOW, pci::REGISTERS, None) else {
        return false;
    };
    // It may not be able to wake it up again.
    board.prepare(need::LINK_AWAKE);
    attend(found, || Some(Chip::new(Card(board), model)), None)
}

fn start_usb(found: &Found) -> bool {
    /// The transfers for what the card says itself, which may not fit in one of its packets.
    const NEWS: u32 = 8;
    let (vendor, product) = found.ids();
    let Some(model) = usb::find(vendor, product) else {
        return false;
    };
    let Some(wire) = Wire::open(found, NEWS, |one| usb::ends(one, model)) else {
        return false;
    };
    let make = || Some(usb::Stick::new(Stick(wire), model));
    attend(found, make, Some(Failure::Gone))
}

struct Card(Board);

wifi_driver::slot!(Card);

impl Slot for Card {
    fn configuration(&mut self, at: u32) -> u32 {
        // It does not ask for anything of the extended part.
        u8::try_from(at).map_or(!0, |at| self.0.configuration(at))
    }

    fn set_configuration(&mut self, at: u32, value: u32) {
        if let Ok(at) = u8::try_from(at) {
            self.0.set_configuration(at, value);
        }
    }
}

struct Stick(Wire);

wifi_driver::clock!(Stick);

impl usb::Bus for Stick {
    type Error = Failure;

    fn packet(&self, way: usb::Way) -> usize {
        match way {
            usb::Way::Frames => self.0.packet,
            usb::Way::Orders => self.0.last_packet,
        }
    }

    fn send(&mut self, way: usb::Way, data: &[u8]) -> Result {
        let output = match way {
            usb::Way::Frames => 0,
            usb::Way::Orders => self.0.outputs - 1,
        };
        self.0.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(usb::Way, Vec<u8>)>> {
        let last = self.0.inputs - 1;
        let way = |which| match which == last {
            true => usb::Way::Orders,
            false => usb::Way::Frames,
        };
        Ok(self.0.take()?.map(|(which, data)| (way(which), data)))
    }
}
