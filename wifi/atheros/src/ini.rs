//! Which numbers go in the registers of each chip at the start.

use crate::tables::newer::*;
use crate::{Kind, Model};

/// Some have another value in each band.
#[derive(Clone, Copy)]
pub enum Rows {
    Same(&'static [[u32; 2]]),
    Bands(&'static [[u32; 3]]),
}

impl Rows {
    pub fn each(self, is_five: bool) -> impl Iterator<Item = [u32; 2]> {
        let (same, bands): (&[[u32; 2]], &[[u32; 3]]) = match self {
            Self::Same(rows) => (rows, &[]),
            Self::Bands(rows) => (&[], rows),
        };
        let bands = bands
            .iter()
            .map(move |&[register, five, two]| [register, if is_five { five } else { two }]);
        same.iter().copied().chain(bands)
    }
}

use Rows::{Bands, Same};

const NONE: Rows = Same(&[]);

/// They are written in this order: what is first of each part, then what is in the middle, and then the
/// last.
pub struct Start {
    /// Of each time: the chip, what is in charge of the air, the signal and the radio.
    pub parts: [[Rows; 4]; 3],
    /// Only of the AR9462.
    pub antennas: Rows,
    /// For 5 GHz, where the clock goes faster.
    pub fast_clock: &'static [[u32; 2]],
    /// For channel 14.
    pub last_channel: &'static [[u32; 2]],
    /// Of its link with the computer.
    pub bus: &'static [[u32; 2]],
}

static OF_9485: Start = Start {
    parts: [
        [
            Same(&AR9485_1_1_SOC_PREAMBLE),
            NONE,
            Same(&AR9485_1_1),
            NONE,
        ],
        [
            NONE,
            Same(&AR9485_1_1_MAC_CORE),
            Same(&AR9485_1_1_BASEBAND_CORE),
            Same(&AR9485_1_1_RADIO_CORE),
        ],
        [
            NONE,
            Bands(&AR9485_1_1_MAC_POSTAMBLE),
            Bands(&AR9485_1_1_BASEBAND_POSTAMBLE),
            Same(&AR9485_1_1_RADIO_POSTAMBLE),
        ],
    ],
    antennas: NONE,
    fast_clock: &[],
    last_channel: &AR9485_1_1_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &AR9485_1_1_PCIE_PHY_CLKREQ_DISABLE_L1,
};

static OF_9462_1: Start = Start {
    parts: [
        [Same(&AR9462_2P1_SOC_PREAMBLE), NONE, NONE, NONE],
        [
            NONE,
            Same(&AR9462_2P1_MAC_CORE),
            Same(&AR9462_2P1_BASEBAND_CORE),
            Same(&AR9462_2P1_RADIO_CORE),
        ],
        [
            Bands(&AR9462_2P1_SOC_POSTAMBLE),
            Bands(&AR9462_2P1_MAC_POSTAMBLE),
            Bands(&AR9462_2P1_BASEBAND_POSTAMBLE),
            Bands(&AR9462_2P1_RADIO_POSTAMBLE),
        ],
    ],
    antennas: Bands(&AR9462_2P1_RADIO_POSTAMBLE_SYS2ANT),
    fast_clock: &AR9462_2P1_MODES_FAST_CLOCK,
    last_channel: &AR9462_2P1_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &AR9462_2P1_PCIEPHY_CLKREQ_DISABLE_L1,
};

static OF_9462: Start = Start {
    parts: [
        [Same(&AR9462_2P0_SOC_PREAMBLE), NONE, NONE, NONE],
        [
            NONE,
            Same(&AR9462_2P0_MAC_CORE),
            Same(&AR9462_2P0_BASEBAND_CORE),
            Same(&AR9462_2P0_RADIO_CORE),
        ],
        [
            Bands(&AR9462_2P0_SOC_POSTAMBLE),
            Bands(&AR9462_2P0_MAC_POSTAMBLE),
            Bands(&AR9462_2P0_BASEBAND_POSTAMBLE),
            Bands(&AR9462_2P0_RADIO_POSTAMBLE),
        ],
    ],
    antennas: Bands(&AR9462_2P0_RADIO_POSTAMBLE_SYS2ANT),
    fast_clock: &AR9462_2P0_MODES_FAST_CLOCK,
    last_channel: &AR9462_2P0_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &AR9462_2P0_PCIEPHY_CLKREQ_DISABLE_L1,
};

static OF_9580: Start = Start {
    parts: [
        [Same(&AR9580_1P0_SOC_PREAMBLE), NONE, NONE, NONE],
        [
            NONE,
            Same(&AR9580_1P0_MAC_CORE),
            Same(&AR9580_1P0_BASEBAND_CORE),
            Same(&AR9580_1P0_RADIO_CORE),
        ],
        [
            Bands(&AR9580_1P0_SOC_POSTAMBLE),
            Bands(&AR9580_1P0_MAC_POSTAMBLE),
            Bands(&AR9580_1P0_BASEBAND_POSTAMBLE),
            Bands(&AR9580_1P0_RADIO_POSTAMBLE),
        ],
    ],
    antennas: NONE,
    fast_clock: &AR9580_1P0_MODES_FAST_CLOCK,
    last_channel: &AR9580_1P0_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &[],
};

static OF_9565_1: Start = Start {
    parts: [
        [Same(&AR9565_1P1_SOC_PREAMBLE), NONE, NONE, NONE],
        [
            NONE,
            Same(&AR9565_1P1_MAC_CORE),
            Same(&AR9565_1P1_BASEBAND_CORE),
            Same(&AR9565_1P1_RADIO_CORE),
        ],
        [
            Bands(&AR9565_1P1_SOC_POSTAMBLE),
            Bands(&AR9565_1P1_MAC_POSTAMBLE),
            Bands(&AR9565_1P1_BASEBAND_POSTAMBLE),
            Bands(&AR9565_1P1_RADIO_POSTAMBLE),
        ],
    ],
    antennas: NONE,
    fast_clock: &AR9565_1P1_MODES_FAST_CLOCK,
    last_channel: &AR9565_1P1_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &AR9565_1P1_PCIEPHY_CLKREQ_DISABLE_L1,
};

static OF_9565: Start = Start {
    parts: [
        [Same(&AR9565_1P0_SOC_PREAMBLE), NONE, NONE, NONE],
        [
            NONE,
            Same(&AR9565_1P0_MAC_CORE),
            Same(&AR9565_1P0_BASEBAND_CORE),
            Same(&AR9565_1P0_RADIO_CORE),
        ],
        [
            Bands(&AR9565_1P0_SOC_POSTAMBLE),
            Bands(&AR9565_1P0_MAC_POSTAMBLE),
            Bands(&AR9565_1P0_BASEBAND_POSTAMBLE),
            Bands(&AR9565_1P0_RADIO_POSTAMBLE),
        ],
    ],
    antennas: NONE,
    fast_clock: &AR9565_1P0_MODES_FAST_CLOCK,
    last_channel: &AR9565_1P0_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &AR9565_1P0_PCIEPHY_CLKREQ_DISABLE_L1,
};

static OF_9300: Start = Start {
    parts: [
        [Same(&AR9300_2P2_SOC_PREAMBLE), NONE, NONE, NONE],
        [
            NONE,
            Same(&AR9300_2P2_MAC_CORE),
            Same(&AR9300_2P2_BASEBAND_CORE),
            Same(&AR9300_2P2_RADIO_CORE),
        ],
        [
            Bands(&AR9300_2P2_SOC_POSTAMBLE),
            Bands(&AR9300_2P2_MAC_POSTAMBLE),
            Bands(&AR9300_2P2_BASEBAND_POSTAMBLE),
            Bands(&AR9300_2P2_RADIO_POSTAMBLE),
        ],
    ],
    antennas: NONE,
    fast_clock: &AR9300_MODES_FAST_CLOCK_2P2,
    last_channel: &AR9300_2P2_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484,
    bus: &AR9300_PCIE_PHY_PLL_ON_CLKREQ_DISABLE_L1_2P2,
};

/// It is large: it stays where it is.
pub fn start(kind: Kind) -> &'static Start {
    match (kind.model, kind.revision) {
        (Model::Ar9485, _) => &OF_9485,
        (Model::Ar9462, 3) => &OF_9462_1,
        (Model::Ar9462, _) => &OF_9462,
        (Model::Ar9580, _) => &OF_9580,
        (Model::Ar9565, 2) => &OF_9565_1,
        (Model::Ar9565, _) => &OF_9565,
        // The older ones have theirs apart.
        _ => &OF_9300,
    }
}

/// How strong each step is when it speaks, which depends on what the board has after the chip. `ath9k`
/// gives an AR9300's to some boards of other chips: those are not known here.
pub fn sent_gain(kind: Kind, which: u8) -> Option<&'static [[u32; 3]]> {
    let which = if which >= 8 { 0 } else { which };
    Some(match kind.model {
        Model::Ar9485 => match which {
            1 => &AR9485_MODES_HIGH_OB_DB_TX_GAIN_1_1,
            2 => &AR9485_MODES_LOW_OB_DB_TX_GAIN_1_1,
            3 => &AR9485_MODES_HIGH_POWER_TX_GAIN_1_1,
            4 => return None,
            5 => &AR9485_MODES_GREEN_OB_DB_TX_GAIN_1_1,
            6 => &AR9485_MODES_GREEN_SPUR_OB_DB_TX_GAIN_1_1,
            _ => &AR9485_MODES_LOWEST_OB_DB_TX_GAIN_1_1,
        },
        Model::Ar9580 => match which {
            0 => &AR9580_1P0_LOWEST_OB_DB_TX_GAIN_TABLE,
            1 => &AR9580_1P0_HIGH_OB_DB_TX_GAIN_TABLE,
            3 => &AR9580_1P0_HIGH_POWER_TX_GAIN_TABLE,
            4 => &AR9580_1P0_MIXED_OB_DB_TX_GAIN_TABLE,
            5 => &AR9580_1P0_TYPE5_TX_GAIN_TABLE,
            6 => &AR9580_1P0_TYPE6_TX_GAIN_TABLE,
            _ => &AR9580_1P0_LOW_OB_DB_TX_GAIN_TABLE,
        },
        Model::Ar9462 => match (which, kind.revision) {
            (0, 3) => &AR9462_2P1_MODES_LOW_OB_DB_TX_GAIN,
            (0, _) => &AR9462_2P0_MODES_LOW_OB_DB_TX_GAIN,
            (1, 3) => &AR9462_2P1_MODES_HIGH_OB_DB_TX_GAIN,
            (1, _) => &AR9462_2P0_MODES_HIGH_OB_DB_TX_GAIN,
            (4, 3) => &AR9462_2P1_MODES_MIX_OB_DB_TX_GAIN,
            (4, _) => &AR9462_2P0_MODES_MIX_OB_DB_TX_GAIN,
            _ => return None,
        },
        Model::Ar9565 => match (which, kind.revision) {
            (1, 2) => &AR9565_1P1_MODES_HIGH_OB_DB_TX_GAIN_TABLE,
            (1, _) => &AR9565_1P0_MODES_HIGH_OB_DB_TX_GAIN_TABLE,
            (3, 2) => &AR9565_1P1_MODES_HIGH_POWER_TX_GAIN_TABLE,
            (3, _) => &AR9565_1P0_MODES_HIGH_POWER_TX_GAIN_TABLE,
            (4, _) => return None,
            (_, 2) => &AR9565_1P1_MODES_LOW_OB_DB_TX_GAIN_TABLE,
            _ => &AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE,
        },
        Model::Ar5416
        | Model::Ar5418
        | Model::Ar9160
        | Model::Ar9280
        | Model::Ar9285
        | Model::Ar2427
        | Model::Ar9287
        | Model::Ar9271
        | Model::Ar9280Usb
        | Model::Ar9287Usb => {
            return None;
        }
        Model::Ar9300 => match which {
            1 => &AR9300_MODES_HIGH_OB_DB_TX_GAIN_TABLE_2P2,
            2 => &AR9300_MODES_LOW_OB_DB_TX_GAIN_TABLE_2P2,
            3 => &AR9300_MODES_HIGH_POWER_TX_GAIN_TABLE_2P2,
            4 => &AR9300_MODES_MIXED_OB_DB_TX_GAIN_TABLE_2P2,
            5 if kind.revision == 3 => &AR9300_MODES_TYPE5_TX_GAIN_TABLE_2P2,
            _ => &AR9300_MODES_LOWEST_OB_DB_TX_GAIN_TABLE_2P2,
        },
    })
}

