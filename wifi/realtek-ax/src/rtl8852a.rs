// Made from `rtw8852a_rfk.c`, `rtw8852a_rfk_table.c`, `rtw8852a_table.c`, `rtw8852a.c`
// of Linux `rtw89` by a small program that turns that C into Rust, a function at a time: the order of the registers, the waits and the sums are those of the guide, and each function says
// which one it was. It is not meant to be edited by hand.

// It keeps the shape of the C, also where Rust would say it in another way.
#![allow(unused, unreachable_code, clippy::all)]

use crate::card::four;
use crate::card::{Card, Done};
use crate::link::Link;
use crate::mac;
use crate::names::*;
use crate::parts::*;
use crate::phy;

const DPK_AGC_STEP_GAIN_ADJ: u32 = 1;
const DPK_AGC_STEP_GAIN_LOSS_IDX: u32 = 2;
const DPK_AGC_STEP_GL_GT_CRITERION: u32 = 3;
const DPK_AGC_STEP_GL_LT_CRITERION: u32 = 4;
const DPK_AGC_STEP_SET_TX_GAIN: u32 = 5;
const DPK_AGC_STEP_SYNC_DGAIN: u32 = 0;
const GAIN_LOSS: u32 = 0x13;
const ID_FLOK_COARSE: u32 = 1;
const ID_FLOK_FINE: u32 = 2;
const ID_NBRXK: u32 = 7;
const ID_NBTXK: u32 = 6;
const ID_RXAGC: u32 = 4;
const ID_RXK: u32 = 5;
const ID_TXAGC: u32 = 0;
const ID_TXK: u32 = 3;
const LBK_RXIQK: u32 = 6;
const MDPK_IDL: u32 = 0x11;
const RTW8852A_IQK_VER: u32 = 0x2a;
const RTW8852A_NCTL_VER: u32 = 0xd;
const SYNC: u32 = 0x10;
const TSSI_EXTRA_GROUP_BIT: u32 = 0x80000000;
const __DE_MASK: u32 = 0x3ff000;

/// `rtw8852a_bb_reset`
pub(crate) fn bb_reset<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_on(R_P0_TXPW_RSTB, B_P0_TXPW_RSTB_MANON)?;
    card.bb_on(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    card.bb_on(R_P1_TXPW_RSTB, B_P1_TXPW_RSTB_MANON)?;
    card.bb_on(R_P1_TSSI_TRK, B_P1_TSSI_TRK_EN)?;
    bb_reset_all(card, phy_idx)?;
    card.bb_off(R_P0_TXPW_RSTB, B_P0_TXPW_RSTB_MANON)?;
    card.bb_off(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    card.bb_off(R_P1_TXPW_RSTB, B_P1_TXPW_RSTB_MANON)?;
    card.bb_off(R_P1_TSSI_TRK, B_P1_TSSI_TRK_EN)?;
    Ok(())
}

/// `rtw8852a_bb_sethw`
pub(crate) fn bb_sethw<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_off(R_P0_EN_SOUND_WO_NDP, B_P0_EN_SOUND_WO_NDP)?;
    card.bb_off(R_P1_EN_SOUND_WO_NDP, B_P1_EN_SOUND_WO_NDP)?;
    if card.hal.cv <= 2 {
        card.bb_on(R_RSTB_WATCH_DOG, B_P0_RSTB_WATCH_DOG)?;
        card.bb_write(R_BRK_ASYNC_RST_EN_1, 0x864fa000)?;
        card.bb_write(R_BRK_ASYNC_RST_EN_2, 0x43f)?;
        card.bb_write(R_BRK_ASYNC_RST_EN_3, 0x7fff)?;
        card.bb_on(R_SPOOF_ASYNC_RST, B_SPOOF_ASYNC_RST)?;
        card.bb_on(R_P0_TXPW_RSTB, B_P0_TXPW_RSTB_MANON)?;
        card.bb_on(R_P1_TXPW_RSTB, B_P1_TXPW_RSTB_MANON)?;
        card.bb_on(R_PLCP_HISTOGRAM, B_STS_PARSING_TIME)?;
    }
    card.bb_set(R_CFO_TRK0, B_CFO_TRK_MSK, 0x1f)?;
    card.bb_set(R_CFO_TRK1, B_CFO_TRK_MSK, 0xc)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    card.bb_off(R_NDP_BRK0, B_NDP_RU_BRK)?;
    card.bb_on(R_NDP_BRK1, B_NDP_RU_BRK)?;
    bb_macid_ctrl_init(card, RTW89_PHY_0)?;
    Ok(())
}

/// `rtw8852a_set_channel`
pub(crate) fn set_channel<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    mac_idx: u32,
    phy_idx: u32,
) -> Done<L> {
    set_channel_mac(card, chan, mac_idx as u8)?;
    set_channel_bb(card, chan, phy_idx)?;
    Ok(())
}

/// `rtw8852a_set_channel_help`
pub(crate) fn set_channel_help<L: Link>(
    card: &mut Card<L>,
    enter: bool,
    p: &mut ChannelHelpParams,
    chan: &Chan,
    mac_idx: u32,
    phy_idx: u32,
) -> Done<L> {
    if enter {
        card.hold_sending(mac_idx as u8, &mut p.tx_en, RTW89_SCH_TX_SEL_ALL)?;
        mac::mac_cfg_ppdu_status(card, mac_idx as u8, false)?;
        dfs_en(card, false)?;
        tssi_cont_en_phyidx(card, false, phy_idx as u8)?;
        adc_en(card, false)?;
        card.wait(0x28)?;
        bb_reset_en(card, phy_idx, false)?;
    } else {
        mac::mac_cfg_ppdu_status(card, mac_idx as u8, true)?;
        adc_en(card, true)?;
        dfs_en(card, true)?;
        tssi_cont_en_phyidx(card, true, phy_idx as u8)?;
        bb_reset_en(card, phy_idx, true)?;
        card.go_on_sending(mac_idx as u8, p.tx_en)?;
    }
    Ok(())
}

/// `rtw8852a_rfk_init`
pub(crate) fn rfk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    whole_rck(card)?;
    whole_dack(card, RTW89_CHANCTX_0)?;
    whole_rx_dck(card, RTW89_PHY_0, true, RTW89_CHANCTX_0)?;
    Ok(())
}

/// `rtw8852a_rfk_channel`
pub(crate) fn rfk_channel<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chanctx_idx: u32 = card.link.chanctx_idx;
    let phy_idx: u32 = card.link.phy_idx as u32;
    whole_rx_dck(card, phy_idx, true, chanctx_idx)?;
    whole_iqk(card, phy_idx, chanctx_idx)?;
    tssi(card, phy_idx, chanctx_idx)?;
    whole_dpk(card, phy_idx, chanctx_idx)?;
    Ok(())
}

/// `rtw8852a_rfk_band_changed`
pub(crate) fn rfk_band_changed<L: Link>(card: &mut Card<L>, phy_idx: u32, chan: &Chan) -> Done<L> {
    tssi_scan(card, phy_idx, chan)?;
    Ok(())
}

/// `rtw8852a_rfk_scan`
pub(crate) fn rfk_scan<L: Link>(card: &mut Card<L>, start: bool) -> Done<L> {
    {
        let v52 = card.link.phy_idx as u32;
        wifi_scan_notify(card, start, v52)?
    };
    Ok(())
}

/// `rtw8852a_rfk_track`
pub(crate) fn rfk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    whole_dpk_track(card)?;
    whole_tssi_track(card)?;
    Ok(())
}

/// `rtw8852a_fem_setup`
pub(crate) fn fem_setup<L: Link>(card: &mut Card<L>) -> Done<L> {
    match card.efuse.rfe_type as u32 {
        0xb | 0xc | 0x11 | 0x12 | 0x33 | 0x35 => {
            card.fem.epa_2g = true;
            card.fem.elna_2g = true;
            card.fem.epa_5g = true;
            card.fem.elna_5g = true;
        }
        9 | 0xa | 0xf | 0x10 => {
            card.fem.epa_5g = true;
            card.fem.elna_5g = true;
        }
        _ => {}
    }
    Ok(())
}

/// `rtw8852a_power_trim`
pub(crate) fn power_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    thermal_trim(card)?;
    pa_bias_trim(card)?;
    Ok(())
}

/// `rtw8852a_set_txpwr`
pub(crate) fn set_txpwr<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    card.power_by_rate()?;
    card.power_offsets()?;
    card.power_limits()?;
    card.power_limits_by_part()?;
    Ok(())
}

/// `rtw8852a_set_txpwr_ctrl`
pub(crate) fn set_txpwr_ctrl<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    set_txpwr_ref(card, phy_idx)?;
    Ok(())
}

/// `rtw8852a_init_txpwr_unit`
pub(crate) fn init_txpwr_unit<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = card.power_write(phy_idx as u8, R_AX_PWR_UL_CTRL2, 0x7763333)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.power_write(phy_idx as u8, R_AX_PWR_COEXT_CTRL, 0x1ebf004)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.power_write(phy_idx as u8, R_AX_PWR_UL_CTRL0, 0x2f8ff)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `rtw8852a_get_thermal`
pub(crate) fn get_thermal<L: Link>(card: &mut Card<L>, rf_path: u32) -> Done<L, u8> {
    if card.is_tssi_mode[rf_path as usize] {
        let addr: u32 = 0x1c10 + (rf_path << 13);
        return Ok(card.bb_get(addr, 0x3f000000)? as u8);
    }
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 0)?;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.wait(0xc8)?;
    Ok(card.rf_get(rf_path as u8, RR_TM, RR_TM_VAL)? as u8)
}

/// `rtw8852a_btc_init_cfg`
pub(crate) fn btc_init_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let mut coex_params: MacAxCoex = MacAxCoex {
        pta_mode: 0,
        direction: 0,
    };
    mac::mac_coex_init(card, &coex_params)?;
    btc_set_wl_pri(card, 1, true)?;
    btc_set_wl_pri(card, 2, true)?;
    card.rf_set(0, RR_WLSEL, 0xfffff, 0)?;
    card.rf_set(1, RR_WLSEL, 0xfffff, 0)?;
    if card.btc.ant_type == 0 {
        set_trx_mask(card, 0, 0, 0x5ff)?;
        set_trx_mask(card, 1, 0, 0x5ff)?;
        set_trx_mask(card, 0, 2, 0x5ff)?;
    } else {
        set_trx_mask(card, 0, 0, 0x5df)?;
        set_trx_mask(card, 1, 0, 0x5df)?;
    }
    card.write(R_BTC_BREAK_TABLE, BTC_BREAK_PARAM)?;
    card.on(R_AX_CSR_MODE, B_AX_BT_CNT_RST | B_AX_STATIS_BT_EN)?;
    Ok(())
}

/// `rtw8852a_btc_set_rfe`
pub(crate) fn btc_set_rfe<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.btc.mdinfo.rfe_type = card.efuse.rfe_type;
    card.btc.mdinfo.kt_ver = card.hal.cv;
    card.btc.mdinfo.bt_solo = 0;
    card.btc.mdinfo.bt0_sw_type = 0;
    if card.btc.mdinfo.rfe_type > 0 {
        card.btc.mdinfo.ant.num = (if (card.btc.mdinfo.rfe_type as u32 % 2) != 0 {
            2
        } else {
            3
        }) as u8;
    } else {
        card.btc.mdinfo.ant.num = 2;
    }
    card.btc.mdinfo.ant.diversity = 0;
    card.btc.mdinfo.ant.isolation = 0xa;
    card.btc.dm.ant_xmap = [[0; 3]; 2];
    if card.btc.mdinfo.ant.num == 3 {
        card.btc.mdinfo.ant.kind = 1;
        card.btc.mdinfo.bt0_pos = 0;
    } else {
        card.btc.mdinfo.ant.kind = 0;
        card.btc.mdinfo.bt0_pos = 1;
        card.btc.dm.ant_xmap[1][0] = 1;
    }
    card.btc.btg_pos = card.btc.mdinfo.ant.btg_pos;
    card.btc.ant_type = card.btc.mdinfo.ant.kind;
    Ok(())
}

/// `rtw8852a_ctrl_btg_bt_rx`
pub(crate) fn ctrl_btg_bt_rx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u32) -> Done<L> {
    if en {
        card.bb_set(R_PATH0_BTG, B_PATH0_BTG_SHEN, 1)?;
        card.bb_set(R_PATH1_BTG, B_PATH1_BTG_SHEN, 3)?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0)?;
    } else {
        card.bb_set(R_PATH0_BTG, B_PATH0_BTG_SHEN, 0)?;
        card.bb_set(R_PATH1_BTG, B_PATH1_BTG_SHEN, 0)?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0xf)?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P2, 4)?;
    }
    Ok(())
}

/// `rtw8852a_bb_reset_all`
pub(crate) fn bb_reset_all<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    Ok(())
}

/// `rtw8852a_bb_macid_ctrl_init`
pub(crate) fn bb_macid_ctrl_init<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    addr = R_AX_PWR_MACID_LMT_TABLE0;
    while addr <= R_AX_PWR_MACID_LMT_TABLE127 {
        card.power_write(phy_idx as u8, addr, 0)?;
        addr = addr.wrapping_add(4);
    }
    Ok(())
}

/// `rtw8852a_set_channel_bb`
pub(crate) fn set_channel_bb<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let cck_en: bool = chan.channel <= 0xe;
    let pri_ch_idx: u8 = chan.pri_ch_idx as u8;
    if cck_en {
        ctrl_sco_cck(card, chan.channel, chan.primary_channel, chan.band_width)?;
    }
    ctrl_ch(card, chan.channel, phy_idx)?;
    ctrl_bw(card, pri_ch_idx, chan.band_width as u8, phy_idx)?;
    if cck_en {
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 0)?;
    } else {
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
        bbrst_for_rfk(card, phy_idx)?;
    }
    spur_elimination(card, chan.channel)?;
    card.bb_set(R_MAC_PIN_SEL, B_CH_IDX_SEG0, chan.primary_channel as u32)?;
    bb_reset_all(card, phy_idx)?;
    Ok(())
}

/// `rtw8852a_set_channel_mac`
pub(crate) fn set_channel_mac<L: Link>(card: &mut Card<L>, chan: &Chan, mac_idx: u8) -> Done<L> {
    let rf_mod: u32 = R_AX_WMAC_RFMOD;
    let sub_carr: u32 = R_AX_TX_SUB_CARRIER_VALUE;
    let chk_rate: u32 = R_AX_TXRATE_CHK;
    let mut txsc20: u8 = 0;
    let mut txsc40: u8 = 0;
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_80 => {
            txsc40 = phy::phy_get_txsc(card, chan, RTW89_CHANNEL_WIDTH_40)?;
            txsc20 = phy::phy_get_txsc(card, chan, RTW89_CHANNEL_WIDTH_20)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            txsc20 = phy::phy_get_txsc(card, chan, RTW89_CHANNEL_WIDTH_20)?;
        }
        _ => {}
    }
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_80 => {
            card.set8(rf_mod, B_AX_WMAC_RFMOD_MASK, 2)?;
            card.write(sub_carr, txsc20 as u32 | ((txsc40 as u32) << 4))?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.set8(rf_mod, B_AX_WMAC_RFMOD_MASK, 1)?;
            card.write(sub_carr, txsc20 as u32)?;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.off8(rf_mod, 3)?;
            card.write(sub_carr, 0)?;
        }
        _ => {}
    }
    if chan.channel > 0xe {
        card.on8(chk_rate, 3)?;
    } else {
        card.off8(chk_rate, 3)?;
    }
    Ok(())
}

/// `rtw8852a_adc_en`
pub(crate) fn adc_en<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0xf)?;
    }
    Ok(())
}

/// `rtw8852a_bb_reset_en`
pub(crate) fn bb_reset_en<L: Link>(card: &mut Card<L>, phy_idx: u32, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    } else {
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    }
    Ok(())
}

/// `rtw8852a_dfs_en`
pub(crate) fn dfs_en<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_UPD_P0, B_UPD_P0_EN, 1)?;
    } else {
        card.bb_set(R_UPD_P0, B_UPD_P0_EN, 0)?;
    }
    Ok(())
}

/// `rtw8852a_tssi_cont_en_phyidx`
pub(crate) fn tssi_cont_en_phyidx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u8) -> Done<L> {
    tssi_cont_en(card, en, RF_PATH_A)?;
    tssi_cont_en(card, en, RF_PATH_B)?;
    Ok(())
}

/// `rtw8852a_dack`
pub(crate) fn whole_dack<L: Link>(card: &mut Card<L>, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    dac_cal(card, false, chanctx_idx)?;
    Ok(())
}

/// `rtw8852a_rck`
pub(crate) fn whole_rck<L: Link>(card: &mut Card<L>) -> Done<L> {
    for path in 0..2 {
        rck(card, path as u32)?;
    }
    Ok(())
}

