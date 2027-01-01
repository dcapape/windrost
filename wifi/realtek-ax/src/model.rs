//! What changes from one model to another: its name, its file, and the parts made from the guide that
//! are of each one.

use crate::card::{Card, Done};
use crate::link::{Link, Way};
use crate::names::*;
use crate::parts::{Chan, ChannelHelpParams, ChipInfo, PwrCfg};
use crate::{mac, rtl8851b, rtl8852a, rtl8852b, rtl8852bt, rtl8852c, rtl8922a, seven};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Rtl8851b,
    Rtl8852a,
    Rtl8852b,
    Rtl8852bt,
    Rtl8852c,
    Rtl8922a,
}

/// Does the same thing in the part of each model.
macro_rules! each {
    ($card:ident, $($call:tt)*) => {
        match $card.model {
            Model::Rtl8851b => rtl8851b::$($call)*,
            Model::Rtl8852a => rtl8852a::$($call)*,
            Model::Rtl8852b => rtl8852b::$($call)*,
            Model::Rtl8852bt => rtl8852bt::$($call)*,
            Model::Rtl8852c => rtl8852c::$($call)*,
            Model::Rtl8922a => seven::model::$($call)*,
        }
    };
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rtl8851b => "Realtek RTL8851B",
            Self::Rtl8852a => "Realtek RTL8852A",
            Self::Rtl8852b => "Realtek RTL8852B",
            Self::Rtl8852bt => "Realtek RTL8852BT",
            Self::Rtl8852c => "Realtek RTL8852C",
            Self::Rtl8922a => "Realtek RTL8922A",
        }
    }

    /// Its program, with the lists that it needs.
    pub fn firmware(self) -> &'static str {
        match self {
            Self::Rtl8851b => "rtw8851b_fw-1.bin",
            Self::Rtl8852a => "rtw8852a_fw-1.bin",
            Self::Rtl8852b => "rtw8852b_fw-2.bin",
            Self::Rtl8852bt => "rtw8852bt_fw-1.bin",
            Self::Rtl8852c => "rtw8852c_fw-2.bin",
            Self::Rtl8922a => "rtw8922a_fw-4.bin",
        }
    }

    pub(crate) fn chip(self) -> &'static ChipInfo {
        match self {
            Self::Rtl8851b => &rtl8851b::CHIP_INFO,
            Self::Rtl8852a => &rtl8852a::CHIP_INFO,
            Self::Rtl8852b => &rtl8852b::CHIP_INFO,
            Self::Rtl8852bt => &rtl8852bt::CHIP_INFO,
            Self::Rtl8852c => &rtl8852c::CHIP_INFO,
            Self::Rtl8922a => &rtl8922a::CHIP_INFO,
        }
    }

    /// Whether it prefers the other kind of program that some files have.
    pub(crate) fn has_newer(self) -> bool {
        matches!(self, Self::Rtl8851b | Self::Rtl8852b | Self::Rtl8852bt)
    }

    /// Its start does not want the whole piece of the security.
    pub(crate) fn shortens(self) -> bool {
        matches!(self, Self::Rtl8852b)
    }
}

/// What each model does in its own way. Those of wifi 7 do some of it in each of their halves, and the
/// others only have the first one.
impl<L: Link> Card<L> {
    pub fn switch_on(&mut self) -> Done<L, i32> {
        match self.model {
            Model::Rtl8851b => rtl8851b::pwr_on_func(self),
            Model::Rtl8852a => self.follow_steps(&rtl8852a::PWRON),
            Model::Rtl8852b => rtl8852b::pwr_on_func(self),
            Model::Rtl8852bt => rtl8852bt::pwr_on_func(self),
            Model::Rtl8852c => rtl8852c::pwr_on_func(self),
            Model::Rtl8922a => rtl8922a::pwr_on_func(self),
        }
    }

    pub fn switch_off(&mut self) -> Done<L, i32> {
        match self.model {
            Model::Rtl8851b => rtl8851b::pwr_off_func(self),
            Model::Rtl8852a => self.follow_steps(&rtl8852a::PWROFF),
            Model::Rtl8852b => rtl8852b::pwr_off_func(self),
            Model::Rtl8852bt => rtl8852bt::pwr_off_func(self),
            Model::Rtl8852c => rtl8852c::pwr_off_func(self),
            Model::Rtl8922a => rtl8922a::pwr_off_func(self),
        }
    }

    pub fn start_signal(&mut self) -> Done<L, i32> {
        match self.model {
            Model::Rtl8851b => rtl8851b::mac_enable_bb_rf(self),
            Model::Rtl8852a => mac::mac_enable_bb_rf(self),
            Model::Rtl8852b => rtl8852b::mac_enable_bb_rf(self),
            Model::Rtl8852bt => rtl8852bt::mac_enable_bb_rf(self),
            Model::Rtl8852c => rtl8852c::mac_enable_bb_rf(self),
            Model::Rtl8922a => rtl8922a::mac_enable_bb_rf(self),
        }
    }

    pub fn stop_signal(&mut self) -> Done<L, i32> {
        match self.model {
            Model::Rtl8851b => rtl8851b::mac_disable_bb_rf(self),
            Model::Rtl8852a => mac::mac_disable_bb_rf(self),
            Model::Rtl8852b => rtl8852b::mac_disable_bb_rf(self),
            Model::Rtl8852bt => rtl8852bt::mac_disable_bb_rf(self),
            Model::Rtl8852c => rtl8852c::mac_disable_bb_rf(self),
            Model::Rtl8922a => rtl8922a::mac_disable_bb_rf(self),
        }
    }

