//! What the registers of the older chips have to have at the start, and which of the tables of how much each
//! step amplifies a board wants.

use crate::tables::older::*;
use crate::{Kind, Model};

pub struct Start {
    pub bands: &'static [[u32; 3]],
    pub same: &'static [[u32; 2]],
}

pub fn start(kind: Kind) -> Start {
    match kind.model {
        Model::Ar9271 => Start {
            bands: &AR9271_MODES_9271,
            same: &AR9271_COMMON_9271,
        },
        Model::Ar9287 => Start {
            bands: &AR9287_MODES_9287_1_1,
            same: &AR9287_COMMON_9287_1_1,
        },
        Model::Ar9280 => Start {
            bands: &AR9280_MODES_9280_2,
            same: &AR9280_COMMON_9280_2,
        },
        Model::Ar5416 | Model::Ar5418 => Start {
            bands: &AR5416_MODES,
            same: &AR5416_COMMON,
        },
        Model::Ar9160 => Start {
            bands: &AR5416_MODES_9160,
            same: &AR5416_COMMON_9160,
        },
        _ => Start {
            bands: &AR9285_MODES_9285_1_2,
            same: &AR9285_COMMON_9285_1_2,
        },
    }
}

/// For what goes out. The boards with an amplifier want another one.
pub fn sent_gain(kind: Kind, which: u8) -> &'static [[u32; 3]] {
    const IS_LOUD: u8 = 1;
    match (kind.model, which == IS_LOUD) {
        _ if kind.has_radio_outside() => &[],
        (Model::Ar9271, false) => &AR9271_MODES_NORMAL_POWER_TX_GAIN_9271,
        (Model::Ar9271, true) => &AR9271_MODES_HIGH_POWER_TX_GAIN_9271,
        (Model::Ar9287, _) => &AR9287_MODES_TX_GAIN_9287_1_1,
        (Model::Ar9280, false) => &AR9280_MODES_ORIGINAL_TX_GAIN_9280_2,
        (Model::Ar9280, true) => &AR9280_MODES_HIGH_POWER_TX_GAIN_9280_2,
        (_, false) if kind.is_9285e() => &AR9285_MODES_XE2_0_NORMAL_POWER,
        (_, true) if kind.is_9285e() => &AR9285_MODES_XE2_0_HIGH_POWER,
        (_, false) => &AR9285_MODES_ORIGINAL_TX_GAIN_9285_1_2,
        (_, true) => &AR9285_MODES_HIGH_POWER_TX_GAIN_9285_1_2,
    }
}

/// For what comes in. Those that are not here have it with the rest.
pub fn heard_gain(kind: Kind, which: u8) -> &'static [[u32; 3]] {
    match (kind.model, which) {
        (Model::Ar9287, _) => &AR9287_MODES_RX_GAIN_9287_1_1,
        (Model::Ar9280, 0) => &AR9280_MODES_BACKOFF_23DB_RXGAIN_9280_2,
        (Model::Ar9280, 1) => &AR9280_MODES_BACKOFF_13DB_RXGAIN_9280_2,
        (Model::Ar9280, _) => &AR9280_MODES_ORIGINAL_RXGAIN_9280_2,
        _ => &[],
    }
}

/// In 5 GHz the AR9280 goes with a faster clock.
pub fn fast_clock(kind: Kind) -> &'static [[u32; 2]] {
    match kind.model {
        Model::Ar9280 => &AR9280_MODES_FAST_CLOCK_9280_2,
        _ => &[],
    }
}

/// How the signal of 802.11b is shaped in the AR9287, which in Japan is another way in the last channel.
pub fn shape(is_last: bool) -> &'static [[u32; 2]] {
    if is_last {
        &AR9287_COMMON_JAPAN_2484_CCK_FIR_COEFF_9287_1_1
    } else {
        &AR9287_COMMON_NORMAL_CCK_FIR_COEFF_9287_1_1
    }
}

/// Of those with the radio outside: what goes to what converts the signal.
pub fn converter(kind: Kind) -> &'static [[u32; 2]] {
    match (kind.model, kind.revision) {
        (Model::Ar9160, 1) => &AR5416_ADDAC_9160_1_1,
        (Model::Ar9160, _) => &AR5416_ADDAC_9160,
        _ => &AR5416_ADDAC,
    }
}

/// How much each step of what comes in amplifies.
pub fn first_gain() -> &'static [[u32; 3]] {
    &AR5416_BB_RF_GAIN
}

/// The one of the banks of the radio that depends on the board.
pub fn sixth_bank(kind: Kind) -> &'static [[u32; 3]] {
    if kind.is_5416() {
        &AR5416_BANK6_TPC
    } else {
        &AR5416_BANK6_TPC_9100
    }
}

/// The link with the computer.
pub static BUS: &[[u32; 2]] = &AR9280_PCIE_PHY_CLKREQ_ALWAYS_ON_L1_9280;
