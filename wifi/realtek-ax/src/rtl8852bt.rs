// Made from `rtw8852bt_rfk.c`, `rtw8852bt_rfk_table.c`, `rtw8852b_common.c`, `rtw8852bt.c`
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

const ADC_1920M: u32 = 3;
const ADC_480M: u32 = 1;
const ADC_960M: u32 = 2;
const CARRIER_SPACING_78_125: u32 = 0x1312d;
const DAC_160M: u32 = 3;
const DAC_960M: u32 = 7;
const DPK_AGC_STEP_GAIN_ADJ: u32 = 1;
const DPK_AGC_STEP_GAIN_LOSS_IDX: u32 = 2;
const DPK_AGC_STEP_GL_GT_CRITERION: u32 = 3;
const DPK_AGC_STEP_GL_LT_CRITERION: u32 = 4;
const DPK_AGC_STEP_SET_TX_GAIN: u32 = 5;
const DPK_AGC_STEP_SYNC_DGAIN: u32 = 0;
const DPK_RXAGC: u32 = 0x15;
const DPK_TXAGC: u32 = 0x19;
const GAIN_LOSS: u32 = 0x13;
const ID_FLOK_COARSE: u32 = 1;
const ID_FLOK_FINE: u32 = 2;
const ID_FLOK_VBUFFER: u32 = 8;
const ID_NBRXK: u32 = 7;
const ID_NBTXK: u32 = 6;
const ID_RXAGC: u32 = 4;
const ID_RXK: u32 = 5;
const ID_TXAGC: u32 = 0;
const ID_TXK: u32 = 3;
const KIP_PRESET: u32 = 0x16;
const LBK_RXIQK: u32 = 6;
const MAX_TONE_NUM: u32 = 0x800;
const MDPK_IDL: u32 = 0x11;
const RFREG_MASKMODE: u32 = 0xf0000;
const RFREG_MASKRXBB: u32 = 0x3e0;
const RF_RX: u32 = 3;
const SYNC: u32 = 0x10;
const TSSI_EXTRA_GROUP_BIT: u32 = 0x80000000;
const _TSSI_DE_MASK: u32 = 0x3ff000;
const __DFIR_CFG_MASK: u32 = 0xffffffff;

/// `rtw8852bt_pwr_on_func`
pub(crate) fn pwr_on_func<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    card.on(R_AX_LDO_AON_CTRL0, B_AX_PD_REGU_L)?;
    card.off(R_AX_SYS_PW_CTRL, B_AX_AFSM_WLSUS_EN | B_AX_AFSM_PCIE_SUS_EN)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_DIS_WLBT_PDNSUSEN_SOPC)?;
    card.on(R_AX_WLLPS_CTRL, B_AX_DIS_WLBT_LPSEN_LOPC)?;
    card.off(R_AX_SYS_PW_CTRL, B_AX_APDM_HPDN)?;
    card.off(R_AX_SYS_PW_CTRL, B_AX_APFM_SWLPS)?;
    card.set(R_AX_SPS_DIG_ON_CTRL0, B_AX_OCP_L1_MASK, 7)?;
    ret = card.poll(0x3e8, 0x4e20, |card| {
        val32 = card.read(R_AX_SYS_PW_CTRL)?;
        Ok((val32 & B_AX_RDY_SYSPWR) != 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_SYS_PW_CTRL, B_AX_EN_WLON)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_APFN_ONMAC)?;
    ret = card.poll(0x3e8, 0x4e20, |card| {
        val32 = card.read(R_AX_SYS_PW_CTRL)?;
        Ok((val32 & B_AX_APFN_ONMAC) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on8(R_AX_PLATFORM_ENABLE, 1)?;
    card.off8(R_AX_PLATFORM_ENABLE, 1)?;
    card.on8(R_AX_PLATFORM_ENABLE, 1)?;
    card.off8(R_AX_PLATFORM_ENABLE, 1)?;
    card.on8(R_AX_PLATFORM_ENABLE, 1)?;
    card.off(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_CALIB_EN_V1)?;
    card.on(R_AX_SYS_ADIE_PAD_PWR_CTRL, B_AX_SYM_PADPDN_WL_PTA_1P3)?;
    ret = card.side_set(0x90, 0x40, 0x40)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_SYS_ADIE_PAD_PWR_CTRL, B_AX_SYM_PADPDN_WL_RFC_1P3)?;
    ret = card.side_set(0x90, 0x20, 0x20)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 4, 4)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 8, 8)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0, 0x10)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 1, 1)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 2, 2)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0, 0x80)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0xa1, 0, 2)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x24, 0, 0x70)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x26, 0, 0xf)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK)?;
    card.on(R_AX_SYS_ISO_CTRL, B_AX_ISO_EB2CORE)?;
    card.off(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B15)?;
    card.wait(0x3e8)?;
    card.off(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B14)?;
    card.off(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK)?;
    'func_en: {
        if !card.efuse.valid || card.efuse.power_k_valid {
            break 'func_en;
        }
        card.set(R_AX_SPS_DIG_ON_CTRL0, B_AX_VOL_L1_MASK, 9)?;
        card.set(R_AX_SPS_DIG_ON_CTRL0, B_AX_VREFPFM_L_MASK, 0xa)?;
    }
    card.on(
        R_AX_DMAC_FUNC_EN,
        ((((((((((((((B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) | B_AX_MPDU_PROC_EN)
            | B_AX_WD_RLS_EN)
            | B_AX_DLE_WDE_EN)
            | B_AX_TXPKT_CTRL_EN)
            | B_AX_STA_SCH_EN)
            | B_AX_DLE_PLE_EN)
            | B_AX_PKT_BUF_EN)
            | B_AX_DMAC_TBL_EN)
            | B_AX_PKT_IN_EN)
            | B_AX_DLE_CPUIO_EN)
            | B_AX_DISPATCHER_EN)
            | B_AX_BBRPT_EN)
            | B_AX_MAC_SEC_EN)
            | B_AX_DMACREG_GCKEN,
    )?;
    card.on(
        R_AX_CMAC_FUNC_EN,
        ((((((((B_AX_CMAC_EN | B_AX_CMAC_TXEN) | B_AX_CMAC_RXEN) | B_AX_FORCE_CMACREG_GCKEN)
            | B_AX_PHYINTF_EN)
            | B_AX_CMAC_DMA_EN)
            | B_AX_PTCLTOP_EN)
            | B_AX_SCHEDULER_EN)
            | B_AX_TMAC_EN)
            | B_AX_RMAC_EN,
    )?;
    card.set(R_AX_EECS_EESK_FUNC_SEL, B_AX_PINMUX_EESK_FUNC_SEL_MASK, 1)?;
    Ok(0)
}

/// `rtw8852bt_pwr_off_func`
pub(crate) fn pwr_off_func<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    ret = card.side_set(0x90, 0x10, 0x10)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0, 8)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0, 4)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x80, 0, 1)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x81, 0, 1)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0x80, 0x80)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0, 2)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0, 1)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_SYS_PW_CTRL, B_AX_EN_WLON)?;
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off8(R_AX_SYS_FUNC_EN, 3)?;
    card.off(R_AX_SYS_ADIE_PAD_PWR_CTRL, B_AX_SYM_PADPDN_WL_RFC_1P3)?;
    ret = card.side_set(0x90, 0, 0x20)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.off(R_AX_SYS_ADIE_PAD_PWR_CTRL, B_AX_SYM_PADPDN_WL_PTA_1P3)?;
    ret = card.side_set(0x90, 0, 0x40)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_SYS_PW_CTRL, B_AX_APFM_OFFMAC)?;
    ret = card.poll(0x3e8, 0x4e20, |card| {
        val32 = card.read(R_AX_SYS_PW_CTRL)?;
        Ok((val32 & B_AX_APFM_OFFMAC) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.write(R_AX_WLLPS_CTRL, SW_LPS_OPTION)?;
    card.on(R_AX_SYS_SWR_CTRL1, B_AX_SYM_CTRL_SPS_PWMFREQ)?;
    card.set(R_AX_SPS_DIG_ON_CTRL0, B_AX_REG_ZCDC_H_MASK, 3)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_APFM_SWLPS)?;
    Ok(0)
}

/// `rtw8852bt_bb_reset`
pub(crate) fn bb_reset<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_set(
        R_P0_TXPW_RSTB,
        B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI,
        1,
    )?;
    card.bb_on(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    card.bb_set(
        R_P1_TXPW_RSTB,
        B_P1_TXPW_RSTB_MANON | B_P1_TXPW_RSTB_TSSI,
        1,
    )?;
    card.bb_on(R_P1_TSSI_TRK, B_P1_TSSI_TRK_EN)?;
    bb_reset_all(card, phy_idx)?;
    card.bb_set(
        R_P0_TXPW_RSTB,
        B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI,
        3,
    )?;
    card.bb_off(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    card.bb_set(
        R_P1_TXPW_RSTB,
        B_P1_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI,
        3,
    )?;
    card.bb_off(R_P1_TSSI_TRK, B_P1_TSSI_TRK_EN)?;
    Ok(())
}

/// `__rtw8852bx_bb_sethw`
pub(crate) fn bb_sethw<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_off(R_P0_EN_SOUND_WO_NDP, B_P0_EN_SOUND_WO_NDP)?;
    card.bb_off(R_P1_EN_SOUND_WO_NDP, B_P1_EN_SOUND_WO_NDP)?;
    bb_macid_ctrl_init(card, RTW89_PHY_0)?;
    card.efuse_gain.offset_base[0] = card.bb_get(R_P0_RPL1, B_P0_RPL1_BIAS_MASK)? as i8;
    card.efuse_gain.rssi_base[0] = card.bb_get(R_P1_RPL1, B_P0_RPL1_BIAS_MASK)? as i8;
    Ok(())
}

/// `rtw8852bt_set_channel`
pub(crate) fn set_channel<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    mac_idx: u32,
    phy_idx: u32,
) -> Done<L> {
    set_channel_mac(card, chan, mac_idx as u8)?;
    set_channel_bb(card, chan, phy_idx)?;
    set_channel_rf(card, chan, phy_idx)?;
    Ok(())
}

/// `rtw8852bt_set_channel_help`
pub(crate) fn set_channel_help<L: Link>(
    card: &mut Card<L>,
    enter: bool,
    p: &mut ChannelHelpParams,
    chan: &Chan,
    mac_idx: u32,
    phy_idx: u32,
) -> Done<L> {
    if enter {
        card.hold_sending(0, &mut p.tx_en, RTW89_SCH_TX_SEL_ALL)?;
        mac::mac_cfg_ppdu_status(card, 0, false)?;
        tssi_cont_en_phyidx(card, false, 0, chan)?;
        adc_en(card, false)?;
        card.wait(0x28)?;
        bb_reset_en(card, chan.band_type, phy_idx, false)?;
    } else {
        mac::mac_cfg_ppdu_status(card, 0, true)?;
        adc_en(card, true)?;
        tssi_cont_en_phyidx(card, true, 0, chan)?;
        bb_reset_en(card, chan.band_type, phy_idx, true)?;
        card.go_on_sending(0, p.tx_en)?;
    }
    Ok(())
}

/// `rtw8852bt_rfk_init`
pub(crate) fn rfk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    dpk_init(card)?;
    whole_rck(card)?;
    whole_dack(card, RTW89_CHANCTX_0)?;
    whole_rx_dck(card, RTW89_PHY_0, RTW89_CHANCTX_0)?;
    Ok(())
}

/// `rtw8852bt_rfk_channel`
pub(crate) fn rfk_channel<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chanctx_idx: u32 = card.link.chanctx_idx;
    let phy_idx: u32 = card.link.phy_idx as u32;
    whole_rx_dck(card, phy_idx, chanctx_idx)?;
    whole_iqk(card, phy_idx, chanctx_idx)?;
    tssi(card, phy_idx, true, chanctx_idx)?;
    dpk(card, phy_idx, chanctx_idx)?;
    card.order_channel()?;
    Ok(())
}

/// `rtw8852bt_rfk_band_changed`
pub(crate) fn rfk_band_changed<L: Link>(card: &mut Card<L>, phy_idx: u32, chan: &Chan) -> Done<L> {
    tssi_scan(card, phy_idx, chan)?;
    Ok(())
}

/// `rtw8852bt_rfk_scan`
pub(crate) fn rfk_scan<L: Link>(card: &mut Card<L>, start: bool) -> Done<L> {
    {
        let v22 = card.link.phy_idx as u32;
        let v23 = card.link.chanctx_idx;
        wifi_scan_notify(card, start, v22, v23)?
    };
    Ok(())
}

/// `rtw8852bt_rfk_track`
pub(crate) fn rfk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    whole_dpk_track(card)?;
    Ok(())
}

/// `rtw8852bt_lck_check`
pub(crate) fn lck_check<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut tmp: u32 = 0;
    if card.rf_get(0, RR_SYNFB, RR_SYNFB_LK)? == 0 {
        card.rf_set(0, RR_MMD, RR_MMD_RST_EN, 1)?;
        card.rf_set(0, RR_MMD, RR_MMD_RST_SYN, 0)?;
        card.rf_set(0, RR_MMD, RR_MMD_RST_SYN, 1)?;
        card.rf_set(0, RR_MMD, RR_MMD_RST_EN, 0)?;
    }
    card.wait(0xa)?;
    if card.rf_get(0, RR_SYNFB, RR_SYNFB_LK)? == 0 {
        card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 1)?;
        tmp = card.rf_get(0, RR_CFGCH, RFREG_MASK)?;
        set_s0_arfc18(card, tmp)?;
        card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 0)?;
    }
    if card.rf_get(0, RR_SYNFB, RR_SYNFB_LK)? == 0 {
        tmp = card.rf_get(0, RR_POW, RFREG_MASK)?;
        card.rf_set(0, RR_POW, RFREG_MASK, tmp)?;
        tmp = card.rf_get(0, RR_SX, RFREG_MASK)?;
        card.rf_set(0, RR_SX, RFREG_MASK, tmp)?;
        card.rf_set(0, RR_SYNLUT, RR_SYNLUT_MOD, 1)?;
        card.rf_set(0, RR_POW, RR_POW_SYN, 0)?;
        card.rf_set(0, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(0, RR_SYNLUT, RR_SYNLUT_MOD, 0)?;
        card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 1)?;
        tmp = card.rf_get(0, RR_CFGCH, RFREG_MASK)?;
        set_s0_arfc18(card, tmp)?;
        card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 0)?;
    }
    Ok(())
}

/// `__rtw8852bx_power_trim`
pub(crate) fn power_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    thermal_trim(card)?;
    pa_bias_trim(card)?;
    Ok(())
}

/// `__rtw8852bx_set_txpwr`
pub(crate) fn set_txpwr<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    card.power_by_rate()?;
    card.power_offsets()?;
    set_tx_shape(card, chan, phy_idx)?;
    card.power_limits()?;
    card.power_limits_by_part()?;
    set_txpwr_diff(card, chan, phy_idx)?;
    Ok(())
}

/// `__rtw8852bx_set_txpwr_ctrl`
pub(crate) fn set_txpwr_ctrl<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    set_txpwr_ref(card, phy_idx, 0)?;
    Ok(())
}

/// `__rtw8852bx_init_txpwr_unit`
pub(crate) fn init_txpwr_unit<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = card.power_write(phy_idx as u8, R_AX_PWR_UL_CTRL2, 0x7763333)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.power_write(phy_idx as u8, R_AX_PWR_COEXT_CTRL, 0x1ebf000)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.power_write(phy_idx as u8, R_AX_PWR_UL_CTRL0, 0x2f8ff)?;
    if ret != 0 {
        return Ok(ret);
    }
    set_txpwr_ul_tb_offset(
        card,
        0,
        if phy_idx == RTW89_PHY_1 {
            RTW89_MAC_1
        } else {
            RTW89_MAC_0
        },
    )?;
    Ok(0)
}

/// `__rtw8852bx_get_thermal`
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

/// `__rtw8852bx_bb_cfg_txrx_path`
pub(crate) fn bb_cfg_txrx_path<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chan = card.channel;
    let rx_path: u32 = if card.hal.antenna_rx != 0 {
        card.hal.antenna_rx
    } else {
        RF_AB
    };
    let mut rx_nss: u8 = card.hal.rx_nss;
    if rx_path != RF_AB {
        rx_nss = 1;
    }
    bb_ctrl_rx_path(card, rx_path, &chan)?;
    bb_ctrl_rf_mode_rx_path(card, rx_path)?;
    if rx_nss == 1 {
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
    } else {
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 1)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 1)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 1)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 1)?;
    }
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    Ok(())
}

/// `__rtw8852bx_mac_enable_bb_rf`
pub(crate) fn mac_enable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    card.on8(R_AX_SYS_FUNC_EN, 3)?;
    card.set(R_AX_SPS_DIG_ON_CTRL0, B_AX_REG_ZCDC_H_MASK, 1)?;
    card.on(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.on(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    val32 = card.read(R_AX_AFE_OFF_CTRL1)?;
    val32 = (val32 & !B_AX_S0_LDO_VSEL_F_MASK) | 0x200000;
    val32 = (val32 & !B_AX_S1_LDO_VSEL_F_MASK) | 0x1000000;
    card.write(R_AX_AFE_OFF_CTRL1, val32)?;
    ret = card.side_set(0x80, 0xc7, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x81, 0xc7, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.write8(R_AX_PHYREG_SET, 0xe)?;
    Ok(0)
}

/// `__rtw8852bx_mac_disable_bb_rf`
pub(crate) fn mac_disable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut wl_rfc_s0: u8 = 0;
    let mut wl_rfc_s1: u8 = 0;
    let mut ret: i32 = 0;
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off8(R_AX_SYS_FUNC_EN, 3)?;
    ret = card.side_get(0x80, &mut wl_rfc_s0)?;
    if ret != 0 {
        return Ok(ret);
    }
    wl_rfc_s0 &= 0xf8;
    ret = card.side_set(0x80, wl_rfc_s0, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_get(0x81, &mut wl_rfc_s1)?;
    if ret != 0 {
        return Ok(ret);
    }
    wl_rfc_s1 &= 0xf8;
    ret = card.side_set(0x81, wl_rfc_s1, 0xff)?;
    Ok(ret)
}

/// `__rtw8852bx_btc_init_cfg`
pub(crate) fn btc_init_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let mut coex_params: MacAxCoex = MacAxCoex {
        pta_mode: 0,
        direction: 0,
    };
    mac::mac_coex_init(card, &coex_params)?;
    btc_set_wl_pri(card, 1, true)?;
    btc_set_wl_pri(card, 2, true)?;
    card.rf_set(0, RR_WLSEL, RFREG_MASK, 0)?;
    card.rf_set(1, RR_WLSEL, RFREG_MASK, 0)?;
    if card.btc.ant_type == 0 {
        set_trx_mask(card, 0, 0, 0x5ff)?;
        set_trx_mask(card, 1, 0, 0x5ff)?;
        set_trx_mask(card, 0, 2, 0x5ff)?;
        set_trx_mask(card, 1, 2, 0x55f)?;
    } else {
        set_trx_mask(card, 0, 0, 0x5df)?;
        set_trx_mask(card, 1, 0, 0x5df)?;
        set_trx_mask(card, 0, 2, 0x5ff)?;
        set_trx_mask(card, 1, 2, 0x5ff)?;
    }
    set_trx_mask(card, 0, 3, 0x5df)?;
    set_trx_mask(card, 1, 3, 0x5df)?;
    card.write(R_BTC_BREAK_TABLE, BTC_BREAK_PARAM)?;
    card.on(R_AX_CSR_MODE, B_AX_BT_CNT_RST | B_AX_STATIS_BT_EN)?;
    Ok(())
}

/// `rtw8852bt_btc_set_rfe`
pub(crate) fn btc_set_rfe<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.btc.mdinfo.rfe_type = card.efuse.rfe_type;
    card.btc.mdinfo.kt_ver = card.hal.cv;
    card.btc.mdinfo.kt_ver_adie = card.hal.acv;
    card.btc.mdinfo.bt_solo = 0;
    card.btc.mdinfo.bt0_pos = 1;
    card.btc.mdinfo.bt0_sw_type = 0;
    card.btc.mdinfo.wa_type = 0;
    card.btc.mdinfo.ant.kind = 0;
    card.btc.mdinfo.ant.num = 2;
    card.btc.mdinfo.ant.isolation = 0xa;
    card.btc.mdinfo.ant.diversity = 0;
    card.btc.mdinfo.ant.single_pos = 0;
    card.btc.mdinfo.ant.btg_pos = 1;
    card.btc.dm.ant_xmap = [[0; 3]; 2];
    card.btc.dm.ant_xmap[1][0] = 1;
    if card.btc.mdinfo.rfe_type == 0 {
        card.btc.dm.error.map.rfe_type0 = 1;
        return Ok(());
    }
    card.btc.mdinfo.ant.num = (if (card.btc.mdinfo.rfe_type as u32 % 2) != 0 {
        2
    } else {
        3
    }) as u8;
    card.btc.mdinfo.ant.stream_cnt = 2;
    card.btc.mdinfo.wa_type |= 0x10;
    if card.btc.mdinfo.ant.num == 2 {
        card.btc.mdinfo.ant.kind = 0;
        card.btc.mdinfo.bt0_pos = 1;
        card.btc.mdinfo.wa_type |= 8;
    } else {
        card.btc.mdinfo.ant.kind = 1;
        card.btc.mdinfo.bt0_pos = 0;
        card.btc.dm.ant_xmap[1][0] = 0;
    }
    Ok(())
}

/// `__rtw8852bx_ctrl_btg_bt_rx`
pub(crate) fn ctrl_btg_bt_rx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u32) -> Done<L> {
    if en {
        card.bb_set(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 1)?;
        card.bb_set(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 0)?;
        card.bb_set(R_PATH1_G_LNA6_OP1DB_V1, B_PATH1_G_LNA6_OP1DB_V1, 0x20)?;
        card.bb_set(
            R_PATH1_G_TIA0_LNA6_OP1DB_V1,
            B_PATH1_G_TIA0_LNA6_OP1DB_V1,
            0x30,
        )?;
        card.bb_set(R_PATH1_BT_SHARE_V1, B_PATH1_BT_SHARE_V1, 1)?;
        card.bb_set(R_PATH1_BTG_PATH_V1, B_PATH1_BTG_PATH_V1, 1)?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0)?;
        card.bb_set(R_CHBW_MOD_V1, B_BT_SHARE, 1)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_BT_SEG0, 2)?;
        card.bb_set(R_BT_DYN_DC_EST_EN_V1, B_BT_DYN_DC_EST_EN_MSK, 1)?;
        card.bb_set(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 1)?;
    } else {
        card.bb_set(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 0)?;
        card.bb_set(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 0)?;
        card.bb_set(R_PATH1_G_LNA6_OP1DB_V1, B_PATH1_G_LNA6_OP1DB_V1, 0x1a)?;
        card.bb_set(
            R_PATH1_G_TIA0_LNA6_OP1DB_V1,
            B_PATH1_G_TIA0_LNA6_OP1DB_V1,
            0x2a,
        )?;
        card.bb_set(R_PATH1_BT_SHARE_V1, B_PATH1_BT_SHARE_V1, 0)?;
        card.bb_set(R_PATH1_BTG_PATH_V1, B_PATH1_BTG_PATH_V1, 0)?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0xc)?;
        card.bb_set(R_CHBW_MOD_V1, B_BT_SHARE, 0)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_BT_SEG0, 0)?;
        card.bb_set(R_BT_DYN_DC_EST_EN_V1, B_BT_DYN_DC_EST_EN_MSK, 1)?;
        card.bb_set(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0)?;
    }
    Ok(())
}

/// `__rtw8852bx_bb_reset_all`
pub(crate) fn bb_reset_all<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 7)?;
    card.bb_set(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 7)?;
    card.wait(1)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0)?;
    card.bb_set(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 0)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    Ok(())
}

/// `rtw8852bx_bb_macid_ctrl_init`
pub(crate) fn bb_macid_ctrl_init<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    addr = R_AX_PWR_MACID_LMT_TABLE0;
    while addr <= R_AX_PWR_MACID_LMT_TABLE127 {
        card.power_write(phy_idx as u8, addr, 0)?;
        addr = addr.wrapping_add(4);
    }
    Ok(())
}

