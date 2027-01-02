//! The cards of Qualcomm Atheros with ac (QCA6174 and QCA9377).

#![no_std]

use wifi::apart::need;
use wifi_driver::pci::Board;
use wifi_driver::{Found, attend, computer};
use wifi_qualcomm::{Chip, pci};

wifi_driver::driver!(start);

fn start(found: &Found) -> bool {
    let Some(board) = Board::open(found, pci::MEMORY, 0, pci::REGISTERS, None) else {
        return false;
    };
    // While it starts, it does not always wake it up.
    board.prepare(need::LINK_AWAKE);
    let about = pci::Board {
        product: found.about.product,
        maker: found.about.board_maker,
        model: found.about.board_model,
        variant: computer().variant,
    };
    attend(found, || Chip::new(board, about), None)
}
