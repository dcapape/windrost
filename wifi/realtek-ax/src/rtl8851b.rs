// Made from `rtw8851b_rfk.c`, `rtw8851b_rfk_table.c`, `rtw8851b_table.c`, `rtw8851b.c`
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
const ADC_960M: u32 = 2;
const CARRIER_SPACING_312_5: u32 = 0x4c4b4;
const CARRIER_SPACING_78_125: u32 = 0x1312d;
const DAC_960M: u32 = 7;
const DPK_AGC_STEP_GAIN_LOSS_IDX: u32 = 1;
const DPK_AGC_STEP_GL_GT_CRITERION: u32 = 2;
const DPK_AGC_STEP_GL_LT_CRITERION: u32 = 3;
const DPK_AGC_STEP_SET_TX_GAIN: u32 = 4;
const DPK_AGC_STEP_SYNC_DGAIN: u32 = 0;
const D_GAIN_LOSS: u32 = 0x2c;
const D_GAIN_NORM: u32 = 0x2f;
const D_KIP_PRESET: u32 = 0x28;
const D_KIP_RESTORE: u32 = 0x31;
const D_MDPK_IDL: u32 = 0x2d;
const D_RXAGC: u32 = 0x2a;
const D_SYNC: u32 = 0x2b;
const D_TXAGC: u32 = 0x29;
const ID_A_FLOK_COARSE: u32 = 9;
const ID_A_FLOK_FINE: u32 = 0xb;
const ID_G_FLOK_COARSE: u32 = 0xa;
const ID_G_FLOK_FINE: u32 = 0xc;
const ID_NBRXK: u32 = 7;
const ID_NBTXK: u32 = 6;
const ID_RXAGC: u32 = 4;
const ID_RXK: u32 = 5;
const ID_TXK: u32 = 3;
const LBK_RXIQK: u32 = 6;
const MAX_TONE_NUM: u32 = 0x800;
const RF_DPK: u32 = 5;
const RF_RX: u32 = 3;
const TSSI_EXTRA_GROUP_BIT: u32 = 0x80000000;
const _TSSI_DE_MASK: u32 = 0x3ff000;
const __DFIR_CFG_MASK: u32 = 0xffffffff;

/// `rtw8851b_pwr_on_func`
pub(crate) fn pwr_on_func<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut val8: u8 = 0;
    let mut ret: i32 = 0;
    card.off(R_AX_SYS_PW_CTRL, B_AX_AFSM_WLSUS_EN | B_AX_AFSM_PCIE_SUS_EN)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_DIS_WLBT_PDNSUSEN_SOPC)?;
    card.on(R_AX_WLLPS_CTRL, B_AX_DIS_WLBT_LPSEN_LOPC)?;
    card.off(R_AX_SYS_PW_CTRL, B_AX_APDM_HPDN)?;
    card.off(R_AX_SYS_PW_CTRL, B_AX_APFM_SWLPS)?;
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
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.off(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_CALIB_EN_V1)?;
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
    ret = card.side_set(0x15, 0, 0x10)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK)?;
    card.on(R_AX_SYS_ISO_CTRL, B_AX_ISO_EB2CORE)?;
    card.off(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B15)?;
    card.wait(0x3e8)?;
    card.off(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B14)?;
    card.off(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK)?;
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.on(
            R_AX_GPIO0_16_EECS_EESK_LED1_PULL_LOW_EN,
            B_AX_GPIO10_PULL_LOW_EN | B_AX_GPIO16_PULL_LOW_EN_V1,
        )?;
    }
    if card.hal.cv == 0 {
        ret = mac::read_efuse_ver(card, &mut val8)?;
        if ret == 0 {
            card.hal.cv = val8;
        }
    }
    card.off(R_AX_WLAN_XTAL_SI_CONFIG, B_AX_XTAL_SI_ADDR_NOT_CHK)?;
    if card.hal.cv != 0 {
        card.on(R_AX_SPSLDO_ON_CTRL1, B_AX_FPWMDELAY)?;
        card.on(R_AX_SPSANA_ON_CTRL1, B_AX_FPWMDELAY)?;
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
    card.set(
        R_AX_EECS_EESK_FUNC_SEL,
        B_AX_PINMUX_EESK_FUNC_SEL_MASK,
        PINMUX_EESK_FUNC_SEL_BT_LOG,
    )?;
    Ok(0)
}

/// `rtw8851b_pwr_off_func`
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
    card.on(R_AX_WLAN_XTAL_SI_CONFIG, B_AX_XTAL_SI_ADDR_NOT_CHK)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_EN_WLON)?;
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off8(R_AX_SYS_FUNC_EN, 3)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_APFM_OFFMAC)?;
    ret = card.poll(0x3e8, 0x4e20, |card| {
        val32 = card.read(R_AX_SYS_PW_CTRL)?;
        Ok((val32 & B_AX_APFM_OFFMAC) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.write(R_AX_WLLPS_CTRL, SW_LPS_OPTION)?;
    } else if card.hci.kind == RTW89_HCI_TYPE_USB {
        card.off(R_AX_SYS_PW_CTRL, B_AX_SOP_EDSWR)?;
    }
    if card.hal.cv == 0 {
        patch_swr_pfm2pwm(card)?;
    } else {
        card.on(R_AX_SPSLDO_ON_CTRL1, B_AX_FPWMDELAY)?;
        card.on(R_AX_SPSANA_ON_CTRL1, B_AX_FPWMDELAY)?;
    }
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.on(R_AX_SYS_PW_CTRL, B_AX_APFM_SWLPS)?;
    } else if card.hci.kind == RTW89_HCI_TYPE_USB {
        val32 = card.read(R_AX_SYS_PW_CTRL)?;
        val32 &= !B_AX_AFSM_PCIE_SUS_EN;
        val32 |= B_AX_AFSM_WLSUS_EN;
        card.write(R_AX_SYS_PW_CTRL, val32)?;
    }
    Ok(0)
}

/// `rtw8851b_bb_reset`
pub(crate) fn bb_reset<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_set(
        R_P0_TXPW_RSTB,
        B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI,
        1,
    )?;
    card.bb_on(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    bb_reset_all(card, phy_idx)?;
    card.bb_set(
        R_P0_TXPW_RSTB,
        B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI,
        3,
    )?;
    card.bb_off(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN)?;
    Ok(())
}

/// `rtw8851b_bb_sethw`
pub(crate) fn bb_sethw<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_off(R_P0_EN_SOUND_WO_NDP, B_P0_EN_SOUND_WO_NDP)?;
    bb_macid_ctrl_init(card, RTW89_PHY_0)?;
    bb_gpio_init(card)?;
    card.off(R_AX_PWR_NORM_FORCE1, B_AX_FORCE_NTX_VALUE)?;
    card.on(R_AX_PWR_NORM_FORCE1, B_AX_FORCE_NTX_EN)?;
    card.efuse_gain.offset_base[0] = card.bb_get(R_P0_RPL1, B_P0_RPL1_BIAS_MASK)? as i8;
    card.efuse_gain.rssi_base[0] = card.bb_get(R_P1_RPL1, B_P0_RPL1_BIAS_MASK)? as i8;
    Ok(())
}

/// `rtw8851b_set_channel`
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

/// `rtw8851b_set_channel_help`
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
        tssi_cont_en_phyidx(card, false, 0)?;
        adc_en(card, false)?;
        card.wait(0x28)?;
        bb_reset_en(card, chan.band_type, phy_idx, false)?;
    } else {
        mac::mac_cfg_ppdu_status(card, 0, true)?;
        adc_en(card, true)?;
        tssi_cont_en_phyidx(card, true, 0)?;
        bb_reset_en(card, chan.band_type, phy_idx, true)?;
        card.go_on_sending(0, p.tx_en)?;
    }
    Ok(())
}

/// `rtw8851b_rfk_init`
pub(crate) fn rfk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    lck_init(card)?;
    whole_dpk_init(card)?;
    aack(card)?;
    whole_rck(card)?;
    whole_dack(card)?;
    whole_rx_dck(card, RTW89_PHY_0, RTW89_CHANCTX_0)?;
    Ok(())
}

/// `rtw8851b_rfk_channel`
pub(crate) fn rfk_channel<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chanctx_idx: u32 = card.link.chanctx_idx;
    let phy_idx: u32 = card.link.phy_idx as u32;
    whole_rx_dck(card, phy_idx, chanctx_idx)?;
    whole_iqk(card, phy_idx, chanctx_idx)?;
    tssi(card, phy_idx, true, chanctx_idx)?;
    whole_dpk(card, phy_idx, chanctx_idx)?;
    Ok(())
}

/// `rtw8851b_rfk_band_changed`
pub(crate) fn rfk_band_changed<L: Link>(card: &mut Card<L>, phy_idx: u32, chan: &Chan) -> Done<L> {
    tssi_scan(card, phy_idx, chan)?;
    Ok(())
}

/// `rtw8851b_rfk_scan`
pub(crate) fn rfk_scan<L: Link>(card: &mut Card<L>, start: bool) -> Done<L> {
    {
        let v36 = card.link.phy_idx as u32;
        let v37 = card.link.chanctx_idx;
        wifi_scan_notify(card, start, v36, v37)?
    };
    Ok(())
}

/// `rtw8851b_rfk_track`
pub(crate) fn rfk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    whole_dpk_track(card)?;
    lck_track(card)?;
    Ok(())
}

/// `rtw8851b_rfe_gpio`
pub(crate) fn rfe_gpio<L: Link>(card: &mut Card<L>) -> Done<L> {
    let rfe_type: u8 = card.efuse.rfe_type;
    if rfe_type > 0x32 {
        return Ok(());
    }
    if rfe_type as u32 % 3 == 2 {
        set_bb_gpio(card, 0x10, true, 8)?;
        set_bb_gpio(card, 0x11, false, 8)?;
        set_mac_gpio(card, 0x10)?;
        set_mac_gpio(card, 0x11)?;
    }
    Ok(())
}

/// `rtw8851b_power_trim`
pub(crate) fn power_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    thermal_trim(card)?;
    pa_bias_trim(card)?;
    Ok(())
}

/// `rtw8851b_set_txpwr`
pub(crate) fn set_txpwr<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    card.power_by_rate()?;
    card.power_offsets()?;
    set_tx_shape(card, chan, phy_idx)?;
    card.power_limits()?;
    card.power_limits_by_part()?;
    Ok(())
}

/// `rtw8851b_set_txpwr_ctrl`
pub(crate) fn set_txpwr_ctrl<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    set_txpwr_ref(card, phy_idx)?;
    Ok(())
}

/// `rtw8851b_init_txpwr_unit`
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

/// `rtw8851b_get_thermal`
pub(crate) fn get_thermal<L: Link>(card: &mut Card<L>, rf_path: u32) -> Done<L, u8> {
    if card.is_tssi_mode[rf_path as usize] {
        let addr: u32 = R_TSSI_THER + (rf_path << 13);
        return Ok(card.bb_get(addr, B_TSSI_THER)? as u8);
    }
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 0)?;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.wait(0xc8)?;
    Ok(card.rf_get(rf_path as u8, RR_TM, RR_TM_VAL)? as u8)
}

/// `rtw8851b_bb_cfg_txrx_path`
pub(crate) fn bb_cfg_txrx_path<L: Link>(card: &mut Card<L>) -> Done<L> {
    bb_ctrl_rx_path(card, RF_A)?;
    if card.hal.rx_nss == 1 {
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
    }
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    Ok(())
}

/// `rtw8851b_mac_enable_bb_rf`
pub(crate) fn mac_enable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    card.on8(R_AX_SYS_FUNC_EN, 3)?;
    card.on(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.on(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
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

/// `rtw8851b_mac_disable_bb_rf`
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

/// `rtw8851b_btc_init_cfg`
pub(crate) fn btc_init_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut coex_params: MacAxCoex = MacAxCoex {
        pta_mode: 0,
        direction: 0,
    };
    let chip = card.chip;
    let mut path_min: u8 = 0;
    let mut path_max: u8 = 0;
    mac::mac_coex_init(card, &coex_params)?;
    btc_set_wl_pri(card, 1, true)?;
    btc_set_wl_pri(card, 2, true)?;
    if card.btc.mdinfo.ant.stream_cnt == 1 {
        path_min = card.btc.mdinfo.ant.single_pos;
        path_max = path_min;
    } else {
        path_min = 0;
        path_max = 1;
    }
    for path in path_min..=path_max {
        card.rf_set(path, RR_WLSEL, RFREG_MASK, 0)?;
        card.rf_set(path, RR_LUTWE, RFREG_MASK, 0x20000)?;
        set_trx_mask(card, path, 0, 0x5ff)?;
        set_trx_mask(card, path, 3, 0x5df)?;
        if card.btc.ant_type == 0 && card.btc.btg_pos == path {
            set_trx_mask(card, path, 2, 0x55f)?;
        } else {
            set_trx_mask(card, path, 2, 0x5ff)?;
        }
        card.rf_set(path, RR_LUTWE, RFREG_MASK, 0)?;
    }
    card.write(R_BTC_BREAK_TABLE, BTC_BREAK_PARAM)?;
    card.on(R_AX_CSR_MODE, B_AX_BT_CNT_RST | B_AX_STATIS_BT_EN)?;
    Ok(())
}

/// `rtw8851b_btc_set_rfe`
pub(crate) fn btc_set_rfe<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.btc.mdinfo.rfe_type = card.efuse.rfe_type;
    card.btc.mdinfo.kt_ver = card.hal.cv;
    card.btc.mdinfo.bt_solo = 0;
    card.btc.mdinfo.bt0_sw_type = 0;
    card.btc.mdinfo.ant.isolation = 0xa;
    card.btc.mdinfo.kt_ver_adie = card.hal.acv;
    card.btc.dm.ant_xmap = [[0; 3]; 2];
    if card.btc.mdinfo.rfe_type == 0 {
        return Ok(());
    }
    card.btc.mdinfo.ant.num = (if card.btc.mdinfo.rfe_type as u32 % 3 == 1 {
        1
    } else {
        2
    }) as u8;
    card.btc.mdinfo.ant.single_pos = 0;
    card.btc.mdinfo.ant.btg_pos = 0;
    card.btc.mdinfo.ant.stream_cnt = 1;
    if card.btc.mdinfo.ant.num == 1 {
        card.btc.mdinfo.ant.kind = 0;
        card.btc.mdinfo.bt0_pos = 1;
        card.btc.mdinfo.wa_type = 1;
        card.btc.mdinfo.ant.diversity = 0;
        card.btc.dm.ant_xmap[0][0] = 1;
    } else {
        card.btc.mdinfo.ant.kind = 1;
        card.btc.mdinfo.bt0_pos = 0;
        card.btc.mdinfo.bt0_sw_type = 1;
        card.btc.mdinfo.wa_type = 0;
        if card.btc.mdinfo.rfe_type as u32 % 3 == 2 {
            card.btc.mdinfo.ant.diversity = 1;
        }
    }
    card.btc.btg_pos = card.btc.mdinfo.ant.btg_pos;
    card.btc.ant_type = card.btc.mdinfo.ant.kind;
    Ok(())
}

/// `rtw8851b_ctrl_btg_bt_rx`
pub(crate) fn ctrl_btg_bt_rx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u32) -> Done<L> {
    let chan = card.channel;
    if en {
        card.bb_set(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 1)?;
        card.bb_set(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 1)?;
        card.bb_set(R_PATH0_G_LNA6_OP1DB_V1, B_PATH0_G_LNA6_OP1DB_V1, 0x20)?;
        card.bb_set(
            R_PATH0_G_TIA0_LNA6_OP1DB_V1,
            B_PATH0_G_TIA0_LNA6_OP1DB_V1,
            0x30,
        )?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0)?;
        card.bb_set(R_CHBW_MOD_V1, B_BT_SHARE, 1)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_BT_SEG0, 1)?;
        card.bb_set(R_BT_DYN_DC_EST_EN_V1, B_BT_DYN_DC_EST_EN_MSK, 1)?;
        card.bb_set(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 1)?;
    } else {
        card.bb_set(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 0)?;
        card.bb_set(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 0)?;
        if chan.band_type == RTW89_BAND_2G {
            card.bb_set(R_PATH0_G_LNA6_OP1DB_V1, B_PATH0_G_LNA6_OP1DB_V1, 0x80)?;
            card.bb_set(
                R_PATH0_G_TIA0_LNA6_OP1DB_V1,
                B_PATH0_G_TIA0_LNA6_OP1DB_V1,
                0x80,
            )?;
        } else {
            card.bb_set(R_PATH0_G_LNA6_OP1DB_V1, B_PATH0_G_LNA6_OP1DB_V1, 0x1a)?;
            card.bb_set(
                R_PATH0_G_TIA0_LNA6_OP1DB_V1,
                B_PATH0_G_TIA0_LNA6_OP1DB_V1,
                0x2a,
            )?;
        }
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0xc)?;
        card.bb_set(R_CHBW_MOD_V1, B_BT_SHARE, 0)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_BT_SEG0, 0)?;
        card.bb_set(R_BT_DYN_DC_EST_EN_V1, B_BT_DYN_DC_EST_EN_MSK, 1)?;
        card.bb_set(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0)?;
    }
    Ok(())
}

/// `rtw8851b_patch_swr_pfm2pwm`
pub(crate) fn patch_swr_pfm2pwm<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.on(R_AX_SYS_PW_CTRL, B_AX_SOP_PWMM_DSWR)?;
    card.on(R_AX_SYS_PW_CTRL, B_AX_SOP_ASWRM)?;
    card.on(R_AX_WLLPS_CTRL, B_AX_LPSOP_DSWRM)?;
    card.on(R_AX_WLLPS_CTRL, B_AX_LPSOP_ASWRM)?;
    Ok(())
}

/// `rtw8851b_bb_reset_all`
pub(crate) fn bb_reset_all<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 7)?;
    card.wait(1)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0)?;
    card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
    Ok(())
}

/// `rtw8851b_bb_gpio_init`
pub(crate) fn bb_gpio_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_on(R_P0_TRSW, B_P0_TRSW_A)?;
    card.bb_off(R_P0_TRSW, B_P0_TRSW_X)?;
    card.bb_off(R_P0_TRSW, B_P0_TRSW_SO_A2)?;
    card.bb_write(R_RFE_SEL0_BASE, 0x77777777)?;
    card.bb_write(R_RFE_SEL32_BASE, 0x77777777)?;
    card.bb_write(R_RFE_E_A2, 0xffffffff)?;
    card.bb_write(R_RFE_O_SEL_A2, 0)?;
    card.bb_write(R_RFE_SEL0_A2, 0)?;
    card.bb_write(R_RFE_SEL32_A2, 0)?;
    bb_gpio_trsw(card, RF_PATH_A, 0, 0, 0, 0, 1)?;
    bb_gpio_trsw(card, RF_PATH_A, 0, 0, 1, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_A, 0, 1, 0, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_A, 0, 1, 1, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_A, 1, 0, 0, 0, 1)?;
    bb_gpio_trsw(card, RF_PATH_A, 1, 0, 1, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_A, 1, 1, 0, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_A, 1, 1, 1, 1, 0)?;
    Ok(())
}

