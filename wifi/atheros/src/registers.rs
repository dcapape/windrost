//! The registers with the names of the maker. Most of them are in a table made from the guide. Here are
//! those whose place depends on the chip, or on a number.

#![allow(non_snake_case)]

use crate::Kind;
pub use crate::tables::registers::*;

/// How far the registers of an antenna are from those of the next one.
const CHAIN: u32 = 0x1000;

pub const AR_WA: u32 = 0x4004;
pub const AR_SREV: u32 = 0x4020;
pub const AR_PCIE_PM_CTRL: u32 = 0x4014;
pub const AR_INTR_SYNC_CAUSE: u32 = 0x4028;
pub const AR_INTR_SYNC_ENABLE: u32 = 0x402C;
pub const AR_INTR_ASYNC_MASK: u32 = 0x4030;
pub const AR_INTR_SYNC_MASK: u32 = 0x4034;
pub const AR_INTR_ASYNC_ENABLE: u32 = 0x403C;
pub const AR_GPIO_IN: u32 = 0x404C;
pub const AR_GPIO_OE_OUT: u32 = 0x4050;
pub const AR_GPIO_INPUT_EN_VAL: u32 = 0x405C;
pub const AR_GPIO_INPUT_MUX1: u32 = 0x4060;
pub const AR_GPIO_OUTPUT_MUX1: u32 = 0x4068;
pub const AR_EEPROM_STATUS_DATA: u32 = 0x4084;
pub const AR_OBS: u32 = 0x4088;
pub const AR_INTR_PRIO_SYNC_ENABLE: u32 = 0x40C4;
pub const AR_INTR_PRIO_ASYNC_MASK: u32 = 0x40C8;
pub const AR_INTR_PRIO_SYNC_MASK: u32 = 0x40CC;
pub const AR_INTR_PRIO_ASYNC_ENABLE: u32 = 0x40D4;
pub const AR_RTC_RC: u32 = 0x7000;
pub const AR_RTC_PLL_CONTROL: u32 = 0x7014;
pub const AR_RTC_RESET: u32 = 0x7040;
pub const AR_RTC_STATUS: u32 = 0x7044;
pub const AR_RTC_SLEEP_CLK: u32 = 0x7048;
pub const AR_RTC_FORCE_WAKE: u32 = 0x704C;
pub const AR_CR_RXE: u32 = 0x0C;
pub const AR_RTC_STATUS_M: u32 = 0xF;
pub const AR_GPIO_PDPU: u32 = 0x4090;
pub const AR_INTR_SYNC_RADM_CPL_TIMEOUT: u32 = 0x1000;
pub const AR_INTR_SYNC_LOCAL_TIMEOUT: u32 = 0x2000;

/// Those that all of the chips of the maker have, also the older ones.
pub const AR_MIBC: u32 = 0x40;
pub const AR_MIBC_FMC: u32 = 2;
pub const AR_STA_ID0: u32 = 0x8000;
pub const AR_STA_ID1: u32 = 0x8004;
pub const AR_STA_ID1_SADH_MASK: u32 = 0xFFFF;
pub const AR_BSSMSKL: u32 = 0x80E0;
pub const AR_BSSMSKU: u32 = 0x80E4;
pub const AR_TFCNT: u32 = 0x80EC;
pub const AR_RFCNT: u32 = 0x80F0;
pub const AR_RCCNT: u32 = 0x80F4;
pub const AR_CCCNT: u32 = 0x80F8;

pub const AR9300_OTP_BASE: u32 = 0x1_4000;
pub const AR9300_OTP_STATUS: u32 = 0x1_5F18;
pub const AR9300_OTP_READ_DATA: u32 = 0x1_5F1C;
pub const AR9300_OTP_STATUS_TYPE: u32 = 7;
pub const AR9300_OTP_STATUS_VALID: u32 = 4;

pub const AR_PHY_AGC_CONTROL: u32 = 0xA2C4;
pub const AR_PHY_SPUR_MASK_A: u32 = 0xA220;
pub const AR_PHY_SPUR_MASK_B: u32 = 0xA224;
pub const AR_PHY_CHAN_INFO_MEMORY: u32 = 0xA370;
pub const AR_CH0_TOP_XPABIASLVL: u32 = 0x300;
/// Of the AR9485.
pub const AR_CH0_TOP2: u32 = 0x1_6284;
pub const AR_CH0_TOP2_XPABIASLVL: u32 = 0xF000;

pub fn AR_CH0_TOP(kind: Kind) -> u32 {
    match kind {
        _ if kind.is_9300() => 0x1_6288,
        _ if kind.has_bluetooth() => 0x1_628C,
        _ => 0x1_6280,
    }
}

pub fn AR_CH0_THERM(kind: Kind) -> u32 {
    match kind {
        _ if kind.is_9300() => 0x1_6290,
        _ if kind.has_bluetooth() => 0x1_6294,
        _ => 0x1_628C,
    }
}

pub fn AR_CH0_XTAL(kind: Kind) -> u32 {
    match kind {
        _ if kind.is_9300() => 0x1_6294,
        _ if kind.has_bluetooth() => 0x1_6298,
        _ => 0x1_6290,
    }
}