    pub fn reset_signal(&mut self, half: u32) -> Done<L> {
        each!(self, bb_reset(self, half))
    }

    pub fn set_signal(&mut self) -> Done<L> {
        each!(self, bb_sethw(self))
    }

    pub fn init_powers(&mut self) -> Done<L, i32> {
        each!(self, init_txpwr_unit(self, RTW89_PHY_0))
    }

    pub fn set_reference(&mut self, half: u32) -> Done<L> {
        each!(self, set_txpwr_ctrl(self, half))
    }

    /// What was measured of each one when it was made.
    pub fn trim(&mut self) -> Done<L> {
        each!(self, power_trim(self))
    }

    pub fn set_antennas(&mut self) -> Done<L> {
        match self.model {
            Model::Rtl8851b => rtl8851b::bb_cfg_txrx_path(self),
            Model::Rtl8852a => Ok(()),
            Model::Rtl8852b => rtl8852b::bb_cfg_txrx_path(self),
            Model::Rtl8852bt => rtl8852bt::bb_cfg_txrx_path(self),
            Model::Rtl8852c => rtl8852c::bb_cfg_txrx_path(self),
            Model::Rtl8922a => rtl8922a::bb_cfg_txrx_path(self),
        }
    }

    pub fn learn_bluetooth(&mut self) -> Done<L> {
        each!(self, btc_set_rfe(self))
    }

    pub fn start_bluetooth(&mut self) -> Done<L> {
        each!(self, btc_init_cfg(self))
    }

    /// Whether Bluetooth hears through the same antenna.
    pub fn share_antenna(&mut self, shares: bool, half: u32) -> Done<L> {
        each!(self, ctrl_btg_bt_rx(self, shares, half))
    }

    /// What there is around the chip in its board, where it matters.
    pub fn set_board(&mut self) -> Done<L> {
        match self.model {
            Model::Rtl8851b => rtl8851b::rfe_gpio(self),
            Model::Rtl8852a => rtl8852a::fem_setup(self),
            Model::Rtl8852b | Model::Rtl8852bt | Model::Rtl8852c | Model::Rtl8922a => Ok(()),
        }
    }

    /// What goes after the program that calibrates the radios.
    pub fn finish_list(&mut self) -> Done<L> {
        match self.model {
            Model::Rtl8851b => self.follow(&rtl8851b::NCTL_POST_DEFS),
            Model::Rtl8852a
            | Model::Rtl8852b
            | Model::Rtl8852bt
            | Model::Rtl8852c
            | Model::Rtl8922a => Ok(()),
        }
    }

    /// The calibrations that do not depend on the channel.
    pub fn calibrate_first(&mut self) -> Done<L> {
        each!(self, rfk_init(self))
    }

    /// Those of the channel where it is.
    pub fn calibrate(&mut self) -> Done<L> {
        each!(self, rfk_channel(self))
    }

    pub fn calibrate_band(&mut self, chan: &Chan, half: u32) -> Done<L> {
        each!(self, rfk_band_changed(self, half, chan))
    }

    pub fn calibrate_for_search(&mut self, starts: bool) -> Done<L> {
        self.scanning = starts;
        each!(self, rfk_scan(self, starts))
    }

    pub fn follow_calibrations(&mut self) -> Done<L> {
        each!(self, rfk_track(self))
    }

    pub fn read_heat(&mut self, radio: u32) -> Done<L, u8> {
        each!(self, get_thermal(self, radio))
    }

    pub fn change_channel(&mut self, chan: &Chan, half: u32) -> Done<L> {
        each!(self, set_channel(self, chan, half, half))
    }

    pub fn set_powers(&mut self, chan: &Chan, half: u32) -> Done<L> {
        each!(self, set_txpwr(self, chan, half))
    }

    /// Before the channel changes everything stops, and then it goes on.
    pub fn hold_for_channel(
        &mut self,
        starts: bool,
        kept: &mut ChannelHelpParams,
        chan: &Chan,
        half: u32,
    ) -> Done<L> {
        each!(self, set_channel_help(self, starts, kept, chan, half, half))
    }

    /// One of the models is turned on and off with a list.
    fn follow_steps(&mut self, steps: &[PwrCfg]) -> Done<L, i32> {
        const PATIENCE: u32 = 2_000_000;
        const LATE: i32 = -16;
        let ours = match L::WAY {
            Way::Pci => PWR_INTF_MSK_PCIE,
            Way::Usb => PWR_INTF_MSK_USB,
        };
        let cut = 1u32.checked_shl(self.hal.cv.into()).unwrap_or(0);
        for one in steps {
            if u32::from(one.intf_msk) & ours == 0 || u32::from(one.cv_msk) & cut == 0 {
                continue;
            }
            let (at, bits, value) = (one.addr.into(), one.msk, one.val & one.msk);
            match one.cmd.into() {
                PWR_CMD_WRITE => {
                    let old = self.read8(at)?;
                    self.write8(at, old & !bits | value)?;
                }
                PWR_CMD_POLL => {
                    let is_done = |card: &mut Self| Ok(card.read8(at)? & bits == value);
                    if self.poll(1000, PATIENCE, is_done)? != 0 {
                        return Ok(LATE);
                    }
                }
                PWR_CMD_DELAY if u32::from(one.val) == PWR_DELAY_US => self.wait(at)?,
                PWR_CMD_DELAY => self.wait(at * 1000)?,
                _ => break,
            }
        }
        Ok(0)
    }
}
