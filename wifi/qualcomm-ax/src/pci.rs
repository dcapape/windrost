//! Which cards these are, and what each one needs.

/// How much there is of registers.
pub const REGISTERS: u64 = 0x20_0000;
pub use crate::place::MEMORY;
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

pub(crate) const QUALCOMM: u16 = 0x17CB;

/// Whether a card with that maker and product is one of these.
pub fn is_one(vendor: u16, product: u16) -> bool {
    vendor == QUALCOMM && Family::of(product).is_some()
}

/// The folder of linux-firmware where the files of a card are.
pub fn folder(product: u16) -> &'static str {
    match Family::of(product) {
        Some(Family::Wcn7850) => "ath12k",
        _ => "ath11k",
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Family {
    Qca6390,
    Wcn6855,
    Wcn7850,
}

impl Family {
    /// `None` if there is no such card.
    pub fn of(product: u16) -> Option<Self> {
        match product {
            0x1101 => Some(Self::Qca6390),
            0x1103 => Some(Self::Wcn6855),
            0x1107 => Some(Self::Wcn7850),
            _ => None,
        }
    }

    pub fn places(self) -> &'static Places {
        match self {
            Self::Qca6390 => &FIRST,
            Self::Wcn6855 => &SECOND,
            Self::Wcn7850 => &THIRD,
        }
    }
}

/// Where each family has the registers of its rings. The rest are in the same place in all of them.
pub(crate) struct Places {
    pub family: Family,
    /// The first ring of the frames that go out, that of their orders and that of what is said of those.
    pub out: u32,
    pub out_orders: u32,
    pub out_status: u32,
    /// The one of the frames that are not right, and where its pointer is.
    pub wrong: u32,
    pub wrong_pointer: u32,
    /// The one of what is said of the orders about the frames that come in, and its pointer.
    pub in_status: u32,
    pub in_status_pointer: u32,
    /// How long a frame that is missing is waited for.
    pub patience: u32,
    /// Where it is said to whom the pieces of a frame go. In the first ones it goes with something else.
    pub pieces: Option<u32>,
    /// The rings of the memory that is free, of the one that is given back, and of what is told of it.
    pub idle: u32,
    pub given_back: u32,
    pub released: u32,
    /// The first of its copy engines, on its side of what goes out and on that of what comes in.
    pub engines: [u32; 2],
    /// How long what goes before a frame that has arrived is, and where its parts are.
    pub about: About,
}

/// Where each thing is in what the chip writes before each frame.
pub(crate) struct About {
    pub size: usize,
    /// Which part of a frame it is and how much there is before it, in one or two numbers.
    pub end: usize,
    pub is_first: u32,
    pub is_last: u32,
    pub padding: u32,
    /// What has gone wrong with it.
    pub wrong: usize,
    /// How long it is.
    pub length: usize,
    /// With which strength it has arrived and in which channel.
    pub strength: usize,
    pub channel: usize,
    /// The start of the frame, as it was in the air. In the last family, what is noted of it.
    pub start: usize,
}

const FIRST: Places = Places {
    family: Family::Qca6390,
    out: 0x684,
    out_orders: 0x78C,
    out_status: 0x894,
    wrong: 0x3A4,
    wrong_pointer: 0x3050,
    in_status: 0x4AC,
    in_status_pointer: 0x3068,
    patience: 0x50C,
    pieces: None,
    idle: 0x860,
    given_back: 0x1D8,
    released: 0x910,
    engines: [0xA0_0000, 0xA0_1000],
    about: About {
        size: 384,
        end: 24,
        is_first: 1 << 14,
        is_last: 1 << 15,
        padding: 0xC00_0000,
        wrong: 80,
        length: 96,
        strength: 112,
        channel: 120,
        start: 264,
    },
};

const SECOND: Places = Places {
    family: Family::Wcn6855,
    out: 0x690,
    out_orders: 0x798,
    out_status: 0x8A0,
    wrong: 0x454,
    wrong_pointer: 0x3060,
    in_status: 0x55C,
    in_status_pointer: 0x3078,
    patience: 0x5BC,
    pieces: Some(0x630),
    idle: 0x870,
    given_back: 0x1E8,
    released: 0x920,
    engines: [0x1B8_0000, 0x1B8_1000],
    about: About {
        size: 392,
        end: 44,
        is_first: 1 << 28,
        is_last: 1 << 29,
        padding: 0xC00_0000,
        wrong: 88,
        length: 104,
        strength: 120,
        channel: 128,
        start: 272,
    },
};

/// This one does not use the rings of the orders of the frames that go out.
const THIRD: Places = Places {
    family: Family::Wcn7850,
    out: 0x900,
    out_orders: 0xB58,
    out_status: 0xD38,
    wrong: 0x8A4,
    wrong_pointer: 0x3088,
    in_status: 0xA84,
    in_status_pointer: 0x30A8,
    patience: 0xB08,
    pieces: Some(0xB7C),
    idle: 0xD3C,
    given_back: 0x37C,
    released: 0xE08,
    engines: [0x1B8_0000, 0x1B8_1000],
    // The guides do not agree: in `ath12k` what goes before a frame takes up 400 bytes, and in `qwz`
    // 512, because its author saw the frames there. The card is told where to put them, so they have
    // to be where it was told.
    about: About {
        size: 400,
        end: 48,
        is_first: 1 << 28,
        is_last: 1 << 29,
        padding: 0xC00_0000,
        wrong: 128,
        length: 80,
        strength: 96,
        channel: 108,
        start: 152,
    },
};

/// One of those that are known, with the files that it needs, as they are called in linux-firmware
/// inside of its [`folder`].
#[derive(Debug)]
pub(crate) struct Model {
    pub family: Family,
    pub name: &'static str,
    pub files: &'static [&'static str],
}

pub(crate) const QCA6390: Model = Model {
    family: Family::Qca6390,
    name: "Qualcomm QCA6390",
    files: &[
        "QCA6390/hw2.0/amss.bin",
        "QCA6390/hw2.0/board-2.bin",
        "QCA6390/hw2.0/m3.bin",
    ],
};

/// Its versions 2.0 and 2.1 have the same files.
pub(crate) const WCN6855: Model = Model {
    family: Family::Wcn6855,
    name: "Qualcomm WCN6855",
    files: &[
        "WCN6855/hw2.0/amss.bin",
        "WCN6855/hw2.0/board-2.bin",
        "WCN6855/hw2.0/m3.bin",
        "WCN6855/hw2.0/regdb.bin",
    ],
};

pub(crate) const QCA2066: Model = Model {
    family: Family::Wcn6855,
    name: "Qualcomm QCA2066",
    files: &[
        "QCA2066/hw2.1/amss.bin",
        "QCA2066/hw2.1/board-2.bin",
        "QCA2066/hw2.1/m3.bin",
    ],
};

pub(crate) const QCA6698: Model = Model {
    family: Family::Wcn6855,
    name: "Qualcomm QCA6698AQ",
    files: &[
        "QCA6698AQ/hw2.1/amss.bin",
        "QCA6698AQ/hw2.1/board-2.bin",
        "QCA6698AQ/hw2.1/m3.bin",
    ],
};

pub(crate) const WCN7850: Model = Model {
    family: Family::Wcn7850,
    name: "Qualcomm WCN7850",
    files: &[
        "WCN7850/hw2.0/amss.bin",
        "WCN7850/hw2.0/board-2.bin",
        "WCN7850/hw2.0/m3.bin",
    ],
};
