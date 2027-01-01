// Made from `rtw8852c_rfk.c`, `rtw8852c_rfk_table.c`, `rtw8852c_table.c`, `rtw8852c.c`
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
const CARRIER_SPACING_312_5: u32 = 0x4c4b4;
const CARRIER_SPACING_78_125: u32 = 0x1312d;
const DAC_160M: u32 = 3;
const DAC_960M: u32 = 7;
const DPK_AGC_STEP_GAIN_LOSS_IDX: u32 = 1;
const DPK_AGC_STEP_GL_GT_CRITERION: u32 = 2;
const DPK_AGC_STEP_GL_LT_CRITERION: u32 = 3;
const DPK_AGC_STEP_SET_TX_GAIN: u32 = 4;
const DPK_AGC_STEP_SYNC_DGAIN: u32 = 0;
const DPK_PAS_GT: u32 = 1;
const DPK_PAS_LT: u32 = 2;
const DPK_PAS_NOR: u32 = 0;
const D_GAIN_LOSS: u32 = 0x2c;
const D_GAIN_NORM: u32 = 0x2f;
const D_KIP_PRESET: u32 = 0x28;
const D_KIP_RESTORE: u32 = 0x31;
const D_MDPK_IDL: u32 = 0x2d;
const D_RXAGC: u32 = 0x2a;
const D_SYNC: u32 = 0x2b;
const D_TXAGC: u32 = 0x29;
const ID_A_FLOK_COARSE: u32 = 2;
const ID_A_FLOK_FINE: u32 = 4;
const ID_FLOK_VBUFFER: u32 = 5;
const ID_G_FLOK_COARSE: u32 = 1;
const ID_G_FLOK_FINE: u32 = 3;
const ID_NBRXK: u32 = 0xa;
const ID_NBTXK: u32 = 9;
const ID_RXAGC: u32 = 7;
const ID_RXK: u32 = 8;
const ID_TXAGC: u32 = 0;
const ID_TXK: u32 = 6;
const LBK_RXIQK: u32 = 6;
const LNAON_RFM: u32 = 2;
const MAX_TONE_NUM: u32 = 0x800;
const PAPE_RFM: u32 = 0;
const RF_DPK: u32 = 5;
const RF_RX: u32 = 3;
const RTW8852C_IQK_VER: u32 = 0x2a;
const RTW8852C_NCTL_VER: u32 = 0xd;
const RX_TONE_IDX: u32 = 0x250025;
const TRSW_RFM: u32 = 1;
const TSSI_EXTRA_GROUP_BIT: u32 = 0x80000000;
const _DPK_PARA_THER: u32 = 0xfc000000;
const _DPK_PARA_TXAGC: u32 = 0xfc00;
const _TSSI_DE_MASK: u32 = 0x3ff000;
const __DFIR_CFG_MASK: u32 = 0xffffff;
const __THM_MASK_SIGN: u32 = 1;
const __THM_MASK_VAL8: u32 = 0x10;

/// `rtw8852c_pwr_on_func`
pub(crate) fn pwr_on_func<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    val32 = card.get(R_AX_SYS_STATUS1, B_AX_PAD_HCI_SEL_V2_MASK)?;
    if val32 == MAC_AX_HCI_SEL_PCIE_USB || card.hci.kind == RTW89_HCI_TYPE_USB {
        card.on(R_AX_LDO_AON_CTRL0, B_AX_PD_REGU_L)?;
    }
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
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.off(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_CALIB_EN_V1)?;
    }
    card.off(R_AX_SYS_ISO_CTRL_EXTEND, B_AX_CMAC1_FEN)?;
    card.on(R_AX_SYS_ISO_CTRL_EXTEND, B_AX_R_SYM_ISO_CMAC12PP)?;
    card.off(
        R_AX_AFE_CTRL1,
        (((B_AX_R_SYM_WLCMAC1_P4_PC_EN | B_AX_R_SYM_WLCMAC1_P3_PC_EN)
            | B_AX_R_SYM_WLCMAC1_P2_PC_EN)
            | B_AX_R_SYM_WLCMAC1_P1_PC_EN)
            | B_AX_R_SYM_WLCMAC1_PC_EN,
    )?;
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
    ret = card.side_set(0x24, 0x10, 0x70)?;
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
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.on(
            R_AX_GPIO0_15_EECS_EESK_LED1_PULL_LOW_EN,
            (B_AX_EECS_PULL_LOW_EN | B_AX_EESK_PULL_LOW_EN) | B_AX_LED1_PULL_LOW_EN,
        )?;
    }
    card.on(
        R_AX_DMAC_FUNC_EN,
        (((((((((((((((B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) | B_AX_MPDU_PROC_EN)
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
            | B_AX_MAC_UN_EN)
            | B_AX_H_AXIDMA_EN,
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
        R_AX_LED1_FUNC_SEL,
        B_AX_PINMUX_EESK_FUNC_SEL_V1_MASK,
        PINMUX_EESK_FUNC_SEL_BT_LOG,
    )?;
    Ok(0)
}

/// `rtw8852c_pwr_off_func`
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
    card.off(
        R_AX_SYS_ISO_CTRL_EXTEND,
        B_AX_R_SYM_FEN_WLBBGLB_1 | B_AX_R_SYM_FEN_WLBBFUN_1,
    )?;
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
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.write(R_AX_WLLPS_CTRL, SW_LPS_OPTION)?;
    } else if card.hci.kind == RTW89_HCI_TYPE_USB {
        card.off(R_AX_SYS_PW_CTRL, B_AX_SOP_EDSWR)?;
    }
    card.off(R_AX_SYS_PW_CTRL, B_AX_XTAL_OFF_A_DIE)?;
    card.on(R_AX_SYS_SWR_CTRL1, B_AX_SYM_CTRL_SPS_PWMFREQ)?;
    card.set(R_AX_SPS_DIG_ON_CTRL0, B_AX_REG_ZCDC_H_MASK, 3)?;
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

/// `rtw8852c_bb_reset`
pub(crate) fn bb_reset<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    bb_reset_all(card, phy_idx)?;
    Ok(())
}

/// `rtw8852c_bb_sethw`
pub(crate) fn bb_sethw<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_on(R_DBCC_80P80_SEL_EVM_RPT, B_DBCC_80P80_SEL_EVM_RPT_EN)?;
    card.bb_on(R_DBCC_80P80_SEL_EVM_RPT2, B_DBCC_80P80_SEL_EVM_RPT2_EN)?;
    bb_macid_ctrl_init(card, RTW89_PHY_0)?;
    bb_gpio_init(card)?;
    card.efuse_gain.offset_base[0] = card.bb_get(R_RPL_BIAS_COMP, B_RPL_BIAS_COMP_MASK)? as i8;
    card.efuse_gain.offset_base[1] = card.bb_get(R_RPL_BIAS_COMP1, B_RPL_BIAS_COMP1_MASK)? as i8;
    Ok(())
}

/// `rtw8852c_set_channel`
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

/// `rtw8852c_set_channel_help`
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
        tssi_cont_en_phyidx(card, false, phy_idx as u8, chan)?;
        adc_en(card, false)?;
        card.wait(0x28)?;
        bb_reset_en(card, chan.band_type, phy_idx, false)?;
    } else {
        mac::mac_cfg_ppdu_status(card, mac_idx as u8, true)?;
        adc_en(card, true)?;
        dfs_en(card, true)?;
        tssi_cont_en_phyidx(card, true, phy_idx as u8, chan)?;
        bb_reset_en(card, chan.band_type, phy_idx, true)?;
        card.go_on_sending(mac_idx as u8, p.tx_en)?;
    }
    Ok(())
}

/// `rtw8852c_rfk_init`
pub(crate) fn rfk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    lck_init(card)?;
    whole_dpk_init(card)?;
    whole_rck(card)?;
    whole_dack(card, RTW89_CHANCTX_0)?;
    whole_rx_dck(card, RTW89_PHY_0, false)?;
    Ok(())
}

/// `rtw8852c_rfk_channel`
pub(crate) fn rfk_channel<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chanctx_idx: u32 = card.link.chanctx_idx;
    let phy_idx: u32 = card.link.phy_idx as u32;
    whole_rx_dck(card, phy_idx, false)?;
    whole_iqk(card, phy_idx, chanctx_idx)?;
    tssi(card, phy_idx, chanctx_idx)?;
    whole_dpk(card, phy_idx, chanctx_idx)?;
    card.order_channel()?;
    Ok(())
}

/// `rtw8852c_rfk_band_changed`
pub(crate) fn rfk_band_changed<L: Link>(card: &mut Card<L>, phy_idx: u32, chan: &Chan) -> Done<L> {
    tssi_scan(card, phy_idx, chan)?;
    Ok(())
}

/// `rtw8852c_rfk_scan`
pub(crate) fn rfk_scan<L: Link>(card: &mut Card<L>, start: bool) -> Done<L> {
    {
        let v66 = card.link.phy_idx as u32;
        wifi_scan_notify(card, start, v66)?
    };
    Ok(())
}

/// `rtw8852c_rfk_track`
pub(crate) fn rfk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    whole_dpk_track(card)?;
    lck_track(card)?;
    rx_dck_track(card)?;
    Ok(())
}

/// `rtw8852c_power_trim`
pub(crate) fn power_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    thermal_trim(card)?;
    pa_bias_trim(card)?;
    Ok(())
}

/// `rtw8852c_set_txpwr`
pub(crate) fn set_txpwr<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    card.power_by_rate()?;
    card.power_offsets()?;
    set_tx_shape(card, chan, phy_idx)?;
    card.power_limits()?;
    card.power_limits_by_part()?;
    set_txpwr_diff(card, chan, phy_idx)?;
    set_txpwr_sar_diff(card, chan, phy_idx)?;
    Ok(())
}

/// `rtw8852c_set_txpwr_ctrl`
pub(crate) fn set_txpwr_ctrl<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    set_txpwr_ref(card, phy_idx, 0)?;
    Ok(())
}

/// `rtw8852c_init_txpwr_unit`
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
    init_tssi_ctrl(card, phy_idx)?;
    Ok(0)
}

/// `rtw8852c_get_thermal`
pub(crate) fn get_thermal<L: Link>(card: &mut Card<L>, rf_path: u32) -> Done<L, u8> {
    let mut comp: i8 = 0;
    let mut val: u8 = 0;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 0)?;
    card.rf_set(rf_path as u8, RR_TM, RR_TM_TRI, 1)?;
    card.wait(0xc8)?;
    val = card.rf_get(rf_path as u8, RR_TM, RR_TM_VAL)? as u8;
    if card.pwr_trim.pg_thermal_trim {
        let trim: u8 = card.pwr_trim.thermal_trim[rf_path as usize];
        if (trim as u32 & __THM_MASK_VAL8) != 0 {
            comp = (8
                * (if (trim as u32 & __THM_MASK_SIGN) != 0 {
                    -1
                } else {
                    1
                })) as i8;
        }
    }
    Ok((val as i32 + comp as i32) as u8)
}

/// `rtw8852c_bb_cfg_txrx_path`
pub(crate) fn bb_cfg_txrx_path<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut nrx_path: u8 = 4;
    let mut rx_nss: u8 = card.hal.rx_nss;
    if card.hal.antenna_rx == RF_A {
        nrx_path = 0;
    } else if card.hal.antenna_rx == RF_B {
        nrx_path = 1;
    }
    if nrx_path != 4 {
        rx_nss = 1;
    }
    bb_cfg_rx_path(card, nrx_path)?;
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
    Ok(())
}

/// `rtw8852c_mac_enable_bb_rf`
pub(crate) fn mac_enable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    card.on8(R_AX_SYS_FUNC_EN, 3)?;
    card.on(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.on(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.set(R_AX_AFE_OFF_CTRL1, B_AX_S0_LDO_VSEL_F_MASK, 1)?;
    card.set(R_AX_AFE_OFF_CTRL1, B_AX_S1_LDO_VSEL_F_MASK, 1)?;
    ret = card.side_set(0, 7, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x90, 0x6c, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x80, 0xc7, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x81, 0xc7, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(3, 0xd, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `rtw8852c_mac_disable_bb_rf`
pub(crate) fn mac_disable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    card.off(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG)?;
    card.off8(R_AX_SYS_FUNC_EN, 3)?;
    Ok(0)
}

/// `rtw8852c_btc_init_cfg`
pub(crate) fn btc_init_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let mut coex_params: MacAxCoex = MacAxCoex {
        pta_mode: 0,
        direction: 0,
    };
    mac::mac_coex_init_v1(card, &coex_params)?;
    btc_set_wl_pri(card, 1, true)?;
    btc_set_wl_pri(card, 2, true)?;
    card.rf_set(0, RR_WLSEL, RFREG_MASK, 0)?;
    card.rf_set(1, RR_WLSEL, RFREG_MASK, 0)?;
    if card.btc.ant_type == 0 {
        set_trx_mask(card, 0, 0, 0x5ff)?;
        set_trx_mask(card, 1, 0, 0x5ff)?;
        set_trx_mask(card, 0, 2, 0x5ff)?;
    } else {
        set_trx_mask(card, 0, 0, 0x5df)?;
        set_trx_mask(card, 1, 0, 0x5df)?;
    }
    card.write(R_AX_BT_BREAK_TABLE, BTC_BREAK_PARAM)?;
    card.on(R_AX_BT_CNT_CFG, B_AX_BT_CNT_EN | B_AX_BT_CNT_RST_V1)?;
    Ok(())
}

/// `rtw8852c_btc_set_rfe`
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

/// `rtw8852c_ctrl_btg_bt_rx`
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
        card.bb_set(R_CHBW_MOD, B_BT_SHARE, 1)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_BT_SEG0, 2)?;
        card.bb_set(R_BT_DYN_DC_EST_EN, B_BT_DYN_DC_EST_EN_MSK, 1)?;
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
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P1, 0xf)?;
        card.bb_set(R_PMAC_GNT, B_PMAC_GNT_P2, 4)?;
        card.bb_set(R_CHBW_MOD, B_BT_SHARE, 0)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_BT_SEG0, 0)?;
        card.bb_set(R_BT_DYN_DC_EST_EN, B_BT_DYN_DC_EST_EN_MSK, 0)?;
        card.bb_set(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0)?;
    }
    Ok(())
}

/// `rtw8852c_bb_reset_all`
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

/// `rtw8852c_bb_gpio_init`
pub(crate) fn bb_gpio_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut cr_bases: [u32; 2] = [0x5800, 0x7800];
    let mut addr: u32 = 0;
    for i in 0..2 {
        addr = cr_bases[i as usize];
        card.bb_on(addr | 0x68, B_P0_TRSW_A)?;
        card.bb_off(addr | 0x68, B_P0_TRSW_X)?;
        card.bb_off(addr | 0x68, B_P0_TRSW_SO_A2)?;
        card.bb_write(addr | 0x80, 0x77777777)?;
        card.bb_write(addr | 0x84, 0x77777777)?;
    }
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
    bb_gpio_trsw(card, RF_PATH_B, 0, 0, 0, 0, 1)?;
    bb_gpio_trsw(card, RF_PATH_B, 0, 0, 1, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_B, 0, 1, 0, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_B, 0, 1, 1, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_B, 1, 0, 0, 0, 1)?;
    bb_gpio_trsw(card, RF_PATH_B, 1, 0, 1, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_B, 1, 1, 0, 1, 0)?;
    bb_gpio_trsw(card, RF_PATH_B, 1, 1, 1, 1, 0)?;
    bb_gpio_rfm(card, RF_PATH_A, PAPE_RFM, 0, 0, 0, 0)?;
    bb_gpio_rfm(card, RF_PATH_A, TRSW_RFM, 0, 0, 0, 4)?;
    bb_gpio_rfm(card, RF_PATH_A, LNAON_RFM, 0, 0, 0, 8)?;
    bb_gpio_rfm(card, RF_PATH_B, PAPE_RFM, 0, 0, 0, 0)?;
    bb_gpio_rfm(card, RF_PATH_B, TRSW_RFM, 0, 0, 0, 4)?;
    bb_gpio_rfm(card, RF_PATH_B, LNAON_RFM, 0, 0, 0, 8)?;
    Ok(())
}

/// `rtw8852c_bb_macid_ctrl_init`
pub(crate) fn bb_macid_ctrl_init<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    addr = R_AX_PWR_MACID_LMT_TABLE0;
    while addr <= R_AX_PWR_MACID_LMT_TABLE127 {
        card.power_write(phy_idx as u8, addr, 0)?;
        addr = addr.wrapping_add(4);
    }
    Ok(())
}

/// `rtw8852c_set_channel_bb`
pub(crate) fn set_channel_bb<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut ru_alloc_msk: [u32; 2] = [
        B_P80_AT_HIGH_FREQ_RU_ALLOC_PHY0,
        B_P80_AT_HIGH_FREQ_RU_ALLOC_PHY1,
    ];
    let cck_en: bool = chan.band_type == RTW89_BAND_2G;
    let pri_ch_idx: u8 = chan.pri_ch_idx as u8;
    let mut mask: u32 = 0;
    let mut reg: u32 = 0;
    let mut ntx_path: u8 = 0;
    if chan.band_type == RTW89_BAND_2G {
        ctrl_sco_cck(card, chan.channel, chan.primary_channel, chan.band_width)?;
    }
    whole_ctrl_ch(card, chan, phy_idx)?;
    whole_ctrl_bw(card, pri_ch_idx, chan.band_width as u8, phy_idx)?;
    if cck_en {
        card.bb_set(R_UPD_CLK_ADC, B_ENABLE_CCK, 1)?;
        card.bb_set(R_RXCCA_V1, B_RXCCA_DIS_V1, 0)?;
        card.bb_set(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 0)?;
    } else {
        card.bb_set(R_UPD_CLK_ADC, B_ENABLE_CCK, 0)?;
        card.bb_set(R_RXCCA_V1, B_RXCCA_DIS_V1, 1)?;
        card.bb_set(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 1)?;
    }
    spur_elimination(card, chan, pri_ch_idx, phy_idx)?;
    ctrl_btg_bt_rx(card, chan.band_type == RTW89_BAND_2G, RTW89_PHY_0)?;
    mask_5m(card, chan, phy_idx)?;
    if chan.band_width == RTW89_CHANNEL_WIDTH_160 && card.hal.cv != 0 {
        card.bb_set(R_P80_AT_HIGH_FREQ, B_P80_AT_HIGH_FREQ, 0)?;
        reg = R_P80_AT_HIGH_FREQ_BB_WRP;
        if chan.primary_channel > chan.channel {
            card.bb_set(
                R_P80_AT_HIGH_FREQ_RU_ALLOC,
                ru_alloc_msk[phy_idx as usize],
                1,
            )?;
            card.set(reg, B_P80_AT_HIGH_FREQ_BB_WRP, 1)?;
        } else {
            card.bb_set(
                R_P80_AT_HIGH_FREQ_RU_ALLOC,
                ru_alloc_msk[phy_idx as usize],
                0,
            )?;
            card.set(reg, B_P80_AT_HIGH_FREQ_BB_WRP, 0)?;
        }
    }
    if chan.band_type == RTW89_BAND_6G && chan.band_width == RTW89_CHANNEL_WIDTH_160 {
        card.bb_set(R_CDD_EVM_CHK_EN, B_CDD_EVM_CHK_EN, 0)?;
    } else {
        card.bb_set(R_CDD_EVM_CHK_EN, B_CDD_EVM_CHK_EN, 1)?;
    }
    mask = B_P0_TXPW_RSTB_TSSI | B_P0_TXPW_RSTB_MANON;
    card.bb_set(R_P0_TXPW_RSTB, mask, 1)?;
    card.bb_set(R_P0_TXPW_RSTB, mask, 3)?;
    mask = B_P1_TXPW_RSTB_TSSI | B_P1_TXPW_RSTB_MANON;
    card.bb_set(R_P1_TXPW_RSTB, mask, 1)?;
    card.bb_set(R_P1_TXPW_RSTB, mask, 3)?;
    if chan.band_type == RTW89_BAND_6G {
        card.bb_on(R_MUIC, B_MUIC_EN)?;
    } else {
        card.bb_off(R_MUIC, B_MUIC_EN)?;
    }
    if card.hal.antenna_tx != 0 {
        ntx_path = card.hal.antenna_tx as u8;
    } else {
        ntx_path = (if chan.band_type == RTW89_BAND_6G {
            RF_B
        } else {
            RF_AB
        }) as u8;
    }
    ctrl_tx_path_tmac(card, ntx_path, phy_idx)?;
    bb_reset_all(card, phy_idx)?;
    Ok(())
}

/// `rtw8852c_set_channel_mac`
pub(crate) fn set_channel_mac<L: Link>(card: &mut Card<L>, chan: &Chan, mac_idx: u8) -> Done<L> {
    let rf_mod: u32 = R_AX_WMAC_RFMOD;
    let sub_carr: u32 = R_AX_TX_SUB_CARRIER_VALUE;
    let chk_rate: u32 = R_AX_TXRATE_CHK;
    let mut txsc20: u8 = 0;
    let mut txsc40: u8 = 0;
    let mut txsc80: u8 = 0;
    let mut rf_mod_val: u8 = 0;
    let mut chk_rate_mask: u8 = 0;
    let mut txsc: u32 = 0;
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_160 => {
            txsc80 = phy::phy_get_txsc(card, chan, RTW89_CHANNEL_WIDTH_80)?;
            txsc40 = phy::phy_get_txsc(card, chan, RTW89_CHANNEL_WIDTH_40)?;
            txsc20 = phy::phy_get_txsc(card, chan, RTW89_CHANNEL_WIDTH_20)?;
        }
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
        RTW89_CHANNEL_WIDTH_160 => {
            rf_mod_val = 3;
            txsc = ((txsc20 as u32 & B_AX_TXSC_20M_MASK)
                | (((txsc40 as u32) << 4) & B_AX_TXSC_40M_MASK))
                | (((txsc80 as u32) << 8) & B_AX_TXSC_80M_MASK);
        }
        RTW89_CHANNEL_WIDTH_80 => {
            rf_mod_val = 2;
            txsc = (txsc20 as u32 & B_AX_TXSC_20M_MASK)
                | (((txsc40 as u32) << 4) & B_AX_TXSC_40M_MASK);
        }
        RTW89_CHANNEL_WIDTH_40 => {
            rf_mod_val = 1;
            txsc = txsc20 as u32 & B_AX_TXSC_20M_MASK;
        }
        _ => {
            rf_mod_val = 0;
            txsc = 0;
        }
    }
    card.set8(rf_mod, B_AX_WMAC_RFMOD_MASK, rf_mod_val)?;
    card.write(sub_carr, txsc)?;
    match chan.band_type {
        RTW89_BAND_2G => {
            chk_rate_mask = 0x10;
        }
        RTW89_BAND_5G | RTW89_BAND_6G => {
            chk_rate_mask = 3;
        }
        _ => {
            return Ok(());
        }
    }
    card.off8(chk_rate, 0x13)?;
    card.on8(chk_rate, chk_rate_mask)?;
    Ok(())
}

/// `rtw8852c_set_channel_rf`
pub(crate) fn set_channel_rf<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    ctrl_bw_ch(card, phy_idx, chan.channel, chan.band_type, chan.band_width)?;
    Ok(())
}

/// `rtw8852c_adc_en`
pub(crate) fn adc_en<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RST, 0xf)?;
    }
    Ok(())
}

/// `rtw8852c_bb_reset_en`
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
            card.bb_set(R_RXCCA_V1, B_RXCCA_DIS_V1, 0)?;
        }
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 0)?;
    } else {
        card.bb_set(R_RXCCA_V1, B_RXCCA_DIS_V1, 1)?;
        card.bb_set(R_PD_CTRL, B_PD_HIT_DIS, 1)?;
        card.bb_set(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 7)?;
        card.bb_set(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 7)?;
        card.wait(1)?;
        card.bb_set(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0)?;
    }
    Ok(())
}

/// `rtw8852c_dfs_en`
pub(crate) fn dfs_en<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    if en {
        card.bb_set(R_UPD_P0, B_UPD_P0_EN, 1)?;
    } else {
        card.bb_set(R_UPD_P0, B_UPD_P0_EN, 0)?;
    }
    Ok(())
}

/// `rtw8852c_tssi_cont_en_phyidx`
pub(crate) fn tssi_cont_en_phyidx<L: Link>(
    card: &mut Card<L>,
    en: bool,
    phy_idx: u8,
    chan: &Chan,
) -> Done<L> {
    tssi_cont_en(card, en, RF_PATH_A, chan)?;
    tssi_cont_en(card, en, RF_PATH_B, chan)?;
    Ok(())
}

/// `rtw8852c_dack`
pub(crate) fn whole_dack<L: Link>(card: &mut Card<L>, chanctx_idx: u32) -> Done<L> {
    let phy_map: u8 = 0;
    dac_cal(card, false, chanctx_idx)?;
    Ok(())
}

