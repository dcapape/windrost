//! The chips that are known, and in what they differ when it is only a number.

use crate::link::{BEFORE, SHORT_BEFORE};

/// Those that are known. Each one is told by the maker and the product that its bus says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Rtl8821c,
    Rtl8822b,
    Rtl8822c,
    Rtl8812a,
    Rtl8821a,
    Rtl8723d,
    Rtl8814a,
}

/// The numbers of each one.
pub(crate) struct Traits {
    name: &'static str,
    firmware: &'static str,
    /// How much is written inside it, how much it is once it is put together, and how much at the end
    /// of it is of nobody.
    pub written: u32,
    pub whole: usize,
    pub protected: u32,
    /// Where its address is, by PCI Express and by USB.
    pub mac_at: [usize; 2],
    pub crystal: u8,
    pub boards: &'static [u8],
    /// How much memory it has for what is sent and for what is received.
    pub memory: u32,
    pub received: u32,
    /// How many pages of it are kept for this computer, and for aiming the antennas.
    pub kept: u16,
    pub aims: u16,
    /// The pages of the queues: high, low, normal and extra.
    pub shares: [u16; 4],
    /// Which of its parts are turned on.
    pub functions: u8,
    /// The gain below which it does not go with a network.
    pub least_gain: u8,
    /// The largest power, and how many of its units there are in half a decibel.
    pub most: i16,
    pub fine: i16,
    /// From how much, from 0 to 100, the network is near.
    pub near: u8,
    /// It knows how to correct what arrives wrong with the newer way.
    pub has_correction: bool,
    /// Above which nobody has to be heard to speak, where the rules of Europe are followed.
    pub silence: u8,
}

const RTL8821C: Traits = Traits {
    name: "Realtek RTL8821C",
    firmware: "rtw8821c_fw.bin",
    written: 512,
    whole: 512,
    protected: 96,
    mac_at: [0xD0, 0x107],
    crystal: 0x3F,
    boards: &[0, 2, 4, 6],
    memory: 65536,
    received: 16384,
    kept: 8,
    aims: 0,
    shares: [16, 16, 16, 14],
    functions: 0xD8,
    least_gain: 0x1C,
    most: 0x3F,
    fine: 1,
    near: 45,
    has_correction: false,
    silence: 36,
};

const RTL8822B: Traits = Traits {
    name: "Realtek RTL8822B",
    firmware: "rtw8822b_fw.bin",
    written: 1024,
    whole: 768,
    boards: &[2, 3, 5],
    memory: 262_144,
    received: 24576,
    shares: [64; 4],
    functions: 0xDC,
    near: 50,
    has_correction: true,
    ..RTL8821C
};

const RTL8822C: Traits = Traits {
    name: "Realtek RTL8822C",
    firmware: "rtw8822c_fw.bin",
    written: 512,
    protected: 124,
    mac_at: [0x120, 0x157],
    crystal: 0x7F,
    boards: &[0, 1, 2, 3, 4, 5, 6],
    kept: 16,
    aims: 50,
    functions: 0xD8,
    least_gain: 0x20,
    most: 0x7F,
    fine: 2,
    silence: 45,
    ..RTL8822B
};

const RTL8812A: Traits = Traits {
    name: "Realtek RTL8812A",
    firmware: "rtw8812a_fw.bin",
    protected: 0,
    // It is only known by USB.
    mac_at: [0xD7; 2],
    boards: &[0, 1, 2, 3],
    memory: 131_072,
    received: 16128,
    kept: 9,
    shares: [16, 16, 0, 0],
    functions: 0,
    least_gain: 0x20,
    ..RTL8821C
};

const RTL8821A: Traits = Traits {
    name: "Realtek RTL8821A",
    firmware: "rtw8821a_fw.bin",
    mac_at: [0x107; 2],
    boards: &[0],
    memory: 65536,
    kept: 8,
    shares: [8, 8, 0, 4],
    ..RTL8812A
};

const RTL8723D: Traits = Traits {
    name: "Realtek RTL8723D",
    firmware: "rtw8723d_fw.bin",
    protected: 97,
    boards: &[0],
    memory: 32768,
    received: 16384,
    kept: 8,
    // They are the same whatever its outputs.
    shares: [12, 2, 2, 0],
    functions: 0,
    least_gain: 0x20,
    near: 50,
    ..RTL8821C
};

const RTL8814A: Traits = Traits {
    name: "Realtek RTL8814A",
    firmware: "rtw8814a_fw.bin",
    whole: 512,
    protected: 0,
    mac_at: [0xD0, 0xD8],
    boards: &[0, 1],
    memory: 260_864,
    received: 23552,
    shares: [32; 4],
    ..RTL8822B
};

impl Model {
    /// Those that work in the way of `older`.
    pub(crate) fn is_older(self) -> bool {
        matches!(self, Self::Rtl8812a | Self::Rtl8821a)
    }

    /// Those whose program is given in pages, and that are told less of each thing that is sent. They do
    /// not know the long orders either.
    pub(crate) fn has_small_processor(self) -> bool {
        self.is_older() || self == Self::Rtl8723d
    }

    /// It has four radios, although it only speaks with two streams.
    pub(crate) fn has_four(self) -> bool {
        self == Self::Rtl8814a
    }

    /// How much goes before each thing that is sent.
    pub(crate) fn before(self) -> usize {
        match self.has_small_processor() || self.has_four() {
            true => SHORT_BEFORE,
            false => BEFORE,
        }
    }

    /// It also goes in 5 GHz.
    pub(crate) fn has_five(self) -> bool {
        self != Self::Rtl8723d
    }

    pub(crate) fn traits(self) -> &'static Traits {
        match self {
            Self::Rtl8821c => &RTL8821C,
            Self::Rtl8822b => &RTL8822B,
            Self::Rtl8822c => &RTL8822C,
            Self::Rtl8812a => &RTL8812A,
            Self::Rtl8821a => &RTL8821A,
            Self::Rtl8723d => &RTL8723D,
            Self::Rtl8814a => &RTL8814A,
        }
    }

    pub fn name(self) -> &'static str {
        self.traits().name
    }

    /// The file that it needs, as it is called in linux-firmware.
    pub fn firmware(self) -> &'static str {
        self.traits().firmware
    }
}