/// `__rtw8852bx_set_channel_bb`
pub(crate) fn set_channel_bb<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let cck_en: bool = chan.channel <= 0xe;
    let pri_ch_idx: u8 = chan.pri_ch_idx as u8;
    let band: u8 = chan.band_type as u8;
    let mut chan_idx: u8 = 0;
    if cck_en {
        ctrl_sco_cck(card, chan.primary_channel)?;
    }
    whole_ctrl_ch(card, chan, phy_idx)?;
    whole_ctrl_bw(card, pri_ch_idx, chan.band_width as u8, phy_idx)?;
    ctrl_cck_en(card, cck_en)?;
    set_csi_tone_idx(card, chan, phy_idx)?;
    chan_idx = phy::encode_chan_idx(card, chan.primary_channel, band)?;
    card.bb_set(R_MAC_PIN_SEL, B_CH_IDX_SEG0, chan_idx as u32)?;
    mask_5m(card, chan, phy_idx)?;
    bb_set_pop(card)?;
    bb_reset_all(card, phy_idx)?;
    Ok(())
}

/// `__rtw8852bx_set_channel_mac`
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
        card.off8(chk_rate, 0x10)?;
        card.on8(chk_rate, 3)?;
    } else {
        card.on8(chk_rate, 0x10)?;
        card.off8(chk_rate, 3)?;
    }
    Ok(())
}

/// `rtw8852bt_set_channel_rf`
pub(crate) fn set_channel_rf<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    ctrl_bw_ch(card, phy_idx, chan.channel, chan.band_type, chan.band_width)?;
    Ok(())
}

/// `rtw8852bt_adc_en`
pub(crate) fn adc_en<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0xf)?;
    }
    Ok(())
}

/// `rtw8852bt_bb_reset_en`
pub(crate) fn bb_reset_en<L: Link>(
    card: &mut Card<L>,
    band: u32,
    phy_idx: u32,
    en: bool,
) -> Done<L> {
    if en {
        card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0)?;
        card.bb_set(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 0)?;
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
        if band == RTW89_BAND_2G {
            card.bb_set(R_RXCCA, B_RXCCA_DIS, 0)?;
        }
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 0)?;
    } else {
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 1)?;
        card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 7)?;
        card.bb_set(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 7)?;
        card.wait(1)?;
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    }
    Ok(())
}

/// `rtw8852bt_tssi_cont_en_phyidx`
pub(crate) fn tssi_cont_en_phyidx<L: Link>(
    card: &mut Card<L>,
    en: bool,
    phy_idx: u8,
    chan: &Chan,
) -> Done<L> {
    tssi_cont_en(card, en, RF_PATH_A)?;
    tssi_cont_en(card, en, RF_PATH_B)?;
    tssi_scan(card, phy_idx as u32, chan)?;
    Ok(())
}

/// `rtw8852bt_dack`
pub(crate) fn whole_dack<L: Link>(card: &mut Card<L>, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    dac_cal(card, false)?;
    Ok(())
}

/// `rtw8852bt_dpk_init`
pub(crate) fn dpk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    for path in 0..2 {
        card.dpk.cur_idx[path as usize] = 0;
        card.dpk.max_dpk_txagc[path as usize] = 0x3f;
    }
    card.dpk.is_dpk_enable = true;
    card.dpk.is_dpk_reload_en = false;
    set_dpd_backoff(card, RTW89_PHY_0)?;
    Ok(())
}

/// `rtw8852bt_rck`
pub(crate) fn whole_rck<L: Link>(card: &mut Card<L>) -> Done<L> {
    for path in 0..2 {
        rck(card, path as u32)?;
    }
    Ok(())
}

/// `rtw8852bt_rx_dck`
pub(crate) fn whole_rx_dck<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    let mut tx_en: u32 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v24 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v24)?
    };
    rx_dck(card, phy_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852bt_dpk`
pub(crate) fn dpk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    if dpk_bypass_check(card, phy_idx, chanctx_idx)? {
        dpk_force_bypass(card, phy_idx)?;
    } else {
        dpk_cal_select(card, phy_idx, 3, chanctx_idx)?;
    }
    Ok(())
}

/// `rtw8852bt_iqk`
pub(crate) fn whole_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    let mut tx_en: u32 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v25 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v25)?
    };
    iqk_init(card)?;
    iqk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852bt_tssi`
pub(crate) fn tssi<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    hwtx_en: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let chan = card.channel;
    let mut reg: [u32; 2] = [R_DPD_CH0A, R_DPD_CH0B];
    let phy_map: u8 = 0;
    let mut reg_backup: [u32; 2] = [0; 2];
    let mut tx_en: u32 = 0;
    tssi_backup_bb_registers(card, phy, &reg, &mut reg_backup, 2)?;
    tssi_dpk_off(card, phy)?;
    tssi_disable(card, phy)?;
    for i in 0..2 {
        tssi_rf_setting(card, phy, i as u32, &chan)?;
        tssi_set_sys(card, phy, i as u32, &chan)?;
        tssi_ini_txpwr_ctrl_bb(card, phy, i as u32)?;
        tssi_ini_txpwr_ctrl_bb_he_tb(card, phy, i as u32)?;
        tssi_set_dck(card, phy, i as u32)?;
        tssi_set_tmeter(card, phy, i as u32, &chan)?;
        tssi_set_dac_gain(card, phy, i as u32)?;
        tssi_slope_cal_org(card, phy, i as u32, &chan)?;
        tssi_alignment_default(card, phy, i as u32, true, &chan)?;
        tssi_set_tssi_slope(card, phy, i as u32)?;
        card.hold_sending(phy as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
        tmac_tx_pause(card, phy, true)?;
        if hwtx_en {
            tssi_alimentk(card, phy, i as u32, &chan)?;
        }
        tmac_tx_pause(card, phy, false)?;
        card.go_on_sending(phy as u8, tx_en)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, &chan)?;
    tssi_reload_bb_registers(card, phy, &reg, &reg_backup, 2)?;
    Ok(())
}

/// `rtw8852bt_tssi_scan`
pub(crate) fn tssi_scan<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let channel: u8 = chan.channel;
    let mut band: u8 = 0;
    if channel >= 1 && channel <= 0xe {
        band = 0;
    } else if channel >= 0x24 && channel <= 0x40 {
        band = 1;
    } else if channel >= 0x64 && channel <= 0x90 {
        band = 2;
    } else if channel >= 0x95 && channel <= 0xb1 {
        band = 3;
    } else {
        band = 0;
    }
    tssi_disable(card, phy)?;
    for i in 0..2 {
        tssi_rf_setting(card, phy, i, chan)?;
        tssi_set_sys(card, phy, i, chan)?;
        tssi_set_tmeter(card, phy, i, chan)?;
        if card.tssi.alignment_done[i as usize][band as usize] {
            tssi_alimentk_done(card, phy, i, chan)?;
        } else {
            tssi_alignment_default(card, phy, i, true, chan)?;
        }
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, chan)?;
    Ok(())
}

/// `rtw8852bt_wifi_scan_notify`
pub(crate) fn wifi_scan_notify<L: Link>(
    card: &mut Card<L>,
    scan_start: bool,
    phy_idx: u32,
    chanctx_idx: u32,
) -> Done<L> {
    if scan_start {
        tssi_default_txagc(card, phy_idx, true, chanctx_idx)?;
    } else {
        tssi_default_txagc(card, phy_idx, false, chanctx_idx)?;
    }
    Ok(())
}

/// `rtw8852bt_dpk_track`
pub(crate) fn whole_dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    dpk_track(card)?;
    Ok(())
}

/// `_set_s0_arfc18`
pub(crate) fn set_s0_arfc18<L: Link>(card: &mut Card<L>, val: u32) -> Done<L, bool> {
    let mut tmp: u32 = 0;
    let mut ret: i32 = 0;
    card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 1)?;
    card.rf_set(0, RR_CFGCH, RFREG_MASK, val)?;
    ret = card.poll(1, 0x3e8, |card| {
        tmp = card.rf_get(0, RR_LPF, RR_LPF_BUSY)?;
        Ok(tmp == 0)
    })?;
    card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 0)?;
    Ok(ret != 0)
}

/// `rtw8852bx_pa_bias_trim`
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

/// `rtw8852bx_thermal_trim`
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

/// `rtw8852bx_set_tx_shape`
pub(crate) fn set_tx_shape<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let band: u8 = chan.band_type as u8;
    let tx_shape_cck: u8 = card.tx_shape(band, 0);
    let tx_shape_ofdm: u8 = card.tx_shape(band, 1);
    if band == 0 {
        bb_set_tx_shape_dfir(card, chan, tx_shape_cck, phy_idx)?;
    }
    card.bb_set(R_DCFO_OPT, B_TXSHAPE_TRIANGULAR_CFG, tx_shape_ofdm as u32)?;
    Ok(())
}

/// `rtw8852bx_set_txpwr_diff`
pub(crate) fn set_txpwr_diff<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut pwr_ofst: i16 = 0;
    pwr_ofst = 0;
    set_txpwr_ref(card, phy_idx, pwr_ofst)?;
    Ok(())
}

/// `rtw8852bx_set_txpwr_ref`
pub(crate) fn set_txpwr_ref<L: Link>(card: &mut Card<L>, phy_idx: u32, pwr_ofst: i16) -> Done<L> {
    let mut addr: [u32; 2] = [0x5800, 0x7800];
    let mask: u32 = (B_DPD_TSSI_CW | B_DPD_PWR_CW) | B_DPD_REF;
    let mut ofst_dec: [u16; 2] = [0; 2];
    let ofst_ofdm: u8 = 4;
    let ofst_cck: u8 = 8;
    let ref_ofdm: i16 = 0;
    let ref_cck: i16 = 0;
    let mut val: u32 = 0;
    card.power_set(phy_idx as u8, R_AX_PWR_RATE_CTRL, B_AX_PWR_REF, 0)?;
    ofst_dec[0] = (if pwr_ofst > 0 {
        0
    } else {
        (pwr_ofst as i32).wrapping_abs()
    }) as u16;
    ofst_dec[1] = (if pwr_ofst > 0 { pwr_ofst } else { 0 }) as u16;
    for i in 0..2 {
        val = bb_cal_txpwr_ref(card, phy_idx, ref_ofdm, ofst_dec[i as usize])?;
        card.bb_set(addr[i as usize].wrapping_add(ofst_ofdm as u32), mask, val)?;
    }
    for i in 0..2 {
        val = bb_cal_txpwr_ref(card, phy_idx, ref_cck, ofst_dec[i as usize])?;
        card.bb_set(addr[i as usize].wrapping_add(ofst_cck as u32), mask, val)?;
    }
    Ok(())
}

/// `__rtw8852bx_set_txpwr_ul_tb_offset`
pub(crate) fn set_txpwr_ul_tb_offset<L: Link>(
    card: &mut Card<L>,
    mut pw_ofst: i8,
    mac_idx: u32,
) -> Done<L> {
    let mut reg: u32 = 0;
    if pw_ofst < -16 || pw_ofst > 0xf {
        return Ok(());
    }
    reg = R_AX_PWR_UL_TB_CTRL;
    card.on(reg, B_AX_PWR_UL_TB_CTRL_EN)?;
    reg = R_AX_PWR_UL_TB_1T;
    card.set(reg, B_AX_PWR_UL_TB_1T_MASK, pw_ofst as u32)?;
    pw_ofst = ((pw_ofst as i32 - 3) as i8).max(-16);
    reg = R_AX_PWR_UL_TB_2T;
    card.set(reg, B_AX_PWR_UL_TB_2T_MASK, pw_ofst as u32)?;
    Ok(())
}

/// `__rtw8852bx_bb_ctrl_rx_path`
pub(crate) fn bb_ctrl_rx_path<L: Link>(card: &mut Card<L>, rx_path: u32, chan: &Chan) -> Done<L> {
    let mut rst_mask0: u32 = 0;
    let mut rst_mask1: u32 = 0;
    if rx_path == RF_A {
        card.bb_set(R_CHBW_MOD_V1, B_ANT_RX_SEG0, 1)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG0, 1)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG1, 1)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_USER_MAX, 4)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
    } else if rx_path == RF_B {
        card.bb_set(R_CHBW_MOD_V1, B_ANT_RX_SEG0, 2)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG0, 2)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG1, 2)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_USER_MAX, 4)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
    } else if rx_path == RF_AB {
        card.bb_set(R_CHBW_MOD_V1, B_ANT_RX_SEG0, 3)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG0, 3)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG1, 3)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 1)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 1)?;
        card.bb_set(R_RXHE, B_RXHE_USER_MAX, 4)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 1)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 1)?;
    }
    set_gain_offset(card, chan.subband_type, RTW89_PHY_0)?;
    if chan.band_type == RTW89_BAND_2G && (rx_path == RF_B || rx_path == RF_AB) {
        ctrl_btg_bt_rx(card, true, RTW89_PHY_0)?;
    } else {
        ctrl_btg_bt_rx(card, false, RTW89_PHY_0)?;
    }
    rst_mask0 = B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI;
    rst_mask1 = B_P1_TXPW_RSTB_MANON | B_P1_TXPW_RSTB_TSSI;
    if rx_path == RF_A {
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 1)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 3)?;
    } else {
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 1)?;
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 3)?;
    }
    Ok(())
}

/// `rtw8852bx_bb_ctrl_rf_mode_rx_path`
pub(crate) fn bb_ctrl_rf_mode_rx_path<L: Link>(card: &mut Card<L>, rx_path: u32) -> Done<L> {
    if rx_path == RF_A {
        card.bb_set(R_P0_RFMODE, B_P0_RFMODE_ORI_TXRX_FTM_TX, 0x1233312)?;
        card.bb_set(R_P0_RFMODE_FTM_RX, B_P0_RFMODE_FTM_RX, 0x333)?;
        card.bb_set(R_P1_RFMODE, B_P1_RFMODE_ORI_TXRX_FTM_TX, 0x1111111)?;
        card.bb_set(R_P1_RFMODE_FTM_RX, B_P1_RFMODE_FTM_RX, 0x111)?;
    } else if rx_path == RF_B {
        card.bb_set(R_P0_RFMODE, B_P0_RFMODE_ORI_TXRX_FTM_TX, 0x1111111)?;
        card.bb_set(R_P0_RFMODE_FTM_RX, B_P0_RFMODE_FTM_RX, 0x111)?;
        card.bb_set(R_P1_RFMODE, B_P1_RFMODE_ORI_TXRX_FTM_TX, 0x1233312)?;
        card.bb_set(R_P1_RFMODE_FTM_RX, B_P1_RFMODE_FTM_RX, 0x333)?;
    } else if rx_path == RF_AB {
        card.bb_set(R_P0_RFMODE, B_P0_RFMODE_ORI_TXRX_FTM_TX, 0x1233312)?;
        card.bb_set(R_P0_RFMODE_FTM_RX, B_P0_RFMODE_FTM_RX, 0x333)?;
        card.bb_set(R_P1_RFMODE, B_P1_RFMODE_ORI_TXRX_FTM_TX, 0x1233312)?;
        card.bb_set(R_P1_RFMODE_FTM_RX, B_P1_RFMODE_FTM_RX, 0x333)?;
    }
    Ok(())
}

/// `__rtw8852bx_btc_set_wl_pri`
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
        BTC_PRI_MASK_RX_CCK => {
            reg = R_BTC_BT_COEX_MSK_TABLE;
            bitmap = B_BTC_PRI_MASK_RXCCK_V1;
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

/// `rtw8852bx_set_trx_mask`
pub(crate) fn set_trx_mask<L: Link>(card: &mut Card<L>, path: u8, group: u8, val: u32) -> Done<L> {
    card.rf_set(path, RR_LUTWE, RFREG_MASK, 0x20000)?;
    card.rf_set(path, RR_LUTWA, RFREG_MASK, group as u32)?;
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, val)?;
    card.rf_set(path, RR_LUTWE, RFREG_MASK, 0)?;
    Ok(())
}

/// `rtw8852bt_set_csi_tone_idx`
pub(crate) fn set_csi_tone_idx<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut freq_diff: i32 = 0;
    let mut csi_idx: i32 = 0;
    let mut csi_tone_idx: i32 = 0;
    let mut spur_freq: u32 = 0;
    spur_freq = self::spur_freq(card, chan)?;
    if spur_freq == 0 {
        card.bb_set(R_SEG0CSI_EN_V1, B_SEG0CSI_EN, 0)?;
        return Ok(());
    }
    freq_diff = spur_freq.wrapping_sub(chan.freq).wrapping_mul(0xf4240) as i32;
    csi_idx = phy::s32_div_u32_round_closest(freq_diff, CARRIER_SPACING_78_125);
    phy::s32_div_u32_round_down(csi_idx, MAX_TONE_NUM, &mut csi_tone_idx);
    card.bb_set(R_SEG0CSI_V1, B_SEG0CSI_IDX, csi_tone_idx as u32)?;
    card.bb_set(R_SEG0CSI_EN_V1, B_SEG0CSI_EN, 1)?;
    Ok(())
}

/// `rtw8852bx_5m_mask`
pub(crate) fn mask_5m<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let pri_ch: u8 = chan.pri_ch_idx as u8;
    let mut mask_5m_low: bool = false;
    let mut mask_5m_en: bool = false;
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_40 => {
            mask_5m_en = true;
            mask_5m_low = pri_ch == 2;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            mask_5m_en = pri_ch == 3 || pri_ch == 4;
            mask_5m_low = pri_ch == 4;
        }
        _ => {
            mask_5m_en = false;
        }
    }
    if !mask_5m_en {
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_EN, 0)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_EN, 0)?;
        card.bb_set(R_ASSIGN_SBD_OPT_V1, B_ASSIGN_SBD_OPT_EN_V1, 0)?;
        return Ok(());
    }
    if mask_5m_low {
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_TH, 4)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_EN, 1)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB2, 0)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB0, 1)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_TH, 4)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_EN, 1)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_SB2, 0)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_SB0, 1)?;
    } else {
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_TH, 4)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_EN, 1)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB2, 1)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB0, 0)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_TH, 4)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_EN, 1)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_SB2, 1)?;
        card.bb_set(R_PATH1_5MDET_V1, B_PATH1_5MDET_SB0, 0)?;
    }
    card.bb_set(R_ASSIGN_SBD_OPT_V1, B_ASSIGN_SBD_OPT_EN_V1, 1)?;
    Ok(())
}

/// `rtw8852bx_bb_set_pop`
pub(crate) fn bb_set_pop<L: Link>(card: &mut Card<L>) -> Done<L> {
    Ok(())
}

/// `rtw8852bx_ctrl_bw`
pub(crate) fn whole_ctrl_bw<L: Link>(
    card: &mut Card<L>,
    pri_ch: u8,
    bw: u8,
    phy_idx: u32,
) -> Done<L> {
    let mut rx_path_0: u32 = 0;
    rx_path_0 = card.bb_get(R_CHBW_MOD_V1, B_ANT_RX_SEG0)?;
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 1)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, 0)?;
            card.bb_set(R_P0_RFMODE_ORI_RX, B_P0_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_P1_RFMODE_ORI_RX, B_P1_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_NRBW_EN_V1, 0)?;
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_NRBW_EN_V1, 0)?;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 2)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, 0)?;
            card.bb_set(R_P0_RFMODE_ORI_RX, B_P0_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_P1_RFMODE_ORI_RX, B_P1_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_NRBW_EN_V1, 0)?;
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_NRBW_EN_V1, 0)?;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, 0)?;
            card.bb_set(R_P0_RFMODE_ORI_RX, B_P0_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_P1_RFMODE_ORI_RX, B_P1_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_NRBW_EN_V1, 1)?;
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_NRBW_EN_V1, 1)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 1)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, pri_ch as u32)?;
            card.bb_set(R_P0_RFMODE_ORI_RX, B_P0_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_P1_RFMODE_ORI_RX, B_P1_RFMODE_ORI_RX_ALL, 0x333)?;
            if pri_ch == 1 {
                card.bb_set(R_RXSC, B_RXSC_EN, 1)?;
            } else {
                card.bb_set(R_RXSC, B_RXSC_EN, 0)?;
            }
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 2)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, pri_ch as u32)?;
            card.bb_set(R_P0_RFMODE_ORI_RX, B_P0_RFMODE_ORI_RX_ALL, 0x333)?;
            card.bb_set(R_P1_RFMODE_ORI_RX, B_P1_RFMODE_ORI_RX_ALL, 0x333)?;
        }
        _ => {}
    }
    adc_cfg(card, bw, 0)?;
    adc_cfg(card, bw, 1)?;
    if rx_path_0 == 1 {
        card.bb_set(R_P1_RFMODE_ORI_RX, B_P1_RFMODE_ORI_RX_ALL, 0x111)?;
    } else if rx_path_0 == 2 {
        card.bb_set(R_P0_RFMODE_ORI_RX, B_P0_RFMODE_ORI_RX_ALL, 0x111)?;
    }
    Ok(())
}

/// `rtw8852bx_ctrl_cck_en`
pub(crate) fn ctrl_cck_en<L: Link>(card: &mut Card<L>, cck_en: bool) -> Done<L> {
    if cck_en {
        card.bb_set(R_UPD_CLK_ADC, B_ENABLE_CCK, 1)?;
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 0)?;
    } else {
        card.bb_set(R_UPD_CLK_ADC, B_ENABLE_CCK, 0)?;
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
    }
    Ok(())
}

/// `rtw8852bx_ctrl_ch`
pub(crate) fn whole_ctrl_ch<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let central_ch: u8 = chan.channel;
    let subband: u8 = chan.subband_type as u8;
    let mut sco_comp: u8 = 0;
    let is_2g: bool = central_ch <= 0xe;
    if is_2g {
        card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 1)?;
    } else {
        card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 0)?;
    }
    if is_2g {
        card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 1)?;
    } else {
        card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 0)?;
    }
    sco_comp = sco_mapping(central_ch);
    card.bb_set(R_FC0_BW_V1, B_FC0_BW_INV, sco_comp as u32)?;
    if chan.band_type == RTW89_BAND_6G {
        return Ok(());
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
    set_gain_error(card, subband as u32, RF_PATH_A)?;
    set_gain_error(card, subband as u32, RF_PATH_B)?;
    set_gain_offset(card, subband as u32, phy_idx)?;
    set_rxsc_rpl_comp(card, subband as u32)?;
    Ok(())
}

/// `rtw8852bx_ctrl_sco_cck`
pub(crate) fn ctrl_sco_cck<L: Link>(card: &mut Card<L>, primary_ch: u8) -> Done<L> {
    let ch_element: u8 = (primary_ch as i32 - 1) as u8;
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
    Ok(())
}

/// `rtw8852bt_ctrl_bw_ch`
pub(crate) fn ctrl_bw_ch<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    central_ch: u8,
    band: u32,
    bw: u32,
) -> Done<L> {
    ctrl_ch(card, central_ch)?;
    ctrl_bw(card, phy, bw)?;
    rxbb_bw(card, phy, bw)?;
    Ok(())
}

/// `rtw8852bt_tssi_cont_en`
pub(crate) fn tssi_cont_en<L: Link>(card: &mut Card<L>, en: bool, path: u32) -> Done<L> {
    let mut tssi_trk: [u32; 2] = [R_P0_TSSI_TRK, R_P1_TSSI_TRK];
    if en {
        card.bb_set(tssi_trk[path as usize], B_P0_TSSI_TRK_EN, 0)?;
    } else {
        card.bb_set(tssi_trk[path as usize], B_P0_TSSI_TRK_EN, 1)?;
    }
    Ok(())
}