/// `rtw8852c_dpk_init`
pub(crate) fn whole_dpk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.dpk.is_dpk_enable = true;
    card.dpk.is_dpk_reload_en = false;
    Ok(())
}

/// `rtw8852c_lck_init`
pub(crate) fn lck_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    lck_keep_thermal(card)?;
    Ok(())
}

/// `rtw8852c_rck`
pub(crate) fn whole_rck<L: Link>(card: &mut Card<L>) -> Done<L> {
    for path in 0..2 {
        rck(card, path as u32)?;
    }
    Ok(())
}

/// `rtw8852c_rx_dck`
pub(crate) fn whole_rx_dck<L: Link>(card: &mut Card<L>, phy: u32, is_afe: bool) -> Done<L> {
    rx_dck(card, phy, is_afe, 1)?;
    Ok(())
}

/// `rtw8852c_dpk`
pub(crate) fn whole_dpk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let mut tx_en: u32 = 0;
    let phy_map: u8 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v67 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v67)?
    };
    dpk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852c_iqk`
pub(crate) fn whole_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, chanctx_idx: u32) -> Done<L> {
    let mut tx_en: u32 = 0;
    let phy_map: u8 = 0;
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    {
        let v68 = which_path(card, phy_idx)?;
        wait_rx_mode(card, v68)?
    };
    iqk_init(card)?;
    iqk(card, phy_idx, false, chanctx_idx)?;
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852c_tssi`
pub(crate) fn tssi<L: Link>(card: &mut Card<L>, phy: u32, chanctx_idx: u32) -> Done<L> {
    let chan = card.channel;
    let mut path: u32 = RF_PATH_A;
    let mut path_max: u32 = RF_PATH_NUM_8852C;
    tssi_disable(card, phy)?;
    for i in path..path_max {
        tssi_set_sys(card, phy, i, &chan)?;
        tssi_ini_txpwr_ctrl_bb(card, phy, i)?;
        tssi_ini_txpwr_ctrl_bb_he_tb(card, phy, i)?;
        tssi_set_dck(card, phy, i, &chan)?;
        tssi_set_bbgain_split(card, phy, i)?;
        tssi_set_tmeter(card, phy, i, &chan)?;
        tssi_slope_cal_org(card, phy, i, &chan)?;
        tssi_set_aligk_default(card, phy, i, &chan)?;
        tssi_set_slope(card, phy, i)?;
        tssi_run_slope(card, phy, i)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, &chan)?;
    Ok(())
}

/// `rtw8852c_tssi_scan`
pub(crate) fn tssi_scan<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let mut path: u32 = RF_PATH_A;
    let mut path_max: u32 = RF_PATH_NUM_8852C;
    if !card.is_tssi_mode[0] {
        return Ok(());
    }
    if !card.is_tssi_mode[1] {
        return Ok(());
    }
    tssi_disable(card, phy)?;
    for i in path..path_max {
        tssi_set_sys(card, phy, i, chan)?;
        tssi_set_dck(card, phy, i, chan)?;
        tssi_set_tmeter(card, phy, i, chan)?;
        tssi_slope_cal_org(card, phy, i, chan)?;
        tssi_set_aligk_default(card, phy, i, chan)?;
    }
    tssi_enable(card, phy)?;
    tssi_set_efuse_to_de(card, phy, chan)?;
    Ok(())
}

/// `rtw8852c_wifi_scan_notify`
pub(crate) fn wifi_scan_notify<L: Link>(
    card: &mut Card<L>,
    scan_start: bool,
    phy_idx: u32,
) -> Done<L> {
    if scan_start {
        tssi_default_txagc(card, phy_idx, true)?;
    } else {
        tssi_default_txagc(card, phy_idx, false)?;
    }
    Ok(())
}

/// `rtw8852c_dpk_track`
pub(crate) fn whole_dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    dpk_track(card)?;
    Ok(())
}

/// `rtw8852c_lck_track`
pub(crate) fn lck_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut cur_thermal: u8 = 0;
    let mut delta: i32 = 0;
    for path in 0..card.chip.rf_path_num as i32 {
        cur_thermal = card.warmth[path as usize];
        delta = (cur_thermal as i32 - card.lck.thermal[path as usize] as i32).wrapping_abs();
        if delta >= 8 {
            lck(card)?;
            return Ok(());
        }
    }
    Ok(())
}

/// `rtw8852c_rx_dck_track`
pub(crate) fn rx_dck_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chanctx_idx: u32 = RTW89_CHANCTX_0;
    let chan = card.channel;
    let phy_idx: u32 = RTW89_PHY_0;
    let phy_map: u8 = 0;
    let mut dck_channel: u8 = 0;
    let mut cur_thermal: u8 = 0;
    let mut tx_en: u32 = 0;
    let mut delta: i32 = 0;
    if chan.band_type == RTW89_BAND_2G {
        return Ok(());
    }
    if card.scanning {
        return Ok(());
    }
    'trigger_rx_dck: {
        for path in 0..2 {
            cur_thermal = card.warmth[path as usize];
            delta = (cur_thermal as i32 - card.rx_dck.thermal[path as usize] as i32).wrapping_abs();
            if delta >= 0xc {
                break 'trigger_rx_dck;
            }
        }
        return Ok(());
    }
    card.hold_sending(phy_idx as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
    for path in 0..2 {
        dck_channel = rx_dck_channel_calc(card, &chan)?;
        ctrl_ch(card, RTW89_PHY_0, dck_channel, chan.band_type)?;
    }
    rx_dck(card, RTW89_PHY_0, false, 0x14)?;
    for path in 0..2 {
        ctrl_ch(card, RTW89_PHY_0, chan.channel, chan.band_type)?;
    }
    card.go_on_sending(phy_idx as u8, tx_en)?;
    Ok(())
}

/// `rtw8852c_pa_bias_trim`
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

/// `rtw8852c_thermal_trim`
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

/// `rtw8852c_set_tx_shape`
pub(crate) fn set_tx_shape<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let band: u8 = chan.band_type as u8;
    let tx_shape_cck: u8 = card.tx_shape(band, 0);
    let tx_shape_ofdm: u8 = card.tx_shape(band, 1);
    if band == 0 {
        bb_set_tx_shape_dfir(card, chan, tx_shape_cck, phy_idx)?;
    }
    phy::phy_tssi_ctrl_set_bandedge_cfg(card, phy_idx, tx_shape_ofdm as u32)?;
    card.bb_on(R_P0_DAC_COMP_POST_DPD_EN, B_P0_DAC_COMP_POST_DPD_EN)?;
    card.bb_on(R_P1_DAC_COMP_POST_DPD_EN, B_P1_DAC_COMP_POST_DPD_EN)?;
    Ok(())
}

/// `rtw8852c_set_txpwr_diff`
pub(crate) fn set_txpwr_diff<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut pwr_ofst: i16 = 0;
    pwr_ofst = 0;
    set_txpwr_ref(card, phy_idx, pwr_ofst)?;
    Ok(())
}

/// `rtw8852c_set_txpwr_sar_diff`
pub(crate) fn set_txpwr_sar_diff<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    phy_idx: u32,
) -> Done<L> {
    let mut sar_rf: i16 = 0;
    let mut sar_mac: i8 = 0;
    if phy_idx != RTW89_PHY_0 {
        return Ok(());
    }
    sar_mac = 0x3f;
    sar_rf = phy::phy_txpwr_mac_to_rf(card, sar_mac)?;
    card.bb_set(R_TXPWRB, B_TXPWRB_MAX, sar_rf as u32)?;
    sar_mac = 0x3f;
    sar_rf = phy::phy_txpwr_mac_to_rf(card, sar_mac)?;
    card.bb_set(R_P1_TXPWRB, B_TXPWRB_MAX, sar_rf as u32)?;
    Ok(())
}

/// `rtw8852c_set_txpwr_ref`
pub(crate) fn set_txpwr_ref<L: Link>(card: &mut Card<L>, phy_idx: u32, pwr_ofst: i16) -> Done<L> {
    let mut addr: [u32; 2] = [0x5800, 0x7800];
    let mut ofst_dec: [u16; 2] = [0; 2];
    let mask: u32 = 0x7ffffff;
    let ofst_ofdm: u8 = 4;
    let ofst_cck: u8 = 8;
    let ref_ofdm: i16 = 0;
    let ref_cck: i16 = 0;
    let mut val: u32 = 0;
    card.power_set(phy_idx as u8, R_AX_PWR_RATE_CTRL, 0xffffc00, 0)?;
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

/// `rtw8852c_init_tssi_ctrl`
pub(crate) fn init_tssi_ctrl<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut ctrl_ini: [Reg2Def; 6] = [
        Reg2Def {
            addr: 0xd938,
            data: 0x10100,
        },
        Reg2Def {
            addr: 0xd93c,
            data: 0x500d500,
        },
        Reg2Def {
            addr: 0xd940,
            data: 0x500,
        },
        Reg2Def {
            addr: 0xd944,
            data: 5,
        },
        Reg2Def {
            addr: 0xd94c,
            data: 0x220000,
        },
        Reg2Def {
            addr: 0xd950,
            data: 0x30000,
        },
    ];
    let mut addr: u32 = 0;
    addr = R_AX_TSSI_CTRL_HEAD;
    while addr <= R_AX_TSSI_CTRL_TAIL {
        card.power_write(phy_idx as u8, addr, 0)?;
        addr = addr.wrapping_add(4);
    }
    for i in 0..6 {
        card.power_write(
            phy_idx as u8,
            ctrl_ini[i as usize].addr,
            ctrl_ini[i as usize].data,
        )?;
    }
    phy::phy_tssi_ctrl_set_bandedge_cfg(card, phy_idx, RTW89_TSSI_BANDEDGE_FLAT)?;
    Ok(())
}

/// `rtw8852c_set_txpwr_ul_tb_offset`
pub(crate) fn set_txpwr_ul_tb_offset<L: Link>(
    card: &mut Card<L>,
    pw_ofst: i8,
    mac_idx: u32,
) -> Done<L> {
    let mut pw_ofst_2tx: i8 = 0;
    let mut val_1t: i8 = 0;
    let mut val_2t: i8 = 0;
    let mut reg: u32 = 0;
    if pw_ofst < -32 || pw_ofst > 0x1f {
        return Ok(());
    }
    val_1t = ((pw_ofst as i32) << 2) as i8;
    pw_ofst_2tx = (pw_ofst as i32 - 3).max(-32) as i8;
    val_2t = ((pw_ofst_2tx as i32) << 2) as i8;
    for i in 0..4 {
        reg = R_AX_PWR_UL_TB_1T;
        card.set(
            reg,
            B_AX_PWR_UL_TB_1T_V1_MASK << 8 * i as u32,
            val_1t as u32,
        )?;
        reg = R_AX_PWR_UL_TB_2T;
        card.set(
            reg,
            B_AX_PWR_UL_TB_2T_V1_MASK << 8 * i as u32,
            val_2t as u32,
        )?;
    }
    Ok(())
}

/// `rtw8852c_bb_cfg_rx_path`
pub(crate) fn bb_cfg_rx_path<L: Link>(card: &mut Card<L>, rx_path: u8) -> Done<L> {
    let chan = card.channel;
    let band: u8 = chan.band_type as u8;
    let rst_mask0: u32 = B_P0_TXPW_RSTB_MANON | B_P0_TXPW_RSTB_TSSI;
    let rst_mask1: u32 = B_P1_TXPW_RSTB_MANON | B_P1_TXPW_RSTB_TSSI;
    if rx_path == 0 {
        card.bb_set(R_CHBW_MOD, B_ANT_RX_SEG0, 1)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_1RCCA_SEG0, 1)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_1RCCA_SEG1, 1)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 1)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 3)?;
    } else if rx_path == 1 {
        card.bb_set(R_CHBW_MOD, B_ANT_RX_SEG0, 2)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_1RCCA_SEG0, 2)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_1RCCA_SEG1, 2)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 0)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 0)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 0)?;
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 1)?;
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 3)?;
    } else {
        card.bb_set(R_CHBW_MOD, B_ANT_RX_SEG0, 3)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_1RCCA_SEG0, 3)?;
        card.bb_set(R_FC0_BW, B_ANT_RX_1RCCA_SEG1, 3)?;
        card.bb_set(R_RXHT_MCS_LIMIT, B_RXHT_MCS_LIMIT, 1)?;
        card.bb_set(R_RXVHT_MCS_LIMIT, B_RXVHT_MCS_LIMIT, 1)?;
        card.bb_set(R_RXHE, B_RXHE_MAX_NSS, 1)?;
        card.bb_set(R_RXHE, B_RXHETB_MAX_NSS, 1)?;
        ctrl_btg_bt_rx(card, band == 0, RTW89_PHY_0)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 1)?;
        card.bb_set(R_P0_TXPW_RSTB, rst_mask0, 3)?;
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 1)?;
        card.bb_set(R_P1_TXPW_RSTB, rst_mask1, 3)?;
    }
    card.bb_set(R_RXHE, B_RXHE_USER_MAX, 8)?;
    Ok(())
}

/// `rtw8852c_btc_set_wl_pri`
pub(crate) fn btc_set_wl_pri<L: Link>(card: &mut Card<L>, map: u8, state: bool) -> Done<L> {
    let mut bitmap: u32 = 0;
    let mut reg: u32 = 0;
    match map as u32 {
        BTC_PRI_MASK_TX_RESP => {
            reg = R_BTC_COEX_WL_REQ;
            bitmap = B_BTC_RSP_ACK_HI;
        }
        BTC_PRI_MASK_BEACON => {
            reg = R_BTC_COEX_WL_REQ;
            bitmap = B_BTC_TX_BCN_HI;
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

/// `rtw8852c_set_trx_mask`
pub(crate) fn set_trx_mask<L: Link>(card: &mut Card<L>, path: u8, group: u8, val: u32) -> Done<L> {
    card.rf_set(path, RR_LUTWE, RFREG_MASK, 0x20000)?;
    card.rf_set(path, RR_LUTWA, RFREG_MASK, group as u32)?;
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, val)?;
    card.rf_set(path, RR_LUTWE, RFREG_MASK, 0)?;
    Ok(())
}

/// `rtw8852c_bb_gpio_rfm`
pub(crate) fn bb_gpio_rfm<L: Link>(
    card: &mut Card<L>,
    path: u32,
    src: u32,
    dis_tx_gnt_wl: u8,
    active_tx_opt: u8,
    act_bt_en: u8,
    rfm_output_val: u8,
) -> Done<L> {
    let mut path_cr_bases: [u32; 2] = [0x5894, 0x7894];
    let mut masks: [u32; 3] = [0, 8, 0x10];
    let mut mask: u32 = 0;
    let mut mask_ofst: u32 = 0;
    let mut cr: u32 = 0;
    let mut val: u32 = 0;
    if src >= 3 || path >= 2 {
        return Ok(());
    }
    mask_ofst = masks[src as usize];
    cr = path_cr_bases[path as usize];
    val = (((((dis_tx_gnt_wl as u32) << 7) & B_P0_RFM_DIS_WL)
        | (((active_tx_opt as u32) << 6) & B_P0_RFM_TX_OPT))
        | (((act_bt_en as u32) << 5) & B_P0_RFM_BT_EN))
        | (rfm_output_val as u32 & B_P0_RFM_OUT);
    mask = 0xffu32.wrapping_shl(mask_ofst);
    card.bb_set(cr, mask, val)?;
    Ok(())
}

/// `rtw8852c_bb_gpio_trsw`
pub(crate) fn bb_gpio_trsw<L: Link>(
    card: &mut Card<L>,
    path: u32,
    tx_path_en: u8,
    trsw_tx: u8,
    trsw_rx: u8,
    trsw: u8,
    trsw_b: u8,
) -> Done<L> {
    let mut path_cr_bases: [u32; 2] = [0x5868, 0x7868];
    let mut mask_ofst: u32 = 0x10;
    let mut cr: u32 = 0;
    let mut val: u32 = 0;
    if path >= 2 {
        return Ok(());
    }
    cr = path_cr_bases[path as usize];
    mask_ofst =
        mask_ofst.wrapping_add(((tx_path_en as u32 * 4 + trsw_tx as u32 * 2) + trsw_rx as u32) * 2);
    val = (((trsw as u32) << 1) & B_P0_TRSW_A) | (trsw_b as u32 & B_P0_TRSW_B);
    card.bb_set(cr, (B_P0_TRSW_A | B_P0_TRSW_B).wrapping_shl(mask_ofst), val)?;
    Ok(())
}

/// `rtw8852c_5m_mask`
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
            mask_5m_low = false;
        }
    }
    if !mask_5m_en {
        card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_EN, 0)?;
        card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_EN, 0)?;
        card.bb_set(R_ASSIGN_SBD_OPT, B_ASSIGN_SBD_OPT_EN, 0)?;
    } else {
        if mask_5m_low {
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_TH, 4)?;
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_EN, 1)?;
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_SB2, 0)?;
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_SB0, 1)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_TH, 4)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_EN, 1)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_SB2, 0)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_SB0, 1)?;
        } else {
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_TH, 4)?;
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_EN, 1)?;
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_SB2, 1)?;
            card.bb_set(R_PATH0_5MDET, B_PATH0_5MDET_SB0, 0)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_TH, 4)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_EN, 1)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_SB2, 1)?;
            card.bb_set(R_PATH1_5MDET, B_PATH1_5MDET_SB0, 0)?;
        }
        card.bb_set(R_ASSIGN_SBD_OPT, B_ASSIGN_SBD_OPT_EN, 1)?;
    }
    Ok(())
}

/// `rtw8852c_ctrl_bw`
pub(crate) fn whole_ctrl_bw<L: Link>(
    card: &mut Card<L>,
    pri_ch: u8,
    bw: u8,
    phy_idx: u32,
) -> Done<L> {
    let mut mod_sbw: u8 = 0;
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 | RTW89_CHANNEL_WIDTH_10 | RTW89_CHANNEL_WIDTH_20 => {
            if bw == 6 {
                mod_sbw = 1;
            } else if bw == 7 {
                mod_sbw = 2;
            } else if bw == 0 {
                mod_sbw = 0;
            }
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, mod_sbw as u32)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, 0)?;
            card.bb_set(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 3)?;
            card.bb_set(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 3)?;
            card.bb_set(R_PATH0_BW_SEL_V1, B_PATH0_BW_SEL_MSK_V1, 0xf)?;
            card.bb_set(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 0xf)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 1)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, pri_ch as u32)?;
            card.bb_set(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 3)?;
            card.bb_set(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 3)?;
            card.bb_set(R_PATH0_BW_SEL_V1, B_PATH0_BW_SEL_MSK_V1, 0xf)?;
            card.bb_set(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 0xf)?;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 2)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, pri_ch as u32)?;
            card.bb_set(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 2)?;
            card.bb_set(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 2)?;
            card.bb_set(R_PATH0_BW_SEL_V1, B_PATH0_BW_SEL_MSK_V1, 0xd)?;
            card.bb_set(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 0xd)?;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            card.bb_set(R_FC0_BW, B_FC0_BW_SET, 3)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_SBW, 0)?;
            card.bb_set(R_CHBW_MOD, B_CHBW_MOD_PRICH, pri_ch as u32)?;
            card.bb_set(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 1)?;
            card.bb_set(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 1)?;
            card.bb_set(R_PATH0_BW_SEL_V1, B_PATH0_BW_SEL_MSK_V1, 0xb)?;
            card.bb_set(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 0xb)?;
        }
        _ => {}
    }
    if bw == 1 {
        card.bb_set(R_RX_BW40_2XFFT_EN_V1, B_RX_BW40_2XFFT_EN_MSK_V1, 1)?;
        card.bb_set(R_T2F_GI_COMB, B_T2F_GI_COMB_EN, 1)?;
    } else {
        card.bb_set(R_RX_BW40_2XFFT_EN_V1, B_RX_BW40_2XFFT_EN_MSK_V1, 0)?;
        card.bb_set(R_T2F_GI_COMB, B_T2F_GI_COMB_EN, 0)?;
    }
    if phy_idx == RTW89_PHY_0 {
        whole_bw_setting(card, bw, 0)?;
        whole_bw_setting(card, bw, 1)?;
    } else {
        whole_bw_setting(card, bw, 1)?;
    }
    edcca_per20_bitmap_sifs(card, bw, phy_idx)?;
    Ok(())
}

/// `rtw8852c_ctrl_ch`
pub(crate) fn whole_ctrl_ch<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut sco: u8 = 0;
    let central_freq: u16 = chan.freq as u16;
    let central_ch: u8 = chan.channel;
    let band: u8 = chan.band_type as u8;
    let subband: u8 = chan.subband_type as u8;
    let is_2g: bool = band == 0;
    let mut chan_idx: u8 = 0;
    if central_freq == 0 {
        return Ok(());
    }
    if phy_idx == RTW89_PHY_0 {
        set_gain_error(card, subband as u32, RF_PATH_A)?;
        set_gain_offset(card, chan, phy_idx, RF_PATH_A)?;
        if is_2g {
            card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 1)?;
        } else {
            card.bb_set(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 0)?;
        }
        set_gain_error(card, subband as u32, RF_PATH_B)?;
        set_gain_offset(card, chan, phy_idx, RF_PATH_B)?;
        if is_2g {
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 1)?;
        } else {
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 0)?;
        }
        card.bb_off(R_2P4G_BAND, B_2P4G_BAND_SEL)?;
        card.bb_set(R_FC0_V1, B_FC0_MSK_V1, central_freq as u32)?;
        sco = (0x40000 + central_freq as u32 / 2)
            .checked_div(central_freq as u32)
            .unwrap_or(0) as u8;
        card.bb_set(R_FC0_BW, B_FC0_BW_INV, sco as u32)?;
    } else {
        set_gain_error(card, subband as u32, RF_PATH_B)?;
        set_gain_offset(card, chan, phy_idx, RF_PATH_B)?;
        if is_2g {
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 1)?;
        } else {
            card.bb_set(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 0)?;
        }
        card.bb_set(R_FC0_V1, B_FC0_MSK_V1, central_freq as u32)?;
        sco = (0x40000 + central_freq as u32 / 2)
            .checked_div(central_freq as u32)
            .unwrap_or(0) as u8;
        card.bb_set(R_FC0_BW, B_FC0_BW_INV, sco as u32)?;
    }
    if band == 0 {
        if central_ch == 0xe {
            card.bb_set(R_PCOEFF0_V1, B_PCOEFF01_MSK_V1, 0x3b13ff)?;
            card.bb_set(R_PCOEFF2_V1, B_PCOEFF23_MSK_V1, 0x1c42de)?;
            card.bb_set(R_PCOEFF4_V1, B_PCOEFF45_MSK_V1, 0xfdb0ad)?;
            card.bb_set(R_PCOEFF6_V1, B_PCOEFF67_MSK_V1, 0xf60f6e)?;
            card.bb_set(R_PCOEFF8_V1, B_PCOEFF89_MSK_V1, 0xfd8f92)?;
            card.bb_set(R_PCOEFFA_V1, B_PCOEFFAB_MSK_V1, 0x2d011)?;
            card.bb_set(R_PCOEFFC_V1, B_PCOEFFCD_MSK_V1, 0x1c02c)?;
            card.bb_set(R_PCOEFFE_V1, B_PCOEFFEF_MSK_V1, 0xfff00a)?;
        } else {
            card.bb_set(R_PCOEFF0_V1, B_PCOEFF01_MSK_V1, 0x3d23ff)?;
            card.bb_set(R_PCOEFF2_V1, B_PCOEFF23_MSK_V1, 0x29b354)?;
            card.bb_set(R_PCOEFF4_V1, B_PCOEFF45_MSK_V1, 0xfc1c8)?;
            card.bb_set(R_PCOEFF6_V1, B_PCOEFF67_MSK_V1, 0xfdb053)?;
            card.bb_set(R_PCOEFF8_V1, B_PCOEFF89_MSK_V1, 0xf86f9a)?;
            card.bb_set(R_PCOEFFA_V1, B_PCOEFFAB_MSK_V1, 0xfaef92)?;
            card.bb_set(R_PCOEFFC_V1, B_PCOEFFCD_MSK_V1, 0xfe5fcc)?;
            card.bb_set(R_PCOEFFE_V1, B_PCOEFFEF_MSK_V1, 0xffdff5)?;
        }
    }
    chan_idx = phy::encode_chan_idx(card, chan.primary_channel, band)?;
    card.bb_set(R_MAC_PIN_SEL, B_CH_IDX_SEG0, chan_idx as u32)?;
    Ok(())
}

/// `rtw8852c_ctrl_sco_cck`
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
    card.bb_set(
        R_BK_FC0_INV_V1,
        B_BK_FC0_INV_MSK_V1,
        SCO_BARKER_THRESHOLD[ch_element as usize],
    )?;
    card.bb_set(
        R_CCK_FC0_INV_V1,
        B_CCK_FC0_INV_MSK_V1,
        SCO_CCK_THRESHOLD[ch_element as usize],
    )?;
    Ok(0)
}

