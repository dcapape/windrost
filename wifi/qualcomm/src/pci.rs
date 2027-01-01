//! Which cards these are, and what each one needs.

use crate::files::Dialect;
use crate::wake::{NEW, OLD, Places};

/// How much there is of registers.
pub const REGISTERS: u64 = 0x20_0000;
pub use crate::engines::MEMORY;
/// What the address of the memory has to be a multiple of.
pub const ALIGNMENT: usize = 4096;

/// What the computer knows of the card without asking it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Board {
    /// The product that it says on the bus.
    pub product: u16,
    /// Who made the whole card, and which one of theirs it is.
    pub maker: u16,
    pub model: u16,
    /// What the maker of the computer calls it, if the computer says so in its table of SMBIOS: the text
    /// after `BDF_` in the structure of kind 0xF8. It can be left empty.
    pub variant: alloc::string::String,
}

/// Whether a card with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    family(vendor, product).is_some()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Family {
    Qca988x,
    Qca9887,
    Qca6174,
    Qca9377,
}

pub(crate) fn family(vendor: u16, product: u16) -> Option<Family> {
    const ATHEROS: u16 = 0x168C;
    const UBIQUITI: u16 = 0x0777;
    Some(match (vendor, product) {
        (ATHEROS, 0x003C) | (UBIQUITI, 0x11AC) => Family::Qca988x,
        (ATHEROS, 0x0050) => Family::Qca9887,
        // The second one is the QCA6164.
        (ATHEROS, 0x003E | 0x0041) => Family::Qca6174,
        (ATHEROS, 0x0042) => Family::Qca9377,
        _ => return None,
    })
}

impl Family {
    /// `None` if there is no such card. The vendor does not matter: there is no other with its product.
    pub fn of(product: u16) -> Option<Self> {
        family(0x168C, product).or_else(|| family(0x0777, product))
    }

    pub fn places(self) -> &'static Places {
        match self {
            Self::Qca988x | Self::Qca9887 => &OLD,
            Self::Qca6174 | Self::Qca9377 => &NEW,
        }
    }

    /// It is of the first ones, that are talked to in another way.
    pub fn is_old(self) -> bool {
        matches!(self, Self::Qca988x | Self::Qca9887)
    }

    /// Whether it says that it is one of the revisions that are known.
    pub fn has_revision(self, revision: u32) -> bool {
        match self {
            Self::Qca988x => revision == 2,
            Self::Qca9887 => revision == 0,
            Self::Qca6174 => matches!(revision, 4 | 5 | 8 | 9 | 10),
            Self::Qca9377 => matches!(revision, 0 | 1),
        }
    }

    /// How many pieces of its own memory its program needs from the start.
    pub fn banks(self, revision: u32) -> u32 {
        match self {
            Self::Qca988x | Self::Qca9887 => 1,
            Self::Qca6174 if matches!(revision, 4 | 5) => 3,
            Self::Qca6174 | Self::Qca9377 => 9,
        }
    }
}

/// One of those that are known, with the files that it needs, as they are called in linux-firmware
/// inside of `ath10k`.
#[derive(Debug)]
pub(crate) struct Model {
    pub family: Family,
    /// What its first program says that it is.
    pub version: u32,
    pub name: &'static str,
    pub files: [&'static str; 2],
    pub dialect: Dialect,
    /// The second file has many boards, and that of this one has to be found.
    pub has_boards: bool,
    /// How much of what is known of the board is given to it.
    pub board: usize,
    /// Its clock has to be told to go fast before it loads anything.
    pub is_slow: bool,
}

const NEW_BOARD: usize = 8192;
const OLD_BOARD: usize = 7168;

pub(crate) const MODELS: [Model; 7] = [
    Model {
        family: Family::Qca6174,
        version: 0x0501_0000,
        name: "Qualcomm Atheros QCA6174 2.1",
        files: ["QCA6174/hw2.1/firmware-5.bin", "QCA6174/hw2.1/board-2.bin"],
        dialect: Dialect::Tagged,
        has_boards: true,
        board: NEW_BOARD,
        is_slow: false,
    },
    Model {
        family: Family::Qca6174,
        version: 0x0502_0000,
        name: "Qualcomm Atheros QCA6174 3.0",
        files: ["QCA6174/hw3.0/firmware-6.bin", "QCA6174/hw3.0/board-2.bin"],
        dialect: Dialect::Tagged,
        has_boards: true,
        board: NEW_BOARD,
        is_slow: false,
    },
    Model {
        family: Family::Qca6174,
        version: 0x0503_0000,
        name: "Qualcomm Atheros QCA6174 3.2",
        files: ["QCA6174/hw3.0/firmware-6.bin", "QCA6174/hw3.0/board-2.bin"],
        dialect: Dialect::Tagged,
        has_boards: true,
        board: NEW_BOARD,
        is_slow: true,
    },
    Model {
        family: Family::Qca9377,
        version: 0x0502_0000,
        name: "Qualcomm Atheros QCA9377 1.0",
        files: ["QCA9377/hw1.0/firmware-6.bin", "QCA9377/hw1.0/board-2.bin"],
        dialect: Dialect::Tagged,
        has_boards: true,
        board: NEW_BOARD,
        is_slow: false,
    },
    Model {
        family: Family::Qca9377,
        version: 0x0502_0001,
        name: "Qualcomm Atheros QCA9377 1.1",
        files: ["QCA9377/hw1.0/firmware-6.bin", "QCA9377/hw1.0/board-2.bin"],
        dialect: Dialect::Tagged,
        has_boards: true,
        board: NEW_BOARD,
        is_slow: true,
    },
    Model {
        family: Family::Qca988x,
        version: 0x4100_016C,
        name: "Qualcomm Atheros QCA988X",
        files: ["QCA988X/hw2.0/firmware-5.bin", "QCA988X/hw2.0/board.bin"],
        dialect: Dialect::Plain,
        has_boards: false,
        board: OLD_BOARD,
        is_slow: false,
    },
    Model {
        family: Family::Qca9887,
        version: 0x4100_016D,
        name: "Qualcomm Atheros QCA9887",
        files: ["QCA9887/hw1.0/firmware-5.bin", "QCA9887/hw1.0/board.bin"],
        dialect: Dialect::Plain,
        has_boards: false,
        board: OLD_BOARD,
        is_slow: false,
    },
];