/// `_dac_cal`
pub(crate) fn dac_cal<L: Link>(card: &mut Card<L>, force: bool) -> Done<L> {
    card.dack.dack_done = false;
    drck(card)?;
    dack_manual_off(card)?;
    card.rf_set(0, RR_RSV1, RFREG_MASK, 0)?;
    card.rf_set(1, RR_RSV1, RFREG_MASK, 0)?;
    card.rf_set(0, RR_MOD, RFREG_MASK, 0x337e1)?;
    card.rf_set(1, RR_MOD, RFREG_MASK, 0x337e1)?;
    rxck_force(card, RF_PATH_A, true, ADC_960M)?;
    rxck_force(card, RF_PATH_B, true, ADC_960M)?;
    addck_ori(card)?;
    rxck_force(card, RF_PATH_A, false, ADC_960M)?;
    rxck_force(card, RF_PATH_B, false, ADC_960M)?;
    addck_reload(card)?;
    card.rf_set(0, RR_MODOPT, RFREG_MASK, 0)?;
    card.rf_set(1, RR_MODOPT, RFREG_MASK, 0)?;
    dack(card)?;
    dack_dump(card)?;
    card.dack.dack_done = true;
    card.rf_set(0, RR_RSV1, RFREG_MASK, 1)?;
    card.rf_set(1, RR_RSV1, RFREG_MASK, 1)?;
    card.dack.dack_cnt = card.dack.dack_cnt.wrapping_add(1);
    Ok(())
}

/// `_set_dpd_backoff`
pub(crate) fn set_dpd_backoff<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    let mut tx_scale: u8 = 0;
    let mut ofdm_bkof: u8 = 0;
    let mut kpath: u8 = 0;
    kpath = which_path(card, phy)?;
    ofdm_bkof = card.bb_get(R_DPD_BF.wrapping_add(phy << 13), B_DPD_BF_OFDM)? as u8;
    tx_scale = card.bb_get(R_DPD_BF.wrapping_add(phy << 13), B_DPD_BF_SCA)? as u8;
    if ofdm_bkof as u32 + tx_scale as u32 >= 0x2c {
        card.dpk.dpk_gs[phy as usize] = 0x7f;
        for path in 0..2 {
            if (kpath as u32 & (1u32 << path as u32)) == 0 {
                continue;
            }
            card.bb_set(R_DPD_CH0A + ((path as u32) << 8), B_DPD_CFG, 0x7f7f7f)?;
        }
    } else {
        card.dpk.dpk_gs[phy as usize] = 0x5b;
    }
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
    ret = card.poll(2, 0x1e, |card| {
        val = card.rf_get(path as u8, RR_RCKS, 8)?;
        Ok(val != 0)
    })?;
    rck_val = card.rf_get(path as u8, RR_RCKC, RR_RCKC_CA)?;
    card.rf_set(path as u8, RR_RCKC, RFREG_MASK, rck_val)?;
    card.rf_set(path as u8, RR_RSV1, RFREG_MASK, rf_reg5)?;
    Ok(())
}

/// `_kpath`
pub(crate) fn which_path<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L, u8> {
    let mut val: u8 = 0;
    val = 3;
    Ok(val)
}

/// `_rx_dck`
pub(crate) fn rx_dck<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    let mut dck_tune: u8 = 0;
    let mut rf_reg5: u32 = 0;
    for path in 0..2 {
        rf_reg5 = card.rf_get(path, RR_RSV1, RFREG_MASK)?;
        dck_tune = card.rf_get(path, RR_DCK, RR_DCK_FINE)? as u8;
        if card.is_tssi_mode[path as usize] {
            card.bb_set(R_P0_TSSI_TRK + ((path as u32) << 13), B_P0_TSSI_TRK_EN, 1)?;
        }
        card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
        card.rf_set(path, RR_DCK, RR_DCK_FINE, 0)?;
        card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
        set_rx_dck(card, phy, path as u32)?;
        card.rf_set(path, RR_DCK, RR_DCK_FINE, dck_tune as u32)?;
        card.rf_set(path, RR_RSV1, RFREG_MASK, rf_reg5)?;
        if card.is_tssi_mode[path as usize] {
            card.bb_set(R_P0_TSSI_TRK + ((path as u32) << 13), B_P0_TSSI_TRK_EN, 0)?;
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
            rf_mode = card.rf_get(path, RR_MOD, RR_MOD_MASK)?;
            Ok(rf_mode != 2)
        })?;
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
    } else if card.fem.epa_6g && chan.band_type == RTW89_BAND_6G {
        return Ok(true);
    }
    Ok(false)
}

/// `_dpk_cal_select`
pub(crate) fn dpk_cal_select<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    kpath: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let mut backup_kip_val: [u32; 14] = [0; 14];
    let mut backup_bb_val: [u32; 4] = [0; 4];
    let mut backup_rf_val: [[u32; 8]; 2] = [[0; 8]; 2];
    let mut reloaded: [bool; 2] = [false, false];
    let mut path: u8 = 0;
    path = 0;
    while path < 2 {
        reloaded[path as usize] = dpk_reload_check(card, phy, path as u32, chanctx_idx)?;
        if !reloaded[path as usize] && card.dpk.bp[path as usize][0].ch != 0 {
            card.dpk.cur_idx[path as usize] = u8::from(card.dpk.cur_idx[path as usize] == 0);
        } else {
            dpk_onoff(card, path as u32, false)?;
        }
        path = (path as u32 + 1) as u8;
    }
    rfk_backup_bb_reg(card, &mut backup_bb_val)?;
    rfk_backup_kip_reg(card, &mut backup_kip_val)?;
    path = 0;
    while path < 2 {
        rfk_backup_rf_reg(card, &mut backup_rf_val[path as usize], path)?;
        dpk_information(card, phy, path as u32, chanctx_idx)?;
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, true)?;
        }
        path = (path as u32 + 1) as u8;
    }
    rfk_bb_afe_setting(card, phy, path as u32, kpath)?;
    path = 0;
    while path < 2 {
        dpk_main(card, phy, path as u32, 1, chanctx_idx)?;
        path = (path as u32 + 1) as u8;
    }
    rfk_bb_afe_restore(card, phy, path as u32, kpath)?;
    dpk_kip_restore(card, path as u32)?;
    rfk_reload_bb_reg(card, &backup_bb_val)?;
    rfk_reload_kip_reg(card, &backup_kip_val)?;
    path = 0;
    while path < 2 {
        rfk_reload_rf_reg(card, &backup_rf_val[path as usize], path)?;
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

/// `_iqk`
pub(crate) fn iqk<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    force: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let kpath: u8 = which_path(card, phy_idx)?;
    match kpath as u32 {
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
    card.bb_set(R_IQKINF, MASKDWORD, 0)?;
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
    for idx in 0..2 {
        card.iqk.iqk_channel[idx as usize] = 0;
        for path in 0..2 {
            card.iqk.lok_cor_fail[idx as usize][path as usize] = false;
            card.iqk.lok_fin_fail[idx as usize][path as usize] = false;
            card.iqk.iqk_tx_fail[idx as usize][path as usize] = false;
            card.iqk.iqk_rx_fail[idx as usize][path as usize] = false;
            card.iqk.iqk_mcc_ch[idx as usize][path as usize] = 0;
            card.iqk.iqk_table_idx[path as usize] = 0;
        }
    }
    Ok(())
}

/// `_tmac_tx_pause`
pub(crate) fn tmac_tx_pause<L: Link>(card: &mut Card<L>, band_idx: u32, is_pause: bool) -> Done<L> {
    if !is_pause {
        return Ok(());
    }
    {
        let v26 = which_path(card, band_idx)?;
        wait_rx_mode(card, v26)?
    };
    Ok(())
}

/// `_tssi_alignment_default`
pub(crate) fn tssi_alignment_default<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    all: bool,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    let mut tbl: &[Reg5Def] = &[];
    let ch: u8 = chan.channel;
    if path == RF_PATH_A {
        if band == RTW89_BAND_2G {
            tbl = &TSSI_ALIGN_A_2G_ALL_DEFS;
        } else if ch >= 0x24 && ch <= 0x40 {
            tbl = &TSSI_ALIGN_A_5G1_ALL_DEFS;
        } else if ch >= 0x64 && ch <= 0x90 {
            tbl = &TSSI_ALIGN_A_5G2_ALL_DEFS;
        } else if ch >= 0x95 && ch <= 0xb1 {
            tbl = &TSSI_ALIGN_A_5G3_ALL_DEFS;
        }
    } else {
        if ch >= 1 && ch <= 0xe {
            tbl = &TSSI_ALIGN_B_2G_ALL_DEFS;
        } else if ch >= 0x24 && ch <= 0x40 {
            tbl = &TSSI_ALIGN_B_5G1_ALL_DEFS;
        } else if ch >= 0x64 && ch <= 0x90 {
            tbl = &TSSI_ALIGN_B_5G2_ALL_DEFS;
        } else if ch >= 0x95 && ch <= 0xb1 {
            tbl = &TSSI_ALIGN_B_5G3_ALL_DEFS;
        }
    }
    if !tbl.is_empty() {
        card.follow(tbl)?;
    }
    Ok(())
}

/// `_tssi_alimentk`
pub(crate) fn tssi_alimentk<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let mut bb_reg: [u32; 8] = [0x5820, 0x7820, 0x4978, 0x58e4, 0x78e4, 0x49c0, 0xd18, 0xd80];
    let mut power_2g: [i16; 4] = [0x30, 0x14, 4, -8];
    let mut power_5g: [i16; 4] = [0x30, 0x14, 4, 4];
    let mut tssi_alim_offset_1: i32 = 0;
    let mut tssi_alim_offset_2: i32 = 0;
    let mut tssi_alim_offset_3: i32 = 0;
    let mut tssi_cw_rpt: [u32; 2] = [0; 2];
    let channel: u8 = chan.channel;
    let ch_idx: u8 = tssi_ch_to_idx(card, channel)?;
    let mut tssi_bak: Rtw8852bxBbTssiBak = Rtw8852bxBbTssiBak::NONE;
    let mut aliment_diff: i32 = 0;
    let mut tssi_cw_default: i32 = 0;
    let mut bb_reg_backup: [u32; 8] = [0; 8];
    let mut power: &[i16] = &[];
    let mut band: u8 = 0;
    let mut ok: bool = false;
    let mut tmp: u32 = 0;
    if chan.band_type == RTW89_BAND_2G {
        power = &power_2g;
    } else {
        power = &power_5g;
    }
    if channel >= 1 && channel <= 0xe {
        band = 0;
    } else if channel >= 0x24 && channel <= 0x40 {
        band = 1;
    } else if channel >= 0x64 && channel <= 0x90 {
        band = 2;
    } else if channel >= 0x95 && channel <= 0xb1 {
        band = 3;
    } else {
        band = 0;
    }
    bb_backup_tssi(card, phy, &mut tssi_bak)?;
    tssi_backup_bb_registers(card, phy, &bb_reg, &mut bb_reg_backup, 8)?;
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_AVG, 8)?;
    card.bb_set(R_P1_TSSI_AVG, B_P1_TSSI_AVG, 8)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_AVG, 2)?;
    card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TSSI_MV_AVG, 2)?;
    ok = tssi_get_cw_report(card, phy, path, power, &mut tssi_cw_rpt, chan)?;
    'out: {
        if !ok {
            break 'out;
        }
        tmp = card.bb_get(
            TSSI_CW_DEFAULT_ADDR[path as usize][1],
            TSSI_CW_DEFAULT_MASK[1],
        )?;
        tssi_cw_default = ((tmp << 23) as i32) >> 23;
        tssi_alim_offset_1 = tssi_cw_rpt[0]
            .wrapping_sub(((power[0] as i32 - power[1] as i32) * 2) as u32)
            .wrapping_sub(tssi_cw_rpt[1])
            .wrapping_add(tssi_cw_default as u32) as i32;
        aliment_diff = tssi_alim_offset_1.wrapping_sub(tssi_cw_default);
        tmp = card.bb_get(
            TSSI_CW_DEFAULT_ADDR[path as usize][2],
            TSSI_CW_DEFAULT_MASK[2],
        )?;
        tssi_cw_default = ((tmp << 23) as i32) >> 23;
        tssi_alim_offset_2 = tssi_cw_default.wrapping_add(aliment_diff);
        tmp = card.bb_get(
            TSSI_CW_DEFAULT_ADDR[path as usize][3],
            TSSI_CW_DEFAULT_MASK[3],
        )?;
        tssi_cw_default = ((tmp << 23) as i32) >> 23;
        tssi_alim_offset_3 = tssi_cw_default.wrapping_add(aliment_diff);
        if path == RF_PATH_A {
            tmp = ((((tssi_alim_offset_1 as u32) << 20) & B_P1_TSSI_ALIM11)
                | (((tssi_alim_offset_2 as u32) << 10) & B_P1_TSSI_ALIM12))
                | (tssi_alim_offset_3 as u32 & B_P1_TSSI_ALIM13);
            card.bb_set(R_P0_TSSI_ALIM1, B_P0_TSSI_ALIM1, tmp)?;
            card.bb_set(R_P0_TSSI_ALIM2, B_P0_TSSI_ALIM2, tmp)?;
        } else {
            tmp = ((((tssi_alim_offset_1 as u32) << 20) & B_P1_TSSI_ALIM11)
                | (((tssi_alim_offset_2 as u32) << 10) & B_P1_TSSI_ALIM12))
                | (tssi_alim_offset_3 as u32 & B_P1_TSSI_ALIM13);
            card.bb_set(R_P1_TSSI_ALIM1, B_P1_TSSI_ALIM1, tmp)?;
            card.bb_set(R_P1_TSSI_ALIM2, B_P1_TSSI_ALIM2, tmp)?;
        }
        card.tssi.alignment_done[path as usize][band as usize] = true;
        card.tssi.alignment_value[path as usize][band as usize][0] =
            card.bb_get(R_P0_TSSI_ALIM1 + (path << 13), MASKDWORD)?;
        card.tssi.alignment_value[path as usize][band as usize][1] =
            card.bb_get(R_P0_TSSI_ALIM3 + (path << 13), MASKDWORD)?;
        card.tssi.alignment_value[path as usize][band as usize][2] =
            card.bb_get(R_P0_TSSI_ALIM2 + (path << 13), MASKDWORD)?;
        card.tssi.alignment_value[path as usize][band as usize][3] =
            card.bb_get(R_P0_TSSI_ALIM4 + (path << 13), MASKDWORD)?;
        card.tssi.check_backup_aligmk[path as usize][ch_idx as usize] = true;
        card.tssi.alignment_backup_by_ch[path as usize][ch_idx as usize][0] =
            card.bb_get(R_P0_TSSI_ALIM1 + (path << 13), MASKDWORD)?;
        card.tssi.alignment_backup_by_ch[path as usize][ch_idx as usize][1] =
            card.bb_get(R_P0_TSSI_ALIM3 + (path << 13), MASKDWORD)?;
        card.tssi.alignment_backup_by_ch[path as usize][ch_idx as usize][2] =
            card.bb_get(R_P0_TSSI_ALIM2 + (path << 13), MASKDWORD)?;
        card.tssi.alignment_backup_by_ch[path as usize][ch_idx as usize][3] =
            card.bb_get(R_P0_TSSI_ALIM4 + (path << 13), MASKDWORD)?;
    }
    tssi_reload_bb_registers(card, phy, &bb_reg, &bb_reg_backup, 8)?;
    bb_restore_tssi(card, phy, &tssi_bak)?;
    bb_tx_mode_switch(card, phy, 0)?;
    Ok(())
}

/// `_tssi_backup_bb_registers`
pub(crate) fn tssi_backup_bb_registers<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    reg: &[u32],
    reg_backup: &mut [u32],
    reg_num: u32,
) -> Done<L> {
    for i in 0..reg_num {
        reg_backup[i as usize] = card.bb_get(reg[i as usize], MASKDWORD)?;
    }
    Ok(())
}

/// `_tssi_disable`
pub(crate) fn tssi_disable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_RFC, 1)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_CLR, 1)?;
    card.bb_set(R_P1_TSSI_AVG, B_P1_TSSI_EN, 0)?;
    card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_RFC, 1)?;
    card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TSSI_MV_CLR, 1)?;
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    Ok(())
}

/// `_tssi_dpk_off`
pub(crate) fn tssi_dpk_off<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    card.bb_set(R_DPD_CH0A, 0x1000000, 0)?;
    card.bb_set(R_DPD_CH0B, 0x1000000, 0)?;
    Ok(())
}

/// `_tssi_enable`
pub(crate) fn tssi_enable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    for i in 0..2 {
        tssi_set_tssi_track(card, phy, i as u32)?;
        tssi_set_txagc_offset_mv_avg(card, phy, i as u32)?;
        if i == 0 {
            card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_CLR, 0)?;
            card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_EN, 0)?;
            card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_EN, 1)?;
            card.rf_set(i, RR_TXGA_V1, RR_TXGA_V1_TRK_EN, 1)?;
            card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_RFC, 3)?;
            card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT, 0xc0)?;
            card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
            card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 1)?;
            card.is_tssi_mode[0] = true;
        } else {
            card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TSSI_MV_CLR, 0)?;
            card.bb_set(R_P1_TSSI_AVG, B_P1_TSSI_EN, 0)?;
            card.bb_set(R_P1_TSSI_AVG, B_P1_TSSI_EN, 1)?;
            card.rf_set(i, RR_TXGA_V1, RR_TXGA_V1_TRK_EN, 1)?;
            card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_RFC, 3)?;
            card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT, 0xc0)?;
            card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT_EN, 0)?;
            card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT_EN, 1)?;
            card.is_tssi_mode[1] = true;
        }
    }
    Ok(())
}

/// `_tssi_ini_txpwr_ctrl_bb`
pub(crate) fn tssi_ini_txpwr_ctrl_bb<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_INIT_TXPWR_DEFS_A)?
    } else {
        card.follow(&TSSI_INIT_TXPWR_DEFS_B)?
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
        card.follow(&TSSI_INIT_TXPWR_HE_TB_DEFS_A)?
    } else {
        card.follow(&TSSI_INIT_TXPWR_HE_TB_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_reload_bb_registers`
pub(crate) fn tssi_reload_bb_registers<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    reg: &[u32],
    reg_backup: &[u32],
    reg_num: u32,
) -> Done<L> {
    for i in 0..reg_num {
        card.bb_set(reg[i as usize], MASKDWORD, reg_backup[i as usize])?;
    }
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
        card.follow(&TSSI_DAC_GAIN_DEFS_A)?
    } else {
        card.follow(&TSSI_DAC_GAIN_DEFS_B)?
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
    let ch: u8 = chan.channel;
    let mut gidx: u8 = 0;
    let mut ofdm_de: i8 = 0;
    let mut trim_de: i8 = 0;
    let mut val: i32 = 0;
    for i in 0..2 {
        gidx = tssi_get_cck_group(card, ch)? as u8;
        trim_de = tssi_get_ofdm_trim_de(card, phy, i, chan)?;
        val = card.tssi.tssi_cck[i as usize][gidx as usize] as i32 + trim_de as i32;
        card.bb_set(TSSI_DE_CCK_LONG[i as usize], _TSSI_DE_MASK, val as u32)?;
        card.bb_set(TSSI_DE_CCK_SHORT[i as usize], _TSSI_DE_MASK, val as u32)?;
        ofdm_de = tssi_get_ofdm_de(card, phy, i, chan)?;
        trim_de = tssi_get_ofdm_trim_de(card, phy, i, chan)?;
        val = ofdm_de as i32 + trim_de as i32;
        card.bb_set(TSSI_DE_MCS_20M[i as usize], _TSSI_DE_MASK, val as u32)?;
        card.bb_set(TSSI_DE_MCS_40M[i as usize], _TSSI_DE_MASK, val as u32)?;
        card.bb_set(TSSI_DE_MCS_80M[i as usize], _TSSI_DE_MASK, val as u32)?;
        card.bb_set(TSSI_DE_MCS_80M_80M[i as usize], _TSSI_DE_MASK, val as u32)?;
        card.bb_set(TSSI_DE_MCS_5M[i as usize], _TSSI_DE_MASK, val as u32)?;
        card.bb_set(TSSI_DE_MCS_10M[i as usize], _TSSI_DE_MASK, val as u32)?;
    }
    Ok(())
}

/// `_tssi_set_sys`
pub(crate) fn tssi_set_sys<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    card.follow(&TSSI_SYS_DEFS)?;
    if chan.band_width == RTW89_CHANNEL_WIDTH_80 {
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_BW80, 1)?;
    } else {
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_BW80, 0)?;
    }
    if path == RF_PATH_A {
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SYS_A_DEFS_2G)?
        } else {
            card.follow(&TSSI_SYS_A_DEFS_5G)?
        };
    } else {
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SYS_B_DEFS_2G)?
        } else {
            card.follow(&TSSI_SYS_B_DEFS_5G)?
        };
    }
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

/// `_tssi_set_tssi_slope`
pub(crate) fn tssi_set_tssi_slope<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_SLOPE_DEFS_A)?
    } else {
        card.follow(&TSSI_SLOPE_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_slope_cal_org`
pub(crate) fn tssi_slope_cal_org<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    if path == RF_PATH_A {
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SLOPE_A_DEFS_2G)?
        } else {
            card.follow(&TSSI_SLOPE_A_DEFS_5G)?
        };
    } else {
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SLOPE_B_DEFS_2G)?
        } else {
            card.follow(&TSSI_SLOPE_B_DEFS_5G)?
        };
    }
    Ok(())
}

/// `_tssi_alimentk_done`
pub(crate) fn tssi_alimentk_done<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let channel: u8 = chan.channel;
    let mut band: u8 = 0;
    if channel >= 1 && channel <= 0xe {
        band = 0;
    } else if channel >= 0x24 && channel <= 0x40 {
        band = 1;
    } else if channel >= 0x64 && channel <= 0x90 {
        band = 2;
    } else if channel >= 0x95 && channel <= 0xb1 {
        band = 3;
    } else {
        band = 0;
    }
    if card.tssi.alignment_done[path as usize][band as usize] {
        card.bb_set(
            R_P0_TSSI_ALIM1 + (path << 13),
            MASKDWORD,
            card.tssi.alignment_value[path as usize][band as usize][0],
        )?;
        card.bb_set(
            R_P0_TSSI_ALIM3 + (path << 13),
            MASKDWORD,
            card.tssi.alignment_value[path as usize][band as usize][1],
        )?;
        card.bb_set(
            R_P0_TSSI_ALIM2 + (path << 13),
            MASKDWORD,
            card.tssi.alignment_value[path as usize][band as usize][2],
        )?;
        card.bb_set(
            R_P0_TSSI_ALIM4 + (path << 13),
            MASKDWORD,
            card.tssi.alignment_value[path as usize][band as usize][3],
        )?;
    }
    tssi_alimentk_dump_result(card, path)?;
    Ok(())
}

/// `rtw8852bt_tssi_default_txagc`
pub(crate) fn tssi_default_txagc<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    enable: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let chan = card.channel;
    let channel: u8 = chan.channel;
    if enable {
        return Ok(());
    }
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT, 0xc0)?;
    card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT, 0xc0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 1)?;
    card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P1_TSSI_TRK, B_P1_TSSI_OFT_EN, 1)?;
    tssi_alimentk_done(card, phy, RF_PATH_A, &chan)?;
    tssi_alimentk_done(card, phy, RF_PATH_B, &chan)?;
    Ok(())
}