/// `rtw8852c_ctrl_tx_path_tmac`
pub(crate) fn ctrl_tx_path_tmac<L: Link>(card: &mut Card<L>, tx_path: u8, mac_idx: u32) -> Done<L> {
    let mut path_com: [Reg2Def; 12] = [
        Reg2Def {
            addr: R_AX_PATH_COM0,
            data: AX_PATH_COM0_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM1,
            data: AX_PATH_COM1_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM2,
            data: AX_PATH_COM2_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM3,
            data: AX_PATH_COM3_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM4,
            data: AX_PATH_COM4_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM5,
            data: AX_PATH_COM5_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM6,
            data: AX_PATH_COM6_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM7,
            data: AX_PATH_COM7_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM8,
            data: AX_PATH_COM8_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM9,
            data: AX_PATH_COM9_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM10,
            data: AX_PATH_COM10_DFVAL,
        },
        Reg2Def {
            addr: R_AX_PATH_COM11,
            data: AX_PATH_COM11_DFVAL,
        },
    ];
    let mut addr: u32 = 0;
    let mut reg: u32 = 0;
    let cr_size: u8 = 0xc;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    card.bb_set(R_MAC_SEL, B_MAC_SEL_MOD, 0)?;
    addr = R_AX_MACID_ANT_TABLE;
    while addr <= R_AX_MACID_ANT_TABLE_LAST {
        reg = addr;
        card.write(reg, 0)?;
        addr = addr.wrapping_add(4);
    }
    if tx_path == 1 {
        path_com[0].data = AX_PATH_COM0_PATHA;
        path_com[1].data = AX_PATH_COM1_PATHA;
        path_com[2].data = AX_PATH_COM2_PATHA;
        path_com[7].data = AX_PATH_COM7_PATHA;
        path_com[8].data = AX_PATH_COM8_PATHA;
    } else if tx_path == 2 {
        path_com[0].data = AX_PATH_COM0_PATHB;
        path_com[1].data = AX_PATH_COM1_PATHB;
        path_com[2].data = AX_PATH_COM2_PATHB;
        path_com[7].data = AX_PATH_COM7_PATHB;
        path_com[8].data = AX_PATH_COM8_PATHB;
    } else if tx_path == 3 {
        path_com[0].data = AX_PATH_COM0_PATHAB;
        path_com[1].data = AX_PATH_COM1_PATHAB;
        path_com[2].data = AX_PATH_COM2_PATHAB;
        path_com[7].data = AX_PATH_COM7_PATHAB;
        path_com[8].data = AX_PATH_COM8_PATHAB;
    } else {
        return Ok(());
    }
    for i in 0..cr_size {
        reg = path_com[i as usize].addr;
        card.write(reg, path_com[i as usize].data)?;
    }
    Ok(())
}

/// `rtw8852c_spur_elimination`
pub(crate) fn spur_elimination<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    pri_ch_idx: u8,
    phy_idx: u32,
) -> Done<L> {
    set_csi_tone_idx(card, chan, phy_idx)?;
    if phy_idx == RTW89_PHY_0 {
        if chan.band_width == RTW89_CHANNEL_WIDTH_160 && (pri_ch_idx == 2 || pri_ch_idx == 7) {
            spur_notch(card, 0xe7f, RTW89_PHY_0)?;
            spur_notch(card, 0xe7f, RTW89_PHY_1)?;
        } else if chan.band_width == RTW89_CHANNEL_WIDTH_160 && (pri_ch_idx == 1 || pri_ch_idx == 8)
        {
            spur_notch(card, 0x280, RTW89_PHY_0)?;
            spur_notch(card, 0x280, RTW89_PHY_1)?;
        } else {
            set_nbi_tone_idx(card, chan, RF_PATH_A)?;
            set_nbi_tone_idx(card, chan, RF_PATH_B)?;
        }
    } else {
        if chan.band_width == RTW89_CHANNEL_WIDTH_160 && (pri_ch_idx == 2 || pri_ch_idx == 7) {
            spur_notch(card, 0xe7f, RTW89_PHY_1)?;
        } else if chan.band_width == RTW89_CHANNEL_WIDTH_160 && (pri_ch_idx == 1 || pri_ch_idx == 8)
        {
            spur_notch(card, 0x280, RTW89_PHY_1)?;
        } else {
            set_nbi_tone_idx(card, chan, RF_PATH_B)?;
        }
    }
    if pri_ch_idx == 7 || pri_ch_idx == 8 {
        card.bb_set(R_PD_BOOST_EN, B_PD_BOOST_EN, 0)?;
    } else {
        card.bb_set(R_PD_BOOST_EN, B_PD_BOOST_EN, 1)?;
    }
    Ok(())
}

/// `rtw8852c_ctrl_bw_ch`
pub(crate) fn ctrl_bw_ch<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    central_ch: u8,
    band: u32,
    bw: u32,
) -> Done<L> {
    ctrl_ch(card, phy, central_ch, band)?;
    ctrl_bw(card, phy, bw)?;
    rxbb_bw(card, phy, bw)?;
    Ok(())
}

/// `rtw8852c_tssi_cont_en`
pub(crate) fn tssi_cont_en<L: Link>(
    card: &mut Card<L>,
    en: bool,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let mut tssi_trk: [u32; 2] = [0x5818, 0x7818];
    let mut tssi_en: [u32; 2] = [0x5820, 0x7820];
    if en {
        card.bb_set(tssi_trk[path as usize], 0x40000000, 0)?;
        card.bb_set(tssi_en[path as usize], 0x80000000, 0)?;
        tssi_set_efuse_to_de(card, RTW89_PHY_0, chan)?;
    } else {
        card.bb_set(tssi_trk[path as usize], 0x40000000, 1)?;
        card.bb_set(tssi_en[path as usize], 0x80000000, 1)?;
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
    drck(card)?;
    card.rf_set(0, RR_RSV1, RR_RSV1_RST, 0)?;
    card.rf_set(1, RR_RSV1, RR_RSV1_RST, 0)?;
    card.rf_set(0, RR_MOD, RFREG_MASK, 0x337e1)?;
    card.rf_set(1, RR_MOD, RFREG_MASK, 0x337e1)?;
    addck(card)?;
    addck_backup(card)?;
    addck_reload(card)?;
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

/// `_lck_keep_thermal`
pub(crate) fn lck_keep_thermal<L: Link>(card: &mut Card<L>) -> Done<L> {
    for path in 0..card.chip.rf_path_num as i32 {
        card.lck.thermal[path as usize] = card.warmth[path as usize];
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
    ret = card.poll(2, 0x14, |card| {
        val = card.rf_get(path as u8, 0x1c, 8)?;
        Ok(val != 0)
    })?;
    rck_val = card.rf_get(path as u8, RR_RCKC, RR_RCKC_CA)?;
    card.rf_set(path as u8, RR_RCKC, RFREG_MASK, rck_val)?;
    card.rf_set(path as u8, RR_RSV1, RFREG_MASK, rf_reg5)?;
    Ok(())
}

/// `_rx_dck`
pub(crate) fn rx_dck<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    is_afe: bool,
    retry_limit: u8,
) -> Done<L> {
    let mut kpath: u8 = 0;
    let mut rf_reg5: u32 = 0;
    let mut is_fail: bool = false;
    kpath = which_path(card, phy)?;
    for path in 0..2 {
        rf_reg5 = card.rf_get(path, RR_RSV1, RFREG_MASK)?;
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        if card.is_tssi_mode[path as usize] {
            card.bb_set(R_P0_TSSI_TRK + ((path as u32) << 13), B_P0_TSSI_TRK_EN, 1)?;
        }
        card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
        card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
        card.rf_set(path, RR_MOD, RR_MOD_LO_SEL, 0)?;
        for rek_cnt in 0..retry_limit {
            set_rx_dck(card, phy, path, is_afe)?;
            if rek_cnt as i32 == retry_limit as i32 - 1 {
                rx_dck_recover(card, path)?;
                break;
            }
            is_fail = rx_dck_rek_check(card, path)?;
            if !is_fail {
                break;
            }
        }
        card.rx_dck.thermal[path as usize] = card.warmth[path as usize];
        card.rf_set(path, RR_RSV1, RFREG_MASK, rf_reg5)?;
        if card.is_tssi_mode[path as usize] {
            card.bb_set(R_P0_TSSI_TRK + ((path as u32) << 13), B_P0_TSSI_TRK_EN, 0)?;
        }
    }
    Ok(())
}

/// `_dpk`
pub(crate) fn dpk<L: Link>(card: &mut Card<L>, phy: u32, force: bool, chanctx_idx: u32) -> Done<L> {
    if dpk_bypass_check(card, phy, chanctx_idx)? {
        dpk_force_bypass(card, phy)?;
    } else {
        {
            let v69 = which_path(card, phy)?;
            dpk_cal_select(card, force, phy, v69, chanctx_idx)?
        };
    }
    if card.rf_get(0, RR_DCKC, RR_DCKC_CHK)? == 1 {
        whole_rx_dck(card, phy, false)?;
    }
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
    let mut path: u32 = RF_PATH_A;
    let mut path_max: u32 = RF_PATH_NUM_8852C;
    for i in path..path_max {
        if i == RF_PATH_A {
            card.follow(&TSSI_DISABLE_DEFS_A)?;
            card.is_tssi_mode[0] = false;
        } else if i == RF_PATH_B {
            card.follow(&TSSI_DISABLE_DEFS_B)?;
            card.is_tssi_mode[1] = false;
        }
    }
    Ok(())
}

/// `_tssi_enable`
pub(crate) fn tssi_enable<L: Link>(card: &mut Card<L>, phy: u32) -> Done<L> {
    let mut path: u32 = RF_PATH_A;
    let mut path_max: u32 = RF_PATH_NUM_8852C;
    for i in path..path_max {
        tssi_set_track(card, phy, i)?;
        tssi_set_txagc_offset_mv_avg(card, phy, i)?;
        if i == RF_PATH_A {
            card.follow(&TSSI_ENABLE_DEFS_A)?
        } else {
            card.follow(&TSSI_ENABLE_DEFS_B)?
        };
        card.tssi.base_thermal[i as usize] = card.warmth[i as usize] as u32;
        card.is_tssi_mode[i as usize] = true;
    }
    Ok(())
}

/// `_tssi_ini_txpwr_ctrl_bb`
pub(crate) fn tssi_ini_txpwr_ctrl_bb<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_TXPWR_CTRL_BB_DEFS_A)?
    } else {
        card.follow(&TSSI_TXPWR_CTRL_BB_DEFS_B)?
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

/// `_tssi_run_slope`
pub(crate) fn tssi_run_slope<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_RUN_SLOPE_DEFS_A)?
    } else {
        card.follow(&TSSI_RUN_SLOPE_DEFS_B)?
    };
    Ok(())
}

/// `_tssi_set_aligk_default`
pub(crate) fn tssi_set_aligk_default<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    let mut tbl: &[Reg5Def] = &[];
    if path == RF_PATH_A {
        if band == RTW89_BAND_2G {
            tbl = &TSSI_SET_ALIGK_DEFAULT_DEFS_2G_A;
        } else if band == RTW89_BAND_6G {
            tbl = &TSSI_SET_ALIGK_DEFAULT_DEFS_6G_A;
        } else {
            tbl = &TSSI_SET_ALIGK_DEFAULT_DEFS_5G_A;
        }
    } else {
        if band == RTW89_BAND_2G {
            tbl = &TSSI_SET_ALIGK_DEFAULT_DEFS_2G_B;
        } else if band == RTW89_BAND_6G {
            tbl = &TSSI_SET_ALIGK_DEFAULT_DEFS_6G_B;
        } else {
            tbl = &TSSI_SET_ALIGK_DEFAULT_DEFS_5G_B;
        }
    }
    card.follow(tbl)?;
    Ok(())
}

/// `_tssi_set_bbgain_split`
pub(crate) fn tssi_set_bbgain_split<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    if path == RF_PATH_A {
        card.follow(&TSSI_SET_BBGAIN_SPLIT_A)?
    } else {
        card.follow(&TSSI_SET_BBGAIN_SPLIT_B)?
    };
    Ok(())
}

/// `_tssi_set_dck`
pub(crate) fn tssi_set_dck<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    if path == RF_PATH_A {
        card.follow(&TSSI_DCK_DEFS_A)?;
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_DCK_DEFS_2G_A)?
        } else {
            card.follow(&TSSI_DCK_DEFS_5G_A)?
        };
    } else {
        card.follow(&TSSI_DCK_DEFS_B)?;
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_DCK_DEFS_2G_B)?
        } else {
            card.follow(&TSSI_DCK_DEFS_5G_B)?
        };
    }
    Ok(())
}

/// `_tssi_set_efuse_to_de`
pub(crate) fn tssi_set_efuse_to_de<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let ch: u8 = chan.channel;
    let mut gidx: u8 = 0;
    let mut ofdm_de: i8 = 0;
    let mut trim_de: i8 = 0;
    let mut val: i32 = 0;
    let mut path: u32 = RF_PATH_A;
    let mut path_max: u32 = RF_PATH_NUM_8852C;
    for i in path..path_max {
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
pub(crate) fn tssi_set_sys<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let bw: u32 = chan.band_width;
    let band: u32 = chan.band_type;
    let mut clk: u32 = 0;
    card.follow(&TSSI_SYS_DEFS)?;
    match bw {
        RTW89_CHANNEL_WIDTH_80 => {
            clk = 1;
        }
        RTW89_CHANNEL_WIDTH_80_80 | RTW89_CHANNEL_WIDTH_160 => {
            clk = 2;
        }
        _ => {}
    }
    if path == RF_PATH_A {
        card.bb_set(R_P0_TSSI_ADC_CLK, B_P0_TSSI_ADC_CLK, clk)?;
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SYS_DEFS_2G_A)?
        } else {
            card.follow(&TSSI_SYS_DEFS_5G_A)?
        };
    } else {
        card.bb_set(R_P1_TSSI_ADC_CLK, B_P1_TSSI_ADC_CLK, clk)?;
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SYS_DEFS_2G_B)?
        } else {
            card.follow(&TSSI_SYS_DEFS_5G_B)?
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
        RTW89_CH_6G_BAND_IDX0 | RTW89_CH_6G_BAND_IDX1 => {
            thm_up_a = &trk.delta[3][0];
            thm_down_a = &trk.delta[2][0];
            thm_up_b = &trk.delta[1][0];
            thm_down_b = &trk.delta[0][0];
        }
        RTW89_CH_6G_BAND_IDX2 | RTW89_CH_6G_BAND_IDX3 => {
            thm_up_a = &trk.delta[3][1];
            thm_down_a = &trk.delta[2][1];
            thm_up_b = &trk.delta[1][1];
            thm_down_b = &trk.delta[0][1];
        }
        RTW89_CH_6G_BAND_IDX4 | RTW89_CH_6G_BAND_IDX5 => {
            thm_up_a = &trk.delta[3][2];
            thm_down_a = &trk.delta[2][2];
            thm_up_b = &trk.delta[1][2];
            thm_down_b = &trk.delta[0][2];
        }
        RTW89_CH_6G_BAND_IDX6 | RTW89_CH_6G_BAND_IDX7 => {
            thm_up_a = &trk.delta[3][3];
            thm_down_a = &trk.delta[2][3];
            thm_up_b = &trk.delta[1][3];
            thm_down_b = &trk.delta[0][3];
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
pub(crate) fn tssi_slope_cal_org<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    chan: &Chan,
) -> Done<L> {
    let band: u32 = chan.band_type;
    if path == RF_PATH_A {
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SLOPE_CAL_ORG_DEFS_2G_A)?
        } else {
            card.follow(&TSSI_SLOPE_CAL_ORG_DEFS_5G_A)?
        };
    } else {
        if band == RTW89_BAND_2G {
            card.follow(&TSSI_SLOPE_CAL_ORG_DEFS_2G_B)?
        } else {
            card.follow(&TSSI_SLOPE_CAL_ORG_DEFS_5G_B)?
        };
    }
    Ok(())
}

/// `rtw8852c_tssi_default_txagc`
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

/// `_dpk_track`
pub(crate) fn dpk_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut kidx: u8 = 0;
    let mut txagc_rf: u8 = 0;
    let mut txagc_bb: i8 = 0;
    let mut txagc_bb_tp: i8 = 0;
    let mut txagc_ofst: i8 = 0;
    let mut cur_ther: u8 = 0;
    let mut delta_ther: i8 = 0;
    let mut pwsf_tssi_ofst: i16 = 0;
    for path in 0..2 {
        kidx = card.dpk.cur_idx[path as usize];
        txagc_rf = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), 0x3f)? as u8;
        txagc_bb = card.bb_get(R_TXAGC_BB + ((path as u32) << 13), MASKBYTE2)? as i8;
        txagc_bb_tp = card.bb_get(R_TXAGC_BTP + ((path as u32) << 13), B_TXAGC_BTP)? as i8;
        card.bb_set(R_KIP_RPT + ((path as u32) << 8), B_KIP_RPT_SEL, 0xf)?;
        cur_ther = card.bb_get(R_RPT_PER + ((path as u32) << 8), B_RPT_PER_TH)? as u8;
        txagc_ofst = card.bb_get(R_RPT_PER + ((path as u32) << 8), B_RPT_PER_OF)? as i8;
        pwsf_tssi_ofst = card.bb_get(R_RPT_PER + ((path as u32) << 8), B_RPT_PER_TSSI)? as i16;
        pwsf_tssi_ofst = ((((pwsf_tssi_ofst as u32) << 19) as i32) >> 19) as i16;
        cur_ther = card.warmth[path as usize];
        if card.dpk.bp[path as usize][kidx as usize].ch != 0 && cur_ther != 0 {
            delta_ther =
                (card.dpk.bp[path as usize][kidx as usize].ther_dpk as i32 - cur_ther as i32) as i8;
        }
        delta_ther = (delta_ther as i32 * 1 / 2) as i8;
        if card.bb_get(R_DPK_WR, B_DPK_WR_ST)? == 0 && txagc_rf != 0 && card.hal.cv == 0 {
            card.bb_set(
                (R_DPD_BND + ((path as u32) << 8)) + ((kidx as u32) << 2),
                0x7fc0000,
                (0x78 - delta_ther as i32) as u32,
            )?;
        }
    }
    Ok(())
}

/// `_lck`
pub(crate) fn lck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut tmp18: [u32; 2] = [0; 2];
    let path: i32 = 1;
    tmp18[0] = card.rf_get(0, RR_CFGCH, RFREG_MASK)?;
    tmp18[1] = card.rf_get(1, RR_CFGCH, RFREG_MASK)?;
    for i in 0..path {
        card.rf_set(i as u8, RR_LCK_TRG, RR_LCK_TRGSEL, 1)?;
        card.rf_set(i as u8, RR_CFGCH, RFREG_MASK, tmp18[i as usize])?;
        card.rf_set(i as u8, RR_LCK_TRG, RR_LCK_TRGSEL, 0)?;
    }
    lck_keep_thermal(card)?;
    Ok(())
}

/// `_ctrl_ch`
pub(crate) fn ctrl_ch<L: Link>(card: &mut Card<L>, phy: u32, central_ch: u8, band: u32) -> Done<L> {
    let mut kpath: u8 = 0;
    if band != RTW89_BAND_6G {
        if (((central_ch > 0xe && central_ch < 0x24) || (central_ch > 0x40 && central_ch < 0x64))
            || (central_ch > 0x90 && central_ch < 0x95))
            || central_ch > 0xb1
        {
            return Ok(());
        }
    } else {
        if central_ch > 0xfd || central_ch == 2 {
            return Ok(());
        }
    }
    kpath = which_path(card, phy)?;
    for path in 0..2 {
        if (kpath as u32 & (1u32 << path as u32)) != 0 {
            ch_setting(card, path as u32, central_ch, band, true)?;
            ch_setting(card, path as u32, central_ch, band, false)?;
        }
    }
    Ok(())
}

/// `_rx_dck_channel_calc`
pub(crate) fn rx_dck_channel_calc<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L, u8> {
    let mut target_ch: u8 = 0;
    if chan.band_type == RTW89_BAND_5G {
        if chan.channel >= 0x24 && chan.channel <= 0x40 {
            target_ch = 0x64;
        } else if chan.channel >= 0x64 && chan.channel <= 0x90 {
            target_ch = (chan.channel as u32 + 0x20) as u8;
            if target_ch > 0x90 {
                target_ch = (chan.channel as u32 + 0x21) as u8;
            }
        } else if chan.channel >= 0x95 && chan.channel <= 0xb1 {
            target_ch = (chan.channel as i32 - 0x21) as u8;
        }
    } else if chan.band_type == RTW89_BAND_6G {
        if chan.channel > 0x7d {
            target_ch = (chan.channel as i32 - 0x20) as u8;
        } else {
            target_ch = (chan.channel as u32 + 0x20) as u8;
        }
    } else {
        target_ch = chan.channel;
    }
    Ok(target_ch)
}

/// `rtw8852c_bb_set_tx_shape_dfir`
pub(crate) fn bb_set_tx_shape_dfir<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    tx_shape_idx: u8,
    phy_idx: u32,
) -> Done<L> {
    let mut param_flat: [u32; 8] = [
        0x3d23ff, 0x29b354, 0xfc1c8, 0xfdb053, 0xf86f9a, 0xfaef92, 0xfe5fcc, 0xffdff5,
    ];
    let mut param_sharp: [u32; 8] = [
        0x3d83ff, 0x2c636a, 0x13f204, 0x8090, 0xf87fb0, 0xf99f83, 0xfdbfba, 0x3ff5,
    ];
    let mut param_sharp_14: [u32; 8] = [
        0x3b13ff, 0x1c42de, 0xfdb0ad, 0xf60f6e, 0xfd8f92, 0x2d011, 0x1c02c, 0xfff00a,
    ];
    let mut addr_filter: [u32; 8] = [
        0x45bc, 0x45cc, 0x45d0, 0x45d4, 0x45d8, 0x45c0, 0x45c4, 0x45c8,
    ];
    let ch: u8 = chan.channel;
    let mut param: &[u32] = &[];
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
        card.bb_set(addr_filter[i as usize], __DFIR_CFG_MASK, param[i as usize])?;
    }
    Ok(())
}

/// `rtw8852c_bb_cal_txpwr_ref`
pub(crate) fn bb_cal_txpwr_ref<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    reference: i16,
    pwr_ofst_decrease: u16,
) -> Done<L, u32> {
    let base_cw_0db: u8 = 0x27;
    let tssi_16dbm_cw: u16 = 0x12c;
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
    Ok(((tssi_ofst_cw << 18) | (pwr_cw << 9)) | (reference as u32 & 0x1ff))
}

/// `rtw8852c_bw_setting`
pub(crate) fn whole_bw_setting<L: Link>(card: &mut Card<L>, bw: u8, path: u8) -> Done<L> {
    let mut adc_sel: [u32; 2] = [0xc0ec, 0xc1ec];
    let mut wbadc_sel: [u32; 2] = [0xc0e4, 0xc1e4];
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 1)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 0)?;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 2)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 1)?;
        }
        RTW89_CHANNEL_WIDTH_20
        | RTW89_CHANNEL_WIDTH_40
        | RTW89_CHANNEL_WIDTH_80
        | RTW89_CHANNEL_WIDTH_160 => {
            card.bb_set(adc_sel[path as usize], 0x6000, 0)?;
            card.bb_set(wbadc_sel[path as usize], 0x30, 2)?;
        }
        _ => {}
    }
    Ok(())
}

/// `rtw8852c_edcca_per20_bitmap_sifs`
pub(crate) fn edcca_per20_bitmap_sifs<L: Link>(
    card: &mut Card<L>,
    bw: u8,
    phy_idx: u32,
) -> Done<L> {
    if bw == 0 {
        card.bb_set(R_SNDCCA_A1, B_SNDCCA_A1_EN, 0xff)?;
        card.bb_set(R_SNDCCA_A2, B_SNDCCA_A2_VAL, 0)?;
    } else {
        card.bb_set(R_SNDCCA_A1, B_SNDCCA_A1_EN, 0)?;
        card.bb_set(R_SNDCCA_A2, B_SNDCCA_A2_VAL, 0)?;
    }
    Ok(())
}

