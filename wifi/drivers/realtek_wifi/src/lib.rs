//! The cards of Realtek with ac (RTL88xx and RTL87xx), inside the computer and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi::apart::need;
use wifi_driver::pci::Board;
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend, random_mac};
use wifi_realtek::{Chip, Model, pci, usb};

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
    if model == Model::Rtl8821c {
        // It gets stuck if it gives up.
        board.prepare(need::PATIENCE);
    }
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
    let make = || Some(Chip::new(usb::Usb::new(Stick(wire)), model, random_mac()));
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
