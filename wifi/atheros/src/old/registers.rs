//! The registers of the older chips, with the names of the maker. Most of them are in a table made from the
//! guide. Here are those whose place depends on something.

#![allow(non_snake_case)]

pub use crate::registers::{AR_QTXDP, AR_STA_ID1};
pub use crate::tables::old_registers::*;

/// How far the registers of an antenna are from those of the next one.
pub const CHAIN: u32 = 0x1000;

pub const AR_CR_RXE: u32 = 0x04;
pub const AR_WA: u32 = 0x4004;
pub const AR_PCIE_PM_CTRL: u32 = 0x4014;
pub const AR_AHB_MODE: u32 = 0x4024;
pub const AR_INTR_SYNC_CAUSE: u32 = 0x4028;
pub const AR_INTR_SYNC_ENABLE: u32 = 0x402C;
pub const AR_INTR_SYNC_MASK: u32 = 0x4034;
pub const AR_INTR_SYNC_RADM_CPL_TIMEOUT: u32 = 0x1000;
pub const AR_INTR_SYNC_LOCAL_TIMEOUT: u32 = 0x2000;
/// `AR_INTR_SYNC_DEFAULT`: what is worth stopping for.
pub const AR_INTR_SYNC_DEFAULT: u32 = 0x2_3F60;
pub const AR_GPIO_IN_OUT: u32 = 0x4048;
pub const AR_GPIO_OE_OUT: u32 = 0x404C;
pub const AR_GPIO_INPUT_EN_VAL: u32 = 0x4054;
pub const AR_EEPROM_STATUS_DATA: u32 = 0x407C;
pub const AR_OBS: u32 = 0x4080;
pub const AR_RTC_RC: u32 = 0x7000;
pub const AR_RTC_PLL_CONTROL: u32 = 0x7014;
pub const AR_RTC_RESET: u32 = 0x7040;
pub const AR_RTC_STATUS: u32 = 0x7044;
pub const AR_RTC_SLEEP_CLK: u32 = 0x7048;
pub const AR_RTC_FORCE_WAKE: u32 = 0x704C;
pub const AR_RTC_STATUS_M: u32 = 0xF;

/// The registers that turn bits into a signal, by their number.
pub const fn AR_PHY(number: u32) -> u32 {
    0x9800 + number * 4
}

pub fn AR_PHY_TIMING_CTRL4(chain: u32) -> u32 {
    0x9920 + chain * CHAIN
}

pub fn AR_PHY_CAL_MEAS_0(chain: u32) -> u32 {
    0x9C10 + chain * CHAIN
}

pub fn AR_PHY_CAL_MEAS_1(chain: u32) -> u32 {
    0x9C14 + chain * CHAIN
}

pub fn AR_PHY_CAL_MEAS_2(chain: u32) -> u32 {
    0x9C18 + chain * CHAIN
}