/// `rtw8852a_rx_dck`
pub(crate) fn whole_rx_dck<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    is_afe: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let mut tx_en: u32 = 0;
    let phy_map: u8 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v53 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v53)?
    };
    rx_dck(card, phy_idx, is_afe, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852a_dpk`
pub(crate) fn whole_dpk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let mut tx_en: u32 = 0;
    let phy_map: u8 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v54 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v54)?
    };
    card.dpk.is_dpk_enable = true;
    card.dpk.is_dpk_reload_en = false;
    dpk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852a_iqk`
pub(crate) fn whole_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let mut tx_en: u32 = 0;
    let phy_map: u8 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v55 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v55)?
    };
    iqk_init(card)?;
    iqk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852a_tssi`
pub(crate) fn tssi<L: Link>(card: &mut Card<L>, phy: u32, chanctx_idx: u32) -> Done<L> {
    let chan = card.channel;
    tssi_disable(card, phy)?;
    for i in 0..2 {
        tssi_rf_setting(card, phy, i as u32, &chan)?;
        tssi_set_sys(card, phy, &chan)?;
        tssi_ini_txpwr_ctrl_bb(card, phy, i as u32, &chan)?;
        tssi_ini_txpwr_ctrl_bb_he_tb(card, phy, i as u32)?;
        tssi_set_dck(card, phy, i as u32)?;
        tssi_set_tmeter(card, phy, i as u32, &chan)?;
        tssi_set_dac_gain(card, phy, i as u32)?;
        tssi_slope_cal_org(card, phy, i as u32)?;
        tssi_set_rf_gap(card, phy, i as u32)?;
        tssi_set_slope(card, phy, i as u32)?;
        tssi_pak(card, phy, i as u32, &chan)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, &chan)?;
    tssi_high_power(card, phy, &chan)?;
    tssi_pre_tx(card, phy, chanctx_idx)?;
    Ok(())
}

/// `rtw8852a_tssi_scan`
pub(crate) fn tssi_scan<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    if !card.is_tssi_mode[0] {
        return Ok(());
    }
    if !card.is_tssi_mode[1] {
        return Ok(());
    }
    tssi_disable(card, phy)?;
    for i in 0..2 {
        tssi_rf_setting(card, phy, i as u32, chan)?;
        tssi_set_sys(card, phy, chan)?;
        tssi_set_tmeter(card, phy, i as u32, chan)?;
        tssi_pak(card, phy, i as u32, chan)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, chan)?;
    Ok(())
}

/// `rtw8852a_wifi_scan_notify`
pub(crate) fn wifi_scan_notify<L: Link>(
    card: &mut Card<L>,
    scan_start: bool,
    phy_idx: u32,
) -> Done<L> {
    if scan_start {
        tssi_default_txagc(card, phy_idx, true)?;
        whole_tssi_set_avg(card, phy_idx, true)?;
    } else {
        tssi_default_txagc(card, phy_idx, false)?;
        whole_tssi_set_avg(card, phy_idx, false)?;
    }
    Ok(())
}

/// `rtw8852a_dpk_track`
pub(crate) fn whole_dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    dpk_track(card)?;
    Ok(())
}

/// `rtw8852a_tssi_track`
pub(crate) fn whole_tssi_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    tssi_track(card)?;
    Ok(())
}

/// `rtw8852a_pa_bias_trim`
pub(crate) fn pa_bias_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut pabias_2g: u8 = 0;
    let mut pabias_5g: u8 = 0;
    if !card.pwr_trim.pg_pa_bias_trim {
        return Ok(());
    }
    for i in 0..2 {
        pabias_2g = (card.pwr_trim.pa_bias_trim[i as usize] as u32 & 0xf) as u8;
        pabias_5g = ((card.pwr_trim.pa_bias_trim[i as usize] as u32 & 0xf0) >> 4) as u8;
        card.rf_set(i, RR_BIASA, RR_BIASA_TXG, pabias_2g as u32)?;
        card.rf_set(i, RR_BIASA, RR_BIASA_TXA, pabias_5g as u32)?;
    }
    Ok(())
}

/// `rtw8852a_thermal_trim`
pub(crate) fn thermal_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u8 = 0;
    if !card.pwr_trim.pg_thermal_trim {
        return Ok(());
    }
    for i in 0..2 {
        val = (((card.pwr_trim.thermal_trim[i as usize] as u32 & 1) << 3)
            | ((card.pwr_trim.thermal_trim[i as usize] as u32 & 0x1f) >> 1)) as u8;
        card.rf_set(i, RR_TM2, RR_TM2_OFF, val as u32)?;
    }
    Ok(())
}

/// `rtw8852a_set_txpwr_ref`
pub(crate) fn set_txpwr_ref<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut addr: [u32; 2] = [0x5800, 0x7800];
    let mask: u32 = 0x7ffffff;
    let ofst_ofdm: u8 = 4;
    let ofst_cck: u8 = 8;
    let ref_ofdm: i16 = 0;
    let ref_cck: i16 = 0;
    let mut val: u32 = 0;
    card.power_set(phy_idx as u8, R_AX_PWR_RATE_CTRL, 0xffffc00, 0)?;
    val = bb_cal_txpwr_ref(card, phy_idx, ref_ofdm)?;
    for i in 0..2 {
        card.bb_set(addr[i as usize].wrapping_add(ofst_ofdm as u32), mask, val)?;
    }
    val = bb_cal_txpwr_ref(card, phy_idx, ref_cck)?;
    for i in 0..2 {
        card.bb_set(addr[i as usize].wrapping_add(ofst_cck as u32), mask, val)?;
    }
    Ok(())
}

/// `rtw8852a_btc_set_wl_pri`
pub(crate) fn btc_set_wl_pri<L: Link>(card: &mut Card<L>, map: u8, state: bool) -> Done<L> {
    let mut bitmap: u32 = 0;
    let mut reg: u32 = 0;
    match map as u32 {
        BTC_PRI_MASK_TX_RESP => {
            reg = R_BTC_BT_COEX_MSK_TABLE;
            bitmap = B_BTC_PRI_MASK_TX_RESP_V1;
        }
        BTC_PRI_MASK_BEACON => {
            reg = R_AX_WL_PRI_MSK;
            bitmap = B_AX_PTA_WL_PRI_MASK_BCNQ;
        }
        _ => {
            return Ok(());
        }
    }
    if state {
        card.on(reg, bitmap)?;
    } else {
        card.off(reg, bitmap)?;
    }
    Ok(())
}

/// `rtw8852a_set_trx_mask`
pub(crate) fn set_trx_mask<L: Link>(card: &mut Card<L>, path: u8, group: u8, val: u32) -> Done<L> {
    card.rf_set(path, RR_LUTWE, 0xfffff, 0x20000)?;
    card.rf_set(path, RR_LUTWA, 0xfffff, group as u32)?;
    card.rf_set(path, RR_LUTWD0, 0xfffff, val)?;
    card.rf_set(path, RR_LUTWE, 0xfffff, 0)?;
    Ok(())
}

/// `rtw8852a_bbrst_for_rfk`
pub(crate) fn bbrst_for_rfk<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_on(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    card.bb_on(R_P1_TSSI_TRK, B_P1_TSSI_TRK_EN)?;
    bb_reset_all(card, phy_idx)?;
    card.bb_off(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    card.bb_off(R_P1_TSSI_TRK, B_P1_TSSI_TRK_EN)?;
    card.wait(1)?;
    Ok(())
}

/// `rtw8852a_ctrl_bw`
pub(crate) fn ctrl_bw<L: Link>(card: &mut Card<L>, pri_ch: u8, bw: u8, phy_idx: u32) -> Done<L> {
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 1)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, 0)?;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 2)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, 0)?;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, 0)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 1)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, pri_ch as u32)?;
            if pri_ch == 1 {
                card.bb_set(R_RXSC, B_RXSC_EN, 1)?;
            } else {
                card.bb_set(R_RXSC, B_RXSC_EN, 0)?;
            }
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 2)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, pri_ch as u32)?;
        }
        _ => {}
    }
    if phy_idx == RTW89_PHY_0 {
        bw_setting(card, bw, 0)?;
        bw_setting(card, bw, 1)?;
    } else {
        bw_setting(card, bw, 1)?;
    }
    Ok(())
}

/// `rtw8852a_ctrl_ch`
pub(crate) fn ctrl_ch<L: Link>(card: &mut Card<L>, central_ch: u8, phy_idx: u32) -> Done<L> {
    let mut sco_comp: u8 = 0;
    let is_2g: bool = central_ch <= 0xe;
    if phy_idx == RTW89_PHY_0 {
        ch_setting(card, central_ch, 0)?;
        if is_2g {
            card.bb_set(R_PATH0_TIA_ERR_G1, B_PATH0_TIA_ERR_G1_SEL, 1)?;
        } else {
            card.bb_set(R_PATH0_TIA_ERR_G1, B_PATH0_TIA_ERR_G1_SEL, 0)?;
        }
        ch_setting(card, central_ch, 1)?;
        if is_2g {
            card.bb_set(R_P1_MODE, B_P1_MODE_SEL, 1)?;
        } else {
            card.bb_set(R_P1_MODE, B_P1_MODE_SEL, 0)?;
        }
        sco_comp = sco_mapping(central_ch);
        card.bb_set(R_FC0_BW, B_FC0_BW_INV, sco_comp as u32)?;
    } else {
        ch_setting(card, central_ch, 1)?;
        if is_2g {
            card.bb_set(R_P1_MODE, B_P1_MODE_SEL, 1)?;
        } else {
            card.bb_set(R_P1_MODE, B_P1_MODE_SEL, 0)?;
        }
        sco_comp = sco_mapping(central_ch);
        card.bb_set(R_FC0_BW, B_FC0_BW_INV, sco_comp as u32)?;
    }
    if is_2g {
        card.bb_set(R_BANDEDGE, B_BANDEDGE_EN, 1)?;
    } else {
        card.bb_set(R_BANDEDGE, B_BANDEDGE_EN, 0)?;
    }
    if central_ch == 0xe {
        card.bb_set(R_TXFIR0, B_TXFIR_C01, 0x3b13ff)?;
        card.bb_set(R_TXFIR2, B_TXFIR_C23, 0x1c42de)?;
        card.bb_set(R_TXFIR4, B_TXFIR_C45, 0xfdb0ad)?;
        card.bb_set(R_TXFIR6, B_TXFIR_C67, 0xf60f6e)?;
        card.bb_set(R_TXFIR8, B_TXFIR_C89, 0xfd8f92)?;
        card.bb_set(R_TXFIRA, B_TXFIR_CAB, 0x2d011)?;
        card.bb_set(R_TXFIRC, B_TXFIR_CCD, 0x1c02c)?;
        card.bb_set(R_TXFIRE, B_TXFIR_CEF, 0xfff00a)?;
    } else {
        card.bb_set(R_TXFIR0, B_TXFIR_C01, 0x3d23ff)?;
        card.bb_set(R_TXFIR2, B_TXFIR_C23, 0x29b354)?;
        card.bb_set(R_TXFIR4, B_TXFIR_C45, 0xfc1c8)?;
        card.bb_set(R_TXFIR6, B_TXFIR_C67, 0xfdb053)?;
        card.bb_set(R_TXFIR8, B_TXFIR_C89, 0xf86f9a)?;
        card.bb_set(R_TXFIRA, B_TXFIR_CAB, 0xfaef92)?;
        card.bb_set(R_TXFIRC, B_TXFIR_CCD, 0xfe5fcc)?;
        card.bb_set(R_TXFIRE, B_TXFIR_CEF, 0xffdff5)?;
    }
    Ok(())
}

/// `rtw8852a_ctrl_sco_cck`
pub(crate) fn ctrl_sco_cck<L: Link>(
    card: &mut Card<L>,
    central_ch: u8,
    primary_ch: u8,
    bw: u32,
) -> Done<L, i32> {
    let mut ch_element: u8 = 0;
    if bw == RTW89_CHANNEL_WIDTH_20 {
        ch_element = (central_ch as i32 - 1) as u8;
    } else if bw == RTW89_CHANNEL_WIDTH_40 {
        if primary_ch == 1 {
            ch_element = ((central_ch as i32 - 1) + 2) as u8;
        } else {
            ch_element = ((central_ch as i32 - 1) - 2) as u8;
        }
    } else {
        return Ok(-22);
    }
    if ch_element >= 0xe {
        return Ok(-22);
    }
    card.bb_set(
        R_RXSCOBC,
        B_RXSCOBC_TH,
        SCO_BARKER_THRESHOLD[ch_element as usize],
    )?;
    card.bb_set(
        R_RXSCOCCK,
        B_RXSCOCCK_TH,
        SCO_CCK_THRESHOLD[ch_element as usize],
    )?;
    Ok(0)
}

/// `rtw8852a_spur_elimination`
pub(crate) fn spur_elimination<L: Link>(card: &mut Card<L>, central_ch: u8) -> Done<L> {
    if central_ch == 0x99 {
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_VAL, 0x210)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_VAL, 0x210)?;
        card.bb_set(R_SEG0CSI, B_SEG0CSI_IDX, 0x7c0)?;
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_NOTCH_EN, 1)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_NOTCH_EN, 1)?;
        card.bb_set(R_SEG0CSI_EN, B_SEG0CSI_EN, 1)?;
    } else if central_ch == 0x97 {
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_VAL, 0x210)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_VAL, 0x210)?;
        card.bb_set(R_SEG0CSI, B_SEG0CSI_IDX, 0x40)?;
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_NOTCH_EN, 1)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_NOTCH_EN, 1)?;
        card.bb_set(R_SEG0CSI_EN, B_SEG0CSI_EN, 1)?;
    } else if central_ch == 0x9b {
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_VAL, 0x2d0)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_VAL, 0x2d0)?;
        card.bb_set(R_SEG0CSI, B_SEG0CSI_IDX, 0x740)?;
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_NOTCH_EN, 1)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_NOTCH_EN, 1)?;
        card.bb_set(R_SEG0CSI_EN, B_SEG0CSI_EN, 1)?;
    } else {
        card.bb_set(R_P0_NBIIDX, B_P0_NBIIDX_NOTCH_EN, 0)?;
        card.bb_set(R_P1_NBIIDX, B_P1_NBIIDX_NOTCH_EN, 0)?;
        card.bb_set(R_SEG0CSI_EN, B_SEG0CSI_EN, 0)?;
    }
    Ok(())
}

/// `rtw8852a_tssi_cont_en`
pub(crate) fn tssi_cont_en<L: Link>(card: &mut Card<L>, en: bool, path: u32) -> Done<L> {
    let mut tssi_trk: [u32; 2] = [0x5818, 0x7818];
    let mut ctrl_bbrst: [u32; 2] = [0x58dc, 0x78dc];
    if en {
        card.bb_set(ctrl_bbrst[path as usize], 0x40000000, 0)?;
        card.bb_set(tssi_trk[path as usize], 0x40000000, 0)?;
    } else {
        card.bb_set(ctrl_bbrst[path as usize], 0x40000000, 1)?;
        card.bb_set(tssi_trk[path as usize], 0x40000000, 1)?;
    }
    Ok(())
}

/// `_dac_cal`
pub(crate) fn dac_cal<L: Link>(card: &mut Card<L>, force: bool, chanctx_idx: u32) -> Done<L> {
    let mut rf0_0: u32 = 0;
    let mut rf1_0: u32 = 0;
    let phy_map: u8 = 0;
    card.dack.dack_done = false;
    rf0_0 = card.rf_get(0, RR_MOD, RFREG_MASK)?;
    rf1_0 = card.rf_get(1, RR_MOD, RFREG_MASK)?;
    afe_init(card)?;
    card.rf_set(0, RR_RSV1, RR_RSV1_RST, 0)?;
    card.rf_set(1, RR_RSV1, RR_RSV1_RST, 0)?;
    card.rf_set(0, RR_MOD, RFREG_MASK, 0x30001)?;
    card.rf_set(1, RR_MOD, RFREG_MASK, 0x30001)?;
    addck(card)?;
    addck_backup(card)?;
    addck_reload(card)?;
    card.rf_set(0, RR_MOD, RFREG_MASK, 0x40001)?;
    card.rf_set(1, RR_MOD, RFREG_MASK, 0x40001)?;
    card.rf_set(0, RR_MODOPT, RFREG_MASK, 0)?;
    card.rf_set(1, RR_MODOPT, RFREG_MASK, 0)?;
    dack(card)?;
    dack_dump(card)?;
    card.dack.dack_done = true;
    card.rf_set(0, RR_MOD, RFREG_MASK, rf0_0)?;
    card.rf_set(1, RR_MOD, RFREG_MASK, rf1_0)?;
    card.rf_set(0, RR_RSV1, RR_RSV1_RST, 1)?;
    card.rf_set(1, RR_RSV1, RR_RSV1_RST, 1)?;
    card.dack.dack_cnt = card.dack.dack_cnt.wrapping_add(1);
    Ok(())
}

/// `_rck`
pub(crate) fn rck<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    let mut rf_reg5: u32 = 0;
    let mut rck_val: u32 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    rf_reg5 = card.rf_get(path as u8, RR_RSV1, RFREG_MASK)?;
    card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 0)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
    card.rf_set(path as u8, RR_RCKC, RFREG_MASK, 0x240)?;
    ret = card.poll(2, 0x14, |card| {
        val = card.rf_get(path as u8, 0x1c, 8)?;
        Ok(val != 0)
    })?;
    rck_val = card.rf_get(path as u8, RR_RCKC, RR_RCKC_CA)?;
    card.rf_set(path as u8, RR_RCKC, RFREG_MASK, rck_val)?;
    card.rf_set(path as u8, RR_RCKO, RR_RCKO_OFF, 4)?;
    card.rf_set(path as u8, RR_RFC, RR_RFC_CKEN, 1)?;
    card.rf_set(path as u8, RR_RFC, RR_RFC_CKEN, 0)?;
    card.rf_set(path as u8, RR_RSV1, RFREG_MASK, rf_reg5)?;
    Ok(())
}

/// `_kpath`
pub(crate) fn which_path<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L, u8> {
    return Ok(3);
    if phy_idx == RTW89_PHY_0 {
        return Ok(1);
    } else {
        return Ok(2);
    }
    Ok(0)
}

/// `_rx_dck`
pub(crate) fn rx_dck<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    is_afe: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let mut kpath: u8 = 0;
    let mut dck_tune: u8 = 0;
    let mut rf_reg5: u32 = 0;
    let mut addr: u32 = 0;
    kpath = which_path(card, phy)?;
    for path in 0..2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        rf_reg5 = card.rf_get(path, RR_RSV1, RFREG_MASK)?;
        dck_tune = card.rf_get(path, RR_DCK, RR_DCK_FINE)? as u8;
        if card.is_tssi_mode[path as usize] {
            addr = 0x5818 + ((path as u32) << 13);
            card.bb_on(addr, 0x40000000)?;
        }
        card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
        card.rf_set(path, RR_DCK, RR_DCK_FINE, 0)?;
        card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
        set_rx_dck(card, phy, path as u32, is_afe, chanctx_idx)?;
        card.rf_set(path, RR_DCK, RR_DCK_FINE, dck_tune as u32)?;
        card.rf_set(path, RR_RSV1, RFREG_MASK, rf_reg5)?;
        if card.is_tssi_mode[path as usize] {
            addr = 0x5818 + ((path as u32) << 13);
            card.bb_off(addr, 0x40000000)?;
        }
    }
    Ok(())
}

/// `_wait_rx_mode`
pub(crate) fn wait_rx_mode<L: Link>(card: &mut Card<L>, kpath: u8) -> Done<L> {
    let mut rf_mode: u32 = 0;
    let mut ret: i32 = 0;
    for path in 0..4 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        ret = card.poll(2, 0x1388, |card| {
            rf_mode = card.rf_get(path, 0, RR_MOD_MASK)?;
            Ok(rf_mode != 2)
        })?;
    }
    Ok(())
}

/// `_dpk`
pub(crate) fn dpk<L: Link>(card: &mut Card<L>, phy: u32, force: bool, chanctx_idx: u32) -> Done<L> {
    if dpk_bypass_check(card, phy, chanctx_idx)? {
        dpk_force_bypass(card, phy)?;
    } else {
        {
            let v56 = which_path(card, phy)?;
            dpk_cal_select(card, force, phy, v56, chanctx_idx)?
        };
    }
    Ok(())
}

/// `_iqk`
pub(crate) fn iqk<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    force: bool,
    chanctx_idx: u32,
) -> Done<L> {
    match which_path(card, phy_idx)? as u32 {
        RF_A => {
            doiqk(card, force, phy_idx, 0, chanctx_idx)?;
        }
        RF_B => {
            doiqk(card, force, phy_idx, 1, chanctx_idx)?;
        }
        RF_AB => {
            doiqk(card, force, phy_idx, 0, chanctx_idx)?;
            doiqk(card, force, phy_idx, 1, chanctx_idx)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_iqk_init`
pub(crate) fn iqk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_off(R_IQKINF, MASKDWORD)?;
    if card.iqk.is_iqk_init {
        return Ok(());
    }
    card.iqk.is_iqk_init = true;
    card.iqk.is_nbiqk = false;
    card.iqk.iqk_fft_en = false;
    card.iqk.iqk_sram_en = false;
    card.iqk.iqk_cfir_en = false;
    card.iqk.iqk_xym_en = false;
    card.iqk.iqk_times = 0;
    for ch in 0..2 {
        card.iqk.iqk_channel[ch as usize] = 0;
        for path in 0..2 {
            card.iqk.lok_cor_fail[ch as usize][path as usize] = false;
            card.iqk.lok_fin_fail[ch as usize][path as usize] = false;
            card.iqk.iqk_tx_fail[ch as usize][path as usize] = false;
            card.iqk.iqk_rx_fail[ch as usize][path as usize] = false;
            card.iqk.iqk_mcc_ch[ch as usize][path as usize] = 0;
            card.iqk.iqk_table_idx[path as usize] = 0;
        }
    }
    Ok(())
}

/// `_tssi_disable`
pub(crate) fn tssi_disable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    card.follow(&TSSI_DISABLE_DEFS)?;
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    Ok(())
}

/// `_tssi_enable`
pub(crate) fn tssi_enable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    for i in 0..2 {
        tssi_set_track(card, phy, i as u32)?;
        tssi_set_txagc_offset_mv_avg(card, phy, i as u32)?;
        if i == 0 {
            card.follow(&TSSI_ENABLE_DEFS_A)?
        } else {
            card.follow(&TSSI_ENABLE_DEFS_B)?
        };
        card.tssi.base_thermal[i as usize] = card.warmth[i as usize] as u32;
        card.is_tssi_mode[i as usize] = true;
    }
    Ok(())
}

/// `_tssi_high_power`
pub(crate) fn tssi_high_power<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let ch: u8 = chan.channel;
    let mut ch_tmp: u8 = 0;
    let bw: u8 = chan.band_width as u8;
    let band: u8 = chan.band_type as u8;
    let subband: u8 = chan.subband_type as u8;
    let mut power: i8 = 0;
    let mut xdbm: i32 = 0;
    if bw == 1 {
        ch_tmp = (ch as i32 - 2) as u8;
    } else if bw == 2 {
        ch_tmp = (ch as i32 - 6) as u8;
    } else {
        ch_tmp = ch;
    }
    power = card.allowed(band, bw, 0, 2, 0, ch_tmp);
    xdbm = power as i32 * 0x64 / 4;
    if xdbm > 0x708 && subband == 0 {
        card.tssi.tssi_tracking_check[0] = true;
        card.tssi.tssi_tracking_check[1] = true;
    } else {
        card.follow(&TSSI_TRACKING_DEFS)?;
        card.tssi.extra_ofst[0] = 0;
        card.tssi.extra_ofst[1] = 0;
        card.tssi.tssi_tracking_check[0] = false;
        card.tssi.tssi_tracking_check[1] = false;
    }
    Ok(())
}

/// `_tssi_ini_txpwr_ctrl_bb`
pub(crate) fn tssi_ini_txpwr_ctrl_bb<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    if path == RF_PATH_A {
        card.follow(&TSSI_TXPWR_CTRL_BB_DEFS_A)?
    } else {
        card.follow(&TSSI_TXPWR_CTRL_BB_DEFS_B)?
    };
    if band == RTW89_BAND_2G {
        card.follow(&TSSI_TXPWR_CTRL_BB_DEFS_2G)?
    } else {
        card.follow(&TSSI_TXPWR_CTRL_BB_DEFS_5G)?
    };
    Ok(())
}

