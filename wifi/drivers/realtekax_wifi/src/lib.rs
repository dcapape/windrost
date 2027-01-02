//! The cards of Realtek with ax and be, inside the computer and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi_driver::pci::Board;
use wifi_driver::usb::{Failure, Result, TRANSFER, Wire};
use wifi_driver::{Found, attend, random_mac};
use wifi_realtek_ax::{Chip, pci, usb};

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
    let make = || Some(Chip::new(pci::Pci::new(Card(board)), model, random_mac()));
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
    let link = usb::Usb::new(Stick(wire, Vec::new()));
    let make = || Some(Chip::new(link, model, random_mac()));
    attend(found, make, Some(Failure::Gone))
}

struct Card(Board);

wifi_driver::slot!(Card);

impl pci::Slot for Card {
    fn read_byte(&mut self, register: u32) -> u8 {
        self.0.registers.read(register)
    }

    fn read_half(&mut self, register: u32) -> u16 {
        self.0.registers.read(register)
    }

    fn write_byte(&mut self, register: u32, value: u8) {
        self.0.registers.write(register, value);
    }

    fn write_half(&mut self, register: u32, value: u16) {
        self.0.registers.write(register, value);
    }

    fn speed(&mut self) -> u8 {
        (self.0.configuration(0x80) >> 16 & 0xF) as u8
    }
}

/// With the start of something that has not arrived whole yet.
struct Stick(Wire, Vec<u8>);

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

    /// They send more at once than fits in a buffer, and then what is left goes to the next ones. If it
    /// fills the last one, what comes later is joined to it: everything there says how long it is.
    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        while let Some((_, data)) = self.0.take()? {
            let is_full = data.len() == TRANSFER;
            self.1.extend(data);
            if !is_full || self.1.len() >= usb::RECEIVED {
                return Ok(Some(core::mem::take(&mut self.1)));
            }
        }
        Ok(None)
    }
}
