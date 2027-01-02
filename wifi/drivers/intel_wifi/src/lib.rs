//! The cards of Intel.

#![no_std]

use wifi_driver::pci::Board;
use wifi_driver::{Found, attend};
use wifi_intel::{Chip, MEMORY, registers};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    let (_, product) = found.ids();
    let Some(board) = Board::open(found, MEMORY, 0, registers(product), None) else {
        return false;
    };
    let tells_latency = found.about.tells_latency != 0;
    let make = || Some(Chip::new(board, product, tells_latency));
    attend(found, make, None)
}