/// `_tssi_ini_txpwr_ctrl_bb_he_tb`
pub(crate) fn tssi_ini_txpwr_ctrl_bb_he_tb<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_TXPWR_CTRL_BB_HE_TB_DEFS_A)?
    } else {
        card.follow(&TSSI_TXPWR_CTRL_BB_HE_TB_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_pak`
pub(crate) fn tssi_pak<L: Link>(card: &mut Card<L>, phy: u32, path: u32, chan: &Chan) -> Done<L> {
    let subband: u8 = chan.subband_type as u8;
    match subband as u32 {
        RTW89_CH_5G_BAND_1 => {
            if path == RF_PATH_A {
                card.follow(&TSSI_PAK_DEFS_A_5G_1)?
            } else {
                card.follow(&TSSI_PAK_DEFS_B_5G_1)?
            };
        }
        RTW89_CH_5G_BAND_3 => {
            if path == RF_PATH_A {
                card.follow(&TSSI_PAK_DEFS_A_5G_3)?
            } else {
                card.follow(&TSSI_PAK_DEFS_B_5G_3)?
            };
        }
        RTW89_CH_5G_BAND_4 => {
            if path == RF_PATH_A {
                card.follow(&TSSI_PAK_DEFS_A_5G_4)?
            } else {
                card.follow(&TSSI_PAK_DEFS_B_5G_4)?
            };
        }
        _ => {
            if path == RF_PATH_A {
                card.follow(&TSSI_PAK_DEFS_A_2G)?
            } else {
                card.follow(&TSSI_PAK_DEFS_B_2G)?
            };
        }
    }
    Ok(())
}

/// `_tssi_pre_tx`
pub(crate) fn tssi_pre_tx<L: Link>(card: &mut Card<L>, phy: u32, chanctx_idx: u32) -> Done<L> {
    let chan = card.channel;
    let mac_reg = card.chip;
    let ch: u8 = chan.channel;
    let mut ch_tmp: u8 = 0;
    let bw: u8 = chan.band_width as u8;
    let band: u8 = chan.band_type as u8;
    let mut tx_en: u32 = 0;
    let phy_map: u8 = 0;
    let mut power: i8 = 0;
    let mut xdbm: i16 = 0;
    let mut tx_counter: u32 = 0;
    if bw == 1 {
        ch_tmp = (ch as i32 - 2) as u8;
    } else if bw == 2 {
        ch_tmp = (ch as i32 - 6) as u8;
    } else {
        ch_tmp = ch;
    }
    power = card.allowed(band, 0, 0, 1, 0, ch_tmp);
    xdbm = (power as i32 * 0x64).wrapping_shr(mac_reg.txpwr_factor_mac as u32) as i16;
    if xdbm > 0x708 {
        xdbm = 0x44;
    } else {
        xdbm = (power as i32 * 2) as i16;
    }
    card.hold_sending(phy as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v57 = which_path(card, phy)?;
        wait_rx_mode(card, v57)?
    };
    tx_counter = card.bb_get(R_TX_COUNTER, MASKLWORD)?;
    tssi_hw_tx(card, phy, 4, xdbm, 1, &chan)?;
    card.wait(0x3a98)?;
    tssi_hw_tx(card, phy, 4, xdbm, 0, &chan)?;
    tx_counter = card
        .bb_get(R_TX_COUNTER, MASKLWORD)?
        .wrapping_sub(tx_counter);
    if card.bb_get(R_TXAGC_BB, MASKHWORD)? != 0xc000 && card.bb_get(R_TXAGC_BB, MASKHWORD)? != 0 {
        for i in 0..6 {
            card.tssi.default_txagc_offset[0] = card.bb_get(R_TXAGC_BB, MASKBYTE3)? as u8;
            if card.tssi.default_txagc_offset[0] != 0 {
                break;
            }
        }
    }
    if card.bb_get(R_TXAGC_BB_S1, MASKHWORD)? != 0xc000
        && card.bb_get(R_TXAGC_BB_S1, MASKHWORD)? != 0
    {
        for i in 0..6 {
            card.tssi.default_txagc_offset[1] = card.bb_get(R_TXAGC_BB_S1, MASKBYTE3)? as u8;
            if card.tssi.default_txagc_offset[1] != 0 {
                break;
            }
        }
    }
    bb_tx_mode_switch(card, phy, 0)?;
    card.go_on_sending(phy as u8, tx_en)?;
    Ok(())
}

/// `_tssi_rf_setting`
pub(crate) fn tssi_rf_setting<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    if band == RTW89_BAND_2G {
        card.rf_set(path as u8, RR_TXPOW, RR_TXPOW_TXG, 1)?;
    } else {
        card.rf_set(path as u8, RR_TXPOW, RR_TXPOW_TXA, 1)?;
    }
    Ok(())
}

/// `_tssi_set_dac_gain_tbl`
pub(crate) fn tssi_set_dac_gain<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_DAC_GAIN_TBL_DEFS_A)?
    } else {
        card.follow(&TSSI_DAC_GAIN_TBL_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_set_dck`
pub(crate) fn tssi_set_dck<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_DCK_DEFS_A)?
    } else {
        card.follow(&TSSI_DCK_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_set_efuse_to_de`
pub(crate) fn tssi_set_efuse_to_de<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let mut r_cck_long: [u32; 2] = [0x5858, 0x7858];
    let mut r_cck_short: [u32; 2] = [0x5860, 0x7860];
    let mut r_mcs_20m: [u32; 2] = [0x5838, 0x7838];
    let mut r_mcs_40m: [u32; 2] = [0x5840, 0x7840];
    let mut r_mcs_80m: [u32; 2] = [0x5848, 0x7848];
    let mut r_mcs_80m_80m: [u32; 2] = [0x5850, 0x7850];
    let mut r_mcs_5m: [u32; 2] = [0x5828, 0x7828];
    let mut r_mcs_10m: [u32; 2] = [0x5830, 0x7830];
    let ch: u8 = chan.channel;
    let mut gidx: u8 = 0;
    let mut ofdm_de: i8 = 0;
    let mut trim_de: i8 = 0;
    let mut val: i32 = 0;
    for i in 0..2 {
        gidx = tssi_get_cck_group(card, ch)? as u8;
        trim_de = tssi_get_ofdm_trim_de(card, phy, i as u32, chan)?;
        val = card.tssi.tssi_cck[i as usize][gidx as usize] as i32 + trim_de as i32;
        card.bb_set(r_cck_long[i as usize], __DE_MASK, val as u32)?;
        card.bb_set(r_cck_short[i as usize], __DE_MASK, val as u32)?;
        ofdm_de = tssi_get_ofdm_de(card, phy, i as u32, chan)?;
        trim_de = tssi_get_ofdm_trim_de(card, phy, i as u32, chan)?;
        val = ofdm_de as i32 + trim_de as i32;
        card.bb_set(r_mcs_20m[i as usize], __DE_MASK, val as u32)?;
        card.bb_set(r_mcs_40m[i as usize], __DE_MASK, val as u32)?;
        card.bb_set(r_mcs_80m[i as usize], __DE_MASK, val as u32)?;
        card.bb_set(r_mcs_80m_80m[i as usize], __DE_MASK, val as u32)?;
        card.bb_set(r_mcs_5m[i as usize], __DE_MASK, val as u32)?;
        card.bb_set(r_mcs_10m[i as usize], __DE_MASK, val as u32)?;
    }
    Ok(())
}

/// `_tssi_set_rf_gap_tbl`
pub(crate) fn tssi_set_rf_gap<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_RF_GAP_TBL_DEFS_A)?
    } else {
        card.follow(&TSSI_RF_GAP_TBL_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_set_slope`
pub(crate) fn tssi_set_slope<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_SLOPE_DEFS_A)?
    } else {
        card.follow(&TSSI_SLOPE_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_set_sys`
pub(crate) fn tssi_set_sys<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let band: u32 = chan.band_type;
    card.follow(&TSSI_SYS_DEFS)?;
    if band == RTW89_BAND_2G {
        card.follow(&TSSI_SYS_DEFS_2G)?
    } else {
        card.follow(&TSSI_SYS_DEFS_5G)?
    };
    Ok(())
}

/// `_tssi_set_tmeter_tbl`
pub(crate) fn tssi_set_tmeter<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let trk = *card.swing;
    let ch: u8 = chan.channel;
    let subband: u8 = chan.subband_type as u8;
    let mut thm_up_a: &[i8] = &[];
    let mut thm_down_a: &[i8] = &[];
    let mut thm_up_b: &[i8] = &[];
    let mut thm_down_b: &[i8] = &[];
    let mut thermal: u8 = 0xff;
    let mut thm_ofst: [i8; 64] = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0,
    ];
    let mut tmp: u32 = 0;
    let mut i: u8 = 0;
    let mut j: u8 = 0;
    match subband as u32 {
        RTW89_CH_5G_BAND_1 => {
            thm_up_a = &trk.delta[7][0];
            thm_down_a = &trk.delta[6][0];
            thm_up_b = &trk.delta[5][0];
            thm_down_b = &trk.delta[4][0];
        }
        RTW89_CH_5G_BAND_3 => {
            thm_up_a = &trk.delta[7][1];
            thm_down_a = &trk.delta[6][1];
            thm_up_b = &trk.delta[5][1];
            thm_down_b = &trk.delta[4][1];
        }
        RTW89_CH_5G_BAND_4 => {
            thm_up_a = &trk.delta[7][2];
            thm_down_a = &trk.delta[6][2];
            thm_up_b = &trk.delta[5][2];
            thm_down_b = &trk.delta[4][2];
        }
        _ => {
            thm_up_a = &trk.delta[11][0];
            thm_down_a = &trk.delta[10][0];
            thm_up_b = &trk.delta[9][0];
            thm_down_b = &trk.delta[8][0];
        }
    }
    if path == RF_PATH_A {
        thermal = card.tssi.thermal[0];
        card.bb_set(R_P0_TMETER, B_P0_TMETER_DIS, 0)?;
        card.bb_set(R_P0_TMETER, B_P0_TMETER_TRK, 1)?;
        if thermal == 0xff {
            card.bb_set(R_P0_TMETER, B_P0_TMETER, 0x20)?;
            card.bb_set(R_P0_RFCTM, B_P0_RFCTM_VAL, 0x20)?;
            i = 0;
            while i < 0x40 {
                card.bb_write(R_P0_TSSI_BASE + i as u32, 0)?;
                i = (i as u32 + 4) as u8;
            }
        } else {
            card.bb_set(R_P0_TMETER, B_P0_TMETER, thermal as u32)?;
            card.bb_set(R_P0_RFCTM, B_P0_RFCTM_VAL, thermal as u32)?;
            i = 0;
            j = 0;
            while j < 0x20 {
                thm_ofst[j as usize] = (if i < 0x1e {
                    -(thm_down_a[{
                        let old = i;
                        i = (i as u32 + 1) as u8;
                        old
                    } as usize] as i32)
                } else {
                    -(thm_down_a[29] as i32)
                }) as i8;
                j = (j as u32 + 1) as u8;
            }
            i = 1;
            j = 0x3f;
            while j >= 0x20 {
                thm_ofst[j as usize] = if i < 0x1e {
                    thm_up_a[{
                        let old = i;
                        i = (i as u32 + 1) as u8;
                        old
                    } as usize]
                } else {
                    thm_up_a[29]
                };
                j = (j as i32 - 1) as u8;
            }
            i = 0;
            while i < 0x40 {
                tmp = four(&thm_ofst, i as usize);
                card.bb_write(R_P0_TSSI_BASE + i as u32, tmp)?;
                i = (i as u32 + 4) as u8;
            }
        }
        card.bb_set(R_P0_RFCTM, R_P0_RFCTM_RDY, 1)?;
        card.bb_set(R_P0_RFCTM, R_P0_RFCTM_RDY, 0)?;
    } else {
        thermal = card.tssi.thermal[1];
        card.bb_set(R_P1_TMETER, B_P1_TMETER_DIS, 0)?;
        card.bb_set(R_P1_TMETER, B_P1_TMETER_TRK, 1)?;
        if thermal == 0xff {
            card.bb_set(R_P1_TMETER, B_P1_TMETER, 0x20)?;
            card.bb_set(R_P1_RFCTM, B_P1_RFCTM_VAL, 0x20)?;
            i = 0;
            while i < 0x40 {
                card.bb_write(R_TSSI_THOF + i as u32, 0)?;
                i = (i as u32 + 4) as u8;
            }
        } else {
            card.bb_set(R_P1_TMETER, B_P1_TMETER, thermal as u32)?;
            card.bb_set(R_P1_RFCTM, B_P1_RFCTM_VAL, thermal as u32)?;
            i = 0;
            j = 0;
            while j < 0x20 {
                thm_ofst[j as usize] = (if i < 0x1e {
                    -(thm_down_b[{
                        let old = i;
                        i = (i as u32 + 1) as u8;
                        old
                    } as usize] as i32)
                } else {
                    -(thm_down_b[29] as i32)
                }) as i8;
                j = (j as u32 + 1) as u8;
            }
            i = 1;
            j = 0x3f;
            while j >= 0x20 {
                thm_ofst[j as usize] = if i < 0x1e {
                    thm_up_b[{
                        let old = i;
                        i = (i as u32 + 1) as u8;
                        old
                    } as usize]
                } else {
                    thm_up_b[29]
                };
                j = (j as i32 - 1) as u8;
            }
            i = 0;
            while i < 0x40 {
                tmp = four(&thm_ofst, i as usize);
                card.bb_write(R_TSSI_THOF + i as u32, tmp)?;
                i = (i as u32 + 4) as u8;
            }
        }
        card.bb_set(R_P1_RFCTM, R_P1_RFCTM_RDY, 1)?;
        card.bb_set(R_P1_RFCTM, R_P1_RFCTM_RDY, 0)?;
    }
    Ok(())
}

/// `_tssi_slope_cal_org`
pub(crate) fn tssi_slope_cal_org<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_SLOPE_CAL_ORG_DEFS_A)?
    } else {
        card.follow(&TSSI_SLOPE_CAL_ORG_DEFS_B)?
    };
    Ok(())
}

/// `rtw8852a_tssi_default_txagc`
pub(crate) fn tssi_default_txagc<L: Link>(card: &mut Card<L>, phy: u32, enable: bool) -> Done<L> {
    if !card.is_tssi_mode[0] && !card.is_tssi_mode[1] {
        return Ok(());
    }
    if enable {
        if card.bb_get(R_TXAGC_BB, B_TXAGC_BB_OFT)? != 0xc000
            && card.bb_get(R_TXAGC_BB, B_TXAGC_BB_OFT)? != 0
        {
            for i in 0..6 {
                card.tssi.default_txagc_offset[0] = card.bb_get(R_TXAGC_BB, B_TXAGC_BB)? as u8;
                if card.tssi.default_txagc_offset[0] != 0 {
                    break;
                }
            }
        }
        if card.bb_get(R_TXAGC_BB_S1, B_TXAGC_BB_S1_OFT)? != 0xc000
            && card.bb_get(R_TXAGC_BB_S1, B_TXAGC_BB_S1_OFT)? != 0
        {
            for i in 0..6 {
                card.tssi.default_txagc_offset[1] =
                    card.bb_get(R_TXAGC_BB_S1, B_TXAGC_BB_S1)? as u8;
                if card.tssi.default_txagc_offset[1] != 0 {
                    break;
                }
            }
        }
    } else {
        card.bb_set(
            R_P0_TSSI_TRK,
            B_P0_TSSI_OFT,
            card.tssi.default_txagc_offset[0] as u32,
        )?;
        card.bb_set(
            R_P1_TSSI_TRK,
            B_P1_TSSI_OFT,
            card.tssi.default_txagc_offset[1] as u32,
        )?;
        card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
        card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 1)?;
        card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT_EN, 0)?;
        card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT_EN, 1)?;
    }
    Ok(())
}

/// `rtw8852a_tssi_set_avg`
pub(crate) fn whole_tssi_set_avg<L: Link>(card: &mut Card<L>, phy: u32, enable: bool) -> Done<L> {
    if !card.is_tssi_mode[0] && !card.is_tssi_mode[1] {
        return Ok(());
    }
    if enable {
        tssi_avg_scan(card, phy)?;
    } else {
        tssi_set_avg(card, phy)?;
    }
    Ok(())
}

/// `_dpk_track`
pub(crate) fn dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut kidx: u8 = 0;
    let mut trk_idx: u8 = 0;
    let mut txagc_rf: u8 = 0;
    let mut txagc_bb: i8 = 0;
    let mut txagc_bb_tp: i8 = 0;
    let mut ini_diff: i8 = 0;
    let mut txagc_ofst: i8 = 0;
    let mut pwsf: [u16; 2] = [0; 2];
    let mut cur_ther: u8 = 0;
    let mut delta_ther: [i8; 2] = [0, 0];
    for path in 0..2 {
        kidx = card.dpk.cur_idx[path as usize];
        cur_ther = card.warmth[path as usize];
        if card.dpk.bp[path as usize][kidx as usize].ch != 0 && cur_ther != 0 {
            delta_ther[path as usize] =
                (card.dpk.bp[path as usize][kidx as usize].ther_dpk as i32 - cur_ther as i32) as i8;
        }
        if card.dpk.bp[path as usize][kidx as usize].band == RTW89_BAND_2G {
            delta_ther[path as usize] = (delta_ther[path as usize] as i32 * 3 / 2) as i8;
        } else {
            delta_ther[path as usize] = (delta_ther[path as usize] as i32 * 5 / 2) as i8;
        }
        txagc_rf = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), RR_MODOPT_M_TXPWR)? as u8;
        if card.is_tssi_mode[path as usize] {
            trk_idx = card.rf_get(path, RR_TXA, RR_TXA_TRK)? as u8;
            txagc_bb = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), MASKBYTE2)? as i8;
            txagc_bb_tp = card.bb_get(R_TXAGC_TP + ((path as u32) << 13), B_TXAGC_TP)? as u8 as i8;
            txagc_ofst = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), MASKBYTE3)? as i8;
            if card.bb_get(R_DPD_COM + ((path as u32) << 8), 0x8000)? == 1 {
                txagc_ofst = 0;
            }
            if txagc_rf != 0 && cur_ther != 0 {
                ini_diff = (txagc_ofst as i32 + delta_ther[path as usize] as i32) as i8;
            }
            if card.bb_get(R_P0_TXDPD + ((path as u32) << 13), B_P0_TXDPD)? == 0 {
                pwsf[0] = ((((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                    + txagc_bb_tp as i32)
                    - txagc_bb as i32)
                    + ini_diff as i32)
                    + card.tssi.extra_ofst[path as usize] as i32) as u16;
                pwsf[1] = ((((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                    + txagc_bb_tp as i32)
                    - txagc_bb as i32)
                    + ini_diff as i32)
                    + card.tssi.extra_ofst[path as usize] as i32) as u16;
            } else {
                pwsf[0] = ((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                    + ini_diff as i32)
                    + card.tssi.extra_ofst[path as usize] as i32) as u16;
                pwsf[1] = ((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                    + ini_diff as i32)
                    + card.tssi.extra_ofst[path as usize] as i32) as u16;
            }
        } else {
            pwsf[0] = ((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                + delta_ther[path as usize] as i32)
                & 0x1ff) as u16;
            pwsf[1] = ((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                + delta_ther[path as usize] as i32)
                & 0x1ff) as u16;
        }
        if card.bb_get(R_DPK_TRK, B_DPK_TRK_DIS)? == 0 && txagc_rf != 0 {
            card.bb_set(
                (R_DPD_BND + ((path as u32) << 8)) + ((kidx as u32) << 2),
                0x1ff,
                pwsf[0] as u32,
            )?;
            card.bb_set(
                (R_DPD_BND + ((path as u32) << 8)) + ((kidx as u32) << 2),
                0x1ff0000,
                pwsf[1] as u32,
            )?;
        }
    }
    Ok(())
}

/// `_tssi_track`
pub(crate) fn tssi_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut tx_gain_scale_table: [u32; 16] = [
        0x400, 0x40e, 0x41d, 0x427, 0x43c, 0x44c, 0x45c, 0x46c, 0x400, 0x39d, 0x3ab, 0x3b8, 0x3c6,
        0x3d4, 0x3e2, 0x3f1,
    ];
    let mut cur_ther: u8 = 0;
    let mut delta_ther: i32 = 0;
    let mut gain_offset_int: i32 = 0;
    let mut gain_offset_float: i32 = 0;
    let mut gain_offset: i8 = 0;
    if !card.is_tssi_mode[0] {
        return Ok(());
    }
    if !card.is_tssi_mode[1] {
        return Ok(());
    }
    for path in 0..2 {
        if !card.tssi.tssi_tracking_check[path as usize] {
            continue;
        }
        cur_ther = card.bb_get(R_TSSI_THER + ((path as u32) << 13), B_TSSI_THER)? as u8;
        if cur_ther == 0 || card.tssi.base_thermal[path as usize] == 0 {
            continue;
        }
        delta_ther = (cur_ther as u32).wrapping_sub(card.tssi.base_thermal[path as usize]) as i32;
        gain_offset = (delta_ther as i8 as i32 * 0xf / 0xa) as i8;
        card.tssi.extra_ofst[path as usize] = gain_offset;
        gain_offset_int = gain_offset as i32 >> 3;
        gain_offset_float = gain_offset as i32 & 7;
        if gain_offset_int > 0xf {
            gain_offset_int = 0xf;
        } else if gain_offset_int < -16 {
            gain_offset_int = -16;
        }
        card.bb_set(R_DPD_OFT_EN + ((path as u32) << 13), B_DPD_OFT_EN, 1)?;
        card.bb_set(R_TXGAIN_SCALE + ((path as u32) << 13), B_TXGAIN_SCALE_EN, 1)?;
        card.bb_set(
            R_DPD_OFT_ADDR + ((path as u32) << 13),
            B_DPD_OFT_ADDR,
            gain_offset_int as u32,
        )?;
        card.bb_set(
            R_TXGAIN_SCALE + ((path as u32) << 13),
            B_TXGAIN_SCALE_OFT,
            tx_gain_scale_table[gain_offset_float as usize],
        )?;
    }
    Ok(())
}

/// `rtw8852a_bb_cal_txpwr_ref`
pub(crate) fn bb_cal_txpwr_ref<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    reference: i16,
) -> Done<L, u32> {
    let ofst_int: i8 = 0;
    let base_cw_0db: u8 = 0x27;
    let tssi_16dbm_cw: u16 = 0x12c;
    let mut pwr_s10_3: i16 = 0;
    let mut rf_pwr_cw: i16 = 0;
    let mut bb_pwr_cw: u16 = 0;
    let mut pwr_cw: u32 = 0;
    let mut tssi_ofst_cw: u32 = 0;
    pwr_s10_3 = ((((reference as i32) << 1) + ofst_int as i16 as i32)
        + ((base_cw_0db as u32) << 3) as i16 as i32) as i16;
    bb_pwr_cw = (pwr_s10_3 as u32 & 7) as u16;
    rf_pwr_cw = ((pwr_s10_3 as u32 & 0x1f8) >> 3) as i16;
    rf_pwr_cw = rf_pwr_cw.clamp(0xf, 0x3f);
    pwr_cw = (((rf_pwr_cw as i32) << 3) | bb_pwr_cw as i32) as u32;
    tssi_ofst_cw = ((tssi_16dbm_cw as i16 as i32 + ((reference as i32) << 1)) - 0x80) as u32;
    Ok(((tssi_ofst_cw << 18) | (pwr_cw << 9)) | (reference as u32 & 0x1ff))
}

/// `rtw8852a_bw_setting`
pub(crate) fn bw_setting<L: Link>(card: &mut Card<L>, bw: u8, path: u8) -> Done<L> {
    let mut val: u32 = 0;
    let mut adc_sel: [u32; 2] = [0x12d0, 0x32d0];
    let mut wbadc_sel: [u32; 2] = [0x12ec, 0x32ec];
    val = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    if val == INV_RF_DATA {
        return Ok(());
    }
    val &= 0xfffff3ff;
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 1)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 0)?;
            val |= 0xc00;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 2)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 1)?;
            val |= 0xc00;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 0)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 2)?;
            val |= 0xc00;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 0)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 2)?;
            val |= 0x800;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 0)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 2)?;
            val |= 0x400;
        }
        _ => {}
    }
    card.rf_set(path, RR_CFGCH, RFREG_MASK, val)?;
    Ok(())
}

/// `rtw8852a_ch_setting`
pub(crate) fn ch_setting<L: Link>(card: &mut Card<L>, central_ch: u8, path: u8) -> Done<L> {
    let mut val: u32 = 0;
    val = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    if val == INV_RF_DATA {
        return Ok(());
    }
    val &= 0xfffcfc00;
    val |= central_ch as u32;
    if central_ch > 0xe {
        val |= 0x10100;
    }
    card.rf_set(path, RR_CFGCH, RFREG_MASK, val)?;
    Ok(())
}

/// `rtw8852a_sco_mapping`
pub(crate) fn sco_mapping(central_ch: u8) -> u8 {
    if central_ch == 1 {
        return 0x6d;
    } else if central_ch >= 2 && central_ch <= 6 {
        return 0x6c;
    } else if central_ch >= 7 && central_ch <= 0xa {
        return 0x6b;
    } else if central_ch >= 0xb && central_ch <= 0xe {
        return 0x6a;
    } else if central_ch == 0x24 || central_ch == 0x26 {
        return 0x33;
    } else if central_ch >= 0x28 && central_ch <= 0x3a {
        return 0x32;
    } else if central_ch >= 0x3c && central_ch <= 0x40 {
        return 0x31;
    } else if central_ch == 0x64 || central_ch == 0x66 {
        return 0x30;
    } else if central_ch >= 0x68 && central_ch <= 0x7e {
        return 0x2f;
    } else if central_ch >= 0x80 && central_ch <= 0x97 {
        return 0x2e;
    } else if central_ch >= 0x99 && central_ch <= 0xb1 {
        return 0x2d;
    } else {
        return 0;
    }
}

/// `_addck`
pub(crate) fn addck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.follow(&RFK_ADDCK_RESET_DEFS_A)?;
    check_addc(card, RF_PATH_A)?;
    card.follow(&RFK_ADDCK_TRIGGER_DEFS_A)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x1e00, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[0] = true;
    }
    check_addc(card, RF_PATH_A)?;
    card.follow(&RFK_ADDCK_RESTORE_DEFS_A)?;
    card.follow(&RFK_ADDCK_RESET_DEFS_B)?;
    check_addc(card, RF_PATH_B)?;
    card.follow(&RFK_ADDCK_TRIGGER_DEFS_B)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x3e00, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[1] = true;
    }
    check_addc(card, RF_PATH_B)?;
    card.follow(&RFK_ADDCK_RESTORE_DEFS_B)?;
    Ok(())
}

/// `_addck_backup`
pub(crate) fn addck_backup<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_off(R_S0_RXDC2, B_S0_RXDC2_SEL)?;
    card.dack.addck_d[0][0] = card.bb_get(R_S0_ADDCK, B_S0_ADDCK_Q)? as u16;
    card.dack.addck_d[0][1] = card.bb_get(R_S0_ADDCK, B_S0_ADDCK_I)? as u16;
    card.bb_off(R_S1_RXDC2, B_S1_RXDC2_SEL)?;
    card.dack.addck_d[1][0] = card.bb_get(R_S1_ADDCK, B_S1_ADDCK_Q)? as u16;
    card.dack.addck_d[1][1] = card.bb_get(R_S1_ADDCK, B_S1_ADDCK_I)? as u16;
    Ok(())
}

/// `_addck_reload`
pub(crate) fn addck_reload<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_S0_RXDC, B_S0_RXDC_I, card.dack.addck_d[0][0] as u32)?;
    card.bb_set(
        R_S0_RXDC2,
        B_S0_RXDC2_Q2,
        card.dack.addck_d[0][1] as u32 >> 6,
    )?;
    card.bb_set(
        R_S0_RXDC,
        B_S0_RXDC_Q,
        card.dack.addck_d[0][1] as u32 & 0x3f,
    )?;
    card.bb_on(R_S0_RXDC2, B_S0_RXDC2_MEN)?;
    card.bb_set(R_S1_RXDC, B_S1_RXDC_I, card.dack.addck_d[1][0] as u32)?;
    card.bb_set(
        R_S1_RXDC2,
        B_S1_RXDC2_Q2,
        card.dack.addck_d[1][1] as u32 >> 6,
    )?;
    card.bb_set(
        R_S1_RXDC,
        B_S1_RXDC_Q,
        card.dack.addck_d[1][1] as u32 & 0x3f,
    )?;
    card.bb_on(R_S1_RXDC2, B_S1_RXDC2_EN)?;
    Ok(())
}

/// `_afe_init`
pub(crate) fn afe_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.follow(&RFK_AFE_INIT_DEFS)?;
    Ok(())
}

/// `_dack`
pub(crate) fn dack<L: Link>(card: &mut Card<L>) -> Done<L> {
    dack_s0(card)?;
    dack_s1(card)?;
    Ok(())
}

/// `_dack_dump`
pub(crate) fn dack_dump<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut t: u8 = 0;
    for i in 0..16 {
        t = card.dack.msbk_d[0][0][i as usize];
    }
    for i in 0..16 {
        t = card.dack.msbk_d[0][1][i as usize];
    }
    for i in 0..16 {
        t = card.dack.msbk_d[1][0][i as usize];
    }
    for i in 0..16 {
        t = card.dack.msbk_d[1][1][i as usize];
    }
    Ok(())
}

/// `_set_rx_dck`
pub(crate) fn set_rx_dck<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    is_afe: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let phy_map: u8 = 0;
    let mut ori_val: u32 = 0;
    ori_val = card.bb_get(R_P0_RXCK + (path << 13), MASKDWORD)?;
    if is_afe {
        card.bb_on(R_P0_NRBW + (path << 13), B_P0_NRBW_DBG)?;
        card.bb_on(R_P0_RXCK + (path << 13), B_P0_RXCK_ON)?;
        card.bb_set(R_P0_RXCK + (path << 13), B_P0_RXCK_VAL, 3)?;
        card.bb_on(R_S0_RXDC2 + (path << 13), B_S0_RXDC2_MEN)?;
        card.bb_set(R_S0_RXDC2 + (path << 13), B_S0_RXDC2_AVG, 3)?;
        card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 3)?;
        card.bb_off(R_ANAPAR, B_ANAPAR_ADCCLK)?;
        card.bb_off(R_ANAPAR, B_ANAPAR_FLTRST)?;
        card.bb_on(R_ANAPAR, B_ANAPAR_FLTRST)?;
        card.bb_set(R_ANAPAR, B_ANAPAR_CRXBB, 1)?;
    }
    card.rf_set(path as u8, RR_DCK2, RR_DCK2_CYCLE, 0x3f)?;
    card.rf_set(path as u8, RR_DCK1, RR_DCK1_SEL, u32::from(is_afe))?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 0)?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 1)?;
    card.wait(0x258)?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 0)?;
    if is_afe {
        card.bb_off(R_P0_NRBW + (path << 13), B_P0_NRBW_DBG)?;
        card.bb_set(R_P0_RXCK + (path << 13), MASKDWORD, ori_val)?;
    }
    Ok(())
}

/// `_dpk_bypass_check`
pub(crate) fn dpk_bypass_check<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let chan = card.channel;
    if card.fem.epa_2g && chan.band_type == RTW89_BAND_2G {
        return Ok(true);
    } else if card.fem.epa_5g && chan.band_type == RTW89_BAND_5G {
        return Ok(true);
    }
    Ok(false)
}

/// `_dpk_cal_select`
pub(crate) fn dpk_cal_select<L: Link>(
    card: &mut Card<L>,
    force: bool,
    phy: u32,
    kpath: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let mut backup_bb_val: [u32; 3] = [0; 3];
    let mut backup_rf_val: [[u32; 8]; 2] = [[0; 8]; 2];
    let mut kip_bkup: [[u32; 2]; 2] = [[0, 0], [0; 2]];
    let mut kip_reg: [u32; 2] = [R_RXIQC, R_IQK_RES];
    let mut path: u8 = 0;
    let mut is_fail: bool = true;
    let mut reloaded: [bool; 2] = [false, false];
    if card.dpk.is_dpk_reload_en {
        path = 0;
        while path < 2 {
            if (kpath as u32 & (1u32 << path as u32)) == 0 {
                path = (path as u32 + 1) as u8;
                continue;
            }
            reloaded[path as usize] = dpk_reload_check(card, phy, path as u32, chanctx_idx)?;
            if !reloaded[path as usize] && card.dpk.bp[path as usize][0].ch != 0 {
                card.dpk.cur_idx[path as usize] = u8::from(card.dpk.cur_idx[path as usize] == 0);
            } else {
                dpk_onoff(card, path as u32, false)?;
            }
            path = (path as u32 + 1) as u8;
        }
    } else {
        path = 0;
        while path < 2 {
            card.dpk.cur_idx[path as usize] = 0;
            path = (path as u32 + 1) as u8;
        }
    }
    if ((kpath == 1 && reloaded[0]) || (kpath == 2 && reloaded[1]))
        || (kpath == 3 && reloaded[0] && reloaded[1])
    {
        return Ok(());
    }
    rfk_backup_bb_reg(card, &mut backup_bb_val[..])?;
    path = 0;
    while path < 2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 || reloaded[path as usize] {
            path = (path as u32 + 1) as u8;
            continue;
        }
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, true)?;
        }
        dpk_bkup_kip(card, &kip_reg, &mut kip_bkup, path)?;
        rfk_backup_rf_reg(card, &mut backup_rf_val[path as usize][..], path)?;
        dpk_information(card, phy, path as u32, chanctx_idx)?;
        path = (path as u32 + 1) as u8;
    }
    dpk_bb_afe_setting(card, phy, path as u32, kpath)?;
    path = 0;
    while path < 2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 || reloaded[path as usize] {
            path = (path as u32 + 1) as u8;
            continue;
        }
        is_fail = dpk_main(card, phy, path as u32, 1, chanctx_idx)?;
        dpk_onoff(card, path as u32, is_fail)?;
        path = (path as u32 + 1) as u8;
    }
    dpk_bb_afe_restore(card, phy, path as u32, kpath)?;
    rfk_restore_bb_reg(card, &backup_bb_val[..])?;
    path = 0;
    while path < 2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 || reloaded[path as usize] {
            path = (path as u32 + 1) as u8;
            continue;
        }
        dpk_kip_restore(card, path as u32)?;
        dpk_reload_kip(card, &kip_reg, &kip_bkup, path)?;
        rfk_restore_rf_reg(card, &backup_rf_val[path as usize][..], path)?;
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, false)?;
        }
        path = (path as u32 + 1) as u8;
    }
    Ok(())
}

/// `_dpk_force_bypass`
pub(crate) fn dpk_force_bypass<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    let mut kpath: u8 = 0;
    kpath = which_path(card, phy)?;
    for path in 0..2 {
        if (kpath as u32 & (1u32 << path as u32)) != 0 {
            dpk_onoff(card, path as u32, true)?;
        }
    }
    Ok(())
}

/// `_doiqk`
pub(crate) fn doiqk<L: Link>(
    card: &mut Card<L>,
    force: bool,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let mut backup_bb_val: [u32; 3] = [0; 3];
    let mut backup_rf_val: [[u32; 8]; 2] = [[0; 8]; 2];
    let phy_map: u8 = 0;
    card.iqk.iqk_times = (card.iqk.iqk_times as u32 + 1) as u8;
    card.iqk.version = 0x2a;
    iqk_get_ch_info(card, phy_idx, path, chanctx_idx)?;
    rfk_backup_bb_reg(card, &mut backup_bb_val[..])?;
    rfk_backup_rf_reg(card, &mut backup_rf_val[path as usize][..], path)?;
    iqk_macbb_setting(card, phy_idx, path)?;
    iqk_preset(card, path)?;
    iqk_start_iqk(card, phy_idx, path, chanctx_idx)?;
    iqk_restore(card, path)?;
    iqk_afebb_restore(card, phy_idx, path)?;
    rfk_restore_bb_reg(card, &backup_bb_val[..])?;
    rfk_restore_rf_reg(card, &backup_rf_val[path as usize][..], path)?;
    Ok(())
}

/// `_tssi_set_track`
pub(crate) fn tssi_set_track<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_TRACK_DEFS_A)?
    } else {
        card.follow(&TSSI_TRACK_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_set_txagc_offset_mv_avg`
pub(crate) fn tssi_set_txagc_offset_mv_avg<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_TXAGC_OFST_MV_AVG_DEFS_A)?
    } else {
        card.follow(&TSSI_TXAGC_OFST_MV_AVG_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_hw_tx`
pub(crate) fn tssi_hw_tx<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u8,
    pwr_dbm: i16,
    enable: u8,
    chan: &Chan,
) -> Done<L> {
    bb_set_plcp_tx(card)?;
    bb_cfg_tx_path(card, path)?;
    bb_set_power(card, pwr_dbm, phy)?;
    bb_set_pmac_pkt_tx(card, enable, 0x14, 0x1388, 0, phy, chan)?;
    Ok(())
}

/// `rtw8852a_bb_tx_mode_switch`
pub(crate) fn bb_tx_mode_switch<L: Link>(card: &mut Card<L>, idx: u32, mode: u8) -> Done<L> {
    if mode != 0 {
        return Ok(());
    }
    card.bb_set(R_PMAC_GNT, B_PMAC_GNT_TXEN, 0)?;
    card.bb_set(R_PMAC_GNT, B_PMAC_GNT_RXEN, 0)?;
    card.bb_set(R_PMAC_RX_CFG1, B_PMAC_OPT1_MSK, 0)?;
    card.bb_set(R_PMAC_RXMOD, B_PMAC_RXMOD_MSK, 0)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_DPD_EN, 0)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_PWR_EN, 0)?;
    Ok(())
}

/// `_tssi_get_cck_group`
pub(crate) fn tssi_get_cck_group<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, u32> {
    match ch as u32 {
        1..=2 => {
            return Ok(0);
        }
        3..=5 => {
            return Ok(1);
        }
        6..=8 => {
            return Ok(2);
        }
        9..=11 => {
            return Ok(3);
        }
        12..=13 => {
            return Ok(4);
        }
        0xe => {
            return Ok(5);
        }
        _ => {}
    }
    Ok(0)
}

/// `_tssi_get_ofdm_de`
pub(crate) fn tssi_get_ofdm_de<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L, i8> {
    let ch: u8 = chan.channel;
    let mut gidx: u32 = 0;
    let mut gidx_1st: u32 = 0;
    let mut gidx_2nd: u32 = 0;
    let mut de_1st: i8 = 0;
    let mut de_2nd: i8 = 0;
    let mut val: i8 = 0;
    gidx = tssi_get_ofdm_group(card, ch)?;
    if (gidx & TSSI_EXTRA_GROUP_BIT) != 0 {
        gidx_1st = gidx & 0x7fffffff;
        gidx_2nd = (gidx & 0x7fffffff) + 1;
        de_1st = card.tssi.tssi_mcs[path as usize][gidx_1st as usize];
        de_2nd = card.tssi.tssi_mcs[path as usize][gidx_2nd as usize];
        val = ((de_1st as i32 + de_2nd as i32) / 2) as i8;
    } else {
        val = card.tssi.tssi_mcs[path as usize][gidx as usize];
    }
    Ok(val)
}

/// `_tssi_get_ofdm_trim_de`
pub(crate) fn tssi_get_ofdm_trim_de<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L, i8> {
    let ch: u8 = chan.channel;
    let mut tgidx: u32 = 0;
    let mut tgidx_1st: u32 = 0;
    let mut tgidx_2nd: u32 = 0;
    let mut tde_1st: i8 = 0;
    let mut tde_2nd: i8 = 0;
    let mut val: i8 = 0;
    tgidx = tssi_get_trim_group(card, ch)?;
    if (tgidx & TSSI_EXTRA_GROUP_BIT) != 0 {
        tgidx_1st = tgidx & 0x7fffffff;
        tgidx_2nd = (tgidx & 0x7fffffff) + 1;
        tde_1st = card.tssi.tssi_trim[path as usize][tgidx_1st as usize];
        tde_2nd = card.tssi.tssi_trim[path as usize][tgidx_2nd as usize];
        val = ((tde_1st as i32 + tde_2nd as i32) / 2) as i8;
    } else {
        val = card.tssi.tssi_trim[path as usize][tgidx as usize];
    }
    Ok(val)
}

/// `_rtw8852a_tssi_avg_scan`
pub(crate) fn tssi_avg_scan<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    if !card.is_tssi_mode[0] && !card.is_tssi_mode[1] {
        return Ok(());
    }
    card.follow(&TSSI_DISABLE_DEFS)?;
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_AVG, 0)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_AVG, 0)?;
    card.bb_set(R_P1_TSSI_AVG, B_P1_TSSI_AVG, 0)?;
    card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TSSI_MV_AVG, 0)?;
    card.follow(&TSSI_ENABLE_DEFS_AB)?;
    Ok(())
}

/// `_rtw8852a_tssi_set_avg`
pub(crate) fn tssi_set_avg<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    if !card.is_tssi_mode[0] && !card.is_tssi_mode[1] {
        return Ok(());
    }
    card.follow(&TSSI_DISABLE_DEFS)?;
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_AVG, 4)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_AVG, 2)?;
    card.bb_set(R_P1_TSSI_AVG, B_P1_TSSI_AVG, 4)?;
    card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TSSI_MV_AVG, 2)?;
    card.follow(&TSSI_ENABLE_DEFS_AB)?;
    Ok(())
}

/// `_check_addc`
pub(crate) fn check_addc<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    let mut dc_re: i32 = 0;
    let mut dc_im: i32 = 0;
    let mut tmp: u32 = 0;
    if path == RF_PATH_A {
        card.follow(&RFK_CHECK_ADDC_DEFS_A)?
    } else {
        card.follow(&RFK_CHECK_ADDC_DEFS_B)?
    };
    for i in 0..100 {
        tmp = card.bb_get(R_DBG32_D, MASKDWORD)?;
        dc_re = dc_re.wrapping_add(((((tmp & 0xfff000) >> 12) << 20) as i32) >> 20);
        dc_im = dc_im.wrapping_add((((tmp & 0xfff) << 20) as i32) >> 20);
    }
    dc_re = dc_re / 0x64;
    dc_im = dc_im / 0x64;
    Ok(())
}

/// `_dack_s0`
pub(crate) fn dack_s0<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.follow(&RFK_DACK_DEFS_F_A)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x5e28, 0x8000)?;
        Ok(val != 0)
    })?;
    ret |= card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x5e78, 0x8000)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[0] = true;
    }
    card.follow(&RFK_DACK_DEFS_M_A)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x5e48, 0x20000)?;
        Ok(val != 0)
    })?;
    ret |= card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x5e98, 0x20000)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.dadck_timeout[0] = true;
    }
    card.follow(&RFK_DACK_DEFS_R_A)?;
    check_dadc(card, RF_PATH_A)?;
    dack_backup_s0(card)?;
    dack_reload(card, RF_PATH_A)?;
    card.bb_off(R_P0_NRBW, B_P0_NRBW_DBG)?;
    Ok(())
}

/// `_dack_s1`
pub(crate) fn dack_s1<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.follow(&RFK_DACK_DEFS_F_B)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x7e28, 0x8000)?;
        Ok(val != 0)
    })?;
    ret |= card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x7e78, 0x8000)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[1] = true;
    }
    card.follow(&RFK_DACK_DEFS_M_B)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x7e48, 0x20000)?;
        Ok(val != 0)
    })?;
    ret |= card.poll(1, 0x2710, |card| {
        val = card.bb_get(0x7e98, 0x20000)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.dadck_timeout[1] = true;
    }
    card.follow(&RFK_DACK_DEFS_R_B)?;
    check_dadc(card, RF_PATH_B)?;
    dack_backup_s1(card)?;
    dack_reload(card, RF_PATH_B)?;
    card.bb_off(R_P1_DBGMOD, B_P1_DBGMOD_ON)?;
    Ok(())
}

/// `_dpk_bb_afe_restore`
pub(crate) fn dpk_bb_afe_restore<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kpath: u8,
) -> Done<L> {
    match kpath as u32 {
        RF_A => {
            card.follow(&RFK_DPK_BB_AFE_R_DEFS_A)?;
        }
        RF_B => {
            card.follow(&RFK_DPK_BB_AFE_R_DEFS_B)?;
        }
        RF_AB => {
            card.follow(&RFK_DPK_BB_AFE_R_DEFS_AB)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_dpk_bb_afe_setting`
pub(crate) fn dpk_bb_afe_setting<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kpath: u8,
) -> Done<L> {
    match kpath as u32 {
        RF_A => {
            card.follow(&RFK_DPK_BB_AFE_SF_DEFS_A)?;
            if card.bb_get(R_2P4G_BAND, B_2P4G_BAND_SEL)? == 0 {
                card.bb_on(R_RXCCA, B_RXCCA_DIS)?;
            }
            card.follow(&RFK_DPK_BB_AFE_SR_DEFS_A)?;
        }
        RF_B => {
            card.follow(&RFK_DPK_BB_AFE_SF_DEFS_B)?;
            if card.bb_get(R_2P4G_BAND, B_2P4G_BAND_SEL)? == 1 {
                card.bb_on(R_RXCCA, B_RXCCA_DIS)?;
            }
            card.follow(&RFK_DPK_BB_AFE_SR_DEFS_B)?;
        }
        RF_AB => {
            card.follow(&RFK_DPK_BB_AFE_S_DEFS_AB)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_dpk_bkup_kip`
pub(crate) fn dpk_bkup_kip<L: Link>(
    card: &mut Card<L>,
    reg: &[u32],
    reg_bkup: &mut [[u32; 2]],
    path: u8,
) -> Done<L> {
    for i in 0..2 {
        reg_bkup[path as usize][i as usize] =
            card.bb_get(reg[i as usize].wrapping_add((path as u32) << 8), MASKDWORD)?;
    }
    Ok(())
}

/// `_dpk_information`
pub(crate) fn dpk_information<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chanctx_idx: u32,
) -> Done<L> {
    let chan = card.channel;
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    card.dpk.bp[path as usize][kidx as usize].band = chan.band_type;
    card.dpk.bp[path as usize][kidx as usize].ch = chan.channel;
    card.dpk.bp[path as usize][kidx as usize].bw = chan.band_width;
    Ok(())
}

/// `_dpk_kip_restore`
pub(crate) fn dpk_kip_restore<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_off(R_NCTL_RPT, MASKDWORD)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
    card.bb_set(R_CFIR_SYS + (path << 8), MASKDWORD, 0x10010000)?;
    card.bb_off(R_KIP_CLK, MASKDWORD)?;
    if card.hal.cv > 1 {
        card.bb_set(R_DPD_COM + (path << 8), 0x8000, 1)?;
    }
    Ok(())
}

/// `_dpk_main`
pub(crate) fn dpk_main<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    gain: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let mut txagc: u8 = 0;
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    let mut is_fail: bool = false;
    rf_direct_cntrl(card, path, false)?;
    txagc = dpk_set_tx_pwr(card, gain, path)?;
    dpk_rf_setting(card, gain, path, kidx)?;
    dpk_rx_dck(card, phy, path, chanctx_idx)?;
    dpk_kip_setting(card, path, kidx)?;
    dpk_manual_txcfir(card, path, true)?;
    txagc = dpk_agc(card, phy, path, kidx, txagc, false, chanctx_idx)?;
    if txagc == 0xff {
        is_fail = true;
    }
    dpk_get_thermal(card, kidx, path)?;
    dpk_idl_mpa(card, phy, path, kidx, gain, chanctx_idx)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
    dpk_fill_result(card, path, kidx, gain, txagc)?;
    dpk_manual_txcfir(card, path, false)?;
    if !is_fail {
        card.dpk.bp[path as usize][kidx as usize].path_ok = 1;
    } else {
        card.dpk.bp[path as usize][kidx as usize].path_ok = 0;
    }
    Ok(is_fail)
}

/// `_dpk_onoff`
pub(crate) fn dpk_onoff<L: Link>(card: &mut Card<L>, path: u32, off: bool) -> Done<L> {
    let mut val: u8 = 0;
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    val = u8::from(
        card.dpk.is_dpk_enable && !off && card.dpk.bp[path as usize][kidx as usize].path_ok != 0,
    );
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        MASKBYTE3,
        6 | val as u32,
    )?;
    Ok(())
}

/// `_dpk_reload_check`
pub(crate) fn dpk_reload_check<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let chan = card.channel;
    let mut is_reload: bool = false;
    let mut cur_band: u8 = 0;
    let mut cur_ch: u8 = 0;
    cur_band = chan.band_type as u8;
    cur_ch = chan.channel;
    for idx in 0..2 {
        if cur_band as u32 != card.dpk.bp[path as usize][idx as usize].band
            || cur_ch != card.dpk.bp[path as usize][idx as usize].ch
        {
            continue;
        }
        card.bb_set(R_COEF_SEL + (path << 8), B_COEF_SEL_MDPD, idx as u32)?;
        card.dpk.cur_idx[path as usize] = idx;
        is_reload = true;
    }
    Ok(is_reload)
}

/// `_dpk_reload_kip`
pub(crate) fn dpk_reload_kip<L: Link>(
    card: &mut Card<L>,
    reg: &[u32],
    reg_bkup: &[[u32; 2]],
    path: u8,
) -> Done<L> {
    for i in 0..2 {
        card.bb_set(
            reg[i as usize].wrapping_add((path as u32) << 8),
            MASKDWORD,
            reg_bkup[path as usize][i as usize],
        )?;
    }
    Ok(())
}

/// `_dpk_tssi_pause`
pub(crate) fn dpk_tssi_pause<L: Link>(card: &mut Card<L>, path: u32, is_pause: bool) -> Done<L> {
    card.bb_set(
        R_P0_TSSI_TRK + (path << 13),
        B_P0_TSSI_TRK_EN,
        u32::from(is_pause),
    )?;
    Ok(())
}

/// `_rfk_backup_bb_reg`
pub(crate) fn rfk_backup_bb_reg<L: Link>(
    card: &mut Card<L>,
    backup_bb_reg_val: &mut [u32],
) -> Done<L> {
    for i in 0..3 {
        backup_bb_reg_val[i as usize] = card.bb_get(BACKUP_BB_REGS[i as usize], MASKDWORD)?;
    }
    Ok(())
}

/// `_rfk_backup_rf_reg`
pub(crate) fn rfk_backup_rf_reg<L: Link>(
    card: &mut Card<L>,
    backup_rf_reg_val: &mut [u32],
    rf_path: u8,
) -> Done<L> {
    for i in 0..8 {
        backup_rf_reg_val[i as usize] =
            card.rf_get(rf_path, BACKUP_RF_REGS[i as usize], RFREG_MASK)?;
    }
    Ok(())
}

/// `_rfk_restore_bb_reg`
pub(crate) fn rfk_restore_bb_reg<L: Link>(
    card: &mut Card<L>,
    backup_bb_reg_val: &[u32],
) -> Done<L> {
    for i in 0..3 {
        card.bb_set(
            BACKUP_BB_REGS[i as usize],
            MASKDWORD,
            backup_bb_reg_val[i as usize],
        )?;
    }
    Ok(())
}

/// `_rfk_restore_rf_reg`
pub(crate) fn rfk_restore_rf_reg<L: Link>(
    card: &mut Card<L>,
    backup_rf_reg_val: &[u32],
    rf_path: u8,
) -> Done<L> {
    for i in 0..8 {
        card.rf_set(
            rf_path,
            BACKUP_RF_REGS[i as usize],
            RFREG_MASK,
            backup_rf_reg_val[i as usize],
        )?;
    }
    Ok(())
}

/// `_iqk_afebb_restore`
pub(crate) fn iqk_afebb_restore<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    let mut tbl: &[Reg5Def] = &[];
    match which_path(card, phy_idx)? as u32 {
        RF_A => {
            tbl = &RFK_IQK_RESTORE_DEFS_DBCC_PATH0;
        }
        RF_B => {
            tbl = &RFK_IQK_RESTORE_DEFS_DBCC_PATH1;
        }
        _ => {
            tbl = &RFK_IQK_RESTORE_DEFS_NONDBCC_PATH01;
        }
    }
    card.follow(tbl)?;
    Ok(())
}

/// `_iqk_get_ch_info`
pub(crate) fn iqk_get_ch_info<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let chan = card.channel;
    let mut reg_rf18: u32 = 0;
    let mut reg_35c: u32 = 0;
    let mut idx: u8 = 0;
    let mut get_empty_table: u8 = 0;
    idx = 0;
    while idx < 2 {
        if card.iqk.iqk_mcc_ch[idx as usize][path as usize] == 0 {
            get_empty_table = 1;
            break;
        }
        idx = (idx as u32 + 1) as u8;
    }
    if get_empty_table == 0 {
        idx = (card.iqk.iqk_table_idx[path as usize] as u32 + 1) as u8;
        if idx > 1 {
            idx = 0;
        }
    }
    reg_rf18 = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    reg_35c = card.bb_get(0x35c, 0xc00)?;
    card.iqk.iqk_band[path as usize] = chan.band_type as u8;
    card.iqk.iqk_bw[path as usize] = chan.band_width as u8;
    card.iqk.iqk_ch[path as usize] = chan.channel;
    if reg_35c == 1 {
        card.iqk.syn1to2 = 1;
    } else {
        card.iqk.syn1to2 = 0;
    }
    card.bb_set(R_IQKINF, B_IQKINF_VER, RTW8852A_IQK_VER)?;
    card.bb_set(
        R_IQKCH,
        0xfu32.wrapping_shl(path as u32 * 0x10),
        card.iqk.iqk_band[path as usize] as u32,
    )?;
    card.bb_set(
        R_IQKCH,
        0xf0u32.wrapping_shl(path as u32 * 0x10),
        card.iqk.iqk_bw[path as usize] as u32,
    )?;
    card.bb_set(
        R_IQKCH,
        0xff00u32.wrapping_shl(path as u32 * 0x10),
        card.iqk.iqk_ch[path as usize] as u32,
    )?;
    card.bb_set(R_IQKINF2, 0xff, RTW8852A_NCTL_VER)?;
    Ok(())
}

/// `_iqk_macbb_setting`
pub(crate) fn iqk_macbb_setting<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    let mut tbl: &[Reg5Def] = &[];
    match which_path(card, phy_idx)? as u32 {
        RF_A => {
            tbl = &RFK_IQK_SET_DEFS_DBCC_PATH0;
        }
        RF_B => {
            tbl = &RFK_IQK_SET_DEFS_DBCC_PATH1;
        }
        _ => {
            tbl = &RFK_IQK_SET_DEFS_NONDBCC_PATH01;
        }
    }
    card.follow(tbl)?;
    Ok(())
}

/// `_iqk_preset`
pub(crate) fn iqk_preset<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let idx: u8 = card.iqk.iqk_table_idx[path as usize];
    card.bb_set(
        R_COEF_SEL + ((path as u32) << 8),
        B_COEF_SEL_IQC,
        idx as u32,
    )?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G2, idx as u32)?;
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
    card.bb_off(R_NCTL_RW, MASKDWORD)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x81ff010a)?;
    card.bb_set(R_KPATH_CFG, MASKDWORD, 0x200000)?;
    card.bb_set(R_MDPK_RX_DCK, MASKDWORD, 0x80000000)?;
    card.bb_off(R_LOAD_COEF + ((path as u32) << 8), MASKDWORD)?;
    Ok(())
}

/// `_iqk_restore`
pub(crate) fn iqk_restore<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.bb_set(
        R_TXIQC + ((path as u32) << 8),
        MASKDWORD,
        card.iqk.nb_txcfir[path as usize],
    )?;
    card.bb_set(
        R_RXIQC + ((path as u32) << 8),
        MASKDWORD,
        card.iqk.nb_rxcfir[path as usize],
    )?;
    card.bb_off(R_NCTL_RPT, MASKDWORD)?;
    card.bb_off(R_MDPK_RX_DCK, MASKDWORD)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
    card.bb_off(R_KPATH_CFG, MASKDWORD)?;
    card.bb_off(R_GAPK, B_GAPK_ADR)?;
    card.bb_set(R_CFIR_SYS + ((path as u32) << 8), MASKDWORD, 0x10010000)?;
    card.bb_off(R_KIP + ((path as u32) << 8), B_KIP_RFGAIN)?;
    card.bb_set(R_CFIR_MAP + ((path as u32) << 8), MASKDWORD, 0xe4e4e4e4)?;
    card.bb_off(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL)?;
    card.bb_off(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW)?;
    card.bb_set(R_LOAD_COEF + ((path as u32) << 8), MASKDWORD, 2)?;
    card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 0)?;
    card.rf_set(path, RR_RCKD, RR_RCKD_POW, 0)?;
    card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 0)?;
    card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
    card.rf_set(path, RR_TXRSV, RR_TXRSV_GAPK, 0)?;
    card.rf_set(path, RR_BIAS, RR_BIAS_GAPK, 0)?;
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 1)?;
    Ok(())
}

/// `_iqk_start_iqk`
pub(crate) fn iqk_start_iqk<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L> {
    iqk_by_path(card, phy_idx, path, chanctx_idx)?;
    Ok(())
}

/// `rtw8852a_bb_cfg_tx_path`
pub(crate) fn bb_cfg_tx_path<L: Link>(card: &mut Card<L>, tx_path: u8) -> Done<L> {
    let mut rst_mask0: u32 = 0;
    let mut rst_mask1: u32 = 0;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 7)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 7)?;
    if tx_path == 0 {
        card.bb_set(R_TXPATH_SEL, B_TXPATH_SEL_MSK, 1)?;
        card.bb_set(R_TXNSS_MAP, B_TXNSS_MAP_MSK, 0)?;
    } else if tx_path == 1 {
        card.bb_set(R_TXPATH_SEL, B_TXPATH_SEL_MSK, 2)?;
        card.bb_set(R_TXNSS_MAP, B_TXNSS_MAP_MSK, 0)?;
    } else if tx_path == 4 {
        card.bb_set(R_TXPATH_SEL, B_TXPATH_SEL_MSK, 3)?;
        card.bb_set(R_TXNSS_MAP, B_TXNSS_MAP_MSK, 4)?;
    }
    rst_mask0 = B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI;
    rst_mask1 = B_P1_TXPW_RSTB_MANON | B_P1_TXPW_RSTB_TSSI;
    if tx_path == 0 {
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 1)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 3)?;
    } else {
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 1)?;
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 3)?;
    }
    Ok(())
}

/// `rtw8852a_bb_set_plcp_tx`
pub(crate) fn bb_set_plcp_tx<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut addr: u32 = 0;
    let mut val: u32 = 0;
    for i in 0..69 {
        addr = PMAC_HT20_MCS7[i as usize].addr;
        val = PMAC_HT20_MCS7[i as usize].data;
        card.bb_write(addr, val)?;
    }
    Ok(())
}

/// `rtw8852a_bb_set_pmac_pkt_tx`
pub(crate) fn bb_set_pmac_pkt_tx<L: Link>(
    card: &mut Card<L>,
    enable: u8,
    tx_cnt: u16,
    period: u16,
    tx_time: u16,
    idx: u32,
    chan: &Chan,
) -> Done<L> {
    let mut tx_info: Rtw8852aBbPmacInfo = Rtw8852aBbPmacInfo {
        en_pmac_tx: 0,
        ..Rtw8852aBbPmacInfo::NONE
    };
    tx_info.en_pmac_tx = enable;
    tx_info.is_cck = 0;
    tx_info.mode = 1;
    tx_info.tx_cnt = tx_cnt;
    tx_info.period = period;
    tx_info.tx_time = tx_time;
    bb_set_pmac_tx(card, &tx_info, idx, chan)?;
    Ok(())
}

/// `rtw8852a_bb_set_power`
pub(crate) fn bb_set_power<L: Link>(card: &mut Card<L>, pwr_dbm: i16, idx: u32) -> Done<L> {
    card.bb_set(R_MAC_SEL, B_MAC_SEL_PWR_EN, 1)?;
    card.bb_set(R_TXPWR, B_TXPWR_MSK, pwr_dbm as u32)?;
    Ok(())
}

/// `_tssi_get_ofdm_group`
pub(crate) fn tssi_get_ofdm_group<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, u32> {
    match ch as u32 {
        1..=2 => {
            return Ok(0);
        }
        3..=5 => {
            return Ok(1);
        }
        6..=8 => {
            return Ok(2);
        }
        9..=11 => {
            return Ok(3);
        }
        12..=14 => {
            return Ok(4);
        }
        36..=40 => {
            return Ok(5);
        }
        41..=43 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 5);
        }
        44..=48 => {
            return Ok(6);
        }
        49..=51 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 6);
        }
        52..=56 => {
            return Ok(7);
        }
        57..=59 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 7);
        }
        60..=64 => {
            return Ok(8);
        }
        100..=104 => {
            return Ok(9);
        }
        105..=107 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 9);
        }
        108..=112 => {
            return Ok(0xa);
        }
        113..=115 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xa);
        }
        116..=120 => {
            return Ok(0xb);
        }
        121..=123 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xb);
        }
        124..=128 => {
            return Ok(0xc);
        }
        129..=131 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xc);
        }
        132..=136 => {
            return Ok(0xd);
        }
        137..=139 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xd);
        }
        140..=144 => {
            return Ok(0xe);
        }
        149..=153 => {
            return Ok(0xf);
        }
        154..=156 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xf);
        }
        157..=161 => {
            return Ok(0x10);
        }
        162..=164 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x10);
        }
        165..=169 => {
            return Ok(0x11);
        }
        170..=172 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x11);
        }
        173..=177 => {
            return Ok(0x12);
        }
        _ => {}
    }
    Ok(0)
}

/// `_tssi_get_trim_group`
pub(crate) fn tssi_get_trim_group<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, u32> {
    match ch as u32 {
        1..=8 => {
            return Ok(0);
        }
        9..=14 => {
            return Ok(1);
        }
        36..=48 => {
            return Ok(2);
        }
        52..=64 => {
            return Ok(3);
        }
        100..=112 => {
            return Ok(4);
        }
        116..=128 => {
            return Ok(5);
        }
        132..=144 => {
            return Ok(6);
        }
        149..=177 => {
            return Ok(7);
        }
        _ => {}
    }
    Ok(0)
}

/// `_check_dadc`
pub(crate) fn check_dadc<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&RFK_CHECK_DADC_DEFS_F_A)?
    } else {
        card.follow(&RFK_CHECK_DADC_DEFS_F_B)?
    };
    check_addc(card, path)?;
    if path == RF_PATH_A {
        card.follow(&RFK_CHECK_DADC_DEFS_R_A)?
    } else {
        card.follow(&RFK_CHECK_DADC_DEFS_R_B)?
    };
    Ok(())
}

/// `_dack_backup_s0`
pub(crate) fn dack_backup_s0<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_on(R_S0_DACKI, B_S0_DACKI_EN)?;
    card.bb_on(R_S0_DACKQ, B_S0_DACKQ_EN)?;
    card.bb_on(R_P0_NRBW, B_P0_NRBW_DBG)?;
    for i in 0..16 {
        card.bb_set(R_S0_DACKI, B_S0_DACKI_AR, i as u32)?;
        card.dack.msbk_d[0][0][i as usize] = card.bb_get(R_S0_DACKI7, B_S0_DACKI7_K)? as u8;
        card.bb_set(R_S0_DACKQ, B_S0_DACKQ_AR, i as u32)?;
        card.dack.msbk_d[0][1][i as usize] = card.bb_get(R_S0_DACKQ7, B_S0_DACKQ7_K)? as u8;
    }
    card.dack.biask_d[0][0] = card.bb_get(R_S0_DACKI2, B_S0_DACKI2_K)? as u16;
    card.dack.biask_d[0][1] = card.bb_get(R_S0_DACKQ2, B_S0_DACKQ2_K)? as u16;
    card.dack.dadck_d[0][0] = (card.bb_get(R_S0_DACKI8, B_S0_DACKI8_K)? as u8 as i32 - 8) as u8;
    card.dack.dadck_d[0][1] = (card.bb_get(R_S0_DACKQ8, B_S0_DACKQ8_K)? as u8 as i32 - 8) as u8;
    Ok(())
}

/// `_dack_reload`
pub(crate) fn dack_reload<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    for i in 0..2 {
        dack_reload_by_path(card, path, i)?;
    }
    if path == RF_PATH_A {
        card.follow(&RFK_DACK_RELOAD_DEFS_A)?
    } else {
        card.follow(&RFK_DACK_RELOAD_DEFS_B)?
    };
    Ok(())
}

/// `_dack_backup_s1`
pub(crate) fn dack_backup_s1<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_on(R_S1_DACKI, B_S1_DACKI_EN)?;
    card.bb_on(R_S1_DACKQ, B_S1_DACKQ_EN)?;
    card.bb_on(R_P1_DBGMOD, B_P1_DBGMOD_ON)?;
    for i in 0..16 {
        card.bb_set(R_S1_DACKI, B_S1_DACKI_AR, i as u32)?;
        card.dack.msbk_d[1][0][i as usize] = card.bb_get(R_S1_DACKI7, B_S1_DACKI_K)? as u8;
        card.bb_set(R_S1_DACKQ, B_S1_DACKQ_AR, i as u32)?;
        card.dack.msbk_d[1][1][i as usize] = card.bb_get(R_S1_DACKQ7, B_S1_DACKQ7_K)? as u8;
    }
    card.dack.biask_d[1][0] = card.bb_get(R_S1_DACKI2, B_S1_DACKI2_K)? as u16;
    card.dack.biask_d[1][1] = card.bb_get(R_S1_DACKQ2, B_S1_DACKQ2_K)? as u16;
    card.dack.dadck_d[1][0] = (card.bb_get(R_S1_DACKI8, B_S1_DACKI8_K)? as u8 as i32 - 8) as u8;
    card.dack.dadck_d[1][1] = (card.bb_get(R_S1_DACKQ8, B_S1_DACKQ8_K)? as u8 as i32 - 8) as u8;
    Ok(())
}

/// `_dpk_agc`
pub(crate) fn dpk_agc<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    init_txagc: u8,
    loss_only: bool,
    chanctx_idx: u32,
) -> Done<L, u8> {
    let chan = card.channel;
    let mut tmp_txagc: u8 = 0;
    let mut tmp_rxbb: u8 = 0;
    let mut tmp_gl_idx: u8 = 0;
    let mut agc_cnt: u8 = 0;
    let mut limited_rxbb: bool = false;
    let mut offset: i8 = 0;
    let mut dgain: u16 = 0;
    let mut step: u8 = 0;
    let mut goout: bool = false;
    tmp_txagc = init_txagc;
    loop {
        'choice: {
            match step as u32 {
                DPK_AGC_STEP_SYNC_DGAIN => {
                    if dpk_sync(card, phy, path, kidx, chanctx_idx)? {
                        tmp_txagc = 0xff;
                        goout = true;
                        break 'choice;
                    }
                    dgain = dpk_dgain_read(card)?;
                    if loss_only || limited_rxbb {
                        step = 2;
                    } else {
                        step = 1;
                    }
                }
                DPK_AGC_STEP_GAIN_ADJ => {
                    tmp_rxbb = card.rf_get(path as u8, RR_MOD, RR_MOD_M_RXBB)? as u8;
                    offset = dpk_dgain_mapping(card, dgain)?;
                    if tmp_rxbb as i32 + offset as i32 > 0x1f {
                        tmp_rxbb = 0x1f;
                        limited_rxbb = true;
                    } else if (tmp_rxbb as i32 + offset as i32) < 0 {
                        tmp_rxbb = 0;
                        limited_rxbb = true;
                    } else {
                        tmp_rxbb = (tmp_rxbb as i32 + offset as i32) as u8;
                    }
                    card.rf_set(path as u8, RR_MOD, RR_MOD_M_RXBB, tmp_rxbb as u32)?;
                    if offset != 0 || agc_cnt == 0 {
                        if chan.band_width < RTW89_CHANNEL_WIDTH_80 {
                            dpk_bypass_rxcfir(card, path, true)?;
                        } else {
                            dpk_lbk_rxiqk(card, phy, path, chanctx_idx)?;
                        }
                    }
                    if dgain > 0x782 || dgain < 0x156 {
                        step = 0;
                    } else {
                        step = 2;
                    }
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_GAIN_LOSS_IDX => {
                    dpk_gainloss(card, phy, path, kidx, chanctx_idx)?;
                    tmp_gl_idx = dpk_gainloss_read(card)?;
                    if (tmp_gl_idx == 0 && dpk_pas_read(card, true)? != 0) || tmp_gl_idx > 7 {
                        step = 3;
                    } else if tmp_gl_idx == 0 {
                        step = 4;
                    } else {
                        step = 5;
                    }
                }
                DPK_AGC_STEP_GL_GT_CRITERION => {
                    if tmp_txagc == 0x2e {
                        goout = true;
                    } else {
                        tmp_txagc = dpk_set_offset(card, path, 3)?;
                    }
                    step = 2;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_GL_LT_CRITERION => {
                    if tmp_txagc == 0x3f {
                        goout = true;
                    } else {
                        tmp_txagc = dpk_set_offset(card, path, -2)?;
                    }
                    step = 2;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_SET_TX_GAIN => {
                    tmp_txagc = dpk_set_offset(card, path, tmp_gl_idx as i8)?;
                    goout = true;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                _ => {
                    goout = true;
                }
            }
        }
        if !(!goout && agc_cnt < 6) {
            break;
        }
    }
    Ok(tmp_txagc)
}

/// `_dpk_fill_result`
pub(crate) fn dpk_fill_result<L: Link>(
    card: &mut Card<L>,
    path: u32,
    kidx: u8,
    gain: u8,
    txagc: u8,
) -> Done<L> {
    let pwsf: u16 = 0x78;
    let gs: u8 = 0x5b;
    card.bb_set(R_COEF_SEL + (path << 8), B_COEF_SEL_MDPD, kidx as u32)?;
    card.dpk.bp[path as usize][kidx as usize].txagc_dpk = txagc;
    card.bb_set(
        R_TXAGC_RFK + (path << 8),
        0x3fu32.wrapping_shl(((gain as u32) << 3) + ((kidx as u32) << 4)),
        txagc as u32,
    )?;
    card.dpk.bp[path as usize][kidx as usize].pwsf = pwsf;
    card.bb_set(
        (R_DPD_BND + (path << 8)) + ((kidx as u32) << 2),
        0x1ffu32.wrapping_shl((gain as u32) << 4),
        pwsf as u32,
    )?;
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_MDPD, 1)?;
    card.bb_off(R_LOAD_COEF + (path << 8), B_LOAD_COEF_MDPD)?;
    card.dpk.bp[path as usize][kidx as usize].gs = gs;
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        MASKDWORD,
        0x65b5b5b,
    )?;
    card.bb_off(R_DPD_V1 + (path << 8), MASKDWORD)?;
    card.bb_off(R_MDPK_SYNC, B_MDPK_SYNC_SEL)?;
    Ok(())
}

/// `_dpk_get_thermal`
pub(crate) fn dpk_get_thermal<L: Link>(card: &mut Card<L>, kidx: u8, path: u32) -> Done<L> {
    card.dpk.bp[path as usize][kidx as usize].ther_dpk = card.warmth[path as usize];
    Ok(())
}

/// `_dpk_idl_mpa`
pub(crate) fn dpk_idl_mpa<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    gain: u8,
    chanctx_idx: u32,
) -> Done<L> {
    dpk_set_mdpd_para(card, 0)?;
    dpk_table_select(card, path, kidx, 1)?;
    dpk_one_shot(card, phy, path, MDPK_IDL, chanctx_idx)?;
    Ok(())
}

/// `_dpk_kip_setting`
pub(crate) fn dpk_kip_setting<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
    card.bb_set(R_KIP_CLK, MASKDWORD, 0x93f3f)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x807f030a)?;
    card.bb_set(R_CFIR_SYS + (path << 8), MASKDWORD, 0xce000a08)?;
    card.bb_set(R_DPK_CFG, B_DPK_CFG_IDX, 2)?;
    card.bb_set(R_NCTL_CFG, B_NCTL_CFG_SPAGE, path)?;
    card.bb_set(
        (R_DPD_CH0 + (path << 8)) + ((kidx as u32) << 2),
        MASKDWORD,
        0x3f2e2e,
    )?;
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        MASKDWORD,
        0x5b5b5b,
    )?;
    Ok(())
}

/// `_dpk_manual_txcfir`
pub(crate) fn dpk_manual_txcfir<L: Link>(
    card: &mut Card<L>,
    path: u32,
    is_manual: bool,
) -> Done<L> {
    let mut tmp_pad: u8 = 0;
    let mut tmp_txbb: u8 = 0;
    if is_manual {
        card.bb_set(R_KIP + (path << 8), B_KIP_RFGAIN, 1)?;
        tmp_pad = card.rf_get(path as u8, RR_GAINTX, RR_GAINTX_PAD)? as u8;
        card.bb_set(R_RFGAIN + (path << 8), B_RFGAIN_PAD, tmp_pad as u32)?;
        tmp_txbb = card.rf_get(path as u8, RR_GAINTX, RR_GAINTX_BB)? as u8;
        card.bb_set(R_RFGAIN + (path << 8), B_RFGAIN_TXBB, tmp_txbb as u32)?;
        card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_CFIR, 1)?;
        card.bb_off(R_LOAD_COEF + (path << 8), B_LOAD_COEF_CFIR)?;
        card.bb_set(R_LOAD_COEF + (path << 8), 2, 1)?;
    } else {
        card.bb_off(R_KIP + (path << 8), B_KIP_RFGAIN)?;
    }
    Ok(())
}

/// `_dpk_rf_setting`
pub(crate) fn dpk_rf_setting<L: Link>(
    card: &mut Card<L>,
    gain: u8,
    path: u32,
    kidx: u8,
) -> Done<L> {
    if card.dpk.bp[path as usize][kidx as usize].band == RTW89_BAND_2G {
        card.rf_set(path as u8, RR_MOD, RR_MOD_DPK, 0x280b)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_ATTC, 0)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_ATTR, 4)?;
        card.rf_set(path as u8, RR_MIXER, RR_MIXER_GN, 0)?;
    } else {
        card.rf_set(path as u8, RR_MOD, RR_MOD_DPK, 0x282e)?;
        card.rf_set(path as u8, RR_BIASA2, RR_BIASA2_LB, 7)?;
        card.rf_set(path as u8, RR_TXATANK, RR_TXATANK_LBSW, 3)?;
        card.rf_set(path as u8, RR_RXA, RR_RXA_DPK, 3)?;
    }
    card.rf_set(path as u8, RR_RCKD, RR_RCKD_BW, 1)?;
    card.rf_set(
        path as u8,
        RR_BTC,
        RR_BTC_TXBB,
        card.dpk.bp[path as usize][kidx as usize].bw.wrapping_add(1),
    )?;
    card.rf_set(path as u8, RR_BTC, RR_BTC_RXBB, 0)?;
    Ok(())
}

/// `_dpk_rx_dck`
pub(crate) fn dpk_rx_dck<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chanctx_idx: u32,
) -> Done<L> {
    card.rf_set(path as u8, RR_RXBB2, RR_EN_TIA_IDA, 3)?;
    set_rx_dck(card, phy, path, false, chanctx_idx)?;
    Ok(())
}

/// `_dpk_set_tx_pwr`
pub(crate) fn dpk_set_tx_pwr<L: Link>(card: &mut Card<L>, gain: u8, path: u32) -> Done<L, u8> {
    let txagc_ori: u8 = 0x38;
    card.rf_set(path as u8, RR_MODOPT, RFREG_MASK, txagc_ori as u32)?;
    Ok(txagc_ori)
}

/// `_rf_direct_cntrl`
pub(crate) fn rf_direct_cntrl<L: Link>(card: &mut Card<L>, path: u32, is_bybb: bool) -> Done<L> {
    if is_bybb {
        card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 1)?;
    } else {
        card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 0)?;
    }
    Ok(())
}

/// `_iqk_by_path`
pub(crate) fn iqk_by_path<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let mut lok_is_fail: bool = false;
    let mut ibias: u8 = 1;
    iqk_txclk_setting(card, path)?;
    for i in 0..3 {
        lok_res_table(card, path, {
            let old = ibias;
            ibias = (ibias as u32 + 1) as u8;
            old
        })?;
        iqk_txk_setting(card, path)?;
        lok_is_fail = iqk_lok(card, phy_idx, path, chanctx_idx)?;
        if !lok_is_fail {
            break;
        }
    }
    if card.iqk.is_nbiqk {
        card.iqk.iqk_tx_fail[0][path as usize] = iqk_nbtxk(card, phy_idx, path, chanctx_idx)?;
    } else {
        card.iqk.iqk_tx_fail[0][path as usize] = txk_group_sel(card, phy_idx, path, chanctx_idx)?;
    }
    iqk_rxclk_setting(card, path)?;
    iqk_rxk_setting(card, path)?;
    if card.iqk.is_nbiqk || card.iqk.iqk_band[path as usize] == 0 {
        card.iqk.iqk_rx_fail[0][path as usize] = iqk_nbrxk(card, phy_idx, path, chanctx_idx)?;
    } else {
        card.iqk.iqk_rx_fail[0][path as usize] = rxk_group_sel(card, phy_idx, path, chanctx_idx)?;
    }
    iqk_info_iqk(card, phy_idx, path)?;
    Ok(())
}

/// `rtw8852a_bb_set_pmac_tx`
pub(crate) fn bb_set_pmac_tx<L: Link>(
    card: &mut Card<L>,
    tx_info: &Rtw8852aBbPmacInfo,
    idx: u32,
    chan: &Chan,
) -> Done<L> {
    if tx_info.en_pmac_tx == 0 {
        stop_pmac_tx(card, tx_info, idx)?;
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 0)?;
        if chan.band_type == RTW89_BAND_2G {
            card.bb_off(R_RXCCA, B_RXCCA_DIS)?;
        }
        return Ok(());
    }
    card.bb_set(R_PMAC_GNT, B_PMAC_GNT_TXEN, 1)?;
    card.bb_set(R_PMAC_GNT, B_PMAC_GNT_RXEN, 1)?;
    card.bb_set(R_PMAC_RX_CFG1, B_PMAC_OPT1_MSK, 0x3f)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 1)?;
    card.bb_on(R_RXCCA, B_RXCCA_DIS)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    start_pmac_tx(card, tx_info, idx)?;
    Ok(())
}

/// `_dack_reload_by_path`
pub(crate) fn dack_reload_by_path<L: Link>(card: &mut Card<L>, path: u32, index: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    let mut tmp_offset: u32 = 0;
    let mut tmp_reg: u32 = 0;
    let mut idx_offset: u32 = 0;
    let mut path_offset: u32 = 0;
    if index == 0 {
        idx_offset = 0;
    } else {
        idx_offset = 0x50;
    }
    if path == RF_PATH_A {
        path_offset = 0;
    } else {
        path_offset = 0x2000;
    }
    tmp_offset = idx_offset.wrapping_add(path_offset);
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 0xc) as usize] as u32)
            << i as u32 * 8;
    }
    tmp_reg = 0x5e14u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 8) as usize] as u32)
            << i as u32 * 8;
    }
    tmp_reg = 0x5e18u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 4) as usize] as u32)
            << i as u32 * 8;
    }
    tmp_reg = 0x5e1cu32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][i as usize] as u32) << i as u32 * 8;
    }
    tmp_reg = 0x5e20u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    tmp = ((card.dack.biask_d[path as usize][index as usize] as u32) << 22)
        | ((card.dack.dadck_d[path as usize][index as usize] as u32) << 14);
    tmp_reg = 0x5e24u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    Ok(())
}

/// `_dpk_bypass_rxcfir`
pub(crate) fn dpk_bypass_rxcfir<L: Link>(
    card: &mut Card<L>,
    path: u32,
    is_bypass: bool,
) -> Done<L> {
    if is_bypass {
        card.bb_set(R_RXIQC + (path << 8), B_RXIQC_BYPASS2, 1)?;
        card.bb_set(R_RXIQC + (path << 8), B_RXIQC_BYPASS, 1)?;
    } else {
        card.bb_off(R_RXIQC + (path << 8), B_RXIQC_BYPASS2)?;
        card.bb_off(R_RXIQC + (path << 8), B_RXIQC_BYPASS)?;
    }
    Ok(())
}

/// `_dpk_dgain_mapping`
pub(crate) fn dpk_dgain_mapping<L: Link>(card: &mut Card<L>, dgain: u16) -> Done<L, i8> {
    let mut offset: i8 = 0;
    if dgain >= 0x783 {
        offset = 6;
    } else if dgain <= 0x782 && dgain >= 0x551 {
        offset = 3;
    } else if dgain <= 0x550 && dgain >= 0x3c4 {
        offset = 0;
    } else if dgain <= 0x3c3 && dgain >= 0x2aa {
        offset = -3;
    } else if dgain <= 0x2a9 && dgain >= 0x1e3 {
        offset = -6;
    } else if dgain <= 0x1e2 && dgain >= 0x156 {
        offset = -9;
    } else if dgain <= 0x155 {
        offset = -12;
    } else {
        offset = 0;
    }
    Ok(offset)
}

/// `_dpk_dgain_read`
pub(crate) fn dpk_dgain_read<L: Link>(card: &mut Card<L>) -> Done<L, u16> {
    let mut dgain: u16 = 0;
    card.bb_off(R_KIP_RPT1, B_KIP_RPT1_SEL)?;
    card.bb_get(R_RPT_COM, B_PRT_COM_SYNERR)?;
    dgain = card.bb_get(R_RPT_COM, B_PRT_COM_DCI)? as u16;
    Ok(dgain)
}

/// `_dpk_gainloss`
pub(crate) fn dpk_gainloss<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    chanctx_idx: u32,
) -> Done<L> {
    dpk_table_select(card, path, kidx, 1)?;
    dpk_one_shot(card, phy, path, GAIN_LOSS, chanctx_idx)?;
    Ok(())
}

/// `_dpk_gainloss_read`
pub(crate) fn dpk_gainloss_read<L: Link>(card: &mut Card<L>) -> Done<L, u8> {
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 6)?;
    card.bb_set(R_DPK_CFG2, B_DPK_CFG2_ST, 1)?;
    Ok(card.bb_get(R_RPT_COM, B_PRT_COM_GL)? as u8)
}

/// `_dpk_lbk_rxiqk`
pub(crate) fn dpk_lbk_rxiqk<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chanctx_idx: u32,
) -> Done<L> {
    let mut cur_rxbb: u8 = 0;
    cur_rxbb = card.rf_get(path as u8, RR_MOD, RR_MOD_M_RXBB)? as u8;
    card.follow(&RFK_DPK_LBK_RXIQK_DEFS_F)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_MASK, 0xc)?;
    card.rf_set(path as u8, RR_RXK, RR_RXK_PLLEN, 1)?;
    card.rf_set(path as u8, RR_RXPOW, RR_RXPOW_IQK, 2)?;
    {
        let v58 = card.rf_get(path as u8, RR_CFGCH, RFREG_MASK)?;
        card.rf_set(path as u8, RR_RSV4, RFREG_MASK, v58)?
    };
    card.rf_set(path as u8, RR_RXKPLL, RR_RXKPLL_OFF, 0x13)?;
    card.rf_set(path as u8, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
    card.rf_set(path as u8, RR_RXKPLL, RR_RXKPLL_POW, 1)?;
    card.wait(0x46)?;
    card.rf_set(path as u8, RR_RXIQGEN, RR_RXIQGEN_ATTL, 0x1f)?;
    if cur_rxbb <= 0xa {
        card.rf_set(path as u8, RR_RXIQGEN, RR_RXIQGEN_ATTH, 3)?;
    } else if cur_rxbb <= 0x10 && cur_rxbb >= 0xb {
        card.rf_set(path as u8, RR_RXIQGEN, RR_RXIQGEN_ATTH, 1)?;
    } else {
        card.rf_set(path as u8, RR_RXIQGEN, RR_RXIQGEN_ATTH, 0)?;
    }
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
    dpk_one_shot(card, phy, path, LBK_RXIQK, chanctx_idx)?;
    card.rf_set(path as u8, RR_RXK, RR_RXK_PLLEN, 0)?;
    card.rf_set(path as u8, RR_RXPOW, RR_RXPOW_IQK, 0)?;
    card.rf_set(path as u8, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_MASK, RR_MOD_V_DPK)?;
    card.follow(&RFK_DPK_LBK_RXIQK_DEFS_R)?;
    Ok(())
}

/// `_dpk_pas_read`
pub(crate) fn dpk_pas_read<L: Link>(card: &mut Card<L>, is_check: bool) -> Done<L, u8> {
    let mut val1_i: u32 = 0;
    let mut val1_q: u32 = 0;
    let mut val2_i: u32 = 0;
    let mut val2_q: u32 = 0;
    card.follow(&RFK_DPK_PAS_READ_DEFS)?;
    if is_check {
        card.bb_set(R_DPK_CFG3, MASKBYTE3, 0)?;
        val1_i = card.bb_get(R_RPT_COM, MASKHWORD)?;
        val1_i = (((val1_i << 20) as i32) >> 20).wrapping_abs() as u32;
        val1_q = card.bb_get(R_RPT_COM, MASKLWORD)?;
        val1_q = (((val1_q << 20) as i32) >> 20).wrapping_abs() as u32;
        card.bb_set(R_DPK_CFG3, MASKBYTE3, 0x1f)?;
        val2_i = card.bb_get(R_RPT_COM, MASKHWORD)?;
        val2_i = (((val2_i << 20) as i32) >> 20).wrapping_abs() as u32;
        val2_q = card.bb_get(R_RPT_COM, MASKLWORD)?;
        val2_q = (((val2_q << 20) as i32) >> 20).wrapping_abs() as u32;
    } else {
        for i in 0..32 {
            card.bb_set(R_DPK_CFG3, MASKBYTE3, i as u32)?;
        }
    }
    if val1_i
        .wrapping_mul(val1_i)
        .wrapping_add(val1_q.wrapping_mul(val1_q))
        >= val2_i
            .wrapping_mul(val2_i)
            .wrapping_add(val2_q.wrapping_mul(val2_q))
            .wrapping_mul(8)
            / 5
    {
        return Ok(1);
    } else {
        return Ok(0);
    }
    Ok(0)
}

/// `_dpk_set_offset`
pub(crate) fn dpk_set_offset<L: Link>(
    card: &mut Card<L>,
    path: u32,
    gain_offset: i8,
) -> Done<L, u8> {
    let mut txagc: u8 = 0;
    txagc = card.rf_get(path as u8, RR_MODOPT, RFREG_MASK)? as u8;
    if (txagc as i32 - gain_offset as i32) < 0x2e {
        txagc = 0x2e;
    } else if txagc as i32 - gain_offset as i32 > 0x3f {
        txagc = 0x3f;
    } else {
        txagc = (txagc as i32 - gain_offset as i32) as u8;
    }
    card.rf_set(path as u8, RR_MODOPT, RFREG_MASK, txagc as u32)?;
    Ok(txagc)
}

/// `_dpk_sync`
pub(crate) fn dpk_sync<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    dpk_tpg_sel(card, path, kidx)?;
    dpk_one_shot(card, phy, path, SYNC, chanctx_idx)?;
    Ok(dpk_sync_check(card, path)?)
}

/// `_dpk_one_shot`
pub(crate) fn dpk_one_shot<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    id: u32,
    chanctx_idx: u32,
) -> Done<L, u8> {
    let phy_map: u8 = 0;
    let mut dpk_cmd: u16 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    dpk_cmd = ((id << 8) | (0x19 + (path << 4))) as u16;
    card.bb_set(R_NCTL_CFG, MASKDWORD, dpk_cmd as u32)?;
    card.bb_on(R_DPK_CTL, B_DPK_CTL_EN)?;
    ret = card.poll(0xa, 0x4e20, |card| {
        val = card.bb_get(0xbff8, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    card.bb_off(R_NCTL_N1, MASKBYTE0)?;
    if ret != 0 {
        return Ok(1);
    }
    Ok(0)
}

/// `_dpk_set_mdpd_para`
pub(crate) fn dpk_set_mdpd_para<L: Link>(card: &mut Card<L>, order: u8) -> Done<L> {
    match order as u32 {
        0 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, order as u32)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 3)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_MAN, 1)?;
        }
        1 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, order as u32)?;
            card.bb_off(R_LDL_NORM, B_LDL_NORM_PN)?;
            card.bb_off(R_MDPK_SYNC, B_MDPK_SYNC_MAN)?;
        }
        2 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, order as u32)?;
            card.bb_off(R_LDL_NORM, B_LDL_NORM_PN)?;
            card.bb_off(R_MDPK_SYNC, B_MDPK_SYNC_MAN)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_dpk_table_select`
pub(crate) fn dpk_table_select<L: Link>(
    card: &mut Card<L>,
    path: u32,
    kidx: u8,
    gain: u8,
) -> Done<L> {
    let mut val: u8 = 0;
    val = ((0x80 + kidx as u32 * 0x20) + gain as u32 * 0x10) as u8;
    card.bb_set(R_DPD_CH0 + (path << 8), MASKBYTE3, val as u32)?;
    Ok(())
}

/// `_iqk_info_iqk`
pub(crate) fn iqk_info_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    let mut flag: bool = false;
    flag = card.iqk.lok_cor_fail[0][path as usize];
    card.bb_set(R_IQKINF, 1u32 << path as u32 * 4, u32::from(flag))?;
    flag = card.iqk.lok_fin_fail[0][path as usize];
    card.bb_set(R_IQKINF, 2u32 << path as u32 * 4, u32::from(flag))?;
    flag = card.iqk.iqk_tx_fail[0][path as usize];
    card.bb_set(R_IQKINF, 4u32 << path as u32 * 4, u32::from(flag))?;
    flag = card.iqk.iqk_rx_fail[0][path as usize];
    card.bb_set(R_IQKINF, 8u32 << path as u32 * 4, u32::from(flag))?;
    tmp = card.bb_get(R_IQK_RES + ((path as u32) << 8), MASKDWORD)?;
    card.iqk.bp_iqkenable[path as usize] = tmp;
    tmp = card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
    card.iqk.bp_txkresult[path as usize] = tmp;
    tmp = card.bb_get(R_RXIQC + ((path as u32) << 8), MASKDWORD)?;
    card.iqk.bp_rxkresult[path as usize] = tmp;
    card.bb_set(R_IQKINF2, B_IQKINF2_KCNT, card.iqk.iqk_times as u32)?;
    tmp = card.bb_get(R_IQKINF, 0xfu32 << path as u32 * 4)?;
    if tmp != 0 {
        card.iqk.iqk_fail_cnt = card.iqk.iqk_fail_cnt.wrapping_add(1);
    }
    card.bb_set(
        R_IQKINF2,
        0xff0000u32 << path as u32 * 4,
        card.iqk.iqk_fail_cnt,
    )?;
    Ok(())
}

/// `_iqk_lok`
pub(crate) fn iqk_lok<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let mut rf0: u32 = 0;
    let mut itqt: u8 = 0x12;
    let mut fail: bool = false;
    let mut tmp: bool = false;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_GAINTX, RR_GAINTX_ALL, 0xe5e0)?;
            itqt = 9;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_GAINTX, RR_GAINTX_ALL, 0xe4e0)?;
            itqt = 0x12;
        }
        _ => {}
    }
    card.bb_on(R_IQK_CFG, B_IQK_CFG_SET)?;
    rf0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
    card.bb_set(R_IQK_DIF1, B_IQK_DIF1_TXPI, rf0 | card.iqk.syn1to2)?;
    card.bb_off(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_TXCFIR)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL, 1)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G3, 1)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_GP, 0)?;
    card.bb_on(R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_EN)?;
    card.bb_off(R_NCTL_N1, B_NCTL_N1_CIP)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), MASKDWORD, itqt as u32)?;
    tmp = iqk_one_shot(card, phy_idx, path, 1, chanctx_idx)?;
    card.iqk.lok_cor_fail[0][path as usize] = tmp;
    card.wait(0xa)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), MASKDWORD, itqt as u32)?;
    tmp = iqk_one_shot(card, phy_idx, path, 2, chanctx_idx)?;
    card.iqk.lok_fin_fail[0][path as usize] = tmp;
    fail = lok_finetune_check(card, path)?;
    Ok(fail)
}