/// `rtw8851b_bb_macid_ctrl_init`
pub(crate) fn bb_macid_ctrl_init<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    addr = R_AX_PWR_MACID_LMT_TABLE0;
    while addr <= R_AX_PWR_MACID_LMT_TABLE127 {
        card.power_write(phy_idx as u8, addr, 0)?;
        addr = addr.wrapping_add(4);
    }
    Ok(())
}

/// `rtw8851b_set_channel_bb`
pub(crate) fn set_channel_bb<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let band: u8 = chan.band_type as u8;
    let mut chan_idx: u8 = 0;
    let cck_en: bool = chan.channel <= 0xe;
    let pri_ch_idx: u8 = chan.pri_ch_idx as u8;
    if cck_en {
        ctrl_sco_cck(card, chan.primary_channel)?;
    }
    whole_ctrl_ch(card, chan, phy_idx)?;
    whole_ctrl_bw(card, pri_ch_idx, chan.band_width as u8, phy_idx)?;
    ctrl_cck_en(card, cck_en)?;
    set_nbi_tone_idx(card, chan)?;
    set_csi_tone_idx(card, chan, phy_idx)?;
    if chan.band_type == RTW89_BAND_5G {
        card.bb_set(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 0)?;
        card.bb_set(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 0)?;
        card.bb_set(R_CHBW_MOD_V1, B_BT_SHARE, 0)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_BT_SEG0, 0)?;
        card.bb_set(R_BT_DYN_DC_EST_EN_V1, B_BT_DYN_DC_EST_EN_MSK, 0)?;
        card.bb_set(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0)?;
    }
    chan_idx = phy::encode_chan_idx(card, chan.primary_channel, band)?;
    card.bb_set(R_MAC_PIN_SEL, B_CH_IDX_SEG0, chan_idx as u32)?;
    mask_5m(card, chan, phy_idx)?;
    set_cfr(card, chan)?;
    bb_reset_all(card, phy_idx)?;
    Ok(())
}

/// `rtw8851b_set_channel_mac`
pub(crate) fn set_channel_mac<L: Link>(card: &mut Card<L>, chan: &Chan, mac_idx: u8) -> Done<L> {
    let sub_carr: u32 = R_AX_TX_SUB_CARRIER_VALUE;
    let chk_rate: u32 = R_AX_TXRATE_CHK;
    let rf_mod: u32 = R_AX_WMAC_RFMOD;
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

/// `rtw8851b_set_channel_rf`
pub(crate) fn set_channel_rf<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    ctrl_bw_ch(card, phy_idx, chan.channel, chan.band_type, chan.band_width)?;
    Ok(())
}

/// `rtw8851b_adc_en`
pub(crate) fn adc_en<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0xf)?;
    }
    Ok(())
}

/// `rtw8851b_bb_reset_en`
pub(crate) fn bb_reset_en<L: Link>(
    card: &mut Card<L>,
    band: u32,
    phy_idx: u32,
    en: bool,
) -> Done<L> {
    if en {
        card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0)?;
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1)?;
        if band == RTW89_BAND_2G {
            card.bb_set(R_RXCCA, B_RXCCA_DIS, 0)?;
        }
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 0)?;
    } else {
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 1)?;
        card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 7)?;
        card.wait(1)?;
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    }
    Ok(())
}

/// `rtw8851b_tssi_cont_en_phyidx`
pub(crate) fn tssi_cont_en_phyidx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u8) -> Done<L> {
    tssi_cont_en(card, en, RF_PATH_A)?;
    Ok(())
}

/// `rtw8851b_aack`
pub(crate) fn aack<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut tmp05: u32 = 0;
    let mut tmpd3: u32 = 0;
    let mut ib: [u32; 4] = [0; 4];
    let mut tmp: u32 = 0;
    let mut ret: i32 = 0;
    let mut rek: i32 = 0;
    tmp05 = card.rf_get(0, RR_RSV1, RFREG_MASK)?;
    tmpd3 = card.rf_get(0, RR_LCK_TRG, RFREG_MASK)?;
    card.rf_set(0, RR_MOD, RR_MOD_MASK, 3)?;
    card.rf_set(0, RR_RSV1, RFREG_MASK, 0)?;
    card.rf_set(0, RR_LCK_TRG, RR_LCK_ST, 0)?;
    rek = 0;
    while rek < 4 {
        card.rf_set(0, RR_AACK, RFREG_MASK, 0x8201e)?;
        card.rf_set(0, RR_AACK, RFREG_MASK, 0x8201f)?;
        card.wait(0x64)?;
        ret = card.poll(1, 0x3e8, |card| {
            tmp = card.rf_get(0, 0xd0, 0x10000)?;
            Ok(tmp != 0)
        })?;
        card.rf_set(0, RR_VCI, RR_VCI_ON, 1)?;
        for i in 0..4 {
            card.rf_set(0, RR_VCO, RR_VCO_SEL, i as u32)?;
            ib[i as usize] = card.rf_get(0, RR_IBD, RR_IBD_VAL)?;
        }
        card.rf_set(0, RR_VCI, RR_VCI_ON, 0)?;
        if ib[0] != 0 && ib[1] != 0 && ib[2] != 0 && ib[3] != 0 {
            break;
        }
        rek = rek.wrapping_add(1);
    }
    card.rf_set(0, RR_RSV1, RFREG_MASK, tmp05)?;
    card.rf_set(0, RR_LCK_TRG, RFREG_MASK, tmpd3)?;
    Ok(())
}

/// `rtw8851b_dack`
pub(crate) fn whole_dack<L: Link>(card: &mut Card<L>) -> Done<L> {
    dac_cal(card, false)?;
    Ok(())
}

/// `rtw8851b_dpk_init`
pub(crate) fn whole_dpk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    by_rate_dpd(card)?;
    Ok(())
}

/// `rtw8851b_lck_init`
pub(crate) fn lck_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    lck_keep_thermal(card)?;
    Ok(())
}

/// `rtw8851b_rck`
pub(crate) fn whole_rck<L: Link>(card: &mut Card<L>) -> Done<L> {
    rck(card, RF_PATH_A)?;
    Ok(())
}