/// `_dpk_track`
pub(crate) fn dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut txagc_bb: i8 = 0;
    let mut txagc_bb_tp: i8 = 0;
    let mut ini_diff: i8 = 0;
    let mut txagc_ofst: i8 = 0;
    let mut delta_ther: [i8; 2] = [0; 2];
    let mut trk_idx: u8 = 0;
    let mut txagc_rf: u8 = 0;
    let mut kidx: u8 = 0;
    let mut pwsf: [u16; 2] = [0; 2];
    let mut cur_ther: u8 = 0;
    let mut tmp: u32 = 0;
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
        txagc_rf = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), B_TXAGC_RF)? as u8;
        if card.is_tssi_mode[path as usize] {
            trk_idx = card.rf_get(path, RR_TXA, RR_TXA_TRK)? as u8;
            txagc_bb = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), MASKBYTE2)? as i8;
            txagc_bb_tp = card.bb_get(R_TXAGC_TP + ((path as u32) << 13), B_TXAGC_TP)? as i8;
            txagc_ofst = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), MASKBYTE3)? as i8;
            tmp = card.bb_get(R_DPD_COM + ((path as u32) << 8), B_DPD_COM_OF)?;
            if tmp == 1 {
                txagc_ofst = 0;
            }
            if txagc_rf != 0 && cur_ther != 0 {
                ini_diff = (txagc_ofst as i32 + delta_ther[path as usize] as i32) as i8;
            }
            tmp = card.bb_get(R_P0_TXDPD + ((path as u32) << 13), B_P0_TXDPD)?;
            if tmp == 0 {
                pwsf[0] = (((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                    + txagc_bb_tp as i32)
                    - txagc_bb as i32)
                    + ini_diff as i32) as u16;
                pwsf[1] = (((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                    + txagc_bb_tp as i32)
                    - txagc_bb as i32)
                    + ini_diff as i32) as u16;
            } else {
                pwsf[0] = (card.dpk.bp[path as usize][kidx as usize].pwsf as i32 + ini_diff as i32)
                    as u16;
                pwsf[1] = (card.dpk.bp[path as usize][kidx as usize].pwsf as i32 + ini_diff as i32)
                    as u16;
            }
        } else {
            pwsf[0] = ((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                + delta_ther[path as usize] as i32)
                & 0x1ff) as u16;
            pwsf[1] = ((card.dpk.bp[path as usize][kidx as usize].pwsf as i32
                + delta_ther[path as usize] as i32)
                & 0x1ff) as u16;
        }
        tmp = card.bb_get(R_DPK_TRK, B_DPK_TRK_DIS)?;
        if tmp == 0 && txagc_rf != 0 {
            card.bb_set(
                (R_DPD_BND + ((path as u32) << 8)) + ((kidx as u32) << 2),
                B_DPD_BND_0,
                pwsf[0] as u32,
            )?;
            card.bb_set(
                (R_DPD_BND + ((path as u32) << 8)) + ((kidx as u32) << 2),
                B_DPD_BND_1,
                pwsf[1] as u32,
            )?;
        }
    }
    Ok(())
}

/// `rtw8852bx_bb_set_tx_shape_dfir`
pub(crate) fn bb_set_tx_shape_dfir<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    tx_shape_idx: u8,
    phy_idx: u32,
) -> Done<L> {
    let mut param_flat: [u32; 8] = [
        0x23d23ff, 0x29b354, 0xfc1c8, 0xfdb053, 0xf86f9a, 0x6faef92, 0xfe5fcc, 0xffdff5,
    ];
    let mut param_sharp: [u32; 8] = [
        0x23d83ff, 0x2c636a, 0x13f204, 0x8090, 0xf87fb0, 0x6f99f83, 0xfdbfba, 0x3ff5,
    ];
    let mut param_sharp_14: [u32; 8] = [
        0x23b13ff, 0x1c42de, 0xfdb0ad, 0xf60f6e, 0xfd8f92, 0x602d011, 0x1c02c, 0xfff00a,
    ];
    let ch: u8 = chan.channel;
    let mut param: &[u32] = &[];
    let mut addr: u32 = 0;
    if ch > 0xe {
        return Ok(());
    }
    if ch == 0xe {
        param = &param_sharp_14;
    } else {
        param = if tx_shape_idx == 0 {
            &param_flat
        } else {
            &param_sharp
        };
    }
    for i in 0..8 {
        addr = R_TXFIR0 + ((i as u32) << 2);
        card.bb_set(addr, __DFIR_CFG_MASK, param[i as usize])?;
    }
    Ok(())
}

/// `rtw8852bx_bb_cal_txpwr_ref`
pub(crate) fn bb_cal_txpwr_ref<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    reference: i16,
    pwr_ofst_decrease: u16,
) -> Done<L, u32> {
    let tssi_16dbm_cw: u16 = 0x12c;
    let base_cw_0db: u8 = 0x27;
    let mut pwr_s10_3: i16 = 0;
    let mut rf_pwr_cw: i16 = 0;
    let mut bb_pwr_cw: u16 = 0;
    let mut pwr_cw: u32 = 0;
    let mut tssi_ofst_cw: u32 = 0;
    pwr_s10_3 = ((((reference as i32) << 1) + ((base_cw_0db as u32) << 3) as i16 as i32)
        - pwr_ofst_decrease as i32) as i16;
    bb_pwr_cw = (pwr_s10_3 as u32 & 7) as u16;
    rf_pwr_cw = ((pwr_s10_3 as u32 & 0x1f8) >> 3) as i16;
    rf_pwr_cw = rf_pwr_cw.clamp(0xf, 0x3f);
    pwr_cw = (((rf_pwr_cw as i32) << 3) | bb_pwr_cw as i32) as u32;
    tssi_ofst_cw = (((tssi_16dbm_cw as i16 as i32 + ((reference as i32) << 1)) - 0x80) as u32)
        .wrapping_sub(pwr_ofst_decrease as u32);
    Ok(
        (((tssi_ofst_cw << 18) & B_DPD_TSSI_CW) | ((pwr_cw << 9) & B_DPD_PWR_CW))
            | (reference as u32 & B_DPD_REF),
    )
}

/// `rtw8852bx_set_gain_offset`
pub(crate) fn set_gain_offset<L: Link>(card: &mut Card<L>, subband: u32, phy_idx: u32) -> Done<L> {
    let mut gain_err_addr: [u32; 2] = [R_P0_AGC_RSVD, R_P1_AGC_RSVD];
    let mut rssi_ofst_addr: [u32; 2] = [R_PATH0_G_TIA1_LNA6_OP1DB_V1, R_PATH1_G_TIA1_LNA6_OP1DB_V1];
    let mut gain_ofdm_band: u32 = 0;
    let mut ext_loss_a: i8 = 0;
    let mut ext_loss_b: i8 = 0;
    let mut offset_a: i32 = 0;
    let mut offset_b: i32 = 0;
    let mut offset_ofdm: i32 = 0;
    let mut offset_cck: i32 = 0;
    let mut tmp: i32 = 0;
    'next: {
        if !card.efuse_gain.comp_valid {
            break 'next;
        }
        for path in 0..2 {
            tmp = card.efuse_gain.comp[path as usize][subband as usize] as i32;
            tmp = (tmp << 2).clamp(-128, 0x7f);
            card.bb_set(gain_err_addr[path as usize], MASKBYTE0, tmp as u32)?;
        }
    }
    'ext_loss: {
        if !card.efuse_gain.offset_valid {
            break 'ext_loss;
        }
        gain_ofdm_band = phy::subband_to_gain_offset_band_of_ofdm(subband);
        offset_a = -(card.efuse_gain.offset[0][gain_ofdm_band as usize] as i32);
        offset_b = -(card.efuse_gain.offset[1][gain_ofdm_band as usize] as i32);
        tmp = 0i32
            .wrapping_sub((offset_a << 2).wrapping_add(card.efuse_gain.offset_base[0] as i32 >> 2));
        tmp = tmp.clamp(-128, 0x7f);
        card.bb_set(rssi_ofst_addr[0], B_PATH0_R_G_OFST_MASK, tmp as u32)?;
        tmp = 0i32
            .wrapping_sub((offset_b << 2).wrapping_add(card.efuse_gain.offset_base[0] as i32 >> 2));
        tmp = tmp.clamp(-128, 0x7f);
        card.bb_set(rssi_ofst_addr[1], B_PATH0_R_G_OFST_MASK, tmp as u32)?;
        if card.hal.antenna_rx == RF_B {
            offset_ofdm = -(card.efuse_gain.offset[1][gain_ofdm_band as usize] as i32);
            offset_cck = -(card.efuse_gain.offset[1][0] as i32);
        } else {
            offset_ofdm = -(card.efuse_gain.offset[0][gain_ofdm_band as usize] as i32);
            offset_cck = -(card.efuse_gain.offset[0][0] as i32);
        }
        tmp = (offset_ofdm << 4).wrapping_add(card.efuse_gain.offset_base[0] as i32);
        tmp = tmp.clamp(-128, 0x7f);
        card.bb_set(R_P0_RPL1, B_P0_RPL1_BIAS_MASK, tmp as u32)?;
        tmp = (offset_ofdm << 4).wrapping_add(card.efuse_gain.rssi_base[0] as i32);
        tmp = tmp.clamp(-128, 0x7f);
        card.bb_set(R_P1_RPL1, B_P0_RPL1_BIAS_MASK, tmp as u32)?;
        if subband == RTW89_CH_2G {
            tmp = (offset_cck << 3).wrapping_add(card.efuse_gain.offset_base[0] as i32 >> 1);
            tmp = tmp.clamp(-64, 0x3f);
            card.bb_set(R_RX_RPL_OFST, B_RX_RPL_OFST_CCK_MASK, tmp as u32)?;
        }
        ext_loss_a = (offset_a << 2).wrapping_add(card.efuse_gain.offset_base[0] as i32 >> 2) as i8;
        ext_loss_b = (offset_b << 2).wrapping_add(card.efuse_gain.offset_base[0] as i32 >> 2) as i8;
    }
    ext_loss_avg_update(card, ext_loss_a, ext_loss_b)?;
    Ok(())
}

/// `rtw8852bt_spur_freq`
pub(crate) fn spur_freq<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L, u32> {
    let center_chan: u8 = chan.channel;
    match chan.band_type {
        RTW89_BAND_5G => {
            if center_chan == 0x97
                || center_chan == 0x99
                || center_chan == 0x9b
                || center_chan == 0xa3
            {
                return Ok(0x1680);
            }
        }
        _ => {}
    }
    Ok(0)
}

/// `rtw8852bt_adc_cfg`
pub(crate) fn adc_cfg<L: Link>(card: &mut Card<L>, bw: u8, path: u8) -> Done<L> {
    let mut rck_reset_count: [u32; 2] = [0xc0e8, 0xc1e8];
    let mut adc_op5_bw_sel: [u32; 2] = [0xc0d8, 0xc1d8];
    let mut adc_sample_td: [u32; 2] = [0xc0d4, 0xc1d4];
    let mut adc_rst_cycle: [u32; 2] = [0xc0ec, 0xc1ec];
    let mut decim_filter: [u32; 2] = [0xc0ec, 0xc1ec];
    let mut rck_offset: [u32; 2] = [0xc0c4, 0xc1c4];
    let mut rx_adc_clk: [u32; 2] = [0x12a0, 0x32a0];
    let mut wbadc_sel: [u32; 2] = [0xc0e4, 0xc1e4];
    let mut idac2_1: [u32; 2] = [0xc0d4, 0xc1d4];
    let mut idac2: [u32; 2] = [0xc0d4, 0xc1d4];
    let upd_clk_adc: u32 = 0x704;
    card.bb_set(idac2[path as usize], B_P0_CFCH_CTL, 8)?;
    card.bb_set(rck_reset_count[path as usize], B_ADCMOD_LP, 9)?;
    card.bb_set(wbadc_sel[path as usize], B_WDADC_SEL, 2)?;
    card.bb_set(rx_adc_clk[path as usize], B_P0_RXCK_ADJ, 0x49)?;
    card.bb_set(decim_filter[path as usize], B_DCIM_FR, 0)?;
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5
        | RTW89_CHANNEL_WIDTH_10
        | RTW89_CHANNEL_WIDTH_20
        | RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(idac2_1[path as usize], B_P0_CFCH_EN, 2)?;
            card.bb_set(adc_sample_td[path as usize], B_P0_CFCH_BW0, 3)?;
            card.bb_set(adc_op5_bw_sel[path as usize], B_P0_CFCH_BW1, 0xf)?;
            card.bb_set(rck_offset[path as usize], B_DRCK_MUL, 0)?;
            card.bb_set(upd_clk_adc, B_RSTB_ASYNC_BW80, 0)?;
            if card.efuse.rfe_type >= 0x33 {
                card.bb_set(adc_rst_cycle[path as usize], B_DCIM_RC, 2)?;
            } else {
                card.bb_set(adc_rst_cycle[path as usize], B_DCIM_RC, 3)?;
            }
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(idac2_1[path as usize], B_P0_CFCH_EN, 2)?;
            card.bb_set(adc_sample_td[path as usize], B_P0_CFCH_BW0, 2)?;
            card.bb_set(adc_op5_bw_sel[path as usize], B_P0_CFCH_BW1, 8)?;
            card.bb_set(rck_offset[path as usize], B_DRCK_MUL, 0)?;
            card.bb_set(adc_rst_cycle[path as usize], B_DCIM_RC, 3)?;
            card.bb_set(upd_clk_adc, B_RSTB_ASYNC_BW80, 1)?;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            card.bb_set(idac2_1[path as usize], B_P0_CFCH_EN, 0)?;
            card.bb_set(adc_sample_td[path as usize], B_P0_CFCH_BW0, 2)?;
            card.bb_set(adc_op5_bw_sel[path as usize], B_P0_CFCH_BW1, 4)?;
            card.bb_set(rck_offset[path as usize], B_DRCK_MUL, 6)?;
            card.bb_set(adc_rst_cycle[path as usize], B_DCIM_RC, 3)?;
            card.bb_set(upd_clk_adc, B_RSTB_ASYNC_BW80, 2)?;
        }
        _ => {}
    }
    Ok(())
}

/// `rtw8852bx_sco_mapping`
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

/// `rtw8852bx_set_gain_error`
pub(crate) fn set_gain_error<L: Link>(card: &mut Card<L>, subband: u32, path: u32) -> Done<L> {
    let gain_band: u8 = phy::subband_to_bb_gain_band(subband) as u8;
    let mut val: i32 = 0;
    let mut reg: u32 = 0;
    let mut mask: u32 = 0;
    for i in 0..7 {
        if subband == RTW89_CH_2G {
            reg = BB_GAIN_LNA[i as usize].gain_g[path as usize];
        } else {
            reg = BB_GAIN_LNA[i as usize].gain_a[path as usize];
        }
        mask = BB_GAIN_LNA[i as usize].gain_mask;
        val = card.bb_gain.ax.lna_gain[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set(reg, mask, val as u32)?;
    }
    for i in 0..2 {
        if subband == RTW89_CH_2G {
            reg = BB_GAIN_TIA[i as usize].gain_g[path as usize];
        } else {
            reg = BB_GAIN_TIA[i as usize].gain_a[path as usize];
        }
        mask = BB_GAIN_TIA[i as usize].gain_mask;
        val = card.bb_gain.ax.tia_gain[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set(reg, mask, val as u32)?;
    }
    Ok(())
}

/// `rtw8852bx_set_rxsc_rpl_comp`
pub(crate) fn set_rxsc_rpl_comp<L: Link>(card: &mut Card<L>, subband: u32) -> Done<L> {
    let band: u8 = phy::subband_to_bb_gain_band(subband) as u8;
    let mut val: u32 = 0;
    val = ((((((card.bb_gain.ax.rpl_ofst_20[band as usize][0] as i32
        + card.bb_gain.ax.rpl_ofst_20[band as usize][1] as i32)
        >> 1) as u32)
        << 8)
        & B_P0_RPL1_20_MASK)
        | (((((card.bb_gain.ax.rpl_ofst_40[band as usize][0][0] as i32
            + card.bb_gain.ax.rpl_ofst_40[band as usize][1][0] as i32)
            >> 1) as u32)
            << 16)
            & B_P0_RPL1_40_MASK))
        | (((((card.bb_gain.ax.rpl_ofst_40[band as usize][0][1] as i32
            + card.bb_gain.ax.rpl_ofst_40[band as usize][1][1] as i32)
            >> 1) as u32)
            << 24)
            & B_P0_RPL1_41_MASK);
    val >>= 8;
    card.bb_set(R_P0_RPL1, B_P0_RPL1_MASK, val)?;
    card.bb_set(R_P1_RPL1, B_P0_RPL1_MASK, val)?;
    val = (((((card.bb_gain.ax.rpl_ofst_40[band as usize][0][2] as i32
        + card.bb_gain.ax.rpl_ofst_40[band as usize][1][2] as i32)
        >> 1) as u32
        & B_P0_RTL2_42_MASK)
        | (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][0] as i32
            + card.bb_gain.ax.rpl_ofst_80[band as usize][1][0] as i32)
            >> 1) as u32)
            << 8)
            & B_P0_RTL2_80_MASK))
        | (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][1] as i32
            + card.bb_gain.ax.rpl_ofst_80[band as usize][1][1] as i32)
            >> 1) as u32)
            << 16)
            & B_P0_RTL2_81_MASK))
        | (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][10] as i32
            + card.bb_gain.ax.rpl_ofst_80[band as usize][1][10] as i32)
            >> 1) as u32)
            << 24)
            & B_P0_RTL2_8A_MASK);
    card.bb_write(R_P0_RPL2, val)?;
    card.bb_write(R_P1_RPL2, val)?;
    val = (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][2] as i32
        + card.bb_gain.ax.rpl_ofst_80[band as usize][1][2] as i32)
        >> 1) as u32
        & B_P0_RTL3_82_MASK)
        | (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][3] as i32
            + card.bb_gain.ax.rpl_ofst_80[band as usize][1][3] as i32)
            >> 1) as u32)
            << 8)
            & B_P0_RTL3_83_MASK))
        | (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][4] as i32
            + card.bb_gain.ax.rpl_ofst_80[band as usize][1][4] as i32)
            >> 1) as u32)
            << 16)
            & B_P0_RTL3_84_MASK))
        | (((((card.bb_gain.ax.rpl_ofst_80[band as usize][0][9] as i32
            + card.bb_gain.ax.rpl_ofst_80[band as usize][1][9] as i32)
            >> 1) as u32)
            << 24)
            & B_P0_RTL3_89_MASK);
    card.bb_write(R_P0_RPL3, val)?;
    card.bb_write(R_P1_RPL3, val)?;
    Ok(())
}

/// `_ctrl_bw`
pub(crate) fn ctrl_bw<L: Link>(card: &mut Card<L>, phy: u32, bw: u32) -> Done<L> {
    bw_setting(card, RF_PATH_A, bw, true)?;
    bw_setting(card, RF_PATH_B, bw, true)?;
    bw_setting(card, RF_PATH_A, bw, false)?;
    bw_setting(card, RF_PATH_B, bw, false)?;
    Ok(())
}

/// `_ctrl_ch`
pub(crate) fn ctrl_ch<L: Link>(card: &mut Card<L>, central_ch: u8) -> Done<L> {
    ch_setting(card, RF_PATH_A, central_ch, true)?;
    ch_setting(card, RF_PATH_B, central_ch, true)?;
    ch_setting(card, RF_PATH_A, central_ch, false)?;
    ch_setting(card, RF_PATH_B, central_ch, false)?;
    Ok(())
}

/// `_rxbb_bw`
pub(crate) fn rxbb_bw<L: Link>(card: &mut Card<L>, phy: u32, bw: u32) -> Done<L> {
    let mut kpath: u8 = 0;
    kpath = which_path(card, phy)?;
    for path in 0..2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        set_rxbb_bw(card, bw, path as u32)?;
    }
    Ok(())
}

/// `_addck_ori`
pub(crate) fn addck_ori<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.bb_set(R_ADDCK0, B_ADDCK0_MAN, 0)?;
    card.bb_set(R_ADDCK1, B_ADDCK1_MAN, 0)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_ADCCLK, 0)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_FLTRST, 0)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_FLTRST, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 0xf)?;
    card.wait(0x64)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_EN, 0)?;
    card.bb_set(R_PATH0_SAMPL_DLY_T_V1, 0x10, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 3)?;
    card.bb_set(R_ADDCK0, B_ADDCK0_TRG, 1)?;
    card.bb_set(R_ADDCK0, B_ADDCK0_TRG, 0)?;
    card.wait(1)?;
    card.bb_set(R_ADDCK0, B_ADDCK0, 1)?;
    card.dack.addck_timeout[0] = false;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(R_ADDCKR0, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[0] = true;
    }
    card.bb_set(R_PATH0_SAMPL_DLY_T_V1, 0x10, 0)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_EN, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 0xc)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_ADCCLK, 1)?;
    card.bb_set(R_ADDCK0, B_ADDCK0, 0)?;
    card.dack.addck_d[0][0] = card.bb_get(R_ADDCKR0, B_ADDCKR0_A0)? as u16;
    card.dack.addck_d[0][1] = card.bb_get(R_ADDCKR0, B_ADDCKR0_A1)? as u16;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 0)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_ADCCLK, 0)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_FLTRST, 0)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_FLTRST, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 0xf)?;
    card.wait(0x64)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_EN, 0)?;
    card.bb_set(R_PATH1_SAMPL_DLY_T_V1, 0x10, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 3)?;
    card.bb_set(R_ADDCK1, B_ADDCK1_TRG, 1)?;
    card.bb_set(R_ADDCK1, B_ADDCK1_TRG, 0)?;
    card.wait(1)?;
    card.bb_set(R_ADDCK1, B_ADDCK1, 1)?;
    card.dack.addck_timeout[1] = false;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(R_ADDCKR1, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[1] = true;
    }
    card.bb_set(R_PATH1_SAMPL_DLY_T_V1, 0x10, 0)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_EN, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15_H, 0xc)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_ADCCLK, 1)?;
    card.bb_set(R_ADDCK1, B_ADDCK1, 0)?;
    card.dack.addck_d[1][0] = card.bb_get(R_ADDCKR1, B_ADDCKR1_A0)? as u16;
    card.dack.addck_d[1][1] = card.bb_get(R_ADDCKR1, B_ADDCKR1_A1)? as u16;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0)?;
    Ok(())
}

/// `_addck_reload`
pub(crate) fn addck_reload<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RL1, card.dack.addck_d[0][0] as u32)?;
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RL0, card.dack.addck_d[0][1] as u32)?;
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RLS, 3)?;
    card.bb_set(R_ADDCK1_RL, B_ADDCK1_RL1, card.dack.addck_d[1][0] as u32)?;
    card.bb_set(R_ADDCK1_RL, B_ADDCK1_RL0, card.dack.addck_d[1][1] as u32)?;
    card.bb_set(R_ADDCK1_RL, B_ADDCK1_RLS, 3)?;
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

/// `_dack_manual_off`
pub(crate) fn dack_manual_off<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RLS, 0)?;
    card.bb_set(R_ADDCK1_RL, B_ADDCK1_RLS, 0)?;
    card.bb_set(R_DACKN0_CTL, B_DACKN0_EN, 0)?;
    card.bb_set(R_DACKN1_CTL, B_DACKN1_ON, 0)?;
    card.bb_set(R_DACKN2_CTL, B_DACKN2_ON, 0)?;
    card.bb_set(R_DACKN3_CTL, B_DACKN3_ON, 0)?;
    Ok(())
}

/// `_drck`
pub(crate) fn drck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut rck_d: u32 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.bb_set(R_DRCK, B_DRCK_EN, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(R_DRCK_RES, B_DRCK_POL)?;
        Ok(val != 0)
    })?;
    card.bb_set(R_DRCK, B_DRCK_EN, 0)?;
    card.bb_set(R_DRCK_FH, B_DRCK_LAT, 1)?;
    card.wait(1)?;
    card.bb_set(R_DRCK_FH, B_DRCK_LAT, 0)?;
    rck_d = card.bb_get(R_DRCK_RES, 0x7c00)?;
    card.bb_set(R_DRCK, B_DRCK_IDLE, 0)?;
    card.bb_set(R_DRCK, B_DRCK_VAL, rck_d)?;
    Ok(())
}

/// `_rxck_force`
pub(crate) fn rxck_force<L: Link>(card: &mut Card<L>, path: u32, force: bool, ck: u32) -> Done<L> {
    let mut bw: u32 = 0;
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_RXCK_ON, 0)?;
    if !force {
        return Ok(());
    }
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_RXCK_VAL, ck)?;
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_RXCK_ON, 1)?;
    match ck {
        ADC_480M => {
            bw = RTW89_CHANNEL_WIDTH_40;
        }
        ADC_960M => {
            bw = RTW89_CHANNEL_WIDTH_80;
        }
        ADC_1920M => {
            bw = RTW89_CHANNEL_WIDTH_160;
        }
        _ => {}
    }
    adc_cfg(card, bw as u8, path as u8)?;
    Ok(())
}