/// `_iqk_nbrxk`
pub(crate) fn iqk_nbrxk<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let group: u8 = 0;
    let mut rf0: u32 = 0;
    let mut tmp: u32 = 0;
    let idxrxgain_a: u32 = 0x1a0;
    let idxattc2_a: u32 = 0;
    let idxattc1_a: u32 = 5;
    let idxrxgain_g: u32 = 0x1e0;
    let idxattc2_g: u32 = 0x15;
    let idxattc1_g: u32 = 0;
    let mut fail: bool = false;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_MOD, RR_MOD_M_RXG, idxrxgain_g)?;
            card.rf_set(path, RR_RXBB, RR_RXBB_C2G, idxattc2_g)?;
            card.rf_set(path, RR_RXBB, RR_RXBB_C1G, idxattc1_g)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_MOD, RR_MOD_M_RXG, idxrxgain_a)?;
            card.rf_set(path, RR_RXA2, RR_RXA2_C2, idxattc2_a)?;
            card.rf_set(path, RR_RXA2, RR_RXA2_C1, idxattc1_a)?;
        }
        _ => {}
    }
    card.bb_on(R_IQK_CFG, B_IQK_CFG_SET)?;
    rf0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
    card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, rf0 | card.iqk.syn1to2)?;
    card.bb_set(R_IQK_COM, MASKDWORD, 0x40010100)?;
    card.bb_off(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_RXCFIR)?;
    card.bb_on(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL)?;
    card.bb_off(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G3)?;
    card.bb_set(
        R_CFIR_LUT + ((path as u32) << 8),
        B_CFIR_LUT_GP,
        group as u32,
    )?;
    card.bb_on(R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_EN)?;
    card.bb_off(R_NCTL_N1, B_NCTL_N1_CIP)?;
    fail = iqk_one_shot(card, phy_idx, path, 7, chanctx_idx)?;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_RXK, RR_RXK_SEL2G, 0)?;
            card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_RXK, RR_RXK_SEL5G, 0)?;
            card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
            card.rf_set(path, RR_WLSEL, RR_WLSEL_AG, 0)?;
        }
        _ => {}
    }
    if !fail {
        tmp = card.bb_get(R_RXIQC + ((path as u32) << 8), MASKDWORD)?;
        card.iqk.nb_rxcfir[path as usize] = tmp | 2;
    } else {
        card.iqk.nb_rxcfir[path as usize] = 0x40000002;
    }
    Ok(fail)
}