/// `rtw8851b_rx_dck`
pub(crate) fn whole_rx_dck<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    let mut tx_en: u32 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v38 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v38)?
    };
    rx_dck(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8851b_dpk`
pub(crate) fn whole_dpk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    let mut tx_en: u32 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v39 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v39)?
    };
    card.dpk.is_dpk_enable = true;
    card.dpk.is_dpk_reload_en = false;
    dpk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8851b_iqk`
pub(crate) fn whole_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    let mut tx_en: u32 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v40 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v40)?
    };
    iqk_init(card)?;
    iqk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8851b_tssi`
pub(crate) fn tssi<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    hwtx_en: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let chan = card.channel;
    let phy_map: u8 = 0;
    tssi_disable(card, phy)?;
    for i in 0..1 {
        tssi_set_sys(card, phy, i as u32, &chan)?;
        tssi_ini_txpwr_ctrl_bb(card, phy, i as u32)?;
        tssi_ini_txpwr_ctrl_bb_he_tb(card, phy, i as u32)?;
        tssi_set_dck(card, phy, i as u32)?;
        tssi_set_tmeter(card, phy, i as u32, &chan)?;
        tssi_set_dac_gain(card, phy, i as u32)?;
        tssi_slope_cal_org(card, phy, i as u32, &chan)?;
        tssi_alignment_default(card, phy, i as u32, true, &chan)?;
        tssi_set_tssi_slope(card, phy, i as u32)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, &chan)?;
    Ok(())
}

/// `rtw8851b_tssi_scan`
pub(crate) fn tssi_scan<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let channel: u8 = chan.channel;
    tssi_disable(card, phy)?;
    for i in 0..1 {
        tssi_set_sys(card, phy, i, chan)?;
        tssi_set_tmeter(card, phy, i, chan)?;
        tssi_slope_cal_org(card, phy, i, chan)?;
        tssi_alignment_default(card, phy, i, true, chan)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, chan)?;
    Ok(())
}

/// `rtw8851b_wifi_scan_notify`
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

/// `rtw8851b_dpk_track`
pub(crate) fn whole_dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    dpk_track(card)?;
    Ok(())
}

/// `rtw8851b_lck_track`
pub(crate) fn lck_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut cur_thermal: u8 = 0;
    let mut delta: i32 = 0;
    cur_thermal = card.warmth[0];
    delta = (cur_thermal as i32 - card.lck.thermal[0] as i32).wrapping_abs();
    if delta >= 8 {
        aack(card)?;
        lck(card)?;
    }
    Ok(())
}

/// `rtw8851b_set_bb_gpio`
pub(crate) fn set_bb_gpio<L: Link>(
    card: &mut Card<L>,
    gpio_idx: u8,
    inv: bool,
    src_sel: u8,
) -> Done<L> {
    let mut addr: u32 = 0;
    let mut mask: u32 = 0;
    if gpio_idx >= 0x20 {
        return Ok(());
    }
    addr = R_RFE_SEL0_A2 + gpio_idx as u32 / 0x10 * 4;
    mask = B_RFE_SEL0_MASK << gpio_idx as u32 % 0x10 * 2;
    card.bb_set(addr, mask, RF_PATH_A)?;
    card.bb_set(
        R_RFE_INV0,
        1u32.wrapping_shl(gpio_idx as u32),
        u32::from(inv),
    )?;
    addr = R_RFE_SEL0_BASE + gpio_idx as u32 / 8 * 4;
    mask = B_RFE_SEL0_SRC_MASK << gpio_idx as u32 % 8 * 4;
    card.bb_set(addr, mask, src_sel as u32)?;
    Ok(())
}

/// `rtw8851b_set_mac_gpio`
pub(crate) fn set_mac_gpio<L: Link>(card: &mut Card<L>, func: u8) -> Done<L> {
    let mut func16: Reg3Def = Reg3Def {
        addr: R_AX_GPIO16_23_FUNC_SEL,
        mask: B_AX_PINMUX_GPIO16_FUNC_SEL_MASK,
        data: 8,
    };
    let mut func17: Reg3Def = Reg3Def {
        addr: R_AX_GPIO16_23_FUNC_SEL,
        mask: B_AX_PINMUX_GPIO17_FUNC_SEL_MASK,
        data: 8,
    };
    let mut def: &Reg3Def = &Reg3Def::NONE;
    match func as u32 {
        0x10 => {
            def = &func16;
        }
        0x11 => {
            def = &func17;
        }
        _ => {
            return Ok(());
        }
    }
    card.set8(def.addr, def.mask, def.data as u8)?;
    Ok(())
}

/// `rtw8851b_pa_bias_trim`
pub(crate) fn pa_bias_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut pabias_2g: u8 = 0;
    let mut pabias_5g: u8 = 0;
    if !card.pwr_trim.pg_pa_bias_trim {
        return Ok(());
    }
    for i in 0..1 {
        pabias_2g = (card.pwr_trim.pa_bias_trim[i as usize] as u32 & 0xf) as u8;
        pabias_5g = ((card.pwr_trim.pa_bias_trim[i as usize] as u32 & 0xf0) >> 4) as u8;
        card.rf_set(i, RR_BIASA, RR_BIASA_TXG, pabias_2g as u32)?;
        card.rf_set(i, RR_BIASA, RR_BIASA_TXA, pabias_5g as u32)?;
    }
    Ok(())
}

/// `rtw8851b_thermal_trim`
pub(crate) fn thermal_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u8 = 0;
    if !card.pwr_trim.pg_thermal_trim {
        return Ok(());
    }
    for i in 0..1 {
        val = (((card.pwr_trim.thermal_trim[i as usize] as u32 & 1) << 3)
            | ((card.pwr_trim.thermal_trim[i as usize] as u32 & 0x1f) >> 1)) as u8;
        card.rf_set(i, RR_TM2, RR_TM2_OFF, val as u32)?;
    }
    Ok(())
}

/// `rtw8851b_set_tx_shape`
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

/// `rtw8851b_set_txpwr_ref`
pub(crate) fn set_txpwr_ref<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut addr: [u32; 1] = [0x5800];
    let mask: u32 = (B_DPD_TSSI_CW | B_DPD_PWR_CW) | B_DPD_REF;
    let ofst_ofdm: u8 = 4;
    let ofst_cck: u8 = 8;
    let ref_ofdm: i16 = 0;
    let ref_cck: i16 = 0;
    let mut val: u32 = 0;
    card.power_set(phy_idx as u8, R_AX_PWR_RATE_CTRL, B_AX_PWR_REF, 0)?;
    val = bb_cal_txpwr_ref(card, phy_idx, ref_ofdm)?;
    for i in 0..1 {
        card.bb_set(addr[i as usize].wrapping_add(ofst_ofdm as u32), mask, val)?;
    }
    val = bb_cal_txpwr_ref(card, phy_idx, ref_cck)?;
    for i in 0..1 {
        card.bb_set(addr[i as usize].wrapping_add(ofst_cck as u32), mask, val)?;
    }
    Ok(())
}

/// `rtw8851b_set_txpwr_ul_tb_offset`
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

/// `rtw8851b_bb_ctrl_rx_path`
pub(crate) fn bb_ctrl_rx_path<L: Link>(card: &mut Card<L>, rx_path: u32) -> Done<L> {
    let chan = card.channel;
    let mut rst_mask0: u32 = 0;
    if rx_path == RF_A {
        card.bb_set(R_CHBW_MOD_V1, B_ANT_RX_SEG0, 1)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG0, 1)?;
        card.bb_set(R_FC0_BW_V1, B_ANT_RX_1RCCA_SEG1, 1)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_USER_MAX, 4)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
    }
    set_gain_offset(card, chan.subband_type, RTW89_PHY_0)?;
    rst_mask0 = B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI;
    if rx_path == RF_A {
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 1)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 3)?;
    }
    Ok(())
}

/// `rtw8851b_btc_set_wl_pri`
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

/// `rtw8851b_set_trx_mask`
pub(crate) fn set_trx_mask<L: Link>(
    card: &mut Card<L>,
    path: u8,
    mut group: u8,
    val: u32,
) -> Done<L> {
    if group > 0 {
        group = (group as i32 - 1) as u8;
    }
    if card.btc.ant_type == 0 {
        group = (group as u32 + 3) as u8;
    }
    card.rf_set(path, RR_LUTWA, RFREG_MASK, group as u32)?;
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, val)?;
    Ok(())
}

/// `rtw8851b_bb_gpio_trsw`
pub(crate) fn bb_gpio_trsw<L: Link>(
    card: &mut Card<L>,
    path: u32,
    tx_path_en: u8,
    trsw_tx: u8,
    trsw_rx: u8,
    trsw_a: u8,
    trsw_b: u8,
) -> Done<L> {
    let mut mask_ofst: u32 = 0x10;
    let mut val: u32 = 0;
    if path != RF_PATH_A {
        return Ok(());
    }
    mask_ofst =
        mask_ofst.wrapping_add(((tx_path_en as u32 * 4 + trsw_tx as u32 * 2) + trsw_rx as u32) * 2);
    val = (((trsw_a as u32) << 1) & B_P0_TRSW_A) | (trsw_b as u32 & B_P0_TRSW_B);
    card.bb_set(
        R_P0_TRSW,
        (B_P0_TRSW_A | B_P0_TRSW_B).wrapping_shl(mask_ofst),
        val,
    )?;
    Ok(())
}

/// `rtw8851b_5m_mask`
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
        card.bb_set(R_ASSIGN_SBD_OPT_V1, B_ASSIGN_SBD_OPT_EN_V1, 0)?;
        return Ok(());
    }
    if mask_5m_low {
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_TH, 5)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_EN, 1)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB2, 0)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB0, 1)?;
    } else {
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_TH, 5)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_EN, 1)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB2, 1)?;
        card.bb_set(R_PATH0_5MDET_V1, B_PATH0_5MDET_SB0, 0)?;
    }
    card.bb_set(R_ASSIGN_SBD_OPT_V1, B_ASSIGN_SBD_OPT_EN_V1, 1)?;
    Ok(())
}

/// `rtw8851b_ctrl_bw`
pub(crate) fn whole_ctrl_bw<L: Link>(
    card: &mut Card<L>,
    pri_ch: u8,
    bw: u8,
    phy_idx: u32,
) -> Done<L> {
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 1)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, 0)?;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 2)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, 0)?;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, 0)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(R_FC0_BW_V1, B_FC0_BW_SET, 1)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD_V1, B_CHBW_MOD_PRICH, pri_ch as u32)?;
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
        }
        _ => {}
    }
    whole_bw_setting(card, bw)?;
    Ok(())
}

/// `rtw8851b_ctrl_cck_en`
pub(crate) fn ctrl_cck_en<L: Link>(card: &mut Card<L>, cck_en: bool) -> Done<L> {
    if cck_en {
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 0)?;
        card.bb_set(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 0)?;
        card.bb_set(R_UPD_CLK_ADC, B_ENABLE_CCK, 1)?;
    } else {
        card.bb_set(R_RXCCA, B_RXCCA_DIS, 1)?;
        card.bb_set(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 1)?;
        card.bb_set(R_UPD_CLK_ADC, B_ENABLE_CCK, 0)?;
    }
    Ok(())
}

/// `rtw8851b_ctrl_ch`
pub(crate) fn whole_ctrl_ch<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let subband: u8 = chan.subband_type as u8;
    let central_ch: u8 = chan.channel;
    let is_2g: bool = central_ch <= 0xe;
    let mut sco_comp: u8 = 0;
    if is_2g {
        card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 1)?;
    } else {
        card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 0)?;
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
    set_gain_offset(card, subband as u32, phy_idx)?;
    set_rxsc_rpl_comp(card, subband as u32)?;
    Ok(())
}

/// `rtw8851b_ctrl_sco_cck`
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

/// `rtw8851b_set_cfr`
pub(crate) fn set_cfr<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L> {
    if chan.band_type == RTW89_BAND_2G
        && chan.band_width == RTW89_CHANNEL_WIDTH_20
        && (chan.channel == 1 || chan.channel == 0xd)
    {
        card.bb_set(R_PATH0_TX_CFR, B_PATH0_TX_CFR_LGC0, 0xf8)?;
        card.bb_set(R_PATH0_TX_CFR, B_PATH0_TX_CFR_LGC1, 0x120)?;
        card.bb_set(R_PATH0_TX_POLAR_CLIPPING, B_PATH0_TX_POLAR_CLIPPING_LGC0, 0)?;
        card.bb_set(R_PATH0_TX_POLAR_CLIPPING, B_PATH0_TX_POLAR_CLIPPING_LGC1, 3)?;
    } else {
        card.bb_set(R_PATH0_TX_CFR, B_PATH0_TX_CFR_LGC0, 0x120)?;
        card.bb_set(R_PATH0_TX_CFR, B_PATH0_TX_CFR_LGC1, 0x3ff)?;
        card.bb_set(R_PATH0_TX_POLAR_CLIPPING, B_PATH0_TX_POLAR_CLIPPING_LGC0, 3)?;
        card.bb_set(R_PATH0_TX_POLAR_CLIPPING, B_PATH0_TX_POLAR_CLIPPING_LGC1, 7)?;
    }
    Ok(())
}

/// `rtw8851b_set_csi_tone_idx`
pub(crate) fn set_csi_tone_idx<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut spur_freq: u32 = 0;
    let mut freq_diff: i32 = 0;
    let mut csi_idx: i32 = 0;
    let mut csi_tone_idx: i32 = 0;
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

/// `rtw8851b_set_nbi_tone_idx`
pub(crate) fn set_nbi_tone_idx<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L> {
    let mut nbi_frac_idx: i32 = 0;
    let mut nbi_frac_tone_idx: i32 = 0;
    let mut nbi_idx: i32 = 0;
    let mut nbi_tone_idx: i32 = 0;
    let mut notch2_chk: bool = false;
    let mut spur_freq: u32 = 0;
    let mut fc: u32 = 0;
    let mut freq_diff: i32 = 0;
    spur_freq = self::spur_freq(card, chan)?;
    if spur_freq == 0 {
        card.bb_set(NBI_REG_DEF.notch1_en.addr, NBI_REG_DEF.notch1_en.mask, 0)?;
        card.bb_set(NBI_REG_DEF.notch2_en.addr, NBI_REG_DEF.notch2_en.mask, 0)?;
        return Ok(());
    }
    fc = chan.freq;
    if chan.band_width == RTW89_CHANNEL_WIDTH_160 {
        fc = if spur_freq > fc {
            fc.wrapping_add(0x28)
        } else {
            fc.wrapping_sub(0x28)
        };
        if (fc > spur_freq && chan.channel < chan.primary_channel)
            || (fc < spur_freq && chan.channel > chan.primary_channel)
        {
            notch2_chk = true;
        }
    }
    freq_diff = spur_freq.wrapping_sub(fc).wrapping_mul(0xf4240) as i32;
    nbi_idx = phy::s32_div_u32_round_down(freq_diff, CARRIER_SPACING_312_5, &mut nbi_frac_idx);
    if chan.band_width == RTW89_CHANNEL_WIDTH_20 {
        phy::s32_div_u32_round_down(nbi_idx.wrapping_add(0x20), 0x40, &mut nbi_tone_idx);
    } else {
        let tone_para: u16 = (if chan.band_width == RTW89_CHANNEL_WIDTH_40 {
            0x80
        } else {
            0x100
        }) as u16;
        phy::s32_div_u32_round_down(nbi_idx, tone_para as u32, &mut nbi_tone_idx);
    }
    nbi_frac_tone_idx = phy::s32_div_u32_round_closest(nbi_frac_idx, CARRIER_SPACING_78_125);
    if chan.band_width == RTW89_CHANNEL_WIDTH_160 && notch2_chk {
        card.bb_set(
            NBI_REG_DEF.notch2_idx.addr,
            NBI_REG_DEF.notch2_idx.mask,
            nbi_tone_idx as u32,
        )?;
        card.bb_set(
            NBI_REG_DEF.notch2_frac_idx.addr,
            NBI_REG_DEF.notch2_frac_idx.mask,
            nbi_frac_tone_idx as u32,
        )?;
        card.bb_set(NBI_REG_DEF.notch2_en.addr, NBI_REG_DEF.notch2_en.mask, 0)?;
        card.bb_set(NBI_REG_DEF.notch2_en.addr, NBI_REG_DEF.notch2_en.mask, 1)?;
        card.bb_set(NBI_REG_DEF.notch1_en.addr, NBI_REG_DEF.notch1_en.mask, 0)?;
    } else {
        card.bb_set(
            NBI_REG_DEF.notch1_idx.addr,
            NBI_REG_DEF.notch1_idx.mask,
            nbi_tone_idx as u32,
        )?;
        card.bb_set(
            NBI_REG_DEF.notch1_frac_idx.addr,
            NBI_REG_DEF.notch1_frac_idx.mask,
            nbi_frac_tone_idx as u32,
        )?;
        card.bb_set(NBI_REG_DEF.notch1_en.addr, NBI_REG_DEF.notch1_en.mask, 0)?;
        card.bb_set(NBI_REG_DEF.notch1_en.addr, NBI_REG_DEF.notch1_en.mask, 1)?;
        card.bb_set(NBI_REG_DEF.notch2_en.addr, NBI_REG_DEF.notch2_en.mask, 0)?;
    }
    Ok(())
}

/// `rtw8851b_ctrl_bw_ch`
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

/// `rtw8851b_tssi_cont_en`
pub(crate) fn tssi_cont_en<L: Link>(card: &mut Card<L>, en: bool, path: u32) -> Done<L> {
    if en {
        card.bb_set(R_P0_TXPW_RSTB, B_P0_TXPW_RSTB_MANON, 0)?;
        card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN, 0)?;
    } else {
        card.bb_set(R_P0_TXPW_RSTB, B_P0_TXPW_RSTB_MANON, 1)?;
        card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_TRK_EN, 1)?;
    }
    Ok(())
}

/// `_dac_cal`
pub(crate) fn dac_cal<L: Link>(card: &mut Card<L>, force: bool) -> Done<L> {
    let mut rf0_0: u32 = 0;
    card.dack.dack_done = false;
    rf0_0 = card.rf_get(0, RR_MOD, RFREG_MASK)?;
    drck(card)?;
    dack_manual_off(card)?;
    card.rf_set(0, RR_MOD, RFREG_MASK, 0x337e1)?;
    card.rf_set(0, RR_RSV1, RR_RSV1_RST, 0)?;
    addck(card)?;
    addck_backup(card)?;
    addck_reload(card)?;
    card.rf_set(0, RR_MOD, RFREG_MASK, 0x40001)?;
    dack(card)?;
    new_dadck(card)?;
    dack_dump(card)?;
    card.rf_set(0, RR_RSV1, RR_RSV1_RST, 1)?;
    card.dack.dack_done = true;
    card.dack.dack_cnt = card.dack.dack_cnt.wrapping_add(1);
    Ok(())
}

/// `rtw8851b_by_rate_dpd`
pub(crate) fn by_rate_dpd<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.set(
        R_AX_PWR_SWING_OTHER_CTRL0,
        B_AX_CFIR_BY_RATE_OFF_MASK,
        0x21861,
    )?;
    Ok(())
}

/// `_lck_keep_thermal`
pub(crate) fn lck_keep_thermal<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.lck.thermal[0] = card.warmth[0];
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
    Ok(1)
}

/// `_rx_dck`
pub(crate) fn rx_dck<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    is_afe: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let mut rf_reg5: u32 = 0;
    for path in 0..1 {
        rx_dck_info(card, phy, path as u32, is_afe, chanctx_idx)?;
        rf_reg5 = card.rf_get(path, RR_RSV1, RFREG_MASK)?;
        if card.is_tssi_mode[path as usize] {
            card.bb_set(R_P0_TSSI_TRK + ((path as u32) << 13), B_P0_TSSI_TRK_EN, 1)?;
        }
        card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
        card.rf_set(path, RR_MOD, RR_MOD_MASK, RF_RX)?;
        set_rx_dck(card, path as u32, 3)?;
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
            rf_mode = card.rf_get(path, 0, RR_MOD_MASK)?;
            Ok(rf_mode != 2)
        })?;
    }
    Ok(())
}

/// `_dpk`
pub(crate) fn dpk<L: Link>(card: &mut Card<L>, phy: u32, force: bool, chanctx_idx: u32) -> Done<L> {
    {
        let v41 = which_path(card, phy)?;
        dpk_cal_select(card, force, phy, v41, chanctx_idx)?
    };
    Ok(())
}

/// `_iqk`
pub(crate) fn iqk<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    force: bool,
    chanctx_idx: u32,
) -> Done<L> {
    doiqk(card, force, phy_idx, 0, chanctx_idx)?;
    Ok(())
}

/// `_iqk_init`
pub(crate) fn iqk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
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
        for path in 0..1 {
            card.iqk.lok_cor_fail[idx as usize][path as usize] = false;
            card.iqk.lok_fin_fail[idx as usize][path as usize] = false;
            card.iqk.iqk_tx_fail[idx as usize][path as usize] = false;
            card.iqk.iqk_rx_fail[idx as usize][path as usize] = false;
            card.iqk.iqk_table_idx[path as usize] = 0;
        }
    }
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
    if band == RTW89_BAND_2G {
        card.follow(&TSSI_ALIGN_A_2G_DEFS)?
    } else {
        card.follow(&TSSI_ALIGN_A_5G_DEFS)?
    };
    Ok(())
}

/// `_tssi_disable`
pub(crate) fn tssi_disable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 1)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_CLR, 1)?;
    card.is_tssi_mode[0] = false;
    Ok(())
}

/// `_tssi_enable`
pub(crate) fn tssi_enable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    tssi_set_tssi_track(card, phy, RF_PATH_A)?;
    tssi_set_txagc_offset_mv_avg(card, phy, RF_PATH_A)?;
    card.bb_set(R_P0_TSSI_MV_AVG, B_P0_TSSI_MV_CLR, 0)?;
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_EN, 0)?;
    card.bb_set(R_P0_TSSI_AVG, B_P0_TSSI_EN, 1)?;
    card.rf_set(0, RR_TXGA_V1, RR_TXGA_V1_TRK_EN, 1)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_RFC, 3)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT, 0xc0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 1)?;
    card.is_tssi_mode[0] = true;
    Ok(())
}

/// `_tssi_ini_txpwr_ctrl_bb`
pub(crate) fn tssi_ini_txpwr_ctrl_bb<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.follow(&TSSI_INIT_TXPWR_DEFS_A)?;
    Ok(())
}

/// `_tssi_ini_txpwr_ctrl_bb_he_tb`
pub(crate) fn tssi_ini_txpwr_ctrl_bb_he_tb<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
) -> Done<L> {
    card.follow(&TSSI_INIT_TXPWR_HE_TB_DEFS_A)?;
    Ok(())
}

/// `_tssi_set_dac_gain_tbl`
pub(crate) fn tssi_set_dac_gain<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.follow(&TSSI_DAC_GAIN_DEFS_A)?;
    Ok(())
}

/// `_tssi_set_dck`
pub(crate) fn tssi_set_dck<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.follow(&TSSI_DCK_DEFS_A)?;
    Ok(())
}

/// `_tssi_set_efuse_to_de`
pub(crate) fn tssi_set_efuse_to_de<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let ch: u8 = chan.channel;
    let mut gidx: u8 = 0;
    let mut ofdm_de: i8 = 0;
    let mut trim_de: i8 = 0;
    let mut val: i32 = 0;
    for i in 0..1 {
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
    if band == RTW89_BAND_2G {
        card.follow(&TSSI_SYS_A_DEFS_2G)?
    } else {
        card.follow(&TSSI_SYS_A_DEFS_5G)?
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
        }
        RTW89_CH_5G_BAND_3 => {
            thm_up_a = &trk.delta[7][1];
            thm_down_a = &trk.delta[6][1];
        }
        RTW89_CH_5G_BAND_4 => {
            thm_up_a = &trk.delta[7][2];
            thm_down_a = &trk.delta[6][2];
        }
        _ => {
            thm_up_a = &trk.delta[11][0];
            thm_down_a = &trk.delta[10][0];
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
    }
    Ok(())
}

/// `_tssi_set_tssi_slope`
pub(crate) fn tssi_set_tssi_slope<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.follow(&TSSI_SLOPE_DEFS_A)?;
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
    if band == RTW89_BAND_2G {
        card.follow(&TSSI_SLOPE_A_DEFS_2G)?
    } else {
        card.follow(&TSSI_SLOPE_A_DEFS_5G)?
    };
    Ok(())
}

/// `rtw8851b_tssi_default_txagc`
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
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 0)?;
    card.bb_set(R_P0_TSSI_TRK, B_P0_TSSI_OFT_EN, 1)?;
    tssi_alimentk_done(card, phy, RF_PATH_A, &chan)?;
    Ok(())
}

/// `_dpk_track`
pub(crate) fn dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut txagc_bb: i8 = 0;
    let mut txagc_bb_tp: i8 = 0;
    let mut txagc_ofst: i8 = 0;
    let mut pwsf_tssi_ofst: i16 = 0;
    let mut delta_ther: i8 = 0;
    let mut kidx: u8 = 0;
    let mut txagc_rf: u8 = 0;
    let mut cur_ther: u8 = 0;
    for path in 0..1 {
        kidx = card.dpk.cur_idx[path as usize];
        txagc_rf = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), B_TXAGC_RF)? as u8;
        txagc_bb = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), MASKBYTE2)? as i8;
        txagc_bb_tp = card.bb_get(R_TXAGC_BTP + ((path as u32) << 13), B_TXAGC_BTP)? as i8;
        card.bb_set(R_KIP_RPT + ((path as u32) << 8), B_KIP_RPT_SEL, 0xf)?;
        cur_ther = card.bb_get(R_RPT_PER + ((path as u32) << 8), B_RPT_PER_TH)? as u8;
        txagc_ofst = card.bb_get(R_RPT_PER + ((path as u32) << 8), B_RPT_PER_OF)? as i8;
        pwsf_tssi_ofst = card.bb_get(R_RPT_PER + ((path as u32) << 8), B_RPT_PER_TSSI)? as i16;
        pwsf_tssi_ofst = ((((pwsf_tssi_ofst as u32) << 19) as i32) >> 19) as i16;
        delta_ther =
            (cur_ther as i32 - card.dpk.bp[path as usize][kidx as usize].ther_dpk as i32) as i8;
        delta_ther = (delta_ther as i32 * 2 / 3) as i8;
        if card.bb_get(R_IDL_MPA, B_IDL_DN)? == 0 && txagc_rf != 0 {
            card.bb_set(
                (R_DPD_BND + ((path as u32) << 8)) + ((kidx as u32) << 2),
                0x7fc0000,
                (0x78 - delta_ther as i32) as u32,
            )?;
        }
    }
    Ok(())
}

/// `rtw8851b_lck`
pub(crate) fn lck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut tmp05: u32 = 0;
    let mut tmp18: u32 = 0;
    let mut tmpd3: u32 = 0;
    tmp05 = card.rf_get(0, RR_RSV1, RFREG_MASK)?;
    tmp18 = card.rf_get(0, RR_CFGCH, RFREG_MASK)?;
    tmpd3 = card.rf_get(0, RR_LCK_TRG, RFREG_MASK)?;
    card.rf_set(0, RR_MOD, RR_MOD_MASK, 3)?;
    card.rf_set(0, RR_RSV1, RFREG_MASK, 0)?;
    card.rf_set(0, RR_LCK_TRG, RR_LCK_TRGSEL, 1)?;
    set_ch(card, tmp18)?;
    card.rf_set(0, RR_LCK_TRG, RFREG_MASK, tmpd3)?;
    card.rf_set(0, RR_RSV1, RFREG_MASK, tmp05)?;
    lck_keep_thermal(card)?;
    Ok(())
}

/// `rtw8851b_bb_set_tx_shape_dfir`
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

/// `rtw8851b_bb_cal_txpwr_ref`
pub(crate) fn bb_cal_txpwr_ref<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    reference: i16,
) -> Done<L, u32> {
    let tssi_16dbm_cw: u16 = 0x12c;
    let base_cw_0db: u8 = 0x27;
    let ofst_int: i8 = 0;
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
    Ok(
        (((tssi_ofst_cw << 18) & B_DPD_TSSI_CW) | ((pwr_cw << 9) & B_DPD_PWR_CW))
            | (reference as u32 & B_DPD_REF),
    )
}

/// `rtw8851b_set_gain_offset`
pub(crate) fn set_gain_offset<L: Link>(card: &mut Card<L>, subband: u32, phy_idx: u32) -> Done<L> {
    let mut rssi_ofst_addr: [u32; 1] = [R_PATH0_G_TIA1_LNA6_OP1DB_V1];
    let mut gain_err_addr: [u32; 1] = [R_P0_AGC_RSVD];
    let mut gain_ofdm_band: u32 = 0;
    let mut offset_ofdm: i32 = 0;
    let mut offset_cck: i32 = 0;
    let mut offset_a: i32 = 0;
    let mut tmp: i32 = 0;
    'next: {
        if !card.efuse_gain.comp_valid {
            break 'next;
        }
        for path in 0..1 {
            tmp = card.efuse_gain.comp[path as usize][subband as usize] as i32;
            tmp = (tmp << 2).clamp(-128, 0x7f);
            card.bb_set(gain_err_addr[path as usize], MASKBYTE0, tmp as u32)?;
        }
    }
    if !card.efuse_gain.offset_valid {
        return Ok(());
    }
    gain_ofdm_band = phy::subband_to_gain_offset_band_of_ofdm(subband);
    offset_a = -(card.efuse_gain.offset[0][gain_ofdm_band as usize] as i32);
    tmp =
        0i32.wrapping_sub((offset_a << 2).wrapping_add(card.efuse_gain.offset_base[0] as i32 >> 2));
    tmp = tmp.clamp(-128, 0x7f);
    card.bb_set(rssi_ofst_addr[0], B_PATH0_R_G_OFST_MASK, tmp as u32)?;
    offset_ofdm = -(card.efuse_gain.offset[0][gain_ofdm_band as usize] as i32);
    offset_cck = -(card.efuse_gain.offset[0][0] as i32);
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
    Ok(())
}

/// `rtw8851b_bw_setting`
pub(crate) fn whole_bw_setting<L: Link>(card: &mut Card<L>, bw: u8) -> Done<L> {
    let mut adc_bw_sel: u8 = 0;
    match card.efuse.adc_td as u32 {
        0x11 => {
            adc_bw_sel = 5;
        }
        9 => {
            adc_bw_sel = 3;
        }
        _ => {
            adc_bw_sel = 4;
        }
    }
    card.bb_set(R_P0_CFCH_BW1, B_P0_CFCH_BW1, adc_bw_sel as u32)?;
    card.bb_set(R_DRCK, B_DRCK_MUL, 0xf)?;
    card.bb_set(R_ADCMOD, B_ADCMOD_LP, 0xa)?;
    card.bb_set(R_DCIM, B_DCIM_RC, 3)?;
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_CTL, 8)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_EN, 2)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_BW0, 2)?;
            card.bb_set(R_DCIM, B_DCIM_FR, 1)?;
            card.bb_set(R_WDADC, B_WDADC_SEL, 0)?;
            card.bb_set(R_ADDCK0D, B_ADDCK_DS, 1)?;
            card.bb_set(R_P0_RXCK, B_P0_RXCK_ADJ, 0x92)?;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_CTL, 8)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_EN, 2)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_BW0, 2)?;
            card.bb_set(R_DCIM, B_DCIM_FR, 1)?;
            card.bb_set(R_WDADC, B_WDADC_SEL, 1)?;
            card.bb_set(R_ADDCK0D, B_ADDCK_DS, 0)?;
            card.bb_set(R_P0_RXCK, B_P0_RXCK_ADJ, 0x92)?;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_CTL, 8)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_EN, 2)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_BW0, 2)?;
            card.bb_set(R_DCIM, B_DCIM_FR, 2)?;
            card.bb_set(R_WDADC, B_WDADC_SEL, 2)?;
            card.bb_set(R_ADDCK0D, B_ADDCK_DS, 0)?;
            card.bb_set(R_P0_RXCK, B_P0_RXCK_ADJ, 0x92)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_CTL, 8)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_EN, 2)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_BW0, 2)?;
            card.bb_set(R_DCIM, B_DCIM_FR, 2)?;
            card.bb_set(R_WDADC, B_WDADC_SEL, 2)?;
            card.bb_set(R_ADDCK0D, B_ADDCK_DS, 0)?;
            card.bb_set(R_P0_RXCK, B_P0_RXCK_ADJ, 0x92)?;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_CTL, 8)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_EN, 2)?;
            card.bb_set(R_P0_CFCH_BW0, B_P0_CFCH_BW0, 2)?;
            card.bb_set(R_DCIM, B_DCIM_FR, 0)?;
            card.bb_set(R_WDADC, B_WDADC_SEL, 2)?;
            card.bb_set(R_ADDCK0D, B_ADDCK_DS, 0)?;
            card.bb_set(R_P0_RXCK, B_P0_RXCK_ADJ, 0x92)?;
        }
        _ => {}
    }
    Ok(())
}

/// `rtw8851b_sco_mapping`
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

/// `rtw8851b_set_gain_error`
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

/// `rtw8851b_set_rxsc_rpl_comp`
pub(crate) fn set_rxsc_rpl_comp<L: Link>(card: &mut Card<L>, subband: u32) -> Done<L> {
    let band: u8 = phy::subband_to_bb_gain_band(subband) as u8;
    let mut val: u32 = 0;
    val = ((((card.bb_gain.ax.rpl_ofst_20[band as usize][0] as u32) << 8) & B_P0_RPL1_20_MASK)
        | (((card.bb_gain.ax.rpl_ofst_40[band as usize][0][0] as u32) << 16) & B_P0_RPL1_40_MASK))
        | (((card.bb_gain.ax.rpl_ofst_40[band as usize][0][1] as u32) << 24) & B_P0_RPL1_41_MASK);
    val >>= 8;
    card.bb_set(R_P0_RPL1, B_P0_RPL1_MASK, val)?;
    card.bb_set(R_P1_RPL1, B_P0_RPL1_MASK, val)?;
    val = (((card.bb_gain.ax.rpl_ofst_40[band as usize][0][2] as u32 & B_P0_RTL2_42_MASK)
        | (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][0] as u32) << 8) & B_P0_RTL2_80_MASK))
        | (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][1] as u32) << 16) & B_P0_RTL2_81_MASK))
        | (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][10] as u32) << 24) & B_P0_RTL2_8A_MASK);
    card.bb_write(R_P0_RPL2, val)?;
    card.bb_write(R_P1_RPL2, val)?;
    val = (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][2] as u32 & B_P0_RTL3_82_MASK)
        | (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][3] as u32) << 8) & B_P0_RTL3_83_MASK))
        | (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][4] as u32) << 16) & B_P0_RTL3_84_MASK))
        | (((card.bb_gain.ax.rpl_ofst_80[band as usize][0][9] as u32) << 24) & B_P0_RTL3_89_MASK);
    card.bb_write(R_P0_RPL3, val)?;
    card.bb_write(R_P1_RPL3, val)?;
    Ok(())
}

/// `rtw8851b_spur_freq`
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
            } else if center_chan == 0x36 || center_chan == 0x3a {
                return Ok(0x14a0);
            }
        }
        _ => {}
    }
    Ok(0)
}

/// `_ctrl_bw`
pub(crate) fn ctrl_bw<L: Link>(card: &mut Card<L>, phy: u32, bw: u32) -> Done<L> {
    bw_setting(card, RF_PATH_A, bw, true)?;
    bw_setting(card, RF_PATH_A, bw, false)?;
    Ok(())
}

/// `_ctrl_ch`
pub(crate) fn ctrl_ch<L: Link>(card: &mut Card<L>, central_ch: u8) -> Done<L> {
    ch_setting(card, RF_PATH_A, central_ch, true)?;
    ch_setting(card, RF_PATH_A, central_ch, false)?;
    Ok(())
}

/// `_rxbb_bw`
pub(crate) fn rxbb_bw<L: Link>(card: &mut Card<L>, phy: u32, bw: u32) -> Done<L> {
    let mut kpath: u8 = 0;
    kpath = which_path(card, phy)?;
    for path in 0..1 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        set_rxbb_bw(card, bw, path as u32)?;
    }
    Ok(())
}

/// `_addck`
pub(crate) fn addck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.bb_set(R_ADDCK0, B_ADDCK0_RST, 1)?;
    card.bb_set(R_ADDCK0, B_ADDCK0_EN, 1)?;
    card.bb_set(R_ADDCK0, B_ADDCK0_EN, 0)?;
    card.wait(1)?;
    card.bb_set(R_ADDCK0, B_ADDCK0, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(R_ADDCKR0, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[0] = true;
    }
    card.bb_set(R_ADDCK0, B_ADDCK0_RST, 0)?;
    Ok(())
}

/// `_addck_backup`
pub(crate) fn addck_backup<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_ADDCK0, B_ADDCK0, 0)?;
    card.dack.addck_d[0][0] = card.bb_get(R_ADDCKR0, B_ADDCKR0_A0)? as u16;
    card.dack.addck_d[0][1] = card.bb_get(R_ADDCKR0, B_ADDCKR0_A1)? as u16;
    Ok(())
}

/// `_addck_reload`
pub(crate) fn addck_reload<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RL1, card.dack.addck_d[0][0] as u32)?;
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RL0, card.dack.addck_d[0][1] as u32)?;
    card.bb_set(R_ADDCK0_RL, B_ADDCK0_RLS, 3)?;
    Ok(())
}

/// `_dack`
pub(crate) fn dack<L: Link>(card: &mut Card<L>) -> Done<L> {
    dack_s0(card)?;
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
    Ok(())
}

/// `_dack_manual_off`
pub(crate) fn dack_manual_off<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.follow(&DACK_MANUAL_OFF_DEFS)?;
    Ok(())
}

/// `_drck`
pub(crate) fn drck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut rck_d: u32 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.bb_set(R_DRCK, B_DRCK_IDLE, 1)?;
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

/// `_new_dadck`
pub(crate) fn new_dadck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut i_dc: u32 = 0;
    let mut q_dc: u32 = 0;
    let mut ic: u32 = 0;
    let mut qc: u32 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.follow(&DADCK_SETUP_DEFS)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(R_ADDCKR0, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[0] = true;
    }
    card.bb_set(R_ADDCK0, B_ADDCK0_IQ, 0)?;
    i_dc = card.bb_get(R_ADDCKR0, B_ADDCKR0_DC)?;
    card.bb_set(R_ADDCK0, B_ADDCK0_IQ, 1)?;
    q_dc = card.bb_get(R_ADDCKR0, B_ADDCKR0_DC)?;
    ic = (0x80 - (((i_dc << 20) as i32) >> 20) * 6) as u32;
    qc = (0x80 - (((q_dc << 20) as i32) >> 20) * 6) as u32;
    card.dack.dadck_d[0][0] = ic as u8;
    card.dack.dadck_d[0][1] = qc as u8;
    card.bb_set(R_DACKN0_CTL, B_DACKN0_V, card.dack.dadck_d[0][0] as u32)?;
    card.bb_set(R_DACKN1_CTL, B_DACKN1_V, card.dack.dadck_d[0][1] as u32)?;
    card.follow(&DADCK_POST_DEFS)?;
    Ok(())
}

/// `_rx_dck_info`
pub(crate) fn rx_dck_info<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    is_afe: bool,
    chanctx_idx: u32,
) -> Done<L> {
    let chan = card.channel;
    Ok(())
}

/// `_set_rx_dck`
pub(crate) fn set_rx_dck<L: Link>(card: &mut Card<L>, path: u32, rf_mode: u8) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 0)?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 1)?;
    ret = card.poll(2, 0x7d0, |card| {
        val = card.rf_get(path as u8, RR_DCK, 0x100)?;
        Ok(val != 0)
    })?;
    card.rf_set(path as u8, RR_DCK, RR_DCK_LV, 0)?;
    rxbb_ofst_swap(card, path, rf_mode)?;
    Ok(())
}

/// `_dpk_cal_select`
pub(crate) fn dpk_cal_select<L: Link>(
    card: &mut Card<L>,
    force: bool,
    phy: u32,
    kpath: u8,
    chanctx_idx: u32,
) -> Done<L> {
    let mut kip_bkup: [[u32; 8]; 1] = [[0; 8]; 1];
    let mut rf_bkup: [[u32; 4]; 1] = [[0; 4]; 1];
    let mut is_fail: bool = false;
    for path in 0..1 {
        card.dpk.cur_idx[path as usize] = 0;
    }
    for path in 0..1 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        dpk_bkup_kip(card, &DPK_KIP_REG, &mut kip_bkup, path)?;
        dpk_bkup_rf(card, &DPK_RF_REG, &mut rf_bkup, path)?;
        dpk_information(card, phy, path as u32, chanctx_idx)?;
        dpk_init(card, path as u32)?;
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, true)?;
        }
    }
    for path in 0..1 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        dpk_tssi_slope_k_onoff(card, path as u32, false)?;
        dpk_rxagc_onoff(card, path as u32, false)?;
        rfk_drf_direct_cntrl(card, path as u32, false)?;
        dpk_bb_afe_setting(card, path as u32)?;
        is_fail = dpk_main(card, phy, path as u32)?;
        dpk_onoff(card, path as u32, is_fail)?;
    }
    for path in 0..1 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        dpk_kip_restore(card, phy, path as u32)?;
        dpk_reload_kip(card, &DPK_KIP_REG, &kip_bkup, path)?;
        dpk_reload_rf(card, &DPK_RF_REG, &rf_bkup, path)?;
        dpk_bb_afe_restore(card, path as u32)?;
        dpk_rxagc_onoff(card, path as u32, true)?;
        dpk_tssi_slope_k_onoff(card, path as u32, true)?;
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, false)?;
        }
    }
    dpk_kip_pwr_clk_onoff(card, false)?;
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
    let phy_map: u8 = 0;
    let mut backup_rf_val: [[u32; 8]; 1] = [[0; 8]; 1];
    let mut backup_bb_val: [u32; 7] = [0; 7];
    card.iqk.iqk_times = (card.iqk.iqk_times as u32 + 1) as u8;
    card.iqk.version = 0x14;
    iqk_get_ch_info(card, phy_idx, path, chanctx_idx)?;
    rfk_backup_bb_reg(card, &mut backup_bb_val[..])?;
    rfk_backup_rf_reg(card, &mut backup_rf_val[path as usize][..], path)?;
    iqk_macbb_setting(card, phy_idx, path)?;
    iqk_preset(card, path)?;
    iqk_start_iqk(card, phy_idx, path)?;
    iqk_restore(card, path)?;
    iqk_afebb_restore(card, phy_idx, path)?;
    rfk_restore_bb_reg(card, &backup_bb_val[..])?;
    rfk_restore_rf_reg(card, &backup_rf_val[path as usize][..], path)?;
    Ok(())
}

/// `_tssi_set_tssi_track`
pub(crate) fn tssi_set_tssi_track<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    card.follow(&TSSI_TRACK_DEFS_A)?;
    Ok(())
}

/// `_tssi_set_txagc_offset_mv_avg`
pub(crate) fn tssi_set_txagc_offset_mv_avg<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
) -> Done<L> {
    card.follow(&TSSI_MV_AVG_DEFS_A)?;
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
    let mut gidx: u32 = 0;
    let mut gidx_1st: u32 = 0;
    let mut gidx_2nd: u32 = 0;
    let ch: u8 = chan.channel;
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
    let mut tgidx: u32 = 0;
    let mut tgidx_1st: u32 = 0;
    let mut tgidx_2nd: u32 = 0;
    let ch: u8 = chan.channel;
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

/// `_set_ch`
pub(crate) fn set_ch<L: Link>(card: &mut Card<L>, val: u32) -> Done<L> {
    let mut timeout: bool = false;
    timeout = set_s0_arfc18(card, val)?;
    if !timeout {
        lck_check(card)?;
    }
    Ok(())
}

/// `_bw_setting`
pub(crate) fn bw_setting<L: Link>(card: &mut Card<L>, path: u32, bw: u32, dav: bool) -> Done<L> {
    let reg18_addr: u32 = if dav { RR_CFGCH } else { RR_CFGCH_V1 };
    let mut rf_reg18: u32 = 0;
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
    card.follow(&DACK_S0_1_DEFS)?;
    dack_reset(card, RF_PATH_A)?;
    card.bb_set(R_DCOF1, B_DCOF1_S, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        done = dack_s0_poll(card)?;
        Ok(done)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[0] = true;
    }
    card.follow(&DACK_S0_2_DEFS)?;
    dack_backup_s0(card)?;
    dack_reload(card, RF_PATH_A)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 0)?;
    Ok(())
}

/// `_rxbb_ofst_swap`
pub(crate) fn rxbb_ofst_swap<L: Link>(card: &mut Card<L>, path: u32, rf_mode: u8) -> Done<L> {
    let mut val: u32 = 0;
    let mut val_i: u32 = 0;
    let mut val_q: u32 = 0;
    val_i = card.rf_get(path as u8, RR_DCK, RR_DCK_S1)?;
    val_q = card.rf_get(path as u8, RR_DCK1, RR_DCK1_S1)?;
    val = (val_q << 4) | val_i;
    card.rf_set(path as u8, RR_LUTWE2, RR_LUTWE2_DIS, 1)?;
    card.rf_set(path as u8, RR_LUTWA, RFREG_MASK, rf_mode as u32)?;
    card.rf_set(path as u8, RR_LUTWD0, RFREG_MASK, val)?;
    card.rf_set(path as u8, RR_LUTWE2, RR_LUTWE2_DIS, 0)?;
    Ok(())
}

/// `_dpk_bb_afe_restore`
pub(crate) fn dpk_bb_afe_restore<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_P0_NRBW + (path << 13), B_P0_NRBW_DBG, 0)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x10 + path), 1)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x14 + path), 0)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x18 + path), 1)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x1c + path), 0)?;
    card.bb_set(R_UPD_CLK + (path << 13), MASKDWORD, 0)?;
    card.bb_set(R_P0_RXCK + (path << 13), B_P0_TXCK_ALL, 0)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x10 + path), 0)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x18 + path), 0)?;
    Ok(())
}

/// `_dpk_bb_afe_setting`
pub(crate) fn dpk_bb_afe_setting<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_ADC_FIFO, 1u32 << (0x10 + path), 1)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x14 + path), 0)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x18 + path), 1)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x1c + path), 0)?;
    card.bb_set(R_UPD_CLK + (path << 13), MASKDWORD, 0xd801dffd)?;
    txck_force(card, path, true, DAC_960M)?;
    rxck_force(card, path, true, ADC_1920M)?;
    card.bb_set(R_DCIM, B_DCIM_FR, 0)?;
    card.bb_set(R_ADCMOD, B_ADCMOD_AUTO_RST, 1)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 1)?;
    card.wait(1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x1f)?;
    card.wait(0xa)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x13)?;
    card.wait(2)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 1)?;
    card.wait(2)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0x41)?;
    card.wait(0xa)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x14 + path), 1)?;
    card.bb_set(R_ADC_FIFO, 1u32 << (0x1c + path), 1)?;
    Ok(())
}

/// `_dpk_bkup_kip`
pub(crate) fn dpk_bkup_kip<L: Link>(
    card: &mut Card<L>,
    reg: &[u32],
    reg_bkup: &mut [[u32; 8]],
    path: u8,
) -> Done<L> {
    for i in 0..8 {
        reg_bkup[path as usize][i as usize] =
            card.bb_get(reg[i as usize].wrapping_add((path as u32) << 8), MASKDWORD)?;
    }
    Ok(())
}

/// `_dpk_bkup_rf`
pub(crate) fn dpk_bkup_rf<L: Link>(
    card: &mut Card<L>,
    rf_reg: &[u32],
    rf_bkup: &mut [[u32; 4]],
    path: u8,
) -> Done<L> {
    for i in 0..4 {
        rf_bkup[path as usize][i as usize] = card.rf_get(path, rf_reg[i as usize], RFREG_MASK)?;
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

/// `_dpk_init`
pub(crate) fn dpk_init<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    card.dpk.bp[path as usize][kidx as usize].path_ok = 0;
    Ok(())
}

/// `_dpk_kip_pwr_clk_onoff`
pub(crate) fn dpk_kip_pwr_clk_onoff<L: Link>(card: &mut Card<L>, turn_on: bool) -> Done<L> {
    if turn_on {
        card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
        card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x807f030a)?;
    } else {
        card.bb_set(R_NCTL_RPT, MASKDWORD, 0)?;
        card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
        card.bb_set(R_DPK_WR, 0x40000, 1)?;
    }
    Ok(())
}

/// `_dpk_kip_restore`
pub(crate) fn dpk_kip_restore<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    dpk_one_shot(card, phy, path, D_KIP_RESTORE)?;
    dpk_kip_control_rfc(card, path, false)?;
    dpk_txpwr_bb_force(card, path, false)?;
    Ok(())
}

/// `_dpk_main`
pub(crate) fn dpk_main<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L, bool> {
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    let init_xdbm: u8 = 0x11;
    let mut is_fail: bool = false;
    dpk_kip_control_rfc(card, path, false)?;
    rfk_rf_direct_cntrl(card, path, false)?;
    card.rf_set(path as u8, RR_BBDC, RFREG_MASK, 0x3ffd)?;
    dpk_rf_setting(card, path, kidx)?;
    set_rx_dck(card, path, 5)?;
    dpk_kip_pwr_clk_onoff(card, true)?;
    dpk_kip_preset(card, phy, path, kidx)?;
    dpk_txpwr_bb_force(card, path, true)?;
    dpk_kip_set_txagc(card, phy, path, init_xdbm, true)?;
    dpk_tpg_sel(card, path, kidx)?;
    is_fail = dpk_agc(card, phy, path, kidx, init_xdbm, 0)? != 0;
    'error: {
        if is_fail {
            break 'error;
        }
        dpk_idl_mpa(card, phy, path, kidx)?;
        dpk_para_query(card, path, kidx)?;
        dpk_on(card, phy, path, kidx)?;
    }
    dpk_kip_control_rfc(card, path, false)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_MASK, RF_RX)?;
    Ok(is_fail)
}

/// `_dpk_onoff`
pub(crate) fn dpk_onoff<L: Link>(card: &mut Card<L>, path: u32, off: bool) -> Done<L> {
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    let off_reverse: u8 = (if off { 0 } else { 1 }) as u8;
    let mut val: u8 = 0;
    val = (u32::from(card.dpk.is_dpk_enable)
        * off_reverse as u32
        * card.dpk.bp[path as usize][kidx as usize].path_ok as u32) as u8;
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        0xf0000000,
        val as u32,
    )?;
    Ok(())
}

/// `_dpk_reload_kip`
pub(crate) fn dpk_reload_kip<L: Link>(
    card: &mut Card<L>,
    reg: &[u32],
    reg_bkup: &[[u32; 8]],
    path: u8,
) -> Done<L> {
    for i in 0..8 {
        card.bb_set(
            reg[i as usize].wrapping_add((path as u32) << 8),
            MASKDWORD,
            reg_bkup[path as usize][i as usize],
        )?;
    }
    Ok(())
}

/// `_dpk_reload_rf`
pub(crate) fn dpk_reload_rf<L: Link>(
    card: &mut Card<L>,
    rf_reg: &[u32],
    rf_bkup: &[[u32; 4]],
    path: u8,
) -> Done<L> {
    for i in 0..4 {
        card.rf_set(
            path,
            rf_reg[i as usize],
            RFREG_MASK,
            rf_bkup[path as usize][i as usize],
        )?;
    }
    Ok(())
}

/// `_dpk_rxagc_onoff`
pub(crate) fn dpk_rxagc_onoff<L: Link>(card: &mut Card<L>, path: u32, turn_on: bool) -> Done<L> {
    if path == RF_PATH_A {
        card.bb_set(R_P0_AGC_CTL, B_P0_AGC_EN, u32::from(turn_on))?;
    } else {
        card.bb_set(R_P1_AGC_CTL, B_P1_AGC_EN, u32::from(turn_on))?;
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

/// `_dpk_tssi_slope_k_onoff`
pub(crate) fn dpk_tssi_slope_k_onoff<L: Link>(
    card: &mut Card<L>,
    path: u32,
    is_on: bool,
) -> Done<L> {
    card.bb_set(
        R_P0_TSSI_SLOPE_CAL + (path << 13),
        B_P0_TSSI_SLOPE_CAL_EN,
        u32::from(is_on),
    )?;
    Ok(())
}

/// `_rfk_drf_direct_cntrl`
pub(crate) fn rfk_drf_direct_cntrl<L: Link>(
    card: &mut Card<L>,
    path: u32,
    is_bybb: bool,
) -> Done<L> {
    if is_bybb {
        card.rf_set(path as u8, RR_BBDC, RR_BBDC_SEL, 1)?;
    } else {
        card.rf_set(path as u8, RR_BBDC, RR_BBDC_SEL, 0)?;
    }
    Ok(())
}

/// `_iqk_afebb_restore`
pub(crate) fn iqk_afebb_restore<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.follow(&IQK_AFEBB_RESTORE_DEFS)?;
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
    card.iqk.iqk_band[path as usize] = chan.band_type as u8;
    card.iqk.iqk_bw[path as usize] = chan.band_width as u8;
    card.iqk.iqk_ch[path as usize] = chan.channel;
    card.iqk.iqk_table_idx[path as usize] = idx;
    Ok(())
}

/// `_iqk_macbb_setting`
pub(crate) fn iqk_macbb_setting<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.follow(&IQK_MACBB_DEFS)?;
    txck_force(card, path as u32, true, DAC_960M)?;
    card.bb_set(R_UPD_CLK, B_DPD_GDIS, 1)?;
    rxck_force(card, path as u32, true, ADC_1920M)?;
    card.follow(&IQK_MACBB_BH_DEFS)?;
    Ok(())
}

/// `_iqk_preset`
pub(crate) fn iqk_preset<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x81ff010a)?;
    Ok(())
}

/// `_iqk_restore`
pub(crate) fn iqk_restore<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut fail: bool = false;
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x1219)?;
    card.wait(0xa)?;
    fail = iqk_check_cal(card, path)?;
    card.rf_set(0, RR_LUTWE, RR_LUTWE_LOK, 0)?;
    card.rf_set(0, RR_LUTDBG, RR_LUTDBG_TIA, 0)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
    Ok(())
}

/// `_iqk_start_iqk`
pub(crate) fn iqk_start_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    iqk_by_path(card, phy_idx, path)?;
    Ok(())
}

/// `_rfk_backup_bb_reg`
pub(crate) fn rfk_backup_bb_reg<L: Link>(
    card: &mut Card<L>,
    backup_bb_reg_val: &mut [u32],
) -> Done<L> {
    for i in 0..7 {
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
    for i in 0..7 {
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

/// `_tssi_alimentk_dump_result`
pub(crate) fn tssi_alimentk_dump_result<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    Ok(())
}

/// `_lck_check`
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

/// `_set_s0_arfc18`
pub(crate) fn set_s0_arfc18<L: Link>(card: &mut Card<L>, val: u32) -> Done<L, bool> {
    let mut bak: u32 = 0;
    let mut tmp: u32 = 0;
    let mut ret: i32 = 0;
    bak = card.rf_get(0, RR_LDO, RFREG_MASK)?;
    card.rf_set(0, RR_LDO, RR_LDO_SEL, 1)?;
    card.rf_set(0, RR_CFGCH, RFREG_MASK, val)?;
    ret = card.poll(1, 0x3e8, |card| {
        tmp = card.rf_get(0, RR_LPF, RR_LPF_BUSY)?;
        Ok(tmp == 0)
    })?;
    card.rf_set(0, RR_LDO, RFREG_MASK, bak)?;
    Ok(ret != 0)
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
    card.dack.dadck_d[0][0] = card
        .bb_get(R_DACK_DADCK00, B_DACK_DADCK00)?
        .wrapping_add(0x18) as u8;
    card.dack.dadck_d[0][1] = card
        .bb_get(R_DACK_DADCK01, B_DACK_DADCK01)?
        .wrapping_add(0x18) as u8;
    Ok(())
}

/// `_dack_reload`
pub(crate) fn dack_reload<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    for index in 0..2 {
        dack_reload_by_path(card, path, index)?;
    }
    Ok(())
}

/// `_dack_reset`
pub(crate) fn dack_reset<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_DCOF0, B_DCOF0_RST, 0)?;
    card.bb_set(R_DCOF0, B_DCOF0_RST, 1)?;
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

/// `_rxck_force`
pub(crate) fn rxck_force<L: Link>(card: &mut Card<L>, path: u32, force: bool, ck: u32) -> Done<L> {
    let mut ck960_8851b: [u32; 7] = [8, 2, 2, 4, 0xf, 0xa, 0x92];
    let mut ck1920_8851b: [u32; 7] = [9, 0, 0, 3, 0xf, 0xa, 0x49];
    let mut data: &[u32] = &[];
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_RXCK_ON, 0)?;
    if !force {
        return Ok(());
    }
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_RXCK_VAL, ck)?;
    card.bb_set(R_P0_RXCK | (path << 13), B_P0_RXCK_ON, 1)?;
    match ck {
        ADC_960M => {
            data = &ck960_8851b;
        }
        _ => {
            data = &ck1920_8851b;
        }
    }
    card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_CTL, data[0])?;
    card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_EN, data[1])?;
    card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_BW0, data[2])?;
    card.bb_set(R_P0_CFCH_BW1 | (path << 8), B_P0_CFCH_BW1, data[3])?;
    card.bb_set(R_DRCK | (path << 8), B_DRCK_MUL, data[4])?;
    card.bb_set(R_ADCMOD | (path << 8), B_ADCMOD_LP, data[5])?;
    card.bb_set(R_P0_RXCK | (path << 8), B_P0_RXCK_ADJ, data[6])?;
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

/// `_dpk_kip_control_rfc`
pub(crate) fn dpk_kip_control_rfc<L: Link>(
    card: &mut Card<L>,
    path: u32,
    ctrl_by_kip: bool,
) -> Done<L> {
    card.bb_set(
        R_UPD_CLK + (path << 13),
        B_IQK_RFC_ON,
        u32::from(ctrl_by_kip),
    )?;
    Ok(())
}

/// `_dpk_one_shot`
pub(crate) fn dpk_one_shot<L: Link>(card: &mut Card<L>, phy: u32, path: u32, id: u32) -> Done<L> {
    let mut dpk_cmd: u16 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    dpk_cmd = ((id << 8) | (0x19 + path * 0x12)) as u16;
    card.bb_set(R_NCTL_CFG, MASKDWORD, dpk_cmd as u32)?;
    ret = card.poll(0xa, 0x4e20, |card| {
        val = card.bb_get(0xbff8, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    card.wait(1)?;
    ret = card.poll(1, 0x7d0, |card| {
        val = card.bb_get(R_RPT_COM, MASKLWORD)?;
        Ok(val == 0x8000)
    })?;
    card.bb_set(R_NCTL_N1, MASKBYTE0, 0)?;
    Ok(())
}

/// `_dpk_txpwr_bb_force`
pub(crate) fn dpk_txpwr_bb_force<L: Link>(card: &mut Card<L>, path: u32, force: bool) -> Done<L> {
    card.bb_set(R_TXPWRB + (path << 13), B_TXPWRB_ON, u32::from(force))?;
    card.bb_set(R_TXPWRB_H + (path << 13), B_TXPWRB_RDY, u32::from(force))?;
    Ok(())
}

/// `_dpk_agc`
pub(crate) fn dpk_agc<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    init_xdbm: u8,
    loss_only: u8,
) -> Done<L, u8> {
    let mut tmp_dbm: u8 = init_xdbm;
    let mut tmp_gl_idx: u8 = 0;
    let mut step: u8 = 0;
    let mut goout: u8 = 0;
    let mut agc_cnt: u8 = 0;
    let mut is_fail: bool = false;
    let mut limit: i32 = 0xc8;
    let mut tmp_rxbb: u8 = 0;
    let mut dgain: u16 = 0;
    loop {
        'choice: {
            match step as u32 {
                DPK_AGC_STEP_SYNC_DGAIN => {
                    is_fail = dpk_kip_set_rxagc(card, phy, path, kidx)?;
                    if is_fail {
                        goout = 1;
                        break 'choice;
                    }
                    dgain = dpk_dgain_read(card)?;
                    if dgain > 0x5fc || dgain < 0x556 {
                        dpk_one_shot(card, phy, path, D_SYNC)?;
                        dpk_dgain_read(card)?;
                    }
                    if agc_cnt == 0 {
                        if card.dpk.bp[path as usize][kidx as usize].band == RTW89_BAND_2G {
                            dpk_bypass_rxiqc(card, path)?;
                        } else {
                            dpk_lbk_rxiqk(card, phy, path)?;
                        }
                    }
                    step = 1;
                }
                DPK_AGC_STEP_GAIN_LOSS_IDX => {
                    tmp_gl_idx = dpk_gainloss(card, phy, path, kidx)?;
                    if dpk_pas_read(card, 1)? == 2 && tmp_gl_idx > 0 {
                        step = 3;
                    } else if (tmp_gl_idx == 0 && dpk_pas_read(card, 1)? == 1) || tmp_gl_idx >= 7 {
                        step = 2;
                    } else if tmp_gl_idx == 0 {
                        step = 3;
                    } else {
                        step = 4;
                    }
                }
                DPK_AGC_STEP_GL_GT_CRITERION => {
                    if tmp_dbm <= 7 {
                        goout = 1;
                    } else {
                        tmp_dbm = ((tmp_dbm as i32 - 3) as u8).max(7);
                        dpk_kip_set_txagc(card, phy, path, tmp_dbm, true)?;
                    }
                    step = 0;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_GL_LT_CRITERION => {
                    if tmp_dbm >= 0x18 {
                        goout = 1;
                    } else {
                        tmp_dbm = ((tmp_dbm as u32 + 2) as u8).min(0x18);
                        dpk_kip_set_txagc(card, phy, path, tmp_dbm, true)?;
                    }
                    step = 0;
                    agc_cnt = (agc_cnt as u32 + 1) as u8;
                }
                DPK_AGC_STEP_SET_TX_GAIN => {
                    dpk_kip_control_rfc(card, path, false)?;
                    tmp_rxbb = card.rf_get(path as u8, RR_MOD, RR_MOD_RXB)? as u8;
                    tmp_rxbb = ((tmp_rxbb as u32 + tmp_gl_idx as u32) as u8).min(0x1f);
                    card.rf_set(path as u8, RR_MOD, RR_MOD_RXB, tmp_rxbb as u32)?;
                    dpk_kip_control_rfc(card, path, true)?;
                    goout = 1;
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
    Ok(u8::from(is_fail))
}

/// `_dpk_idl_mpa`
pub(crate) fn dpk_idl_mpa<L: Link>(card: &mut Card<L>, phy: u32, path: u32, kidx: u8) -> Done<L> {
    if card.bb_get(R_IDL_MPA, B_IDL_MD500)? == 1 {
        dpk_set_mdpd_para(card, 2)?;
    } else if card.bb_get(R_IDL_MPA, B_IDL_MD530)? == 1 {
        dpk_set_mdpd_para(card, 1)?;
    } else {
        dpk_set_mdpd_para(card, 0)?;
    }
    card.bb_set(R_DPK_IDL, B_DPK_IDL, 0)?;
    card.wait(0x3e8)?;
    dpk_one_shot(card, phy, path, D_MDPK_IDL)?;
    Ok(())
}

/// `_dpk_kip_preset`
pub(crate) fn dpk_kip_preset<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
) -> Done<L> {
    {
        let v42 = card.rf_get(path as u8, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_KIP_MOD, B_KIP_MOD, v42)?
    };
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        B_DPD_SEL,
        1,
    )?;
    dpk_kip_control_rfc(card, path, true)?;
    dpk_one_shot(card, phy, path, D_KIP_PRESET)?;
    Ok(())
}

/// `_dpk_kip_set_txagc`
pub(crate) fn dpk_kip_set_txagc<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    mut dbm: u8,
    set_from_bb: bool,
) -> Done<L> {
    if set_from_bb {
        dbm = dbm.clamp(7, 0x18);
        card.bb_set(R_TXPWRB + (path << 13), B_TXPWRB_VAL, (dbm as u32) << 2)?;
    }
    dpk_one_shot(card, phy, path, D_TXAGC)?;
    dpk_kset_query(card, path)?;
    Ok(())
}

/// `_dpk_on`
pub(crate) fn dpk_on<L: Link>(card: &mut Card<L>, phy: u32, path: u32, kidx: u8) -> Done<L> {
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_MDPD, 1)?;
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_MDPD, 0)?;
    {
        let v43 = dpk_order_convert(card)? as u32;
        card.bb_set(
            (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
            B_DPD_ORDER,
            v43,
        )?
    };
    card.dpk.bp[path as usize][kidx as usize].path_ok =
        (card.dpk.bp[path as usize][kidx as usize].path_ok as u32
            | 1u32.wrapping_shl(card.dpk.cur_k_set as u32)) as u8;
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        B_DPD_MEN,
        card.dpk.bp[path as usize][kidx as usize].path_ok as u32,
    )?;
    dpk_gain_normalize(card, phy, path, kidx, false)?;
    Ok(())
}

/// `_dpk_para_query`
pub(crate) fn dpk_para_query<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    let mut reg: [[u32; 4]; 2] = [
        [0x8190, 0x8194, 0x8198, 0x81a4],
        [0x81a8, 0x81c4, 0x81c8, 0x81e8],
    ];
    let mut cur_k_set: u8 = card.dpk.cur_k_set;
    let mut para: u32 = 0;
    if cur_k_set >= 4 {
        cur_k_set = 2;
    }
    para = card.bb_get(
        reg[kidx as usize][cur_k_set as usize].wrapping_add(path << 8),
        MASKDWORD,
    )?;
    card.dpk.bp[path as usize][kidx as usize].txagc_dpk = ((para >> 10) & 0x3f) as u8;
    card.dpk.bp[path as usize][kidx as usize].ther_dpk = ((para >> 26) & 0x3f) as u8;
    Ok(())
}

/// `_dpk_rf_setting`
pub(crate) fn dpk_rf_setting<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    if card.dpk.bp[path as usize][kidx as usize].band == RTW89_BAND_2G {
        card.rf_set(path as u8, RR_MOD, RFREG_MASK, 0x50521)?;
        card.rf_set(path as u8, RR_MOD_V1, RR_MOD_MASK, RF_DPK)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_ATTC, 0)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_ATTR, 7)?;
    } else {
        card.rf_set(path as u8, RR_MOD, RFREG_MASK, 0x50521)?;
        card.rf_set(path as u8, RR_MOD_V1, RR_MOD_MASK, RF_DPK)?;
        card.rf_set(path as u8, RR_RXA2, RR_RAA2_SATT, 3)?;
    }
    card.rf_set(path as u8, RR_RCKD, RR_RCKD_BW, 1)?;
    card.rf_set(
        path as u8,
        RR_BTC,
        RR_BTC_TXBB,
        card.dpk.bp[path as usize][kidx as usize].bw.wrapping_add(1),
    )?;
    card.rf_set(path as u8, RR_BTC, RR_BTC_RXBB, 0)?;
    card.rf_set(path as u8, RR_RXBB2, RR_RXBB2_EBW, 0)?;
    Ok(())
}

/// `_dpk_tpg_sel`
pub(crate) fn dpk_tpg_sel<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_80 {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 0)?;
        card.bb_set(R_TPG_SEL, MASKDWORD, 0xffe0fa00)?;
    } else if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_40 {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 2)?;
        card.bb_set(R_TPG_SEL, MASKDWORD, 0xff4009e0)?;
    } else {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 1)?;
        card.bb_set(R_TPG_SEL, MASKDWORD, 0xf9f007d0)?;
    }
    Ok(())
}

/// `_rfk_rf_direct_cntrl`
pub(crate) fn rfk_rf_direct_cntrl<L: Link>(
    card: &mut Card<L>,
    path: u32,
    is_bybb: bool,
) -> Done<L> {
    if is_bybb {
        card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 1)?;
    } else {
        card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 0)?;
    }
    Ok(())
}

/// `_iqk_check_cal`
pub(crate) fn iqk_check_cal<L: Link>(card: &mut Card<L>, path: u8) -> Done<L, bool> {
    let mut fail1: bool = false;
    let mut fail2: bool = false;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = card.poll(0xa, 0x2008, |card| {
        val = card.bb_get(0xbff8, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    if ret != 0 {
        fail1 = true;
    }
    card.wait(0xa)?;
    ret = card.poll(0xa, 0xc8, |card| {
        val = card.bb_get(R_RPT_COM, B_RPT_COM_RDY)?;
        Ok(val == 0x8000)
    })?;
    if ret != 0 {
        fail2 = true;
    }
    card.wait(0xa)?;
    card.bb_set(R_NCTL_N1, MASKBYTE0, 0)?;
    Ok(fail1 || fail2)
}

/// `_iqk_by_path`
pub(crate) fn iqk_by_path<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    let mut lok_is_fail: bool = false;
    for i in 0..1 {
        iqk_txk_setting(card, path)?;
        if card.iqk.iqk_band[path as usize] == 0 {
            lok_is_fail = iqk_2g_lok(card, phy_idx, path)?;
        } else {
            lok_is_fail = iqk_5g_lok(card, phy_idx, path)?;
        }
        if !lok_is_fail {
            break;
        }
    }
    if card.iqk.is_nbiqk {
        if card.iqk.iqk_band[path as usize] == 0 {
            card.iqk.iqk_tx_fail[0][path as usize] = iqk_2g_nbtxk(card, phy_idx, path)?;
        } else {
            card.iqk.iqk_tx_fail[0][path as usize] = iqk_5g_nbtxk(card, phy_idx, path)?;
        }
    } else {
        if card.iqk.iqk_band[path as usize] == 0 {
            card.iqk.iqk_tx_fail[0][path as usize] = txk_2g_group_sel(card, phy_idx, path)?;
        } else {
            card.iqk.iqk_tx_fail[0][path as usize] = txk_5g_group_sel(card, phy_idx, path)?;
        }
    }
    iqk_rxclk_setting(card, path)?;
    iqk_rxk_setting(card, path)?;
    adc_fifo_rst(card, phy_idx, path)?;
    if card.iqk.is_nbiqk {
        if card.iqk.iqk_band[path as usize] == 0 {
            card.iqk.iqk_rx_fail[0][path as usize] = iqk_2g_nbrxk(card, phy_idx, path)?;
        } else {
            card.iqk.iqk_rx_fail[0][path as usize] = iqk_5g_nbrxk(card, phy_idx, path)?;
        }
    } else {
        if card.iqk.iqk_band[path as usize] == 0 {
            card.iqk.iqk_rx_fail[0][path as usize] = rxk_2g_group_sel(card, phy_idx, path)?;
        } else {
            card.iqk.iqk_rx_fail[0][path as usize] = rxk_5g_group_sel(card, phy_idx, path)?;
        }
    }
    Ok(())
}

/// `_dack_reload_by_path`
pub(crate) fn dack_reload_by_path<L: Link>(card: &mut Card<L>, path: u32, index: u8) -> Done<L> {
    let mut idx_offset: u32 = 0;
    let mut path_offset: u32 = 0;
    let mut offset: u32 = 0;
    let mut reg: u32 = 0;
    let mut tmp: u32 = 0;
    if index == 0 {
        idx_offset = 0;
    } else {
        idx_offset = 0x14;
    }
    if path == RF_PATH_A {
        path_offset = 0;
    } else {
        path_offset = 0x28;
    }
    offset = idx_offset.wrapping_add(path_offset);
    card.bb_set(R_DCOF1, B_DCOF1_RST, 1)?;
    card.bb_set(R_DCOF9, B_DCOF9_RST, 1)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 0xc) as usize] as u32)
            << i as u32 * 8;
    }
    reg = 0xc200u32.wrapping_add(offset);
    card.bb_write(reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 8) as usize] as u32)
            << i as u32 * 8;
    }
    reg = 0xc204u32.wrapping_add(offset);
    card.bb_write(reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 4) as usize] as u32)
            << i as u32 * 8;
    }
    reg = 0xc208u32.wrapping_add(offset);
    card.bb_write(reg, tmp)?;
    tmp = 0;
    for i in 0..4 {
        tmp |= (card.dack.msbk_d[path as usize][index as usize][i as usize] as u32) << i as u32 * 8;
    }
    reg = 0xc20cu32.wrapping_add(offset);
    card.bb_write(reg, tmp)?;
    tmp = 0;
    tmp = ((card.dack.biask_d[path as usize][index as usize] as u32) << 22)
        | ((card.dack.dadck_d[path as usize][index as usize] as u32) << 14);
    reg = 0xc210u32.wrapping_add(offset);
    card.bb_write(reg, tmp)?;
    card.bb_set(R_DACKN0_CTL.wrapping_add(offset), B_DACKN0_EN, 1)?;
    Ok(())
}

/// `_dpk_bypass_rxiqc`
pub(crate) fn dpk_bypass_rxiqc<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_DPD_V1 + (path << 8), B_DPD_LBK, 1)?;
    card.bb_set(R_RXIQC + (path << 8), MASKDWORD, 0x40000002)?;
    Ok(())
}

/// `_dpk_dgain_read`
pub(crate) fn dpk_dgain_read<L: Link>(card: &mut Card<L>) -> Done<L, u16> {
    let mut dgain: u16 = 0;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0)?;
    dgain = card.bb_get(R_RPT_COM, B_PRT_COM_DCI)? as u16;
    Ok(dgain)
}

/// `_dpk_gainloss`
pub(crate) fn dpk_gainloss<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
) -> Done<L, u8> {
    dpk_one_shot(card, phy, path, D_GAIN_LOSS)?;
    dpk_kip_set_txagc(card, phy, path, 0xff, false)?;
    card.bb_set(R_DPK_GL + (path << 8), B_DPK_GL_A1, 0xf078)?;
    card.bb_set(R_DPK_GL + (path << 8), B_DPK_GL_A0, 0)?;
    Ok(dpk_gainloss_read(card)?)
}

/// `_dpk_kip_set_rxagc`
pub(crate) fn dpk_kip_set_rxagc<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
) -> Done<L, bool> {
    dpk_kip_control_rfc(card, path, false)?;
    {
        let v44 = card.rf_get(path as u8, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_KIP_MOD, B_KIP_MOD, v44)?
    };
    dpk_kip_control_rfc(card, path, true)?;
    dpk_one_shot(card, phy, path, D_RXAGC)?;
    Ok(dpk_sync_check(card, path, kidx)?)
}

/// `_dpk_lbk_rxiqk`
pub(crate) fn dpk_lbk_rxiqk<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    let mut rf_11: u32 = 0;
    let mut reg_81cc: u32 = 0;
    let mut cur_rxbb: u8 = 0;
    card.bb_set(R_DPD_V1 + (path << 8), B_DPD_LBK, 1)?;
    card.bb_set(R_MDPK_RX_DCK, B_MDPK_RX_DCK_EN, 1)?;
    dpk_kip_control_rfc(card, path, false)?;
    cur_rxbb = card.rf_get(path as u8, RR_MOD, RR_MOD_RXB)? as u8;
    rf_11 = card.rf_get(path as u8, RR_TXIG, RFREG_MASK)?;
    reg_81cc = card.bb_get(R_KIP_IQP + (path << 8), B_KIP_IQP_SW)?;
    card.rf_set(path as u8, RR_TXIG, RR_TXIG_GR0, 0)?;
    card.rf_set(path as u8, RR_TXIG, RR_TXIG_GR1, 3)?;
    card.rf_set(path as u8, RR_TXIG, RR_TXIG_TG, 0xd)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_RXB, 0x1f)?;
    card.bb_set(R_KIP_IQP + (path << 8), B_KIP_IQP_IQSW, 0x12)?;
    card.bb_set(R_KIP_IQP + (path << 8), B_KIP_IQP_SW, 3)?;
    dpk_kip_control_rfc(card, path, true)?;
    card.bb_set(R_IQK_DIF4, MASKDWORD, 0x250025)?;
    dpk_one_shot(card, phy, path, LBK_RXIQK)?;
    dpk_kip_control_rfc(card, path, false)?;
    card.rf_set(path as u8, RR_TXIG, RFREG_MASK, rf_11)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_RXB, cur_rxbb as u32)?;
    card.bb_set(R_KIP_IQP + (path << 8), B_KIP_IQP_SW, reg_81cc)?;
    card.bb_set(R_MDPK_RX_DCK, B_MDPK_RX_DCK_EN, 0)?;
    card.bb_set(R_KPATH_CFG, B_KPATH_CFG_ED, 0)?;
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_DI, 1)?;
    dpk_kip_control_rfc(card, path, true)?;
    Ok(())
}

/// `_dpk_pas_read`
pub(crate) fn dpk_pas_read<L: Link>(card: &mut Card<L>, is_check: u8) -> Done<L, u8> {
    let mut val1_i: u32 = 0;
    let mut val1_q: u32 = 0;
    let mut val2_i: u32 = 0;
    let mut val2_q: u32 = 0;
    let mut val1_sqrt_sum: u32 = 0;
    let mut val2_sqrt_sum: u32 = 0;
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
    val1_sqrt_sum = val1_i
        .wrapping_mul(val1_i)
        .wrapping_add(val1_q.wrapping_mul(val1_q));
    val2_sqrt_sum = val2_i
        .wrapping_mul(val2_i)
        .wrapping_add(val2_q.wrapping_mul(val2_q));
    if val1_sqrt_sum < val2_sqrt_sum {
        return Ok(2);
    } else if val1_sqrt_sum >= val2_sqrt_sum.wrapping_mul(8) / 5 {
        return Ok(1);
    } else {
        return Ok(0);
    }
    Ok(0)
}

/// `_dpk_set_mdpd_para`
pub(crate) fn dpk_set_mdpd_para<L: Link>(card: &mut Card<L>, order: u8) -> Done<L> {
    match order as u32 {
        0 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, 0)?;
            card.bb_set(R_DPK_IDL, B_DPK_IDL_SEL, 2)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 3)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_DMAN, 1)?;
        }
        1 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, 1)?;
            card.bb_set(R_DPK_IDL, B_DPK_IDL_SEL, 1)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 0)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_DMAN, 0)?;
        }
        2 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, 2)?;
            card.bb_set(R_DPK_IDL, B_DPK_IDL_SEL, 0)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 0)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_DMAN, 0)?;
        }
        3 => {
            card.bb_set(R_LDL_NORM, B_LDL_NORM_OP, 3)?;
            card.bb_set(R_DPK_IDL, B_DPK_IDL_SEL, 3)?;
            card.bb_set(R_LDL_NORM, B_LDL_NORM_PN, 4)?;
            card.bb_set(R_MDPK_SYNC, B_MDPK_SYNC_DMAN, 1)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_dpk_kset_query`