/// `rtw8852c_set_gain_error`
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
        if subband == RTW89_CH_2G {
            reg = BB_GAIN_BYPASS_LNA[i as usize].gain_g[path as usize];
            mask = BB_GAIN_BYPASS_LNA[i as usize].gain_mask_g;
        } else {
            reg = BB_GAIN_BYPASS_LNA[i as usize].gain_a[path as usize];
            mask = BB_GAIN_BYPASS_LNA[i as usize].gain_mask_a;
        }
        val = card.bb_gain.ax.lna_gain_bypass[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set(reg, mask, val as u32)?;
        if subband != RTW89_CH_2G {
            reg = BB_GAIN_OP1DB_A.reg[i as usize].lna[path as usize];
            mask = BB_GAIN_OP1DB_A.reg[i as usize].mask;
            val = card.bb_gain.ax.lna_op1db[gain_band as usize][path as usize][i as usize] as i32;
            card.bb_set(reg, mask, val as u32)?;
            reg = BB_GAIN_OP1DB_A.reg[i as usize].tia_lna[path as usize];
            mask = BB_GAIN_OP1DB_A.reg[i as usize].mask;
            val =
                card.bb_gain.ax.tia_lna_op1db[gain_band as usize][path as usize][i as usize] as i32;
            card.bb_set(reg, mask, val as u32)?;
        }
    }
    if subband != RTW89_CH_2G {
        reg = BB_GAIN_OP1DB_A.reg_tia0_lna6[path as usize];
        mask = BB_GAIN_OP1DB_A.mask_tia0_lna6;
        val = card.bb_gain.ax.tia_lna_op1db[gain_band as usize][path as usize][7] as i32;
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

/// `rtw8852c_set_gain_offset`
pub(crate) fn set_gain_offset<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    mut phy_idx: u32,
    path: u32,
) -> Done<L> {
    let mut rssi_ofst_addr: [u32; 2] = [R_PATH0_G_TIA0_LNA6_OP1DB_V1, R_PATH1_G_TIA0_LNA6_OP1DB_V1];
    let mut rpl_mask: [u32; 2] = [B_RPL_PATHA_MASK, B_RPL_PATHB_MASK];
    let mut rpl_tb_mask: [u32; 2] = [B_RSSI_M_PATHA_MASK, B_RSSI_M_PATHB_MASK];
    let mut gain_band: u32 = 0;
    let mut offset_q0: i32 = 0;
    let mut offset_base_q4: i32 = 0;
    let mut tmp: i32 = 0;
    if !card.efuse_gain.offset_valid {
        return Ok(());
    }
    if chan.band_type == RTW89_BAND_2G {
        offset_q0 = card.efuse_gain.offset[path as usize][0] as i32;
        offset_base_q4 = card.efuse_gain.offset_base[phy_idx as usize] as i32;
        tmp = (0i32.wrapping_sub(offset_q0) << 3)
            .wrapping_add(offset_base_q4 >> 1)
            .clamp(-64, 0x3f);
        card.bb_set(R_RPL_OFST, B_RPL_OFST_MASK, (tmp & 0x7f) as u32)?;
    }
    gain_band = phy::subband_to_gain_offset_band_of_ofdm(chan.subband_type);
    offset_q0 = -(card.efuse_gain.offset[path as usize][gain_band as usize] as i32);
    offset_base_q4 = card.efuse_gain.offset_base[phy_idx as usize] as i32;
    tmp = (offset_q0 << 2).wrapping_add(offset_base_q4 >> 2);
    tmp = 0i32.wrapping_sub(tmp).clamp(-128, 0x7f);
    card.bb_set(
        rssi_ofst_addr[path as usize],
        B_PATH0_R_G_OFST_MASK,
        (tmp & 0xff) as u32,
    )?;
    tmp = (offset_q0 << 4).clamp(-128, 0x7f);
    card.bb_set(R_RPL_PATHAB, rpl_mask[path as usize], (tmp & 0xff) as u32)?;
    card.bb_set(
        R_RSSI_M_PATHAB,
        rpl_tb_mask[path as usize],
        (tmp & 0xff) as u32,
    )?;
    Ok(())
}

/// `rtw8852c_set_csi_tone_idx`
pub(crate) fn set_csi_tone_idx<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut spur_freq: u32 = 0;
    let mut freq_diff: i32 = 0;
    let mut csi_idx: i32 = 0;
    let mut csi_tone_idx: i32 = 0;
    spur_freq = self::spur_freq(card, chan)?;
    if spur_freq == 0 {
        card.bb_set(R_SEG0CSI_EN, B_SEG0CSI_EN, 0)?;
        return Ok(());
    }
    freq_diff = spur_freq.wrapping_sub(chan.freq).wrapping_mul(0xf4240) as i32;
    csi_idx = phy::s32_div_u32_round_closest(freq_diff, CARRIER_SPACING_78_125);
    phy::s32_div_u32_round_down(csi_idx, MAX_TONE_NUM, &mut csi_tone_idx);
    card.bb_set(R_SEG0CSI, B_SEG0CSI_IDX, csi_tone_idx as u32)?;
    card.bb_set(R_SEG0CSI_EN, B_SEG0CSI_EN, 1)?;
    Ok(())
}

/// `rtw8852c_set_nbi_tone_idx`
pub(crate) fn set_nbi_tone_idx<L: Link>(card: &mut Card<L>, chan: &Chan, path: u32) -> Done<L> {
    let mut spur_freq: u32 = 0;
    let mut fc: u32 = 0;
    let mut freq_diff: i32 = 0;
    let mut nbi_idx: i32 = 0;
    let mut nbi_tone_idx: i32 = 0;
    let mut nbi_frac_idx: i32 = 0;
    let mut nbi_frac_tone_idx: i32 = 0;
    let mut notch2_chk: bool = false;
    spur_freq = self::spur_freq(card, chan)?;
    if spur_freq == 0 {
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
        )?;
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
            NBI_REG_DEF[path as usize].notch2_idx.addr,
            NBI_REG_DEF[path as usize].notch2_idx.mask,
            nbi_tone_idx as u32,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch2_frac_idx.addr,
            NBI_REG_DEF[path as usize].notch2_frac_idx.mask,
            nbi_frac_tone_idx as u32,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            0,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            1,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
        )?;
    } else {
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_idx.addr,
            NBI_REG_DEF[path as usize].notch1_idx.mask,
            nbi_tone_idx as u32,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_frac_idx.addr,
            NBI_REG_DEF[path as usize].notch1_frac_idx.mask,
            nbi_frac_tone_idx as u32,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            1,
        )?;
        card.bb_set(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            0,
        )?;
    }
    Ok(())
}

/// `rtw8852c_spur_notch`
pub(crate) fn spur_notch<L: Link>(card: &mut Card<L>, val: u32, phy_idx: u32) -> Done<L> {
    let mut notch: u32 = 0;
    let mut notch2: u32 = 0;
    if phy_idx == RTW89_PHY_0 {
        notch = R_PATH0_NOTCH;
        notch2 = R_PATH0_NOTCH2;
    } else {
        notch = R_PATH1_NOTCH;
        notch2 = R_PATH1_NOTCH2;
    }
    card.bb_set(notch, B_PATH0_NOTCH_VAL | B_PATH0_NOTCH_EN, val)?;
    card.bb_on(notch, B_PATH0_NOTCH_EN)?;
    card.bb_set(notch2, B_PATH0_NOTCH2_VAL | B_PATH0_NOTCH2_EN, val)?;
    card.bb_on(notch2, B_PATH0_NOTCH2_EN)?;
    Ok(())
}

/// `_ctrl_bw`
pub(crate) fn ctrl_bw<L: Link>(card: &mut Card<L>, phy: u32, bw: u32) -> Done<L> {
    let mut is_dav: bool = false;
    let mut kpath: u8 = 0;
    let mut tmp: u32 = 0;
    kpath = which_path(card, phy)?;
    for path in 0..2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        is_dav = true;
        bw_setting(card, path as u32, bw, is_dav)?;
        is_dav = false;
        bw_setting(card, path as u32, bw, is_dav)?;
        if path == 1 && card.hal.cv == 0 {
            card.rf_set(1, RR_RSV1, RR_RSV1_RST, 0)?;
            tmp = card.rf_get(0, RR_CFGCH, RFREG_MASK)?;
            card.rf_set(1, RR_APK, RR_APK_MOD, 3)?;
            card.rf_set(1, RR_CFGCH, RFREG_MASK, tmp)?;
            card.wait(0x64)?;
            card.rf_set(1, RR_RSV1, RR_RSV1_RST, 1)?;
        }
    }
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
        set_rxbb_bw(card, path as u32, bw)?;
        set_tia_bw(card, path as u32, bw)?;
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
        val = card.bb_get(0xc0fc, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[0] = true;
    }
    card.bb_set(R_ADDCK0, B_ADDCK0_RST, 0)?;
    card.bb_set(R_ADDCK1, B_ADDCK1_RST, 1)?;
    card.bb_set(R_ADDCK1, B_ADDCK1_EN, 1)?;
    card.bb_set(R_ADDCK1, B_ADDCK1_EN, 0)?;
    card.wait(1)?;
    card.bb_set(R_ADDCK1, B_ADDCK1, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0xc1fc, 1)?;
        Ok(val != 0)
    })?;
    if ret != 0 {
        card.dack.addck_timeout[0] = true;
    }
    card.bb_set(R_ADDCK1, B_ADDCK1_RST, 0)?;
    Ok(())
}

/// `_addck_backup`
pub(crate) fn addck_backup<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_ADDCK0, B_ADDCK0, 0)?;
    card.dack.addck_d[0][0] = card.bb_get(R_ADDCKR0, B_ADDCKR0_A0)? as u16;
    card.dack.addck_d[0][1] = card.bb_get(R_ADDCKR0, B_ADDCKR0_A1)? as u16;
    card.bb_set(R_ADDCK1, B_ADDCK1, 0)?;
    card.dack.addck_d[1][0] = card.bb_get(R_ADDCKR1, B_ADDCKR1_A0)? as u16;
    card.dack.addck_d[1][1] = card.bb_get(R_ADDCKR1, B_ADDCKR1_A1)? as u16;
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

/// `_drck`
pub(crate) fn drck<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.bb_set(R_DRCK, B_DRCK_EN, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        val = card.bb_get(0xc0c8, 8)?;
        Ok(val != 0)
    })?;
    card.follow(&DRCK_DEFS)?;
    val = card.bb_get(R_DRCK_RES, B_DRCK_RES)?;
    card.bb_set(R_DRCK, B_DRCK_IDLE, 0)?;
    card.bb_set(R_DRCK, B_DRCK_VAL, val)?;
    Ok(())
}

/// `_rx_dck_recover`
pub(crate) fn rx_dck_recover<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut i_even_bs: u8 = 0;
    let mut q_even_bs: u8 = 0;
    let mut i_odd_bs: u8 = 0;
    let mut q_odd_bs: u8 = 0;
    let mut i_even: u8 = 0;
    let mut q_even: u8 = 0;
    let mut i_odd: u8 = 0;
    let mut q_odd: u8 = 0;
    for i in 0..2 {
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR_BS[i as usize] as u32)?;
        i_even_bs = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_even_bs = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR_BS[i as usize] as u32 + 1)?;
        i_odd_bs = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_odd_bs = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR[i as usize] as u32)?;
        i_even = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_even = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        rx_dck_fix_if_need(
            card,
            path,
            DCK_ADDR[i as usize],
            i_even_bs,
            q_even_bs,
            i_even,
            q_even,
        )?;
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR[i as usize] as u32 + 1)?;
        i_odd = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_odd = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        rx_dck_fix_if_need(
            card,
            path,
            (DCK_ADDR[i as usize] as u32 + 1) as u8,
            i_odd_bs,
            q_odd_bs,
            i_odd,
            q_odd,
        )?;
    }
    Ok(())
}

/// `_rx_dck_rek_check`
pub(crate) fn rx_dck_rek_check<L: Link>(card: &mut Card<L>, path: u8) -> Done<L, bool> {
    let mut i_even_bs: u8 = 0;
    let mut q_even_bs: u8 = 0;
    let mut i_odd_bs: u8 = 0;
    let mut q_odd_bs: u8 = 0;
    let mut i_even: u8 = 0;
    let mut q_even: u8 = 0;
    let mut i_odd: u8 = 0;
    let mut q_odd: u8 = 0;
    let th: u8 = 0xa;
    for i in 0..2 {
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR_BS[i as usize] as u32)?;
        i_even_bs = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_even_bs = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR[i as usize] as u32)?;
        i_even = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_even = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        if (i_even_bs as i32 - i_even as i32).wrapping_abs() as u32 > th as u32
            || (q_even_bs as i32 - q_even as i32).wrapping_abs() as u32 > th as u32
        {
            return Ok(true);
        }
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR_BS[i as usize] as u32 + 1)?;
        i_odd_bs = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_odd_bs = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        card.rf_set(path, RR_MOD, RR_MOD_DCK, DCK_ADDR[i as usize] as u32 + 1)?;
        i_odd = card.rf_get(path, RR_DCK, RR_DCK_TIA)? as u8;
        q_odd = card.rf_get(path, RR_DCK1, RR_DCK1_TIA)? as u8;
        if (i_odd_bs as i32 - i_odd as i32).wrapping_abs() as u32 > th as u32
            || (q_odd_bs as i32 - q_odd as i32).wrapping_abs() as u32 > th as u32
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `_set_rx_dck`
pub(crate) fn set_rx_dck<L: Link>(card: &mut Card<L>, phy: u32, path: u8, is_afe: bool) -> Done<L> {
    let mut res: u8 = 0;
    card.rf_set(path, RR_DCK1, RR_DCK1_CLR, 0)?;
    rx_dck_toggle(card, path)?;
    if card.rf_get(path, RR_DCKC, RR_DCKC_CHK)? == 0 {
        return Ok(());
    }
    res = card.rf_get(path, RR_DCK, RR_DCK_DONE)? as u8;
    if res > 1 {
        card.rf_set(path, RR_RXBB2, RR_RXBB2_IDAC, res as u32)?;
        rx_dck_toggle(card, path)?;
        card.rf_set(path, RR_RXBB2, RR_RXBB2_IDAC, 1)?;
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
    let band: u8 = chan.band_type as u8;
    if card.hal.cv == 0 && band != 0 {
        return Ok(true);
    } else if card.fem.epa_2g && band == 0 {
        return Ok(true);
    } else if card.fem.epa_5g && band == 1 {
        return Ok(true);
    } else if card.fem.epa_6g && band == 2 {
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
    let mut kip_reg: [u32; 7] = [0x813c, 0x8124, 0x8120, 0xc0c4, 0xc0e8, 0xc0d4, 0xc0d8];
    let mut backup_rf_val: [[u32; 7]; 2] = [[0; 7]; 2];
    let mut kip_bkup: [[u32; 7]; 2] = [[0; 7]; 2];
    let mut is_fail: bool = true;
    let mut reloaded: [bool; 2] = [false, false];
    if card.dpk.is_dpk_reload_en {
        for path in 0..2 {
            if (kpath as u32 & (1u32 << path as u32)) == 0 {
                continue;
            }
            reloaded[path as usize] = dpk_reload_check(card, phy, path as u32, chanctx_idx)?;
            if !reloaded[path as usize] && card.dpk.bp[path as usize][0].ch != 0 {
                card.dpk.cur_idx[path as usize] = u8::from(card.dpk.cur_idx[path as usize] == 0);
            } else {
                dpk_onoff(card, path as u32, false)?;
            }
        }
    } else {
        for path in 0..2 {
            card.dpk.cur_idx[path as usize] = 0;
        }
    }
    for path in 0..2 {
        dpk_bkup_kip(card, &kip_reg, &mut kip_bkup, path)?;
        rfk_backup_rf_reg(card, &mut backup_rf_val[path as usize], path)?;
        dpk_information(card, phy, path as u32, chanctx_idx)?;
        dpk_init(card, path)?;
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, true)?;
        }
    }
    for path in 0..2 {
        disable_rxagc(card, path, 0)?;
        dpk_drf_direct_cntrl(card, path, false)?;
        dpk_bb_afe_setting(card, phy, path as u32, kpath)?;
        is_fail = dpk_main(card, phy, path as u32, 1)?;
        dpk_onoff(card, path as u32, is_fail)?;
    }
    for path in 0..2 {
        dpk_kip_restore(card, phy, path as u32)?;
        dpk_reload_kip(card, &kip_reg, &kip_bkup, path)?;
        rfk_restore_rf_reg(card, &backup_rf_val[path as usize], path)?;
        dpk_bb_afe_restore(card, path)?;
        disable_rxagc(card, path, 1)?;
        if card.is_tssi_mode[path as usize] {
            dpk_tssi_pause(card, path as u32, false)?;
        }
    }
    dpk_kip_pwr_clk_onoff(card, false)?;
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
    let mut backup_bb_val: [u32; 8] = [0; 8];
    let mut backup_rf_val: [[u32; 7]; 2] = [[0; 7]; 2];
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
    rfk_restore_bb_reg(card, &backup_bb_val)?;
    rfk_restore_rf_reg(card, &backup_rf_val[path as usize], path)?;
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
    let band: u32 = chan.band_type;
    let ch: u8 = chan.channel;
    let mut gidx: u32 = 0;
    let mut gidx_1st: u32 = 0;
    let mut gidx_2nd: u32 = 0;
    let mut de_1st: i8 = 0;
    let mut de_2nd: i8 = 0;
    let mut val: i8 = 0;
    if band == RTW89_BAND_2G || band == RTW89_BAND_5G {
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
    } else {
        gidx = tssi_get_6g_ofdm_group(card, ch)?;
        if (gidx & TSSI_EXTRA_GROUP_BIT) != 0 {
            gidx_1st = gidx & 0x7fffffff;
            gidx_2nd = (gidx & 0x7fffffff) + 1;
            de_1st = card.tssi.tssi_6g_mcs[path as usize][gidx_1st as usize];
            de_2nd = card.tssi.tssi_6g_mcs[path as usize][gidx_2nd as usize];
            val = ((de_1st as i32 + de_2nd as i32) / 2) as i8;
        } else {
            val = card.tssi.tssi_6g_mcs[path as usize][gidx as usize];
        }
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
    let band: u32 = chan.band_type;
    let ch: u8 = chan.channel;
    let mut tgidx: u32 = 0;
    let mut tgidx_1st: u32 = 0;
    let mut tgidx_2nd: u32 = 0;
    let mut tde_1st: i8 = 0;
    let mut tde_2nd: i8 = 0;
    let mut val: i8 = 0;
    if band == RTW89_BAND_2G || band == RTW89_BAND_5G {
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
    } else {
        tgidx = tssi_get_6g_trim_group(card, ch)?;
        if (tgidx & TSSI_EXTRA_GROUP_BIT) != 0 {
            tgidx_1st = tgidx & 0x7fffffff;
            tgidx_2nd = (tgidx & 0x7fffffff) + 1;
            tde_1st = card.tssi.tssi_trim_6g[path as usize][tgidx_1st as usize];
            tde_2nd = card.tssi.tssi_trim_6g[path as usize][tgidx_2nd as usize];
            val = ((tde_1st as i32 + tde_2nd as i32) / 2) as i8;
        } else {
            val = card.tssi.tssi_trim_6g[path as usize][tgidx as usize];
        }
    }
    Ok(val)
}

/// `_ch_setting`
pub(crate) fn ch_setting<L: Link>(
    card: &mut Card<L>,
    path: u32,
    central_ch: u8,
    band: u32,
    is_dav: bool,
) -> Done<L> {
    let mut rf_reg18: u32 = 0;
    let mut reg_reg18_addr: u32 = 0;
    if is_dav {
        reg_reg18_addr = 0x18;
    } else {
        reg_reg18_addr = 0x10018;
    }
    rf_reg18 = card.rf_get(path as u8, reg_reg18_addr, RFREG_MASK)?;
    rf_reg18 &= !((RR_CFGCH_BAND1 | RR_CFGCH_BAND0) | RR_CFGCH_CH);
    rf_reg18 |= central_ch as u32;
    match band {
        RTW89_BAND_2G => {
            rf_reg18 |= 0;
            rf_reg18 |= 0;
        }
        RTW89_BAND_5G => {
            rf_reg18 |= 0x10000;
            rf_reg18 |= 0x100;
        }
        RTW89_BAND_6G => {
            rf_reg18 |= 0x30000;
            rf_reg18 |= 0;
        }
        _ => {}
    }
    card.rf_set(path as u8, reg_reg18_addr, RFREG_MASK, rf_reg18)?;
    card.wait(0x64)?;
    Ok(())
}

/// `rtw8852c_spur_freq`
pub(crate) fn spur_freq<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L, u32> {
    let center_chan: u8 = chan.channel;
    let bw: u8 = chan.band_width as u8;
    match chan.band_type {
        RTW89_BAND_2G => {
            if bw == 0 {
                if center_chan >= 5 && center_chan <= 8 {
                    return Ok(0x988);
                }
                if center_chan == 0xd {
                    return Ok(0x9b0);
                }
            } else if bw == 1 {
                if center_chan >= 3 && center_chan <= 0xa {
                    return Ok(0x988);
                }
            }
        }
        RTW89_BAND_5G => {
            if center_chan == 0x97
                || center_chan == 0x99
                || center_chan == 0x9b
                || center_chan == 0xa3
            {
                return Ok(0x1680);
            }
        }
        RTW89_BAND_6G => {
            if center_chan == 0xc3
                || center_chan == 0xc5
                || center_chan == 0xc7
                || center_chan == 0xcf
            {
                return Ok(0x1b08);
            }
        }
        _ => {}
    }
    Ok(0)
}

/// `_bw_setting`
pub(crate) fn bw_setting<L: Link>(card: &mut Card<L>, path: u32, bw: u32, is_dav: bool) -> Done<L> {
    let mut rf_reg18: u32 = 0;
    let mut reg_reg18_addr: u32 = 0;
    if is_dav {
        reg_reg18_addr = RR_CFGCH;
    } else {
        reg_reg18_addr = RR_CFGCH_V1;
    }
    rf_reg18 = card.rf_get(path as u8, reg_reg18_addr, RFREG_MASK)?;
    rf_reg18 &= !RR_CFGCH_BW;
    match bw {
        RTW89_CHANNEL_WIDTH_5 | RTW89_CHANNEL_WIDTH_10 | RTW89_CHANNEL_WIDTH_20 => {
            rf_reg18 |= 0xc00;
            card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_BW0, 3)?;
            card.bb_set(R_P0_CFCH_BW1 | (path << 8), B_P0_CFCH_BW1, 0xf)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            rf_reg18 |= 0x800;
            card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_BW0, 3)?;
            card.bb_set(R_P0_CFCH_BW1 | (path << 8), B_P0_CFCH_BW1, 0xf)?;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            rf_reg18 |= 0x400;
            card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_BW0, 2)?;
            card.bb_set(R_P0_CFCH_BW1 | (path << 8), B_P0_CFCH_BW1, 0xd)?;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            rf_reg18 |= 0;
            card.bb_set(R_P0_CFCH_BW0 | (path << 8), B_P0_CFCH_BW0, 1)?;
            card.bb_set(R_P0_CFCH_BW1 | (path << 8), B_P0_CFCH_BW1, 0xb)?;
        }
        _ => {}
    }
    card.rf_set(path as u8, reg_reg18_addr, RFREG_MASK, rf_reg18)?;
    Ok(())
}

/// `_set_rxbb_bw`
pub(crate) fn set_rxbb_bw<L: Link>(card: &mut Card<L>, path: u32, bw: u32) -> Done<L> {
    let mut val: u32 = 0;
    card.rf_set(path as u8, RR_LUTWE2, RR_LUTWE2_RTXBW, 1)?;
    card.rf_set(path as u8, RR_LUTWA, RR_LUTWA_M2, 0xa)?;
    match bw {
        RTW89_CHANNEL_WIDTH_20 => {
            val = 0x1b;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            val = 0x13;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            val = 0xb;
        }
        _ => {
            val = 3;
        }
    }
    card.rf_set(path as u8, RR_LUTWD0, RR_LUTWD0_LB, val)?;
    card.rf_set(path as u8, RR_LUTWE2, RR_LUTWE2_RTXBW, 0)?;
    Ok(())
}

/// `_set_tia_bw`
pub(crate) fn set_tia_bw<L: Link>(card: &mut Card<L>, path: u32, bw: u32) -> Done<L> {
    if bw == RTW89_CHANNEL_WIDTH_160 {
        card.rf_set(path as u8, RR_RXBB2, RR_RXBB2_EBW, 0)?;
    } else {
        card.rf_set(path as u8, RR_RXBB2, RR_RXBB2_EBW, 2)?;
    }
    Ok(())
}

/// `_dack_s0`
pub(crate) fn dack_s0<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut done: bool = false;
    let mut ret: i32 = 0;
    txck_force(card, 0, true, DAC_160M)?;
    card.follow(&DACK_DEFS_S0)?;
    dack_reset(card, 0)?;
    card.bb_set(R_DCOF1, B_DCOF1_S, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        done = check_dack_done(card, true)?;
        Ok(done)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[0] = true;
    }
    card.bb_set(R_DCOF1, B_DCOF1_S, 0)?;
    txck_force(card, 0, false, DAC_960M)?;
    dack_backup_s0(card)?;
    dack_reload(card, RF_PATH_A)?;
    card.bb_set(R_P0_NRBW, B_P0_NRBW_DBG, 0)?;
    Ok(())
}