/// `_iqk_nbtxk`
pub(crate) fn iqk_nbtxk<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let group: u8 = 2;
    let a_mode_txgain: u32 = 0x64e2;
    let g_mode_txgain: u32 = 0x61e8;
    let attsmxr: u32 = 1;
    let itqt: u32 = 0x12;
    let mut tmp: u32 = 0;
    let mut fail: bool = false;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.bb_set(R_RFGAIN_BND + ((path as u32) << 8), B_RFGAIN_BND, 8)?;
            card.rf_set(path, RR_GAINTX, RR_GAINTX_ALL, g_mode_txgain)?;
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT1, attsmxr)?;
            card.rf_set(path, RR_TXG2, RR_TXG2_ATT0, attsmxr)?;
        }
        RTW89_BAND_5G => {
            card.bb_set(R_RFGAIN_BND + ((path as u32) << 8), B_RFGAIN_BND, 4)?;
            card.rf_set(path, RR_GAINTX, RR_GAINTX_ALL, a_mode_txgain)?;
        }
        _ => {}
    }
    card.bb_off(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_TXCFIR)?;
    card.bb_on(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL)?;
    card.bb_on(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G3)?;
    card.bb_set(
        R_CFIR_LUT + ((path as u32) << 8),
        B_CFIR_LUT_GP,
        group as u32,
    )?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), MASKDWORD, itqt)?;
    card.bb_off(R_NCTL_N1, B_NCTL_N1_CIP)?;
    fail = iqk_one_shot(card, phy_idx, path, 6, chanctx_idx)?;
    if !fail {
        tmp = card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
        card.iqk.nb_txcfir[path as usize] = tmp | 2;
    } else {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
    }
    tmp = card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
    Ok(fail)
}