pub(crate) fn dpk_kset_query<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_KIP_RPT + (path << 8), B_KIP_RPT_SEL, 0x10)?;
    card.dpk.cur_k_set = card
        .bb_get(R_RPT_PER + (path << 8), B_RPT_PER_KSET)?
        .wrapping_sub(1) as u8;
    Ok(())
}

/// `_dpk_gain_normalize`
pub(crate) fn dpk_gain_normalize<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    is_execute: bool,
) -> Done<L> {
    let mut reg: [[u32; 4]; 2] = [
        [0x8190, 0x8194, 0x8198, 0x81a4],
        [0x81a8, 0x81c4, 0x81c8, 0x81e8],
    ];
    let mut cur_k_set: u8 = card.dpk.cur_k_set;
    if cur_k_set >= 4 {
        cur_k_set = 2;
    }
    if is_execute {
        card.bb_set(R_DPK_GN + (path << 8), B_DPK_GN_AG, 0x200)?;
        card.bb_set(R_DPK_GN + (path << 8), B_DPK_GN_EN, 3)?;
        dpk_one_shot(card, phy, path, D_GAIN_NORM)?;
    } else {
        card.bb_set(
            reg[kidx as usize][cur_k_set as usize].wrapping_add(path << 8),
            0x7f,
            0x5b,
        )?;
    }
    card.dpk.bp[path as usize][kidx as usize].gs = card.bb_get(
        reg[kidx as usize][cur_k_set as usize].wrapping_add(path << 8),
        0x7f,
    )? as u8;
    Ok(())
}