/// `_set_rx_dck`
pub(crate) fn set_rx_dck<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.rf_set(path as u8, RR_DCK1, RR_DCK1_CLR, 0)?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 0)?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 1)?;
    card.wait(0x3e8)?;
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
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
    if card.hal.cv > 0 {
        card.bb_set(R_DPD_COM + (path << 8), B_DPD_COM_OF, 1)?;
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
    let mut txagc: u8 = 0x38;
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    let mut is_fail: bool = false;
    rf_direct_cntrl(card, path, false)?;
    drf_direct_cntrl(card, path, false)?;
    dpk_kip_pwr_clk_on(card, path)?;
    dpk_kip_set_txagc(card, phy, path, txagc)?;
    dpk_rf_setting(card, gain, path, kidx)?;
    dpk_rx_dck(card, phy, path)?;
    dpk_kip_preset(card, phy, path, kidx)?;
    dpk_kip_set_rxagc(card, phy, path)?;
    dpk_table_select(card, path, kidx, gain)?;
    txagc = dpk_agc(card, phy, path, kidx, txagc, false, chanctx_idx)?;
    rfk_get_thermal(card, kidx, path)?;
    'error: {
        if txagc == 0xff {
            is_fail = true;
            break 'error;
        }
        dpk_idl_mpa(card, phy, path, kidx, gain)?;
        card.rf_set(path as u8, RR_MOD, RFREG_MASKMODE, RF_RX)?;
        dpk_fill_result(card, phy, path, kidx, gain, txagc)?;
    }
    if !is_fail {
        card.dpk.bp[path as usize][kidx as usize].path_ok = 1;
    } else {
        card.dpk.bp[path as usize][kidx as usize].path_ok = 0;
    }
    dpk_onoff(card, path, is_fail)?;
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
        0x1000000,
        val as u32,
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
    let mut cur_band: u8 = 0;
    let mut cur_ch: u8 = 0;
    let mut is_reload: bool = false;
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
    for i in 0..4 {
        backup_bb_reg_val[i as usize] = card.bb_get(BACKUP_BB_REGS[i as usize], MASKDWORD)?;
    }
    Ok(())
}

/// `_rfk_backup_kip_reg`
pub(crate) fn rfk_backup_kip_reg<L: Link>(
    card: &mut Card<L>,
    backup_kip_reg_val: &mut [u32],
) -> Done<L> {
    for i in 0..14 {
        backup_kip_reg_val[i as usize] = card.bb_get(BACKUP_KIP_REGS[i as usize], MASKDWORD)?;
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

/// `_rfk_bb_afe_restore`
pub(crate) fn rfk_bb_afe_restore<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kpath: u8,
) -> Done<L> {
    card.bb_set(R_ADC_FIFO, MASKHWORD, 0x303)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 0)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_CLKG_FORCE, 0)?;
    card.bb_set(R_P1_RFCTM, B_P1_CLKG_FORCE, 0)?;
    card.bb_set(R_TXCKEN_FORCE, B_TXCKEN_FORCE_ALL, 0)?;
    card.bb_set(R_FAHM, B_RXTD_CKEN, 0)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_GEN_ON, 0)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, B_TXRX_FORCE_VAL, 0x63)?;
    card.bb_set(R_P0_RXCK, B_P0_TXCK_ALL, 0)?;
    card.bb_set(R_P1_RXCK, B_P1_TXCK_ALL, 0)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL | B_UPD_CLK_ADC_ON, 0)?;
    card.bb_set(R_ADC_FIFO, MASKHWORD, 0)?;
    card.bb_set(R_P0_ADCFF_EN, B_P0_ADCFF_EN, 0)?;
    card.bb_set(R_P1_ADCFF_EN, B_P1_ADCFF_EN, 0)?;
    card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 0)?;
    card.bb_set(R_TXPWRB_H, B_TXPWRB_RDY, 0)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TXPW_RSTB, 1)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TXPW_RSTB, 2)?;
    card.bb_set(R_P1_TXPW_FORCE, B_P1_TXPW_RDY, 0)?;
    card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TXPW_RSTB, 1)?;
    card.bb_set(R_P1_TSSI_MV_AVG, B_P1_TXPW_RSTB, 2)?;
    Ok(())
}

/// `_rfk_bb_afe_setting`
pub(crate) fn rfk_bb_afe_setting<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kpath: u8,
) -> Done<L> {
    card.bb_set(R_ADC_FIFO, MASKHWORD, 0x303)?;
    card.bb_set(R_P0_ADCFF_EN, B_P0_ADCFF_EN, 1)?;
    card.bb_set(R_P1_ADCFF_EN, B_P1_ADCFF_EN, 1)?;
    card.bb_set(R_P0_RFCTM, B_P0_CLKG_FORCE, 3)?;
    card.bb_set(R_P1_RFCTM, B_P1_CLKG_FORCE, 3)?;
    card.bb_set(R_TXCKEN_FORCE, B_TXCKEN_FORCE_ALL, 0x1ffffff)?;
    card.bb_set(R_FAHM, B_RXTD_CKEN, 1)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_GEN_ON, 1)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, B_TXRX_FORCE_VAL, 0x3ff)?;
    card.bb_set(R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_CLKEN, 3)?;
    card.bb_set(R_IQK_DPK_RST, B_IQK_DPK_RST, 1)?;
    card.bb_set(R_P0_PATH_RST, B_P0_PATH_RST, 1)?;
    card.bb_set(R_P1_PATH_RST, B_P1_PATH_RST, 1)?;
    card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 1)?;
    card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
    card.bb_set(R_DCFO_WEIGHT, B_DAC_CLK_IDX, 1)?;
    txck_force(card, RF_PATH_A, true, DAC_960M)?;
    txck_force(card, RF_PATH_B, true, DAC_960M)?;
    rxck_force(card, RF_PATH_A, true, ADC_1920M)?;
    rxck_force(card, RF_PATH_B, true, ADC_1920M)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL | B_UPD_CLK_ADC_ON, 5)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1)?;
    card.bb_set(R_ANAPAR_PW15, MASKBYTE3, 0x1f)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR_PW15, MASKBYTE3, 0x13)?;
    card.bb_set(R_ANAPAR, MASKHWORD, 1)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR, MASKHWORD, 0x41)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_RSTB, 1)?;
    card.bb_set(R_ADC_FIFO, MASKHWORD, 0x3333)?;
    card.bb_set(R_TXPWRB_H, B_TXPWRB_RDY, 1)?;
    card.bb_set(R_DPD_OFT_EN, MASKLWORD, 0)?;
    card.bb_set(R_P1_TXPW_FORCE, B_P1_TXPW_RDY, 1)?;
    card.bb_set(R_P1_TXAGC_TH, MASKLWORD, 0)?;
    Ok(())
}

/// `_rfk_reload_bb_reg`
pub(crate) fn rfk_reload_bb_reg<L: Link>(card: &mut Card<L>, backup_bb_reg_val: &[u32]) -> Done<L> {
    for i in 0..4 {
        card.bb_set(
            BACKUP_BB_REGS[i as usize],
            MASKDWORD,
            backup_bb_reg_val[i as usize],
        )?;
    }
    Ok(())
}

/// `_rfk_reload_kip_reg`
pub(crate) fn rfk_reload_kip_reg<L: Link>(
    card: &mut Card<L>,
    backup_kip_reg_val: &[u32],
) -> Done<L> {
    for i in 0..14 {
        card.bb_set(
            BACKUP_KIP_REGS[i as usize],
            MASKDWORD,
            backup_kip_reg_val[i as usize],
        )?;
    }
    Ok(())
}

/// `_rfk_reload_rf_reg`
pub(crate) fn rfk_reload_rf_reg<L: Link>(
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

/// `_doiqk`
pub(crate) fn doiqk<L: Link>(
    card: &mut Card<L>,
    force: bool,
    phy_idx: u32,
    path: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let mut backup_bb_val: [u32; 4] = [0; 4];
    let mut backup_rf_val: [[u32; 8]; 2] = [[0; 8]; 2];
    let phy_map: u8 = 0;
    card.iqk.iqk_times = (card.iqk.iqk_times as u32 + 1) as u8;
    card.iqk.version = 0x2a;
    iqk_get_ch_info(card, phy_idx, path, chanctx_idx)?;
    rfk_backup_bb_reg(card, &mut backup_bb_val)?;
    rfk_backup_rf_reg(card, &mut backup_rf_val[path as usize], path)?;
    iqk_macbb_setting(card, phy_idx, path)?;
    iqk_preset(card, path)?;
    iqk_start_iqk(card, phy_idx, path)?;
    iqk_restore(card, path)?;
    iqk_afebb_restore(card, phy_idx, path)?;
    rfk_reload_bb_reg(card, &backup_bb_val)?;
    rfk_reload_rf_reg(card, &backup_rf_val[path as usize], path)?;
    Ok(())
}

/// `__rtw8852bx_bb_backup_tssi`
pub(crate) fn bb_backup_tssi<L: Link>(
    card: &mut Card<L>,
    idx: u32,
    bak: &mut Rtw8852bxBbTssiBak,
) -> Done<L> {
    let mut tmp: i32 = 0;
    bak.tx_path = card.bb_get(R_TXPATH_SEL, B_TXPATH_SEL_MSK)? as u8;
    bak.rx_path = card.bb_get(R_CHBW_MOD_V1, B_ANT_RX_SEG0)? as u8;
    bak.p0_rfmode = card.bb_get(R_P0_RFMODE, MASKDWORD)?;
    bak.p0_rfmode_ftm = card.bb_get(R_P0_RFMODE_FTM_RX, MASKDWORD)?;
    bak.p1_rfmode = card.bb_get(R_P1_RFMODE, MASKDWORD)?;
    bak.p1_rfmode_ftm = card.bb_get(R_P1_RFMODE_FTM_RX, MASKDWORD)?;
    tmp = card.bb_get(R_TXPWR, B_TXPWR_MSK)? as i32;
    bak.tx_pwr = ((((tmp as u32) << 23) as i32) >> 23) as i16;
    Ok(())
}

/// `__rtw8852bx_bb_restore_tssi`
pub(crate) fn bb_restore_tssi<L: Link>(
    card: &mut Card<L>,
    idx: u32,
    bak: &Rtw8852bxBbTssiBak,
) -> Done<L> {
    card.bb_set(R_TXPATH_SEL, B_TXPATH_SEL_MSK, bak.tx_path as u32)?;
    if bak.tx_path == 3 {
        card.bb_set(R_TXNSS_MAP, B_TXNSS_MAP_MSK, 4)?;
    } else {
        card.bb_set(R_TXNSS_MAP, B_TXNSS_MAP_MSK, 0)?;
    }
    card.bb_set(R_CHBW_MOD_V1, B_ANT_RX_SEG0, bak.rx_path as u32)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_PWR_EN, 1)?;
    card.bb_set(R_P0_RFMODE, MASKDWORD, bak.p0_rfmode)?;
    card.bb_set(R_P0_RFMODE_FTM_RX, MASKDWORD, bak.p0_rfmode_ftm)?;
    card.bb_set(R_P1_RFMODE, MASKDWORD, bak.p1_rfmode)?;
    card.bb_set(R_P1_RFMODE_FTM_RX, MASKDWORD, bak.p1_rfmode_ftm)?;
    card.bb_set(R_TXPWR, B_TXPWR_MSK, bak.tx_pwr as u32)?;
    Ok(())
}

/// `__rtw8852bx_bb_tx_mode_switch`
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

/// `_tssi_ch_to_idx`
pub(crate) fn tssi_ch_to_idx<L: Link>(card: &mut Card<L>, channel: u8) -> Done<L, u8> {
    let mut channel_index: u8 = 0;
    if channel >= 1 && channel <= 0xe {
        channel_index = (channel as i32 - 1) as u8;
    } else if channel >= 0x24 && channel <= 0x40 {
        channel_index = ((channel as i32 - 0x24) / 2 + 0xe) as u8;
    } else if channel >= 0x64 && channel <= 0x90 {
        channel_index = (((channel as i32 - 0x64) / 2 + 0xf) + 0xe) as u8;
    } else if channel >= 0x95 && channel <= 0xb1 {
        channel_index = (((channel as i32 - 0x95) / 2 + 0x26) + 0xe) as u8;
    } else {
        channel_index = 0;
    }
    Ok(channel_index)
}

/// `_tssi_get_cw_report`
pub(crate) fn tssi_get_cw_report<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    power: &[i16],
    tssi_cw_rpt: &mut [u32],
    chan: &Chan,
) -> Done<L, bool> {
    let mut tx_counter: u32 = 0;
    let mut tx_counter_tmp: u32 = 0;
    let retry: i32 = 0x64;
    let mut tmp: u32 = 0;
    let mut k: i32 = 0;
    for j in 0..2 {
        card.bb_set(TSSI_TRIGGER[path as usize], B_P0_TSSI_EN, 0)?;
        card.bb_set(TSSI_TRIGGER[path as usize], B_P0_TSSI_EN, 1)?;
        tx_counter = card.bb_get(R_TX_COUNTER, MASKLWORD)?;
        tmp = card.bb_get(TSSI_TRIGGER[path as usize], MASKDWORD)?;
        if j == 0 {
            tssi_hw_tx(card, phy, path, 0x64, 0x1388, power[j as usize], 1, chan)?;
        } else {
            tssi_hw_tx(
                card,
                phy,
                RF_PATH_ABCD,
                0x64,
                0x1388,
                power[j as usize],
                1,
                chan,
            )?;
        }
        tx_counter_tmp = card.bb_get(R_TX_COUNTER, MASKLWORD)?;
        tx_counter_tmp = tx_counter_tmp.wrapping_sub(tx_counter);
        k = 0;
        while k < retry {
            tmp = card.bb_get(TSSI_CW_RPT_ADDR[path as usize], B_TSSI_CWRPT_RDY)?;
            if tmp != 0 {
                break;
            }
            card.wait(0x1e)?;
            tx_counter_tmp = card.bb_get(R_TX_COUNTER, MASKLWORD)?;
            tx_counter_tmp = tx_counter_tmp.wrapping_sub(tx_counter);
            k = k.wrapping_add(1);
        }
        if k >= retry {
            tssi_hw_tx(card, phy, path, 0x64, 0x1388, power[j as usize], 0, chan)?;
            return Ok(false);
        }
        tssi_cw_rpt[j as usize] = card.bb_get(TSSI_CW_RPT_ADDR[path as usize], B_TSSI_CWRPT)?;
        tssi_hw_tx(card, phy, path, 0x64, 0x1388, power[j as usize], 0, chan)?;
        tx_counter_tmp = card.bb_get(R_TX_COUNTER, MASKLWORD)?;
        tx_counter_tmp = tx_counter_tmp.wrapping_sub(tx_counter);
    }
    Ok(true)
}

/// `_tssi_set_tssi_track`
pub(crate) fn tssi_set_tssi_track<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.bb_set(R_P0_TSSIC, B_P0_TSSIC_BYPASS, 0)?;
    } else {
        card.bb_set(R_P1_TSSIC, B_P1_TSSIC_BYPASS, 0)?;
    }
    Ok(())
}

/// `_tssi_set_txagc_offset_mv_avg`
pub(crate) fn tssi_set_txagc_offset_mv_avg<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
) -> Done<L> {
    if path == RF_PATH_A {
        card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_MIX, 0x10)?;
    } else {
        card.bb_set(R_P1_TSSI_MV_AVG, B_P1_RFCTM_DEL, 0x10)?;
    }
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

/// `_tssi_alimentk_dump_result`
pub(crate) fn tssi_alimentk_dump_result<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    Ok(())
}

/// `rtw8852bt_ext_loss_avg_update`
pub(crate) fn ext_loss_avg_update<L: Link>(
    card: &mut Card<L>,
    ext_loss_a: i8,
    ext_loss_b: i8,
) -> Done<L> {
    let mut ext_loss_avg: i8 = 0;
    let mut pwrofst: u8 = 0;
    if ext_loss_a == ext_loss_b {
        ext_loss_avg = ext_loss_a;
    } else {
        ext_loss_avg = (ext_loss_a as i32 - ext_loss_b as i32)
            .wrapping_abs()
            .min(0x60)
            .wrapping_sub(3) as i8;
        ext_loss_avg = (ext_loss_avg as i32 + ext_loss_a.min(ext_loss_b) as i32) as i8;
    }
    pwrofst = ((ext_loss_avg as i32 + 2) / 4 + 0x10).max(0x12) as u8;
    card.bb_set(R_PWOFST, B_PWOFST, pwrofst as u32)?;
    Ok(())
}

/// `_bw_setting`
pub(crate) fn bw_setting<L: Link>(card: &mut Card<L>, path: u32, bw: u32, dav: bool) -> Done<L> {
    let mut rf_reg18: u32 = 0;
    let reg18_addr: u32 = if dav { RR_CFGCH } else { RR_CFGCH_V1 };
    rf_reg18 = card.rf_get(path as u8, reg18_addr, RFREG_MASK)?;
    if rf_reg18 == INV_RF_DATA {
        return Ok(());
    }
    rf_reg18 &= !RR_CFGCH_BW;
    match bw {
        RTW89_CHANNEL_WIDTH_5 | RTW89_CHANNEL_WIDTH_10 | RTW89_CHANNEL_WIDTH_20 => {
            rf_reg18 |= 0xc00;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            rf_reg18 |= 0x800;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            rf_reg18 |= 0x400;
        }
        _ => {}
    }
    rf_reg18 &=
        (!(((RR_CFGCH_POW_LCK | RR_CFGCH_TRX_AH) | RR_CFGCH_BCN) | RR_CFGCH_BW2)) & RFREG_MASK;
    rf_reg18 |= RR_CFGCH_BW2;
    card.rf_set(path as u8, reg18_addr, RFREG_MASK, rf_reg18)?;
    Ok(())
}

/// `_ch_setting`
pub(crate) fn ch_setting<L: Link>(
    card: &mut Card<L>,
    path: u32,
    central_ch: u8,
    dav: bool,
) -> Done<L> {
    let reg18_addr: u32 = if dav { RR_CFGCH } else { RR_CFGCH_V1 };
    let is_2g_ch: bool = central_ch <= 0xe;
    let mut rf_reg18: u32 = 0;
    rf_reg18 = card.rf_get(path as u8, reg18_addr, RFREG_MASK)?;
    rf_reg18 &= !(((((RR_CFGCH_BAND1 | RR_CFGCH_POW_LCK) | RR_CFGCH_TRX_AH) | RR_CFGCH_BCN)
        | RR_CFGCH_BAND0)
        | RR_CFGCH_CH);
    rf_reg18 |= central_ch as u32;
    if !is_2g_ch {
        rf_reg18 |= 0x10100;
    }
    rf_reg18 &=
        (!(((RR_CFGCH_POW_LCK | RR_CFGCH_TRX_AH) | RR_CFGCH_BCN) | RR_CFGCH_BW2)) & RFREG_MASK;
    rf_reg18 |= RR_CFGCH_BW2;
    if path == RF_PATH_A && dav {
        set_ch(card, rf_reg18)?;
    } else {
        card.rf_set(path as u8, reg18_addr, RFREG_MASK, rf_reg18)?;
    }
    card.rf_set(path as u8, RR_LCKST, RR_LCKST_BIN, 0)?;
    card.rf_set(path as u8, RR_LCKST, RR_LCKST_BIN, 1)?;
    Ok(())
}

/// `_set_rxbb_bw`
pub(crate) fn set_rxbb_bw<L: Link>(card: &mut Card<L>, bw: u32, path: u32) -> Done<L> {
    card.rf_set(path as u8, RR_LUTWE2, RR_LUTWE2_RTXBW, 1)?;
    card.rf_set(path as u8, RR_LUTWA, RR_LUTWA_M2, 0x12)?;
    if bw == RTW89_CHANNEL_WIDTH_20 {
        card.rf_set(path as u8, RR_LUTWD0, RR_LUTWD0_LB, 0x1b)?;
    } else if bw == RTW89_CHANNEL_WIDTH_40 {
        card.rf_set(path as u8, RR_LUTWD0, RR_LUTWD0_LB, 0x13)?;
    } else if bw == RTW89_CHANNEL_WIDTH_80 {
        card.rf_set(path as u8, RR_LUTWD0, RR_LUTWD0_LB, 0xb)?;
    } else {
        card.rf_set(path as u8, RR_LUTWD0, RR_LUTWD0_LB, 3)?;
    }
    card.rf_set(path as u8, RR_LUTWE2, RR_LUTWE2_RTXBW, 0)?;
    Ok(())
}

/// `_dack_s0`
pub(crate) fn dack_s0<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut done: bool = false;
    let mut ret: i32 = 0;
    txck_force(card, RF_PATH_A, true, DAC_160M)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_ANAPAR_PW15, 0x10000000, 1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_EN1, 0)?;
    card.wait(0x64)?;
    card.bb_set(R_DCOF1, B_DCOF1_VAL, 0x30)?;
    card.bb_set(R_DCOF9, B_DCOF9_VAL, 0x30)?;
    dack_reset(card, RF_PATH_A)?;
    card.bb_set(R_DCOF1, B_DCOF1_S, 1)?;
    card.wait(1)?;
    card.dack.msbk_timeout[0] = false;
    ret = card.poll(1, 0x4e20, |card| {
        done = dack_s0_poll(card)?;
        Ok(done)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[0] = true;
    }
    card.bb_set(R_DCOF1, B_DCOF1_S, 0)?;
    txck_force(card, RF_PATH_A, false, DAC_960M)?;
    dack_backup_s0(card)?;
    dack_reload(card, RF_PATH_A)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 0)?;
    Ok(())
}