/// `_dack_s1`
pub(crate) fn dack_s1<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut done: bool = false;
    let mut ret: i32 = 0;
    txck_force(card, 1, true, DAC_160M)?;
    card.follow(&DACK_DEFS_S1)?;
    dack_reset(card, 1)?;
    card.bb_set(R_DACK1_K, B_DACK1_EN, 1)?;
    ret = card.poll(1, 0x2710, |card| {
        done = check_dack_done(card, false)?;
        Ok(done)
    })?;
    if ret != 0 {
        card.dack.msbk_timeout[0] = true;
    }
    card.bb_set(R_DACK1_K, B_DACK1_EN, 0)?;
    txck_force(card, 1, false, DAC_960M)?;
    dack_backup_s1(card)?;
    dack_reload(card, RF_PATH_B)?;
    card.bb_set(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0)?;
    Ok(())
}

/// `_rx_dck_fix_if_need`
pub(crate) fn rx_dck_fix_if_need<L: Link>(
    card: &mut Card<L>,
    path: u8,
    addr: u8,
    val_i_bs: u8,
    val_q_bs: u8,
    mut val_i: u8,
    mut val_q: u8,
) -> Done<L> {
    let th: u8 = 0xa;
    if ((val_i_bs as i32 - val_i as i32).wrapping_abs() as u32) < th as u32
        && ((val_q_bs as i32 - val_q as i32).wrapping_abs() as u32) <= th as u32
    {
        return Ok(());
    }
    if (val_i_bs as i32 - val_i as i32).wrapping_abs() as u32 > th as u32 {
        val_i = val_i_bs;
    }
    if (val_q_bs as i32 - val_q as i32).wrapping_abs() as u32 > th as u32 {
        val_q = val_q_bs;
    }
    rx_dck_value_rewrite(card, path, addr, val_i, val_q)?;
    Ok(())
}

/// `_rx_dck_toggle`
pub(crate) fn rx_dck_toggle<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut ret: i32 = 0;
    let mut val: u32 = 0;
    card.rf_set(path, RR_DCK, RR_DCK_LV, 0)?;
    card.rf_set(path, RR_DCK, RR_DCK_LV, 1)?;
    ret = card.poll(2, 0x7d0, |card| {
        val = card.rf_get(path, RR_DCK1, RR_DCK1_DONE)?;
        Ok(val != 0)
    })?;
    card.rf_set(path, RR_DCK, RR_DCK_LV, 0)?;
    Ok(())
}

/// `_dpk_bb_afe_restore`
pub(crate) fn dpk_bb_afe_restore<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    card.bb_set(R_P0_NRBW + ((path as u32) << 13), B_P0_NRBW_DBG, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A0 << path as u32, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A1 << path as u32, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A2 << path as u32, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A3 << path as u32, 0)?;
    card.bb_set(R_UPD_CLK + ((path as u32) << 13), MASKDWORD, 0)?;
    card.bb_set(R_P0_RXCK + ((path as u32) << 13), B_P0_TXCK_ALL, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A0 << path as u32, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A2 << path as u32, 0)?;
    Ok(())
}

/// `_dpk_bb_afe_setting`
pub(crate) fn dpk_bb_afe_setting<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kpath: u8,
) -> Done<L> {
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A0 << path, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A1 << path, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A2 << path, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A3 << path, 0)?;
    card.bb_set(R_UPD_CLK + (path << 13), MASKDWORD, 0xd801dffd)?;
    txck_force(card, path as u8, true, DAC_960M)?;
    rxck_force(card, path as u8, true, ADC_1920M)?;
    card.bb_set(R_P0_NRBW + (path << 13), B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_ANAPAR_PW15, MASKBYTE3, 0x1f)?;
    card.bb_set(R_ANAPAR_PW15, MASKBYTE3, 0x13)?;
    card.bb_set(R_ANAPAR, MASKHWORD, 1)?;
    card.bb_set(R_ANAPAR, MASKHWORD, 0x41)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A1 << path, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A3 << path, 1)?;
    Ok(())
}

/// `_dpk_bkup_kip`
pub(crate) fn dpk_bkup_kip<L: Link>(
    card: &mut Card<L>,
    reg: &[u32],
    reg_bkup: &mut [[u32; 7]],
    path: u8,
) -> Done<L> {
    for i in 0..7 {
        reg_bkup[path as usize][i as usize] =
            card.bb_get(reg[i as usize].wrapping_add((path as u32) << 8), MASKDWORD)?;
    }
    Ok(())
}

/// `_dpk_drf_direct_cntrl`
pub(crate) fn dpk_drf_direct_cntrl<L: Link>(
    card: &mut Card<L>,
    path: u8,
    is_bybb: bool,
) -> Done<L> {
    if is_bybb {
        card.rf_set(path, RR_BBDC, RR_BBDC_SEL, 1)?;
    } else {
        card.rf_set(path, RR_BBDC, RR_BBDC_SEL, 0)?;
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
pub(crate) fn dpk_init<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    card.dpk.bp[path as usize][kidx as usize].path_ok = 0;
    Ok(())
}

/// `_dpk_kip_pwr_clk_onoff`
pub(crate) fn dpk_kip_pwr_clk_onoff<L: Link>(card: &mut Card<L>, turn_on: bool) -> Done<L> {
    card.follow(if turn_on {
        &DPK_KIP_PWR_CLK_ON_DEFS
    } else {
        &DPK_KIP_PWR_CLK_OFF_DEFS
    })?;
    Ok(())
}

/// `_dpk_kip_restore`
pub(crate) fn dpk_kip_restore<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    dpk_one_shot(card, phy, path, D_KIP_RESTORE)?;
    dpk_kip_control_rfc(card, path as u8, false)?;
    dpk_txpwr_bb_force(card, path as u8, false)?;
    Ok(())
}

/// `_dpk_main`
pub(crate) fn dpk_main<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    gain: u8,
) -> Done<L, bool> {
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    let init_xdbm: u8 = 0xf;
    let mut is_fail: bool = false;
    dpk_kip_control_rfc(card, path as u8, false)?;
    rf_direct_cntrl(card, path, false)?;
    card.rf_set(path as u8, RR_BBDC, RFREG_MASK, 0x3ffd)?;
    dpk_rf_setting(card, gain, path, kidx)?;
    set_rx_dck(card, phy, path as u8, false)?;
    dpk_kip_pwr_clk_onoff(card, true)?;
    dpk_kip_preset_8852c(card, phy, path, kidx)?;
    dpk_txpwr_bb_force(card, path as u8, true)?;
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
    dpk_kip_control_rfc(card, path as u8, false)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_MASK, RF_RX)?;
    Ok(is_fail)
}

/// `_dpk_onoff`
pub(crate) fn dpk_onoff<L: Link>(card: &mut Card<L>, path: u32, off: bool) -> Done<L> {
    let mut val: u8 = 0;
    let kidx: u8 = card.dpk.cur_idx[path as usize];
    val =
        if card.dpk.is_dpk_enable && !off && card.dpk.bp[path as usize][kidx as usize].path_ok != 0
        {
            card.dpk.bp[path as usize][kidx as usize].mdpd_en
        } else {
            0
        };
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        B_DPD_MEN,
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
    reg_bkup: &[[u32; 7]],
    path: u8,
) -> Done<L> {
    for i in 0..7 {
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

/// `_rfk_backup_rf_reg`
pub(crate) fn rfk_backup_rf_reg<L: Link>(
    card: &mut Card<L>,
    backup_rf_reg_val: &mut [u32],
    rf_path: u8,
) -> Done<L> {
    for i in 0..7 {
        backup_rf_reg_val[i as usize] =
            card.rf_get(rf_path, BACKUP_RF_REGS[i as usize], RFREG_MASK)?;
    }
    Ok(())
}

/// `_rfk_restore_rf_reg`
pub(crate) fn rfk_restore_rf_reg<L: Link>(
    card: &mut Card<L>,
    backup_rf_reg_val: &[u32],
    rf_path: u8,
) -> Done<L> {
    for i in 0..7 {
        card.rf_set(
            rf_path,
            BACKUP_RF_REGS[i as usize],
            RFREG_MASK,
            backup_rf_reg_val[i as usize],
        )?;
    }
    Ok(())
}

/// `rtw8852c_disable_rxagc`
pub(crate) fn disable_rxagc<L: Link>(card: &mut Card<L>, path: u8, en_rxgac: u8) -> Done<L> {
    if path == 0 {
        card.bb_set(R_P0_AGC_CTL, B_P0_AGC_EN, en_rxgac as u32)?;
    } else {
        card.bb_set(R_P1_AGC_CTL, B_P1_AGC_EN, en_rxgac as u32)?;
    }
    Ok(())
}

/// `_iqk_afebb_restore`
pub(crate) fn iqk_afebb_restore<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    if path == 0 {
        card.follow(&IQK_AFEBB_RESTORE_DEFS_A)?
    } else {
        card.follow(&IQK_AFEBB_RESTORE_DEFS_B)?
    };
    disable_rxagc(card, path, 1)?;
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
    card.iqk.iqk_band[path as usize] = chan.band_type as u8;
    card.iqk.iqk_bw[path as usize] = chan.band_width as u8;
    card.iqk.iqk_ch[path as usize] = chan.channel;
    card.iqk.syn1to2 = 1;
    card.bb_set(R_IQKINF, B_IQKINF_VER, RTW8852C_IQK_VER)?;
    card.bb_set(
        R_IQKCH,
        B_IQKCH_BAND.wrapping_shl(path as u32 * 0x10),
        card.iqk.iqk_band[path as usize] as u32,
    )?;
    card.bb_set(
        R_IQKCH,
        B_IQKCH_BW.wrapping_shl(path as u32 * 0x10),
        card.iqk.iqk_bw[path as usize] as u32,
    )?;
    card.bb_set(
        R_IQKCH,
        B_IQKCH_CH.wrapping_shl(path as u32 * 0x10),
        card.iqk.iqk_ch[path as usize] as u32,
    )?;
    card.bb_set(R_IQKINF2, B_IQKINF2_NCTLV, RTW8852C_NCTL_VER)?;
    Ok(())
}

/// `_iqk_macbb_setting`
pub(crate) fn iqk_macbb_setting<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    card.rf_set(path, RR_BBDC, RR_BBDC_SEL, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A0 << path as u32, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A1 << path as u32, 0)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A2 << path as u32, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A3 << path as u32, 0)?;
    disable_rxagc(card, path, 0)?;
    card.bb_set(R_UPD_CLK | ((path as u32) << 13), MASKDWORD, 0xf801fffd)?;
    card.bb_set(R_UPD_CLK | ((path as u32) << 13), B_DPD_DIS, 1)?;
    card.bb_set(R_UPD_CLK | ((path as u32) << 13), B_DAC_VAL, 1)?;
    txck_force(card, path, true, DAC_960M)?;
    card.bb_set(R_UPD_CLK | ((path as u32) << 13), B_DPD_GDIS, 1)?;
    rxck_force(card, path, true, ADC_1920M)?;
    card.bb_set(R_UPD_CLK | ((path as u32) << 13), B_ACK_VAL, 2)?;
    card.bb_set(R_P0_NRBW | ((path as u32) << 13), B_P0_NRBW_DBG, 1)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x1f)?;
    card.bb_set(R_ANAPAR_PW15, B_ANAPAR_PW15, 0x13)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 1)?;
    card.bb_set(R_ANAPAR, B_ANAPAR_15, 0x41)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A1 << path as u32, 1)?;
    card.bb_set(R_ADC_FIFO, B_ADC_FIFO_A3 << path as u32, 1)?;
    Ok(())
}

/// `_iqk_preset`
pub(crate) fn iqk_preset<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut idx: u8 = 0;
    idx = 0;
    card.bb_set(
        R_COEF_SEL + ((path as u32) << 8),
        B_COEF_SEL_IQC,
        idx as u32,
    )?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G3, idx as u32)?;
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0x80)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x81ff010a)?;
    Ok(())
}

/// `_iqk_restore`
pub(crate) fn iqk_restore<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    let mut fail: bool = false;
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
    card.bb_set(R_NCTL_CFG, MASKDWORD, 0x1219 + ((path as u32) << 4))?;
    card.wait(0xc8)?;
    fail = iqk_check_cal(card, path, 0x12)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    card.bb_set(R_NCTL_RPT, MASKDWORD, 0)?;
    card.bb_set(R_KIP_SYSCFG, MASKDWORD, 0x80000000)?;
    card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 0)?;
    card.rf_set(path, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX)?;
    card.rf_set(path, RR_RSV1, RR_RSV1_RST, 1)?;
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
    for i in 0..8 {
        backup_bb_reg_val[i as usize] = card.bb_get(BACKUP_BB_REGS[i as usize], MASKDWORD)?;
    }
    Ok(())
}

/// `_rfk_restore_bb_reg`
pub(crate) fn rfk_restore_bb_reg<L: Link>(
    card: &mut Card<L>,
    backup_bb_reg_val: &[u32],
) -> Done<L> {
    for i in 0..8 {
        card.bb_set(
            BACKUP_BB_REGS[i as usize],
            MASKDWORD,
            backup_bb_reg_val[i as usize],
        )?;
    }
    Ok(())
}

/// `_tssi_get_6g_ofdm_group`
pub(crate) fn tssi_get_6g_ofdm_group<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, u32> {
    match ch as u32 {
        1..=5 => {
            return Ok(0);
        }
        6..=8 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0);
        }
        9..=13 => {
            return Ok(1);
        }
        14..=16 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 1);
        }
        17..=21 => {
            return Ok(2);
        }
        22..=24 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 2);
        }
        25..=29 => {
            return Ok(3);
        }
        33..=37 => {
            return Ok(4);
        }
        38..=40 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 4);
        }
        41..=45 => {
            return Ok(5);
        }
        46..=48 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 5);
        }
        49..=53 => {
            return Ok(6);
        }
        54..=56 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 6);
        }
        57..=61 => {
            return Ok(7);
        }
        65..=69 => {
            return Ok(8);
        }
        70..=72 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 8);
        }
        73..=77 => {
            return Ok(9);
        }
        78..=80 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 9);
        }
        81..=85 => {
            return Ok(0xa);
        }
        86..=88 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xa);
        }
        89..=93 => {
            return Ok(0xb);
        }
        97..=101 => {
            return Ok(0xc);
        }
        102..=104 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xc);
        }
        105..=109 => {
            return Ok(0xd);
        }
        110..=112 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xd);
        }
        113..=117 => {
            return Ok(0xe);
        }
        118..=120 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xe);
        }
        121..=125 => {
            return Ok(0xf);
        }
        129..=133 => {
            return Ok(0x10);
        }
        134..=136 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x10);
        }
        137..=141 => {
            return Ok(0x11);
        }
        142..=144 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x11);
        }
        145..=149 => {
            return Ok(0x12);
        }
        150..=152 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x12);
        }
        153..=157 => {
            return Ok(0x13);
        }
        161..=165 => {
            return Ok(0x14);
        }
        166..=168 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x14);
        }
        169..=173 => {
            return Ok(0x15);
        }
        174..=176 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x15);
        }
        177..=181 => {
            return Ok(0x16);
        }
        182..=184 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x16);
        }
        185..=189 => {
            return Ok(0x17);
        }
        193..=197 => {
            return Ok(0x18);
        }
        198..=200 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x18);
        }
        201..=205 => {
            return Ok(0x19);
        }
        206..=208 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x19);
        }
        209..=213 => {
            return Ok(0x1a);
        }
        214..=216 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x1a);
        }
        217..=221 => {
            return Ok(0x1b);
        }
        225..=229 => {
            return Ok(0x1c);
        }
        230..=232 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x1c);
        }
        233..=237 => {
            return Ok(0x1d);
        }
        238..=240 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x1d);
        }
        241..=245 => {
            return Ok(0x1e);
        }
        246..=248 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0x1e);
        }
        249..=253 => {
            return Ok(0x1f);
        }
        _ => {}
    }
    Ok(0)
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

/// `_tssi_get_6g_trim_group`
pub(crate) fn tssi_get_6g_trim_group<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, u32> {
    match ch as u32 {
        1..=13 => {
            return Ok(0);
        }
        14..=16 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0);
        }
        17..=29 => {
            return Ok(1);
        }
        33..=45 => {
            return Ok(2);
        }
        46..=48 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 2);
        }
        49..=61 => {
            return Ok(3);
        }
        65..=77 => {
            return Ok(4);
        }
        78..=80 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 4);
        }
        81..=93 => {
            return Ok(5);
        }
        97..=109 => {
            return Ok(6);
        }
        110..=112 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 6);
        }
        113..=125 => {
            return Ok(7);
        }
        129..=141 => {
            return Ok(8);
        }
        142..=144 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 8);
        }
        145..=157 => {
            return Ok(9);
        }
        161..=173 => {
            return Ok(0xa);
        }
        174..=176 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xa);
        }
        177..=189 => {
            return Ok(0xb);
        }
        193..=205 => {
            return Ok(0xc);
        }
        206..=208 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xc);
        }
        209..=221 => {
            return Ok(0xd);
        }
        225..=237 => {
            return Ok(0xe);
        }
        238..=240 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 0xe);
        }
        241..=253 => {
            return Ok(0xf);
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
        49..=51 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 2);
        }
        52..=64 => {
            return Ok(3);
        }
        100..=112 => {
            return Ok(4);
        }
        113..=115 => {
            return Ok(TSSI_EXTRA_GROUP_BIT | 4);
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

/// `_check_dack_done`
pub(crate) fn check_dack_done<L: Link>(card: &mut Card<L>, s0: bool) -> Done<L, bool> {
    if s0 {
        if card.bb_get(R_DACK_S0P0, B_DACK_S0P0_OK)? == 0
            || card.bb_get(R_DACK_S0P1, B_DACK_S0P1_OK)? == 0
            || card.bb_get(R_DACK_S0P2, B_DACK_S0P2_OK)? == 0
            || card.bb_get(R_DACK_S0P3, B_DACK_S0P3_OK)? == 0
        {
            return Ok(false);
        }
    } else {
        if card.bb_get(R_DACK_S1P0, B_DACK_S1P0_OK)? == 0
            || card.bb_get(R_DACK_S1P1, B_DACK_S1P1_OK)? == 0
            || card.bb_get(R_DACK_S1P2, B_DACK_S1P2_OK)? == 0
            || card.bb_get(R_DACK_S1P3, B_DACK_S1P3_OK)? == 0
        {
            return Ok(false);
        }
    }
    Ok(true)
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
        dack_reload_by_path(card, path, i)?;
    }
    Ok(())
}

/// `_dack_reset`
pub(crate) fn dack_reset<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    if path == 0 {
        card.follow(&DACK_RESET_DEFS_A)?
    } else {
        card.follow(&DACK_RESET_DEFS_B)?
    };
    Ok(())
}

/// `rtw8852c_txck_force`
pub(crate) fn txck_force<L: Link>(card: &mut Card<L>, path: u8, force: bool, ck: u32) -> Done<L> {
    card.bb_set(R_P0_RXCK | ((path as u32) << 13), B_P0_TXCK_ON, 0)?;
    if !force {
        return Ok(());
    }
    card.bb_set(R_P0_RXCK | ((path as u32) << 13), B_P0_TXCK_VAL, ck)?;
    card.bb_set(R_P0_RXCK | ((path as u32) << 13), B_P0_TXCK_ON, 1)?;
    Ok(())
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

/// `_rx_dck_value_rewrite`
pub(crate) fn rx_dck_value_rewrite<L: Link>(
    card: &mut Card<L>,
    path: u8,
    addr: u8,
    val_i: u8,
    val_q: u8,
) -> Done<L> {
    let mut ofst_val: u32 = 0;
    ofst_val = (((val_q as u32 >> 1) << 6) & RR_LUTWD0_MB) | ((val_i as u32 >> 1) & RR_LUTWD0_LB);
    card.rf_set(path, RR_LUTPLL, RR_CAL_RW, 1)?;
    card.rf_set(path, RR_RFC, RR_WCAL, 1)?;
    card.rf_set(path, RR_DCK, RR_DCK_FINE, 1)?;
    card.rf_set(path, RR_LUTWA, MASKBYTE0, addr as u32)?;
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, ofst_val)?;
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, ofst_val)?;
    card.rf_set(path, RR_DCK, RR_DCK_FINE, 0)?;
    card.rf_set(path, RR_RFC, RR_WCAL, 0)?;
    card.rf_set(path, RR_LUTPLL, RR_CAL_RW, 0)?;
    Ok(())
}

/// `rtw8852c_rxck_force`
pub(crate) fn rxck_force<L: Link>(card: &mut Card<L>, path: u8, force: bool, ck: u32) -> Done<L> {
    let mut def: &'static RxckDef = &RxckDef::NONE;
    card.bb_set(R_P0_RXCK | ((path as u32) << 13), B_P0_RXCK_ON, 0)?;
    if !force {
        return Ok(());
    }
    card.bb_set(R_P0_RXCK | ((path as u32) << 13), B_P0_RXCK_VAL, ck)?;
    card.bb_set(R_P0_RXCK | ((path as u32) << 13), B_P0_RXCK_ON, 1)?;
    match ck {
        ADC_480M => {
            def = &CK480M;
        }
        ADC_960M => {
            def = &CK960M;
        }
        _ => {
            def = &CK1920M;
        }
    }
    card.bb_set(R_P0_CFCH_BW0 | ((path as u32) << 8), B_P0_CFCH_CTL, def.ctl)?;
    card.bb_set(R_P0_CFCH_BW0 | ((path as u32) << 8), B_P0_CFCH_EN, def.en)?;
    card.bb_set(R_P0_CFCH_BW0 | ((path as u32) << 8), B_P0_CFCH_BW0, def.bw0)?;
    card.bb_set(R_P0_CFCH_BW1 | ((path as u32) << 8), B_P0_CFCH_BW1, def.bw1)?;
    card.bb_set(R_DRCK | ((path as u32) << 8), B_DRCK_MUL, def.mul)?;
    card.bb_set(R_ADCMOD | ((path as u32) << 8), B_ADCMOD_LP, def.lp)?;
    Ok(())
}

/// `_dpk_kip_control_rfc`
pub(crate) fn dpk_kip_control_rfc<L: Link>(
    card: &mut Card<L>,
    path: u8,
    ctrl_by_kip: bool,
) -> Done<L> {
    card.bb_set(
        R_UPD_CLK + ((path as u32) << 13),
        B_IQK_RFC_ON,
        u32::from(ctrl_by_kip),
    )?;
    Ok(())
}

/// `_dpk_one_shot`
pub(crate) fn dpk_one_shot<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    id: u32,
) -> Done<L, u8> {
    let mut dpk_cmd: u16 = 0;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    dpk_cmd = ((id << 8) | (0x19 + path * 0x12)) as u16;
    card.bb_set(R_NCTL_CFG, MASKDWORD, dpk_cmd as u32)?;
    ret = card.poll(0xa, 0x4e20, |card| {
        val = card.bb_get(0xbff8, MASKBYTE0)?;
        Ok(val == 0x55)
    })?;
    card.wait(0xa)?;
    card.bb_off(R_NCTL_N1, MASKBYTE0)?;
    if ret != 0 {
        return Ok(1);
    }
    Ok(0)
}

/// `_dpk_txpwr_bb_force`
pub(crate) fn dpk_txpwr_bb_force<L: Link>(card: &mut Card<L>, path: u8, force: bool) -> Done<L> {
    card.bb_set(
        R_TXPWRB + ((path as u32) << 13),
        B_TXPWRB_ON,
        u32::from(force),
    )?;
    card.bb_set(
        R_TXPWRB_H + ((path as u32) << 13),
        B_TXPWRB_RDY,
        u32::from(force),
    )?;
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
    let mut step: u8 = 0;
    let mut tmp_dbm: u8 = init_xdbm;
    let mut tmp_gl_idx: u8 = 0;
    let mut tmp_rxbb: u8 = 0;
    let mut goout: u8 = 0;
    let mut agc_cnt: u8 = 0;
    let mut pas: u32 = 0;
    let mut dgain: u16 = 0;
    let mut is_fail: bool = false;
    let mut limit: i32 = 0xc8;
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
                    pas = dpk_pas_read(card, true)?;
                    if pas == DPK_PAS_LT && tmp_gl_idx > 0 {
                        step = 3;
                    } else if pas == DPK_PAS_GT && tmp_gl_idx == 0 {
                        step = 2;
                    } else if tmp_gl_idx >= 7 {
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
                    dpk_kip_control_rfc(card, path as u8, false)?;
                    tmp_rxbb = card.rf_get(path as u8, RR_MOD, RR_MOD_M_RXBB)? as u8;
                    if tmp_rxbb as u32 + tmp_gl_idx as u32 > 0x1f {
                        tmp_rxbb = 0x1f;
                    } else {
                        tmp_rxbb = (tmp_rxbb as u32 + tmp_gl_idx as u32) as u8;
                    }
                    card.rf_set(path as u8, RR_MOD, RR_MOD_M_RXBB, tmp_rxbb as u32)?;
                    dpk_kip_control_rfc(card, path as u8, true)?;
                    goout = 1;
                }
                _ => {
                    goout = 1;
                }
            }
        }
        if !(goout == 0 && agc_cnt < 6 && {
            limit = limit.wrapping_sub(1);
            limit
        } > 0)
        {
            break;
        }
    }
    Ok(u8::from(is_fail))
}