/// `_iqk_rxclk_setting`
pub(crate) fn iqk_rxclk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    if card.iqk.iqk_bw[path as usize] == 2 {
        card.bb_set(R_CFIR_SYS + ((path as u32) << 8), MASKDWORD, 0x4d000a08)?;
        card.bb_set(R_P0_RXCK + ((path as u32) << 13), B_P0_RXCK_VAL, 2)?;
        card.bb_on(R_P0_RXCK + ((path as u32) << 13), B_P0_RXCK_ON)?;
        card.bb_on(R_UPD_CLK_ADC, B_UPD_CLK_ADC_ON)?;
        card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL, 1)?;
    } else {
        card.bb_set(R_CFIR_SYS + ((path as u32) << 8), MASKDWORD, 0x44000a08)?;
        card.bb_set(R_P0_RXCK + ((path as u32) << 13), B_P0_RXCK_VAL, 1)?;
        card.bb_on(R_P0_RXCK + ((path as u32) << 13), B_P0_RXCK_ON)?;
        card.bb_on(R_UPD_CLK_ADC, B_UPD_CLK_ADC_ON)?;
        card.bb_off(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL)?;
    }
    Ok(())
}

/// `_iqk_rxk_setting`
pub(crate) fn iqk_rxk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    card.bb_on(R_P0_NRBW + ((path as u32) << 13), B_P0_NRBW_DBG)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 3)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0xa041)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H2, 3)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_FLTRST, 0)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_FLTRST, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H2, 0)?;
    card.wait(1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x303)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0)?;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RXK2)?;
            card.rf_set(path, RR_RXK, RR_RXK_SEL2G, 1)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RXK2)?;
            card.rf_set(path, RR_WLSEL, RR_WLSEL_AG, 5)?;
            card.rf_set(path, RR_RXK, RR_RXK_SEL5G, 1)?;
        }
        _ => {}
    }
    tmp = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    card.rf_set(path, RR_RSV4, RFREG_MASK, tmp)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_OFF, 0x13)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 1)?;
    card.wait(0x80)?;
    Ok(())
}

/// `_iqk_txclk_setting`
pub(crate) fn iqk_txclk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.bb_set(R_CFIR_SYS + ((path as u32) << 8), MASKDWORD, 0xce000a08)?;
    Ok(())
}