/// `_dpk_order_convert`
pub(crate) fn dpk_order_convert<L: Link>(card: &mut Card<L>) -> Done<L, u8> {
    let mut order: u32 = 0;
    let mut val: u8 = 0;
    order = card.bb_get(R_LDL_NORM, B_LDL_NORM_OP)?;
    match order {
        0 => {
            val = 6;
        }
        1 => {
            val = 2;
        }
        2 => {
            val = 0;
        }
        _ => {
            val = 0xff;
        }
    }
    Ok(val)
}

/// `_adc_fifo_rst`
pub(crate) fn adc_fifo_rst<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x101)?;
    card.wait(0xa)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x1111)?;
    Ok(())
}

/// `_iqk_2g_lok`
pub(crate) fn iqk_2g_lok<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut g_txbb: [u32; 10] = [2, 6, 0xa, 0xc, 0xe, 0x10, 0x12, 0x14, 0x16, 0x17];
    let mut g_itqt: [u32; 10] = [9, 9, 9, 9, 9, 9, 0x12, 0x12, 0x12, 0x1b];
    let mut g_wa: [u32; 10] = [0, 4, 8, 0xc, 0xe, 0x10, 0x12, 0x14, 0x16, 0x17];
    let mut fail: bool = false;
    card.rf_set(0, RR_LUTDBG, RR_LUTDBG_LOK, 0)?;
    card.rf_set(0, RR_TXIG, RR_TXIG_GR0, 0)?;
    card.rf_set(0, RR_TXIG, RR_TXIG_GR1, 6)?;
    for i in 0..10 {
        card.rf_set(0, RR_TXIG, RR_TXIG_TG, g_txbb[i as usize])?;
        card.rf_set(0, RR_LUTWA, RR_LUTWA_M1, g_wa[i as usize])?;
        card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
        card.bb_set(R_KIP_IQP, B_KIP_IQP_IQSW, g_itqt[i as usize])?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x21)?;
        card.bb_set(R_NCTL_CFG, MASKDWORD, 0x109 | (1u32 << (4 + path as u32)))?;
        fail |= iqk_check_cal(card, path)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_KIP_IQP, B_KIP_IQP_IQSW, g_itqt[i as usize])?;
        card.bb_set(R_NCTL_CFG, MASKDWORD, 0x309 | (1u32 << (4 + path as u32)))?;
        fail |= iqk_check_cal(card, path)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 0)?;
    }
    Ok(fail)
}

