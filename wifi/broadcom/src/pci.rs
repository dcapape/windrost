//! Which cards these are, what each one needs, and what the computer has to lend them.

use crate::files::Settings;
use alloc::string::String;
use wifi::Mac;

/// How much of the first window there is to map. The second one, that of the memory, has to be whole.
pub const REGISTERS: u64 = 0x8000;
/// Which of its windows is that of its memory.
pub const WINDOW: u8 = 2;
pub use crate::rings::MEMORY;
/// What the address of the shared memory has to be a multiple of.
pub const ALIGNMENT: usize = 4096;

const BROADCOM: u16 = 0x14E4;

/// What these cards need besides what all of them do. The registers are those of the first window of the
/// card, and the shared memory has [`MEMORY`] bytes.
pub trait Slot: wifi_card::Slot {
    /// Four bytes of its configuration space, where part of its registers are. With no card there, all
    /// their bits are set.
    fn configuration(&mut self, at: u32) -> u32;
    fn set_configuration(&mut self, at: u32, value: u32);
    /// How big the third window is (the second one is the upper half of the first), through which the
    /// computer sees the memory of the card.
    fn size(&self) -> u32;
    /// Two bytes of that memory, read at once. This and the ones that follow are never asked for out of
    /// that size nor out of alignment.
    fn half(&mut self, at: u32) -> u16;
    fn set_half(&mut self, at: u32, value: u16);
    fn number(&mut self, at: u32) -> u32;
    fn set_number(&mut self, at: u32, value: u32);
    /// Many bytes. They start at a multiple of four.
    fn bring(&mut self, at: u32, data: &[u8]);
}

/// What the computer says of itself in its table of DMI. The texts go as they are there.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Computer {
    /// Of the structure 1: who makes the system, and what it is called.
    pub maker: String,
    pub product: String,
    /// Of the structure 2, which is that of the board.
    pub board_maker: String,
    pub board: String,
    pub board_serial: String,
}

/// What is known of the card without asking it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Board {
    /// The product that it says on the bus.
    pub product: u16,
    /// Who made the whole card, and which one of theirs it is.
    pub maker: u16,
    pub model: u16,
    /// The segment of PCI and the bus where it is: some files have the settings of several cards.
    pub segment: u16,
    pub bus: u8,
    pub computer: Computer,
    /// An address made up for this card, that nobody else has: some do not have one of their own.
    pub spare: Mac,
}

/// Whether a card with that maker and product is one of these. There are some whose program nobody
/// distributes: those say so when they are identified. Those of the computers of Apple are not here.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const PRODUCTS: [u16; 26] = [
        0x43A3, 0x4354, 0x43DF, 0x4355, 0x43DC, 0x43EC, 0x43D3, 0x43D9, 0xAA31, 0x43E9, 0x43EF,
        0x43BA, 0x43BB, 0x43BC, 0xAA52, 0x43CA, 0x43CB, 0x43CC, 0x4365, 0x43C3, 0x43C4, 0x43C5,
        0x440D, 0x4415, 0x449D, 0x4417,
    ];
    vendor == BROADCOM && PRODUCTS.contains(&product)
}

/// A program, and what goes with it.
#[derive(Debug, PartialEq)]
pub(crate) struct Model {
    pub name: &'static str,
    pub program: &'static str,
    /// The limits of each country, if they are not inside the program.
    pub limits: Option<&'static str>,
}

const fn model(name: &'static str, program: &'static str) -> Model {
    Model {
        name,
        program,
        limits: None,
    }
}

const BCM4350: Model = model("Broadcom BCM4350", "brcm/brcmfmac4350-pcie.bin");
const BCM4350_OLD: Model = model("Broadcom BCM4350", "brcm/brcmfmac4350c2-pcie.bin");
const BCM4358: Model = model("Broadcom BCM4358", "brcm/brcmfmac4358-pcie.bin");
const BCM43602: Model = model("Broadcom BCM43602", "brcm/brcmfmac43602-pcie.bin");
const BCM4366_OLD: Model = model("Broadcom BCM4366", "brcm/brcmfmac4366b-pcie.bin");
const BCM4366: Model = model("Broadcom BCM4366", "brcm/brcmfmac4366c-pcie.bin");
const BCM4371: Model = model("Broadcom BCM4371", "brcm/brcmfmac4371-pcie.bin");
const BCM4356: Model = Model {
    name: "Broadcom BCM4356",
    program: "cypress/cyfmac4356-pcie.bin",
    limits: Some("cypress/cyfmac4356-pcie.clm_blob"),
};
const BCM43570: Model = Model {
    name: "Broadcom BCM43570",
    program: "cypress/cyfmac43570-pcie.bin",
    limits: Some("cypress/cyfmac43570-pcie.clm_blob"),
};
const CYW54591: Model = Model {
    name: "Cypress CYW54591",
    program: "cypress/cyfmac54591-pcie.bin",
    limits: Some("cypress/cyfmac54591-pcie.clm_blob"),
};

/// The program for a chip and its revision, if somebody distributes it.
pub(crate) fn find(chip: u32, revision: u32) -> Option<&'static Model> {
    Some(match (chip, revision) {
        (_, 32..) => return None,
        (43602, _) => &BCM43602,
        (0x4350, 0..=7) => &BCM4350_OLD,
        (0x4350, _) => &BCM4350,
        // The others of its number are another chip, that is only in the computers of Apple.
        (0x4355, 13) => &CYW54591,
        (0x4356, _) => &BCM4356,
        (43567 | 43569 | 43570, _) => &BCM43570,
        (0x4358, _) => &BCM4358,
        (0x4366, 0..=3) => &BCM4366_OLD,
        (0x4366 | 43465 | 43664 | 43666, 4..) => &BCM4366,
        (0x4371, _) => &BCM4371,
        _ => return None,
    })
}

/// The file with the settings of the board, for the only computers of which there is one. Of the others
/// it has to be the card that knows its own.
pub(crate) fn settings(chip: u32, revision: u32, computer: &Computer) -> Option<&'static str> {
    if chip != 0x4356 {
        return None;
    }
    let is_unnamed = |text: &str| text.contains("Default string");
    let is_pocket = revision == 2
        && computer.board_maker.contains("AMI Corporation")
        && is_unnamed(&computer.board)
        && is_unnamed(&computer.board_serial)
        && is_unnamed(&computer.product);
    if is_pocket {
        return Some("brcm/brcmfmac4356-pcie.gpd-win-pocket.txt");
    }
    Some(match (&*computer.maker, &*computer.product) {
        ("Intel Corporation", "CHERRYVIEW D1 PLATFORM") => {
            "brcm/brcmfmac4356-pcie.Intel Corporation-CHERRYVIEW D1 PLATFORM.txt"
        }
        ("Xiaomi Inc", "Mipad2") => "brcm/brcmfmac4356-pcie.Xiaomi Inc-Mipad2.txt",
        _ => return None,
    })
}

impl Board {
    /// The boards of Apple where the BCM43602 only works in 5 GHz if it is told how its amplifiers are
    /// connected.
    pub(crate) fn has_apart_amplifiers(&self) -> bool {
        const APPLE: u16 = 0x106B;
        self.maker == APPLE && matches!(self.model, 0x157 | 0x15A | 0x173)
    }

    pub(crate) fn read_settings(&self, file: &[u8]) -> Option<Settings> {
        // Segment 0 is for a bus that Broadcom makes up.
        Settings::read(file, u32::from(self.segment) + 1, self.bus.into())
    }
}
