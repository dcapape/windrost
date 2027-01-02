//! A made-up wifi card, to test everything that there is between the drivers of the real ones and the
//! kernel. It is on a PCI device that is not a card at all, so its registers and its memory are only
//! looked at.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use wifi::frame::{self, kind};
use wifi::station::{self, Action, Heard};
use wifi::wire::Report;
use wifi::{Band, Channel, EVERYONE, Mac};
use wifi_card::{Clock, Driver, Failure, Slot};
use wifi_driver::pci::Board;
use wifi_driver::{Found, attend, say};

wifi_driver::driver!(start);

const MEMORY: usize = 64 * 1024;

fn start(found: &Found) -> bool {
    let Some(board) = Board::open(found, MEMORY, 1, 0x1000, None) else {
        return false;
    };
    let make = || {
        Some(Card {
            board,
            found: Vec::new(),
        })
    };
    attend(found, make, None)
}

struct Card {
    board: Board,
    /// What it has found and has not said yet.
    found: Vec<Report>,
}

impl Driver for Card {
    type Error = ();
    const MAKER: &'static str = "de prueba";
    const FOLDER: &'static str = "";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<()>> {
        Ok(("inventada", Vec::new()))
    }

    fn start(&mut self, _: &[Vec<u8>]) -> Result<(), Failure<()>> {
        const END: usize = MEMORY - 4;
        let card = &mut self.board;
        for (at, value) in [(0, 0x1234_5678), (END, 0x9ABC_DEF0)] {
            card.set_word(at, value);
            assert_eq!(card.word(at), value);
        }
        let mut read = [0; 4];
        card.load(END, &mut read);
        assert_eq!(read, 0x9ABC_DEF0_u32.to_le_bytes());
        assert!(card.address() != 0 && card.address().is_multiple_of(4096));
        // Its maker and its model.
        assert_eq!(card.configuration(0), 0x0030_1000);
        let start = card.now();
        card.sleep(30);
        assert!(card.now() - start >= 20);
        // It is not known what it says, but it answers.
        say!("Wifi: la tarjeta inventada dice {:#x}", card.read(0));
        Ok(())
    }

    fn step(&self) -> impl core::fmt::Debug {}

    fn stop(&mut self) {
        say!("Wifi: la tarjeta inventada se para");
    }

    fn mac(&self) -> Mac {
        [2, 0, 0, 0, 1, 7]
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        [Band::Two, Band::Five]
            .map(|band| (band, station::rates(band).into()))
            .into()
    }

    fn receive(&mut self) -> Result<Vec<Report>, Failure<()>> {
        Ok(core::mem::take(&mut self.found))
    }

    /// It finds two networks in one band and one in the other.
    fn perform(&mut self, action: &Action) -> Result<(), Failure<()>> {
        if !matches!(action, Action::Scan(_)) {
            return Ok(());
        }
        for (last, band, number) in [(1, Band::Two, 6), (2, Band::Five, 36), (3, Band::Two, 11)] {
            let mac = [2, 0, 0, 0, 2, last];
            let body = [&[0; 8][..], &[100, 0, 1, 0], &[0, 1, b'a' + last]].concat();
            let heard = Heard {
                channel: Channel { band, number },
                signal: -50,
                was_protected: false,
            };
            let beacon = frame::management(kind::BEACON, EVERYONE, mac, mac, &body);
            self.found.push(Report::Frame(beacon, heard));
        }
        self.found.push(Report::Scanned);
        Ok(())
    }
}