/// `_dpk_idl_mpa`
pub(crate) fn dpk_idl_mpa<L: Link>(card: &mut Card<L>, phy: u32, path: u32, kidx: u8) -> Done<L> {
    let mut cnt: u8 = 0;
    let mut ov_flag: u8 = 0;
    let mut dpk_sync: u32 = 0;
    card.bb_set(R_LDL_NORM, B_LDL_NORM_MA, 1)?;
    if card.bb_get(R_DPK_MPA, B_DPK_MPA_T2)? == 1 {
        dpk_set_mdpd_para(card, 2)?;
    } else if card.bb_get(R_DPK_MPA, B_DPK_MPA_T1)? == 1 {
        dpk_set_mdpd_para(card, 1)?;
    } else if card.bb_get(R_DPK_MPA, B_DPK_MPA_T0)? == 1 {
        dpk_set_mdpd_para(card, 0)?;
    } else if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_5
        || card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_10
        || card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_20
    {
        dpk_set_mdpd_para(card, 2)?;
    } else if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_40
        || card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_80
    {
        dpk_set_mdpd_para(card, 1)?;
    } else {
        dpk_set_mdpd_para(card, 0)?;
    }
    card.bb_set(R_DPK_IDL, B_DPK_IDL, 0)?;
    card.wait(0x3e8)?;
    dpk_one_shot(card, phy, path, D_MDPK_IDL)?;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0)?;
    dpk_sync = card.bb_get(R_RPT_COM, MASKDWORD)?;
    card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0xf)?;
    ov_flag = card.bb_get(R_RPT_COM, B_PRT_COM_SYNERR)? as u8;
    cnt = 0;
    while cnt < 5 && ov_flag == 1 {
        dpk_one_shot(card, phy, path, D_MDPK_IDL)?;
        card.bb_set(R_KIP_RPT1, B_KIP_RPT1_SEL, 0xf)?;
        ov_flag = card.bb_get(R_RPT_COM, B_PRT_COM_SYNERR)? as u8;
        cnt = (cnt as u32 + 1) as u8;
    }
    if ov_flag != 0 {
        dpk_set_mdpd_para(card, 2)?;
        dpk_one_shot(card, phy, path, D_MDPK_IDL)?;
    }
    Ok(())
}

/// `_dpk_kip_preset_8852c`
pub(crate) fn dpk_kip_preset_8852c<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
) -> Done<L> {
    {
        let v70 = card.rf_get(path as u8, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_KIP_MOD, B_KIP_MOD, v70)?
    };
    if card.hal.cv == 0 {
        card.bb_set(
            (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
            B_DPD_SEL,
            1,
        )?;
    } else {
        card.bb_set(
            (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
            B_DPD_SEL,
            0xc,
        )?;
    }
    dpk_kip_control_rfc(card, path as u8, true)?;
    card.bb_set(R_COEF_SEL + (path << 8), B_COEF_SEL_MDPD, kidx as u32)?;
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
        let v71 = dpk_order_convert(card)? as u32;
        card.bb_set(
            (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
            B_DPD_ORDER,
            v71,
        )?
    };
    card.dpk.bp[path as usize][kidx as usize].mdpd_en =
        1u32.wrapping_shl(card.dpk.cur_k_set as u32) as u8;
    card.dpk.bp[path as usize][kidx as usize].path_ok = 1;
    card.bb_set(
        (R_DPD_CH0A + (path << 8)) + ((kidx as u32) << 2),
        B_DPD_MEN,
        card.dpk.bp[path as usize][kidx as usize].mdpd_en as u32,
    )?;
    dpk_gain_normalize_8852c(card, phy, path, kidx, false)?;
    Ok(())
}

/// `_dpk_para_query`
pub(crate) fn dpk_para_query<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    let mut para: u32 = 0;
    para = card.bb_get(
        DPK_PAR_REGS[kidx as usize][card.dpk.cur_k_set as usize].wrapping_add(path << 8),
        MASKDWORD,
    )?;
    card.dpk.bp[path as usize][kidx as usize].txagc_dpk = ((para & _DPK_PARA_TXAGC) >> 10) as u8;
    card.dpk.bp[path as usize][kidx as usize].ther_dpk = ((para & _DPK_PARA_THER) >> 26) as u8;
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
        card.rf_set(path as u8, RR_MOD, RFREG_MASK, 0x50121)?;
        card.rf_set(path as u8, RR_MOD_V1, RR_MOD_MASK, RF_DPK)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_ATTC, 2)?;
        card.rf_set(path as u8, RR_RXBB, RR_RXBB_ATTR, 4)?;
        card.rf_set(path as u8, RR_LUTDBG, RR_LUTDBG_TIA, 1)?;
        card.rf_set(path as u8, RR_TIA, RR_TIA_N6, 1)?;
    } else {
        card.rf_set(path as u8, RR_MOD, RFREG_MASK, 0x50101)?;
        card.rf_set(path as u8, RR_MOD_V1, RR_MOD_MASK, RF_DPK)?;
        if card.dpk.bp[path as usize][kidx as usize].band == RTW89_BAND_6G
            && card.dpk.bp[path as usize][kidx as usize].ch >= 0xa1
        {
            card.rf_set(path as u8, RR_IQGEN, RR_IQGEN_BIAS, 8)?;
        }
        card.rf_set(path as u8, RR_LOGEN, RR_LOGEN_RPT, 0xd)?;
        card.rf_set(path as u8, RR_TXAC, RR_TXAC_IQG, 8)?;
        card.rf_set(path as u8, RR_RXA2, RR_RXA2_ATT, 0)?;
        card.rf_set(path as u8, RR_TXIQK, RR_TXIQK_ATT2, 3)?;
        card.rf_set(path as u8, RR_LUTDBG, RR_LUTDBG_TIA, 1)?;
        card.rf_set(path as u8, RR_TIA, RR_TIA_N6, 1)?;
        if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_160 {
            card.rf_set(path as u8, RR_RXBB2, RR_RXBB2_EBW, 0)?;
        }
    }
    Ok(())
}

/// `_dpk_tpg_sel`
pub(crate) fn dpk_tpg_sel<L: Link>(card: &mut Card<L>, path: u32, kidx: u8) -> Done<L> {
    if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_160 {
        card.bb_set(R_TPG_MOD, B_TPG_MOD_F, 3)?;
        card.bb_set(R_TPG_SEL, MASKDWORD, 0x180ff30)?;
    } else if card.dpk.bp[path as usize][kidx as usize].bw == RTW89_CHANNEL_WIDTH_80 {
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

/// `_rf_direct_cntrl`
pub(crate) fn rf_direct_cntrl<L: Link>(card: &mut Card<L>, path: u32, is_bybb: bool) -> Done<L> {
    if is_bybb {
        card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 1)?;
    } else {
        card.rf_set(path as u8, RR_RSV1, RR_RSV1_RST, 0)?;
    }
    Ok(())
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

/// `_iqk_by_path`
pub(crate) fn iqk_by_path<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    iqk_txk_setting(card, path)?;
    card.iqk.lok_fail[path as usize] = iqk_lok(card, phy_idx, path)?;
    if card.iqk.is_nbiqk {
        card.iqk.iqk_tx_fail[0][path as usize] = iqk_nbtxk(card, phy_idx, path)?;
    } else {
        card.iqk.iqk_tx_fail[0][path as usize] = txk_group_sel(card, phy_idx, path)?;
    }
    iqk_rxk_setting(card, path)?;
    if card.iqk.is_nbiqk {
        card.iqk.iqk_rx_fail[0][path as usize] = iqk_nbrxk(card, phy_idx, path)?;
    } else {
        card.iqk.iqk_rx_fail[0][path as usize] = rxk_group_sel(card, phy_idx, path)?;
    }
    iqk_info_iqk(card, phy_idx, path)?;
    Ok(())
}

/// `_dack_reload_by_path`
pub(crate) fn dack_reload_by_path<L: Link>(card: &mut Card<L>, path: u32, index: u8) -> Done<L> {
    let mut idx_offset: u32 = 0;
    let mut path_offset: u32 = 0;
    let mut val32: u32 = 0;
    let mut offset: u32 = 0;
    let mut addr: u32 = 0;
    idx_offset = if index == 0 { 0 } else { 0x14 };
    path_offset = if path == RF_PATH_A { 0 } else { 0x28 };
    offset = idx_offset.wrapping_add(path_offset);
    card.follow(&DACK_RELOAD_DEFS)?;
    val32 = 0;
    for i in 0..4 {
        val32 |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 0xc) as usize]
            as u32)
            << i as u32 * 8;
    }
    addr = 0xc200u32.wrapping_add(offset);
    card.bb_write(addr, val32)?;
    val32 = 0;
    for i in 0..4 {
        val32 |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 8) as usize] as u32)
            << i as u32 * 8;
    }
    addr = 0xc204u32.wrapping_add(offset);
    card.bb_write(addr, val32)?;
    val32 = 0;
    for i in 0..4 {
        val32 |= (card.dack.msbk_d[path as usize][index as usize][(i as u32 + 4) as usize] as u32)
            << i as u32 * 8;
    }
    addr = 0xc208u32.wrapping_add(offset);
    card.bb_write(addr, val32)?;
    val32 = 0;
    for i in 0..4 {
        val32 |=
            (card.dack.msbk_d[path as usize][index as usize][i as usize] as u32) << i as u32 * 8;
    }
    addr = 0xc20cu32.wrapping_add(offset);
    card.bb_write(addr, val32)?;
    val32 = ((card.dack.biask_d[path as usize][index as usize] as u32) << 22)
        | ((card.dack.dadck_d[path as usize][index as usize] as u32) << 14);
    addr = 0xc210u32.wrapping_add(offset);
    card.bb_write(addr, val32)?;
    card.bb_on(addr, 1)?;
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
    card.bb_off(R_KIP_RPT1, B_KIP_RPT1_SEL)?;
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
    card.bb_set(R_DPK_GL + (path << 8), B_DPK_GL_A1, 0)?;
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
    dpk_kip_control_rfc(card, path as u8, false)?;
    {
        let v72 = card.rf_get(path as u8, RR_MOD, RFREG_MASK)?;
        card.bb_set(R_KIP_MOD, B_KIP_MOD, v72)?
    };
    dpk_kip_control_rfc(card, path as u8, true)?;
    dpk_one_shot(card, phy, path, D_RXAGC)?;
    Ok(dpk_sync_check(card, path, kidx)?)
}

/// `_dpk_lbk_rxiqk`
pub(crate) fn dpk_lbk_rxiqk<L: Link>(card: &mut Card<L>, phy: u32, path: u32) -> Done<L> {
    let mut cur_rxbb: u8 = 0;
    let mut rf_11: u32 = 0;
    let mut reg_81cc: u32 = 0;
    card.bb_set(R_DPD_V1 + (path << 8), B_DPD_LBK, 1)?;
    card.bb_set(R_MDPK_RX_DCK, B_MDPK_RX_DCK_EN, 1)?;
    dpk_kip_control_rfc(card, path as u8, false)?;
    cur_rxbb = card.rf_get(path as u8, RR_MOD, RR_MOD_M_RXBB)? as u8;
    rf_11 = card.rf_get(path as u8, RR_TXIG, RFREG_MASK)?;
    reg_81cc = card.bb_get(R_KIP_IQP + (path << 8), B_KIP_IQP_SW)?;
    card.rf_set(path as u8, RR_TXIG, RR_TXIG_GR0, 0)?;
    card.rf_set(path as u8, RR_TXIG, RR_TXIG_GR1, 3)?;
    card.rf_set(path as u8, RR_TXIG, RR_TXIG_TG, 0xd)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_M_RXBB, 0x1f)?;
    card.bb_set(R_KIP_IQP + (path << 8), B_KIP_IQP_IQSW, 0x12)?;
    card.bb_set(R_KIP_IQP + (path << 8), B_KIP_IQP_SW, 3)?;
    dpk_kip_control_rfc(card, path as u8, true)?;
    card.bb_set(R_IQK_DIF4, MASKDWORD, RX_TONE_IDX)?;
    dpk_one_shot(card, phy, path, LBK_RXIQK)?;
    dpk_kip_control_rfc(card, path as u8, false)?;
    card.rf_set(path as u8, RR_TXIG, RFREG_MASK, rf_11)?;
    card.rf_set(path as u8, RR_MOD, RR_MOD_M_RXBB, cur_rxbb as u32)?;
    card.bb_set(R_KIP_IQP + (path << 8), B_KIP_IQP_SW, reg_81cc)?;
    card.bb_set(R_MDPK_RX_DCK, B_MDPK_RX_DCK_EN, 0)?;
    card.bb_set(R_KPATH_CFG, B_KPATH_CFG_ED, 0)?;
    card.bb_set(R_LOAD_COEF + (path << 8), B_LOAD_COEF_DI, 1)?;
    dpk_kip_control_rfc(card, path as u8, true)?;
    Ok(())
}

/// `_dpk_pas_read`
pub(crate) fn dpk_pas_read<L: Link>(card: &mut Card<L>, is_check: bool) -> Done<L, u32> {
    let mut val1_i: u32 = 0;
    let mut val1_q: u32 = 0;
    let mut val2_i: u32 = 0;
    let mut val2_q: u32 = 0;
    let mut val1_sqrt_sum: u32 = 0;
    let mut val2_sqrt_sum: u32 = 0;
    card.bb_set(R_KIP_RPT1, MASKBYTE2, 6)?;
    card.bb_set(R_DPK_CFG2, B_DPK_CFG2_ST, 0)?;
    card.bb_set(R_DPK_CFG3, MASKBYTE2, 8)?;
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
    val1_sqrt_sum = val1_i
        .wrapping_mul(val1_i)
        .wrapping_add(val1_q.wrapping_mul(val1_q));
    val2_sqrt_sum = val2_i
        .wrapping_mul(val2_i)
        .wrapping_add(val2_q.wrapping_mul(val2_q));
    if val1_sqrt_sum < val2_sqrt_sum {
        return Ok(DPK_PAS_LT);
    } else if val1_sqrt_sum >= val2_sqrt_sum.wrapping_mul(8) / 5 {
        return Ok(DPK_PAS_GT);
    } else {
        return Ok(DPK_PAS_NOR);
    }
    Ok(0)
}

/// `_dpk_set_mdpd_para`
pub(crate) fn dpk_set_mdpd_para<L: Link>(card: &mut Card<L>, order: u8) -> Done<L> {
    let mut order_tbls: [&[Reg5Def]; 4] = [
        &DPK_MDPD_ORDER0_DEFS,
        &DPK_MDPD_ORDER1_DEFS,
        &DPK_MDPD_ORDER2_DEFS,
        &DPK_MDPD_ORDER3_DEFS,
    ];
    if order >= 4 {
        return Ok(());
    }
    card.follow(order_tbls[order as usize])?;
    Ok(())
}

/// `_dpk_kset_query`
pub(crate) fn dpk_kset_query<L: Link>(card: &mut Card<L>, path: u32) -> Done<L> {
    card.bb_set(R_KIP_RPT + (path << 8), B_KIP_RPT_SEL, 0x10)?;
    card.dpk.cur_k_set = card
        .bb_get(R_RPT_PER + (path << 8), 0xe0000000)?
        .wrapping_sub(1) as u8;
    if card.dpk.cur_k_set >= 4 {
        card.dpk.cur_k_set = 2;
    }
    Ok(())
}

/// `_dpk_gain_normalize_8852c`
pub(crate) fn dpk_gain_normalize_8852c<L: Link>(
    card: &mut Card<L>,
    phy: u32,
    path: u32,
    kidx: u8,
    is_execute: bool,
) -> Done<L> {
    if is_execute {
        card.bb_set(R_DPK_GN + (path << 8), B_DPK_GN_AG, 0x200)?;
        card.bb_set(R_DPK_GN + (path << 8), B_DPK_GN_EN, 3)?;
        dpk_one_shot(card, phy, path, D_GAIN_NORM)?;
    } else {
        card.bb_set(
            DPK_PAR_REGS[kidx as usize][card.dpk.cur_k_set as usize].wrapping_add(path << 8),
            0x7f,
            0x5b,
        )?;
    }
    card.dpk.bp[path as usize][kidx as usize].gs = card.bb_get(
        DPK_PAR_REGS[kidx as usize][card.dpk.cur_k_set as usize].wrapping_add(path << 8),
        0x7f,
    )? as u8;
    Ok(())
}

/// `_dpk_order_convert`
pub(crate) fn dpk_order_convert<L: Link>(card: &mut Card<L>) -> Done<L, u8> {
    let val32: u32 = card.bb_get(R_LDL_NORM, B_LDL_NORM_OP)?;
    let mut val: u8 = 0;
    match val32 {
        0 => {
            val = 6;
        }
        1 => {
            val = 2;
        }
        2 => {
            val = 0;
        }
        3 => {
            val = 7;
        }
        _ => {
            val = 0xff;
        }
    }
    Ok(val)
}

/// `_iqk_info_iqk`
pub(crate) fn iqk_info_iqk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    let mut flag: bool = false;
    flag = card.iqk.lok_cor_fail[0][path as usize];
    card.bb_set(R_IQKINF, B_IQKINF_FCOR << path as u32 * 4, u32::from(flag))?;
    flag = card.iqk.lok_fin_fail[0][path as usize];
    card.bb_set(R_IQKINF, B_IQKINF_FFIN << path as u32 * 4, u32::from(flag))?;
    flag = card.iqk.iqk_tx_fail[0][path as usize];
    card.bb_set(R_IQKINF, B_IQKINF_FTX << path as u32 * 4, u32::from(flag))?;
    flag = card.iqk.iqk_rx_fail[0][path as usize];
    card.bb_set(R_IQKINF, B_IQKINF_F_RX << path as u32 * 4, u32::from(flag))?;
    tmp = card.bb_get(R_IQK_RES + ((path as u32) << 8), MASKDWORD)?;
    card.iqk.bp_iqkenable[path as usize] = tmp;
    tmp = card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)?;
    card.iqk.bp_txkresult[path as usize] = tmp;
    tmp = card.bb_get(R_RXIQC + ((path as u32) << 8), MASKDWORD)?;
    card.iqk.bp_rxkresult[path as usize] = tmp;
    card.bb_set(R_IQKINF2, B_IQKINF2_KCNT, card.iqk.iqk_times as u32)?;
    tmp = card.bb_get(R_IQKINF, B_IQKINF_FAIL << path as u32 * 4)?;
    if tmp != 0 {
        card.iqk.iqk_fail_cnt = card.iqk.iqk_fail_cnt.wrapping_add(1);
    }
    card.bb_set(
        R_IQKINF2,
        B_IQKINF2_FCNT << path as u32 * 4,
        card.iqk.iqk_fail_cnt,
    )?;
    Ok(())
}

/// `_iqk_lok`
pub(crate) fn iqk_lok<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut tmp_id: u8 = 0;
    let mut fail: bool = false;
    let mut tmp: bool = false;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, IQK_DF4_TXT_8_25MHZ)?;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 6)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
            tmp_id = 1;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 6)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
            tmp_id = 2;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 6)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
            tmp_id = 2;
        }
        _ => {}
    }
    tmp = iqk_one_shot(card, phy_idx, path, tmp_id)?;
    card.iqk.lok_cor_fail[0][path as usize] = tmp;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x1b)?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x1b)?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x1b)?;
        }
        _ => {}
    }
    tmp = iqk_one_shot(card, phy_idx, path, 5)?;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 6)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
            tmp_id = 3;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 6)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
            tmp_id = 4;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 6)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 9)?;
            tmp_id = 4;
        }
        _ => {}
    }
    tmp = iqk_one_shot(card, phy_idx, path, tmp_id)?;
    card.iqk.lok_fin_fail[0][path as usize] = tmp;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_5G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x1b)?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x1b)?;
        }
        _ => {
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, 0x12)?;
            card.bb_set(R_KIP_IQP + ((path as u32) << 8), B_KIP_IQP_IQSW, 0x1b)?;
        }
    }
    tmp = iqk_one_shot(card, phy_idx, path, 5)?;
    fail = lok_finetune_check(card, path)?;
    Ok(fail)
}

/// `_iqk_nbrxk`
pub(crate) fn iqk_nbrxk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut fail: bool = false;
    let mut tmp: u32 = 0;
    let mut bkrf0: u32 = 0;
    let gp: u8 = 2;
    bkrf0 = card.rf_get(path, RR_MOD, RR_MOD_NBW)?;
    if path == 1 {
        card.rf_set(1, RR_IQKPLL, RR_IQKPLL_MOD, 3)?;
        tmp = card.rf_get(1, RR_CHTR, RR_CHTR_MOD)?;
        card.rf_set(1, RR_RSV4, RR_RSV4_AGH, tmp)?;
        tmp = card.rf_get(1, RR_CHTR, RR_CHTR_TXRX)?;
        card.rf_set(1, RR_RSV4, RR_RSV4_PLLCH, tmp)?;
    }
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_5G => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
            card.rf_set(path, RR_MOD, RR_MOD_NBW, 0)?;
            card.rf_set(path, RR_RXAE, RR_RXAE_IQKMOD, 8)?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
            card.rf_set(path, RR_MOD, RR_MOD_NBW, 0)?;
            card.rf_set(path, RR_RXAE, RR_RXAE_IQKMOD, 9)?;
        }
        _ => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
            card.rf_set(path, RR_MOD, RR_MOD_NBW, 0)?;
            card.rf_set(path, RR_RXG, RR_RXG_IQKMOD, 9)?;
        }
    }
    card.wait(0xa)?;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_5G => {
            card.rf_set(path, RR_MOD, RR_MOD_M_RXG, RXK_A_IDXRXGAIN[gp as usize])?;
            card.rf_set(path, RR_RXA2, RR_RXA2_IATT, RXK_A_IDXATTC2[gp as usize])?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_MOD, RR_MOD_M_RXG, RXK_A6_IDXRXGAIN[gp as usize])?;
            card.rf_set(path, RR_RXA2, RR_RXA2_IATT, RXK_A6_IDXATTC2[gp as usize])?;
        }
        _ => {
            card.rf_set(path, RR_MOD, RR_MOD_M_RXG, RXK_G_IDXRXGAIN[gp as usize])?;
            card.rf_set(path, RR_RXBB, RR_RXBB_VOBUF, RXK_G_IDXATTC2[gp as usize])?;
        }
    }
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL, 1)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SET, 0)?;
    card.bb_set(
        R_CFIR_LUT + ((path as u32) << 8),
        B_CFIR_LUT_GP_V1,
        gp as u32,
    )?;
    fail = iqk_one_shot(card, phy_idx, path, 8)?;
    if path == 1 {
        card.rf_set(path, RR_IQKPLL, RR_IQKPLL_MOD, 0)?;
    }
    card.rf_set(path, RR_MOD, RR_MOD_NBW, bkrf0)?;
    if fail {
        card.iqk.nb_rxcfir[path as usize] =
            card.bb_get(R_RXIQC + ((path as u32) << 8), MASKDWORD)? | 2;
    } else {
        card.iqk.nb_rxcfir[path as usize] = 0x40000002;
    }
    card.iqk.is_wb_rxiqk[path as usize] = false;
    Ok(fail)
}

/// `_iqk_nbtxk`
pub(crate) fn iqk_nbtxk<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut fail: bool = false;
    let gp: u8 = 2;
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_2G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, TXK_G_POWER_RANGE[gp as usize])?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, TXK_G_TRACK_RANGE[gp as usize])?;
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, TXK_G_GAIN_BB[gp as usize])?;
            card.bb_set(
                R_KIP_IQP + ((path as u32) << 8),
                MASKDWORD,
                TXK_G_ITQT[gp as usize],
            )?;
        }
        RTW89_BAND_5G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, TXK_A_POWER_RANGE[gp as usize])?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, TXK_A_TRACK_RANGE[gp as usize])?;
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, TXK_A_GAIN_BB[gp as usize])?;
            card.bb_set(
                R_KIP_IQP + ((path as u32) << 8),
                MASKDWORD,
                TXK_A_ITQT[gp as usize],
            )?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, TXK_A6_POWER_RANGE[gp as usize])?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, TXK_A6_TRACK_RANGE[gp as usize])?;
            card.rf_set(path, RR_TXIG, RR_TXIG_TG, TXK_A6_GAIN_BB[gp as usize])?;
            card.bb_set(
                R_KIP_IQP + ((path as u32) << 8),
                MASKDWORD,
                TXK_A6_ITQT[gp as usize],
            )?;
        }
        _ => {}
    }
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL, 1)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SET, 1)?;
    card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G2, 0)?;
    card.bb_set(
        R_CFIR_LUT + ((path as u32) << 8),
        B_CFIR_LUT_GP,
        gp as u32 + 1,
    )?;
    card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0xb)?;
    card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
    fail = iqk_one_shot(card, phy_idx, path, 9)?;
    if !fail {
        card.iqk.nb_txcfir[path as usize] =
            card.bb_get(R_TXIQC + ((path as u32) << 8), MASKDWORD)? | 2;
    } else {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
    }
    card.iqk.is_wb_txiqk[path as usize] = false;
    Ok(fail)
}

