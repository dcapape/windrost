//! The cards of Qualcomm with ax and be.

#![no_std]

use wifi::apart::need;
use wifi_driver::pci::Board;
use wifi_driver::{Found, attend, computer};
use wifi_qualcomm_ax::{Chip, pci};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    let Some(board) = Board::open(found, pci::MEMORY, 0, pci::REGISTERS, None) else {
        return false;
    };
    // Its program does not always arrive whole if it sleeps meanwhile.
    board.prepare(need::LINK_AWAKE);
    let about = pci::Board {
        product: found.about.product,
        maker: found.about.board_maker,
        model: found.about.board_model,
        variant: computer().variant,
    };
    attend(found, || Chip::new(board, about), None)
}