/// `_dack_s1`
pub(crate) fn dack_s1<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut done: bool = false;
    let mut ret: i32 = 0;
    txck_force(card, RF_PATH_B, true, DAC_160M)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1)?;
    card.bb_set(R_ANAPAR_PW15, 0x10000000, 1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_EN1, 0)?;
    card.wait(0x64)?;
    card.bb_set(R_DACK1_K, B_DACK1_VAL, 0x30)?;
    card.bb_set(R_DACK2_K, B_DACK2_VAL, 0x30)?;
    dack_reset(card, RF_PATH_B)?;
    card.bb_set(R_DACK1_K, B_DACK1_EN, 1)?;
    card.wait(1)?;
    card.dack.msbk_timeout[1] = false;
    ret = card.poll(1, 0x2710, |card| {
        done = dack_s1_poll(card)?;
        Ok(done)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[1] = true;
    }
    card.bb_set(R_DACK1_K, B_DACK1_EN, 0)?;
    txck_force(card, RF_PATH_B, false, DAC_960M)?;
    dack_backup_s1(card)?;
    dack_reload(card, RF_PATH_B)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0)?;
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
    let mut goout: u8 = 0;
    let mut agc_cnt: u8 = 0;
    let mut limited_rxbb: u8 = 0;
    let mut gl_cnt: u8 = 0;
    let mut tmp_txagc: u8 = 0;
    let mut tmp_rxbb: u8 = 0;
    let mut tmp_gl_idx: u8 = 0;
    let mut step: u8 = 0;
    let mut limit: i32 = 0xc8;
    let mut offset: i8 = 0;
    let mut dgain: u16 = 0;
    let mut rf_18: u32 = 0;
    tmp_txagc = init_txagc;
    tmp_rxbb = card.rf_get(path as u8, RR_MOD, RFREG_MASKRXBB)? as u8;
    rf_18 = card.rf_get(path as u8, RR_CFGCH, RFREG_MASK)?;
    loop {
        'choice: {
            match step as u32 {
                DPK_AGC_STEP_SYNC_DGAIN => {
                    dpk_sync(card, phy, path, kidx)?;
                    if agc_cnt == 0 {
                        if chan.band_width < 2 {
                            dpk_bypass_rxcfir(card, path, true)?;
                        } else {
                            dpk_lbk_rxiqk(card, phy, path, tmp_rxbb, rf_18)?;
                        }
                    }
                    if dpk_sync_check(card, path, kidx)? == true {
                        tmp_txagc = 0xff;
                        goout = 1;
                        break 'choice;
                    }
                    dgain = dpk_dgain_read(card)?;
                    offset = dpk_dgain_mapping(card, dgain)?;
                    if loss_only || limited_rxbb == 1 || offset == 0 {
                        step = 2;
                    } else {
                        step = 1;
                    }
                }
                DPK_AGC_STEP_GAIN_ADJ => {
                    tmp_rxbb = card.rf_get(path as u8, RR_MOD, RFREG_MASKRXBB)? as u8;
                    if tmp_rxbb as i32 + offset as i32 > 0x1f {
                        tmp_rxbb = 0x1f;
                        limited_rxbb = 1;
                    } else if (tmp_rxbb as i32 + offset as i32) < 0 {
                        tmp_rxbb = 0;
                        limited_rxbb = 1;
                    } else {
                        tmp_rxbb = (tmp_rxbb as i32 + offset as i32) as u8;
                    }
                    card.rf_set(path as u8, RR_MOD, RFREG_MASKRXBB, tmp_rxbb as u32)?;
                    if chan.band_width == RTW89_CHANNEL_WIDTH_80 {
                        dpk_lbk_rxiqk(card, phy, path, tmp_rxbb, rf_18)?;
                    }
                    if dgain > 0x782 || dgain < 0x156 {
                        step = 0;
                    } else {
                        step = 2;
                    }
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_GAIN_LOSS_IDX => {
                    dpk_gainloss(card, phy, path, kidx)?;
                    tmp_gl_idx = dpk_gainloss_read(card)?;
                    if (tmp_gl_idx == 0 && dpk_pas_read(card, path, 1)?) || tmp_gl_idx >= 7 {
                        step = 3;
                    } else if tmp_gl_idx == 0 {
                        step = 4;
                    } else {
                        step = 5;
                    }
                    gl_cnt = (gl_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_GL_GT_CRITERION => {
                    if tmp_txagc == 0x2e || tmp_txagc == card.dpk.max_dpk_txagc[path as usize] {
                        goout = 1;
                    } else {
                        tmp_txagc = dpk_set_offset(card, phy, path, tmp_txagc, 3)?;
                    }
                    step = 2;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_GL_LT_CRITERION => {
                    if tmp_txagc == 0x3f || tmp_txagc == card.dpk.max_dpk_txagc[path as usize] {
                        goout = 1;
                    } else {
                        tmp_txagc = dpk_set_offset(card, phy, path, tmp_txagc, -2)?;
                    }
                    step = 2;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_SET_TX_GAIN => {
                    tmp_txagc = dpk_set_offset(card, phy, path, tmp_txagc, tmp_gl_idx as i8)?;
                    goout = 1;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                _ => {
                    goout = 1;
                }
            }
        }
        if !(goout == 0 && agc_cnt < 6 && {
            let old = limit;
            limit = limit.wrapping_sub(1);
            old
        } > 0)
        {
            break;
        }
    }
    if gl_cnt >= 6 {
        dpk_pas_read(card, path, 0)?;
    }
    Ok(tmp_txagc)
}

/// `_dpk_fill_result`
pub(crate) fn dpk_fill_result<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    gain: u8,
    txagc: u8,
) -> Done<L> {
    let gs: u8 = card.dpk.dpk_gs[phy as usize];
    let pwsf: u16 = 0x78;
    card.bb_set(R_COEF_SEL + (path << 8), 0x100, kidx as u32)?;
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
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_MDPD, 0)?;
    card.dpk.bp[path as usize][kidx as usize].gs = gs;
    if card.dpk.dpk_gs[phy as usize] == 0x7f {
        card.bb_set(
            (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
            MASKDWORD,
            0x7f7f7f,
        )?;
    } else {
        card.bb_set(
            (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
            MASKDWORD,
            0x5b5b5b,
        )?;
    }
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        B_DPD_ORDER_V1,
        card.dpk.dpk_order[path as usize],
    )?;
    card.bb_set(R_DPD_V1 + (path << 8), MASKDWORD, 0)?;
    card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_SEL, 0)?;
    Ok(())
}

/// `_dpk_idl_mpa`
pub(crate) fn dpk_idl_mpa<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    gain: u8,
) -> Done<L> {
    if (card.dpk.bp[path as usize][kidx as usize].bw) < RTW89_CHANNEL_WIDTH_80
        && card.dpk.bp[path as usize][kidx as usize].band == RTW89_BAND_5G
    {
        dpk_set_mdpd_para(card, path, 2)?;
    } else {
        dpk_set_mdpd_para(card, path, 0)?;
    }
    dpk_one_shot(card, phy, path, MDPK_IDL)?;
    Ok(())
}

/// `_dpk_kip_preset`
pub(crate) fn dpk_kip_preset<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
) -> Done<L> {
    dpk_tpg_sel(card, path, kidx)?;
    dpk_one_shot(card, phy, path, KIP_PRESET)?;
    Ok(())
}

/// `_dpk_kip_pwr_clk_on`
pub(crate) fn dpk_kip_pwr_clk_on<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x807f030a)?;
    card.bb_set(R_CFIR_SYS + (path << 8), MASKDWORD, 0xce000a08)?;
    Ok(())
}

/// `_dpk_kip_set_rxagc`
pub(crate) fn dpk_kip_set_rxagc<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.bb_set(R_KIP_MOD, B_KIP_MOD, 0x50220)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    dpk_one_shot(card, phy, path, DPK_RXAGC)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    Ok(())
}

/// `_dpk_kip_set_txagc`
pub(crate) fn dpk_kip_set_txagc<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    txagc: u8,
) -> Done<L> {
    let mut val: u8 = 0;
    val = dpk_txagc_check_8852bt(card, path, txagc)?;
    card.rf_set(path as u8, RR_TXAGC, RFREG_MASK, val as u32)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    dpk_one_shot(card, phy, path, DPK_TXAGC)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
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
        card.rf_set(path as u8, RR_MOD, RFREG_MASK, 0x50220)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_FATT, 0xf2)?;
        card.rf_set(path as u8, RR_LUTDBG, RR_LUTDBG_TIA, 1)?;
        card.rf_set(path as u8, RR_TIA, RR_TIA_N6, 1)?;
    } else {
        card.rf_set(path as u8, RR_MOD, RFREG_MASK, 0x50220)?;
        card.rf_set(path as u8, RR_RXA2, RR_RAA2_SWATT, 5)?;
        card.rf_set(path as u8, RR_LUTDBG, RR_LUTDBG_TIA, 1)?;
        card.rf_set(path as u8, RR_TIA, RR_TIA_N6, 1)?;
        card.rf_set(path as u8, RR_RXA_LNA, RFREG_MASK, 0x920fc)?;
        card.rf_set(path as u8, RR_XALNA2, RFREG_MASK, 0x2c0)?;
        card.rf_set(path as u8, RR_IQGEN, RFREG_MASK, 0x38800)?;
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
pub(crate) fn dpk_rx_dck<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 0)?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 1)?;
    card.wait(0x258)?;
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

/// `_drf_direct_cntrl`
pub(crate) fn drf_direct_cntrl<L: Link>(card: &mut Card<L>, path: u32, is_bybb: bool) -> Done<L> {
    if is_bybb {
        card.rf_set(path as u8, RR_BBDC, RR_BBDC_SEL, 1)?;
    } else {
        card.rf_set(path as u8, RR_BBDC, RR_BBDC_SEL, 0)?;
    }
    Ok(())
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

/// `_rfk_get_thermal`
pub(crate) fn rfk_get_thermal<L: Link>(card: &mut Card<L>, kidx: u8, path: u32) -> Done<L> {
    card.rf_set(path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.rf_set(path as u8, RR_TM, RR_TM_TRI, 0)?;
    card.rf_set(path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.wait(0xc8)?;
    card.dpk.bp[path as usize][kidx as usize].ther_dpk =
        card.rf_get(path as u8, RR_TM, RR_TM_VAL)? as u8;
    Ok(())
}

/// `_txck_force`
pub(crate) fn txck_force<L: Link>(card: &mut Card<L>, path: u32, force: bool, ck: u32) -> Done<L> {
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_TXCK_ON, 0)?;
    if !force {
        return Ok(());
    }
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_TXCK_VAL, ck)?;
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_TXCK_ON, 1)?;
    Ok(())
}

/// `_iqk_afebb_restore`
pub(crate) fn iqk_afebb_restore<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x303)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 0)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_CLKG_FORCE, 0)?;
    card.bb_set(R_P1_RFCTM, B_P1_CLKG_FORCE, 0)?;
    card.bb_set(R_TXCKEN_FORCE, B_TXCKEN_FORCE_ALL, 0)?;
    card.bb_set(R_FAHM, B_RXTD_CKEN, 0)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_GEN_ON, 0)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, 0x1f, 3)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, 0x3e0, 3)?;
    card.bb_set(R_P0_RXCK, B_P0_TXCK_ALL, 0)?;
    card.bb_set(R_P1_RXCK, B_P1_TXCK_ALL, 0)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL | B_UPD_CLK_ADC_ON, 0)?;
    card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 0)?;
    card.bb_set(R_RXCCA, B_RXCCA_DIS, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0)?;
    card.bb_set(R_P0_ADCFF_EN, B_P0_ADCFF_EN, 0)?;
    card.bb_set(R_P1_ADCFF_EN, B_P1_ADCFF_EN, 0)?;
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
    let idx: u8 = 0;
    let mut reg_rf18: u32 = 0;
    let mut reg_35c: u32 = 0;
    reg_rf18 = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    reg_35c = card.bb_get(R_CIRST, B_CIRST_SYN)?;
    card.iqk.iqk_band[path as usize] = chan.band_type as u8;
    card.iqk.iqk_bw[path as usize] = chan.band_width as u8;
    card.iqk.iqk_ch[path as usize] = chan.channel;
    card.iqk.iqk_mcc_ch[idx as usize][path as usize] = chan.channel;
    card.iqk.iqk_table_idx[path as usize] = idx;
    Ok(())
}

/// `_iqk_macbb_setting`
pub(crate) fn iqk_macbb_setting<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x303)?;
    card.bb_set(R_P0_RFCTM, B_P0_GOT_TXRX, 3)?;
    card.bb_set(R_P1_RFCTM, B_P1_GOT_TXRX, 3)?;
    card.bb_set(R_P0_ADCFF_EN, B_P0_ADCFF_EN, 1)?;
    card.bb_set(R_P1_ADCFF_EN, B_P1_ADCFF_EN, 1)?;
    card.bb_set(R_P0_RFCTM, B_P0_CLKG_FORCE, 3)?;
    card.bb_set(R_P1_RFCTM, B_P0_CLKG_FORCE, 3)?;
    card.bb_set(R_TXCKEN_FORCE, B_TXCKEN_FORCE_ALL, 0x1ffffff)?;
    card.bb_set(R_FAHM, B_RXTD_CKEN, 1)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_GEN_ON, 1)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, B_TXRX_FORCE_VAL, 0x3ff)?;
    card.bb_set(R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_CLKEN, 3)?;
    card.bb_set(R_IQK_DPK_RST, B_IQK_DPK_RST, 1)?;
    card.bb_set(R_P0_PATH_RST, B_P0_PATH_RST, 1)?;
    card.bb_set(R_P1_PATH_RST, B_P1_PATH_RST, 1)?;
    card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 1)?;
    card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
    card.bb_set(R_DCFO_WEIGHT, B_DAC_CLK_IDX, 1)?;
    txck_force(card, RF_PATH_A, true, DAC_960M)?;
    txck_force(card, RF_PATH_B, true, DAC_960M)?;
    rxck_force(card, RF_PATH_A, true, ADC_1920M)?;
    rxck_force(card, RF_PATH_B, true, ADC_1920M)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_ON, 1)?;
    card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL, 2)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1)?;
    card.wait(0xa)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x1f)?;
    card.wait(0xa)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x13)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 1)?;
    card.wait(0xa)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0x41)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_RSTB, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x3333)?;
    Ok(())
}

/// `_iqk_preset`
pub(crate) fn iqk_preset<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let idx: u8 = 0;
    card.bb_set(R_COEF_SEL + ((path as u32) << 8), 1, idx as u32)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 8, idx as u32)?;
    card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
    card.bb_set(R_RXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
    card.rf_set(path, RR_BBDC, RR_BBDC_SEL, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x81ff010a)?;
    Ok(())
}

/// `_iqk_restore`
pub(crate) fn iqk_restore<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    if card.iqk.is_nbiqk {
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
    } else {
        card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
        card.bb_set(R_RXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
    }
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0xe19 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 0)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
    card.bb_set(R_KIP_CLK, MASKDWORD, 0)?;
    card.bb_set(R_IQRSN, B_IQRSN_K2, 0)?;
    card.bb_set(R_CFIR_SYS + ((path as u32) << 8), 0x10000000, 0)?;
    card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 0)?;
    card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 0)?;
    card.rf_set(path, RR_MOD, RR_MOD_MASK, 3)?;
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 1)?;
    card.rf_set(path, RR_BBDC, RR_BBDC_SEL, 1)?;
    Ok(())
}

/// `_iqk_start_iqk`
pub(crate) fn iqk_start_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    iqk_by_path(card, phy_idx, path)?;
    Ok(())
}

/// `_tssi_hw_tx`
pub(crate) fn tssi_hw_tx<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    cnt: u16,
    period: u16,
    pwr_dbm: i16,
    enable: u8,
    chan: &Chan,
) -> Done<L> {
    let mut rx_path: u32 = 0;
    if path == RF_PATH_A {
        rx_path = RF_A;
    } else if path == RF_PATH_B {
        rx_path = RF_B;
    } else if path == RF_PATH_AB {
        rx_path = RF_AB;
    } else {
        rx_path = RF_ABCD;
    }
    if enable != 0 {
        bb_set_plcp_tx(card)?;
        bb_cfg_tx_path(card, path as u8)?;
        bb_ctrl_rx_path(card, rx_path, chan)?;
        bb_set_power(card, pwr_dbm, phy)?;
    }
    bb_set_pmac_pkt_tx(card, enable, cnt, period, 0x14, phy, chan)?;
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

/// `_set_ch`
pub(crate) fn set_ch<L: Link>(card: &mut Card<L>, val: u32) -> Done<L> {
    let mut timeout: bool = false;
    let mut bak: u32 = 0;
    bak = card.rf_get(0, RR_LDO, RFREG_MASK)?;
    card.rf_set(0, RR_LDO, RR_LDO_SEL, 1)?;
    timeout = set_s0_arfc18(card, val)?;
    card.rf_set(0, RR_LDO, RFREG_MASK, bak)?;
    if !timeout {
        lck_check(card)?;
    }
    Ok(())
}

/// `_dack_backup_s0`
pub(crate) fn dack_backup_s0<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    for i in 0..16 {
        card.bb_set(R_DCOF0, B_DCOF0_V, i as u32)?;
        card.dack.msbk_d[0][0][i as usize] = card.bb_get(R_DACK_S0P2, B_DACK_S0M0)? as u8;
        card.bb_set(R_DCOF8, B_DCOF8_V, i as u32)?;
        card.dack.msbk_d[0][1][i as usize] = card.bb_get(R_DACK_S0P3, B_DACK_S0M1)? as u8;
    }
    card.dack.biask_d[0][0] = card.bb_get(R_DACK_BIAS00, B_DACK_BIAS00)? as u16;
    card.dack.biask_d[0][1] = card.bb_get(R_DACK_BIAS01, B_DACK_BIAS01)? as u16;
    card.dack.dadck_d[0][0] = card.bb_get(R_DACK_DADCK00, B_DACK_DADCK00)? as u8;
    card.dack.dadck_d[0][1] = card.bb_get(R_DACK_DADCK01, B_DACK_DADCK01)? as u8;
    Ok(())
}

/// `_dack_reload`
pub(crate) fn dack_reload<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    for i in 0..2 {
        dack_reload_by_path(card, path as u8, i)?;
    }
    Ok(())
}

/// `_dack_reset`
pub(crate) fn dack_reset<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.bb_set(R_DCOF0, B_DCOF0_RST, 0)?;
        card.bb_set(R_DCOF0, B_DCOF0_RST, 1)?;
    } else {
        card.bb_set(R_DACK10, B_DACK10_RST, 0)?;
        card.bb_set(R_DACK10, B_DACK10_RST, 1)?;
    }
    Ok(())
}

/// `_dack_s0_poll`
pub(crate) fn dack_s0_poll<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    if card.bb_get(R_DACK_S0P0, B_DACK_S0P0_OK)? == 0
        || card.bb_get(R_DACK_S0P1, B_DACK_S0P1_OK)? == 0
        || card.bb_get(R_DACK_S0P2, B_DACK_S0P2_OK)? == 0
        || card.bb_get(R_DACK_S0P3, B_DACK_S0P3_OK)? == 0
    {
        return Ok(false);
    }
    Ok(true)
}

/// `_dack_backup_s1`
pub(crate) fn dack_backup_s1<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1)?;
    for i in 0..16 {
        card.bb_set(R_DACK10, B_DACK10, i as u32)?;
        card.dack.msbk_d[1][0][i as usize] = card.bb_get(R_DACK10S, B_DACK10S)? as u8;
        card.bb_set(R_DACK11, B_DACK11, i as u32)?;
        card.dack.msbk_d[1][1][i as usize] = card.bb_get(R_DACK11S, B_DACK11S)? as u8;
    }
    card.dack.biask_d[1][0] = card.bb_get(R_DACK_BIAS10, B_DACK_BIAS10)? as u16;
    card.dack.biask_d[1][1] = card.bb_get(R_DACK_BIAS11, B_DACK_BIAS11)? as u16;
    card.dack.dadck_d[1][0] = card.bb_get(R_DACK_DADCK10, B_DACK_DADCK10)? as u8;
    card.dack.dadck_d[1][1] = card.bb_get(R_DACK_DADCK11, B_DACK_DADCK11)? as u8;
    Ok(())
}

/// `_dack_s1_poll`
pub(crate) fn dack_s1_poll<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    if card.bb_get(R_DACK_S1P0, B_DACK_S1P0_OK)? == 0
        || card.bb_get(R_DACK_S1P1, B_DACK_S1P1_OK)? == 0
        || card.bb_get(R_DACK_S1P2, B_DACK_S1P2_OK)? == 0
        || card.bb_get(R_DACK_S1P3, B_DACK_S1P3_OK)? == 0
    {
        return Ok(false);
    }
    Ok(true)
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
        card.bb_set(R_RXIQC + (path << 8), B_RXIQC_BYPASS2, 0)?;
        card.bb_set(R_RXIQC + (path << 8), B_RXIQC_BYPASS, 0)?;
    }
    Ok(())
}

/// `_dpk_dgain_mapping`
pub(crate) fn dpk_dgain_mapping<L: Link>(card: &mut Card<L>, dgain: u16) -> Done<L, i8> {
    let mut bnd: [u16; 15] = [
        0xbf1, 0xaa5, 0x97d, 0x875, 0x789, 0x6b7, 0x5fc, 0x556, 0x4c1, 0x43d, 0x3c7, 0x35e, 0x2ac,
        0x262, 0x220,
    ];
    let mut offset: i8 = 0;
    if dgain >= bnd[0] {
        offset = 6;
    } else if bnd[0] > dgain && dgain >= bnd[1] {
        offset = 6;
    } else if bnd[1] > dgain && dgain >= bnd[2] {
        offset = 5;
    } else if bnd[2] > dgain && dgain >= bnd[3] {
        offset = 4;
    } else if bnd[3] > dgain && dgain >= bnd[4] {
        offset = 3;
    } else if bnd[4] > dgain && dgain >= bnd[5] {
        offset = 2;
    } else if bnd[5] > dgain && dgain >= bnd[6] {
        offset = 1;
    } else if bnd[6] > dgain && dgain >= bnd[7] {
        offset = 0;
    } else if bnd[7] > dgain && dgain >= bnd[8] {
        offset = -1;
    } else if bnd[8] > dgain && dgain >= bnd[9] {
        offset = -2;
    } else if bnd[9] > dgain && dgain >= bnd[10] {
        offset = -3;
    } else if bnd[10] > dgain && dgain >= bnd[11] {
        offset = -4;
    } else if bnd[11] > dgain && dgain >= bnd[12] {
        offset = -5;
    } else if bnd[12] > dgain && dgain >= bnd[13] {
        offset = -6;
    } else if bnd[13] > dgain && dgain >= bnd[14] {
        offset = -7;
    } else if bnd[14] > dgain {
        offset = -8;
    } else {
        offset = 0;
    }
    Ok(offset)
}

/// `_dpk_dgain_read`
pub(crate) fn dpk_dgain_read<L: Link>(card: &mut Card<L>) -> Done<L, u16> {
    let mut dgain: u16 = 0;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0)?;
    dgain = card.bb_get(R_RPT_COM, B_PRT_COM_DCI)? as u16;
    Ok(dgain)
}

/// `_dpk_gainloss`
pub(crate) fn dpk_gainloss<L: Link>(card: &mut Card<L>, phy: u32, path: u32, kidx: u8) -> Done<L> {
    dpk_one_shot(card, phy, path, GAIN_LOSS)?;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 6)?;
    card.bb_set(R_DPK_CFG2, B_DPK_CFG2_ST, 1)?;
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
    cur_rxbb: u8,
    rf_18: u32,
) -> Done<L> {
    card.bb_set(R_MDPK_RX_DCK, B_MDPK_RX_DCK_EN, 1)?;
    card.bb_set(R_IQK_RES + (path << 8), B_IQK_RES_RXCFIR, 0)?;
    card.rf_set(path as u8, RR_RSV4, RFREG_MASK, rf_18)?;
    card.rf_set(path as u8, RR_MOD, RFREG_MASKMODE, 0xd)?;
    card.rf_set(path as u8, RR_RXK, RR_RXK_PLLEN, 1)?;
    if cur_rxbb >= 0x11 {
        card.rf_set(path as u8, RR_TXIQK, RR_TXIQK_ATT1, 0x13)?;
    } else if cur_rxbb <= 0xa {
        card.rf_set(path as u8, RR_TXIQK, RR_TXIQK_ATT1, 0)?;
    } else {
        card.rf_set(path as u8, RR_TXIQK, RR_TXIQK_ATT1, 5)?;
    }
    card.rf_set(path as u8, RR_XGLNA2, RR_XGLNA2_SW, 0)?;
    card.rf_set(path as u8, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
    card.rf_set(path as u8, RR_RXKPLL, RFREG_MASK, 0x80014)?;
    card.wait(0x64)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x25)?;
    dpk_one_shot(card, phy, path, LBK_RXIQK)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path as u8, RR_RXK, RR_RXK_PLLEN, 0)?;
    card.bb_set(R_MDPK_RX_DCK, B_MDPK_RX_DCK_EN, 0)?;
    card.bb_set(R_KPATH_CFG, B_KPATH_CFG_ED, 0)?;
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_DI, 1)?;
    card.rf_set(path as u8, RR_MOD, RFREG_MASKMODE, 5)?;
    Ok(())
}

/// `_dpk_pas_read`
pub(crate) fn dpk_pas_read<L: Link>(card: &mut Card<L>, path: u32, is_check: u8) -> Done<L, bool> {
    let mut val1_i: u32 = 0;
    let mut val1_q: u32 = 0;
    let mut val2_i: u32 = 0;
    let mut val2_q: u32 = 0;
    card.bb_set(R_KIP_RPT1, MASKBYTE2, 6)?;
    card.bb_set(R_DPK_CFG2, B_DPK_CFG2_ST, 0)?;
    card.bb_set(R_DPK_CFG3, MASKBYTE2, 8)?;
    if is_check != 0 {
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
        return Ok(true);
    }
    Ok(false)
}

/// `_dpk_set_offset`
pub(crate) fn dpk_set_offset<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    mut txagc: u8,
    gain_offset: i8,
) -> Done<L, u8> {
    txagc = card.rf_get(path as u8, RR_TXAGC, RFREG_MASK)? as u8;
    if (txagc as i32 - gain_offset as i32) < 0x2e {
        txagc = 0x2e;
    } else if txagc as i32 - gain_offset as i32 > 0x3f {
        txagc = 0x3f;
    } else {
        txagc = (txagc as i32 - gain_offset as i32) as u8;
    }
    dpk_kip_set_txagc(card, phy, path, txagc)?;
    Ok(txagc)
}

/// `_dpk_sync`
pub(crate) fn dpk_sync<L: Link>(card: &mut Card<L>, phy: u32, path: u32, kidx: u8) -> Done<L> {
    dpk_one_shot(card, phy, path, SYNC)?;
    Ok(())
}