/// `_iqk_rxk_setting`
pub(crate) fn iqk_rxk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    if path == 0 {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x101)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x202)?;
    }
    match card.iqk.iqk_bw[path as usize] as u32 {
        RTW89_CHANNEL_WIDTH_20 | RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set(R_UPD_CLK + ((path as u32) << 13), B_DPD_GDIS, 1)?;
            rxck_force(card, path, true, ADC_480M)?;
            card.bb_set(R_UPD_CLK + ((path as u32) << 13), B_ACK_VAL, 0)?;
            card.rf_set(path, RR_RXBB2, RR_RXBB2_CKT, 1)?;
            card.bb_set(R_P0_NRBW + ((path as u32) << 13), B_P0_NRBW_DBG, 1)?;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(R_UPD_CLK + ((path as u32) << 13), B_DPD_GDIS, 1)?;
            rxck_force(card, path, true, ADC_960M)?;
            card.bb_set(R_UPD_CLK + ((path as u32) << 13), B_ACK_VAL, 1)?;
            card.rf_set(path, RR_RXBB2, RR_RXBB2_CKT, 1)?;
            card.bb_set(R_P0_NRBW + ((path as u32) << 13), B_P0_NRBW_DBG, 1)?;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            card.bb_set(R_UPD_CLK + ((path as u32) << 13), B_DPD_GDIS, 1)?;
            rxck_force(card, path, true, ADC_1920M)?;
            card.bb_set(R_UPD_CLK + ((path as u32) << 13), B_ACK_VAL, 2)?;
            card.rf_set(path, RR_RXBB2, RR_RXBB2_CKT, 1)?;
            card.bb_set(R_P0_NRBW + ((path as u32) << 13), B_P0_NRBW_DBG, 1)?;
        }
        _ => {}
    }
    card.follow(&IQK_RXK_CFG_DEFS)?;
    if path == 0 {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x1101)?;
    } else {
        card.bb_set(R_ADC_FIFO, B_ADC_FIFO_RXK, 0x2202)?;
    }
    Ok(())
}

/// `_iqk_txk_setting`
pub(crate) fn iqk_txk_setting<L: Link>(card: &mut Card<L>, path: u8) -> Done<L> {
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_5G => {
            card.rf_set(path, RR_TXATANK, RR_TXATANK_LBSW2, 0)?;
            card.rf_set(path, RR_TXPOW, RR_TXPOW_TXAS, 1)?;
            card.rf_set(path, RR_TXA2, RR_TXA2_LDO, 0xf)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EXT, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_MOD, RFREG_MASK, 0x403e0 | card.iqk.syn1to2)?;
            card.wait(0xa)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, 0)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, 6)?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_TXATANK, RR_TXATANK_LBSW2, 0)?;
            card.rf_set(path, RR_TXPOW, RR_TXPOW_TXAS, 1)?;
            card.rf_set(path, RR_TXA2, RR_TXA2_LDO, 0xf)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EXT, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_MOD, RFREG_MASK, 0x403e0 | card.iqk.syn1to2)?;
            card.wait(0xa)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, 0)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, 6)?;
        }
        _ => {
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT2, 0)?;
            card.rf_set(path, RR_TXG1, RR_TXG1_ATT1, 0)?;
            card.rf_set(path, RR_TXG2, RR_TXG2_ATT0, 1)?;
            card.rf_set(path, RR_TXA2, RR_TXA2_LDO, 0xf)?;
            card.rf_set(path, RR_TXGA, RR_TXGA_LOK_EXT, 0)?;
            card.rf_set(path, RR_LUTWE, RR_LUTWE_LOK, 1)?;
            card.rf_set(path, RR_MOD, RFREG_MASK, 0x403e0 | card.iqk.syn1to2)?;
            card.wait(0xa)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR0, 0)?;
            card.rf_set(path, RR_TXIG, RR_TXIG_GR1, 6)?;
        }
    }
    Ok(())
}

/// `_rxk_group_sel`
pub(crate) fn rxk_group_sel<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut fail: bool = false;
    let mut tmp: u32 = 0;
    let mut bkrf0: u32 = 0;
    bkrf0 = card.rf_get(path, RR_MOD, RR_MOD_NBW)?;
    if path == 1 {
        card.rf_set(1, RR_IQKPLL, RR_IQKPLL_MOD, 3)?;
        tmp = card.rf_get(1, RR_CHTR, RR_CHTR_MOD)?;
        card.rf_set(1, RR_RSV4, RR_RSV4_AGH, tmp)?;
        tmp = card.rf_get(1, RR_CHTR, RR_CHTR_TXRX)?;
        card.rf_set(1, RR_RSV4, RR_RSV4_PLLCH, tmp)?;
    }
    match card.iqk.iqk_band[path as usize] as u32 {
        RTW89_BAND_5G => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
            card.rf_set(path, RR_MOD, RR_MOD_NBW, 0)?;
            card.rf_set(path, RR_RXAE, RR_RXAE_IQKMOD, 8)?;
        }
        RTW89_BAND_6G => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
            card.rf_set(path, RR_MOD, RR_MOD_NBW, 0)?;
            card.rf_set(path, RR_RXAE, RR_RXAE_IQKMOD, 9)?;
        }
        _ => {
            card.rf_set(path, RR_MOD, RR_MOD_MASK, 0xc)?;
            card.rf_set(path, RR_MOD, RR_MOD_NBW, 0)?;
            card.rf_set(path, RR_RXG, RR_RXG_IQKMOD, 9)?;
        }
    }
    card.wait(0xa)?;
    for gp in 0..4 {
        match card.iqk.iqk_band[path as usize] as u32 {
            RTW89_BAND_5G => {
                card.rf_set(path, RR_MOD, RR_MOD_M_RXG, RXK_A_IDXRXGAIN[gp as usize])?;
                card.rf_set(path, RR_RXA2, RR_RXA2_IATT, RXK_A_IDXATTC2[gp as usize])?;
            }
            RTW89_BAND_6G => {
                card.rf_set(path, RR_MOD, RR_MOD_M_RXG, RXK_A6_IDXRXGAIN[gp as usize])?;
                card.rf_set(path, RR_RXA2, RR_RXA2_IATT, RXK_A6_IDXATTC2[gp as usize])?;
            }
            _ => {
                card.rf_set(path, RR_MOD, RR_MOD_M_RXG, RXK_G_IDXRXGAIN[gp as usize])?;
                card.rf_set(path, RR_RXBB, RR_RXBB_VOBUF, RXK_G_IDXATTC2[gp as usize])?;
            }
        }
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SET, 0)?;
        card.bb_set(
            R_CFIR_LUT + ((path as u32) << 8),
            B_CFIR_LUT_GP_V1,
            gp as u32,
        )?;
        fail = iqk_one_shot(card, phy_idx, path, 8)?;
    }
    if path == 1 {
        card.rf_set(path, RR_IQKPLL, RR_IQKPLL_MOD, 0)?;
    }
    card.rf_set(path, RR_MOD, RR_MOD_NBW, bkrf0)?;
    if fail {
        card.iqk.nb_rxcfir[path as usize] = 0x40000002;
        card.iqk.is_wb_rxiqk[path as usize] = false;
    } else {
        card.iqk.nb_rxcfir[path as usize] = 0x40000000;
        card.iqk.is_wb_rxiqk[path as usize] = true;
    }
    Ok(false)
}

/// `_txk_group_sel`
pub(crate) fn txk_group_sel<L: Link>(card: &mut Card<L>, phy_idx: u32, path: u8) -> Done<L, bool> {
    let mut fail: bool = false;
    for gp in 0..3 {
        match card.iqk.iqk_band[path as usize] as u32 {
            RTW89_BAND_2G => {
                card.rf_set(path, RR_TXIG, RR_TXIG_GR0, TXK_G_POWER_RANGE[gp as usize])?;
                card.rf_set(path, RR_TXIG, RR_TXIG_GR1, TXK_G_TRACK_RANGE[gp as usize])?;
                card.rf_set(path, RR_TXIG, RR_TXIG_TG, TXK_G_GAIN_BB[gp as usize])?;
                card.bb_set(
                    R_KIP_IQP + ((path as u32) << 8),
                    MASKDWORD,
                    TXK_G_ITQT[gp as usize],
                )?;
            }
            RTW89_BAND_5G => {
                card.rf_set(path, RR_TXIG, RR_TXIG_GR0, TXK_A_POWER_RANGE[gp as usize])?;
                card.rf_set(path, RR_TXIG, RR_TXIG_GR1, TXK_A_TRACK_RANGE[gp as usize])?;
                card.rf_set(path, RR_TXIG, RR_TXIG_TG, TXK_A_GAIN_BB[gp as usize])?;
                card.bb_set(
                    R_KIP_IQP + ((path as u32) << 8),
                    MASKDWORD,
                    TXK_A_ITQT[gp as usize],
                )?;
            }
            RTW89_BAND_6G => {
                card.rf_set(path, RR_TXIG, RR_TXIG_GR0, TXK_A6_POWER_RANGE[gp as usize])?;
                card.rf_set(path, RR_TXIG, RR_TXIG_GR1, TXK_A6_TRACK_RANGE[gp as usize])?;
                card.rf_set(path, RR_TXIG, RR_TXIG_TG, TXK_A6_GAIN_BB[gp as usize])?;
                card.bb_set(
                    R_KIP_IQP + ((path as u32) << 8),
                    MASKDWORD,
                    TXK_A6_ITQT[gp as usize],
                )?;
            }
            _ => {}
        }
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SEL, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_SET, 1)?;
        card.bb_set(R_CFIR_LUT + ((path as u32) << 8), B_CFIR_LUT_G2, 0)?;
        card.bb_set(
            R_CFIR_LUT + ((path as u32) << 8),
            B_CFIR_LUT_GP,
            gp as u32 + 1,
        )?;
        card.bb_set(R_IQK_DIF4, B_IQK_DIF4_TXT, 0xb)?;
        card.bb_set(R_NCTL_N1, B_NCTL_N1_CIP, 0)?;
        fail = iqk_one_shot(card, phy_idx, path, 6)?;
    }
    if fail {
        card.iqk.nb_txcfir[path as usize] = 0x40000002;
        card.iqk.is_wb_txiqk[path as usize] = false;
    } else {
        card.iqk.nb_txcfir[path as usize] = 0x40000000;
        card.iqk.is_wb_txiqk[path as usize] = true;
    }
    Ok(fail)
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
    let mut dc_i: u16 = 0;
    let mut dc_q: u16 = 0;
    let mut corr_val: u8 = 0;
    let mut corr_idx: u8 = 0;
    let mut rxbb: u8 = 0;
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
    let addr_rfc_ctl: u32 = R_UPD_CLK + ((path as u32) << 13);
    let mut iqk_cmd: u32 = 0;
    let mut fail: bool = false;
    match ktype as u32 {
        ID_TXAGC => {
            iqk_cmd = (8 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_A_FLOK_COARSE => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = 8 | (1u32 << (4 + path as u32));
        }
        ID_G_FLOK_COARSE => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = 0x108 | (1u32 << (4 + path as u32));
        }
        ID_A_FLOK_FINE => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = 0x508 | (1u32 << (4 + path as u32));
        }
        ID_G_FLOK_FINE => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = 0x208 | (1u32 << (4 + path as u32));
        }
        ID_FLOK_VBUFFER => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = 0x308 | (1u32 << (4 + path as u32));
        }
        ID_TXK => {
            card.bb_set(addr_rfc_ctl, 2, 0)?;
            iqk_cmd = (8 | (1u32 << (4 + path as u32)))
                | ((8 + card.iqk.iqk_bw[path as usize] as u32) << 8);
        }
        ID_RXAGC => {
            iqk_cmd = (0x508 | (1u32 << (4 + path as u32))) | ((path as u32) << 1);
        }
        ID_RXK => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = (8 | (1u32 << (4 + path as u32)))
                | ((0xc + card.iqk.iqk_bw[path as usize] as u32) << 8);
        }
        ID_NBTXK => {
            card.bb_set(addr_rfc_ctl, 2, 0)?;
            iqk_cmd = 0x408 | (1u32 << (4 + path as u32));
        }
        ID_NBRXK => {
            card.bb_set(addr_rfc_ctl, 2, 1)?;
            iqk_cmd = 0x608 | (1u32 << (4 + path as u32));
        }
        _ => {
            return Ok(false);
        }
    }
    card.bb_set(R_NCTL_CFG, MASKDWORD, iqk_cmd.wrapping_add(1))?;
    card.wait(0xf)?;
    fail = iqk_check_cal(card, path, ktype)?;
    card.bb_set(addr_rfc_ctl, 2, 0)?;
    Ok(fail)
}

/// `_lok_finetune_check`
pub(crate) fn lok_finetune_check<L: Link>(card: &mut Card<L>, path: u8) -> Done<L, bool> {
    let idx: u8 = 0;
    let mut is_fail1: bool = false;
    let mut is_fail2: bool = false;
    let mut val: u32 = 0;
    let mut core_i: u32 = 0;
    let mut core_q: u32 = 0;
    let mut vbuff_i: u32 = 0;
    let mut vbuff_q: u32 = 0;
    val = card.rf_get(path, RR_TXMO, RFREG_MASK)?;
    core_i = (val & RR_TXMO_COI) >> 15;
    core_q = (val & RR_TXMO_COQ) >> 10;
    if core_i < 2 || core_i > 0x1d || core_q < 2 || core_q > 0x1d {
        is_fail1 = true;
    } else {
        is_fail1 = false;
    }
    card.iqk.lok_idac[idx as usize][path as usize] = val;
    val = card.rf_get(path, RR_LOKVB, RFREG_MASK)?;
    vbuff_i = (val & RR_LOKVB_COI) >> 14;
    vbuff_q = (val & RR_LOKVB_COQ) >> 4;
    if vbuff_i < 2 || vbuff_i > 0x3d || vbuff_q < 2 || vbuff_q > 0x3d {
        is_fail2 = true;
    } else {
        is_fail2 = false;
    }
    card.iqk.lok_vbuf[idx as usize][path as usize] = val;
    Ok(is_fail1 || is_fail2)
}

pub(crate) static CK1920M: RxckDef = RxckDef {
    ctl: 8,
    en: 0,
    bw0: 2,
    bw1: 4,
    mul: 6,
    lp: 9,
};

pub(crate) static CK480M: RxckDef = RxckDef {
    ctl: 8,
    en: 2,
    bw0: 3,
    bw1: 0xf,
    mul: 0,
    lp: 9,
};

pub(crate) static CK960M: RxckDef = RxckDef {
    ctl: 8,
    en: 2,
    bw0: 2,
    bw1: 8,
    mul: 0,
    lp: 9,
};

pub(crate) static DCK_ADDR: [u8; 2] = [0xc, 0x1c];

pub(crate) static DCK_ADDR_BS: [u8; 2] = [0, 0x10];

pub(crate) static RXK_A6_IDXATTC2: [u32; 4] = [0, 0, 0, 0];

pub(crate) static RXK_A6_IDXRXGAIN: [u32; 4] = [0x190, 0x196, 0x290, 0x316];

pub(crate) static RXK_A_IDXATTC2: [u32; 4] = [0, 0, 0, 0];

pub(crate) static RXK_A_IDXRXGAIN: [u32; 4] = [0x190, 0x198, 0x310, 0x318];

pub(crate) static RXK_G_IDXATTC2: [u32; 4] = [0, 7, 0, 3];

pub(crate) static RXK_G_IDXRXGAIN: [u32; 4] = [0x252, 0x26c, 0x350, 0x360];

pub(crate) static TSSI_DE_CCK_LONG: [u32; 2] = [0x5858, 0x7858];

pub(crate) static TSSI_DE_CCK_SHORT: [u32; 2] = [0x5860, 0x7860];

pub(crate) static TSSI_DE_MCS_10M: [u32; 2] = [0x5830, 0x7830];

pub(crate) static TSSI_DE_MCS_20M: [u32; 2] = [0x5838, 0x7838];

pub(crate) static TSSI_DE_MCS_40M: [u32; 2] = [0x5840, 0x7840];

pub(crate) static TSSI_DE_MCS_5M: [u32; 2] = [0x5828, 0x7828];

pub(crate) static TSSI_DE_MCS_80M: [u32; 2] = [0x5848, 0x7848];

pub(crate) static TSSI_DE_MCS_80M_80M: [u32; 2] = [0x5850, 0x7850];

pub(crate) static TXK_A6_GAIN_BB: [u32; 3] = [0x12, 9, 0xe];

pub(crate) static TXK_A6_ITQT: [u32; 3] = [0x12, 0x12, 0x12];

pub(crate) static TXK_A6_POWER_RANGE: [u32; 3] = [0, 0, 0];

pub(crate) static TXK_A6_TRACK_RANGE: [u32; 3] = [6, 7, 7];

pub(crate) static TXK_A_GAIN_BB: [u32; 3] = [0x12, 9, 0xe];

pub(crate) static TXK_A_ITQT: [u32; 3] = [0x12, 0x12, 0x12];

pub(crate) static TXK_A_POWER_RANGE: [u32; 3] = [0, 0, 0];

pub(crate) static TXK_A_TRACK_RANGE: [u32; 3] = [5, 6, 7];

pub(crate) static TXK_G_GAIN_BB: [u32; 3] = [0xe, 0xa, 0xe];

pub(crate) static TXK_G_ITQT: [u32; 3] = [0x12, 0x12, 0x12];

pub(crate) static TXK_G_POWER_RANGE: [u32; 3] = [0, 0, 0];

pub(crate) static TXK_G_TRACK_RANGE: [u32; 3] = [5, 6, 6];

pub(crate) static BB_GAIN_BYPASS_LNA: [Rtw8852cBbGainBypass; 7] = [
    Rtw8852cBbGainBypass {
        gain_g: [0x4bb8, 0x4c7c],
        gain_a: [0x4bb4, 0x4c78],
        gain_mask_g: 0xff000000,
        gain_mask_a: 0xff,
    },
    Rtw8852cBbGainBypass {
        gain_g: [0x4bbc, 0x4c80],
        gain_a: [0x4bb4, 0x4c78],
        gain_mask_g: 0xff,
        gain_mask_a: 0xff00,
    },
    Rtw8852cBbGainBypass {
        gain_g: [0x4bbc, 0x4c80],
        gain_a: [0x4bb4, 0x4c78],
        gain_mask_g: 0xff00,
        gain_mask_a: 0xff0000,
    },
    Rtw8852cBbGainBypass {
        gain_g: [0x4bbc, 0x4c80],
        gain_a: [0x4bb4, 0x4c78],
        gain_mask_g: 0xff0000,
        gain_mask_a: 0xff000000,
    },
    Rtw8852cBbGainBypass {
        gain_g: [0x4bbc, 0x4c80],
        gain_a: [0x4bb8, 0x4c7c],
        gain_mask_g: 0xff000000,
        gain_mask_a: 0xff,
    },
    Rtw8852cBbGainBypass {
        gain_g: [0x4bc0, 0x4c84],
        gain_a: [0x4bb8, 0x4c7c],
        gain_mask_g: 0xff,
        gain_mask_a: 0xff00,
    },
    Rtw8852cBbGainBypass {
        gain_g: [0x4bc0, 0x4c84],
        gain_a: [0x4bb8, 0x4c7c],
        gain_mask_g: 0xff00,
        gain_mask_a: 0xff0000,
    },
];

pub(crate) static BB_GAIN_LNA: [Rtw8852cBbGain; 7] = [
    Rtw8852cBbGain {
        gain_g: [0x4678, 0x475c],
        gain_a: [0x45dc, 0x4740],
        gain_mask: 0xff0000,
    },
    Rtw8852cBbGain {
        gain_g: [0x4678, 0x475c],
        gain_a: [0x45dc, 0x4740],
        gain_mask: 0xff000000,
    },
    Rtw8852cBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff,
    },
    Rtw8852cBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff00,
    },
    Rtw8852cBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff0000,
    },
    Rtw8852cBbGain {
        gain_g: [0x467c, 0x4760],
        gain_a: [0x4660, 0x4744],
        gain_mask: 0xff000000,
    },
    Rtw8852cBbGain {
        gain_g: [0x4680, 0x4764],
        gain_a: [0x4664, 0x4748],
        gain_mask: 0xff,
    },
];

pub(crate) static BB_GAIN_OP1DB_A: Rtw8852cBbGainOp1db = Rtw8852cBbGainOp1db {
    reg: [
        AnonLnaTiaLnaMask {
            lna: [0x4668, 0x474c],
            tia_lna: [0x4670, 0x4754],
            mask: 0xff,
        },
        AnonLnaTiaLnaMask {
            lna: [0x4668, 0x474c],
            tia_lna: [0x4670, 0x4754],
            mask: 0xff00,
        },
        AnonLnaTiaLnaMask {
            lna: [0x4668, 0x474c],
            tia_lna: [0x4670, 0x4754],
            mask: 0xff0000,
        },
        AnonLnaTiaLnaMask {
            lna: [0x4668, 0x474c],
            tia_lna: [0x4670, 0x4754],
            mask: 0xff000000,
        },
        AnonLnaTiaLnaMask {
            lna: [0x466c, 0x4750],
            tia_lna: [0x4674, 0x4758],
            mask: 0xff,
        },
        AnonLnaTiaLnaMask {
            lna: [0x466c, 0x4750],
            tia_lna: [0x4674, 0x4758],
            mask: 0xff00,
        },
        AnonLnaTiaLnaMask {
            lna: [0x466c, 0x4750],
            tia_lna: [0x4674, 0x4758],
            mask: 0xff0000,
        },
    ],
    reg_tia0_lna6: [0x4674, 0x4758],
    mask_tia0_lna6: 0xff000000,
};

pub(crate) static BB_GAIN_TIA: [Rtw8852cBbGain; 2] = [
    Rtw8852cBbGain {
        gain_g: [0x4680, 0x4764],
        gain_a: [0x4664, 0x4748],
        gain_mask: 0xff0000,
    },
    Rtw8852cBbGain {
        gain_g: [0x4680, 0x4764],
        gain_a: [0x4664, 0x4748],
        gain_mask: 0xff000000,
    },
];

pub(crate) static DPK_PAR_REGS: [[u32; 4]; 2] = [
    [0x8190, 0x8194, 0x8198, 0x81a4],
    [0x81a8, 0x81c4, 0x81c8, 0x81e8],
];

pub(crate) static BACKUP_BB_REGS: [u32; 8] = [
    0x8120, 0xc0d4, 0xc0d8, 0xc0e8, 0x8220, 0xc1d4, 0xc1d8, 0xc1e8,
];

pub(crate) static BACKUP_RF_REGS: [u32; 7] = [0xdf, 0x5f, 0x8f, 0x97, 0xa3, 5, 0x10005];

pub(crate) static C2H_REGS: [u32; 4] = [
    R_AX_C2HREG_DATA0_V1,
    R_AX_C2HREG_DATA1_V1,
    R_AX_C2HREG_DATA2_V1,
    R_AX_C2HREG_DATA3_V1,
];

pub(crate) static CHIP_INFO: ChipInfo = ChipInfo {
    chip_id: RTL8852C,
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
        dle_mem: [&DLE_MEM_PCIE, &DLE_MEM_USB2, &DLE_MEM_USB3, &[]],
    },
    wde_qempty_acq_grpnum: 0x10,
    wde_qempty_mgq_grpsel: 0x10,
    rf_base_addr: [0xe000, 0xf000],
    txpwr_factor_bb: 3,
    txpwr_factor_rf: 2,
    txpwr_factor_mac: 1,
    dig_regs: &DIG_REGS,
    tssi_dbw_table: &TSSI_DBW_TABLE_8852C,
    support_macid_num: 0x80,
    support_noise: false,
    ul_tb_waveform_ctrl: false,
    hw_sec_hdr: true,
    rf_path_num: 2,
    tx_nss: 2,
    rx_nss: 2,
    acam_num: 0x80,
    bacam_ver: RTW89_BACAM_V0_EXT,
    addrcam_ver: 0,
    ppdu_max_usr: 8,
    sec_ctrl_efuse_size: 4,
    physical_efuse_size: 0x4c0,
    logical_efuse_size: 0x800,
    limit_efuse_size: 0x500,
    dav_phy_efuse_size: 0x60,
    dav_log_efuse_size: 0x10,
    phycap_addr: 0x590,
    phycap_size: 0x60,
    para_ver: 1,
    h2c_cctl_func_id: H2C_FUNC_MAC_CCTLINFO_UD_V1,
    hci_func_en_addr: R_AX_HCI_FUNC_EN_V1,
    h2c_ctrl_reg: R_AX_H2CREG_CTRL_V1,
    h2c_counter_reg: RegDef {
        addr: R_AX_UDM1 + 1,
        mask: B_AX_UDM1_HALMAC_H2C_DEQ_CNT_MASK >> 8,
    },
    h2c_regs: &H2C_REGS,
    c2h_ctrl_reg: R_AX_C2HREG_CTRL_V1,
    c2h_counter_reg: RegDef {
        addr: R_AX_UDM1 + 1,
        mask: B_AX_UDM1_HALMAC_C2H_ENQ_CNT_MASK >> 8,
    },
    c2h_regs: &C2H_REGS,
    page_regs: &PAGE_REGS,
    cfo_hw_comp: false,
    dcfo_comp: &DCFO_COMP,
    dcfo_comp_sft: 0xc,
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
    xtal_info: &XtalInfo::NONE,
};

