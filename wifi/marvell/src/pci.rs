//! Which cards of PCI Express these are, and what the computer has to lend them.

pub use crate::rings::MEMORY;

/// Which of its windows has the registers. The first one is not used for anything.
pub const WINDOW: u8 = 2;
/// How much of it there is to map: the last registers are after 0xC1A4.
pub const REGISTERS: u64 = 0x1_0000;
/// What the address of the shared memory has to be a multiple of.
pub const ALIGNMENT: usize = 4096;

/// What these cards need besides what all of them do. The registers are those of the third window of the
/// card, [`WINDOW`], and the shared memory has [`MEMORY`] bytes.
pub trait Slot: wifi_card::Slot {
    /// Four bytes of its configuration space, of the first 256. With no card there, all their bits are
    /// set.
    fn configuration(&mut self, at: u32) -> u32;
    fn set_configuration(&mut self, at: u32, value: u32);
}

/// Those that there is a program for. There is also an 88W8766 of PCI Express, whose program nobody
/// distributes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    W8897,
    W8997,
}

/// Which one a card with that maker and product is, if it is one of these.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    match (vendor, product) {
        (0x11AB, 0x2B38) => Some(Model::W8897),
        (0x11AB | 0x1B4B, 0x2B42) => Some(Model::W8997),
        _ => None,
    }
}

impl Model {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::W8897 => "Marvell 88W8897",
            Self::W8997 => "Marvell 88W8997",
        }
    }

    pub(crate) fn product(self) -> u32 {
        match self {
            Self::W8897 => 0x2B38,
            Self::W8997 => 0x2B42,
        }
    }

    /// Where how far each one has got in the rings of the frames is said.
    pub(crate) fn places(self) -> Places {
        match self {
            Self::W8897 => Places {
                own: 0xC05C,
                card: 0xC08C,
                turn: 10,
            },
            Self::W8997 => Places {
                own: 0xC174,
                card: 0xC1A4,
                turn: 12,
            },
        }
    }
}

/// Each register has two places: that of the ring of what is sent in its upper half, and that of what is
/// received in the lower one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Places {
    /// The one that the computer writes.
    pub own: u32,
    /// The one that the card writes.
    pub card: u32,
    /// The bit that changes each time that the ring begins again.
    pub turn: u32,
}

/// The programs of the 88W8997, which depend on how its Bluetooth is connected.
pub(crate) const BY_SERIAL: &str = "mrvl/pcieuart8997_combo_v4.bin";
pub(crate) const BY_USB: &str = "mrvl/pcieusb8997_combo_v4.bin";
pub(crate) const W8897: &str = "mrvl/pcie8897_uapsta.bin";