/// `_dpk_sync_check`
pub(crate) fn dpk_sync_check<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L, bool> {
    let mut corr_val: u8 = 0;
    let mut corr_idx: u8 = 0;
    let mut dc_i: u16 = 0;
    let mut dc_q: u16 = 0;
    let mut corr: u32 = 0;
    let mut dc: u32 = 0;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0)?;
    corr = card.bb_get(R_RPT_COM, MASKDWORD)?;
    corr_idx = (corr & B_PRT_COM_CORI) as u8;
    corr_val = ((corr & B_PRT_COM_CORV) >> 8) as u8;
    card.dpk.corr_idx[path as usize][kidx as usize] = corr_idx;
    card.dpk.corr_val[path as usize][kidx as usize] = corr_val;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 9)?;
    dc = card.bb_get(R_RPT_COM, MASKDWORD)?;
    dc_i = ((dc & B_PRT_COM_DCI) >> 16) as u16;
    dc_q = (dc & B_PRT_COM_DCQ) as u16;
    dc_i = ((((dc_i as u32) << 20) as i32) >> 20).wrapping_abs() as u16;
    dc_q = ((((dc_q as u32) << 20) as i32) >> 20).wrapping_abs() as u16;
    card.dpk.dc_i[path as usize][kidx as usize] = dc_i;
    card.dpk.dc_q[path as usize][kidx as usize] = dc_q;
    if dc_i > 0xc8 || dc_q > 0xc8 || corr_val < 0xaa {
        return Ok(true);
    } else {
        return Ok(false);
    }
    Ok(false)
}

/// `_dpk_one_shot`
pub(crate) fn dpk_one_shot<L: Link>(card: &mut Card<L>, phy: u32, path: u32, id: u32) -> Done<L> {
    let mut dpk_cmd: u16 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    dpk_cmd = ((id << 8) | (0x19 + (path << 4))) as u16;
    card.bb_set(R_NCTL_CFG, MASKDWORD, dpk_cmd as u32)?;
    ret = card.poll(1, 0x7530, |card| {
        val = card.bb_get(R_RFK_ST, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    card.wait(1)?;
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x30000)?;
    ret = card.poll(1, 0x7d0, |card| {
        val = card.bb_get(R_RPT_COM, MASKLWORD)?;
        Ok(val == 0x8000)
    })?;
    card.bb_set(R_NCTL_N1, MASKBYTE0, 0)?;
    Ok(())
}

/// `_dpk_set_mdpd_para`
pub(crate) fn dpk_set_mdpd_para<L: Link>(card: &mut Card<L>, path: u32, order: u8) -> Done<L> {
    match order as u32 {
        0 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, order as u32)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 3)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_MAN, 1)?;
            card.dpk.dpk_order[path as usize] = 3;
        }
        1 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, order as u32)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 0)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_MAN, 0)?;
            card.dpk.dpk_order[path as usize] = 1;
        }
        2 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, order as u32)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 0)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_MAN, 0)?;
            card.dpk.dpk_order[path as usize] = 0;
        }
        _ => {}
    }
    Ok(())
}

/// `_dpk_tpg_sel`
pub(crate) fn dpk_tpg_sel<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_80 {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 0)?;
    } else if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_40 {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 2)?;
    } else {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 1)?;
    }
    Ok(())
}

/// `_dpk_txagc_check_8852bt`
pub(crate) fn dpk_txagc_check_8852bt<L: Link>(
    card: &mut Card<L>,
    path: u32,
    mut txagc: u8,
) -> Done<L, u8> {
    if txagc >= card.dpk.max_dpk_txagc[path as usize] {
        txagc = card.dpk.max_dpk_txagc[path as usize];
    }
    Ok(txagc)
}

/// `_iqk_check_cal`
pub(crate) fn iqk_check_cal<L: Link>(card: &mut Card<L>, path: u8, ktype: u8) -> Done<L, bool> {
    let mut notready: bool = false;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = card.poll(0xa, 0x2008, |card| {
        val = card.bb_get(R_RFK_ST, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    card.wait(0xa)?;
    ret = card.poll(0xa, 0x190, |card| {
        val = card.bb_get(R_RPT_COM, B_RPT_COM_RDY)?;
        Ok(val == 0x8000)
    })?;
    if ret != 0 {
        notready = true;
    }
    card.wait(0xa)?;
    card.bb_set(R_NCTL_N1, MASKBYTE0, 0)?;
    Ok(notready)
}

/// `_iqk_by_path`
pub(crate) fn iqk_by_path<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    let mut lok_result: bool = false;
    let mut txk_result: bool = false;
    let mut rxk_result: bool = false;
    for i in 0..3 {
        iqk_txk_setting(card, path)?;
        if card.iqk.iqk_band[path as usize] == 0 {
            lok_result = iqk_2g_lok(card, phy_idx, path)?;
        } else {
            lok_result = iqk_5g_lok(card, phy_idx, path)?;
        }
        if !lok_result {
            break;
        }
    }
    if lok_result {
        card.rf_set(path, RR_DTXLOK, RFREG_MASK, 0x80200)?;
        card.rf_set(path, RR_RSV2, RFREG_MASK, 0x80200)?;
        card.rf_set(path, RR_LOKVB, RFREG_MASK, 0x80200)?;
    }
    if card.iqk.iqk_band[path as usize] == 0 {
        txk_result = iqk_2g_tx(card, phy_idx, path)?;
    } else {
        txk_result = iqk_5g_tx(card, phy_idx, path)?;
    }
    iqk_rxclk_setting(card, path)?;
    iqk_adc_fifo_rst(card, phy_idx, path)?;
    if card.iqk.iqk_band[path as usize] == 0 {
        rxk_result = iqk_2g_rx(card, phy_idx, path)?;
    } else {
        rxk_result = iqk_5g_rx(card, phy_idx, path)?;
    }
    Ok(())
}

/// `__rtw8852bx_bb_cfg_tx_path`
pub(crate) fn bb_cfg_tx_path<L: Link>(card: &mut Card<L>, tx_path: u8) -> Done<L> {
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
    Ok(())
}

/// `__rtw8852bx_bb_set_plcp_tx`
pub(crate) fn bb_set_plcp_tx<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_list(&PMAC_HT20_MCS7)?;
    Ok(())
}

/// `__rtw8852bx_bb_set_pmac_pkt_tx`
pub(crate) fn bb_set_pmac_pkt_tx<L: Link>(
    card: &mut Card<L>,
    enable: u8,
    tx_cnt: u16,
    period: u16,
    tx_time: u16,
    idx: u32,
    chan: &Chan,
) -> Done<L> {
    let mut tx_info: Rtw8852bxBbPmacInfo = Rtw8852bxBbPmacInfo {
        en_pmac_tx: 0,
        ..Rtw8852bxBbPmacInfo::NONE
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

/// `__rtw8852bx_bb_set_power`
pub(crate) fn bb_set_power<L: Link>(card: &mut Card<L>, pwr_dbm: i16, idx: u32) -> Done<L> {
    card.bb_set(R_MAC_SEL, B_MAC_SEL_PWR_EN, 1)?;
    card.bb_set(R_TXPWR, B_TXPWR_MSK, pwr_dbm as u32)?;
    Ok(())
}

/// `_dack_reload_by_path`
pub(crate) fn dack_reload_by_path<L: Link>(card: &mut Card<L>, path: u8, index: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    let mut tmp_offset: u32 = 0;
    let mut tmp_reg: u32 = 0;
    let mut idx_offset: u32 = 0;
    let mut path_offset: u32 = 0;
    if index == 0 {
        idx_offset = 0;
    } else {
        idx_offset = 0x14;
    }
    if path == 0 {
        path_offset = 0;
    } else {
        path_offset = 0x28;
    }
    tmp_offset = idx_offset.wrapping_add(path_offset);
    card.bb_set(R_DCOF1, B_DCOF1_RST, 1)?;
    card.bb_set(R_DCOF9, B_DCOF9_RST, 1)?;
    card.bb_set(R_DACK1_K, B_DACK1_RST, 1)?;
    card.bb_set(R_DACK2_K, B_DACK2_RST, 1)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 0xc) as usize] as u32)
            << i as u32 * 8;
    }
    tmp_reg = 0xc200u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 8) as usize] as u32)
            << i as u32 * 8;
    }
    tmp_reg = 0xc204u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 4) as usize] as u32)
            << i as u32 * 8;
    }
    tmp_reg = 0xc208u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][i as usize] as u32) << i as u32 * 8;
    }
    tmp_reg = 0xc20cu32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    tmp = ((card.dack.biask_d[path as usize][index as usize] as u32) << 22)
        | ((card.dack.dadck_d[path as usize][index as usize] as u32) << 14);
    tmp_reg = 0xc210u32.wrapping_add(tmp_offset);
    card.bb_write(tmp_reg, tmp)?;
    card.bb_set(R_DACKN0_CTL.wrapping_add(tmp_offset), B_DACKN0_EN, 1)?;
    Ok(())
}

/// `_iqk_2g_lok`
pub(crate) fn iqk_2g_lok<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x21)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x119 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 1)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x24)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x319 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 8)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x219 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 1)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x24)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x319 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 8)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    Ok(false)
}

/// `_iqk_2g_rx`
pub(crate) fn iqk_2g_rx<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut g_idxrxgain: [u32; 2] = [0x212, 0x310];
    let mut g_idxattc2: [u32; 2] = [0, 0x20];
    let mut g_idxattc1: [u32; 2] = [3, 2];
    let mut g_idxrxagc: [u32; 2] = [0, 2];
    let mut g_idx: [u32; 2] = [0, 2];
    let mut notready: bool = false;
    let mut kfail: bool = false;
    let mut rf_18: u32 = 0;
    let mut tmp: u32 = 0;
    card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
    card.rf_set(path, RR_RXK, RR_RXK_SEL2G, 1)?;
    rf_18 = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    card.rf_set(path, RR_RSV4, RFREG_MASK, rf_18)?;
    for gp in 0..2 {
        card.rf_set(path, RR_MOD, RR_MOD_RGM, g_idxrxgain[gp as usize])?;
        card.rf_set(path, RR_RXBB, RR_RXBB_C2G, g_idxattc2[gp as usize])?;
        card.rf_set(path, RR_RXBB, RR_RXBB_C1G, g_idxattc1[gp as usize])?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x100, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x10, 0)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 7, g_idx[gp as usize])?;
        card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
        card.wait(0x64)?;
        card.wait(0x64)?;
        tmp = card.rf_get(path, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, tmp)?;
        card.bb_set(R_IQK_RXA, B_IQK_RXAGC, g_idxrxagc[gp as usize])?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 4)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
        card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
        card.wait(0x64)?;
        card.wait(0x64)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 7)?;
        card.iqk.nb_rxcfir[path as usize] =
            card.bb_get(R_RXIQC + ((path as u32) << 8), MASKDWORD)? | 2;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
        if card.iqk.is_nbiqk {
            break;
        }
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
        notready = iqk_one_shot(card, phy_idx, path, 5)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
        card.bb_set(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_RXCFIR, 0)?;
    }
    card.rf_set(path, RR_RXK, RR_RXK_SEL2G, 0)?;
    Ok(kfail)
}

/// `_iqk_2g_tx`
pub(crate) fn iqk_2g_tx<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut g_power_range: [u32; 4] = [0, 0, 0, 0];
    let mut g_track_range: [u32; 4] = [4, 4, 6, 6];
    let mut g_gain_bb: [u32; 4] = [8, 0xe, 8, 0xe];
    let mut g_itqt: [u32; 4] = [9, 0x12, 0x1b, 0x24];
    let mut notready: bool = false;
    let mut kfail: bool = false;
    for gp in 0..4 {
        card.rf_set(path, RR_TXIG, RR_TXIG_GR0, g_power_range[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_GR1, g_track_range[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_TG, g_gain_bb[gp as usize])?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x100, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x10, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 4, 0)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 3, gp as u32)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 9)?;
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            B_KIP_IQP_IQSW,
            g_itqt[gp as usize],
        )?;
        notready = iqk_one_shot(card, phy_idx, path, 6)?;
        card.iqk.nb_txcfir[path as usize] =
            card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
        if card.iqk.is_nbiqk {
            break;
        }
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            B_KIP_IQP_IQSW,
            g_itqt[gp as usize],
        )?;
        notready = iqk_one_shot(card, phy_idx, path, 3)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
        card.bb_set(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_TXCFIR, 0)?;
    }
    Ok(kfail)
}

/// `_iqk_5g_lok`
pub(crate) fn iqk_5g_lok<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x21)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x119 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 1)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x24)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x319 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 8)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x219 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 1)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
    card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x24)?;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x319 + ((path as u32) << 4))?;
    iqk_check_cal(card, path, 8)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    Ok(false)
}

/// `_iqk_5g_rx`
pub(crate) fn iqk_5g_rx<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut a_idxrxgain: [u32; 2] = [0x110, 0x290];
    let mut a_idxattc2: [u32; 2] = [0xf, 0xf];
    let mut a_idxattc1: [u32; 2] = [2, 2];
    let mut a_idxrxagc: [u32; 2] = [4, 6];
    let mut a_idx: [u32; 2] = [0, 2];
    let mut notready: bool = false;
    let mut kfail: bool = false;
    let mut rf_18: u32 = 0;
    let mut tmp: u32 = 0;
    card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
    card.rf_set(path, RR_RXK, RR_RXK_SEL5G, 1)?;
    rf_18 = card.rf_get(path, RR_CFGCH, RFREG_MASK)?;
    card.rf_set(path, RR_RSV4, RFREG_MASK, rf_18)?;
    for gp in 0..2 {
        card.rf_set(path, RR_MOD, RR_MOD_RGM, a_idxrxgain[gp as usize])?;
        card.rf_set(path, RR_RXA2, RR_RXA2_HATT, a_idxattc2[gp as usize])?;
        card.rf_set(path, RR_RXA2, RR_RXA2_CC2, a_idxattc1[gp as usize])?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x100, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x10, 0)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 7, a_idx[gp as usize])?;
        card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
        card.wait(0x64)?;
        card.wait(0x64)?;
        tmp = card.rf_get(path, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, tmp)?;
        card.bb_set(R_IQK_RXA, B_IQK_RXAGC, a_idxrxagc[gp as usize])?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 4)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
        card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
        card.wait(0xc8)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 7)?;
        card.iqk.nb_rxcfir[path as usize] =
            card.bb_get(R_RXIQC + ((path as u32) << 8), MASKDWORD)? | 2;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
        if card.iqk.is_nbiqk {
            break;
        }
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 1)?;
        notready = iqk_one_shot(card, phy_idx, path, 5)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_P0_RFCTM, B_P0_RFCTM_EN, 0)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
        card.bb_set(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_RXCFIR, 0)?;
    }
    card.rf_set(path, RR_RXK, RR_RXK_SEL2G, 0)?;
    Ok(kfail)
}

/// `_iqk_5g_tx`
pub(crate) fn iqk_5g_tx<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut a_power_range: [u32; 4] = [0, 0, 0, 0];
    let mut a_track_range: [u32; 4] = [3, 3, 6, 6];
    let mut a_gain_bb: [u32; 4] = [8, 0x10, 8, 0xe];
    let mut a_itqt: [u32; 4] = [9, 0x12, 0x1b, 0x24];
    let mut notready: bool = false;
    let mut kfail: bool = false;
    for gp in 0..4 {
        card.rf_set(path, RR_TXIG, RR_TXIG_GR0, a_power_range[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_GR1, a_track_range[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_TG, a_gain_bb[gp as usize])?;
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            MASKDWORD,
            a_itqt[gp as usize],
        )?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x100, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 0x10, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 4, 0)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), 3, gp as u32)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 9)?;
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            B_KIP_IQP_IQSW,
            a_itqt[gp as usize],
        )?;
        notready = iqk_one_shot(card, phy_idx, path, 6)?;
        card.iqk.nb_txcfir[path as usize] =
            card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
        if card.iqk.is_nbiqk {
            break;
        }
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            B_KIP_IQP_IQSW,
            a_itqt[gp as usize],
        )?;
        notready = iqk_one_shot(card, phy_idx, path, 3)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
        card.bb_set(R_IQK_RES + ((path as u32) << 8), B_IQK_RES_TXCFIR, 0)?;
    }
    Ok(kfail)
}

/// `_iqk_adc_fifo_rst`
pub(crate) fn iqk_adc_fifo_rst<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x303)?;
    card.wait(0xa)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x3333)?;
    Ok(())
}

/// `_iqk_rxclk_setting`
pub(crate) fn iqk_rxclk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x303)?;
    if card.iqk.iqk_bw[path as usize] == 2 {
        rxck_force(card, RF_PATH_A, true, ADC_960M)?;
        rxck_force(card, RF_PATH_B, true, ADC_960M)?;
        card.wait(1)?;
        card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_ON, 1)?;
        card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL, 1)?;
        card.bb_set(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 2)?;
        card.bb_set(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 2)?;
        card.bb_set(R_P0_CFCH_BW1, B_P0_CFCH_BW1, 8)?;
        card.bb_set(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 8)?;
    } else {
        rxck_force(card, RF_PATH_A, true, ADC_480M)?;
        rxck_force(card, RF_PATH_B, true, ADC_480M)?;
        card.wait(1)?;
        card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_ON, 1)?;
        card.bb_set(R_UPD_CLK_ADC, B_UPD_CLK_ADC_VAL, 0)?;
        card.bb_set(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 3)?;
        card.bb_set(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 3)?;
        card.bb_set(R_P0_CFCH_BW1, B_P0_CFCH_BW1, 0xf)?;
        card.bb_set(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 0xf)?;
    }
    card.bb_set(R_PATH0_SAMPL_DLY_T_V1, 0x780, 8)?;
    card.bb_set(R_PATH1_SAMPL_DLY_T_V1, 0x780, 8)?;
    card.bb_set(R_PATH0_SAMPL_DLY_T_V1, 0x7800, 2)?;
    card.bb_set(R_PATH1_SAMPL_DLY_T_V1, 0x7800, 2)?;
    card.bb_set(R_DRCK, B_DRCK_MUL, 0)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0xf)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 3)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0xa001)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0xa041)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x3333)?;
    Ok(())
}

/// `_iqk_txk_setting`
pub(crate) fn iqk_txk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT2, 0)?;
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT1, 0)?;
            card.rf_set(path, RR_TXG2, RR_TXG2_ATT0, 1)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EXT, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_LUTWA, RR_LUTWA_M1, 0)?;
            card.rf_set(path, RR_MOD, RR_MOD_IQK, 0x403e)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, 0)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, 5)?;
            card.wait(1)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_BIASA, RR_BIASA_A, 1)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EXT, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_LUTWA, RR_LUTWA_M1, 0x80)?;
            card.rf_set(path, RR_MOD, RR_MOD_IQK, 0x403e)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, 0)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, 4)?;
            card.wait(1)?;
        }
        _ => {}
    }
    Ok(())
}

/// `rtw8852bx_bb_set_pmac_tx`
pub(crate) fn bb_set_pmac_tx<L: Link>(
    card: &mut Card<L>,
    tx_info: &Rtw8852bxBbPmacInfo,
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

/// `_iqk_one_shot`
pub(crate) fn iqk_one_shot<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    ktype: u8,
) -> Done<L, bool> {
    let mut iqk_cmd: u32 = 0;
    let mut fail: bool = false;
    match ktype as u32 {
        ID_TXAGC => {
            iqk_cmd = (8 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_FLOK_COARSE => {
            iqk_cmd = 0x108 | (1u32 << (4 + path as u32));
        }
        ID_FLOK_FINE => {
            iqk_cmd = 0x208 | (1u32 << (4 + path as u32));
        }
        ID_FLOK_VBUFFER => {
            iqk_cmd = 0x308 | (1u32 << (4 + path as u32));
        }
        ID_TXK => {
            iqk_cmd = (8 | (1u32 << (path as u32 + 4)))
                | (((8 + card.iqk.iqk_bw[path as usize] as u32) & 0xf) << 8);
        }
        ID_RXAGC => {
            iqk_cmd = (0x508 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_RXK => {
            iqk_cmd = (8 | (1u32 << (path as u32 + 4)))
                | (((0xb + card.iqk.iqk_bw[path as usize] as u32) & 0xf) << 8);
        }
        ID_NBTXK => {
            iqk_cmd = 0x408 | (1u32 << (4 + path as u32));
        }
        ID_NBRXK => {
            iqk_cmd = 0x608 | (1u32 << (4 + path as u32));
        }
        _ => {
            return Ok(false);
        }
    }
    card.bb_set(R_NCTL_CFG, MASKDWORD, iqk_cmd.wrapping_add(1))?;
    fail = iqk_check_cal(card, path, ktype)?;
    Ok(fail)
}

/// `rtw8852bx_start_pmac_tx`
pub(crate) fn start_pmac_tx<L: Link>(
    card: &mut Card<L>,
    tx_info: &Rtw8852bxBbPmacInfo,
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

/// `rtw8852bx_stop_pmac_tx`
pub(crate) fn stop_pmac_tx<L: Link>(
    card: &mut Card<L>,
    tx_info: &Rtw8852bxBbPmacInfo,
    idx: u32,
) -> Done<L> {
    if tx_info.mode == 3 {
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_CTX_EN, 0)?;
    } else if tx_info.mode == 1 {
        card.bb_set(R_PMAC_TX_PRD, B_PMAC_PTX_EN, 0)?;
    }
    Ok(())
}

pub(crate) static TSSI_CW_DEFAULT_ADDR: [[u32; 4]; 2] = [
    [0x5634, 0x5630, 0x5630, 0x5630],
    [0x7634, 0x7630, 0x7630, 0x7630],
];

pub(crate) static TSSI_CW_DEFAULT_MASK: [u32; 4] = [0x3ff, 0x3ff00000, 0xffc00, 0x3ff];

pub(crate) static TSSI_CW_RPT_ADDR: [u32; 2] = [0x1c18, 0x3c18];

pub(crate) static TSSI_DE_CCK_LONG: [u32; 2] = [0x5858, 0x7858];

pub(crate) static TSSI_DE_CCK_SHORT: [u32; 2] = [0x5860, 0x7860];

pub(crate) static TSSI_DE_MCS_10M: [u32; 2] = [0x5830, 0x7830];

pub(crate) static TSSI_DE_MCS_20M: [u32; 2] = [0x5838, 0x7838];

pub(crate) static TSSI_DE_MCS_40M: [u32; 2] = [0x5840, 0x7840];

pub(crate) static TSSI_DE_MCS_5M: [u32; 2] = [0x5828, 0x7828];

pub(crate) static TSSI_DE_MCS_80M: [u32; 2] = [0x5848, 0x7848];

pub(crate) static TSSI_DE_MCS_80M_80M: [u32; 2] = [0x5850, 0x7850];

pub(crate) static TSSI_TRIGGER: [u32; 2] = [0x5820, 0x7820];

pub(crate) static BB_GAIN_LNA: [Rtw8852bxBbGain; 7] = [
    Rtw8852bxBbGain {
        gain_g: [0x4678, 0x475c],
        gain_a: [0x45dc, 0x4740],
        gain_mask: 0xff0000,
    },
    Rtw8852bxBbGain {
        gain_g: [0x4678, 0x475c],
        gain_a: [0x45dc, 0x4740],
        gain_mask: 0xff000000,
    },
    Rtw8852bxBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff,
    },
    Rtw8852bxBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff00,
    },
    Rtw8852bxBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff0000,
    },
    Rtw8852bxBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff000000,
    },
    Rtw8852bxBbGain {
        gain_g: [0x4680, 0x4764],
        gain_a: [0x4664, 0x4748],
        gain_mask: 0xff,
    },
];

pub(crate) static BB_GAIN_TIA: [Rtw8852bxBbGain; 2] = [
    Rtw8852bxBbGain {
        gain_g: [0x4680, 0x4764],
        gain_a: [0x4664, 0x4748],
        gain_mask: 0xff0000,
    },
    Rtw8852bxBbGain {
        gain_g: [0x4680, 0x4764],
        gain_a: [0x4664, 0x4748],
        gain_mask: 0xff000000,
    },
];

pub(crate) static BACKUP_BB_REGS: [u32; 4] = [0x2344, 0x5800, 0x7800, 0x704];

pub(crate) static BACKUP_KIP_REGS: [u32; 14] = [
    0x813c, 0x8124, 0x8120, 0xc0d4, 0xc0d8, 0xc0c4, 0xc0ec, 0x823c, 0x8224, 0x8220, 0xc1d4, 0xc1d8,
    0xc1c4, 0xc1ec,
];