/// `_iqk_txk_setting`
pub(crate) fn iqk_txk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.bb_on(R_P0_NRBW + ((path as u32) << 13), B_P0_NRBW_DBG)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x1f)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x13)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 1)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0x41)?;
    card.wait(1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x303)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0)?;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_XALNA2, RR_XALNA2_SW, 0)?;
            card.rf_set(path, RR_RCKD, RR_RCKD_POW, 0x3f)?;
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT2, 0)?;
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT1, 1)?;
            card.rf_set(path, RR_TXG2, RR_TXG2_ATT0, 1)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EN, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_LUTDBG, RR_LUTDBG_LOK, 0)?;
            card.rf_set(path, RR_LUTWA, RR_LUTWA_MASK, 0)?;
            card.rf_set(path, RR_RSV2, RFREG_MASK, 0x80200)?;
            card.rf_set(path, RR_DTXLOK, RFREG_MASK, 0x80200)?;
            card.rf_set(path, RR_MOD, RFREG_MASK, 0x403e0 | card.iqk.syn1to2)?;
            card.wait(1)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_XGLNA2, RR_XGLNA2_SW, 0)?;
            card.rf_set(path, RR_RCKD, RR_RCKD_POW, 0x3f)?;
            card.rf_set(path, RR_BIASA, RR_BIASA_A, 7)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EN, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_LUTDBG, RR_LUTDBG_LOK, 0)?;
            card.rf_set(path, RR_LUTWA, RR_LUTWA_MASK, 0x100)?;
            card.rf_set(path, RR_RSV2, RFREG_MASK, 0x80200)?;
            card.rf_set(path, RR_DTXLOK, RFREG_MASK, 0x80200)?;
            card.rf_set(path, RR_LUTWD0, RFREG_MASK, 1)?;
            card.rf_set(path, RR_LUTWD0, RFREG_MASK, 0)?;
            card.rf_set(path, RR_MOD, RFREG_MASK, 0x403e0 | card.iqk.syn1to2)?;
            card.wait(1)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_lok_res_table`
pub(crate) fn lok_res_table<L: Link>(card: &mut Card<L>, path: u8, ibias: u8) -> Done<L> {
    card.rf_set(path, RR_LUTWE, RFREG_MASK, 2)?;
    if card.iqk.iqk_band[path as usize] == 0 {
        card.rf_set(path, RR_LUTWA, RFREG_MASK, 0)?;
    } else {
        card.rf_set(path, RR_LUTWA, RFREG_MASK, 1)?;
    }
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, ibias as u32)?;
    card.rf_set(path, RR_LUTWE, RFREG_MASK, 0)?;
    Ok(())
}

/// `_rxk_group_sel`
pub(crate) fn rxk_group_sel<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let mut rxgn_a: [u32; 4] = [0x18c, 0x1a0, 0x28c, 0x2a0];
    let mut attc2_a: [u32; 4] = [0, 0, 7, 0x30];
    let mut attc1_a: [u32; 4] = [7, 5, 1, 1];
    let mut rxgn_g: [u32; 4] = [0x1cc, 0x1e0, 0x2cc, 0x2e0];
    let mut attc2_g: [u32; 4] = [0, 0x15, 3, 0x1a];
    let mut attc1_g: [u32; 4] = [1, 0, 1, 0];
    let mut fail: bool = false;
    let mut rf0: u32 = 0;
    for gp in 0..4 {
        match card.iqk.iqk_band[path as usize] as u32 {
            RTW89_BAND_2G => {
                card.rf_set(path, RR_MOD, RR_MOD_M_RXG, rxgn_g[gp as usize])?;
                card.rf_set(path, RR_RXBB, RR_RXBB_C2G, attc2_g[gp as usize])?;
                card.rf_set(path, RR_RXBB, RR_RXBB_C1G, attc1_g[gp as usize])?;
            }
            RTW89_BAND_5G => {
                card.rf_set(path, RR_MOD, RR_MOD_M_RXG, rxgn_a[gp as usize])?;
                card.rf_set(path, RR_RXA2, RR_RXA2_C2, attc2_a[gp as usize])?;
                card.rf_set(path, RR_RXA2, RR_RXA2_C1, attc1_a[gp as usize])?;
            }
            _ => {}
        }
        card.bb_on(R_IQK_CFG, B_IQK_CFG_SET)?;
        rf0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, rf0 | card.iqk.syn1to2)?;
        card.bb_set(R_IQK_COM, MASKDWORD, 0x40010100)?;
        card.bb_off(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_RXCFIR)?;
        card.bb_on(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL)?;
        card.bb_off(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G3)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_GP, gp as u32)?;
        card.bb_set(R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_EN, 1)?;
        card.bb_off(R_NCTL_N1, B_NCTL_N1_CIP)?;
        fail = iqk_one_shot(card, phy_idx, path, 5, chanctx_idx)?;
        card.bb_set(
            R_IQKINF,
            1u32 << ((0x10 + gp as u32) + path as u32 * 4),
            u32::from(fail),
        )?;
    }
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_RXK, RR_RXK_SEL2G, 0)?;
            card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_RXK, RR_RXK_SEL5G, 0)?;
            card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
            card.rf_set(path, RR_WLSEL, RR_WLSEL_AG, 0)?;
        }
        _ => {}
    }
    card.iqk.nb_rxcfir[path as usize] = 0x40000000;
    card.bb_set(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_RXCFIR, 5)?;
    card.iqk.is_wb_rxiqk[path as usize] = true;
    Ok(false)
}

/// `_txk_group_sel`
pub(crate) fn txk_group_sel<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let mut a_txgain: [u32; 4] = [0xe466, 0x646d, 0xe4e2, 0x64ed];
    let mut g_txgain: [u32; 4] = [0x60e8, 0x60f0, 0x61e8, 0x61ed];
    let mut a_itqt: [u32; 4] = [0x12, 0x12, 0x12, 0x1b];
    let mut g_itqt: [u32; 4] = [9, 0x12, 0x12, 0x12];
    let mut g_attsmxr: [u32; 4] = [0, 1, 1, 1];
    let mut fail: bool = false;
    let mut tmp: u32 = 0;
    for gp in 0..4 {
        match card.iqk.iqk_band[path as usize] as u32 {
            RTW89_BAND_2G => {
                card.bb_set(R_RFGAIN_BND + ((path as u32) << 8), B_RFGAIN_BND, 8)?;
                card.rf_set(path, RR_GAINTX, RR_GAINTX_ALL, g_txgain[gp as usize])?;
                card.rf_set(path, RR_TXG1, RR_TXG1_ATT1, g_attsmxr[gp as usize])?;
                card.rf_set(path, RR_TXG2, RR_TXG2_ATT0, g_attsmxr[gp as usize])?;
                card.bb_set(
                    R_KIP_IQP + ((path as u32) << 8),
                    MASKDWORD,
                    g_itqt[gp as usize],
                )?;
            }
            RTW89_BAND_5G => {
                card.bb_set(R_RFGAIN_BND + ((path as u32) << 8), B_RFGAIN_BND, 4)?;
                card.rf_set(path, RR_GAINTX, RR_GAINTX_ALL, a_txgain[gp as usize])?;
                card.bb_set(
                    R_KIP_IQP + ((path as u32) << 8),
                    MASKDWORD,
                    a_itqt[gp as usize],
                )?;
            }
            _ => {}
        }
        card.bb_off(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_TXCFIR)?;
        card.bb_on(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL)?;
        card.bb_on(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G3)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_GP, gp as u32)?;
        card.bb_off(R_NCTL_N1, B_NCTL_N1_CIP)?;
        fail = iqk_one_shot(card, phy_idx, path, 3, chanctx_idx)?;
        card.bb_set(
            R_IQKINF,
            1u32 << ((8 + gp as u32) + path as u32 * 4),
            u32::from(fail),
        )?;
    }
    card.iqk.nb_txcfir[path as usize] = 0x40000000;
    card.bb_set(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_TXCFIR, 5)?;
    card.iqk.is_wb_txiqk[path as usize] = true;
    tmp = card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
    Ok(false)
}

/// `rtw8852a_start_pmac_tx`
pub(crate) fn start_pmac_tx<L: Link>(
    card: &mut Card<L>,
    tx_info: &Rtw8852aBbPmacInfo,
    idx: u32,
) -> Done<L> {
    let mode: u32 = tx_info.mode as u32;
    let pkt_cnt: u32 = tx_info.tx_cnt as u32;
    let period: u16 = tx_info.period;
    if mode == CONT_TX && tx_info.is_cck == 0 {
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_CTX_EN, 1)?;
    } else if mode == PKTS_TX {
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_PTX_EN, 1)?;
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_TX_PRD_MSK, period as u32)?;
        card.bb_set(R_PMAC_TX_CNT, B_PMAC_TX_CNT_MSK, pkt_cnt)?;
    }
    card.bb_set(R_PMAC_TX_CTRL, B_PMAC_TXEN_DIS, 1)?;
    card.bb_set(R_PMAC_TX_CTRL, B_PMAC_TXEN_DIS, 0)?;
    Ok(())
}

/// `rtw8852a_stop_pmac_tx`
pub(crate) fn stop_pmac_tx<L: Link>(
    card: &mut Card<L>,
    tx_info: &Rtw8852aBbPmacInfo,
    idx: u32,
) -> Done<L> {
    if tx_info.mode == 3 {
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_CTX_EN, 0)?;
    } else if tx_info.mode == 1 {
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_PTX_EN, 0)?;
    }
    Ok(())
}

/// `_dpk_sync_check`
pub(crate) fn dpk_sync_check<L: Link>(card: &mut Card<L>, path: u32) -> Done<L, bool> {
    let mut dc_i: u16 = 0;
    let mut dc_q: u16 = 0;
    let mut corr_val: u8 = 0;
    let mut corr_idx: u8 = 0;
    card.bb_off(R_KIP_RPT1, B_KIP_RPT1_SEL)?;
    corr_idx = card.bb_get(R_RPT_COM, B_PRT_COM_CORI)? as u8;
    corr_val = card.bb_get(R_RPT_COM, B_PRT_COM_CORV)? as u8;
    card.dpk.corr_idx[path as usize][0] = corr_idx;
    card.dpk.corr_val[path as usize][0] = corr_val;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 9)?;
    dc_i = card.bb_get(R_RPT_COM, B_PRT_COM_DCI)? as u16;
    dc_q = card.bb_get(R_RPT_COM, B_PRT_COM_DCQ)? as u16;
    dc_i = ((((dc_i as u32) << 20) as i32) >> 20).wrapping_abs() as u16;
    dc_q = ((((dc_q as u32) << 20) as i32) >> 20).wrapping_abs() as u16;
    card.dpk.dc_i[path as usize][0] = dc_i;
    card.dpk.dc_q[path as usize][0] = dc_q;
    if dc_i > 0xc8 || dc_q > 0xc8 || corr_val < 0xaa {
        return Ok(true);
    } else {
        return Ok(false);
    }
    Ok(false)
}

/// `_dpk_tpg_sel`
pub(crate) fn dpk_tpg_sel<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_80 {
        card.bb_off(R_TPG_MOD, B_TPG_MOD_F)?;
    } else if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_40 {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 2)?;
    } else {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 1)?;
    }
    Ok(())
}

/// `_iqk_one_shot`
pub(crate) fn iqk_one_shot<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    ktype: u8,
    chanctx_idx: u32,
) -> Done<L, bool> {
    let mut fail: bool = false;
    let mut iqk_cmd: u32 = 0;
    let phy_map: u8 = 0;
    let mut addr_rfc_ctl: u32 = 0;
    if path == 0 {
        addr_rfc_ctl = 0x5864;
    } else {
        addr_rfc_ctl = 0x7864;
    }
    match ktype as u32 {
        ID_TXAGC => {
            iqk_cmd = (8 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_FLOK_COARSE => {
            card.bb_on(addr_rfc_ctl, 0x20000000)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 9)?;
            iqk_cmd = 0x108 | (1u32 << (4 + path as u32));
        }
        ID_FLOK_FINE => {
            card.bb_on(addr_rfc_ctl, 0x20000000)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 9)?;
            iqk_cmd = 0x208 | (1u32 << (4 + path as u32));
        }
        ID_TXK => {
            card.bb_off(addr_rfc_ctl, 0x20000000)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x25)?;
            iqk_cmd = (8 | (1u32 << (path as u32 + 4)))
                | (((8 + card.iqk.iqk_bw[path as usize] as u32) & 0xf) << 8);
        }
        ID_RXAGC => {
            iqk_cmd = (0x508 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_RXK => {
            card.bb_on(addr_rfc_ctl, 0x20000000)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
            iqk_cmd = (8 | (1u32 << (path as u32 + 4)))
                | (((0xb + card.iqk.iqk_bw[path as usize] as u32) & 0xf) << 8);
        }
        ID_NBTXK => {
            card.bb_off(addr_rfc_ctl, 0x20000000)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x25)?;
            iqk_cmd = 0x308 | (1u32 << (4 + path as u32));
        }
        ID_NBRXK => {
            card.bb_on(addr_rfc_ctl, 0x20000000)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
            iqk_cmd = 0x608 | (1u32 << (4 + path as u32));
        }
        _ => {
            return Ok(false);
        }
    }
    card.bb_set(R_NCTL_CFG, MASKDWORD, iqk_cmd.wrapping_add(1))?;
    card.bb_on(R_DPK_CTL, B_DPK_CTL_EN)?;
    card.wait(1)?;
    fail = iqk_check_cal(card, path, ktype)?;
    if card.iqk.iqk_xym_en {
        iqk_read_xym_dbcc0(card, path)?;
    }
    if card.iqk.iqk_fft_en {
        iqk_read_fft_dbcc0(card, path)?;
    }
    if card.iqk.iqk_sram_en {
        iqk_sram(card, path)?;
    }
    if card.iqk.iqk_cfir_en {
        if ktype == 3 {
            iqk_read_txcfir_dbcc0(card, path, 0)?;
            iqk_read_txcfir_dbcc0(card, path, 1)?;
            iqk_read_txcfir_dbcc0(card, path, 2)?;
            iqk_read_txcfir_dbcc0(card, path, 3)?;
        } else {
            iqk_read_rxcfir_dbcc0(card, path, 0)?;
            iqk_read_rxcfir_dbcc0(card, path, 1)?;
            iqk_read_rxcfir_dbcc0(card, path, 2)?;
            iqk_read_rxcfir_dbcc0(card, path, 3)?;
        }
    }
    card.bb_off(addr_rfc_ctl, 0x20000000)?;
    Ok(fail)
}

/// `_lok_finetune_check`
pub(crate) fn lok_finetune_check<L: Link>(card: &mut Card<L>, path: u8) -> Done<L, bool> {
    let mut is_fail: bool = false;
    let mut tmp: u32 = 0;
    let mut core_i: u32 = 0;
    let mut core_q: u32 = 0;
    tmp = card.rf_get(path, RR_TXMO, RFREG_MASK)?;
    core_i = (tmp & RR_TXMO_COI) >> 15;
    core_q = (tmp & RR_TXMO_COQ) >> 10;
    if core_i < 2 || core_i > 0x1d || core_q < 2 || core_q > 0x1d {
        is_fail = true;
    }
    Ok(is_fail)
}

/// `_iqk_check_cal`
pub(crate) fn iqk_check_cal<L: Link>(card: &mut Card<L>, path: u8, ktype: u8) -> Done<L, bool> {
    let mut tmp: u32 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = card.poll(1, 0x2008, |card| {
        val = card.bb_get(0xbff8, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    card.bb_off(R_NCTL_N1, MASKBYTE0)?;
    tmp = card.bb_get(R_NCTL_RPT, MASKDWORD)?;
    Ok(false)
}

/// `_iqk_read_fft_dbcc0`
pub(crate) fn iqk_read_fft_dbcc0<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut fft: [u32; 6] = [0, 0, 0, 0, 0, 0];
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x160000)?;
    fft[0] = card.bb_get(R_RPT_COM, MASKDWORD)?;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x170000)?;
    fft[1] = card.bb_get(R_RPT_COM, MASKDWORD)?;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x180000)?;
    fft[2] = card.bb_get(R_RPT_COM, MASKDWORD)?;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x190000)?;
    fft[3] = card.bb_get(R_RPT_COM, MASKDWORD)?;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x1a0000)?;
    fft[4] = card.bb_get(R_RPT_COM, MASKDWORD)?;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x1b0000)?;
    fft[5] = card.bb_get(R_RPT_COM, MASKDWORD)?;
    Ok(())
}

/// `_iqk_read_rxcfir_dbcc0`
pub(crate) fn iqk_read_rxcfir_dbcc0<L: Link>(card: &mut Card<L>, path: u8, group: u8) -> Done<L> {
    let mut base_addrs: [[u32; 4]; 2] = [
        [0x8d00, 0x8d44, 0x8d88, 0x8dcc],
        [0x9100, 0x9144, 0x9188, 0x91cc],
    ];
    let mut tmp: u32 = 0;
    let mut base_addr: u32 = 0;
    if path >= 2 {
        return Ok(());
    }
    if group >= 4 {
        return Ok(());
    }
    card.bb_set(R_W_COEF + ((path as u32) << 8), MASKDWORD, 1)?;
    base_addr = base_addrs[path as usize][group as usize];
    for idx in 0..16 {
        tmp = card.bb_get(base_addr.wrapping_add((idx as u32) << 2), MASKDWORD)?;
    }
    if path == 0 {
        tmp = card.bb_get(R_RXCFIR_P0C0, MASKDWORD)?;
        tmp = card.bb_get(R_RXCFIR_P0C1, MASKDWORD)?;
        tmp = card.bb_get(R_RXCFIR_P0C2, MASKDWORD)?;
        tmp = card.bb_get(R_RXCFIR_P0C3, MASKDWORD)?;
    } else {
        tmp = card.bb_get(R_RXCFIR_P1C0, MASKDWORD)?;
        tmp = card.bb_get(R_RXCFIR_P1C1, MASKDWORD)?;
        tmp = card.bb_get(R_RXCFIR_P1C2, MASKDWORD)?;
        tmp = card.bb_get(R_RXCFIR_P1C3, MASKDWORD)?;
    }
    card.bb_off(R_W_COEF + ((path as u32) << 8), MASKDWORD)?;
    card.bb_set(R_KIP_RPT + ((path as u32) << 8), B_KIP_RPT_SEL, 0xd)?;
    tmp = card.bb_get(R_RPT_PER + ((path as u32) << 8), MASKDWORD)?;
    Ok(())
}

/// `_iqk_read_txcfir_dbcc0`
pub(crate) fn iqk_read_txcfir_dbcc0<L: Link>(card: &mut Card<L>, path: u8, group: u8) -> Done<L> {
    let mut base_addrs: [[u32; 4]; 2] = [
        [0x8f20, 0x8f54, 0x8f88, 0x8fbc],
        [0x9320, 0x9354, 0x9388, 0x93bc],
    ];
    let mut tmp: u32 = 0;
    let mut base_addr: u32 = 0;
    if path >= 2 {
        return Ok(());
    }
    if group >= 4 {
        return Ok(());
    }
    card.bb_set(R_W_COEF + ((path as u32) << 8), MASKDWORD, 1)?;
    base_addr = base_addrs[path as usize][group as usize];
    for idx in 0..13 {
        tmp = card.bb_get(base_addr.wrapping_add((idx as u32) << 2), MASKDWORD)?;
    }
    if path == 0 {
        tmp = card.bb_get(R_TXCFIR_P0C0, MASKDWORD)?;
        tmp = card.bb_get(R_TXCFIR_P0C1, MASKDWORD)?;
        tmp = card.bb_get(R_TXCFIR_P0C2, MASKDWORD)?;
        tmp = card.bb_get(R_TXCFIR_P0C3, MASKDWORD)?;
    } else {
        tmp = card.bb_get(R_TXCFIR_P1C0, MASKDWORD)?;
        tmp = card.bb_get(R_TXCFIR_P1C1, MASKDWORD)?;
        tmp = card.bb_get(R_TXCFIR_P1C2, MASKDWORD)?;
        tmp = card.bb_get(R_TXCFIR_P1C3, MASKDWORD)?;
    }
    card.bb_off(R_W_COEF + ((path as u32) << 8), MASKDWORD)?;
    card.bb_set(R_KIP_RPT + ((path as u32) << 8), B_KIP_RPT_SEL, 0xc)?;
    card.wait(1)?;
    tmp = card.bb_get(R_RPT_PER + ((path as u32) << 8), MASKDWORD)?;
    Ok(())
}

/// `_iqk_read_xym_dbcc0`
pub(crate) fn iqk_read_xym_dbcc0<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    card.bb_set(R_NCTL_CFG, B_NCTL_CFG_SPAGE, path as u32)?;
    card.bb_set(R_IQK_DIF, B_IQK_DIF_TRX, 1)?;
    for i in 0..24 {
        card.bb_set(R_NCTL_N2, MASKDWORD, 0xc0 + i as u32)?;
        card.bb_off(R_NCTL_N2, MASKDWORD)?;
        tmp = card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
        card.wait(1)?;
    }
    card.bb_off(R_IQK_DIF, B_IQK_DIF_TRX)?;
    card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
    card.bb_set(R_NCTL_N2, MASKDWORD, 0x80010100)?;
    card.wait(1)?;
    Ok(())
}

/// `_iqk_sram`
pub(crate) fn iqk_sram<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x20000)?;
    card.bb_set(R_SRAM_IQRX2, MASKDWORD, 0x80)?;
    card.bb_set(R_SRAM_IQRX, MASKDWORD, 0x10000)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 9)?;
    for i in 0..=159 {
        card.bb_set(R_SRAM_IQRX, MASKDWORD, 0x10000 + i)?;
        tmp = card.bb_get(R_RPT_COM, B_PRT_COM_DCI)?;
    }
    for i in 0..=159 {
        card.bb_set(R_SRAM_IQRX, MASKDWORD, 0x10000 + i)?;
        tmp = card.bb_get(R_RPT_COM, B_PRT_COM_DCQ)?;
    }
    card.bb_off(R_SRAM_IQRX2, MASKDWORD)?;
    card.bb_off(R_SRAM_IQRX, MASKDWORD)?;
    Ok(())
}

pub(crate) static BACKUP_BB_REGS: [u32; 3] = [0x2344, 0x58f0, 0x78f0];

pub(crate) static BACKUP_RF_REGS: [u32; 8] = [0xef, 0xde, 0, 0x1e, 2, 0x85, 0x90, 5];

pub(crate) static C2H_REGS: [u32; 4] = [
    R_AX_C2HREG_DATA0,
    R_AX_C2HREG_DATA1,
    R_AX_C2HREG_DATA2,
    R_AX_C2HREG_DATA3,
];

pub(crate) static CHIP_INFO: ChipInfo = ChipInfo {
    chip_id: RTL8852A,
    chip_gen: RTW89_CHIP_AX,
    mac_def: &mac::MAC_GEN_AX,
    phy_def: &phy::PHY_GEN_AX,
    fifo_size: 0x70000,
    dle_scc_rsvd_size: 0,
    rsvd_ple_ofst: 0x6f800,
    qta_def: QtaDef {
        hfc_param_ini: [
            &HFC_PARAM_INI_PCIE,
            &HFC_PARAM_INI_USB,
            &HFC_PARAM_INI_USB,
            &[],
        ],
        dle_mem: [&DLE_MEM_PCIE, &DLE_MEM_USB, &DLE_MEM_USB, &[]],
    },
    wde_qempty_acq_grpnum: 0x10,
    wde_qempty_mgq_grpsel: 0x10,
    rf_base_addr: [0xc000, 0xd000],
    txpwr_factor_bb: 3,
    txpwr_factor_rf: 2,
    txpwr_factor_mac: 1,
    dig_regs: &DIG_REGS,
    tssi_dbw_table: &PhyTssiDbwTable::NONE,
    support_macid_num: 0x80,
    support_noise: true,
    ul_tb_waveform_ctrl: false,
    hw_sec_hdr: false,
    rf_path_num: 2,
    tx_nss: 2,
    rx_nss: 2,
    acam_num: 0x80,
    bacam_ver: RTW89_BACAM_V0,
    addrcam_ver: 0,
    ppdu_max_usr: 4,
    sec_ctrl_efuse_size: 4,
    physical_efuse_size: 0x4c0,
    logical_efuse_size: 0x600,
    limit_efuse_size: 0x480,
    dav_phy_efuse_size: 0,
    dav_log_efuse_size: 0,
    phycap_addr: 0x580,
    phycap_size: 0x80,
    para_ver: 0,
    h2c_cctl_func_id: H2C_FUNC_MAC_CCTLINFO_UD,
    hci_func_en_addr: R_AX_HCI_FUNC_EN,
    h2c_ctrl_reg: R_AX_H2CREG_CTRL,
    h2c_counter_reg: RegDef {
        addr: R_AX_UDM1 + 1,
        mask: B_AX_UDM1_HALMAC_H2C_DEQ_CNT_MASK >> 8,
    },
    h2c_regs: &H2C_REGS,
    c2h_ctrl_reg: R_AX_C2HREG_CTRL,
    c2h_regs: &C2H_REGS,
    c2h_counter_reg: RegDef {
        addr: R_AX_UDM1 + 1,
        mask: B_AX_UDM1_HALMAC_C2H_ENQ_CNT_MASK >> 8,
    },
    page_regs: &PAGE_REGS,
    cfo_hw_comp: false,
    dcfo_comp: &DCFO_COMP,
    dcfo_comp_sft: 0xa,
    imr_info: &IMR_INFO,
    imr_dmac_table: &ImrTable::NONE,
    imr_cmac_table: &ImrTable::NONE,
    rrsr_cfgs: &RRSR_CFGS,
    bss_clr_vld: RegDef {
        addr: R_BSS_CLR_MAP,
        mask: B_BSS_CLR_MAP_VLD0,
    },
    bss_clr_map_reg: R_BSS_CLR_MAP,
    rfkill_init: &RFKILL_REGS,
    rfkill_get: RegDef {
        addr: R_AX_GPIO_EXT_CTRL,
        mask: B_AX_GPIO_IN_9,
    },
    dma_ch_mask: 0,
    edcca_regs: &EDCCA_REGS,
    xtal_info: &XTAL_INFO,
};

pub(crate) static DCFO_COMP: RegDef = RegDef {
    addr: R_DCFO_COMP_S0,
    mask: B_DCFO_COMP_S0_MSK,
};

pub(crate) static DIG_REGS: DigRegs = DigRegs {
    seg0_pd_reg: R_SEG0R_PD,
    pd_lower_bound_mask: B_SEG0R_PD_LOWER_BOUND_MSK,
    pd_spatial_reuse_en: B_SEG0R_PD_SPATIAL_REUSE_EN_MSK,
    bmode_pd_reg: R_BMODE_PDTH_EN_V1,
    bmode_cca_rssi_limit_en: B_BMODE_PDTH_LIMIT_EN_MSK_V1,
    bmode_pd_lower_bound_reg: R_BMODE_PDTH_V1,
    bmode_rssi_nocca_low_th_mask: B_BMODE_PDTH_LOWER_BOUND_MSK_V1,
    p0_lna_init: RegDef {
        addr: R_PATH0_LNA_INIT,
        mask: B_PATH0_LNA_INIT_IDX_MSK,
    },
    p1_lna_init: RegDef {
        addr: R_PATH1_LNA_INIT,
        mask: B_PATH1_LNA_INIT_IDX_MSK,
    },
    p0_tia_init: RegDef {
        addr: R_PATH0_TIA_INIT,
        mask: B_PATH0_TIA_INIT_IDX_MSK,
    },
    p1_tia_init: RegDef {
        addr: R_PATH1_TIA_INIT,
        mask: B_PATH1_TIA_INIT_IDX_MSK,
    },
    p0_rxb_init: RegDef {
        addr: R_PATH0_RXB_INIT,
        mask: B_PATH0_RXB_INIT_IDX_MSK,
    },
    p1_rxb_init: RegDef {
        addr: R_PATH1_RXB_INIT,
        mask: B_PATH1_RXB_INIT_IDX_MSK,
    },
    p0_p20_pagcugc_en: RegDef {
        addr: R_PATH0_P20_FOLLOW_BY_PAGCUGC,
        mask: B_PATH0_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p0_s20_pagcugc_en: RegDef {
        addr: R_PATH0_S20_FOLLOW_BY_PAGCUGC,
        mask: B_PATH0_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_p20_pagcugc_en: RegDef {
        addr: R_PATH1_P20_FOLLOW_BY_PAGCUGC,
        mask: B_PATH1_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_s20_pagcugc_en: RegDef {
        addr: R_PATH1_S20_FOLLOW_BY_PAGCUGC,
        mask: B_PATH1_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
};

pub(crate) static DLE_MEM_PCIE: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size0,
        ple_size: &mac::MAC_SIZE.ple_size0,
        wde_min_qt: &mac::MAC_SIZE.wde_qt0,
        wde_max_qt: &mac::MAC_SIZE.wde_qt0,
        ple_min_qt: &mac::MAC_SIZE.ple_qt4,
        ple_max_qt: &mac::MAC_SIZE.ple_qt5,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size4,
        ple_size: &mac::MAC_SIZE.ple_size4,
        wde_min_qt: &mac::MAC_SIZE.wde_qt4,
        wde_max_qt: &mac::MAC_SIZE.wde_qt4,
        ple_min_qt: &mac::MAC_SIZE.ple_qt13,
        ple_max_qt: &mac::MAC_SIZE.ple_qt13,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_WOW,
        wde_size: &mac::MAC_SIZE.wde_size0,
        ple_size: &mac::MAC_SIZE.ple_size0,
        wde_min_qt: &mac::MAC_SIZE.wde_qt0,
        wde_max_qt: &mac::MAC_SIZE.wde_qt0,
        ple_min_qt: &mac::MAC_SIZE.ple_qt4,
        ple_max_qt: &mac::MAC_SIZE.ple_qt_52a_wow,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_INVALID,
        wde_size: &DleSize::NONE,
        ple_size: &DleSize::NONE,
        wde_min_qt: &WdeQuota::NONE,
        wde_max_qt: &WdeQuota::NONE,
        ple_min_qt: &PleQuota::NONE,
        ple_max_qt: &PleQuota::NONE,
        ..DleMem::NONE
    },
];

pub(crate) static DLE_MEM_USB: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size1,
        ple_size: &mac::MAC_SIZE.ple_size1,
        wde_min_qt: &mac::MAC_SIZE.wde_qt1,
        wde_max_qt: &mac::MAC_SIZE.wde_qt1,
        ple_min_qt: &mac::MAC_SIZE.ple_qt25,
        ple_max_qt: &mac::MAC_SIZE.ple_qt26,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size4,
        ple_size: &mac::MAC_SIZE.ple_size4,
        wde_min_qt: &mac::MAC_SIZE.wde_qt4,
        wde_max_qt: &mac::MAC_SIZE.wde_qt4,
        ple_min_qt: &mac::MAC_SIZE.ple_qt13,
        ple_max_qt: &mac::MAC_SIZE.ple_qt13,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_INVALID,
        wde_size: &DleSize::NONE,
        ple_size: &DleSize::NONE,
        wde_min_qt: &WdeQuota::NONE,
        wde_max_qt: &WdeQuota::NONE,
        ple_min_qt: &PleQuota::NONE,
        ple_max_qt: &PleQuota::NONE,
        ..DleMem::NONE
    },
];

pub(crate) static EDCCA_REGS: EdccaRegs = EdccaRegs {
    edcca_level: R_SEG0R_EDCCA_LVL,
    edcca_mask: B_EDCCA_LVL_MSK0,
    edcca_p_mask: B_EDCCA_LVL_MSK1,
    ppdu_level: R_SEG0R_EDCCA_LVL,
    ppdu_mask: B_EDCCA_LVL_MSK3,
    tx_collision_t2r_st: R_TX_COLLISION_T2R_ST,
    tx_collision_t2r_st_mask: B_TX_COLLISION_T2R_ST_M,
};

pub(crate) static H2C_REGS: [u32; 4] = [
    R_AX_H2CREG_DATA0,
    R_AX_H2CREG_DATA1,
    R_AX_H2CREG_DATA2,
    R_AX_H2CREG_DATA3,
];

pub(crate) static HFC_CHCFG_PCIE: [HfcChCfg; 13] = [
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 0,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 0,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 0,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 0,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 1,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 1,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 1,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 1,
    },
    HfcChCfg {
        min: 0x20,
        max: 0x768,
        grp: 0,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 0,
    },
    HfcChCfg {
        min: 0x20,
        max: 0x768,
        grp: 1,
    },
    HfcChCfg {
        min: 0x80,
        max: 0x768,
        grp: 1,
    },
    HfcChCfg {
        min: 0x28,
        max: 0,
        grp: 0,
    },
];

pub(crate) static HFC_CHCFG_USB: [HfcChCfg; 13] = [
    HfcChCfg {
        min: 0x16,
        max: 0x192,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x16,
        max: 0x192,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x16,
        max: 0x192,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x16,
        max: 0x192,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x16,
        max: 0x192,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x16,
        max: 0x192,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
];

pub(crate) static HFC_PARAM_INI_PCIE: [HfcParamIni; 5] = [
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_PCIE,
        pub_cfg: &HFC_PUBCFG_PCIE,
        prec_cfg: &mac::MAC_SIZE.hfc_preccfg_pcie,
        mode: 0,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        pub_cfg: &HfcPubCfg::NONE,
        prec_cfg: &mac::MAC_SIZE.hfc_preccfg_pcie,
        mode: 0,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        ..HfcParamIni::NONE
    },
];

pub(crate) static HFC_PARAM_INI_USB: [HfcParamIni; 5] = [
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_USB,
        pub_cfg: &HFC_PUBCFG_USB,
        prec_cfg: &HFC_PRECCFG_USB,
        mode: 1,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        pub_cfg: &HfcPubCfg::NONE,
        prec_cfg: &HFC_PRECCFG_USB,
        mode: 1,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        ..HfcParamIni::NONE
    },
];

pub(crate) static HFC_PRECCFG_USB: HfcPrecCfg = HfcPrecCfg {
    ch011_prec: 0xb,
    h2c_prec: 0x20,
    wp_ch07_prec: 0x4c,
    wp_ch811_prec: 0x19,
    ch011_full_cond: 1,
    h2c_full_cond: 1,
    wp_ch07_full_cond: 1,
    wp_ch811_full_cond: 1,
    ..HfcPrecCfg::NONE
};

pub(crate) static HFC_PUBCFG_PCIE: HfcPubCfg = HfcPubCfg {
    grp0: 0x768,
    grp1: 0x768,
    pub_max: 0xed0,
    wp_thrd: 0,
};

pub(crate) static HFC_PUBCFG_USB: HfcPubCfg = HfcPubCfg {
    grp0: 0x200,
    grp1: 0,
    pub_max: 0x200,
    wp_thrd: 0x68,
};

pub(crate) static IMR_INFO: ImrInfo = ImrInfo {
    wdrls_imr_set: B_AX_WDRLS_IMR_SET,
    wsec_imr_reg: R_AX_SEC_DEBUG,
    wsec_imr_set: B_AX_IMR_ERROR,
    mpdu_tx_imr_set: 0,
    mpdu_rx_imr_set: 0,
    sta_sch_imr_set: B_AX_STA_SCHEDULER_IMR_SET,
    txpktctl_imr_b0_reg: R_AX_TXPKTCTL_ERR_IMR_ISR,
    txpktctl_imr_b0_clr: B_AX_TXPKTCTL_IMR_B0_CLR,
    txpktctl_imr_b0_set: B_AX_TXPKTCTL_IMR_B0_SET,
    txpktctl_imr_b1_reg: R_AX_TXPKTCTL_ERR_IMR_ISR_B1,
    txpktctl_imr_b1_clr: B_AX_TXPKTCTL_IMR_B1_CLR,
    txpktctl_imr_b1_set: B_AX_TXPKTCTL_IMR_B1_SET,
    wde_imr_clr: B_AX_WDE_IMR_CLR,
    wde_imr_set: B_AX_WDE_IMR_SET,
    ple_imr_clr: B_AX_PLE_IMR_CLR,
    ple_imr_set: B_AX_PLE_IMR_SET,
    host_disp_imr_clr: B_AX_HOST_DISP_IMR_CLR,
    host_disp_imr_set: B_AX_HOST_DISP_IMR_SET,
    cpu_disp_imr_clr: B_AX_CPU_DISP_IMR_CLR,
    cpu_disp_imr_set: B_AX_CPU_DISP_IMR_SET,
    other_disp_imr_clr: B_AX_OTHER_DISP_IMR_CLR,
    other_disp_imr_set: 0,
    bbrpt_com_err_imr_reg: R_AX_BBRPT_COM_ERR_IMR_ISR,
    bbrpt_chinfo_err_imr_reg: R_AX_BBRPT_CHINFO_ERR_IMR_ISR,
    bbrpt_err_imr_set: 0,
    bbrpt_dfs_err_imr_reg: R_AX_BBRPT_DFS_ERR_IMR_ISR,
    ptcl_imr_clr: B_AX_PTCL_IMR_CLR,
    ptcl_imr_set: B_AX_PTCL_IMR_SET,
    cdma_imr_0_reg: R_AX_DLE_CTRL,
    cdma_imr_0_clr: B_AX_DLE_IMR_CLR,
    cdma_imr_0_set: B_AX_DLE_IMR_SET,
    cdma_imr_1_reg: 0,
    cdma_imr_1_clr: 0,
    cdma_imr_1_set: 0,
    phy_intf_imr_reg: R_AX_PHYINFO_ERR_IMR,
    phy_intf_imr_clr: 0,
    phy_intf_imr_set: 0,
    rmac_imr_reg: R_AX_RMAC_ERR_ISR,
    rmac_imr_clr: B_AX_RMAC_IMR_CLR,
    rmac_imr_set: B_AX_RMAC_IMR_SET,
    tmac_imr_reg: R_AX_TMAC_ERR_IMR_ISR,
    tmac_imr_clr: B_AX_TMAC_IMR_CLR,
    tmac_imr_set: B_AX_TMAC_IMR_SET,
};

pub(crate) static PAGE_REGS: PageRegs = PageRegs {
    hci_fc_ctrl: R_AX_HCI_FC_CTRL,
    ch_page_ctrl: R_AX_CH_PAGE_CTRL,
    ach_page_ctrl: R_AX_ACH0_PAGE_CTRL,
    ach_page_info: R_AX_ACH0_PAGE_INFO,
    pub_page_info3: R_AX_PUB_PAGE_INFO3,
    pub_page_ctrl1: R_AX_PUB_PAGE_CTRL1,
    pub_page_ctrl2: R_AX_PUB_PAGE_CTRL2,
    pub_page_info1: R_AX_PUB_PAGE_INFO1,
    pub_page_info2: R_AX_PUB_PAGE_INFO2,
    wp_page_ctrl1: R_AX_WP_PAGE_CTRL1,
    wp_page_ctrl2: R_AX_WP_PAGE_CTRL2,
    wp_page_info1: R_AX_WP_PAGE_INFO1,
};

pub(crate) static PMAC_HT20_MCS7: [Reg2Def; 69] = [
    Reg2Def {
        addr: 0x44ac,
        data: 0,
    },
    Reg2Def {
        addr: 0x44b0,
        data: 0,
    },
    Reg2Def {
        addr: 0x44b4,
        data: 0,
    },
    Reg2Def {
        addr: 0x44b8,
        data: 0,
    },
    Reg2Def {
        addr: 0x44bc,
        data: 0,
    },
    Reg2Def {
        addr: 0x44c0,
        data: 0,
    },
    Reg2Def {
        addr: 0x44c4,
        data: 0,
    },
    Reg2Def {
        addr: 0x44c8,
        data: 0,
    },
    Reg2Def {
        addr: 0x44cc,
        data: 0,
    },
    Reg2Def {
        addr: 0x44d0,
        data: 0,
    },
    Reg2Def {
        addr: 0x44d4,
        data: 0,
    },
    Reg2Def {
        addr: 0x44d8,
        data: 0,
    },
    Reg2Def {
        addr: 0x44dc,
        data: 0,
    },
    Reg2Def {
        addr: 0x44e0,
        data: 0,
    },
    Reg2Def {
        addr: 0x44e4,
        data: 0,
    },
    Reg2Def {
        addr: 0x44e8,
        data: 0,
    },
    Reg2Def {
        addr: 0x44ec,
        data: 0,
    },
    Reg2Def {
        addr: 0x44f0,
        data: 0,
    },
    Reg2Def {
        addr: 0x44f4,
        data: 0,
    },
    Reg2Def {
        addr: 0x44f8,
        data: 0,
    },
    Reg2Def {
        addr: 0x44fc,
        data: 0,
    },
    Reg2Def {
        addr: 0x4500,
        data: 0,
    },
    Reg2Def {
        addr: 0x4504,
        data: 0,
    },
    Reg2Def {
        addr: 0x4508,
        data: 0,
    },
    Reg2Def {
        addr: 0x450c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4510,
        data: 0,
    },
    Reg2Def {
        addr: 0x4514,
        data: 0,
    },
    Reg2Def {
        addr: 0x4518,
        data: 0,
    },
    Reg2Def {
        addr: 0x451c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4520,
        data: 0,
    },
    Reg2Def {
        addr: 0x4524,
        data: 0,
    },
    Reg2Def {
        addr: 0x4528,
        data: 0,
    },
    Reg2Def {
        addr: 0x452c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4530,
        data: 0x4e1f3e81,
    },
    Reg2Def {
        addr: 0x4534,
        data: 0,
    },
    Reg2Def {
        addr: 0x4538,
        data: 0x5a,
    },
    Reg2Def {
        addr: 0x453c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4540,
        data: 0,
    },
    Reg2Def {
        addr: 0x4544,
        data: 0,
    },
    Reg2Def {
        addr: 0x4548,
        data: 0,
    },
    Reg2Def {
        addr: 0x454c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4550,
        data: 0,
    },
    Reg2Def {
        addr: 0x4554,
        data: 0,
    },
    Reg2Def {
        addr: 0x4558,
        data: 0,
    },
    Reg2Def {
        addr: 0x455c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4560,
        data: 0x4060001a,
    },
    Reg2Def {
        addr: 0x4564,
        data: 0x40000000,
    },
    Reg2Def {
        addr: 0x4568,
        data: 0,
    },
    Reg2Def {
        addr: 0x456c,
        data: 0,
    },
    Reg2Def {
        addr: 0x4570,
        data: 0x4000007,
    },
    Reg2Def {
        addr: 0x4574,
        data: 0xdc87,
    },
    Reg2Def {
        addr: 0x4578,
        data: 0xbab,
    },
    Reg2Def {
        addr: 0x457c,
        data: 0x3e00000,
    },
    Reg2Def {
        addr: 0x4580,
        data: 0x48,
    },
    Reg2Def {
        addr: 0x4584,
        data: 0,
    },
    Reg2Def {
        addr: 0x4588,
        data: 0x3e8,
    },
    Reg2Def {
        addr: 0x458c,
        data: 0x30000000,
    },
    Reg2Def {
        addr: 0x4590,
        data: 0,
    },
    Reg2Def {
        addr: 0x4594,
        data: 0x10000000,
    },
    Reg2Def {
        addr: 0x4598,
        data: 1,
    },
    Reg2Def {
        addr: 0x459c,
        data: 0x30000,
    },
    Reg2Def {
        addr: 0x45a0,
        data: 0x1000000,
    },
    Reg2Def {
        addr: 0x45a4,
        data: 0x3000200,
    },
    Reg2Def {
        addr: 0x45a8,
        data: 0xc00001c0,
    },
    Reg2Def {
        addr: 0x45ac,
        data: 0x78018000,
    },
    Reg2Def {
        addr: 0x45b0,
        data: 0x80000000,
    },
    Reg2Def {
        addr: 0x45b4,
        data: 0x1c80600,
    },
    Reg2Def {
        addr: 0x45b8,
        data: 2,
    },
    Reg2Def {
        addr: 0x4594,
        data: 0x10000000,
    },
];

pub(crate) static PWROFF: [PwrCfg; 18] = [
    PwrCfg {
        addr: 0x2f0,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0xff,
        val: 0,
    },
    PwrCfg {
        addr: 0x2f1,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0xff,
        val: 0,
    },
    PwrCfg {
        addr: 6,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 2,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 3,
        val: 0,
    },
    PwrCfg {
        addr: 0x82,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 3,
        val: 0,
    },
    PwrCfg {
        addr: 0x106d,
        cv_msk: 6,
        intf_msk: 2,
        base: 0,
        cmd: 0,
        msk: 0x40,
        val: 0x40,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 2,
        val: 2,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 1,
        msk: 2,
        val: 0,
    },
    PwrCfg {
        addr: 0x91,
        cv_msk: 0xff,
        intf_msk: 4,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 0,
    },
    PwrCfg {
        addr: 0x92,
        cv_msk: 0xff,
        intf_msk: 4,
        base: 0,
        cmd: 0,
        msk: 0x10,
        val: 0x10,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 4,
        base: 0,
        cmd: 0,
        msk: 4,
        val: 4,
    },
    PwrCfg {
        addr: 7,
        cv_msk: 0xff,
        intf_msk: 2,
        base: 0,
        cmd: 0,
        msk: 0x10,
        val: 0,
    },
    PwrCfg {
        addr: 7,
        cv_msk: 0xff,
        intf_msk: 1,
        base: 0,
        cmd: 0,
        msk: 0x50,
        val: 0,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 1,
        base: 0,
        cmd: 0,
        msk: 0x18,
        val: 8,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0x7c,
        intf_msk: 2,
        base: 0,
        cmd: 0,
        msk: 0x18,
        val: 8,
    },
    PwrCfg {
        addr: 0x1086,
        cv_msk: 0xff,
        intf_msk: 1,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 0x1086,
        cv_msk: 0xff,
        intf_msk: 1,
        base: 0,
        cmd: 1,
        msk: 2,
        val: 0,
    },
    PwrCfg {
        addr: 0xffff,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 3,
        msk: 0,
        val: 0,
    },
];

pub(crate) static PWRON: [PwrCfg; 25] = [
    PwrCfg {
        addr: 0xc6,
        cv_msk: 2,
        intf_msk: 4,
        base: 0,
        cmd: 0,
        msk: 0x40,
        val: 0x40,
    },
    PwrCfg {
        addr: 0x1086,
        cv_msk: 0xff,
        intf_msk: 1,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 0,
    },
    PwrCfg {
        addr: 0x1086,
        cv_msk: 0xff,
        intf_msk: 1,
        base: 0,
        cmd: 1,
        msk: 2,
        val: 2,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0x18,
        val: 0,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0x80,
        val: 0,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 4,
        val: 0,
    },
    PwrCfg {
        addr: 6,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 1,
        msk: 2,
        val: 2,
    },
    PwrCfg {
        addr: 6,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 5,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 1,
        msk: 1,
        val: 0,
    },
    PwrCfg {
        addr: 0x106d,
        cv_msk: 6,
        intf_msk: 2,
        base: 0,
        cmd: 0,
        msk: 0x40,
        val: 0,
    },
    PwrCfg {
        addr: 0x88,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 0x88,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 0,
    },
    PwrCfg {
        addr: 0x88,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 0x88,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 0,
    },
    PwrCfg {
        addr: 0x88,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 1,
        val: 1,
    },
    PwrCfg {
        addr: 0x83,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0x40,
        val: 0,
    },
    PwrCfg {
        addr: 0x80,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0x20,
        val: 0x20,
    },
    PwrCfg {
        addr: 0x24,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0x1f,
        val: 0,
    },
    PwrCfg {
        addr: 0x2a0,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 2,
        val: 2,
    },
    PwrCfg {
        addr: 0x2a2,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0xe0,
        val: 0,
    },
    PwrCfg {
        addr: 0x71,
        cv_msk: 0xff,
        intf_msk: 4,
        base: 0,
        cmd: 0,
        msk: 0x10,
        val: 0,
    },
    PwrCfg {
        addr: 0x10,
        cv_msk: 1,
        intf_msk: 4,
        base: 0,
        cmd: 0,
        msk: 4,
        val: 4,
    },
    PwrCfg {
        addr: 0x2a0,
        cv_msk: 1,
        intf_msk: 7,
        base: 0,
        cmd: 0,
        msk: 0xc0,
        val: 0,
    },
    PwrCfg {
        addr: 0xffff,
        cv_msk: 0xff,
        intf_msk: 7,
        base: 0,
        cmd: 3,
        msk: 0,
        val: 0,
    },
];

pub(crate) static RFK_ADDCK_RESET_DEFS_A: [Reg5Def; 10] = [
    Reg5Def {
        flag: 3,
        addr: 0x12d8,
        mask: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32d8,
        mask: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x400000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32c,
        mask: 0x400000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x30c,
        mask: 0xf000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12dc,
        mask: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xf000000,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_ADDCK_RESET_DEFS_B: [Reg5Def; 8] = [
    Reg5Def {
        flag: 2,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x400000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32c,
        mask: 0x400000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x30c,
        mask: 0xf000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32dc,
        mask: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xf000000,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_ADDCK_RESTORE_DEFS_A: [Reg5Def; 5] = [
    Reg5Def {
        flag: 3,
        addr: 0x12dc,
        mask: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32c,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xf000000,
        data: 0xc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32c,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_ADDCK_RESTORE_DEFS_B: [Reg5Def; 5] = [
    Reg5Def {
        flag: 3,
        addr: 0x32dc,
        mask: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32c,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xf000000,
        data: 0xc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32c,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_ADDCK_TRIGGER_DEFS_A: [Reg5Def; 5] = [
    Reg5Def {
        flag: 2,
        addr: 0x12d8,
        mask: 0xc0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12d8,
        mask: 0x800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12d8,
        mask: 0x800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12d8,
        mask: 0x300,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_ADDCK_TRIGGER_DEFS_B: [Reg5Def; 5] = [
    Reg5Def {
        flag: 2,
        addr: 0x32d8,
        mask: 0xc0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32d8,
        mask: 0x800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32d8,
        mask: 0x800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32d8,
        mask: 0x300,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_AFE_INIT_DEFS: [Reg5Def; 8] = [
    Reg5Def {
        flag: 3,
        addr: 0x12ec,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12ec,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e00,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e00,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32ec,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32ec,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e00,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e00,
        mask: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_CHECK_ADDC_DEFS_A: [Reg5Def; 6] = [
    Reg5Def {
        flag: 3,
        addr: 0x20f4,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x20f8,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20f0,
        mask: 0xff0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20f0,
        mask: 0xf00,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x20f0,
        mask: 0xf,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20f0,
        mask: 0xc0,
        data: 2,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_CHECK_ADDC_DEFS_B: [Reg5Def; 6] = [
    Reg5Def {
        flag: 3,
        addr: 0x20f4,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x20f8,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20f0,
        mask: 0xff0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20f0,
        mask: 0xf00,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x20f0,
        mask: 0xf,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20f0,
        mask: 0xc0,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_CHECK_DADC_DEFS_F_A: [Reg5Def; 7] = [
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x30c,
        mask: 0xf000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xf000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12dc,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12e8,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x8f,
        mask: 0x2000,
        data: 1,
    },
];

pub(crate) static RFK_CHECK_DADC_DEFS_F_B: [Reg5Def; 7] = [
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x30c,
        mask: 0xf000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xf000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32dc,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32e8,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 0,
        path: 1,
        addr: 0x8f,
        mask: 0x2000,
        data: 1,
    },
];

pub(crate) static RFK_CHECK_DADC_DEFS_R_A: [Reg5Def; 4] = [
    Reg5Def {
        flag: 3,
        addr: 0x12dc,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12e8,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x8f,
        mask: 0x2000,
        data: 0,
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_CHECK_DADC_DEFS_R_B: [Reg5Def; 4] = [
    Reg5Def {
        flag: 3,
        addr: 0x32dc,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32e8,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 0,
        path: 1,
        addr: 0x8f,
        mask: 0x2000,
        data: 0,
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_DEFS_F_A: [Reg5Def; 20] = [
    Reg5Def {
        flag: 2,
        addr: 0x5e00,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e10,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e50,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e60,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x7000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x30c,
        mask: 0x10000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12e0,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12e4,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5e00,
        mask: 0x3ff0000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5e50,
        mask: 0x3ff0000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e00,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e50,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e0c,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e5c,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e0c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e5c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_DEFS_F_B: [Reg5Def; 20] = [
    Reg5Def {
        flag: 2,
        addr: 0x7e00,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e10,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e50,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e60,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x7000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x30c,
        mask: 0x10000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32c,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32e0,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32e4,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7e00,
        mask: 0x3ff0000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7e50,
        mask: 0x3ff0000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e00,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e50,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e0c,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e5c,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e0c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e5c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_DEFS_M_A: [Reg5Def; 4] = [
    Reg5Def {
        flag: 3,
        addr: 0x12e4,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e0c,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e5c,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_DEFS_M_B: [Reg5Def; 4] = [
    Reg5Def {
        flag: 3,
        addr: 0x32e4,
        mask: 0xc000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7e0c,
        mask: 8,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7e5c,
        mask: 8,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_DEFS_R_A: [Reg5Def; 5] = [
    Reg5Def {
        flag: 3,
        addr: 0x5e0c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e5c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12e0,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x7000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_DEFS_R_B: [Reg5Def; 5] = [
    Reg5Def {
        flag: 3,
        addr: 0x7e0c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e5c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32e0,
        mask: 0x10000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32a0,
        mask: 0x7000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_RELOAD_DEFS_A: [Reg5Def; 6] = [
    Reg5Def {
        flag: 2,
        addr: 0x5e00,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e50,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e10,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5e60,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e00,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5e50,
        mask: 8,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DACK_RELOAD_DEFS_B: [Reg5Def; 6] = [
    Reg5Def {
        flag: 2,
        addr: 0x7e00,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e50,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e10,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7e60,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e00,
        mask: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7e50,
        mask: 8,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_R_DEFS_A: [Reg5Def; 14] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2008,
        mask: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0xc1c,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x700,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x1f,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3e0,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12a0,
        mask: 0xff000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x700,
        mask: 0x7000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5864,
        mask: 0x20000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0xc3c,
        mask: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x20fc,
        mask: 0xffff0000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x58c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_R_DEFS_AB: [Reg5Def; 19] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x303,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2008,
        mask: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0xc1c,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x700,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x1f,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3e0,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x12a0,
        mask: 0xff000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32a0,
        mask: 0xff000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x700,
        mask: 0x7000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x5864,
        mask: 0x20000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7864,
        mask: 0x20000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0xc3c,
        mask: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x20fc,
        mask: 0xffff0000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x58c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x78c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_R_DEFS_B: [Reg5Def; 14] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x202,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2008,
        mask: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2c1c,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2700,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x1f,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3e0,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x32a0,
        mask: 0xff000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2700,
        mask: 0x7000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x7864,
        mask: 0x20000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x2c3c,
        mask: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x20fc,
        mask: 0xffff0000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x78c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_S_DEFS_AB: [Reg5Def; 32] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x303,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 0x41,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12b8,
        mask: 0x10000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x58c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x78c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2008,
        mask: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc1c,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x700,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc70,
        mask: 0x3ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc60,
        mask: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc6c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x58ac,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x78ac,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc3c,
        mask: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2344,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x4490,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x7000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x80000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32a0,
        mask: 0x80000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x700,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x6000000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x3333,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_SF_DEFS_A: [Reg5Def; 15] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 0x41,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12b8,
        mask: 0x10000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x58c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x5864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2008,
        mask: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc1c,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x700,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc70,
        mask: 0x3ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc60,
        mask: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc6c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x58ac,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc3c,
        mask: 0x200,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_SF_DEFS_B: [Reg5Def; 15] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x202,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32b8,
        mask: 0x40000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 0x41,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32b8,
        mask: 0x10000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x78c8,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x7864,
        mask: 0xc0000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2008,
        mask: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2c1c,
        mask: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2700,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc70,
        mask: 0x3ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc60,
        mask: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0xc6c,
        mask: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x78ac,
        mask: 0x8000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2c3c,
        mask: 0x200,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_SR_DEFS_A: [Reg5Def; 9] = [
    Reg5Def {
        flag: 2,
        addr: 0x4490,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x7000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x12a0,
        mask: 0x80000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x700,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x6000000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x1111,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_BB_AFE_SR_DEFS_B: [Reg5Def; 9] = [
    Reg5Def {
        flag: 2,
        addr: 0x6490,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32a0,
        mask: 0x7000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32a0,
        mask: 0x8000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x32a0,
        mask: 0x80000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x2700,
        mask: 0x1000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0x6000000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x2222,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_LBK_RXIQK_DEFS_F: [Reg5Def; 7] = [
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0xf,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 0xa001,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 0xa041,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 2,
        addr: 0x8074,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_LBK_RXIQK_DEFS_R: [Reg5Def; 9] = [
    Reg5Def {
        flag: 3,
        addr: 0x8074,
        mask: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x1f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 0x41,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x303,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x3333,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_DPK_PAS_READ_DEFS: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0x80d4,
        mask: 0xff0000,
        data: 6,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 3,
        addr: 0x80bc,
        mask: 0x4000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x80c0,
        mask: 0xff0000,
        data: 8,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_IQK_RESTORE_DEFS_DBCC_PATH0: [Reg5Def; 14] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc1c,
        mask: 4,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x1f,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3e0,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0xff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x7000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc3c,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_IQK_RESTORE_DEFS_DBCC_PATH1: [Reg5Def; 14] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x202,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2c1c,
        mask: 4,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0x8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x1f,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3e0,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0xff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0x7000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2c3c,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_IQK_RESTORE_DEFS_NONDBCC_PATH01: [Reg5Def; 20] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x303,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc1c,
        mask: 4,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x1f,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3e0,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0xff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0xff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x7000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc3c,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2320,
        mask: 1,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_IQK_SET_DEFS_DBCC_PATH0: [Reg5Def; 27] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0xc0000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc1c,
        mask: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3ff,
        data: 0x3ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc60,
        mask: 3,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc6c,
        mask: 1,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc3c,
        mask: 0x200,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2320,
        mask: 1,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x4490,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x7000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x8000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x80000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x6000000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x1111,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_IQK_SET_DEFS_DBCC_PATH1: [Reg5Def; 25] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x202,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32b8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32b8,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0xc0000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2c1c,
        mask: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3ff,
        data: 0x3ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc60,
        mask: 3,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc6c,
        mask: 1,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2c3c,
        mask: 0x200,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x6490,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x7000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x8000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x80000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0x6000000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x2222,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFK_IQK_SET_DEFS_NONDBCC_PATH01: [Reg5Def; 34] = [
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x303,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32b8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0xff000000,
        data: 0x13,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xffff0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0xc0000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0xc0000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0x1ffffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc1c,
        mask: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc70,
        mask: 0x3ff,
        data: 0x3ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc60,
        mask: 3,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc6c,
        mask: 1,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc3c,
        mask: 0x200,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2344,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x4490,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x7000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x8000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x80000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x70000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a0,
        mask: 0x80000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0x6000000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0xffff0000,
        data: 0x3333,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static RFKILL_REGS: RfkillRegs = RfkillRegs {
    pinmux: Reg3Def {
        addr: R_AX_GPIO8_15_FUNC_SEL,
        mask: B_AX_PINMUX_GPIO9_FUNC_SEL_MASK,
        data: 0xf,
    },
    mode: Reg3Def {
        addr: R_AX_GPIO_EXT_CTRL + 2,
        mask: (B_AX_GPIO_MOD_9 | B_AX_GPIO_IO_SEL_9) >> 0x10,
        data: 0,
    },
};

pub(crate) static RRSR_CFGS: RrsrCfgs = RrsrCfgs {
    ref_rate: Reg3Def {
        addr: R_AX_TRXPTCL_RRSR_CTL_0,
        mask: B_AX_WMAC_RESP_REF_RATE_SEL,
        data: 0,
    },
    rsc: Reg3Def {
        addr: R_AX_TRXPTCL_RRSR_CTL_0,
        mask: B_AX_WMAC_RESP_RSC_MASK,
        data: 2,
    },
};

pub(crate) static SCO_BARKER_THRESHOLD: [u32; 14] = [
    0x1cfea, 0x1d0e1, 0x1d1d7, 0x1d2cd, 0x1d3c3, 0x1d4b9, 0x1d5b0, 0x1d6a6, 0x1d79c, 0x1d892,
    0x1d988, 0x1da7f, 0x1db75, 0x1ddc4,
];

pub(crate) static SCO_CCK_THRESHOLD: [u32; 14] = [
    0x27de3, 0x27f35, 0x28088, 0x281da, 0x2832d, 0x2847f, 0x285d2, 0x28724, 0x28877, 0x289c9,
    0x28b1c, 0x28c6e, 0x28dc1, 0x290ed,
];

pub(crate) static TSSI_DAC_GAIN_TBL_DEFS_A: [Reg5Def; 51] = [
    Reg5Def {
        flag: 1,
        addr: 0x58b0,
        mask: 0xfff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b0,
        mask: 0x800,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a00,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a04,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a08,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a0c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a10,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a14,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a18,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a1c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a20,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a24,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a28,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a2c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a30,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a34,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a38,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a3c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a40,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a44,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a48,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a4c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a50,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a54,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a58,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a5c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a60,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a64,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a68,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a6c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a70,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a74,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a78,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a7c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a80,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a84,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a88,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a8c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a90,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a94,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a98,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a9c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aa0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aa4,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aa8,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aac,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ab0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ab4,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ab8,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5abc,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ac0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DAC_GAIN_TBL_DEFS_B: [Reg5Def; 51] = [
    Reg5Def {
        flag: 1,
        addr: 0x78b0,
        mask: 0xfff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b0,
        mask: 0x800,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a00,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a04,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a08,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a0c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a10,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a14,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a18,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a1c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a20,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a24,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a28,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a2c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a30,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a34,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a38,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a3c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a40,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a44,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a48,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a4c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a50,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a54,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a58,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a5c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a60,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a64,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a68,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a6c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a70,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a74,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a78,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a7c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a80,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a84,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a88,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a8c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a90,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a94,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a98,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7a9c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7aa0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7aa4,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7aa8,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7aac,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7ab0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7ab4,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7ab8,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7abc,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7ac0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DCK_DEFS_A: [Reg5Def; 7] = [
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0xfff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x1000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x2000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x38000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3c0000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x18000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DCK_DEFS_B: [Reg5Def; 7] = [
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0xfff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x1000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x2000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x38000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3c0000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x18000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DISABLE_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x18000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x18000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ENABLE_DEFS_A: [Reg5Def; 7] = [
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x55,
        mask: 0x80,
        data: 1,
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0xff,
        data: 0xc0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ENABLE_DEFS_AB: [Reg5Def; 6] = [
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ENABLE_DEFS_B: [Reg5Def; 7] = [
    Reg5Def {
        flag: 0,
        path: 1,
        addr: 0x55,
        mask: 0x80,
        data: 1,
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0xff,
        data: 0xc0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x18000000,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_A_2G: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x3fe0000,
        data: 0x1d0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x3fe00,
        data: 0x1e8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x1ff,
        data: 0xb,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x7fc0000,
        data: 0x88,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_A_5G_1: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x3fe0000,
        data: 0x1d7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x3fe00,
        data: 0x1fb,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x3fe00,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x7fc0000,
        data: 0x7c,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_A_5G_3: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x3fe0000,
        data: 0x1d8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x3fe00,
        data: 0x1fc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x3fe00,
        data: 6,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x7fc0000,
        data: 0x78,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_A_5G_4: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x3fe0000,
        data: 0x1e5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x3fe00,
        data: 0xa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x3fe00,
        data: 0x11,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x7fc0000,
        data: 0x75,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_B_2G: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x3fe0000,
        data: 0x1cc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x3fe00,
        data: 0x1e2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x1ff,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x7fc0000,
        data: 0x89,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_B_5G_1: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x3fe0000,
        data: 0x1d5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x3fe00,
        data: 0x1fc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x3fe00,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x7fc0000,
        data: 0x79,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_B_5G_3: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x3fe0000,
        data: 0x1dc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x3fe00,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x3fe00,
        data: 0xb,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x7fc0000,
        data: 0x76,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_PAK_DEFS_B_5G_4: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x3fe0000,
        data: 0x1f0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x3fe00,
        data: 0x16,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x3fe00,
        data: 0x1f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x7fc0000,
        data: 0x72,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_RF_GAP_TBL_DEFS_A: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x3fe0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_RF_GAP_TBL_DEFS_B: [Reg5Def; 13] = [
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x3fe0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_CAL_ORG_DEFS_A: [Reg5Def; 22] = [
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58cc,
        mask: 0x1000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58cc,
        mask: 7,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58cc,
        mask: 0x38,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58cc,
        mask: 0x1c0,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58cc,
        mask: 0xe00,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5828,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5898,
        mask: 0xff,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5830,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5898,
        mask: 0xff00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5898,
        mask: 0xff0000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5840,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5898,
        mask: 0xff000000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5848,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x589c,
        mask: 0xff,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5850,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x589c,
        mask: 0xff00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x589c,
        mask: 0xff0000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x589c,
        mask: 0xff000000,
        data: 0x40,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_CAL_ORG_DEFS_B: [Reg5Def; 22] = [
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78cc,
        mask: 0x1000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78cc,
        mask: 7,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78cc,
        mask: 0x38,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78cc,
        mask: 0x1c0,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78cc,
        mask: 0xe00,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7828,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7898,
        mask: 0xff,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7830,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7898,
        mask: 0xff00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7898,
        mask: 0xff0000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7840,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7898,
        mask: 0xff000000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7848,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x789c,
        mask: 0xff,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7850,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x789c,
        mask: 0xff00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7878,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x789c,
        mask: 0xff0000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0x7fc00000,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x789c,
        mask: 0xff000000,
        data: 0x40,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_DEFS_A: [Reg5Def; 48] = [
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x800,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xf000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x3ff,
        data: 0x280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0x7f000000,
        data: 0xa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f,
        data: 0x28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f00,
        data: 0x76,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5834,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5834,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5854,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5854,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5824,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5824,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5828,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x582c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x582c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5830,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x583c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x583c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5840,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5844,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5844,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5848,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x584c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x584c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5850,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x585c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x585c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5828,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5830,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5840,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5848,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5850,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_DEFS_B: [Reg5Def; 48] = [
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x800,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xf000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x3ff,
        data: 0x280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0x7f000000,
        data: 0xa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f,
        data: 0x28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f00,
        data: 0x76,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7858,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7834,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7834,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7854,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7854,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7858,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7824,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7824,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7828,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x782c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x782c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7830,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x783c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x783c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7840,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7844,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7844,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7848,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x784c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x784c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7850,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x785c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x785c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7828,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7830,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7840,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7848,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7850,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_DEFS: [Reg5Def; 30] = [
    Reg5Def {
        flag: 1,
        addr: 0x12a8,
        mask: 1,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a8,
        mask: 0xe,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a8,
        mask: 1,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a8,
        mask: 0xe,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12bc,
        mask: 0xf0,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12bc,
        mask: 0xf00,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12bc,
        mask: 0xf0000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12bc,
        mask: 0xf000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x120c,
        mask: 0xff,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12c0,
        mask: 0xff00000,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32bc,
        mask: 0xf0,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32bc,
        mask: 0xf00,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32bc,
        mask: 0xf0000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32bc,
        mask: 0xf000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x320c,
        mask: 0xff,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c0,
        mask: 0xff00000,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x300,
        mask: 0xff000000,
        data: 0x19,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x304,
        mask: 0xff,
        data: 0x19,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x304,
        mask: 0xff00,
        data: 0x1d,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x314,
        mask: 0xffff0000,
        data: 0x2044,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x318,
        mask: 0xffff,
        data: 0x2042,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x318,
        mask: 0xffff0000,
        data: 0x2002,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20,
        mask: 0x6000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x24,
        mask: 0x6000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x704,
        mask: 0xffff0000,
        data: 0x601e,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2704,
        mask: 0xffff0000,
        data: 0x601e,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x700,
        mask: 0xf0000000,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2700,
        mask: 0xf0000000,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x650,
        mask: 0x3c000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2650,
        mask: 0x3c000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_DEFS_2G: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x120c,
        mask: 0xff,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12c0,
        mask: 0xff00000,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c0,
        mask: 0xff00000,
        data: 0x33,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x320c,
        mask: 0xff,
        data: 0x33,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_DEFS_5G: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x120c,
        mask: 0xff,
        data: 0x44,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12c0,
        mask: 0xff00000,
        data: 0x44,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c0,
        mask: 0xff00000,
        data: 0x44,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x320c,
        mask: 0xff,
        data: 0x44,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TRACK_DEFS_A: [Reg5Def; 8] = [
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x18000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x800,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x3ff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xfff,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TRACK_DEFS_B: [Reg5Def; 8] = [
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x18000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x800,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x3ff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xfff,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TRACKING_DEFS: [Reg5Def; 8] = [
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5804,
        mask: 0xf8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0xfff00000,
        data: 0x400,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x80000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7804,
        mask: 0xf8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0xfff00000,
        data: 0x400,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXAGC_OFST_MV_AVG_DEFS_A: [Reg5Def; 5] = [
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x4000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x4000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x8000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0xf0000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXAGC_OFST_MV_AVG_DEFS_B: [Reg5Def; 5] = [
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x4000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x4000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x8000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0xf0000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_DEFS_2G: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x58d8,
        mask: 0x1ff,
        data: 0x13c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d8,
        mask: 0x1ff,
        data: 0x13c,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_DEFS_5G: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x58d8,
        mask: 0x1ff,
        data: 0x16c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d8,
        mask: 0x1ff,
        data: 0x16c,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_DEFS_A: [Reg5Def; 156] = [
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0xff,
        data: 0x7f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0xff00,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0x3f0000,
        data: 0x3f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5804,
        mask: 0xf8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0x7f,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0x7f00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0x8000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x580c,
        mask: 0xfff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0xfc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0xfe0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x6000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x38000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0xc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x1000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x2000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x38000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3c0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x1c00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x18000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0xe0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0xff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x1ff00,
        data: 0x18,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x3fe0000,
        data: 0x16,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0xfc000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x3ff,
        data: 0x280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x1e00000,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x1e00000,
        data: 0xe,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x1e000000,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x1e000000,
        data: 0xe,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xfff,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xf000,
        data: 0xf,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0x1f0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xffe00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5824,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5824,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5828,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x582c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x582c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5830,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5834,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5834,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x583c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x583c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5840,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5844,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5844,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5848,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x584c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x584c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5850,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5854,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5854,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x585c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x585c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5828,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5828,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5830,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5830,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5840,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5840,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5848,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5848,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5850,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5850,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5860,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x3ff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x3f00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5864,
        mask: 0x4000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5898,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x589c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: 0xff,
        data: 0xfd,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: 0xff00,
        data: 0xe5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: 0xff0000,
        data: 0xcd,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: 0xff000000,
        data: 0xb5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0xff,
        data: 0x16,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a4,
        mask: 0x3fe0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58ac,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0x1f,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0x20,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0x1c0,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0xf000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0xff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b4,
        mask: 0x7f000000,
        data: 0xa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f,
        data: 0x28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f00,
        data: 0x76,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7f000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0xff,
        data: 0x7f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0xff00,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0x30000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0xc0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0x300000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0xc00000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0x7000000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c0,
        mask: 0xfe0000,
        data: 0x3f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c0,
        mask: 0xff000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c4,
        mask: 0x3ffff,
        data: 0x3ffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c4,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c4,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0xffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0xf0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58cc,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d0,
        mask: 0x1fff,
        data: 0x101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d0,
        mask: 0x1e000,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d0,
        mask: 0x3fe0000,
        data: 0x100,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d0,
        mask: 0x4000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d4,
        mask: 0xff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d4,
        mask: 0x3fe00,
        data: 0xff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d4,
        mask: 0x7fc0000,
        data: 0x100,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d8,
        mask: 0x1ff,
        data: 0x16c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d8,
        mask: 0x3fe00,
        data: 0x5c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d8,
        mask: 0xc0000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d8,
        mask: 0xfff00000,
        data: 0x800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0xff,
        data: 0x7f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0xff00,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0x10000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0x3ff00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x1ff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_DEFS_B: [Reg5Def; 156] = [
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0xff,
        data: 0x7f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0xff00,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0x3f0000,
        data: 0x3f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7804,
        mask: 0xf8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0x7f,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0x7f00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0x8000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x780c,
        mask: 0xfff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0xfc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0xfe0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x6000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x38000000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0xc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x1000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x2000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x38000,
        data: 5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x3c0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x1c00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x18000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0xe0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0xff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x1ff00,
        data: 0x18,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x3fe0000,
        data: 0x16,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0xfc000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x3ff,
        data: 0x280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x1e00000,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x1e00000,
        data: 0xe,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x1e000000,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x1e000000,
        data: 0xe,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xfff,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xf000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0x1f0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xffe00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7824,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7824,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7828,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x782c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x782c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7830,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7834,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7834,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x783c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x783c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7840,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7844,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7844,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7848,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x784c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x784c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7850,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7854,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7854,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7858,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x785c,
        mask: 0x3ffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x785c,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0xfff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7828,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7828,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7830,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7830,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7840,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7840,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7848,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7848,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7850,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7850,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7858,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7858,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0x3ff000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0x7fc00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7860,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x3ff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0xffc00,
        data: 0x200,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x3f00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7864,
        mask: 0x4000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7898,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x789c,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a0,
        mask: 0xff,
        data: 0xfd,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a0,
        mask: 0xff00,
        data: 0xe5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a0,
        mask: 0xff0000,
        data: 0xcd,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a0,
        mask: 0xff000000,
        data: 0xb5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0xff,
        data: 0x16,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x1ff00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a4,
        mask: 0x3fe0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78a8,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x1ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78ac,
        mask: 0x7fc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b0,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0x1f,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0x20,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0x1c0,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0xf000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0xff0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b4,
        mask: 0x7f000000,
        data: 0xa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f,
        data: 0x28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f00,
        data: 0x76,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7f000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0xff,
        data: 0x7f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0xff00,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0x30000,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0xc0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0x300000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0xc00000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0x7000000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c0,
        mask: 0xfe0000,
        data: 0x3f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c0,
        mask: 0xff000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c4,
        mask: 0x3ffff,
        data: 0x3ffff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c4,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c4,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0xffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0xf0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78cc,
        mask: 0xffffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d0,
        mask: 0x1fff,
        data: 0x101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d0,
        mask: 0x1e000,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d0,
        mask: 0x3fe0000,
        data: 0x100,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d0,
        mask: 0x4000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d4,
        mask: 0xff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d4,
        mask: 0x3fe00,
        data: 0xff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d4,
        mask: 0x7fc0000,
        data: 0x100,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d8,
        mask: 0x1ff,
        data: 0x16c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d8,
        mask: 0x3fe00,
        data: 0x5c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d8,
        mask: 0xc0000,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d8,
        mask: 0xfff00000,
        data: 0x800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0xff,
        data: 0x7f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0xff00,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0x10000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0x3ff00000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x1ff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x3fe00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_HE_TB_DEFS_A: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: 0xffffffff,
        data: 0xfc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x7f,
        data: 0x20,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_HE_TB_DEFS_B: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x78a0,
        mask: 0xffffffff,
        data: 0xfc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x7f,
        data: 0x20,
        ..Reg5Def::NONE
    },
];

pub(crate) static XTAL_INFO: XtalInfo = XtalInfo {
    xcap_reg: R_AX_XTAL_ON_CTRL0,
    sc_xo_mask: B_AX_XTAL_SC_XO_MASK,
    sc_xi_mask: B_AX_XTAL_SC_XI_MASK,
};