/// `_iqk_2g_nbrxk`
pub(crate) fn iqk_2g_nbrxk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut kfail: bool = false;
    let mut notready: bool = false;
    let gp: u8 = 3;
    let mut rf_0: u32 = 0;
    card.rf_set(path, RR_MOD, RR_MOD_RGM, G_IDXRXGAIN[gp as usize])?;
    card.rf_set(path, RR_RXBB, RR_RXBB_C2, G_IDXATTC2[gp as usize])?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 0)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP_V1, gp as u32)?;
    card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
    card.wait(0xa)?;
    rf_0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
    card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, rf_0)?;
    card.bb_set(R_IQK_RXA, B_IQK_RXAGC, G_IDXRXAGC[gp as usize])?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
    notready = iqk_one_shot(card, phy_idx, path, 4)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_OFF, 0x13)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
    notready = iqk_one_shot(card, phy_idx, path, 7)?;
    card.iqk.nb_rxcfir[path as usize] = card.bb_get(R_RXIQC, MASKDWORD)? | 2;
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.bb_set(R_RXIQC + ((path as u32) << 8), MASKDWORD, 0x40000002)?;
        card.iqk.is_wb_rxiqk[path as usize] = false;
    } else {
        card.iqk.is_wb_rxiqk[path as usize] = false;
    }
    Ok(kfail)
}

/// `_iqk_2g_nbtxk`
pub(crate) fn iqk_2g_nbtxk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut kfail: bool = false;
    let mut notready: bool = false;
    for gp in 0..1 {
        card.rf_set(path, RR_TXIG, RR_TXIG_GR0, G_POWER_RANGE[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_GR1, G_TRACK_RANGE[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_TG, G_GAIN_BB[gp as usize])?;
        card.bb_set(R_KIP_IQP, MASKDWORD, G_ITQT[gp as usize])?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G2, 0)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP, gp as u32)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        notready = iqk_one_shot(card, phy_idx, path, 6)?;
        card.iqk.nb_txcfir[path as usize] =
            card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)? | 2;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000002)?;
        card.iqk.is_wb_rxiqk[path as usize] = false;
    } else {
        card.iqk.is_wb_rxiqk[path as usize] = false;
    }
    Ok(kfail)
}

/// `_iqk_5g_lok`
pub(crate) fn iqk_5g_lok<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut a_txbb: [u32; 10] = [2, 6, 0xa, 0xc, 0xe, 0x10, 0x12, 0x14, 0x16, 0x17];
    let mut a_itqt: [u32; 10] = [9, 9, 9, 0x12, 0x12, 0x12, 0x1b, 0x1b, 0x1b, 0x1b];
    let mut a_wa: [u32; 10] = [0x80, 0x84, 0x88, 0x8c, 0x8e, 0x90, 0x92, 0x94, 0x96, 0x97];
    let mut fail: bool = false;
    card.rf_set(0, RR_LUTDBG, RR_LUTDBG_LOK, 0)?;
    card.rf_set(0, RR_TXIG, RR_TXIG_GR0, 0)?;
    card.rf_set(0, RR_TXIG, RR_TXIG_GR1, 7)?;
    for i in 0..10 {
        card.rf_set(0, RR_TXIG, RR_TXIG_TG, a_txbb[i as usize])?;
        card.rf_set(0, RR_LUTWA, RR_LUTWA_M1, a_wa[i as usize])?;
        card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
        card.bb_set(R_KIP_IQP, B_KIP_IQP_IQSW, a_itqt[i as usize])?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x21)?;
        card.bb_set(R_NCTL_CFG, MASKDWORD, 0x109 | (1u32 << (4 + path as u32)))?;
        fail |= iqk_check_cal(card, path)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_KIP_IQP, B_KIP_IQP_IQSW, a_itqt[i as usize])?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x21)?;
        card.bb_set(R_NCTL_CFG, MASKDWORD, 0x309 | (1u32 << (4 + path as u32)))?;
        fail |= iqk_check_cal(card, path)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 0)?;
    }
    Ok(fail)
}