/// The same when it listens. The AR9462 can have two parts more, for boards that mix ways.
pub struct Heard {
    pub gain: &'static [[u32; 2]],
    pub mixed: &'static [[u32; 2]],
    pub mixed_bands: Rows,
    pub five: Rows,
}

pub fn heard_gain(kind: Kind, which: u8) -> Heard {
    let simple = |gain| Heard {
        gain,
        mixed: &[],
        mixed_bands: NONE,
        five: NONE,
    };
    match (kind.model, which, kind.revision) {
        (Model::Ar9485, 1..=3, _) => simple(&AR9485_COMMON_WO_XLNA_RX_GAIN_1_1),
        (Model::Ar9485, ..) => simple(&AR9485_COMMON_RX_GAIN_1_1),
        (Model::Ar9580, 1, _) => simple(&AR9580_1P0_WO_XLNA_RX_GAIN_TABLE),
        (Model::Ar9580, ..) => simple(&AR9580_1P0_RX_GAIN_TABLE),
        (Model::Ar9565, 1, 2) => simple(&AR9565_1P1_COMMON_WO_XLNA_RX_GAIN_TABLE),
        (Model::Ar9565, 1, _) => simple(&AR9565_1P0_COMMON_WO_XLNA_RX_GAIN_TABLE),
        (Model::Ar9565, _, 2) => simple(&AR9565_1P1_COMMON_RX_GAIN_TABLE),
        (Model::Ar9565, ..) => simple(&AR9565_1P0_COMMON_RX_GAIN_TABLE),
        (Model::Ar9300, 1, _) => simple(&AR9300_COMMON_WO_XLNA_RX_GAIN_TABLE_2P2),
        (Model::Ar9300, ..) => simple(&AR9300_COMMON_RX_GAIN_TABLE_2P2),
        (Model::Ar9462, 1, 3) => simple(&AR9462_2P1_COMMON_WO_XLNA_RX_GAIN),
        (Model::Ar9462, 1, _) => simple(&AR9462_2P0_COMMON_WO_XLNA_RX_GAIN),
        (Model::Ar9462, 2, 3) => Heard {
            gain: &AR9462_2P1_COMMON_MIXED_RX_GAIN,
            mixed: &AR9462_2P1_BASEBAND_CORE_MIX_RXGAIN,
            mixed_bands: Bands(&AR9462_2P1_BASEBAND_POSTAMBLE_MIX_RXGAIN),
            five: Bands(&AR9462_2P1_BASEBAND_POSTAMBLE_5G_XLNA),
        },
        (Model::Ar9462, 2, _) => Heard {
            gain: &AR9462_2P0_COMMON_MIXED_RX_GAIN,
            mixed: &AR9462_2P0_BASEBAND_CORE_MIX_RXGAIN,
            mixed_bands: Bands(&AR9462_2P0_BASEBAND_POSTAMBLE_MIX_RXGAIN),
            five: Bands(&AR9462_2P0_BASEBAND_POSTAMBLE_5G_XLNA),
        },
        (Model::Ar9462, 3, 3) => Heard {
            five: Bands(&AR9462_2P1_BASEBAND_POSTAMBLE_5G_XLNA),
            ..simple(&AR9462_2P1_COMMON_5G_XLNA_ONLY_RXGAIN)
        },
        (Model::Ar9462, 3, _) => Heard {
            five: Bands(&AR9462_2P0_BASEBAND_POSTAMBLE_5G_XLNA),
            ..simple(&AR9462_2P0_COMMON_5G_XLNA_ONLY_RXGAIN)
        },
        (Model::Ar9462, _, 3) => simple(&AR9462_2P1_COMMON_RX_GAIN),
        _ => simple(&AR9462_2P0_COMMON_RX_GAIN),
    }
}
