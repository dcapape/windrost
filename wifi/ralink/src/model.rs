//! The chips that are known. What the bus says is only from which family a card is: the chip itself says
//! which one it is, and what it has written inside, which radio it has.

/// The families, which are also the files with their programs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    /// The RT2800 by USB.
    Rt2870,
    /// The RT2800 by PCI, except the next one.
    Rt2860,
    Rt3290,
    /// The RT2571W and the RT2671, before 802.11n.
    Rt73,
    /// Those like them by PCI. Each one has its own program.
    Rt2561,
    Rt2561s,
    Rt2661,
    /// The first one by USB, that of the RT2571 and the RT2572 without a W. From here on they do not
    /// need any program.
    Rt2570,
    /// And the first ones by PCI. The last one is only for 802.11b.
    Rt2560,
    Rt2460,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rt2870 => "Ralink RT2870",
            Self::Rt2860 => "Ralink RT2860",
            Self::Rt3290 => "Ralink RT3290",
            Self::Rt73 => "Ralink RT73",
            Self::Rt2561 => "Ralink RT2561",
            Self::Rt2561s => "Ralink RT2561S",
            Self::Rt2661 => "Ralink RT2661",
            Self::Rt2570 => "Ralink RT2570",
            Self::Rt2560 => "Ralink RT2560",
            Self::Rt2460 => "Ralink RT2460",
        }
    }

    /// Whether it is one of those that have to be given a program. The others are started without any
    /// file.
    pub fn needs_firmware(self) -> bool {
        !self.is_25()
    }

    /// The name of the file with its program. It is empty if it does not need any.
    pub fn firmware(self) -> &'static str {
        match self {
            Self::Rt2870 => "rt2870.bin",
            Self::Rt2860 => "rt2860.bin",
            Self::Rt3290 => "rt3290.bin",
            Self::Rt73 => "rt73.bin",
            Self::Rt2561 => "rt2561.bin",
            Self::Rt2561s => "rt2561s.bin",
            Self::Rt2661 => "rt2661.bin",
            Self::Rt2570 | Self::Rt2560 | Self::Rt2460 => "",
        }
    }

    /// The first ones.
    pub(crate) fn is_25(self) -> bool {
        matches!(self, Self::Rt2570 | Self::Rt2560 | Self::Rt2460)
    }

    /// The RT73 and the RT61.
    pub(crate) fn is_73(self) -> bool {
        self == Self::Rt73 || self.is_61()
    }

    /// The RT61, which is what the RT73 is by PCI.
    pub(crate) fn is_61(self) -> bool {
        matches!(self, Self::Rt2561 | Self::Rt2561s | Self::Rt2661)
    }
}

/// The chips of the RT2800 family.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Rt2860,
    /// That of the RT2870, too.
    Rt2872,
    Rt3070,
    /// And that of the RT3072.
    Rt3071,
    Rt3090,
    Rt3290,
    Rt3390,
    Rt3572,
    /// And that of the RT5370.
    Rt5390,
    /// And that of the RT5372.
    Rt5392,
    Rt5592,
}

/// Which chip there is, and which version of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Which {
    pub kind: Kind,
    pub version: u16,
}

pub(crate) mod version {
    pub const RT2860_C: u16 = 0x100;
    pub const RT2860_D: u16 = 0x101;
    pub const RT2872_E: u16 = 0x200;
    pub const RT3070_E: u16 = 0x200;
    pub const RT3070_F: u16 = 0x201;
    /// Also that of the RT3090 and the RT3390.
    pub const RT3071_E: u16 = 0x211;
    pub const RT5390_F: u16 = 0x502;
    /// From here on it chooses the antenna by itself.
    pub const RT5370_G: u16 = 0x503;
    pub const RT5592_C: u16 = 0x221;
}

impl Which {
    /// From the register where the chip says who it is.
    pub fn read(value: u32) -> Option<Self> {
        let kind = match value >> 16 {
            0x2860 => Kind::Rt2860,
            0x2872 => Kind::Rt2872,
            0x3070 => Kind::Rt3070,
            0x3071 => Kind::Rt3071,
            0x3090 => Kind::Rt3090,
            0x3290 => Kind::Rt3290,
            0x3390 => Kind::Rt3390,
            0x3572 => Kind::Rt3572,
            0x5390 => Kind::Rt5390,
            0x5392 => Kind::Rt5392,
            0x5592 => Kind::Rt5592,
            _ => return None,
        };
        let version = value as u16;
        Some(Self { kind, version })
    }

    pub fn is_before(self, kind: Kind, version: u16) -> bool {
        self.kind == kind && self.version < version
    }

    pub fn is_from(self, kind: Kind, version: u16) -> bool {
        self.kind == kind && self.version >= version
    }

    /// The first ones of the RT3071 and of those like it, which need more current.
    pub fn is_early(self) -> bool {
        [Kind::Rt3071, Kind::Rt3090, Kind::Rt3390]
            .into_iter()
            .any(|kind| self.is_before(kind, version::RT3071_E))
    }
}

/// The part that is tuned to each channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Radio {
    /// Those of the first chips, which are written in another way.
    Old {
        has_five: bool,
    },
    /// The RF3020 and those like it. One of them is only for 802.11g.
    Rf3020 {
        is_slow: bool,
    },
    Rf3052,
    Rf3290,
    Rf5390,
    Rf5592,
}

impl Radio {
    /// From the number that is written inside the card.
    pub fn read(number: u16) -> Option<Self> {
        Some(match number {
            1 | 3 => Self::Old { has_five: false },
            2 | 4 => Self::Old { has_five: true },
            5 | 7 | 8 | 0xB => Self::Rf3020 { is_slow: false },
            6 => Self::Rf3020 { is_slow: true },
            9 => Self::Rf3052,
            0x3290 => Self::Rf3290,
            0x3070 | 0x5360 | 0x5362 | 0x5370 | 0x5372 | 0x5390 | 0x5392 => Self::Rf5390,
            0x5592 => Self::Rf5592,
            _ => return None,
        })
    }

    pub fn has_five(self) -> bool {
        matches!(
            self,
            Self::Old { has_five: true } | Self::Rf3052 | Self::Rf5592
        )
    }
}