/// `_iqk_5g_nbrxk`
pub(crate) fn iqk_5g_nbrxk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut kfail: bool = false;
    let mut notready: bool = false;
    let gp: u8 = 2;
    let mut rf_0: u32 = 0;
    let mut val: u32 = 0;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0x1000)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 4)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x17)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 5)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x27)?;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0)?;
    val = card.rf_get(0, RR_RXA2, 0x20)?;
    card.rf_set(0, RR_MOD, RR_MOD_MASK, 0xc)?;
    card.rf_set(0, RR_MOD, RR_MOD_RGM, A_IDXRXGAIN[gp as usize])?;
    card.rf_set(0, RR_RXA2, RR_RXA2_ATT, A_IDXATTC2[gp as usize])?;
    card.rf_set(0, RR_RXA2, 0x20, 1)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 0)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP_V1, gp as u32)?;
    card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
    card.wait(0x64)?;
    rf_0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
    card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, rf_0)?;
    card.bb_set(R_IQK_RXA, B_IQK_RXAGC, A_IDXRXAGC[gp as usize])?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
    notready = iqk_one_shot(card, phy_idx, path, 4)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_OFF, 0x13)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
    notready = iqk_one_shot(card, phy_idx, path, 7)?;
    card.iqk.nb_rxcfir[path as usize] = card.bb_get(R_RXIQC, MASKDWORD)? | 2;
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.bb_set(R_IQK_RES + ((path as u32) << 8), 0xf, 0)?;
        card.bb_set(R_RXIQC + ((path as u32) << 8), MASKDWORD, 0x40000002)?;
        card.iqk.is_wb_rxiqk[path as usize] = false;
    } else {
        card.iqk.is_wb_rxiqk[path as usize] = false;
    }
    card.rf_set(0, RR_RXA2, 0x20, val)?;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0x1000)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 4)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x37)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 5)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x27)?;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0)?;
    Ok(kfail)
}

/// `_iqk_5g_nbtxk`
pub(crate) fn iqk_5g_nbtxk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut a_idx: [u8; 2] = [2, 3];
    let mut kfail: bool = false;
    let mut notready: bool = false;
    let gp: u8 = 0;
    card.rf_set(path, RR_TXIG, RR_TXIG_GR0, A_POWER_RANGE[gp as usize])?;
    card.rf_set(path, RR_TXIG, RR_TXIG_GR1, A_TRACK_RANGE[gp as usize])?;
    card.rf_set(path, RR_TXIG, RR_TXIG_TG, A_GAIN_BB[gp as usize])?;
    card.rf_set(path, RR_BIASA, RR_BIASA_A, A_ATT_SMXR[gp as usize])?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 1)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G2, 0)?;
    card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP, a_idx[gp as usize] as u32)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_KIP_IQP, MASKDWORD, A_ITQT[gp as usize])?;
    notready = iqk_one_shot(card, phy_idx, path, 6)?;
    card.iqk.nb_txcfir[path as usize] = card.bb_get(R_TXIQC, MASKDWORD)? | 2;
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000002)?;
        card.iqk.is_wb_rxiqk[path as usize] = false;
    } else {
        card.iqk.is_wb_rxiqk[path as usize] = false;
    }
    Ok(kfail)
}

/// `_iqk_rxclk_setting`
pub(crate) fn iqk_rxclk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.rf_set(path, RR_RXBB2, RR_RXBB2_CKT, 1)?;
    if card.iqk.iqk_bw[path as usize] == 2 {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x101)?;
        card.bb_set(R_UPD_CLK, B_DPD_GDIS, 1)?;
        rxck_force(card, path as u32, true, ADC_960M)?;
        card.follow(&IQK_RXCLK_80_DEFS)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x101)?;
        card.bb_set(R_UPD_CLK, B_DPD_GDIS, 1)?;
        rxck_force(card, path as u32, true, ADC_960M)?;
        card.follow(&IQK_RXCLK_OTHERS_DEFS)?;
    }
    Ok(())
}

/// `_iqk_rxk_setting`
pub(crate) fn iqk_rxk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 0)?;
    card.rf_set(path, RR_RXKPLL, RR_RXKPLL_POW, 1)?;
    Ok(())
}

/// `_iqk_txk_setting`
pub(crate) fn iqk_txk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.follow(&IQK_TXK_2GHZ_DEFS)?;
        }
        RTW89_BAND_5G => {
            card.follow(&IQK_TXK_5GHZ_DEFS)?;
        }
        _ => {}
    }
    Ok(())
}

/// `_rxk_2g_group_sel`
pub(crate) fn rxk_2g_group_sel<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
) -> Done<L, bool> {
    let mut kfail: bool = false;
    let mut notready: bool = false;
    let mut rf_0: u32 = 0;
    for gp in 0..4 {
        card.rf_set(path, RR_MOD, RR_MOD_RGM, G_IDXRXGAIN[gp as usize])?;
        card.rf_set(path, RR_RXBB, RR_RXBB_C2, G_IDXATTC2[gp as usize])?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 0)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP_V1, gp as u32)?;
        card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
        card.wait(0xa)?;
        rf_0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, rf_0)?;
        card.bb_set(R_IQK_RXA, B_IQK_RXAGC, G_IDXRXAGC[gp as usize])?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 4)?;
        card.rf_set(path, RR_RXKPLL, RR_RXKPLL_OFF, 0x13)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 7)?;
        card.iqk.nb_rxcfir[path as usize] = card.bb_get(R_RXIQC, MASKDWORD)? | 2;
        notready = iqk_one_shot(card, phy_idx, path, 5)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        iqk_sram(card, path)?;
    }
    if kfail {
        card.bb_set(
            R_RXIQC + ((path as u32) << 8),
            MASKDWORD,
            card.iqk.nb_rxcfir[path as usize] | 2,
        )?;
        card.iqk.is_wb_txiqk[path as usize] = false;
    } else {
        card.bb_set(R_RXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
        card.iqk.is_wb_txiqk[path as usize] = true;
    }
    Ok(kfail)
}

/// `_rxk_5g_group_sel`
pub(crate) fn rxk_5g_group_sel<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
) -> Done<L, bool> {
    let mut kfail: bool = false;
    let mut notready: bool = false;
    let mut rf_0: u32 = 0;
    let mut val: u32 = 0;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0x1000)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 4)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x17)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 5)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x27)?;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0)?;
    val = card.rf_get(0, RR_RXA2, 0x20)?;
    card.rf_set(0, RR_MOD, RR_MOD_MASK, 0xc)?;
    for gp in 0..4 {
        card.rf_set(0, RR_MOD, RR_MOD_RGM, A_IDXRXGAIN[gp as usize])?;
        card.rf_set(0, RR_RXA2, RR_RXA2_ATT, A_IDXATTC2[gp as usize])?;
        card.rf_set(0, RR_RXA2, 0x20, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 0)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP_V1, gp as u32)?;
        card.rf_set(path, RR_RXKPLL, RFREG_MASK, 0x80013)?;
        card.wait(0x64)?;
        rf_0 = card.rf_get(path, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_IQK_DIF2, B_IQK_DIF2_RXPI, rf_0)?;
        card.bb_set(R_IQK_RXA, B_IQK_RXAGC, A_IDXRXAGC[gp as usize])?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 4)?;
        card.rf_set(path, RR_RXKPLL, RR_RXKPLL_OFF, 0x13)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
        notready = iqk_one_shot(card, phy_idx, path, 7)?;
        card.iqk.nb_rxcfir[path as usize] = card.bb_get(R_RXIQC, MASKDWORD)? | 2;
        notready = iqk_one_shot(card, phy_idx, path, 5)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        iqk_sram(card, path)?;
    }
    if kfail {
        card.bb_set(R_IQK_RES, B_IQK_RES_RXCFIR, 0)?;
        card.bb_set(
            R_RXIQC + ((path as u32) << 8),
            MASKDWORD,
            card.iqk.nb_rxcfir[path as usize] | 2,
        )?;
        card.iqk.is_wb_txiqk[path as usize] = false;
    } else {
        card.bb_set(R_RXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
        card.iqk.is_wb_txiqk[path as usize] = true;
    }
    card.rf_set(0, RR_RXA2, 0x20, val)?;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0x1000)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 4)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x37)?;
    card.rf_set(0, RR_LUTWA, RFREG_MASK, 5)?;
    card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0x27)?;
    card.rf_set(0, RR_LUTWE, RFREG_MASK, 0)?;
    Ok(kfail)
}

/// `_txk_2g_group_sel`
pub(crate) fn txk_2g_group_sel<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
) -> Done<L, bool> {
    let mut kfail: bool = false;
    let mut notready: bool = false;
    card.bb_set(R_CFIR_COEF, MASKDWORD, 0)?;
    for gp in 0..1 {
        card.rf_set(path, RR_TXIG, RR_TXIG_GR0, G_POWER_RANGE[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_GR1, G_TRACK_RANGE[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_TG, G_GAIN_BB[gp as usize])?;
        card.bb_set(R_KIP_IQP, MASKDWORD, G_ITQT[gp as usize])?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G2, 0)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP, gp as u32)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        notready = iqk_one_shot(card, phy_idx, path, 6)?;
        card.iqk.nb_txcfir[path as usize] = card.bb_get(R_TXIQC, MASKDWORD)? | 2;
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            MASKDWORD,
            G_ITQT[gp as usize],
        )?;
        notready = iqk_one_shot(card, phy_idx, path, 3)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.bb_set(
            R_TXIQC + ((path as u32) << 8),
            MASKDWORD,
            card.iqk.nb_txcfir[path as usize] | 2,
        )?;
        card.iqk.is_wb_txiqk[path as usize] = false;
    } else {
        card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
        card.iqk.is_wb_txiqk[path as usize] = true;
    }
    Ok(kfail)
}

/// `_txk_5g_group_sel`
pub(crate) fn txk_5g_group_sel<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
) -> Done<L, bool> {
    let mut a_idx: [u8; 2] = [2, 3];
    let mut kfail: bool = false;
    let mut notready: bool = false;
    card.bb_set(R_CFIR_COEF, MASKDWORD, 0x33332222)?;
    for gp in 0..2 {
        card.rf_set(path, RR_TXIG, RR_TXIG_GR0, A_POWER_RANGE[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_GR1, A_TRACK_RANGE[gp as usize])?;
        card.rf_set(path, RR_TXIG, RR_TXIG_TG, A_GAIN_BB[gp as usize])?;
        card.rf_set(path, RR_BIASA, RR_BIASA_A, A_ATT_SMXR[gp as usize])?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G2, 0)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_GP, a_idx[gp as usize] as u32)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x11)?;
        card.bb_set(R_KIP_IQP, MASKDWORD, A_ITQT[gp as usize])?;
        notready = iqk_one_shot(card, phy_idx, path, 6)?;
        card.iqk.nb_txcfir[path as usize] = card.bb_get(R_TXIQC, MASKDWORD)? | 2;
        card.bb_set(
            R_KIP_IQP + ((path as u32) << 8),
            MASKDWORD,
            A_ITQT[gp as usize],
        )?;
        notready = iqk_one_shot(card, phy_idx, path, 3)?;
    }
    if !notready {
        kfail = card.bb_get(R_NCTL_RPT, B_NCTL_RPT_FLG)? != 0;
    }
    if kfail {
        card.bb_set(
            R_TXIQC + ((path as u32) << 8),
            MASKDWORD,
            card.iqk.nb_txcfir[path as usize] | 2,
        )?;
        card.iqk.is_wb_txiqk[path as usize] = false;
    } else {
        card.bb_set(R_TXIQC + ((path as u32) << 8), MASKDWORD, 0x40000000)?;
        card.iqk.is_wb_txiqk[path as usize] = true;
    }
    Ok(kfail)
}

/// `_dpk_gainloss_read`
pub(crate) fn dpk_gainloss_read<L: Link>(card: &mut Card<L>) -> Done<L, u8> {
    let mut result: u8 = 0;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 6)?;
    card.bb_set(R_DPK_CFG2, B_DPK_CFG2_ST, 1)?;
    result = card.bb_get(R_RPT_COM, B_PRT_COM_GL)? as u8;
    Ok(result)
}

/// `_dpk_sync_check`
pub(crate) fn dpk_sync_check<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L, bool> {
    let mut corr_val: u8 = 0;
    let mut corr_idx: u8 = 0;
    let mut rxbb: u8 = 0;
    let mut dc_i: u16 = 0;
    let mut dc_q: u16 = 0;
    let mut rxbb_ov: u8 = 0;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0)?;
    corr_idx = card.bb_get(R_RPT_COM, B_PRT_COM_CORI)? as u8;
    corr_val = card.bb_get(R_RPT_COM, B_PRT_COM_CORV)? as u8;
    card.dpk.corr_idx[path as usize][kidx as usize] = corr_idx;
    card.dpk.corr_val[path as usize][kidx as usize] = corr_val;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 9)?;
    dc_i = card.bb_get(R_RPT_COM, B_PRT_COM_DCI)? as u16;
    dc_q = card.bb_get(R_RPT_COM, B_PRT_COM_DCQ)? as u16;
    dc_i = ((((dc_i as u32) << 20) as i32) >> 20).wrapping_abs() as u16;
    dc_q = ((((dc_q as u32) << 20) as i32) >> 20).wrapping_abs() as u16;
    card.dpk.dc_i[path as usize][kidx as usize] = dc_i;
    card.dpk.dc_q[path as usize][kidx as usize] = dc_q;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 8)?;
    rxbb = card.bb_get(R_RPT_COM, B_PRT_COM_RXBB)? as u8;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0x31)?;
    rxbb_ov = card.bb_get(R_RPT_COM, B_PRT_COM_RXOV)? as u8;
    if dc_i > 0xc8 || dc_q > 0xc8 || corr_val < 0xaa {
        return Ok(true);
    } else {
        return Ok(false);
    }
    Ok(false)
}

/// `_iqk_one_shot`
pub(crate) fn iqk_one_shot<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u8,
    ktype: u8,
) -> Done<L, bool> {
    let mut notready: bool = false;
    let mut iqk_cmd: u32 = 0;
    match ktype as u32 {
        ID_A_FLOK_COARSE => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            iqk_cmd = 0x108 | (1u32 << (4 + path as u32));
        }
        ID_G_FLOK_COARSE => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            iqk_cmd = 0x108 | (1u32 << (4 + path as u32));
        }
        ID_A_FLOK_FINE => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            iqk_cmd = 0x308 | (1u32 << (4 + path as u32));
        }
        ID_G_FLOK_FINE => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            iqk_cmd = 0x308 | (1u32 << (4 + path as u32));
        }
        ID_TXK => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 0)?;
            iqk_cmd = (8 | (1u32 << (path as u32 + 4)))
                | (((8 + card.iqk.iqk_bw[path as usize] as u32) & 0xf) << 8);
        }
        ID_RXAGC => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            iqk_cmd = (0x708 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_RXK => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            iqk_cmd = (8 | (1u32 << (path as u32 + 4)))
                | (((0xc + card.iqk.iqk_bw[path as usize] as u32) & 0xf) << 8);
        }
        ID_NBTXK => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 0)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0x11)?;
            iqk_cmd = 0x408 | (1u32 << (4 + path as u32));
        }
        ID_NBRXK => {
            card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 1)?;
            card.bb_set(R_IQK_DIF4, B_IQK_DIF4_RXT, 0x11)?;
            iqk_cmd = 0x608 | (1u32 << (4 + path as u32));
        }
        _ => {
            return Ok(false);
        }
    }
    card.bb_set(R_NCTL_CFG, MASKDWORD, iqk_cmd.wrapping_add(1))?;
    notready = iqk_check_cal(card, path)?;
    if card.iqk.iqk_sram_en && (ktype == 7 || ktype == 5 || ktype == 6) {
        iqk_sram(card, path)?;
    }
    card.bb_set(R_UPD_CLK, B_IQK_RFC_ON, 0)?;
    Ok(notready)
}

/// `_iqk_sram`
pub(crate) fn iqk_sram<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.bb_set(R_KIP_RPT1, MASKDWORD, 0x20000)?;
    card.bb_set(R_MDPK_RX_DCK, MASKDWORD, 0x80000000)?;
    card.bb_set(R_SRAM_IQRX2, MASKDWORD, 0x80)?;
    card.bb_set(R_SRAM_IQRX, MASKDWORD, 0x10000)?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 9)?;
    for i in 0..=159 {
        card.bb_set(R_SRAM_IQRX, MASKDWORD, 0x10000 + i)?;
    }
    for i in 0..=159 {
        card.bb_set(R_SRAM_IQRX, MASKDWORD, 0x10000 + i)?;
    }
    card.bb_set(R_SRAM_IQRX2, MASKDWORD, 0)?;
    card.bb_set(R_SRAM_IQRX, MASKDWORD, 0)?;
    Ok(())
}

pub(crate) static TSSI_DE_CCK_LONG: [u32; 1] = [0x5858];

pub(crate) static TSSI_DE_CCK_SHORT: [u32; 1] = [0x5860];

pub(crate) static TSSI_DE_MCS_10M: [u32; 1] = [0x5830];

pub(crate) static TSSI_DE_MCS_20M: [u32; 1] = [0x5838];

pub(crate) static TSSI_DE_MCS_40M: [u32; 1] = [0x5840];

pub(crate) static TSSI_DE_MCS_5M: [u32; 1] = [0x5828];

pub(crate) static TSSI_DE_MCS_80M: [u32; 1] = [0x5848];

pub(crate) static TSSI_DE_MCS_80M_80M: [u32; 1] = [0x5850];

pub(crate) static A_ATT_SMXR: [u32; 2] = [0, 2];

pub(crate) static A_GAIN_BB: [u32; 2] = [8, 0xd];

pub(crate) static A_IDXATTC2: [u32; 4] = [0xf, 0xf, 0xf, 0xf];

pub(crate) static A_IDXRXAGC: [u32; 4] = [4, 5, 6, 7];

pub(crate) static A_IDXRXGAIN: [u32; 4] = [0x10c, 0x112, 0x28c, 0x292];

pub(crate) static A_ITQT: [u32; 2] = [0x12, 0x12];

pub(crate) static A_POWER_RANGE: [u32; 2] = [0, 0];

pub(crate) static A_TRACK_RANGE: [u32; 2] = [7, 7];

