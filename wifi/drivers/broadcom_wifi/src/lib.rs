//! The cards of Broadcom and Cypress whose chip comes into the networks by itself, inside the computer
//! and by USB.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi_broadcom::usb::{self, Stick};
use wifi_broadcom::{Chip, Computer, Slot, pci};
use wifi_driver::pci::{Board, Window};
use wifi_driver::usb::{Failure, Result, Wire};
use wifi_driver::{Found, attend, computer, random_mac};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    match found.is_usb() {
        true => start_usb(found),
        false => start_pci(found),
    }
}

fn start_pci(found: &Found) -> bool {
    let second = Some(pci::WINDOW);
    let Some(board) = Board::open(found, pci::MEMORY, 0, pci::REGISTERS, second) else {
        return false;
    };
    let memory = board.second();
    let names = computer();
    let about = pci::Board {
        product: found.about.product,
        maker: found.about.board_maker,
        model: found.about.board_model,
        segment: 0,
        bus: found.about.bus,
        computer: Computer {
            maker: names.maker,
            product: names.product,
            board_maker: names.board_maker,
            board: names.board,
            board_serial: names.board_serial,
        },
        spare: random_mac(),
    };
    attend(found, || Chip::new(Card(board, memory), about), None)
}

fn start_usb(found: &Found) -> bool {
    /// The answers to the orders take up to two seconds.
    const PATIENCE: u64 = 2500;
    let wire = Wire::open(found, 0, usb::ends);
    let Some(mut wire) = wire else {
        return false;
    };
    wire.patience = PATIENCE;
    let make = || Some(Stick::new(Adapter(wire), random_mac()));
    attend(found, make, Some(Failure::Gone))
}

/// One whose memory is also seen, through its second window.
struct Card(Board, Window);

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

    fn size(&self) -> u32 {
        self.1.size as u32
    }

    fn half(&mut self, at: u32) -> u16 {
        self.1.read(at)
    }

    fn set_half(&mut self, at: u32, value: u16) {
        self.1.write(at, value);
    }

    fn number(&mut self, at: u32) -> u32 {
        self.1.read(at)
    }

    fn set_number(&mut self, at: u32, value: u32) {
        self.1.write(at, value);
    }

    fn bring(&mut self, at: u32, data: &[u8]) {
        let (words, rest) = data.as_chunks();
        let end = at + 4 * words.len() as u32;
        for (at, &word) in (at..).step_by(4).zip(words) {
            self.1.write(at, u32::from_le_bytes(word));
        }
        for (at, &byte) in (end..).zip(rest) {
            self.1.write(at, byte);
        }
    }
}

struct Adapter(Wire);

wifi_driver::clock!(Adapter);

impl usb::Bus for Adapter {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.0.ask(request, data)
    }

    fn interface(&self) -> u8 {
        self.0.interface
    }

    fn packet(&self) -> usize {
        self.0.packet
    }

    fn send(&mut self, data: &[u8]) -> Result {
        self.0.put(0, data)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.take()?.map(|(_, data)| data))
    }
}