pub(crate) static BACKUP_RF_REGS: [u32; 8] = [0xde, 0xdf, 0x8b, 0x90, 0x97, 0x85, 5, 0x10005];

pub(crate) static C2H_REGS: [u32; 4] = [
    R_AX_C2HREG_DATA0,
    R_AX_C2HREG_DATA1,
    R_AX_C2HREG_DATA2,
    R_AX_C2HREG_DATA3,
];

pub(crate) static CHIP_INFO: ChipInfo = ChipInfo {
    chip_id: RTL8852BT,
    chip_gen: RTW89_CHIP_AX,
    mac_def: &mac::MAC_GEN_AX,
    phy_def: &phy::PHY_GEN_AX,
    fifo_size: 0x70000,
    dle_scc_rsvd_size: 0x18000,
    rsvd_ple_ofst: 0x6f800,
    qta_def: QtaDef {
        hfc_param_ini: [&HFC_PARAM_INI_PCIE, &[], &[], &[]],
        dle_mem: [&DLE_MEM_PCIE, &[], &[], &[]],
    },
    wde_qempty_acq_grpnum: 4,
    wde_qempty_mgq_grpsel: 4,
    rf_base_addr: [0xe000, 0xf000],
    txpwr_factor_bb: 3,
    txpwr_factor_rf: 2,
    txpwr_factor_mac: 1,
    dig_regs: &DIG_REGS,
    tssi_dbw_table: &PhyTssiDbwTable::NONE,
    support_macid_num: 0x80,
    support_noise: false,
    ul_tb_waveform_ctrl: true,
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
    logical_efuse_size: 0x800,
    limit_efuse_size: 0x500,
    dav_phy_efuse_size: 0x60,
    dav_log_efuse_size: 0x10,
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
    c2h_counter_reg: RegDef {
        addr: R_AX_UDM1 + 1,
        mask: B_AX_UDM1_HALMAC_C2H_ENQ_CNT_MASK >> 8,
    },
    c2h_regs: &C2H_REGS,
    page_regs: &PAGE_REGS,
    cfo_hw_comp: true,
    dcfo_comp: &DCFO_COMP,
    dcfo_comp_sft: 0xa,
    imr_info: &IMR_INFO,
    imr_dmac_table: &ImrTable::NONE,
    imr_cmac_table: &ImrTable::NONE,
    rrsr_cfgs: &RRSR_CFGS,
    bss_clr_vld: RegDef {
        addr: R_BSS_CLR_MAP_V1,
        mask: B_BSS_CLR_MAP_VLD0,
    },
    bss_clr_map_reg: R_BSS_CLR_MAP_V1,
    rfkill_init: &RFKILL_REGS,
    rfkill_get: RegDef {
        addr: R_AX_GPIO_EXT_CTRL,
        mask: B_AX_GPIO_IN_9,
    },
    dma_ch_mask: 0xcf0,
    edcca_regs: &EDCCA_REGS,
    xtal_info: &XtalInfo::NONE,
};

pub(crate) static DCFO_COMP: RegDef = RegDef {
    addr: R_DCFO_COMP_S0,
    mask: B_DCFO_COMP_S0_MSK,
};

pub(crate) static DIG_REGS: DigRegs = DigRegs {
    seg0_pd_reg: R_SEG0R_PD_V1,
    pd_lower_bound_mask: B_SEG0R_PD_LOWER_BOUND_MSK,
    pd_spatial_reuse_en: B_SEG0R_PD_SPATIAL_REUSE_EN_MSK_V1,
    bmode_pd_reg: R_BMODE_PDTH_EN_V1,
    bmode_cca_rssi_limit_en: B_BMODE_PDTH_LIMIT_EN_MSK_V1,
    bmode_pd_lower_bound_reg: R_BMODE_PDTH_V1,
    bmode_rssi_nocca_low_th_mask: B_BMODE_PDTH_LOWER_BOUND_MSK_V1,
    p0_lna_init: RegDef {
        addr: R_PATH0_LNA_INIT_V1,
        mask: B_PATH0_LNA_INIT_IDX_MSK,
    },
    p1_lna_init: RegDef {
        addr: R_PATH1_LNA_INIT_V1,
        mask: B_PATH1_LNA_INIT_IDX_MSK,
    },
    p0_tia_init: RegDef {
        addr: R_PATH0_TIA_INIT_V1,
        mask: B_PATH0_TIA_INIT_IDX_MSK_V1,
    },
    p1_tia_init: RegDef {
        addr: R_PATH1_TIA_INIT_V1,
        mask: B_PATH1_TIA_INIT_IDX_MSK_V1,
    },
    p0_rxb_init: RegDef {
        addr: R_PATH0_RXB_INIT_V1,
        mask: B_PATH0_RXB_INIT_IDX_MSK_V1,
    },
    p1_rxb_init: RegDef {
        addr: R_PATH1_RXB_INIT_V1,
        mask: B_PATH1_RXB_INIT_IDX_MSK_V1,
    },
    p0_p20_pagcugc_en: RegDef {
        addr: R_PATH0_P20_FOLLOW_BY_PAGCUGC_V2,
        mask: B_PATH0_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p0_s20_pagcugc_en: RegDef {
        addr: R_PATH0_S20_FOLLOW_BY_PAGCUGC_V2,
        mask: B_PATH0_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_p20_pagcugc_en: RegDef {
        addr: R_PATH1_P20_FOLLOW_BY_PAGCUGC_V2,
        mask: B_PATH1_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_s20_pagcugc_en: RegDef {
        addr: R_PATH1_S20_FOLLOW_BY_PAGCUGC_V2,
        mask: B_PATH1_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
};

pub(crate) static DLE_MEM_PCIE: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size23,
        ple_size: &mac::MAC_SIZE.ple_size9,
        wde_min_qt: &mac::MAC_SIZE.wde_qt23,
        wde_max_qt: &mac::MAC_SIZE.wde_qt23,
        ple_min_qt: &mac::MAC_SIZE.ple_qt57,
        ple_max_qt: &mac::MAC_SIZE.ple_qt59,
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
        wde_size: &mac::MAC_SIZE.wde_size23,
        ple_size: &mac::MAC_SIZE.ple_size9,
        wde_min_qt: &mac::MAC_SIZE.wde_qt23,
        wde_max_qt: &mac::MAC_SIZE.wde_qt23,
        ple_min_qt: &mac::MAC_SIZE.ple_qt57,
        ple_max_qt: &mac::MAC_SIZE.ple_qt_52bt_wow,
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

pub(crate) static EDCCA_REGS: EdccaRegs = EdccaRegs {
    edcca_level: R_SEG0R_EDCCA_LVL_V1,
    edcca_mask: B_EDCCA_LVL_MSK0,
    edcca_p_mask: B_EDCCA_LVL_MSK1,
    ppdu_level: R_SEG0R_EDCCA_LVL_V1,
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
        min: 0x10,
        max: 0x2e6,
        grp: 0,
    },
    HfcChCfg {
        min: 0x10,
        max: 0x2e6,
        grp: 0,
    },
    HfcChCfg {
        min: 0x10,
        max: 0x2e6,
        grp: 0,
    },
    HfcChCfg {
        min: 0x10,
        max: 0x2e6,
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
    HfcChCfg {
        min: 0xf,
        max: 0x2e7,
        grp: 0,
    },
    HfcChCfg {
        min: 0xf,
        max: 0x2e7,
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
    HfcChCfg {
        min: 0x28,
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

pub(crate) static HFC_PUBCFG_PCIE: HfcPubCfg = HfcPubCfg {
    grp0: 0x3be,
    grp1: 0,
    pub_max: 0x3be,
    wp_thrd: 0,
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
    wde_imr_clr: B_AX_WDE_IMR_CLR_V01,
    wde_imr_set: B_AX_WDE_IMR_SET_V01,
    ple_imr_clr: B_AX_PLE_IMR_CLR,
    ple_imr_set: B_AX_PLE_IMR_SET,
    host_disp_imr_clr: B_AX_HOST_DISP_IMR_CLR,
    host_disp_imr_set: B_AX_HOST_DISP_IMR_SET_V01,
    cpu_disp_imr_clr: B_AX_CPU_DISP_IMR_CLR,
    cpu_disp_imr_set: B_AX_CPU_DISP_IMR_SET,
    other_disp_imr_clr: B_AX_OTHER_DISP_IMR_CLR,
    other_disp_imr_set: 0,
    bbrpt_com_err_imr_reg: R_AX_BBRPT_COM_ERR_IMR_ISR,
    bbrpt_chinfo_err_imr_reg: R_AX_BBRPT_CHINFO_ERR_IMR_ISR,
    bbrpt_err_imr_set: 0,
    bbrpt_dfs_err_imr_reg: R_AX_BBRPT_DFS_ERR_IMR_ISR,
    ptcl_imr_clr: B_AX_PTCL_IMR_CLR_ALL,
    ptcl_imr_set: B_AX_PTCL_IMR_SET,
    cdma_imr_0_reg: R_AX_DLE_CTRL,
    cdma_imr_0_clr: B_AX_DLE_IMR_CLR,
    cdma_imr_0_set: B_AX_DLE_IMR_SET,
    cdma_imr_1_reg: 0,
    cdma_imr_1_clr: 0,
    cdma_imr_1_set: 0,
    phy_intf_imr_reg: R_AX_PHYINFO_ERR_IMR,
    phy_intf_imr_clr: B_AX_PHYINFO_IMR_EN_ALL,
    phy_intf_imr_set: B_AX_PHYINFO_IMR_SET,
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

pub(crate) static TSSI_ALIGN_A_2G_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5630,
        mask: 0x3fffffff,
        data: 0x29f57c0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3fffffff,
        data: 0x77,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x563c,
        mask: 0x3fffffff,
        data: 0x29f5bc0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3fffffff,
        data: 0x76,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_A_5G1_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5630,
        mask: 0x3fffffff,
        data: 0x7ff3d7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3fffffff,
        data: 0x68,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x563c,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_A_5G2_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5630,
        mask: 0x3fffffff,
        data: 0xa003db,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3fffffff,
        data: 0x65,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x563c,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_A_5G3_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5630,
        mask: 0x3fffffff,
        data: 0x1101be2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3fffffff,
        data: 0x65,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x563c,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_B_2G_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0x23f3fb9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3fffffff,
        data: 0x75,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x763c,
        mask: 0x3fffffff,
        data: 0x1df3fb8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3fffffff,
        data: 0x74,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_B_5G1_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0x10017e0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3fffffff,
        data: 0x69,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x763c,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_B_5G2_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0x1201fe2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3fffffff,
        data: 0x66,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x763c,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_B_5G3_ALL_DEFS: [Reg5Def; 9] = [
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7600,
        mask: 0x3fffffff,
        data: 0x3f2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x10101,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0x1602fe5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3fffffff,
        data: 0x68,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x763c,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DAC_GAIN_DEFS_A: [Reg5Def; 52] = [
    Reg5Def {
        flag: 1,
        addr: 0x58b0,
        mask: 0x400,
        data: 1,
        ..Reg5Def::NONE
    },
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

pub(crate) static TSSI_DAC_GAIN_DEFS_B: [Reg5Def; 51] = [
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

pub(crate) static TSSI_DCK_DEFS_A: [Reg5Def; 3] = [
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
        mask: 0x3ff000,
        data: 0xef,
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

pub(crate) static TSSI_DCK_DEFS_B: [Reg5Def; 3] = [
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
        mask: 0x3ff000,
        data: 0xef,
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

pub(crate) static TSSI_INIT_TXPWR_DEFS_A: [Reg5Def; 39] = [
    Reg5Def {
        flag: 1,
        addr: 0x566c,
        mask: 0x1000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5800,
        mask: 0xffffffff,
        data: 0x3f807f,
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
        mask: 0xfffff00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5810,
        mask: 0xffffffff,
        data: 0x59010000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x1ffffff,
        data: 0x2d000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0xf8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0xffffffff,
        data: 0x2c1800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x3fffffff,
        data: 0x1dc80280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xffffffff,
        data: 0x2080,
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
        addr: 0x5834,
        mask: 0x3fffffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5838,
        mask: 0x7fffffff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5854,
        mask: 0x3fffffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5858,
        mask: 0x7fffffff,
        data: 0x121,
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
        mask: 0x7ffffff,
        data: 0x801ff,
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
        addr: 0x58a4,
        mask: 0xff,
        data: 0x16,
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
        mask: 0x7fffffff,
        data: 0xa002000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58b8,
        mask: 0x7fffffff,
        data: 0x7628,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58bc,
        mask: 0x7ffffff,
        data: 0x7a7807f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c0,
        mask: 0xfffe0000,
        data: 0x3f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c4,
        mask: 0xffffffff,
        data: 0x3ffff,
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
        mask: 0x7ffffff,
        data: 0x2008101,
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
        mask: 0xffffffff,
        data: 0x8008016c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0x1ffff,
        data: 0x807f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58dc,
        mask: 0xfff00000,
        data: 0xc00,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0x3ffff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f4,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_INIT_TXPWR_DEFS_B: [Reg5Def; 39] = [
    Reg5Def {
        flag: 1,
        addr: 0x566c,
        mask: 0x1000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7800,
        mask: 0xffffffff,
        data: 0x3f807f,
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
        mask: 0xfffff00,
        data: 0x40,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7810,
        mask: 0xffffffff,
        data: 0x59010000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0x1ffffff,
        data: 0x2d000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7814,
        mask: 0xf8000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0xffffffff,
        data: 0x2c1800,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x3fffffff,
        data: 0x1dc80280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xffffffff,
        data: 0x2080,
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
        addr: 0x7834,
        mask: 0x3fffffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7838,
        mask: 0x7fffffff,
        data: 0x121,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7854,
        mask: 0x3fffffff,
        data: 0x115f2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7858,
        mask: 0x7fffffff,
        data: 0x121,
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
        mask: 0x7ffffff,
        data: 0x801ff,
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
        addr: 0x78a4,
        mask: 0xff,
        data: 0x16,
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
        mask: 0x7fffffff,
        data: 0xa002000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78b8,
        mask: 0x7fffffff,
        data: 0x7628,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78bc,
        mask: 0x7ffffff,
        data: 0x7a7807f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c0,
        mask: 0xfffe0000,
        data: 0x3f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c4,
        mask: 0xffffffff,
        data: 0x3ffff,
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
        mask: 0x7ffffff,
        data: 0x2008101,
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
        mask: 0xffffffff,
        data: 0x8008016c,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0x1ffff,
        data: 0x807f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78dc,
        mask: 0xfff00000,
        data: 0xc00,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0x3ffff,
        data: 0x1ff,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f4,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_INIT_TXPWR_HE_TB_DEFS_A: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: 0xffffffff,
        data: 0xfe,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x7f,
        data: 0x1f,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_INIT_TXPWR_HE_TB_DEFS_B: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x78a0,
        mask: 0xffffffff,
        data: 0xfe,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x7f,
        data: 0x1f,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_A_DEFS_2G: [Reg5Def; 12] = [
    Reg5Def {
        flag: 1,
        addr: 0x5608,
        mask: 0x7ffffff,
        data: 0x801008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x560c,
        mask: 0x7ffffff,
        data: 0x201020,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5610,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5614,
        mask: 0x7ffffff,
        data: 0x804008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5618,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x561c,
        mask: 0x1ff,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x561c,
        mask: 0xffff0000,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5620,
        mask: 0xffffffff,
        data: 0x8081e28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5624,
        mask: 0xffffffff,
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5628,
        mask: 0xffffffff,
        data: 0x8081e28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x562c,
        mask: 0xffff,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x100000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_A_DEFS_5G: [Reg5Def; 12] = [
    Reg5Def {
        flag: 1,
        addr: 0x5608,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x560c,
        mask: 0x7ffffff,
        data: 0x201019,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5610,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5614,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5618,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x561c,
        mask: 0x1ff,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x561c,
        mask: 0xffff0000,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5620,
        mask: 0xffffffff,
        data: 0x8081808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5624,
        mask: 0xffffffff,
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5628,
        mask: 0xffffffff,
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x562c,
        mask: 0xffff,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x100000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_B_DEFS_2G: [Reg5Def; 12] = [
    Reg5Def {
        flag: 1,
        addr: 0x7608,
        mask: 0x7ffffff,
        data: 0x801008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x760c,
        mask: 0x7ffffff,
        data: 0x201020,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7610,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7614,
        mask: 0x7ffffff,
        data: 0x804008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7618,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x761c,
        mask: 0x1ff,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x761c,
        mask: 0xffff0000,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7620,
        mask: 0xffffffff,
        data: 0x8081e28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7624,
        mask: 0xffffffff,
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7628,
        mask: 0xffffffff,
        data: 0x8081e28,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x762c,
        mask: 0xffff,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x100000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_B_DEFS_5G: [Reg5Def; 12] = [
    Reg5Def {
        flag: 1,
        addr: 0x7608,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x760c,
        mask: 0x7ffffff,
        data: 0x201019,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7610,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7614,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7618,
        mask: 0x7ffffff,
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x761c,
        mask: 0x1ff,
        data: 8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x761c,
        mask: 0xffff0000,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7620,
        mask: 0xffffffff,
        data: 0x8081808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7624,
        mask: 0xffffffff,
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7628,
        mask: 0xffffffff,
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x762c,
        mask: 0xffff,
        data: 0x808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x100000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_DEFS_A: [Reg5Def; 3] = [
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
        addr: 0x5814,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_DEFS_B: [Reg5Def; 3] = [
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
        addr: 0x7814,
        mask: 0x20000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_A_DEFS_2G: [Reg5Def; 4] = [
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
        addr: 0x58f8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x304,
        mask: 0xff00,
        data: 0x1e,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_A_DEFS_5G: [Reg5Def; 4] = [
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
        addr: 0x58f8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x304,
        mask: 0xff00,
        data: 0x1d,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_B_DEFS_2G: [Reg5Def; 4] = [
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
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x304,
        mask: 0xff00,
        data: 0x1e,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_B_DEFS_5G: [Reg5Def; 4] = [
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
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x304,
        mask: 0xff00,
        data: 0x1d,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_DEFS: [Reg5Def; 17] = [
    Reg5Def {
        flag: 1,
        addr: 0x12a8,
        mask: 0xf,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32a8,
        mask: 0xf,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12bc,
        mask: 0xffff0,
        data: 0x5555,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32bc,
        mask: 0xffff0,
        data: 0x5555,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x300,
        mask: 0xff000000,
        data: 0x16,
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
        addr: 0x314,
        mask: 0xffff0000,
        data: 0x2041,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x318,
        mask: 0xffffffff,
        data: 0x2041,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x318,
        mask: 0xffffffff,
        data: 0x20012041,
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

pub(crate) static PMAC_HT20_MCS7: [Reg3Def; 120] = [
    Reg3Def {
        addr: 0x4580,
        mask: 0xffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4580,
        mask: 0xffff0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4584,
        mask: 0xffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4584,
        mask: 0xffff0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4580,
        mask: 0xffff,
        data: 1,
    },
    Reg3Def {
        addr: 0x4578,
        mask: 0xffffff,
        data: 0x2018b,
    },
    Reg3Def {
        addr: 0x4570,
        mask: 0x3ffffff,
        data: 7,
    },
    Reg3Def {
        addr: 0x4574,
        mask: 0x3ffffff,
        data: 0x32407,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x10,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x100,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x80,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 8,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a0,
        mask: 0xff00,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a0,
        mask: 0xff000000,
        data: 1,
    },
    Reg3Def {
        addr: 0x45a4,
        mask: 0xff00,
        data: 2,
    },
    Reg3Def {
        addr: 0x45a4,
        mask: 0xff000000,
        data: 3,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x20,
        data: 0,
    },
    Reg3Def {
        addr: 0x4568,
        mask: 0xe0000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 2,
        data: 1,
    },
    Reg3Def {
        addr: 0x456c,
        mask: 0xe0000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x6000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x1800,
        data: 1,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x40,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 4,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x200,
        data: 0,
    },
    Reg3Def {
        addr: 0x4598,
        mask: 0xf8000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x100000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a8,
        mask: 0xfc0,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x200000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x38,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x1c0,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a0,
        mask: 0xff,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x400000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4590,
        mask: 0x7ff,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0xe00,
        data: 0,
    },
    Reg3Def {
        addr: 0x45ac,
        mask: 0x1f,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x800000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a8,
        mask: 0x3f000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x1000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x7000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x38000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a0,
        mask: 0xff0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x2000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4590,
        mask: 0x3ff800,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x1c0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45ac,
        mask: 0x3e0,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x4000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a8,
        mask: 0xfc0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x8000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0xe00000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x7000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a4,
        mask: 0xff,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x10000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4594,
        mask: 0x7ff,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x38000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45ac,
        mask: 0x7c00,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x20000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a8,
        mask: 0x3f000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x40000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 7,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x38,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a4,
        mask: 0xff0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x80000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4594,
        mask: 0x3ff800,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x1c0,
        data: 0,
    },
    Reg3Def {
        addr: 0x4598,
        mask: 0xf8000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x100000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a8,
        mask: 0xfc0,
        data: 7,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x200000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x38,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 0x1c0,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a0,
        mask: 0xff,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x6000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b0,
        mask: 7,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x80000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45a8,
        mask: 0x3f,
        data: 0,
    },
    Reg3Def {
        addr: 0x457c,
        mask: 0xffe00000,
        data: 1,
    },
    Reg3Def {
        addr: 0x4530,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4588,
        mask: 0x3fff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4598,
        mask: 0x1ff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4534,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4538,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x453c,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4588,
        mask: 0xfffc000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4598,
        mask: 0x3fe00,
        data: 0,
    },
    Reg3Def {
        addr: 0x4540,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4544,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4548,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x458c,
        mask: 0x3fff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4598,
        mask: 0x7fc0000,
        data: 0,
    },
    Reg3Def {
        addr: 0x454c,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4550,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4554,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x458c,
        mask: 0xfffc000,
        data: 0,
    },
    Reg3Def {
        addr: 0x459c,
        mask: 0x1ff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4558,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x455c,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4530,
        mask: 0xffffffff,
        data: 0x4e790001,
    },
    Reg3Def {
        addr: 0x4588,
        mask: 0x3fff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4598,
        mask: 0x1ff,
        data: 1,
    },
    Reg3Def {
        addr: 0x4534,
        mask: 0xffffffff,
        data: 0,
    },
    Reg3Def {
        addr: 0x4538,
        mask: 0xffffffff,
        data: 0x4b,
    },
    Reg3Def {
        addr: 0x45ac,
        mask: 0x38000000,
        data: 7,
    },
    Reg3Def {
        addr: 0x4588,
        mask: 0xf0000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x459c,
        mask: 0x7e000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x40000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x20000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4590,
        mask: 0xffc00000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x4000,
        data: 0,
    },
    Reg3Def {
        addr: 0x4578,
        mask: 0xff000000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x400,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x800,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x1000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b8,
        mask: 0x2000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x18000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45ac,
        mask: 0x7800000,
        data: 0,
    },
    Reg3Def {
        addr: 0x45b4,
        mask: 0x600,
        data: 2,
    },
    Reg3Def {
        addr: 0x459c,
        mask: 0x1fe00,
        data: 0x80,
    },
    Reg3Def {
        addr: 0x45ac,
        mask: 0x78000,
        data: 3,
    },
    Reg3Def {
        addr: 0x459c,
        mask: 0x1fe0000,
        data: 1,
    },
];

pub(crate) static SCO_BARKER_THRESHOLD: [u32; 14] = [
    0x1cfea, 0x1d0e1, 0x1d1d7, 0x1d2cd, 0x1d3c3, 0x1d4b9, 0x1d5b0, 0x1d6a6, 0x1d79c, 0x1d892,
    0x1d988, 0x1da7f, 0x1db75, 0x1ddc4,
];

pub(crate) static SCO_CCK_THRESHOLD: [u32; 14] = [
    0x27de3, 0x27f35, 0x28088, 0x281da, 0x2832d, 0x2847f, 0x285d2, 0x28724, 0x28877, 0x289c9,
    0x28b1c, 0x28c6e, 0x28dc1, 0x290ed,
];