pub fn AR_PHY_PMU1(kind: Kind) -> u32 {
    if kind.has_bluetooth() {
        0x1_6340
    } else {
        0x1_6C40
    }
}

pub fn AR_PHY_PMU2(kind: Kind) -> u32 {
    AR_PHY_PMU1(kind) + 4
}

pub fn AR_PHY_TX_IQCAL_CONTROL_0(kind: Kind) -> u32 {
    if kind.is_9485() { 0xA5C4 } else { 0xA644 }
}

pub fn AR_PHY_TX_IQCAL_CONTROL_1(kind: Kind) -> u32 {
    if kind.is_9485() { 0xA5C8 } else { 0xA648 }
}

pub fn AR_PHY_TX_IQCAL_START(kind: Kind) -> u32 {
    if kind.is_9485() { 0xA5C4 } else { 0xA640 }
}

/// Of an antenna.
pub fn AR_PHY_TX_IQCAL_STATUS(kind: Kind, chain: u32) -> u32 {
    let first = if kind.is_9485() { 0xA5F0 } else { 0xA68C };
    first + chain * CHAIN
}

pub fn AR_PHY_TX_IQCAL_CORR_COEFF(kind: Kind, chain: u32, at: u32) -> u32 {
    let first = if kind.is_9485() { 0xA5D0 } else { 0xA650 };
    first + chain * CHAIN + at * 4
}

pub fn AR_PHY_CHAN_INFO_TAB(chain: u32) -> u32 {
    AR_PHY_CHAN_INFO_TAB_0 + chain * CHAIN
}

pub fn AR_PHY_CCA(chain: u32) -> u32 {
    AR_PHY_CCA_0 + chain * CHAIN
}

pub fn AR_PHY_RX_IQCAL_CORR(chain: u32) -> u32 {
    AR_PHY_RX_IQCAL_CORR_B0 + chain * CHAIN
}

/// The three measures of the difference between the two halves of the signal.
pub fn AR_PHY_CAL_MEAS(chain: u32, which: u32) -> u32 {
    AR_PHY_IQ_ADC_MEAS_0_B0 + chain * CHAIN + which * 4
}

pub fn AR_PHY_EXT_ATTEN_CTL(chain: u32) -> u32 {
    AR_PHY_EXT_ATTEN_CTL_0 + chain * CHAIN
}

pub fn AR_PHY_SWITCH_CHAIN(chain: u32) -> u32 {
    AR_PHY_SWITCH_CHAIN_0 + chain * CHAIN
}

pub fn AR_PHY_RTT_TABLE_SW_INTF_B(chain: u32) -> u32 {
    0xA584 + chain.min(1) * CHAIN
}

pub fn AR_PHY_RTT_TABLE_SW_INTF_1_B(chain: u32) -> u32 {
    0xA588 + chain.min(1) * CHAIN
}

pub fn AR_PHY_65NM_RXRF_GAINSTAGES(chain: u32) -> u32 {
    0x1_6008 + chain * 0x400
}

pub fn AR_PHY_65NM_RXRF_AGC(chain: u32) -> u32 {
    0x1_600C + chain * 0x400
}

pub fn AR_PHY_65NM_RXTX2(chain: u32) -> u32 {
    0x1_6104 + chain * 0x400
}

pub fn AR_PHY_POWER_TX_RATE(at: u32) -> u32 {
    0xA3C0 + at * 4
}

pub fn AR_QTXDP(queue: u32) -> u32 {
    AR_Q0_TXDP + queue * 4
}

pub fn AR_QMISC(queue: u32) -> u32 {
    AR_Q0_MISC + queue * 4
}

pub fn AR_QSTS(queue: u32) -> u32 {
    AR_Q0_STS + queue * 4
}

pub fn AR_DQCUMASK(queue: u32) -> u32 {
    AR_D0_QCUMASK + queue * 4
}

pub fn AR_DLCL_IFS(queue: u32) -> u32 {
    AR_D0_LCL_IFS + queue * 4
}

pub fn AR_DRETRY_LIMIT(queue: u32) -> u32 {
    AR_D0_RETRY_LIMIT + queue * 4
}

pub fn AR_DCHNTIME(queue: u32) -> u32 {
    AR_D0_CHNTIME + queue * 4
}

pub fn AR_DMISC(queue: u32) -> u32 {
    AR_D0_MISC + queue * 4
}

pub fn AR_BT_COEX_BT_WEIGHTS(at: u32) -> u32 {
    0x83AC + at * 4
}

pub fn AR_BTCOEX_MAX_TXPWR(at: u32) -> u32 {
    0x18C0 + at * 4
}

pub fn AR_PHY_CCA_CTRL(chain: u32) -> u32 {
    AR_PHY_CCA_CTRL_0 + chain * CHAIN
}

/// It has another place in those that have Bluetooth.
pub fn AR_PHY_SYNTH4_LONG_SHIFT_SELECT(kind: Kind) -> u32 {
    if kind.has_bluetooth() { 1 } else { 2 }
}