pub(crate) static DACK_DEFS_S0: [Reg5Def; 5] = [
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
    Reg5Def {
        flag: 1,
        addr: 0xc004,
        mask: 0xfff00000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc024,
        mask: 0xfff00000,
        data: 0x30,
        ..Reg5Def::NONE
    },
];

pub(crate) static DACK_DEFS_S1: [Reg5Def; 5] = [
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
    Reg5Def {
        flag: 1,
        addr: 0xc104,
        mask: 0xfff00000,
        data: 0x30,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc124,
        mask: 0xfff00000,
        data: 0x30,
        ..Reg5Def::NONE
    },
];

pub(crate) static DACK_RELOAD_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0xc004,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc024,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc104,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc124,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DACK_RESET_DEFS_A: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0xc000,
        mask: 0x20000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc000,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DACK_RESET_DEFS_B: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0xc100,
        mask: 0x20000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc100,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DCFO_COMP: RegDef = RegDef {
    addr: R_DCFO_COMP_S0_V1,
    mask: B_DCFO_COMP_S0_V1_MSK,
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
        addr: R_PATH0_P20_FOLLOW_BY_PAGCUGC_V1,
        mask: B_PATH0_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p0_s20_pagcugc_en: RegDef {
        addr: R_PATH0_S20_FOLLOW_BY_PAGCUGC_V1,
        mask: B_PATH0_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_p20_pagcugc_en: RegDef {
        addr: R_PATH1_P20_FOLLOW_BY_PAGCUGC_V1,
        mask: B_PATH1_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_s20_pagcugc_en: RegDef {
        addr: R_PATH1_S20_FOLLOW_BY_PAGCUGC_V1,
        mask: B_PATH1_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
};

pub(crate) static DLE_MEM_PCIE: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size19,
        ple_size: &mac::MAC_SIZE.ple_size19,
        wde_min_qt: &mac::MAC_SIZE.wde_qt18,
        wde_max_qt: &mac::MAC_SIZE.wde_qt18,
        ple_min_qt: &mac::MAC_SIZE.ple_qt46,
        ple_max_qt: &mac::MAC_SIZE.ple_qt47,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size18,
        ple_size: &mac::MAC_SIZE.ple_size18,
        wde_min_qt: &mac::MAC_SIZE.wde_qt17,
        wde_max_qt: &mac::MAC_SIZE.wde_qt17,
        ple_min_qt: &mac::MAC_SIZE.ple_qt44,
        ple_max_qt: &mac::MAC_SIZE.ple_qt45,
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

pub(crate) static DLE_MEM_USB2: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac::MAC_SIZE.wde_size31,
        ple_size: &mac::MAC_SIZE.ple_size34,
        wde_min_qt: &mac::MAC_SIZE.wde_qt31,
        wde_max_qt: &mac::MAC_SIZE.wde_qt31,
        ple_min_qt: &mac::MAC_SIZE.ple_qt78,
        ple_max_qt: &mac::MAC_SIZE.ple_qt79,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size18,
        ple_size: &mac::MAC_SIZE.ple_size18,
        wde_min_qt: &mac::MAC_SIZE.wde_qt17,
        wde_max_qt: &mac::MAC_SIZE.wde_qt17,
        ple_min_qt: &mac::MAC_SIZE.ple_qt44,
        ple_max_qt: &mac::MAC_SIZE.ple_qt45,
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
        wde_size: &mac::MAC_SIZE.wde_size17,
        ple_size: &mac::MAC_SIZE.ple_size17,
        wde_min_qt: &mac::MAC_SIZE.wde_qt16,
        wde_max_qt: &mac::MAC_SIZE.wde_qt16,
        ple_min_qt: &mac::MAC_SIZE.ple_qt42,
        ple_max_qt: &mac::MAC_SIZE.ple_qt43,
        ..DleMem::NONE
    },
    DleMem::NONE,
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac::MAC_SIZE.wde_size18,
        ple_size: &mac::MAC_SIZE.ple_size18,
        wde_min_qt: &mac::MAC_SIZE.wde_qt17,
        wde_max_qt: &mac::MAC_SIZE.wde_qt17,
        ple_min_qt: &mac::MAC_SIZE.ple_qt44,
        ple_max_qt: &mac::MAC_SIZE.ple_qt45,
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

pub(crate) static DPK_KIP_PWR_CLK_OFF_DEFS: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0x8008,
        mask: MASKDWORD,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x8088,
        mask: MASKDWORD,
        data: 0x80000000,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x80f4,
        mask: 0x40000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DPK_KIP_PWR_CLK_ON_DEFS: [Reg5Def; 2] = [
    Reg5Def {
        flag: 1,
        addr: 0x8008,
        mask: MASKDWORD,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x8088,
        mask: MASKDWORD,
        data: 0x807f030a,
        ..Reg5Def::NONE
    },
];

pub(crate) static DPK_MDPD_ORDER0_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 3,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x809c,
        mask: 0x600,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 0x1f00,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x8070,
        mask: 0x70000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DPK_MDPD_ORDER1_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 3,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x809c,
        mask: 0x600,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 0x1f00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x8070,
        mask: 0x70000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static DPK_MDPD_ORDER2_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 3,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x809c,
        mask: 0x600,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 0x1f00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x8070,
        mask: 0x70000000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static DPK_MDPD_ORDER3_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 3,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x809c,
        mask: 0x600,
        data: 3,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x80a0,
        mask: 0x1f00,
        data: 4,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x8070,
        mask: 0x70000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static DRCK_DEFS: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0xc0c4,
        mask: 0x40,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0xc094,
        mask: 0x200,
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
        addr: 0xc094,
        mask: 0x200,
        data: 0,
        ..Reg5Def::NONE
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
    R_AX_H2CREG_DATA0_V1,
    R_AX_H2CREG_DATA1_V1,
    R_AX_H2CREG_DATA2_V1,
    R_AX_H2CREG_DATA3_V1,
];

pub(crate) static HFC_CHCFG_PCIE: [HfcChCfg; 13] = [
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 0,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 0,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 0,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 0,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 1,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 1,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 1,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 1,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 0,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 0,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
        grp: 1,
    },
    HfcChCfg {
        min: 0xd,
        max: 0x64e,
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
        min: 0x12,
        max: 0x158,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0x158,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0x158,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0x158,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
        max: 0x158,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x12,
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
    wp_ch07_prec: 0x92,
    wp_ch811_prec: 0x92,
    ch011_full_cond: 1,
    h2c_full_cond: 1,
    wp_ch07_full_cond: 1,
    wp_ch811_full_cond: 1,
    ..HfcPrecCfg::NONE
};

pub(crate) static HFC_PUBCFG_PCIE: HfcPubCfg = HfcPubCfg {
    grp0: 0x64e,
    grp1: 0x64e,
    pub_max: 0xc9c,
    wp_thrd: 0,
};

pub(crate) static HFC_PUBCFG_USB: HfcPubCfg = HfcPubCfg {
    grp0: 0x158,
    grp1: 0,
    pub_max: 0x158,
    wp_thrd: 0,
};

pub(crate) static IMR_INFO: ImrInfo = ImrInfo {
    wdrls_imr_set: B_AX_WDRLS_IMR_SET_V1,
    wsec_imr_reg: R_AX_SEC_ERROR_FLAG_IMR,
    wsec_imr_set: B_AX_TX_HANG_IMR | B_AX_RX_HANG_IMR,
    mpdu_tx_imr_set: B_AX_MPDU_TX_IMR_SET_V1,
    mpdu_rx_imr_set: B_AX_MPDU_RX_IMR_SET_V1,
    sta_sch_imr_set: B_AX_STA_SCHEDULER_IMR_SET,
    txpktctl_imr_b0_reg: R_AX_TXPKTCTL_B0_ERRFLAG_IMR,
    txpktctl_imr_b0_clr: B_AX_TXPKTCTL_IMR_B0_CLR_V1,
    txpktctl_imr_b0_set: B_AX_TXPKTCTL_IMR_B0_SET_V1,
    txpktctl_imr_b1_reg: R_AX_TXPKTCTL_B1_ERRFLAG_IMR,
    txpktctl_imr_b1_clr: B_AX_TXPKTCTL_IMR_B1_CLR_V1,
    txpktctl_imr_b1_set: B_AX_TXPKTCTL_IMR_B1_SET_V1,
    wde_imr_clr: B_AX_WDE_IMR_CLR_V1,
    wde_imr_set: B_AX_WDE_IMR_SET_V1,
    ple_imr_clr: B_AX_PLE_IMR_CLR_V1,
    ple_imr_set: B_AX_PLE_IMR_SET_V1,
    host_disp_imr_clr: B_AX_HOST_DISP_IMR_CLR_V1,
    host_disp_imr_set: B_AX_HOST_DISP_IMR_SET_V1,
    cpu_disp_imr_clr: B_AX_CPU_DISP_IMR_CLR_V1,
    cpu_disp_imr_set: B_AX_CPU_DISP_IMR_SET_V1,
    other_disp_imr_clr: B_AX_OTHER_DISP_IMR_CLR_V1,
    other_disp_imr_set: B_AX_OTHER_DISP_IMR_SET_V1,
    bbrpt_com_err_imr_reg: R_AX_BBRPT_COM_ERR_IMR,
    bbrpt_chinfo_err_imr_reg: R_AX_BBRPT_CHINFO_ERR_IMR,
    bbrpt_err_imr_set: R_AX_BBRPT_CHINFO_IMR_SET_V1,
    bbrpt_dfs_err_imr_reg: R_AX_BBRPT_DFS_ERR_IMR,
    ptcl_imr_clr: B_AX_PTCL_IMR_CLR_V1,
    ptcl_imr_set: B_AX_PTCL_IMR_SET_V1,
    cdma_imr_0_reg: R_AX_RX_ERR_FLAG_IMR,
    cdma_imr_0_clr: B_AX_RX_ERR_IMR_CLR_V1,
    cdma_imr_0_set: B_AX_RX_ERR_IMR_SET_V1,
    cdma_imr_1_reg: R_AX_TX_ERR_FLAG_IMR,
    cdma_imr_1_clr: B_AX_TX_ERR_IMR_CLR_V1,
    cdma_imr_1_set: B_AX_TX_ERR_IMR_SET_V1,
    phy_intf_imr_reg: R_AX_PHYINFO_ERR_IMR_V1,
    phy_intf_imr_clr: B_AX_PHYINFO_IMR_CLR_V1,
    phy_intf_imr_set: B_AX_PHYINFO_IMR_SET_V1,
    rmac_imr_reg: R_AX_RX_ERR_IMR,
    rmac_imr_clr: B_AX_RMAC_IMR_CLR_V1,
    rmac_imr_set: B_AX_RMAC_IMR_SET_V1,
    tmac_imr_reg: R_AX_TRXPTCL_ERROR_INDICA_MASK,
    tmac_imr_clr: B_AX_TMAC_IMR_CLR_V1,
    tmac_imr_set: B_AX_TMAC_IMR_SET_V1,
};

pub(crate) static IQK_AFEBB_RESTORE_DEFS_A: [Reg5Def; 10] = [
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

pub(crate) static IQK_AFEBB_RESTORE_DEFS_B: [Reg5Def; 10] = [
    Reg5Def {
        flag: 1,
        addr: 0x32b8,
        mask: 0x40000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x20000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x200000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x2000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x20000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7670,
        mask: MASKDWORD,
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
        addr: 0x20fc,
        mask: 0x20000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x20fc,
        mask: 0x2000000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 0,
        path: 1,
        addr: 0x10005,
        mask: 1,
        data: 1,
    },
];

pub(crate) static IQK_RXK_CFG_DEFS: [Reg5Def; 4] = [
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
];

pub(crate) static NBI_REG_DEF: [NbiRegDef; 2] = [
    NbiRegDef {
        notch1_idx: RegDef {
            addr: 0x4c14,
            mask: 0xff,
        },
        notch1_frac_idx: RegDef {
            addr: 0x4c14,
            mask: 0xc00,
        },
        notch1_en: RegDef {
            addr: 0x4c14,
            mask: 0x1000,
        },
        notch2_idx: RegDef {
            addr: 0x4c20,
            mask: 0xff,
        },
        notch2_frac_idx: RegDef {
            addr: 0x4c20,
            mask: 0xc00,
        },
        notch2_en: RegDef {
            addr: 0x4c20,
            mask: 0x1000,
        },
    },
    NbiRegDef {
        notch1_idx: RegDef {
            addr: 0x4cd8,
            mask: 0xff,
        },
        notch1_frac_idx: RegDef {
            addr: 0x4cd8,
            mask: 0xc00,
        },
        notch1_en: RegDef {
            addr: 0x4cd8,
            mask: 0x1000,
        },
        notch2_idx: RegDef {
            addr: 0x4ce4,
            mask: 0xff,
        },
        notch2_frac_idx: RegDef {
            addr: 0x4ce4,
            mask: 0xc00,
        },
        notch2_en: RegDef {
            addr: 0x4ce4,
            mask: 0x1000,
        },
    },
];

pub(crate) static PAGE_REGS: PageRegs = PageRegs {
    hci_fc_ctrl: R_AX_HCI_FC_CTRL_V1,
    ch_page_ctrl: R_AX_CH_PAGE_CTRL_V1,
    ach_page_ctrl: R_AX_ACH0_PAGE_CTRL_V1,
    ach_page_info: R_AX_ACH0_PAGE_INFO_V1,
    pub_page_info3: R_AX_PUB_PAGE_INFO3_V1,
    pub_page_ctrl1: R_AX_PUB_PAGE_CTRL1_V1,
    pub_page_ctrl2: R_AX_PUB_PAGE_CTRL2_V1,
    pub_page_info1: R_AX_PUB_PAGE_INFO1_V1,
    pub_page_info2: R_AX_PUB_PAGE_INFO2_V1,
    wp_page_ctrl1: R_AX_WP_PAGE_CTRL1_V1,
    wp_page_ctrl2: R_AX_WP_PAGE_CTRL2_V1,
    wp_page_info1: R_AX_WP_PAGE_INFO1_V1,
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
        addr: R_AX_PTCL_RRSR1,
        mask: B_AX_RSC_MASK,
        data: 2,
    },
};

pub(crate) static SCO_BARKER_THRESHOLD: [u32; 14] = [
    0x1fe4f, 0x1ff5e, 0x2006c, 0x2017b, 0x2028a, 0x20399, 0x204a8, 0x205b6, 0x206c5, 0x207d4,
    0x208e3, 0x209f2, 0x20b00, 0x20d8a,
];

pub(crate) static SCO_CCK_THRESHOLD: [u32; 14] = [
    0x2bdac, 0x2bf21, 0x2c095, 0x2c209, 0x2c37e, 0x2c4f2, 0x2c666, 0x2c7db, 0x2c94f, 0x2cac3,
    0x2cc38, 0x2cdac, 0x2cf21, 0x2d29e,
];

pub(crate) static TSSI_DCK_DEFS_2G_A: [Reg5Def; 3] = [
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
        data: 0x1af,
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

pub(crate) static TSSI_DCK_DEFS_2G_B: [Reg5Def; 3] = [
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
        data: 0x1af,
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

pub(crate) static TSSI_DCK_DEFS_5G_A: [Reg5Def; 6] = [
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
        mask: 0x3c000,
        data: 0xb,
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
        mask: 0x3c0000,
        data: 6,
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

pub(crate) static TSSI_DCK_DEFS_5G_B: [Reg5Def; 6] = [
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
        mask: 0x3c000,
        data: 0xb,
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
        mask: 0x3c0000,
        data: 6,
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

pub(crate) static TSSI_DCK_DEFS_A: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0x58c4,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0xfff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58c8,
        mask: 0xfff000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DCK_DEFS_B: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0x78c4,
        mask: 0x3ffc0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0xfff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78c8,
        mask: 0xfff000,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DISABLE_DEFS_A: [Reg5Def; 3] = [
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
        addr: 0x58e4,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_DISABLE_DEFS_B: [Reg5Def; 3] = [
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
        addr: 0x78e4,
        mask: 0x4000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ENABLE_DEFS_A: [Reg5Def; 5] = [
    Reg5Def {
        flag: 1,
        addr: 0x58e4,
        mask: 0x4000,
        data: 0,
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
        flag: 0,
        path: 0,
        addr: 0x10055,
        mask: 0x80,
        data: 1,
    },
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_ENABLE_DEFS_B: [Reg5Def; 5] = [
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x4000,
        data: 0,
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
        flag: 0,
        path: 1,
        addr: 0x10055,
        mask: 0x80,
        data: 1,
    },
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x10000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_RUN_SLOPE_DEFS_A: [Reg5Def; 2] = [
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
];

pub(crate) static TSSI_RUN_SLOPE_DEFS_B: [Reg5Def; 2] = [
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
];

pub(crate) static TSSI_SET_ALIGK_DEFAULT_DEFS_2G_A: [Reg5Def; 15] = [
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
        data: 0x2d2721,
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
        data: 0x3b8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5634,
        mask: 0x3ff00000,
        data: 0x3d2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0x3ff,
        data: 0x42,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xffc00,
        data: 0x6b,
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
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0xffc00,
        data: 0x3bc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3ff00000,
        data: 0x3d6,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0x3ff,
        data: 0x3e,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xffc00,
        data: 0x6b,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_ALIGK_DEFAULT_DEFS_2G_B: [Reg5Def; 15] = [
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
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x2d2721,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0xffc00,
        data: 0x3c0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3ff00000,
        data: 0x3da,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0x3ff,
        data: 2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xffc00,
        data: 0x71,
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
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0xffc00,
        data: 0x3c8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3ff00000,
        data: 0x3e2,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0x3ff,
        data: 0xc,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xffc00,
        data: 0x71,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_ALIGK_DEFAULT_DEFS_5G_A: [Reg5Def; 15] = [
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
        data: 0x312600,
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
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xffc00,
        data: 0x7d,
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
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3ff00000,
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xffc00,
        data: 0x7d,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_ALIGK_DEFAULT_DEFS_5G_B: [Reg5Def; 15] = [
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
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x312600,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3ff00000,
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xffc00,
        data: 0x7d,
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
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3ff00000,
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xffc00,
        data: 0x7d,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_ALIGK_DEFAULT_DEFS_6G_A: [Reg5Def; 15] = [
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
        data: 0x312600,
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
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5638,
        mask: 0xffc00,
        data: 0x80,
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
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5640,
        mask: 0x3ff00000,
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5644,
        mask: 0xffc00,
        data: 0x80,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_ALIGK_DEFAULT_DEFS_6G_B: [Reg5Def; 15] = [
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
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7604,
        mask: 0x3fffff,
        data: 0x312600,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7630,
        mask: 0x3fffffff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7634,
        mask: 0x3ff00000,
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7638,
        mask: 0xffc00,
        data: 0x80,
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
        mask: 0x3ff,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0xffc00,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7640,
        mask: 0x3ff00000,
        data: 0x3e9,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0x3ff,
        data: 0x39,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7644,
        mask: 0xffc00,
        data: 0x80,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_BBGAIN_SPLIT_A: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x5818,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58d4,
        mask: 0xf0000000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0xc0000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x58f0,
        mask: 0xfff00000,
        data: 0x400,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SET_BBGAIN_SPLIT_B: [Reg5Def; 4] = [
    Reg5Def {
        flag: 1,
        addr: 0x7818,
        mask: 0x8000000,
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78d4,
        mask: 0xf0000000,
        data: 7,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78f0,
        mask: 0xc0000,
        data: 1,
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

pub(crate) static TSSI_SLOPE_CAL_ORG_DEFS_2G_A: [Reg5Def; 12] = [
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
        data: 0x201020,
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
        data: 0x801008,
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
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x5624,
        mask: 0xffffffff,
        data: 0x808081e,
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
        data: 0x81d,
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

pub(crate) static TSSI_SLOPE_CAL_ORG_DEFS_2G_B: [Reg5Def; 12] = [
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
        data: 0x201008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7610,
        mask: 0x7ffffff,
        data: 0x204020,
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
        data: 0x801008,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x761c,
        mask: 0x1ff,
        data: 0x20,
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
        data: 0x8080808,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7624,
        mask: 0xffffffff,
        data: 0x8081e21,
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
        data: 0x1d23,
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

pub(crate) static TSSI_SLOPE_CAL_ORG_DEFS_5G_A: [Reg5Def; 12] = [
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
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SLOPE_CAL_ORG_DEFS_5G_B: [Reg5Def; 12] = [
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
        data: 0x201008,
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
        data: 0x8080808,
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
        data: 0,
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
        addr: 0x58e8,
        mask: 0x3f,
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
        addr: 0x78e8,
        mask: 0x3f,
        data: 0xf,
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
        addr: 0x7838,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x7858,
        mask: 0x3ff000,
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
        addr: 0x7828,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x7830,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x7840,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x7848,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x7850,
        mask: 0x3ff000,
        data: 0,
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
        addr: 0x7860,
        mask: 0x3ff000,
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
        data: 0x1313,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x308,
        mask: 0xff000000,
        data: 0x13,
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
        data: 0x410041,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x324,
        mask: 0xffff0000,
        data: 0x41,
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

pub(crate) static TSSI_SYS_DEFS_2G_A: [Reg5Def; 3] = [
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
];

pub(crate) static TSSI_SYS_DEFS_2G_B: [Reg5Def; 3] = [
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
        addr: 0x78f8,
        mask: 0x40000000,
        data: 1,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_SYS_DEFS_5G_A: [Reg5Def; 3] = [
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
];

pub(crate) static TSSI_SYS_DEFS_5G_B: [Reg5Def; 3] = [
    Reg5Def {
        flag: 1,
        addr: 0x320c,
        mask: 0xff,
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
        addr: 0x78f8,
        mask: 0x40000000,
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
        mask: 0x10000000,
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

pub(crate) static TSSI_TXAGC_OFST_MV_AVG_DEFS_A: [Reg5Def; 5] = [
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
    Reg5Def {
        flag: 1,
        addr: 0x58e8,
        mask: 0x3f,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXAGC_OFST_MV_AVG_DEFS_B: [Reg5Def; 5] = [
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0x3800,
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
        data: 1,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e4,
        mask: 0xf0000,
        data: 0,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e8,
        mask: 0x3f,
        data: 3,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_DEFS_A: [Reg5Def; 40] = [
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
        mask: 0xffffffff,
        data: 0x2c18e8,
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
        data: 3,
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
    Reg5Def {
        flag: 1,
        addr: 0x58f8,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_DEFS_B: [Reg5Def; 40] = [
    Reg5Def {
        flag: 1,
        addr: 0x766c,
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
        data: 0x26d000,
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
        data: 0x2c18e8,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x781c,
        mask: 0x3fffffff,
        data: 0x3dc80280,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x7820,
        mask: 0xffffffff,
        data: 0x80,
        ..Reg5Def::NONE
    },
    Reg5Def {
        flag: 1,
        addr: 0x78e8,
        mask: 0x3f,
        data: 3,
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
    Reg5Def {
        flag: 1,
        addr: 0x78f8,
        mask: 0xfffff,
        data: 0,
        ..Reg5Def::NONE
    },
];

pub(crate) static TSSI_TXPWR_CTRL_BB_HE_TB_DEFS_A: [Reg5Def; 2] = [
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

pub(crate) static TSSI_TXPWR_CTRL_BB_HE_TB_DEFS_B: [Reg5Def; 2] = [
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

pub(crate) static TSSI_DBW_TABLE_8852C: PhyTssiDbwTable = PhyTssiDbwTable {
    data: [
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [
            0x1d, 0x1d, 0x1d, 0x2f, 0xf, 0xf, 0x2f, 0x38, 0x28, 0x18, 8, 8, 0x18, 0x28, 0x38,
        ],
        [
            0x24, 0x24, 0x24, 0x3b, 0x13, 0x13, 0x3b, 0x46, 0x32, 0x1e, 0xa, 0xa, 0x1e, 0x32, 0x46,
        ],
        [
            0x2a, 0x2a, 0x2a, 0x46, 0x17, 0x17, 0x46, 0x53, 0x3b, 0x24, 0xc, 0xc, 0x24, 0x3b, 0x53,
        ],
    ],
};
