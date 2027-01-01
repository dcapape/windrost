//! What the others have in the module of each model, for the one of wifi 7: most of it is the same, and
//! something is done here in another way or not at all.

use crate::card::{Card, Done};
use crate::link::Link;
use crate::names::*;
use crate::parts::Chan;
pub(crate) use crate::rtl8922a::{
    bb_reset, bb_sethw, btc_init_cfg, ctrl_btg_bt_rx, power_trim, rfk_init, set_channel,
    set_channel_help, set_txpwr_ctrl,
};
use crate::rtl8922a::{set_tx_shape, set_txpwr_diff, set_txpwr_ref, set_txpwr_sar_diff};

/// Its powers do not need it.
pub(crate) fn init_txpwr_unit<L: Link>(_card: &mut Card<L>, _half: u32) -> Done<L, i32> {
    Ok(0)
}

/// How Bluetooth is connected, from the kind of board.
pub(crate) fn btc_set_rfe<L: Link>(card: &mut Card<L>) -> Done<L> {
    let board = card.efuse.rfe_type;
    let btc = &mut card.btc;
    btc.mdinfo.ant.num = 2;
    if board == 0 {
        return Ok(());
    }
    if board.is_multiple_of(2) && card.hal.cv != 0 {
        btc.mdinfo.ant.num = 3;
    }
    btc.ant_type = match btc.mdinfo.ant.num {
        3 => BTC_ANT_DEDICATED,
        _ => BTC_ANT_SHARED,
    } as u8;
    btc.btg_pos = RF_PATH_B as u8;
    Ok(())
}

pub(crate) fn rfk_channel<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.calibrate_place()
}

pub(crate) fn rfk_band_changed<L: Link>(card: &mut Card<L>, half: u32, chan: &Chan) -> Done<L> {
    card.calibrate_powers(half, chan, true)
}

/// Its program takes care of it.
pub(crate) fn rfk_scan<L: Link>(_card: &mut Card<L>, _starts: bool) -> Done<L> {
    Ok(())
}

pub(crate) fn rfk_track<L: Link>(_card: &mut Card<L>) -> Done<L> {
    Ok(())
}

/// The guide does not measure it: it always says this.
pub(crate) fn get_thermal<L: Link>(_card: &mut Card<L>, _radio: u32) -> Done<L, u8> {
    Ok(80)
}

pub(crate) fn set_txpwr<L: Link>(card: &mut Card<L>, chan: &Chan, half: u32) -> Done<L> {
    card.power_by_rate_seven(half)?;
    card.power_offsets_seven(half)?;
    set_tx_shape(card, chan, half)?;
    card.power_limits_seven(half)?;
    card.power_limits_by_part_seven(half)?;
    set_txpwr_diff(card, chan, half)?;
    set_txpwr_ref(card, half)?;
    set_txpwr_sar_diff(card, chan, half)
}