pub(crate) static BB_GAIN_LNA: [Rtw8851bBbGain; 7] = [
    Rtw8851bBbGain {
        gain_g: [0x4678],
        gain_a: [0x45dc],
        gain_mask: 0xff0000,
    },
    Rtw8851bBbGain {
        gain_g: [0x4678],
        gain_a: [0x45dc],
        gain_mask: 0xff000000,
    },
    Rtw8851bBbGain {
        gain_g: [0x467c],
        gain_a: [0x4660],
        gain_mask: 0xff,
    },
    Rtw8851bBbGain {
        gain_g: [0x467c],
        gain_a: [0x4660],
        gain_mask: 0xff00,
    },
    Rtw8851bBbGain {
        gain_g: [0x467c],
        gain_a: [0x4660],
        gain_mask: 0xff0000,
    },
    Rtw8851bBbGain {
        gain_g: [0x467c],
        gain_a: [0x4660],
        gain_mask: 0xff000000,
    },
    Rtw8851bBbGain {
        gain_g: [0x4680],
        gain_a: [0x4664],
        gain_mask: 0xff,
    },
];

pub(crate) static BB_GAIN_TIA: [Rtw8851bBbGain; 2] = [
    Rtw8851bBbGain {
        gain_g: [0x4680],
        gain_a: [0x4664],
        gain_mask: 0xff0000,
    },
    Rtw8851bBbGain {
        gain_g: [0x4680],
        gain_a: [0x4664],
        gain_mask: 0xff000000,
    },
];

pub(crate) static DPK_KIP_REG: [u32; 8] = [
    0x813c, 0x8124, 0xc0ec, 0xc0e8, 0xc0c4, 0xc0d4, 0xc0d8, 0x12a0,
];

pub(crate) static DPK_RF_REG: [u32; 4] = [0xde, 0x8f, 5, 0x10005];

pub(crate) static G_GAIN_BB: [u32; 1] = [0x10];

pub(crate) static G_IDXATTC2: [u32; 4] = [0, 0xf, 0, 0xf];

pub(crate) static G_IDXRXAGC: [u32; 4] = [0, 1, 2, 3];

pub(crate) static G_IDXRXGAIN: [u32; 4] = [0x10e, 0x116, 0x28e, 0x296];

pub(crate) static G_ITQT: [u32; 1] = [0x12];

pub(crate) static G_POWER_RANGE: [u32; 1] = [0];

pub(crate) static G_TRACK_RANGE: [u32; 1] = [6];

pub(crate) static BACKUP_BB_REGS: [u32; 7] =
    [0xc0d4, 0xc0d8, 0xc0c4, 0xc0ec, 0xc0e8, 0x12a0, 0xc0f0];

pub(crate) static BACKUP_RF_REGS: [u32; 8] = [0xef, 0xde, 0, 0x1e, 2, 0x85, 0x90, 5];

pub(crate) static C2H_REGS: [u32; 4] = [
    R_AX_C2HREG_DATA0,
    R_AX_C2HREG_DATA1,
    R_AX_C2HREG_DATA2,
    R_AX_C2HREG_DATA3,
];

pub(crate) static CHIP_INFO: ChipInfo = ChipInfo {
    chip_id: RTL8851B,
    chip_gen: RTW89_CHIP_AX,
    mac_def: &mac::MAC_GEN_AX,
    phy_def: &phy::PHY_GEN_AX,
    fifo_size: 0x30000,
    dle_scc_rsvd_size: 0x18000,
    rsvd_ple_ofst: 0x2f800,
    qta_def: QtaDef {
        hfc_param_ini: [
            &HFC_PARAM_INI_PCIE,
            &HFC_PARAM_INI_USB,
            &HFC_PARAM_INI_USB,
            &[],
        ],
        dle_mem: [&DLE_MEM_PCIE, &DLE_MEM_USB2, &DLE_MEM_USB3, &[]],
    },
    wde_qempty_acq_grpnum: 4,
    wde_qempty_mgq_grpsel: 4,
    rf_base_addr: [0xe000, 0],
    txpwr_factor_bb: 3,
    txpwr_factor_rf: 2,
    txpwr_factor_mac: 1,
    dig_regs: &DIG_REGS,
    tssi_dbw_table: &PhyTssiDbwTable::NONE,
    support_macid_num: 0x80,
    support_noise: false,
    ul_tb_waveform_ctrl: true,
    hw_sec_hdr: false,
    rf_path_num: 1,
    tx_nss: 1,
    rx_nss: 1,
    acam_num: 0x20,
    bacam_ver: RTW89_BACAM_V0,
    addrcam_ver: 0,
    ppdu_max_usr: 4,
    sec_ctrl_efuse_size: 4,
    physical_efuse_size: 0x4c0,
    logical_efuse_size: 0x800,
    limit_efuse_size: 0x500,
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
    c2h_counter_reg: RegDef {
        addr: R_AX_UDM1 + 1,
        mask: B_AX_UDM1_HALMAC_C2H_ENQ_CNT_MASK >> 8,
    },
    c2h_regs: &C2H_REGS,
    page_regs: &PAGE_REGS,
    cfo_hw_comp: true,
    dcfo_comp: &DCFO_COMP,
    dcfo_comp_sft: 0xc,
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
    xtal_info: &XTAL_INFO,
};

pub(crate) static DACK_MANUAL_OFF_DEFS: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0xc0f8,
        mask: 0x30000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc210,
        mask: 1,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc224,
        mask: 1,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static DACK_S0_1_DEFS: [Reg5Def; 5] = [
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
        mask: 0x7000,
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
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x80000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static DACK_S0_2_DEFS: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0xc004,
        mask: 1,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x8000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12a0,
        mask: 0x7000,
        data: 7,
        ..Reg5Def::NONE
    },
];

pub(crate) static DADCK_POST_DEFS: [Reg5Def; 5] = [
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x30c,
        mask: 0x1f000000,
        data: 0xc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xc0000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static DADCK_SETUP_DEFS: [Reg5Def; 17] = [
    Reg5Def {
        flag: 1,
        addr: 0xc210,
        mask: 0x3fc000,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc224,
        mask: 0x3fc000,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0f8,
        mask: 0x30000000,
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
        mask: 0x1f000000,
        data: 0x1f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0xc0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x400000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x400000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x10000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32c,
        mask: 0x100000,
        data: 1,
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
        flag: 1,
        addr: 0xc0f4,
        mask: 4,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0f4,
        mask: 0x10,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0f4,
        mask: 0x800,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0f4,
        mask: 0x800,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0f4,
        mask: 0x300,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DCFO_COMP: RegDef = RegDef {
    addr: R_DCFO_COMP_S0_V2,
    mask: B_DCFO_COMP_S0_MSK_V2,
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
        wde_size: &mac::MAC_SIZE.wde_size6,
        ple_size: &mac::MAC_SIZE.ple_size6,
        wde_min_qt: &mac::MAC_SIZE.wde_qt6,
        wde_max_qt: &mac::MAC_SIZE.wde_qt6,
        ple_min_qt: &mac::MAC_SIZE.ple_qt18,
        ple_max_qt: &mac::MAC_SIZE.ple_qt58,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size9,
        ple_size: &mac::MAC_SIZE.ple_size8,
        wde_min_qt: &mac::MAC_SIZE.wde_qt4,
        wde_max_qt: &mac::MAC_SIZE.wde_qt4,
        ple_min_qt: &mac::MAC_SIZE.ple_qt13,
        ple_max_qt: &mac::MAC_SIZE.ple_qt13,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_WOW,
        wde_size: &mac::MAC_SIZE.wde_size6,
        ple_size: &mac::MAC_SIZE.ple_size6,
        wde_min_qt: &mac::MAC_SIZE.wde_qt6,
        wde_max_qt: &mac::MAC_SIZE.wde_qt6,
        ple_min_qt: &mac::MAC_SIZE.ple_qt18,
        ple_max_qt: &mac::MAC_SIZE.ple_qt_51b_wow,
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

pub(crate) static DLE_MEM_USB2: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size30,
        ple_size: &mac::MAC_SIZE.ple_size27,
        wde_min_qt: &mac::MAC_SIZE.wde_qt30,
        wde_max_qt: &mac::MAC_SIZE.wde_qt30,
        ple_min_qt: &mac::MAC_SIZE.ple_qt61,
        ple_max_qt: &mac::MAC_SIZE.ple_qt62,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size9,
        ple_size: &mac::MAC_SIZE.ple_size8,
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

pub(crate) static DLE_MEM_USB3: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size30,
        ple_size: &mac::MAC_SIZE.ple_size31,
        wde_min_qt: &mac::MAC_SIZE.wde_qt30,
        wde_max_qt: &mac::MAC_SIZE.wde_qt30,
        ple_min_qt: &mac::MAC_SIZE.ple_qt27,
        ple_max_qt: &mac::MAC_SIZE.ple_qt28,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size9,
        ple_size: &mac::MAC_SIZE.ple_size8,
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
        min: 5,
        max: 0x157,
        grp: 0,
    },
    HfcChCfg {
        min: 5,
        max: 0x157,
        grp: 0,
    },
    HfcChCfg {
        min: 5,
        max: 0x157,
        grp: 0,
    },
    HfcChCfg {
        min: 5,
        max: 0x157,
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
        min: 4,
        max: 0x158,
        grp: 0,
    },
    HfcChCfg {
        min: 4,
        max: 0x158,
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

pub(crate) static HFC_CHCFG_USB: [HfcChCfg; 13] = [
    HfcChCfg {
        min: 0x12,
        max: 0xd2,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0xd2,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0xd2,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0xd2,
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
        min: 0x12,
        max: 0xd2,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0xd2,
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
    ch011_prec: 9,
    h2c_prec: 0x20,
    wp_ch07_prec: 0x40,
    wp_ch811_prec: 0x18,
    ch011_full_cond: 1,
    h2c_full_cond: 1,
    wp_ch07_full_cond: 1,
    wp_ch811_full_cond: 1,
    ..HfcPrecCfg::NONE
};

pub(crate) static HFC_PUBCFG_PCIE: HfcPubCfg = HfcPubCfg {
    grp0: 0x1c0,
    grp1: 0,
    pub_max: 0x1c0,
    wp_thrd: 0,
};

pub(crate) static HFC_PUBCFG_USB: HfcPubCfg = HfcPubCfg {
    grp0: 0xd2,
    grp1: 0,
    pub_max: 0xd2,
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
    ptcl_imr_clr: B_AX_PTCL_IMR_CLR_ALL,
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

pub(crate) static IQK_AFEBB_RESTORE_DEFS: [Reg5Def; 10] = [
    Reg5Def {
        flag: 1,
        addr: 0x12b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: MASKDWORD,
        data: 0,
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
        addr: 0x20fc,
        mask: 0x10000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x1000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x10005,
        mask: 1,
        data: 1,
    },
];

pub(crate) static IQK_MACBB_BH_DEFS: [Reg5Def; 23] = [
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: 0x60000000,
        data: 2,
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
        flag: 4,
        data: 2,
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
        data: 0xa,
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
        flag: 4,
        data: 2,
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
        data: 2,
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
        flag: 4,
        data: 0xa,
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
        flag: 4,
        data: 2,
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
        data: 0xa,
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
        flag: 4,
        data: 2,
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
        data: 2,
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
        flag: 4,
        data: 0xa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x100000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static IQK_MACBB_DEFS: [Reg5Def; 8] = [
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x10005,
        mask: 1,
        data: 0,
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x10000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x100000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x1000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x10000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: MASKDWORD,
        data: 0xf801fffd,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: 0x80000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static IQK_RXCLK_80_DEFS: [Reg5Def; 8] = [
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: 0x60000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0ec,
        mask: 0x6000,
        data: 0,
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
        data: 0xf,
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
        data: 0x1101,
        ..Reg5Def::NONE
    },
];

pub(crate) static IQK_RXCLK_OTHERS_DEFS: [Reg5Def; 8] = [
    Reg5Def {
        flag: 1,
        addr: 0x5670,
        mask: 0x60000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc0ec,
        mask: 0x6000,
        data: 2,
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
        data: 0xf,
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
        data: 0x1101,
        ..Reg5Def::NONE
    },
];

pub(crate) static IQK_TXK_2GHZ_DEFS: [Reg5Def; 10] = [
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x51,
        mask: 0x80000,
        data: 0,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x51,
        mask: 0x800,
        data: 0,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x52,
        mask: 0x800,
        data: 0,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x55,
        mask: 0x1f,
        data: 4,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0xef,
        mask: 4,
        data: 1,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0,
        mask: 0xffff0,
        data: 0x403e,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x11,
        mask: 3,
        data: 0,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x11,
        mask: 0x70,
        data: 6,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x11,
        mask: 0x1f000,
        data: 0x10,
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static IQK_TXK_5GHZ_DEFS: [Reg5Def; 8] = [
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x60,
        mask: 7,
        data: 0,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x55,
        mask: 0x1f,
        data: 4,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0xef,
        mask: 4,
        data: 1,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0,
        mask: 0xffff0,
        data: 0x403e,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x11,
        mask: 3,
        data: 0,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x11,
        mask: 0x70,
        data: 7,
    },
    Reg5Def {
        flag: 0,
        path: 0,
        addr: 0x11,
        mask: 0x1f000,
        data: 7,
    },
    Reg5Def {
        flag: 4,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static NBI_REG_DEF: NbiRegDef = NbiRegDef {
    notch1_idx: RegDef {
        addr: 0x46e4,
        mask: 0xff,
    },
    notch1_frac_idx: RegDef {
        addr: 0x46e4,
        mask: 0xc00,
    },
    notch1_en: RegDef {
        addr: 0x46e4,
        mask: 0x1000,
    },
    notch2_idx: RegDef {
        addr: 0x47a4,
        mask: 0xff,
    },
    notch2_frac_idx: RegDef {
        addr: 0x47a4,
        mask: 0xc00,
    },
    notch2_en: RegDef {
        addr: 0x47a4,
        mask: 0x1000,
    },
};

pub(crate) static NCTL_POST_DEFS: [Reg5Def; 17] = [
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
        flag: 1,
        addr: 0x12b8,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2008,
        mask: 0x1ffffff,
        data: 0xfffff,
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
        addr: 0x730,
        mask: 0x3800,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x2730,
        mask: 0x3800,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc7c,
        mask: 0xe00000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c0,
        mask: 0x1ffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c0,
        mask: 0x1ffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58fc,
        mask: 0x3f000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78fc,
        mask: 0x3f000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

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

pub(crate) static SCO_BARKER_THRESHOLD: [u32; 14] = [
    0x1cfea, 0x1d0e1, 0x1d1d7, 0x1d2cd, 0x1d3c3, 0x1d4b9, 0x1d5b0, 0x1d6a6, 0x1d79c, 0x1d892,
    0x1d988, 0x1da7f, 0x1db75, 0x1ddc4,
];

pub(crate) static SCO_CCK_THRESHOLD: [u32; 14] = [
    0x27de3, 0x27f35, 0x28088, 0x281da, 0x2832d, 0x2847f, 0x285d2, 0x28724, 0x28877, 0x289c9,
    0x28b1c, 0x28c6e, 0x28dc1, 0x290ed,
];

pub(crate) static TSSI_ALIGN_A_2G_DEFS: [Reg5Def; 13] = [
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
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x3fffff,
        data: 0x2d2400,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5630,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3ff00000,
        data: 0x3fa,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0x3ff,
        data: 0x2e,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xffc00,
        data: 0x9c,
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
        data: 0x3fb00000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0x3ff,
        data: 0x2f,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xffc00,
        data: 0x9c,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ALIGN_A_5G_DEFS: [Reg5Def; 12] = [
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
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5604,
        mask: 0x3fffff,
        data: 0x3b2d24,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5630,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0xffc00,
        data: 0x3cb,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3ff00000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0x3ff,
        data: 0x73,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xffc00,
        data: 0xd4,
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

pub(crate) static TSSI_DAC_GAIN_DEFS_A: [Reg5Def; 50] = [
    Reg5Def {
        flag: 1,
        addr: 0x58b0,
        mask: 0xfff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a00,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a04,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a08,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a0c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a10,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a14,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a18,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a1c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a20,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a24,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a28,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a2c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a30,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a34,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a38,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a3c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a40,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a44,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a48,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a4c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a50,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a54,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a58,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a5c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a60,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a64,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a68,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a6c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a70,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a74,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a78,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a7c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a80,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a84,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a88,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a8c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a90,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a94,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a98,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5a9c,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aa0,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aa4,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aa8,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5aac,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ab0,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ab4,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ab8,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5abc,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5ac0,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DCK_DEFS_A: [Reg5Def; 8] = [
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
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x620,
        mask: 0x3f00,
        data: 0x17,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5814,
        mask: 0x3c0000,
        data: 7,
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

pub(crate) static TSSI_INIT_TXPWR_DEFS_A: [Reg5Def; 43] = [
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
        data: 0x26d000,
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
        mask: 0xffffff,
        data: 0x2c18e8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x7000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0xf0000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x581c,
        mask: 0x3fffffff,
        data: 0x3dc80280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5820,
        mask: 0xffffffff,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58e8,
        mask: 0x3f,
        data: 4,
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
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x589c,
        mask: MASKDWORD,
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
        mask: MASKDWORD,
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
        mask: MASKDWORD,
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
        data: 0x800,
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
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_INIT_TXPWR_HE_TB_DEFS_A: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x58a0,
        mask: MASKDWORD,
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

pub(crate) static TSSI_MV_AVG_DEFS_A: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x3800,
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
        data: 1,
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

pub(crate) static TSSI_SLOPE_A_DEFS_2G: [Reg5Def; 12] = [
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
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5610,
        mask: 0x7ffffff,
        data: 0x200e08,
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
        data: 7,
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
        data: 0x8080808,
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
        data: 0x341a08,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5610,
        mask: 0x7ffffff,
        data: 0x201417,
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
        data: 0xe0e0808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5624,
        mask: 0xffffffff,
        data: 0x8080d18,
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

pub(crate) static TSSI_SLOPE_DEFS_A: [Reg5Def; 47] = [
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
        data: 0xf,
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
        addr: 0x5838,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5858,
        mask: 0x3ff000,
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
        addr: 0x5828,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5830,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5840,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5848,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5850,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5860,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x5814,
        mask: 0x20000000,
        data: 0,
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
        addr: 0x5814,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_DEFS: [Reg5Def; 16] = [
    Reg5Def {
        flag: 1,
        addr: 0x12bc,
        mask: 0xffff0,
        data: 0xb5b5,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x32bc,
        mask: 0xffff0,
        data: 0xb5b5,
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
        mask: 0xffff,
        data: 0x1f19,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x308,
        mask: 0xff000000,
        data: 0x1c,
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
        data: 0x20012041,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x324,
        mask: 0xffff0000,
        data: 0x2001,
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
        mask: 0x10000000,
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

pub(crate) static XTAL_INFO: XtalInfo = XtalInfo {
    xcap_reg: R_AX_XTAL_ON_CTRL3,
    sc_xo_mask: B_AX_XTAL_SC_XO_A_BLOCK_MASK,
    sc_xi_mask: B_AX_XTAL_SC_XI_A_BLOCK_MASK,
};
