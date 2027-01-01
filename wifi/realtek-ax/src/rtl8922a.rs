// Made from `rtw8922a_rfk.c`, `rtw8922a.c`
// of Linux `rtw89` by a small program that turns that C into Rust, a function at a time: the order of the registers, the waits and the sums are those of the guide, and each function says
// which one it was. It is not meant to be edited by hand.

// It keeps the shape of the C, also where Rust would say it in another way.
#![allow(unused, unreachable_code, clippy::all)]

use crate::card::{Card, Done};
use crate::link::Link;
use crate::mac_be;
use crate::names::*;
use crate::parts::*;
use crate::phy_be;

const CARRIER_SPACING_312_5: u32 = 0x4c4b4;
const CARRIER_SPACING_78_125: u32 = 0x1312d;
const DIGITAL_PWR_COMP_REG_NUM: u32 = 0x16;
const HE_N_USER_MAX_8922A: u32 = 4;
const MAX_TONE_NUM: u32 = 0x800;
const RF_SYN_ALLOFF: u32 = 3;
const RF_SYN_ALLON: u32 = 2;
const RF_SYN_OFF_ON: u32 = 1;
const RF_SYN_ON_OFF: u32 = 0;

/// `rtw8922a_pwr_on_func`
pub(crate) fn pwr_on_func<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    card.off(R_BE_SYS_PW_CTRL, B_BE_AFSM_WLSUS_EN | B_BE_AFSM_PCIE_SUS_EN)?;
    card.on(R_BE_SYS_PW_CTRL, B_BE_DIS_WLBT_PDNSUSEN_SOPC)?;
    card.on(R_BE_WLLPS_CTRL, B_BE_DIS_WLBT_LPSEN_LOPC)?;
    card.off(R_BE_SYS_PW_CTRL, B_BE_APDM_HPDN)?;
    card.off(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS)?;
    ret = card.poll(0x3e8, 0x2dc6c0, |card| {
        val32 = card.read(R_BE_SYS_PW_CTRL)?;
        Ok((val32 & B_BE_RDY_SYSPWR) != 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
    card.on(R_BE_WLRESUME_CTRL, B_BE_LPSROP_CMAC0 | B_BE_LPSROP_CMAC1)?;
    card.on(R_BE_SYS_PW_CTRL, B_BE_APFN_ONMAC)?;
    ret = card.poll(0x3e8, 0x2dc6c0, |card| {
        val32 = card.read(R_BE_SYS_PW_CTRL)?;
        Ok((val32 & B_BE_APFN_ONMAC) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.off(R_BE_AFE_ON_CTRL1, B_BE_REG_CK_MON_CK960M_EN)?;
    card.on8(R_BE_ANAPAR_POW_MAC, 0xc)?;
    card.off(
        R_BE_FEN_RST_ENABLE,
        B_BE_R_SYM_ISO_ADDA_P02PP | B_BE_R_SYM_ISO_ADDA_P12PP,
    )?;
    card.on8(R_BE_PLATFORM_ENABLE, 1)?;
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.on(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN)?;
        ret = card.poll(0x3e8, 0x2dc6c0, |card| {
            val32 = card.read(R_BE_HCI_OPT_CTRL)?;
            Ok((val32 & B_BE_HAXIDMA_IO_ST) != 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        ret = card.poll(0x3e8, 0x2dc6c0, |card| {
            val32 = card.read(R_BE_HCI_OPT_CTRL)?;
            Ok((val32 & B_BE_HAXIDMA_BACKUP_RESTORE_ST) == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    card.on(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN)?;
    ret = card.poll(0x3e8, 0x2dc6c0, |card| {
        val32 = card.read(R_BE_HCI_OPT_CTRL)?;
        Ok((val32 & B_BE_HCI_WLAN_IO_ST) != 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.off(R_BE_SYS_SDIO_CTRL, B_BE_PCIE_FORCE_IBX_EN)?;
    }
    ret = card.side_set(0xe0, 2, 2)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0xe0, 1, 1)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC1_1P3)?;
    ret = card.side_set(0x90, 0x40, 0x40)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC0_1P3)?;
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
    ret = card.side_set(0x80, 0xeb, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x81, 0xeb, 0xff)?;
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
    ret = card.side_set(0x2d, 0, 0x40)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x2e, 0, 0x40)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0xe1, 0x40, 0x60)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0xa1, 0, 2)?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.hal.cv != 0 {
        card.on(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK)?;
        card.on(R_BE_SYS_ISO_CTRL, B_BE_ISO_EB2CORE)?;
        card.off(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_B)?;
        card.wait(0x3e8)?;
        card.off(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_S)?;
        card.off(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK)?;
    }
    val32 = ((((((((((((((((((B_BE_MAC_FUNC_EN | B_BE_DMAC_FUNC_EN)
        | B_BE_MPDU_PROC_EN)
        | B_BE_WD_RLS_EN)
        | B_BE_DLE_WDE_EN)
        | B_BE_TXPKT_CTRL_EN)
        | B_BE_STA_SCH_EN)
        | B_BE_DLE_PLE_EN)
        | B_BE_PKT_BUF_EN)
        | B_BE_DMAC_TBL_EN)
        | B_BE_PKT_IN_EN)
        | B_BE_DLE_CPUIO_EN)
        | B_BE_DISPATCHER_EN)
        | B_BE_BBRPT_EN)
        | B_BE_MAC_SEC_EN)
        | B_BE_H_AXIDMA_EN)
        | B_BE_DMAC_MLO_EN)
        | B_BE_PLRLS_EN)
        | B_BE_P_AXIDMA_EN)
        | B_BE_DLE_DATACPUIO_EN;
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        val32 |= B_BE_LTR_CTL_EN;
    }
    card.on(R_BE_DMAC_FUNC_EN, val32)?;
    card.has_dmac = true;
    card.on(
        R_BE_CMAC_SHARE_FUNC_EN,
        ((B_BE_CMAC_SHARE_EN | B_BE_RESPBA_EN) | B_BE_ADDRSRCH_EN) | B_BE_BTCOEX_EN,
    )?;
    card.on(
        R_BE_CMAC_FUNC_EN,
        ((((((((((B_BE_CMAC_EN | B_BE_CMAC_TXEN) | B_BE_CMAC_RXEN) | B_BE_SIGB_EN)
            | B_BE_PHYINTF_EN)
            | B_BE_CMAC_DMA_EN)
            | B_BE_PTCLTOP_EN)
            | B_BE_SCHEDULER_EN)
            | B_BE_TMAC_EN)
            | B_BE_RMAC_EN)
            | B_BE_TXTIME_EN)
            | B_BE_RESP_PKTCTL_EN,
    )?;
    card.has_band[0] = true;
    card.on(
        R_BE_FEN_RST_ENABLE,
        B_BE_FEN_BB_IP_RSTN | B_BE_FEN_BBPLAT_RSTB,
    )?;
    Ok(0)
}

/// `rtw8922a_pwr_off_func`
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
    ret = card.side_set(0x80, 0xc6, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0x81, 0xc6, 0xff)?;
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
    ret = card.side_set(0xe0, 2, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = card.side_set(0xe0, 0, 0xff)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(
        R_BE_FEN_RST_ENABLE,
        B_BE_R_SYM_ISO_ADDA_P02PP | B_BE_R_SYM_ISO_ADDA_P12PP,
    )?;
    card.off8(R_BE_ANAPAR_POW_MAC, 0xc)?;
    card.on(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
    card.off8(R_BE_FEN_RST_ENABLE, 3)?;
    card.off(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC0_1P3)?;
    ret = card.side_set(0x90, 0, 0x20)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.off(R_BE_SYS_ADIE_PAD_PWR_CTRL, B_BE_SYM_PADPDN_WL_RFC1_1P3)?;
    ret = card.side_set(0x90, 0, 0x40)?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN)?;
        ret = card.poll(0x3e8, 0x2dc6c0, |card| {
            val32 = card.read(R_BE_HCI_OPT_CTRL)?;
            Ok((val32 & B_BE_HAXIDMA_IO_ST) == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        ret = card.poll(0x3e8, 0x2dc6c0, |card| {
            val32 = card.read(R_BE_HCI_OPT_CTRL)?;
            Ok((val32 & B_BE_HAXIDMA_BACKUP_RESTORE_ST) == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    card.off(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN)?;
    ret = card.poll(0x3e8, 0x2dc6c0, |card| {
        val32 = card.read(R_BE_HCI_OPT_CTRL)?;
        Ok((val32 & B_BE_HCI_WLAN_IO_ST) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_BE_SYS_PW_CTRL, B_BE_APFM_OFFMAC)?;
    ret = card.poll(0x3e8, 0x2dc6c0, |card| {
        val32 = card.read(R_BE_SYS_PW_CTRL)?;
        Ok((val32 & B_BE_APFM_OFFMAC) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.write(R_BE_WLLPS_CTRL, 0xa1b2)?;
    } else if card.hci.kind == RTW89_HCI_TYPE_USB {
        card.off(R_BE_SYS_PW_CTRL, B_BE_SOP_EASWR)?;
    }
    card.off(R_BE_SYS_PW_CTRL, B_BE_XTAL_OFF_A_DIE)?;
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.on(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS)?;
    } else if card.hci.kind == RTW89_HCI_TYPE_USB {
        val32 = card.read(R_BE_SYS_PW_CTRL)?;
        val32 |= B_BE_AFSM_WLSUS_EN;
        val32 &= !B_BE_AFSM_PCIE_SUS_EN;
        card.write(R_BE_SYS_PW_CTRL, val32)?;
    }
    card.write(R_BE_UDM1, 0)?;
    Ok(0)
}

/// `rtw8922a_bb_preinit`
pub(crate) fn bb_preinit<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut rdy: u32 = 0;
    if phy_idx == RTW89_PHY_1 {
        rdy = 1;
    }
    card.set(R_BE_DMAC_SYS_CR32B, DMAC_SYS_MASK[phy_idx as usize], 0x7ff9)?;
    card.set(R_BE_FEN_RST_ENABLE, GLBRST_MASK[phy_idx as usize], 0)?;
    card.set(R_BE_FEN_RST_ENABLE, BBRST_MASK[phy_idx as usize], 0)?;
    card.set(R_BE_FEN_RST_ENABLE, GLBRST_MASK[phy_idx as usize], 1)?;
    card.set(R_BE_FEN_RST_ENABLE, MCU_BOOTRDY_MASK[phy_idx as usize], rdy)?;
    card.set(R_BE_MEM_PWR_CTRL, B_BE_MEM_BBMCU0_DS_V1, 0)?;
    card.wait(1)?;
    bbmcu_cr_init(card, phy_idx)?;
    Ok(())
}

/// `rtw8922a_bb_postinit`
pub(crate) fn bb_postinit<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    if phy_idx == RTW89_PHY_0 {
        card.on(R_BE_FEN_RST_ENABLE, MCU_BOOTRDY_MASK[phy_idx as usize])?;
    }
    card.on(R_BE_FEN_RST_ENABLE, BBRST_MASK[phy_idx as usize])?;
    card.bb_on(R_BBCLK, B_CLK_640M)?;
    card.bb_off(R_TXSCALE, B_TXFCTR_EN)?;
    phy_be::phy_set_phy_regs(card, R_TXFCTR, B_TXFCTR_THD, 0x200)?;
    phy_be::phy_set_phy_regs(card, R_SLOPE, B_EHT_RATE_TH, 0xa)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE, B_HE_RATE_TH, 0xa)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE2, B_HT_VHT_TH, 0xaaa)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE, B_EHT_MCS14, 1)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE2, B_EHT_MCS15, 1)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE3, B_EHTTB_EN, 0)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE3, B_HEERSU_EN, 0)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE3, B_HEMU_EN, 0)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE3, B_TB_EN, 0)?;
    phy_be::phy_set_phy_regs(card, R_SU_PUNC, B_SU_PUNC_EN, 1)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE5, B_HWGEN_EN, 1)?;
    phy_be::phy_set_phy_regs(card, R_BEDGE5, B_PWROFST_COMP, 1)?;
    phy_be::phy_set_phy_regs(card, R_MAG_AB, B_BY_SLOPE, 1)?;
    phy_be::phy_set_phy_regs(card, R_MAG_A, B_MGA_AEND, 0xe0)?;
    phy_be::phy_set_phy_regs(card, R_MAG_AB, B_MAG_AB, 0xe0c000)?;
    phy_be::phy_set_phy_regs(card, R_SLOPE, B_SLOPE_A, 0x3fe0)?;
    phy_be::phy_set_phy_regs(card, R_SLOPE, B_SLOPE_B, 0x3fe0)?;
    phy_be::phy_set_phy_regs(card, R_SC_CORNER, B_SC_CORNER, 0x200)?;
    card.bb_set_at(R_UDP_COEEF, B_UDP_COEEF, 0, phy_idx as u8)?;
    card.bb_set_at(R_UDP_COEEF, B_UDP_COEEF, 1, phy_idx as u8)?;
    Ok(())
}

/// `rtw8922a_bb_reset`
pub(crate) fn bb_reset<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    Ok(())
}

/// `rtw8922a_bb_sethw`
pub(crate) fn bb_sethw<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut reg: u32 = 0;
    card.bb_off(R_EN_SND_WO_NDP, B_EN_SND_WO_NDP)?;
    card.bb_off(R_EN_SND_WO_NDP_C1, B_EN_SND_WO_NDP)?;
    card.set(R_BE_PWR_BOOST, B_BE_PWR_CTRL_SEL, 0)?;
    reg = card.by_band(R_BE_PWR_BOOST, 1);
    card.set(reg, B_BE_PWR_CTRL_SEL, 0)?;
    {
        let v73 = card.mlo_dbcc_mode;
        ctrl_mlo(card, v73)?
    };
    Ok(())
}

/// `rtw8922a_set_channel`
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

/// `rtw8922a_set_channel_help`
pub(crate) fn set_channel_help<L: Link>(
    card: &mut Card<L>,
    enter: bool,
    p: &mut ChannelHelpParams,
    chan: &Chan,
    mac_idx: u32,
    phy_idx: u32,
) -> Done<L> {
    if enter {
        pre_set_channel_bb(card, phy_idx)?;
        pre_set_channel_rf(card, phy_idx)?;
    }
    hal_reset(card, phy_idx, mac_idx, chan.band_type, &mut p.tx_en, enter)?;
    if !enter {
        {
            let v74 = card.mlo_dbcc_mode;
            post_set_channel_bb(card, v74, phy_idx)?
        };
        post_set_channel_rf(card, phy_idx)?;
    }
    Ok(())
}

/// `rtw8922a_rfk_init`
pub(crate) fn rfk_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.is_tssi_mode[0] = false;
    card.is_tssi_mode[1] = false;
    Ok(())
}

/// `rtw8922a_rfk_hw_init`
pub(crate) fn rfk_hw_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    rfk_mlo_ctrl(card)?;
    rfk_pll_init(card)?;
    Ok(())
}

/// `rtw8922a_power_trim`
pub(crate) fn power_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    pa_bias_trim(card)?;
    pad_bias_trim(card)?;
    Ok(())
}

/// `rtw8922a_set_txpwr_ctrl`
pub(crate) fn set_txpwr_ctrl<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    set_txpwr_ref(card, phy_idx)?;
    Ok(())
}

/// `rtw8922a_chan_to_rf18_val`
pub(crate) fn chan_to_rf18_val<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L, u32> {
    let mut val: u32 = chan.channel as u32;
    match chan.band_type {
        RTW89_BAND_5G => {
            val |= 0x10100;
        }
        RTW89_BAND_6G => {
            val |= 0x30000;
        }
        _ => {}
    }
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_40 => {
            val |= 0x400;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            val |= 0x800;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            val |= 0xc00;
        }
        RTW89_CHANNEL_WIDTH_320 => {
            val |= 0x1000;
        }
        _ => {}
    }
    Ok(val)
}

/// `rtw8922a_set_txpwr_ref`
pub(crate) fn set_txpwr_ref<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let ref_ofdm: i16 = 0;
    let ref_cck: i16 = 0;
    card.power_set(
        phy_idx as u8,
        R_BE_PWR_REF_CTRL,
        B_BE_PWR_REF_CTRL_OFDM,
        ref_ofdm as u32,
    )?;
    card.power_set(
        phy_idx as u8,
        R_BE_PWR_REF_CTRL,
        B_BE_PWR_REF_CTRL_CCK,
        ref_cck as u32,
    )?;
    Ok(())
}

/// `rtw8922a_bb_cfg_txrx_path`
pub(crate) fn bb_cfg_txrx_path<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chan = card.channel;
    let band: u32 = chan.band_type;
    let mut ntx_path: u8 = 4;
    let mut nrx_path: u8 = 4;
    let mut tx_en0: u32 = 0;
    let mut tx_en1: u32 = 0;
    let mut rx_nss: u8 = 2;
    if card.hal.antenna_tx == RF_A {
        ntx_path = 0;
    } else if card.hal.antenna_tx == RF_B {
        ntx_path = 1;
    }
    if card.hal.antenna_rx == RF_A {
        nrx_path = 0;
    } else if card.hal.antenna_rx == RF_B {
        nrx_path = 1;
    }
    if nrx_path != 4 {
        rx_nss = 1;
    }
    hal_reset(card, RTW89_PHY_0, RTW89_MAC_0, band, &mut tx_en0, true)?;
    hal_reset(card, RTW89_PHY_1, RTW89_MAC_1, band, &mut tx_en1, true)?;
    ctrl_trx_path(card, ntx_path as u32, 2, nrx_path as u32, rx_nss)?;
    hal_reset(card, RTW89_PHY_0, RTW89_MAC_0, band, &mut tx_en0, false)?;
    hal_reset(card, RTW89_PHY_1, RTW89_MAC_1, band, &mut tx_en1, false)?;
    Ok(())
}

/// `rtw8922a_mac_enable_bb_rf`
pub(crate) fn mac_enable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    card.on8(R_BE_FEN_RST_ENABLE, 3)?;
    card.write(R_BE_DMAC_SYS_CR32B, 0x7ff97ff9)?;
    Ok(0)
}

/// `rtw8922a_mac_disable_bb_rf`
pub(crate) fn mac_disable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    card.off8(R_BE_FEN_RST_ENABLE, 3)?;
    Ok(0)
}

/// `rtw8922a_btc_init_cfg`
pub(crate) fn btc_init_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut wl_pri: u32 = 0;
    let mut path_min: u32 = 0;
    let mut path_max: u32 = 0;
    let mut path: u8 = 0;
    if card.btc.mdinfo.ant.num == 1 {
        path_min = card.btc.mdinfo.ant.single_pos as u32;
        path_max = path_min;
    } else {
        path_min = RF_PATH_A;
        path_max = RF_PATH_B;
    }
    path = path_min as u8;
    path = path_min as u8;
    while (path as u32) <= path_max {
        card.rf_set(path, RR_LUTWE, RFREG_MASK, 0x20000)?;
        set_trx_mask(card, path, 0, 0x5ff)?;
        set_trx_mask(card, path, 3, 0x5df)?;
        if card.btc.ant_type == 0 && card.btc.btg_pos == path {
            set_trx_mask(card, path, 2, 0x55f)?;
        } else {
            set_trx_mask(card, path, 2, 0x5ff)?;
        }
        card.rf_set(path, RR_LUTWE, RFREG_MASK, 0)?;
        path = (path as u32 + 1) as u8;
    }
    wl_pri = ((B_BTC_RSP_ACK_HI | B_BTC_TX_BCN_HI) | B_BTC_TX_TRI_HI) | B_BTC_TX_NULL_HI;
    card.write(R_BTC_COEX_WL_REQ_BE, wl_pri)?;
    card.write(R_BE_BT_BREAK_TABLE, BTC_BREAK_PARAM)?;
    card.write(R_BTC_ZB_COEX_TBL_0, 0xda5a5a5a)?;
    card.write(R_BTC_ZB_COEX_TBL_1, 0xda5a5a5a)?;
    card.write(R_BTC_ZB_BREAK_TBL, 0xf0ffffff)?;
    Ok(())
}

/// `rtw8922a_ctrl_btg_bt_rx`
pub(crate) fn ctrl_btg_bt_rx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u32) -> Done<L> {
    if en {
        card.bb_set_at(R_BT_SHARE_A, B_BT_SHARE_A, 1, phy_idx as u8)?;
        card.bb_set_at(R_BT_SHARE_A, B_BTG_PATH_A, 0, phy_idx as u8)?;
        card.bb_set_at(R_BT_SHARE_B, B_BT_SHARE_B, 1, phy_idx as u8)?;
        card.bb_set_at(R_BT_SHARE_B, B_BTG_PATH_B, 1, phy_idx as u8)?;
        card.bb_set_at(R_LNA_OP, B_LNA6, 0x20, phy_idx as u8)?;
        card.bb_set_at(R_LNA_TIA, B_TIA0_B, 0x30, phy_idx as u8)?;
        card.bb_set_at(R_PMAC_GNT, B_PMAC_GNT_P1, 0, phy_idx as u8)?;
        card.bb_set_at(R_ANT_CHBW, B_ANT_BT_SHARE, 1, phy_idx as u8)?;
        card.bb_set_at(R_FC0INV_SBW, B_RX_BT_SG0, 2, phy_idx as u8)?;
        card.bb_set_at(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 1, phy_idx as u8)?;
    } else {
        card.bb_set_at(R_BT_SHARE_A, B_BT_SHARE_A, 0, phy_idx as u8)?;
        card.bb_set_at(R_BT_SHARE_A, B_BTG_PATH_A, 0, phy_idx as u8)?;
        card.bb_set_at(R_BT_SHARE_B, B_BT_SHARE_B, 0, phy_idx as u8)?;
        card.bb_set_at(R_BT_SHARE_B, B_BTG_PATH_B, 0, phy_idx as u8)?;
        card.bb_set_at(R_LNA_OP, B_LNA6, 0x1a, phy_idx as u8)?;
        card.bb_set_at(R_LNA_TIA, B_TIA0_B, 0x2a, phy_idx as u8)?;
        card.bb_set_at(R_PMAC_GNT, B_PMAC_GNT_P1, 0xc, phy_idx as u8)?;
        card.bb_set_at(R_ANT_CHBW, B_ANT_BT_SHARE, 0, phy_idx as u8)?;
        card.bb_set_at(R_FC0INV_SBW, B_RX_BT_SG0, 0, phy_idx as u8)?;
        card.bb_set_at(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_rfk_mlo_ctrl`
pub(crate) fn rfk_mlo_ctrl<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut syn_pow: u32 = 0;
    'set_rfk_reload: {
        match card.mlo_dbcc_mode {
            MLO_0_PLUS_2_1RF => {
                syn_pow = RF_SYN_OFF_ON;
            }
            MLO_1_PLUS_1_1RF | DBCC_LEGACY => {
                syn_pow = RF_SYN_ALLON;
            }
            _ => {
                syn_pow = RF_SYN_ON_OFF;
            }
        }
        set_syn01(card, syn_pow)?;
    }
    chlk_reload(card)?;
    Ok(())
}

/// `rtw8922a_chlk_ktbl_sel`
pub(crate) fn chlk_ktbl_sel<L: Link>(card: &mut Card<L>, kpath: u8, idx: u8) -> Done<L> {
    let mut tmp: u32 = 0;
    if idx > 2 {
        return Ok(());
    }
    if (kpath as u32 & RF_A) != 0 {
        card.bb_set(R_COEF_SEL, B_COEF_SEL_EN, 1)?;
        card.bb_set(R_COEF_SEL, B_COEF_SEL_IQC_V1, idx as u32)?;
        card.bb_set(R_COEF_SEL, B_COEF_SEL_MDPD_V1, idx as u32)?;
        card.rf_set(0, RR_MODOPT, RR_TXG_SEL, 4 | idx as u32)?;
        tmp = card.bb_get(R_COEF_SEL, 1)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G3, tmp)?;
        tmp = card.bb_get(R_COEF_SEL, 2)?;
        card.bb_set(R_CFIR_LUT, B_CFIR_LUT_G5, tmp)?;
    }
    if (kpath as u32 & RF_B) != 0 {
        card.bb_set(R_COEF_SEL_C1, B_COEF_SEL_EN, 1)?;
        card.bb_set(R_COEF_SEL_C1, B_COEF_SEL_IQC_V1, idx as u32)?;
        card.bb_set(R_COEF_SEL_C1, B_COEF_SEL_MDPD_V1, idx as u32)?;
        card.rf_set(1, RR_MODOPT, RR_TXG_SEL, 4 | idx as u32)?;
        tmp = card.bb_get(R_COEF_SEL_C1, 1)?;
        card.bb_set(R_CFIR_LUT_C1, B_CFIR_LUT_G3, tmp)?;
        tmp = card.bb_get(R_COEF_SEL_C1, 2)?;
        card.bb_set(R_CFIR_LUT_C1, B_CFIR_LUT_G5, tmp)?;
    }
    Ok(())
}

/// `rtw8922a_set_txpwr_diff`
pub(crate) fn set_txpwr_diff<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let pwr_ofst: i16 = 0;
    let chip = card.chip;
    let mut path_ofst: [u32; 2] = [0, 0x100];
    let mut txpwr_ref: &[RegDef] = &[];
    let tssi_k_base: i16 = 0x12;
    let tssi_k_ofst: i16 = (pwr_ofst as i32)
        .wrapping_abs()
        .wrapping_add(tssi_k_base as i32) as i16;
    let mut ofst_dec: [i16; 2] = [0; 2];
    let mut tssi_k: [i16; 2] = [0; 2];
    let mut pwr_ref_ofst: i16 = 0;
    let mut pwr_ref: i16 = 0;
    if card.hal.cv == 0 {
        pwr_ref = 0x10;
    }
    pwr_ref = (pwr_ref as i32).wrapping_shl(chip.txpwr_factor_rf as u32) as i16;
    pwr_ref_ofst = (pwr_ref as i32
        - phy_be::phy_txpwr_bb_to_rf(card, (pwr_ofst as i32).wrapping_abs() as i8)? as i32)
        as i16;
    ofst_dec[0] = if pwr_ofst > 0 { pwr_ref } else { pwr_ref_ofst };
    ofst_dec[1] = if pwr_ofst > 0 { pwr_ref_ofst } else { pwr_ref };
    tssi_k[0] = if pwr_ofst > 0 {
        tssi_k_base
    } else {
        tssi_k_ofst
    };
    tssi_k[1] = if pwr_ofst > 0 {
        tssi_k_ofst
    } else {
        tssi_k_base
    };
    for i in 0..2 {
        txpwr_ref = &TXPWR_REF[phy_idx as usize];
        card.bb_set(
            txpwr_ref[0].addr.wrapping_add(path_ofst[i as usize]),
            txpwr_ref[0].mask,
            ofst_dec[i as usize] as u32,
        )?;
        card.bb_set(
            txpwr_ref[1].addr.wrapping_add(path_ofst[i as usize]),
            txpwr_ref[1].mask,
            ofst_dec[i as usize] as u32,
        )?;
        card.bb_set(
            txpwr_ref[2].addr.wrapping_add(path_ofst[i as usize]),
            txpwr_ref[2].mask,
            tssi_k[i as usize] as u32,
        )?;
    }
    Ok(())
}

/// `rtw8922a_set_txpwr_sar_diff`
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
    sar_rf = phy_be::phy_txpwr_mac_to_rf(card, sar_mac)?;
    card.bb_set(R_P0_TXPWRB_BE, B_TXPWRB_MAX_BE, sar_rf as u32)?;
    sar_mac = 0x3f;
    sar_rf = phy_be::phy_txpwr_mac_to_rf(card, sar_mac)?;
    card.bb_set(R_P1_TXPWRB_BE, B_TXPWRB_MAX_BE, sar_rf as u32)?;
    Ok(())
}

/// `rtw8922a_set_tx_shape`
pub(crate) fn set_tx_shape<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let band: u8 = chan.band_type as u8;
    let mut tx_shape_idx: u8 = 0;
    tx_shape_idx = card.tx_shape(band, 1);
    if tx_shape_idx == 0 {
        bb_tx_triangular(card, false, phy_idx)?;
    } else {
        bb_tx_triangular(card, true, phy_idx)?;
    }
    Ok(())
}

/// `rtw8922a_bbmcu_cr_init`
pub(crate) fn bbmcu_cr_init<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    if phy_idx == RTW89_PHY_0 {
        card.bbmcu_list(&BB_MCU0_INIT_REG, phy_idx as u8)?;
    } else {
        card.bbmcu_list(&BB_MCU1_INIT_REG, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_ctrl_mlo`
pub(crate) fn ctrl_mlo<L: Link>(card: &mut Card<L>, mode: u32) -> Done<L, i32> {
    if mode == MLO_1_PLUS_1_1RF || mode == DBCC_LEGACY {
        card.bb_set(R_DBCC, B_DBCC_EN, 1)?;
        card.bb_set(R_DBCC_FA, B_DBCC_FA, 0)?;
    } else if mode == MLO_2_PLUS_0_1RF || mode == MLO_0_PLUS_2_1RF || mode == MLO_DBCC_NOT_SUPPORT {
        card.bb_set(R_DBCC, B_DBCC_EN, 0)?;
        card.bb_set(R_DBCC_FA, B_DBCC_FA, 1)?;
    } else {
        return Ok(-95);
    }
    {
        let v75 = phy_be::chan_get(card, 0)?.band_width;
        ctrl_afe_dac(card, v75, RF_PATH_A)?
    };
    {
        let v76 = phy_be::chan_get(card, 0)?.band_width;
        ctrl_afe_dac(card, v76, RF_PATH_B)?
    };
    card.bb_set(R_EMLSR, B_EMLSR_PARM, 0x6180)?;
    if mode == MLO_2_PLUS_0_1RF {
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xbbab)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xaba9)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xeba9)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xeaa9)?;
    } else if mode == MLO_0_PLUS_2_1RF {
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xbbab)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xafff)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xefff)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xeeff)?;
    } else if mode == MLO_1_PLUS_1_1RF || mode == DBCC_LEGACY {
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0x7bab)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0x3bab)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0x3aab)?;
    } else {
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0x180)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0)?;
    }
    Ok(0)
}

/// `rtw8922a_set_channel_bb`
pub(crate) fn set_channel_bb<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let cck_en: bool = chan.band_type == RTW89_BAND_2G;
    let pri_sb: u8 = chan.pri_sb_idx;
    if cck_en {
        ctrl_sco_cck(card, chan.primary_channel, chan.band_width, phy_idx)?;
    }
    ctrl_ch(card, chan, phy_idx)?;
    ctrl_bw(card, pri_sb, chan.band_width as u8, phy_idx)?;
    ctrl_cck_en(card, cck_en, phy_idx)?;
    spur_elimination(card, chan, phy_idx)?;
    card.bb_set_at(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1, phy_idx as u8)?;
    tssi_reset(card, RF_PATH_AB, phy_idx)?;
    Ok(())
}

/// `rtw8922a_set_channel_mac`
pub(crate) fn set_channel_mac<L: Link>(card: &mut Card<L>, chan: &Chan, mac_idx: u8) -> Done<L> {
    let sub_carr: u32 = card.by_band(R_BE_TX_SUB_BAND_VALUE, mac_idx);
    let chk_rate: u32 = card.by_band(R_BE_TXRATE_CHK, mac_idx);
    let rf_mod: u32 = card.by_band(R_BE_WMAC_RFMOD, mac_idx);
    let mut txsb20: u8 = 0;
    let mut txsb40: u8 = 0;
    let mut txsb80: u8 = 0;
    let mut rf_mod_val: u8 = 0;
    let mut chk_rate_mask: u8 = 0;
    let mut txsb: u32 = 0;
    let mut reg: u32 = 0;
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_160 => {
            txsb80 = phy_be::phy_get_txsb(card, chan, RTW89_CHANNEL_WIDTH_80)?;
            txsb40 = phy_be::phy_get_txsb(card, chan, RTW89_CHANNEL_WIDTH_40)?;
            txsb20 = phy_be::phy_get_txsb(card, chan, RTW89_CHANNEL_WIDTH_20)?;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            txsb40 = phy_be::phy_get_txsb(card, chan, RTW89_CHANNEL_WIDTH_40)?;
            txsb20 = phy_be::phy_get_txsb(card, chan, RTW89_CHANNEL_WIDTH_20)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            txsb20 = phy_be::phy_get_txsb(card, chan, RTW89_CHANNEL_WIDTH_20)?;
        }
        _ => {}
    }
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_160 => {
            rf_mod_val = 3;
            txsb = ((txsb20 as u32 & B_BE_TXSB_20M_MASK)
                | (((txsb40 as u32) << 4) & B_BE_TXSB_40M_MASK))
                | (((txsb80 as u32) << 8) & B_BE_TXSB_80M_MASK);
        }
        RTW89_CHANNEL_WIDTH_80 => {
            rf_mod_val = 2;
            txsb = (txsb20 as u32 & B_BE_TXSB_20M_MASK)
                | (((txsb40 as u32) << 4) & B_BE_TXSB_40M_MASK);
        }
        RTW89_CHANNEL_WIDTH_40 => {
            rf_mod_val = 1;
            txsb = txsb20 as u32 & B_BE_TXSB_20M_MASK;
        }
        _ => {
            rf_mod_val = 0;
            txsb = 0;
        }
    }
    if txsb20 <= 0xf {
        txsb |= (1u32.wrapping_shl(txsb20 as u32) << 16) & B_BE_PRI20_BITMAP_MASK;
    }
    card.set8(rf_mod, B_BE_WMAC_RFMOD_MASK, rf_mod_val)?;
    card.write(sub_carr, txsb)?;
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
    match chan.band_width {
        RTW89_CHANNEL_WIDTH_320
        | RTW89_CHANNEL_WIDTH_160
        | RTW89_CHANNEL_WIDTH_80
        | RTW89_CHANNEL_WIDTH_40 => {
            reg = card.by_band(R_BE_PREBKF_CFG_1, mac_idx);
            card.set(reg, B_BE_SIFS_MACTXEN_T1_MASK, 0x41)?;
            reg = card.by_band(R_BE_MUEDCA_EN, mac_idx);
            card.set(reg, B_BE_SIFS_MACTXEN_TB_T1_MASK, 0x41)?;
        }
        _ => {
            reg = card.by_band(R_BE_PREBKF_CFG_1, mac_idx);
            card.set(reg, B_BE_SIFS_MACTXEN_T1_MASK, 0x3f)?;
            reg = card.by_band(R_BE_MUEDCA_EN, mac_idx);
            card.set(reg, B_BE_SIFS_MACTXEN_TB_T1_MASK, 0x3e)?;
        }
    }
    Ok(())
}

/// `rtw8922a_set_channel_rf`
pub(crate) fn set_channel_rf<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    ctl_band_ch_bw(card, phy_idx, chan)?;
    Ok(())
}

/// `rtw8922a_hal_reset`
pub(crate) fn hal_reset<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    mac_idx: u32,
    band: u32,
    tx_en: &mut u32,
    enter: bool,
) -> Done<L> {
    if enter {
        card.hold_sending(mac_idx as u8, tx_en, RTW89_SCH_TX_SEL_ALL)?;
        mac_be::mac_cfg_ppdu_status(card, mac_idx as u8, false)?;
        dfs_en(card, false, phy_idx)?;
        tssi_cont_en_phyidx(card, false, phy_idx as u8)?;
        adc_en(card, false, phy_idx as u8)?;
        card.wait(0x28)?;
        bb_reset_en(card, band, false, phy_idx)?;
    } else {
        mac_be::mac_cfg_ppdu_status(card, mac_idx as u8, true)?;
        adc_en(card, true, phy_idx as u8)?;
        dfs_en(card, true, phy_idx)?;
        tssi_cont_en_phyidx(card, true, phy_idx as u8)?;
        bb_reset_en(card, band, true, phy_idx)?;
        card.go_on_sending(mac_idx as u8, *tx_en)?;
    }
    Ok(())
}

/// `rtw8922a_post_set_channel_bb`
pub(crate) fn post_set_channel_bb<L: Link>(card: &mut Card<L>, mode: u32, phy_idx: u32) -> Done<L> {
    digital_pwr_comp(card, phy_idx)?;
    ctrl_mlo(card, mode)?;
    Ok(())
}

/// `rtw8922a_post_set_channel_rf`
pub(crate) fn post_set_channel_rf<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    rfk_mlo_ctrl(card)?;
    Ok(())
}

/// `rtw8922a_pre_set_channel_bb`
pub(crate) fn pre_set_channel_bb<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    if phy_idx == RTW89_PHY_0 {
        card.bb_set(R_DBCC, B_DBCC_EN, 0)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0x6180)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xbbab)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xaba9)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xeba9)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xeaa9)?;
    } else {
        card.bb_set(R_DBCC, B_DBCC_EN, 0)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xbbab)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xafff)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xefff)?;
        card.bb_set(R_EMLSR, B_EMLSR_PARM, 0xeeff)?;
    }
    Ok(())
}

/// `rtw8922a_pre_set_channel_rf`
pub(crate) fn pre_set_channel_rf<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let mut mlo_1_1: bool = false;
    mlo_1_1 = phy_be::is_mlo_1_1(card)?;
    if mlo_1_1 {
        set_syn01(card, RF_SYN_ALLON)?;
    } else if phy_idx == RTW89_PHY_0 {
        set_syn01(card, RF_SYN_ON_OFF)?;
    } else {
        set_syn01(card, RF_SYN_OFF_ON)?;
    }
    card.wait(0x3e8)?;
    Ok(())
}

/// `rtw8922a_rfk_pll_init`
pub(crate) fn rfk_pll_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut ret: i32 = 0;
    let mut tmp: u8 = 0;
    ret = card.side_get(0xe1, &mut tmp)?;
    if ret != 0 {
        return Ok(());
    }
    ret = card.side_set(0xe1, (tmp as u32 | 0xf8) as u8, 0xff)?;
    if ret != 0 {
        return Ok(());
    }
    ret = card.side_get(0xd1, &mut tmp)?;
    if ret != 0 {
        return Ok(());
    }
    ret = card.side_set(0xd1, (tmp as u32 & 0xffffff9f) as u8, 0xff)?;
    if ret != 0 {
        return Ok(());
    }
    ret = card.side_get(0x16, &mut tmp)?;
    if ret != 0 {
        return Ok(());
    }
    ret = card.side_set(0x16, (tmp as u32 | 0x38) as u8, 0xff)?;
    if ret != 0 {
        return Ok(());
    }
    Ok(())
}

/// `rtw8922a_pa_bias_trim`
pub(crate) fn pa_bias_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut pabias_2g: u8 = 0;
    let mut pabias_5g: u8 = 0;
    if !card.pwr_trim.pg_pa_bias_trim {
        return Ok(());
    }
    for i in 0..2 {
        pabias_2g = (card.pwr_trim.pa_bias_trim[i as usize] as u32 & 0xf) as u8;
        pabias_5g = ((card.pwr_trim.pa_bias_trim[i as usize] as u32 & 0xf0) >> 4) as u8;
        card.rf_set(i, RR_BIASA, RR_BIASA_TXG_V1, pabias_2g as u32)?;
        card.rf_set(i, RR_BIASA, RR_BIASA_TXA_V1, pabias_5g as u32)?;
    }
    Ok(())
}

/// `rtw8922a_pad_bias_trim`
pub(crate) fn pad_bias_trim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut pad_bias_2g: u8 = 0;
    let mut pad_bias_5g: u8 = 0;
    if !card.pwr_trim.pg_pa_bias_trim {
        return Ok(());
    }
    for i in 0..2 {
        pad_bias_2g = (card.pwr_trim.pad_bias_trim[i as usize] as u32 & 0xf) as u8;
        pad_bias_5g = ((card.pwr_trim.pad_bias_trim[i as usize] as u32 & 0xf0) >> 4) as u8;
        card.rf_set(i, RR_BIASA, RR_BIASD_TXG_V1, pad_bias_2g as u32)?;
        card.rf_set(i, RR_BIASA, RR_BIASD_TXA_V1, pad_bias_5g as u32)?;
    }
    Ok(())
}

/// `rtw8922a_ctrl_trx_path`
pub(crate) fn ctrl_trx_path<L: Link>(
    card: &mut Card<L>,
    tx_path: u32,
    tx_nss: u8,
    rx_path: u32,
    rx_nss: u8,
) -> Done<L> {
    for phy_idx in 0..=1 {
        ctrl_tx_path_tmac(card, tx_path, phy_idx)?;
        ctrl_rx_path_tmac(card, rx_path, phy_idx)?;
        cfg_rx_nss_limit(card, rx_nss, phy_idx)?;
    }
    Ok(())
}

/// `rtw8922a_set_trx_mask`
pub(crate) fn set_trx_mask<L: Link>(card: &mut Card<L>, path: u8, group: u8, val: u32) -> Done<L> {
    card.rf_set(path, RR_LUTWA, RFREG_MASK, group as u32)?;
    card.rf_set(path, RR_LUTWD0, RFREG_MASK, val)?;
    Ok(())
}

/// `rtw8922a_chlk_reload`
pub(crate) fn chlk_reload<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut s0_tbl: u8 = 0;
    let mut s1_tbl: u8 = 0;
    s0_tbl = 0;
    s1_tbl = 0;
    chlk_ktbl_sel(card, 1, s0_tbl)?;
    chlk_ktbl_sel(card, 2, s1_tbl)?;
    Ok(())
}

/// `rtw8922a_set_syn01`
pub(crate) fn set_syn01<L: Link>(card: &mut Card<L>, syn: u32) -> Done<L> {
    if card.hal.cv == 0 {
        set_syn01_cav(card, syn)?;
    } else {
        set_syn01_cbv(card, syn)?;
    }
    Ok(())
}

/// `rtw8922a_bb_tx_triangular`
pub(crate) fn bb_tx_triangular<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u32) -> Done<L> {
    let ctrl: u8 = (if en { 1 } else { 0 }) as u8;
    card.bb_set_at(R_BEDGE3, B_BEDGE_CFG, ctrl as u32, phy_idx as u8)?;
    Ok(())
}

/// `rtw8922a_ctrl_afe_dac`
pub(crate) fn ctrl_afe_dac<L: Link>(card: &mut Card<L>, bw: u32, path: u32) -> Done<L> {
    let mut cr_ofst: u32 = 0;
    if path == RF_PATH_B {
        cr_ofst = 0x100;
    }
    match bw {
        RTW89_CHANNEL_WIDTH_5
        | RTW89_CHANNEL_WIDTH_10
        | RTW89_CHANNEL_WIDTH_20
        | RTW89_CHANNEL_WIDTH_40
        | RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set(R_AFEDAC0.wrapping_add(cr_ofst), B_AFEDAC0, 0xe)?;
            card.bb_set(R_AFEDAC1.wrapping_add(cr_ofst), B_AFEDAC1, 7)?;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            card.bb_set(R_AFEDAC0.wrapping_add(cr_ofst), B_AFEDAC0, 0xd)?;
            card.bb_set(R_AFEDAC1.wrapping_add(cr_ofst), B_AFEDAC1, 6)?;
        }
        _ => {}
    }
    Ok(())
}

/// `rtw8922a_ctrl_bw`
pub(crate) fn ctrl_bw<L: Link>(card: &mut Card<L>, pri_sb: u8, bw: u8, phy_idx: u32) -> Done<L> {
    match bw as u32 {
        RTW89_CHANNEL_WIDTH_5 => {
            card.bb_set_at(R_ANT_CHBW, B_CHBW_BW, 0, phy_idx as u8)?;
            card.bb_set_at(R_FC0INV_SBW, B_SMALLBW, 1, phy_idx as u8)?;
            card.bb_set_at(R_ANT_CHBW, B_CHBW_PRICH, 0, phy_idx as u8)?;
            card.bb_set_at(R_DAC_CLK, B_DAC_CLK, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP0, B_GAIN_MAP0_EN, 0, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP1, B_GAIN_MAP1_EN, 0, phy_idx as u8)?;
        }
        RTW89_CHANNEL_WIDTH_10 => {
            card.bb_set_at(R_ANT_CHBW, B_CHBW_BW, 0, phy_idx as u8)?;
            card.bb_set_at(R_FC0INV_SBW, B_SMALLBW, 2, phy_idx as u8)?;
            card.bb_set_at(R_ANT_CHBW, B_CHBW_PRICH, 0, phy_idx as u8)?;
            card.bb_set_at(R_DAC_CLK, B_DAC_CLK, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP0, B_GAIN_MAP0_EN, 0, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP1, B_GAIN_MAP1_EN, 0, phy_idx as u8)?;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            card.bb_set_at(R_ANT_CHBW, B_CHBW_BW, 0, phy_idx as u8)?;
            card.bb_set_at(R_FC0INV_SBW, B_SMALLBW, 0, phy_idx as u8)?;
            card.bb_set_at(R_ANT_CHBW, B_CHBW_PRICH, 0, phy_idx as u8)?;
            card.bb_set_at(R_DAC_CLK, B_DAC_CLK, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP0, B_GAIN_MAP0_EN, 0, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP1, B_GAIN_MAP1_EN, 0, phy_idx as u8)?;
        }
        RTW89_CHANNEL_WIDTH_40 => {
            card.bb_set_at(R_ANT_CHBW, B_CHBW_BW, 1, phy_idx as u8)?;
            card.bb_set_at(R_FC0INV_SBW, B_SMALLBW, 0, phy_idx as u8)?;
            card.bb_set_at(R_ANT_CHBW, B_CHBW_PRICH, pri_sb as u32, phy_idx as u8)?;
            card.bb_set_at(R_DAC_CLK, B_DAC_CLK, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP0, B_GAIN_MAP0_EN, 0, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP1, B_GAIN_MAP1_EN, 0, phy_idx as u8)?;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            card.bb_set_at(R_ANT_CHBW, B_CHBW_BW, 2, phy_idx as u8)?;
            card.bb_set_at(R_FC0INV_SBW, B_SMALLBW, 0, phy_idx as u8)?;
            card.bb_set_at(R_ANT_CHBW, B_CHBW_PRICH, pri_sb as u32, phy_idx as u8)?;
            card.bb_set_at(R_DAC_CLK, B_DAC_CLK, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP0, B_GAIN_MAP0_EN, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP1, B_GAIN_MAP1_EN, 1, phy_idx as u8)?;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            card.bb_set_at(R_ANT_CHBW, B_CHBW_BW, 3, phy_idx as u8)?;
            card.bb_set_at(R_FC0INV_SBW, B_SMALLBW, 0, phy_idx as u8)?;
            card.bb_set_at(R_ANT_CHBW, B_CHBW_PRICH, pri_sb as u32, phy_idx as u8)?;
            card.bb_set_at(R_DAC_CLK, B_DAC_CLK, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP0, B_GAIN_MAP0_EN, 1, phy_idx as u8)?;
            card.bb_set_at(R_GAIN_MAP1, B_GAIN_MAP1_EN, 1, phy_idx as u8)?;
        }
        _ => {}
    }
    if bw == 1 {
        card.bb_set_at(R_FC0, B_BW40_2XFFT, 1, phy_idx as u8)?;
    } else {
        card.bb_set_at(R_FC0, B_BW40_2XFFT, 0, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_ctrl_cck_en`
pub(crate) fn ctrl_cck_en<L: Link>(card: &mut Card<L>, cck_en: bool, phy_idx: u32) -> Done<L> {
    if cck_en {
        card.bb_set_at(R_RXCCA_BE1, B_RXCCA_BE1_DIS, 0, phy_idx as u8)?;
        card.bb_set_at(R_UPD_CLK_ADC, B_ENABLE_CCK, 1, phy_idx as u8)?;
        card.bb_set_at(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 0, phy_idx as u8)?;
    } else {
        card.bb_set_at(R_RXCCA_BE1, B_RXCCA_BE1_DIS, 1, phy_idx as u8)?;
        card.bb_set_at(R_UPD_CLK_ADC, B_ENABLE_CCK, 0, phy_idx as u8)?;
        card.bb_set_at(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 1, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_ctrl_ch`
pub(crate) fn ctrl_ch<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut band_sel: [u32; 2] = [0x4160, 0x4560];
    let central_freq: u16 = chan.freq as u16;
    let central_ch: u8 = chan.channel;
    let band: u8 = chan.band_type as u8;
    let is_2g: bool = band == 0;
    let mut chan_idx: u8 = 0;
    let mut sco: u8 = 0;
    if central_freq == 0 {
        return Ok(());
    }
    set_gain(card, chan, RF_PATH_A, phy_idx)?;
    set_gain(card, chan, RF_PATH_B, phy_idx)?;
    for path in 0..2 {
        card.bb_set_at(
            band_sel[path as usize],
            0x4000000,
            u32::from(is_2g),
            phy_idx as u8,
        )?;
    }
    set_rx_gain_normal(card, chan, RF_PATH_A)?;
    set_rx_gain_normal(card, chan, RF_PATH_B)?;
    card.bb_set_at(R_FC0, B_FC0, central_freq as u32, phy_idx as u8)?;
    sco = (0x40000 + central_freq as u32 / 2)
        .checked_div(central_freq as u32)
        .unwrap_or(0) as u8;
    card.bb_set_at(R_FC0INV_SBW, B_FC0_INV, sco as u32, phy_idx as u8)?;
    if band == 0 {
        set_cck_parameters(card, central_ch, phy_idx)?;
    }
    card.bb.chan_idx_code.center_ch = phy_be::encode_chan_idx(card, chan.channel, band)?;
    card.bb.chan_idx_code.primary_ch = phy_be::encode_chan_idx(card, chan.primary_channel, band)?;
    chan_idx = card.bb.chan_idx_code.primary_ch;
    card.bb_set_at(R_MAC_PIN_SEL, B_CH_IDX_SEG0, chan_idx as u32, phy_idx as u8)?;
    Ok(())
}

/// `rtw8922a_ctrl_sco_cck`
pub(crate) fn ctrl_sco_cck<L: Link>(
    card: &mut Card<L>,
    primary_ch: u8,
    bw: u32,
    phy_idx: u32,
) -> Done<L, i32> {
    let mut ch_element: u8 = 0;
    if primary_ch > 0xe || primary_ch == 0 {
        return Ok(-22);
    }
    ch_element = (primary_ch as i32 - 1) as u8;
    card.bb_set_at(
        R_BK_FC0INV,
        B_BK_FC0INV,
        SCO_BARKER_THRESHOLD[ch_element as usize],
        phy_idx as u8,
    )?;
    card.bb_set_at(
        R_CCK_FC0INV,
        B_CCK_FC0INV,
        SCO_CCK_THRESHOLD[ch_element as usize],
        phy_idx as u8,
    )?;
    Ok(0)
}

/// `rtw8922a_spur_elimination`
pub(crate) fn spur_elimination<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    set_csi_tone_idx(card, chan, phy_idx)?;
    set_nbi_tone_idx(card, chan, RF_PATH_A, phy_idx)?;
    set_nbi_tone_idx(card, chan, RF_PATH_B, phy_idx)?;
    Ok(())
}

/// `rtw8922a_tssi_reset`
pub(crate) fn tssi_reset<L: Link>(card: &mut Card<L>, path: u32, phy_idx: u32) -> Done<L> {
    if card.mlo_dbcc_mode == MLO_1_PLUS_1_1RF {
        if phy_idx == RTW89_PHY_0 {
            card.bb_set(R_TXPWR_RSTA, B_TXPWR_RSTA, 0)?;
            card.bb_set(R_TXPWR_RSTA, B_TXPWR_RSTA, 1)?;
        } else {
            card.bb_set(R_TXPWR_RSTB, B_TXPWR_RSTB, 0)?;
            card.bb_set(R_TXPWR_RSTB, B_TXPWR_RSTB, 1)?;
        }
    } else {
        card.bb_set(R_TXPWR_RSTA, B_TXPWR_RSTA, 0)?;
        card.bb_set(R_TXPWR_RSTA, B_TXPWR_RSTA, 1)?;
        card.bb_set(R_TXPWR_RSTB, B_TXPWR_RSTB, 0)?;
        card.bb_set(R_TXPWR_RSTB, B_TXPWR_RSTB, 1)?;
    }
    Ok(())
}

/// `rtw8922a_ctl_band_ch_bw`
pub(crate) fn ctl_band_ch_bw<L: Link>(card: &mut Card<L>, phy: u32, chan: &Chan) -> Done<L> {
    let mut rf_addr: [u32; 2] = [RR_CFGCH, RR_CFGCH_V1];
    let mut rf_reg: [[u32; 2]; 2] = [[0; 2]; 2];
    let mut synpath: u8 = 0;
    let mut rf18: u32 = 0;
    let mut kpath: u8 = 0;
    rf_reg[0][0] = card.rf_get(0, rf_addr[0], RFREG_MASK)?;
    rf_reg[0][1] = card.rf_get(0, rf_addr[1], RFREG_MASK)?;
    rf_reg[1][0] = card.rf_get(1, rf_addr[0], RFREG_MASK)?;
    rf_reg[1][1] = card.rf_get(1, rf_addr[1], RFREG_MASK)?;
    kpath = phy_be::phy_get_kpath(card, phy)? as u8;
    synpath = phy_be::phy_get_syn_sel(card, phy)? as u8;
    rf18 = card.rf_get(synpath, RR_CFGCH, RFREG_MASK)?;
    if rf18 == INV_RF_DATA {
        return Ok(());
    }
    for path in 0..2 {
        if (kpath as u32 & (1u32 << path as u32)) == 0 {
            continue;
        }
        for i in 0..2 {
            if rf_reg[path as usize][i as usize] == INV_RF_DATA {
                return Ok(());
            }
            rf_reg[path as usize][i as usize] &=
                !(((RR_CFGCH_BAND1 | RR_CFGCH_BW_V2) | RR_CFGCH_BAND0) | RR_CFGCH_CH);
            rf_reg[path as usize][i as usize] |= chan_to_rf18_val(card, chan)?;
            card.rf_set(
                path,
                rf_addr[i as usize],
                RFREG_MASK,
                rf_reg[path as usize][i as usize],
            )?;
            card.wait(0x64)?;
        }
    }
    if card.hal.cv != 0 {
        return Ok(());
    }
    if chan.band_type == RTW89_BAND_2G {
        card.rf_set(0, RR_LUTWE, RFREG_MASK, 0x80000)?;
        card.rf_set(0, RR_LUTWA, RFREG_MASK, 3)?;
        card.rf_set(0, RR_LUTWD1, RFREG_MASK, 0xc990)?;
        card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0xebe38)?;
        card.rf_set(0, RR_LUTWE, RFREG_MASK, 0)?;
    } else {
        card.rf_set(0, RR_LUTWE, RFREG_MASK, 0x80000)?;
        card.rf_set(0, RR_LUTWA, RFREG_MASK, 3)?;
        card.rf_set(0, RR_LUTWD1, RFREG_MASK, 0xc190)?;
        card.rf_set(0, RR_LUTWD0, RFREG_MASK, 0xebe38)?;
        card.rf_set(0, RR_LUTWE, RFREG_MASK, 0)?;
    }
    Ok(())
}

/// `rtw8922a_adc_en`
pub(crate) fn adc_en<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u8) -> Done<L> {
    if card.mlo_dbcc_mode == MLO_1_PLUS_1_1RF {
        if phy_idx == 0 {
            adc_en_path(card, RF_PATH_A, en)?;
        } else {
            adc_en_path(card, RF_PATH_B, en)?;
        }
    } else {
        adc_en_path(card, RF_PATH_A, en)?;
        adc_en_path(card, RF_PATH_B, en)?;
    }
    Ok(())
}

/// `rtw8922a_bb_reset_en`
pub(crate) fn bb_reset_en<L: Link>(
    card: &mut Card<L>,
    band: u32,
    en: bool,
    phy_idx: u32,
) -> Done<L> {
    if en {
        card.bb_set_at(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1, phy_idx as u8)?;
        if band == RTW89_BAND_2G {
            card.bb_set_at(R_RXCCA_BE1, B_RXCCA_BE1_DIS, 0, phy_idx as u8)?;
        }
        card.bb_set_at(R_PD_CTRL, B_PD_HIT_DIS, 0, phy_idx as u8)?;
    } else {
        card.bb_set_at(R_RXCCA_BE1, B_RXCCA_BE1_DIS, 1, phy_idx as u8)?;
        card.bb_set_at(R_PD_CTRL, B_PD_HIT_DIS, 1, phy_idx as u8)?;
        card.wait(1)?;
        card.bb_set_at(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_dfs_en`
pub(crate) fn dfs_en<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u32) -> Done<L> {
    dfs_en_idx(card, phy_idx, RF_PATH_A, en)?;
    dfs_en_idx(card, phy_idx, RF_PATH_B, en)?;
    Ok(())
}

/// `rtw8922a_tssi_cont_en_phyidx`
pub(crate) fn tssi_cont_en_phyidx<L: Link>(card: &mut Card<L>, en: bool, phy_idx: u8) -> Done<L> {
    if card.mlo_dbcc_mode == MLO_1_PLUS_1_1RF {
        if phy_idx == 0 {
            tssi_cont_en(card, en, RF_PATH_A)?;
        } else {
            tssi_cont_en(card, en, RF_PATH_B)?;
        }
    } else {
        tssi_cont_en(card, en, RF_PATH_A)?;
        tssi_cont_en(card, en, RF_PATH_B)?;
    }
    Ok(())
}

/// `rtw8922a_digital_pwr_comp`
pub(crate) fn digital_pwr_comp<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let chan = card.channel;
    let band: u8 = chan.band_type as u8;
    let mut path: u8 = 0;
    if card.mlo_dbcc_mode == MLO_1_PLUS_1_1RF {
        if phy_idx == RTW89_PHY_0 {
            path = 0;
        } else {
            path = 1;
        }
        set_digital_pwr_comp(card, band, 1, path as u32)?;
    } else {
        set_digital_pwr_comp(card, band, 2, RF_PATH_A)?;
        set_digital_pwr_comp(card, band, 2, RF_PATH_B)?;
    }
    Ok(())
}

/// `rtw8922a_cfg_rx_nss_limit`
pub(crate) fn cfg_rx_nss_limit<L: Link>(
    card: &mut Card<L>,
    rx_nss: u8,
    phy_idx: u32,
) -> Done<L, i32> {
    if rx_nss == 1 {
        card.bb_set_at(R_BRK_R, B_HTMCS_LMT, 0, phy_idx as u8)?;
        card.bb_set_at(R_BRK_R, B_VHTMCS_LMT, 0, phy_idx as u8)?;
        card.bb_set_at(R_BRK_HE, B_N_USR_MAX, HE_N_USER_MAX_8922A, phy_idx as u8)?;
        card.bb_set_at(R_BRK_HE, B_NSS_MAX, 0, phy_idx as u8)?;
        card.bb_set_at(R_BRK_HE, B_TB_NSS_MAX, 0, phy_idx as u8)?;
        card.bb_set_at(R_BRK_EHT, B_RXEHT_NSS_MAX, 0, phy_idx as u8)?;
        card.bb_set_at(R_BRK_RXEHT, B_RXEHTTB_NSS_MAX, 0, phy_idx as u8)?;
        card.bb_set_at(
            R_BRK_RXEHT,
            B_RXEHT_N_USER_MAX,
            HE_N_USER_MAX_8922A,
            phy_idx as u8,
        )?;
    } else if rx_nss == 2 {
        card.bb_set_at(R_BRK_R, B_HTMCS_LMT, 1, phy_idx as u8)?;
        card.bb_set_at(R_BRK_R, B_VHTMCS_LMT, 1, phy_idx as u8)?;
        card.bb_set_at(R_BRK_HE, B_N_USR_MAX, HE_N_USER_MAX_8922A, phy_idx as u8)?;
        card.bb_set_at(R_BRK_HE, B_NSS_MAX, 1, phy_idx as u8)?;
        card.bb_set_at(R_BRK_HE, B_TB_NSS_MAX, 1, phy_idx as u8)?;
        card.bb_set_at(R_BRK_EHT, B_RXEHT_NSS_MAX, 1, phy_idx as u8)?;
        card.bb_set_at(R_BRK_RXEHT, B_RXEHTTB_NSS_MAX, 1, phy_idx as u8)?;
        card.bb_set_at(
            R_BRK_RXEHT,
            B_RXEHT_N_USER_MAX,
            HE_N_USER_MAX_8922A,
            phy_idx as u8,
        )?;
    } else {
        return Ok(-22);
    }
    Ok(0)
}

/// `rtw8922a_ctrl_rx_path_tmac`
pub(crate) fn ctrl_rx_path_tmac<L: Link>(
    card: &mut Card<L>,
    rx_path: u32,
    phy_idx: u32,
) -> Done<L, i32> {
    let rx_nss: u8 = (if rx_path == RF_PATH_AB { 2 } else { 1 }) as u8;
    card.bb_set_at(R_ANT_CHBW, B_ANT_RX_SG0, 0, phy_idx as u8)?;
    if rx_path == RF_PATH_A {
        card.bb_set_at(R_ANT_CHBW, B_ANT_RX_SG0, 1, phy_idx as u8)?;
        card.bb_set_at(R_FC0INV_SBW, B_RX_1RCCA, 1, phy_idx as u8)?;
        cfg_rx_nss_limit(card, rx_nss, phy_idx)?;
        tssi_reset(card, rx_path, phy_idx)?;
    } else if rx_path == RF_PATH_B {
        card.bb_set_at(R_ANT_CHBW, B_ANT_RX_SG0, 2, phy_idx as u8)?;
        card.bb_set_at(R_FC0INV_SBW, B_RX_1RCCA, 2, phy_idx as u8)?;
        cfg_rx_nss_limit(card, rx_nss, phy_idx)?;
        tssi_reset(card, rx_path, phy_idx)?;
    } else if rx_path == RF_PATH_AB {
        card.bb_set_at(R_ANT_CHBW, B_ANT_RX_SG0, 3, phy_idx as u8)?;
        card.bb_set_at(R_FC0INV_SBW, B_RX_1RCCA, 3, phy_idx as u8)?;
        cfg_rx_nss_limit(card, rx_nss, phy_idx)?;
        tssi_reset(card, rx_path, phy_idx)?;
    } else {
        return Ok(-22);
    }
    Ok(0)
}

/// `rtw8922a_ctrl_tx_path_tmac`
pub(crate) fn ctrl_tx_path_tmac<L: Link>(
    card: &mut Card<L>,
    tx_path: u32,
    phy_idx: u32,
) -> Done<L, i32> {
    let mut path_com_cr: [Reg2Def; 7] = [
        Reg2Def {
            addr: 0x11a00,
            data: 0x21c86900,
        },
        Reg2Def {
            addr: 0x11a04,
            data: 0xe4e433,
        },
        Reg2Def {
            addr: 0x11a08,
            data: 0x39390cc9,
        },
        Reg2Def {
            addr: 0x11a0c,
            data: 0x4e433240,
        },
        Reg2Def {
            addr: 0x11a10,
            data: 0x90cc900e,
        },
        Reg2Def {
            addr: 0x11a14,
            data: 0x240393,
        },
        Reg2Def {
            addr: 0x11a18,
            data: 0x201c8600,
        },
    ];
    let mut ret: i32 = 0;
    let mut reg: u32 = 0;
    card.bb_set_at(R_MAC_SEL, B_MAC_SEL, 0, phy_idx as u8)?;
    if tx_path == RF_PATH_A {
        path_com_cr[0].data = 0x21c82900;
        path_com_cr[1].data = 0xe4e431;
        path_com_cr[2].data = 0x39390c49;
        path_com_cr[3].data = 0x4e431240;
        path_com_cr[4].data = 0x90c4900e;
        path_com_cr[6].data = 0x201c8200;
    } else if tx_path == RF_PATH_B {
        path_com_cr[0].data = 0x21c04900;
        path_com_cr[1].data = 0xe4e032;
        path_com_cr[2].data = 0x39380c89;
        path_com_cr[3].data = 0x4e032240;
        path_com_cr[4].data = 0x80c8900e;
        path_com_cr[6].data = 0x201c0400;
    } else if tx_path == RF_PATH_AB {
        path_com_cr[0].data = 0x21c86900;
        path_com_cr[1].data = 0xe4e433;
        path_com_cr[2].data = 0x39390cc9;
        path_com_cr[3].data = 0x4e433240;
        path_com_cr[4].data = 0x90cc900e;
        path_com_cr[6].data = 0x201c8600;
    } else {
        ret = -22;
    }
    for i in 0..7 {
        reg = card.by_band(path_com_cr[i as usize].addr, phy_idx as u8);
        card.write(reg, path_com_cr[i as usize].data)?;
    }
    Ok(ret)
}

/// `rtw8922a_set_syn01_cav`
pub(crate) fn set_syn01_cav<L: Link>(card: &mut Card<L>, syn: u32) -> Done<L> {
    if syn == RF_SYN_ALLON {
        card.rf_set(0, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(0, RR_POW, RR_POW_SYN, 2)?;
        card.rf_set(0, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 2)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 3)?;
    } else if syn == RF_SYN_ON_OFF {
        card.rf_set(0, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(0, RR_POW, RR_POW_SYN, 2)?;
        card.rf_set(0, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 0)?;
    } else if syn == RF_SYN_OFF_ON {
        card.rf_set(0, RR_POW, RR_POW_SYN, 0)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 3)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 2)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 3)?;
    } else if syn == RF_SYN_ALLOFF {
        card.rf_set(0, RR_POW, RR_POW_SYN, 0)?;
        card.rf_set(1, RR_POW, RR_POW_SYN, 0)?;
    }
    Ok(())
}

/// `rtw8922a_set_syn01_cbv`
pub(crate) fn set_syn01_cbv<L: Link>(card: &mut Card<L>, syn: u32) -> Done<L> {
    if syn == RF_SYN_ALLON {
        card.rf_set(0, RR_POW, RR_POW_SYN_V1, 0xf)?;
        card.rf_set(1, RR_POW, RR_POW_SYN_V1, 0xf)?;
    } else if syn == RF_SYN_ON_OFF {
        card.rf_set(0, RR_POW, RR_POW_SYN_V1, 0xf)?;
        card.rf_set(1, RR_POW, RR_POW_SYN_V1, 0)?;
    } else if syn == RF_SYN_OFF_ON {
        card.rf_set(0, RR_POW, RR_POW_SYN_V1, 0)?;
        card.rf_set(1, RR_POW, RR_POW_SYN_V1, 0xf)?;
    } else if syn == RF_SYN_ALLOFF {
        card.rf_set(0, RR_POW, RR_POW_SYN_V1, 0)?;
        card.rf_set(1, RR_POW, RR_POW_SYN_V1, 0)?;
    }
    Ok(())
}

/// `rtw8922a_set_cck_parameters`
pub(crate) fn set_cck_parameters<L: Link>(
    card: &mut Card<L>,
    central_ch: u8,
    phy_idx: u32,
) -> Done<L> {
    if central_ch == 0xe {
        card.bb_set_at(R_PCOEFF01, B_PCOEFF01, 0x3b13ff, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF23, B_PCOEFF23, 0x1c42de, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF45, B_PCOEFF45, 0xfdb0ad, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF67, B_PCOEFF67, 0xf60f6e, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF89, B_PCOEFF89, 0xfd8f92, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFFAB, B_PCOEFFAB, 0x2d011, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFFCD, B_PCOEFFCD, 0x1c02c, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFFEF, B_PCOEFFEF, 0xfff00a, phy_idx as u8)?;
    } else {
        card.bb_set_at(R_PCOEFF01, B_PCOEFF01, 0x3a63ca, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF23, B_PCOEFF23, 0x2a833f, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF45, B_PCOEFF45, 0x1491f8, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF67, B_PCOEFF67, 0x3c0b0, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFF89, B_PCOEFF89, 0xfccff1, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFFAB, B_PCOEFFAB, 0xfccfc3, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFFCD, B_PCOEFFCD, 0xfebfdc, phy_idx as u8)?;
        card.bb_set_at(R_PCOEFFEF, B_PCOEFFEF, 0xffdff7, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_set_gain`
pub(crate) fn set_gain<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    path: u32,
    phy_idx: u32,
) -> Done<L> {
    set_lna_tia_gain(card, chan, path, phy_idx)?;
    set_rpl_gain(card, chan, path, phy_idx)?;
    Ok(())
}

/// `rtw8922a_set_rx_gain_normal`
pub(crate) fn set_rx_gain_normal<L: Link>(card: &mut Card<L>, chan: &Chan, path: u32) -> Done<L> {
    if !card.efuse_gain.offset_valid {
        return Ok(());
    }
    if chan.band_type == RTW89_BAND_2G {
        set_rx_gain_normal_cck(card, chan, path)?;
    }
    set_rx_gain_normal_ofdm(card, chan, path)?;
    Ok(())
}

/// `rtw8922a_set_csi_tone_idx`
pub(crate) fn set_csi_tone_idx<L: Link>(card: &mut Card<L>, chan: &Chan, phy_idx: u32) -> Done<L> {
    let mut freq_diff: i32 = 0;
    let mut csi_idx: i32 = 0;
    let mut csi_tone_idx: i32 = 0;
    let mut spur_freq: u32 = 0;
    spur_freq = self::spur_freq(card, chan)?;
    if spur_freq == 0 {
        card.bb_set_at(R_S0S1_CSI_WGT, B_S0S1_CSI_WGT_EN, 0, phy_idx as u8)?;
        return Ok(());
    }
    freq_diff = spur_freq.wrapping_sub(chan.freq).wrapping_mul(0xf4240) as i32;
    csi_idx = phy_be::s32_div_u32_round_closest(freq_diff, CARRIER_SPACING_78_125);
    phy_be::s32_div_u32_round_down(csi_idx, MAX_TONE_NUM, &mut csi_tone_idx);
    card.bb_set_at(
        R_S0S1_CSI_WGT,
        B_S0S1_CSI_WGT_TONE_IDX,
        csi_tone_idx as u32,
        phy_idx as u8,
    )?;
    card.bb_set_at(R_S0S1_CSI_WGT, B_S0S1_CSI_WGT_EN, 1, phy_idx as u8)?;
    Ok(())
}

/// `rtw8922a_set_nbi_tone_idx`
pub(crate) fn set_nbi_tone_idx<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    path: u32,
    phy_idx: u32,
) -> Done<L> {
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
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            0,
            phy_idx as u8,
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
    nbi_idx = phy_be::s32_div_u32_round_down(freq_diff, CARRIER_SPACING_312_5, &mut nbi_frac_idx);
    if chan.band_width == RTW89_CHANNEL_WIDTH_20 {
        phy_be::s32_div_u32_round_down(nbi_idx.wrapping_add(0x20), 0x40, &mut nbi_tone_idx);
    } else {
        let tone_para: u16 = (if chan.band_width == RTW89_CHANNEL_WIDTH_40 {
            0x80
        } else {
            0x100
        }) as u16;
        phy_be::s32_div_u32_round_down(nbi_idx, tone_para as u32, &mut nbi_tone_idx);
    }
    nbi_frac_tone_idx = phy_be::s32_div_u32_round_closest(nbi_frac_idx, CARRIER_SPACING_78_125);
    if chan.band_width == RTW89_CHANNEL_WIDTH_160 && notch2_chk {
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch2_idx.addr,
            NBI_REG_DEF[path as usize].notch2_idx.mask,
            nbi_tone_idx as u32,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch2_frac_idx.addr,
            NBI_REG_DEF[path as usize].notch2_frac_idx.mask,
            nbi_frac_tone_idx as u32,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            0,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            1,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
            phy_idx as u8,
        )?;
    } else {
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch1_idx.addr,
            NBI_REG_DEF[path as usize].notch1_idx.mask,
            nbi_tone_idx as u32,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch1_frac_idx.addr,
            NBI_REG_DEF[path as usize].notch1_frac_idx.mask,
            nbi_frac_tone_idx as u32,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            0,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch1_en.addr,
            NBI_REG_DEF[path as usize].notch1_en.mask,
            1,
            phy_idx as u8,
        )?;
        card.bb_set_at(
            NBI_REG_DEF[path as usize].notch2_en.addr,
            NBI_REG_DEF[path as usize].notch2_en.mask,
            0,
            phy_idx as u8,
        )?;
    }
    Ok(())
}

/// `rtw8922a_adc_en_path`
pub(crate) fn adc_en_path<L: Link>(card: &mut Card<L>, path: u32, en: bool) -> Done<L> {
    let mut val: u32 = 0;
    val = card.bb_get(R_ADC_FIFO_V1, B_ADC_FIFO_EN_V1)?;
    if en {
        if path == RF_PATH_A {
            val &= 0xfffffffe;
        } else {
            val &= 0xfffffffd;
        }
    } else {
        if path == RF_PATH_A {
            val |= 1;
        } else {
            val |= 2;
        }
    }
    card.bb_set(R_ADC_FIFO_V1, B_ADC_FIFO_EN_V1, val)?;
    Ok(())
}

/// `rtw8922a_dfs_en_idx`
pub(crate) fn dfs_en_idx<L: Link>(
    card: &mut Card<L>,
    phy_idx: u32,
    path: u32,
    en: bool,
) -> Done<L> {
    let path_ofst: u32 = if path == RF_PATH_B { 0x100 } else { 0 };
    if en {
        card.bb_set_at(0x2800u32.wrapping_add(path_ofst), 2, 1, phy_idx as u8)?;
    } else {
        card.bb_set_at(0x2800u32.wrapping_add(path_ofst), 2, 0, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_tssi_cont_en`
pub(crate) fn tssi_cont_en<L: Link>(card: &mut Card<L>, en: bool, path: u32) -> Done<L> {
    let mut tssi_trk_man: [u32; 2] = [R_TSSI_PWR_P0, R_TSSI_PWR_P1];
    if en {
        card.bb_set(tssi_trk_man[path as usize], B_TSSI_CONT_EN, 0)?;
    } else {
        card.bb_set(tssi_trk_man[path as usize], B_TSSI_CONT_EN, 1)?;
    }
    Ok(())
}

/// `rtw8922a_set_digital_pwr_comp`
pub(crate) fn set_digital_pwr_comp<L: Link>(
    card: &mut Card<L>,
    band: u8,
    nss: u8,
    path: u32,
) -> Done<L> {
    let mut ltpc_t0: [u32; 2] = [R_BE_LTPC_T0_PATH0, R_BE_LTPC_T0_PATH1];
    let mut digital_pwr_comp: &[u32] = &[];
    let mut addr: u32 = 0;
    let mut val: u32 = 0;
    let mut i: u32 = 0;
    if nss == 1 {
        if band == 0 {
            digital_pwr_comp = if path == RF_PATH_A {
                &DIGITAL_PWR_COMP_2G_S0_VAL[0]
            } else {
                &DIGITAL_PWR_COMP_2G_S1_VAL[0]
            };
        } else {
            digital_pwr_comp = &DIGITAL_PWR_COMP_VAL[0];
        }
    } else {
        if band == 0 {
            digital_pwr_comp = if path == RF_PATH_A {
                &DIGITAL_PWR_COMP_2G_S0_VAL[1]
            } else {
                &DIGITAL_PWR_COMP_2G_S1_VAL[1]
            };
        } else {
            digital_pwr_comp = &DIGITAL_PWR_COMP_VAL[1];
        }
    }
    addr = ltpc_t0[path as usize];
    i = 0;
    while i < DIGITAL_PWR_COMP_REG_NUM {
        val = digital_pwr_comp[i as usize];
        card.bb_write(addr, val)?;
        i = i.wrapping_add(1);
        addr = addr.wrapping_add(4);
    }
    Ok(())
}

/// `rtw8922a_set_lna_tia_gain`
pub(crate) fn set_lna_tia_gain<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    path: u32,
    phy_idx: u32,
) -> Done<L> {
    let gain_band: u8 = phy_be::subband_to_gain_band(chan.subband_type) as u8;
    let mut bw_type: u32 = 0;
    let mut val: i32 = 0;
    let mut reg: u32 = 0;
    let mut mask: u32 = 0;
    bw_type = if chan.band_width <= RTW89_CHANNEL_WIDTH_40 {
        RTW89_BB_BW_20_40
    } else {
        RTW89_BB_BW_80_160_320
    };
    for i in 0..7 {
        if chan.band_type == RTW89_BAND_2G {
            reg = BB_GAIN_LNA[i as usize].gain_g[path as usize];
            mask = BB_GAIN_LNA[i as usize].gain_g_mask;
        } else {
            reg = BB_GAIN_LNA[i as usize].gain_a[path as usize];
            mask = BB_GAIN_LNA[i as usize].gain_a_mask;
        }
        val = card.bb_gain.be.lna_gain[gain_band as usize][bw_type as usize][path as usize]
            [i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    for i in 0..2 {
        if chan.band_type == RTW89_BAND_2G {
            reg = BB_GAIN_TIA[i as usize].gain_g[path as usize];
            mask = BB_GAIN_TIA[i as usize].gain_g_mask;
        } else {
            reg = BB_GAIN_TIA[i as usize].gain_a[path as usize];
            mask = BB_GAIN_TIA[i as usize].gain_a_mask;
        }
        val = card.bb_gain.be.tia_gain[gain_band as usize][bw_type as usize][path as usize]
            [i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    for i in 0..7 {
        if chan.band_type == RTW89_BAND_2G {
            reg = BB_OP1DB_LNA[i as usize].gain_g[path as usize];
            mask = BB_OP1DB_LNA[i as usize].gain_g_mask;
        } else {
            reg = BB_OP1DB_LNA[i as usize].gain_a[path as usize];
            mask = BB_OP1DB_LNA[i as usize].gain_a_mask;
        }
        val = card.bb_gain.be.lna_op1db[gain_band as usize][bw_type as usize][path as usize]
            [i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    for i in 0..8 {
        if chan.band_type == RTW89_BAND_2G {
            reg = BB_OP1DB_TIA_LNA[i as usize].gain_g[path as usize];
            mask = BB_OP1DB_TIA_LNA[i as usize].gain_g_mask;
        } else {
            reg = BB_OP1DB_TIA_LNA[i as usize].gain_a[path as usize];
            mask = BB_OP1DB_TIA_LNA[i as usize].gain_a_mask;
        }
        val = card.bb_gain.be.tia_lna_op1db[gain_band as usize][bw_type as usize][path as usize]
            [i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_set_rpl_gain`
pub(crate) fn set_rpl_gain<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    path: u32,
    phy_idx: u32,
) -> Done<L> {
    let gain_band: u8 = phy_be::subband_to_gain_band(chan.subband_type) as u8;
    let mut reg_path_ofst: u32 = 0;
    let mut mask: u32 = 0;
    let mut val: i32 = 0;
    let mut reg: u32 = 0;
    if path == RF_PATH_B {
        reg_path_ofst = 0x400;
    }
    for i in 0..8 {
        reg = RPL_COMP_BW160[i as usize].addr | reg_path_ofst;
        mask = RPL_COMP_BW160[i as usize].mask;
        val = card.bb_gain.be.rpl_ofst_160[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    for i in 0..4 {
        reg = RPL_COMP_BW80[i as usize].addr | reg_path_ofst;
        mask = RPL_COMP_BW80[i as usize].mask;
        val = card.bb_gain.be.rpl_ofst_80[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    for i in 0..2 {
        reg = RPL_COMP_BW40[i as usize].addr | reg_path_ofst;
        mask = RPL_COMP_BW40[i as usize].mask;
        val = card.bb_gain.be.rpl_ofst_40[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    for i in 0..1 {
        reg = RPL_COMP_BW20[i as usize].addr | reg_path_ofst;
        mask = RPL_COMP_BW20[i as usize].mask;
        val = card.bb_gain.be.rpl_ofst_20[gain_band as usize][path as usize][i as usize] as i32;
        card.bb_set_at(reg, mask, val as u32, phy_idx as u8)?;
    }
    Ok(())
}

/// `rtw8922a_set_rx_gain_normal_cck`
pub(crate) fn set_rx_gain_normal_cck<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    path: u32,
) -> Done<L> {
    let mut value: i8 = -(card.efuse_gain.offset[path as usize][0] as i32) as i8;
    let fraction: u8 = (value as i32 & 3) as u8;
    if fraction != 0 {
        card.bb_set(
            R_MGAIN_BIAS,
            B_MGAIN_BIAS_BW20,
            ((4 - fraction as i32) << 1) as u32,
        )?;
        card.bb_set(
            R_MGAIN_BIAS,
            B_MGAIN_BIAS_BW40,
            ((4 - fraction as i32) << 1) as u32,
        )?;
        value >>= 2;
        card.bb_set(
            R_CCK_RPL_OFST,
            B_CCK_RPL_OFST,
            ((value as i32 + 1) + 0xdc) as u32,
        )?;
    } else {
        card.bb_set(R_MGAIN_BIAS, B_MGAIN_BIAS_BW20, 0)?;
        card.bb_set(R_MGAIN_BIAS, B_MGAIN_BIAS_BW40, 0)?;
        value >>= 2;
        card.bb_set(R_CCK_RPL_OFST, B_CCK_RPL_OFST, (value as i32 + 0xdc) as u32)?;
    }
    Ok(())
}

/// `rtw8922a_set_rx_gain_normal_ofdm`
pub(crate) fn set_rx_gain_normal_ofdm<L: Link>(
    card: &mut Card<L>,
    chan: &Chan,
    path: u32,
) -> Done<L> {
    let mut rssi_tb_bias_comp: [u32; 2] = [0x41f8, 0x45f8];
    let mut rssi_tb_ext_comp: [u32; 2] = [0x4208, 0x4608];
    let mut rssi_ofst_addr: [u32; 2] = [0x40c8, 0x44c8];
    let mut rpl_bias_comp: [u32; 2] = [0x41e8, 0x45e8];
    let mut rpl_ext_comp: [u32; 2] = [0x41f8, 0x45f8];
    let mut gain_band: u32 = 0;
    let mut v1: i8 = 0;
    let mut v2: i8 = 0;
    let mut v3: i8 = 0;
    let mut value: i32 = 0;
    gain_band = phy_be::subband_to_gain_offset_band_of_ofdm(chan.subband_type);
    value = card.efuse_gain.offset[path as usize][gain_band as usize] as i32;
    card.bb_set(
        rssi_ofst_addr[path as usize],
        0xff000000,
        value.wrapping_add(0xf8) as u32,
    )?;
    value = value.wrapping_mul(-4);
    v1 = value.clamp(-128, 0x7f) as i8;
    value = value.wrapping_sub(v1 as i32);
    v2 = value.clamp(-128, 0x7f) as i8;
    value = value.wrapping_sub(v2 as i32);
    v3 = value.clamp(-128, 0x7f) as i8;
    card.bb_set(rpl_bias_comp[path as usize], 0xff, v1 as u32)?;
    card.bb_set(rpl_ext_comp[path as usize], 0xff, v2 as u32)?;
    card.bb_set(rpl_ext_comp[path as usize], 0xff00, v3 as u32)?;
    card.bb_set(rssi_tb_bias_comp[path as usize], 0xff0000, v1 as u32)?;
    card.bb_set(rssi_tb_ext_comp[path as usize], 0xff0000, v2 as u32)?;
    card.bb_set(rssi_tb_ext_comp[path as usize], 0xff000000, v3 as u32)?;
    Ok(())
}

/// `rtw8922a_spur_freq`
pub(crate) fn spur_freq<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L, u32> {
    Ok(0)
}

pub(crate) static BB_GAIN_LNA: [Rtw8922aBbGain; 7] = [
    Rtw8922aBbGain {
        gain_g: [0x409c, 0x449c],
        gain_a: [0x406c, 0x446c],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x409c, 0x449c],
        gain_a: [0x406c, 0x446c],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff0000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40a0, 0x44a0],
        gain_a: [0x4070, 0x4470],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x40a0, 0x44a0],
        gain_a: [0x4070, 0x4470],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff0000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40a4, 0x44a4],
        gain_a: [0x4074, 0x4474],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x40a4, 0x44a4],
        gain_a: [0x4074, 0x4474],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff0000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40a8, 0x44a8],
        gain_a: [0x4078, 0x4478],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff,
    },
];

pub(crate) static BB_GAIN_TIA: [Rtw8922aBbGain; 2] = [
    Rtw8922aBbGain {
        gain_g: [0x4054, 0x4454],
        gain_a: [0x4054, 0x4454],
        gain_g_mask: 0x7fc0000,
        gain_a_mask: 0x1ff,
    },
    Rtw8922aBbGain {
        gain_g: [0x4058, 0x4458],
        gain_a: [0x4054, 0x4454],
        gain_g_mask: 0x1ff,
        gain_a_mask: 0x3fe00,
    },
];

pub(crate) static BB_MCU0_INIT_REG: [Reg2Def; 10] = [
    Reg2Def {
        addr: 0x6990,
        data: 0,
    },
    Reg2Def {
        addr: 0x6994,
        data: 0,
    },
    Reg2Def {
        addr: 0x6998,
        data: 0,
    },
    Reg2Def {
        addr: 0x6820,
        data: 0xfffffffe,
    },
    Reg2Def {
        addr: 0x6800,
        data: 0xc0000ffe,
    },
    Reg2Def {
        addr: 0x6808,
        data: 0x76543210,
    },
    Reg2Def {
        addr: 0x6814,
        data: 0xbfbfb000,
    },
    Reg2Def {
        addr: 0x6818,
        data: 0x478c009,
    },
    Reg2Def {
        addr: 0x6800,
        data: 0xc0000fff,
    },
    Reg2Def {
        addr: 0x6820,
        data: 0xffffffff,
    },
];

pub(crate) static BB_MCU1_INIT_REG: [Reg2Def; 10] = [
    Reg2Def {
        addr: 0x6990,
        data: 0,
    },
    Reg2Def {
        addr: 0x6994,
        data: 0,
    },
    Reg2Def {
        addr: 0x6998,
        data: 0,
    },
    Reg2Def {
        addr: 0x6820,
        data: 0xfffffffe,
    },
    Reg2Def {
        addr: 0x6800,
        data: 0xc0000ffe,
    },
    Reg2Def {
        addr: 0x6808,
        data: 0x76543210,
    },
    Reg2Def {
        addr: 0x6814,
        data: 0xbfbfb000,
    },
    Reg2Def {
        addr: 0x6818,
        data: 0x478c009,
    },
    Reg2Def {
        addr: 0x6800,
        data: 0xc0000fff,
    },
    Reg2Def {
        addr: 0x6820,
        data: 0xffffffff,
    },
];

pub(crate) static BB_OP1DB_LNA: [Rtw8922aBbGain; 7] = [
    Rtw8922aBbGain {
        gain_g: [0x40ac, 0x44ac],
        gain_a: [0x4078, 0x4478],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff000000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40ac, 0x44ac],
        gain_a: [0x407c, 0x447c],
        gain_g_mask: 0xff0000,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x40ac, 0x44ac],
        gain_a: [0x407c, 0x447c],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff00,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b0, 0x44b0],
        gain_a: [0x407c, 0x447c],
        gain_g_mask: 0xff,
        gain_a_mask: 0xff0000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b0, 0x44b0],
        gain_a: [0x407c, 0x447c],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff000000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b0, 0x44b0],
        gain_a: [0x4080, 0x4480],
        gain_g_mask: 0xff0000,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b0, 0x44b0],
        gain_a: [0x4080, 0x4480],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff00,
    },
];

pub(crate) static BB_OP1DB_TIA_LNA: [Rtw8922aBbGain; 8] = [
    Rtw8922aBbGain {
        gain_g: [0x40b4, 0x44b4],
        gain_a: [0x4080, 0x4480],
        gain_g_mask: 0xff0000,
        gain_a_mask: 0xff000000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b4, 0x44b4],
        gain_a: [0x4084, 0x4484],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b8, 0x44b8],
        gain_a: [0x4084, 0x4484],
        gain_g_mask: 0xff,
        gain_a_mask: 0xff00,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b8, 0x44b8],
        gain_a: [0x4084, 0x4484],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff0000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b8, 0x44b8],
        gain_a: [0x4084, 0x4484],
        gain_g_mask: 0xff0000,
        gain_a_mask: 0xff000000,
    },
    Rtw8922aBbGain {
        gain_g: [0x40b8, 0x44b8],
        gain_a: [0x4088, 0x4488],
        gain_g_mask: 0xff000000,
        gain_a_mask: 0xff,
    },
    Rtw8922aBbGain {
        gain_g: [0x40bc, 0x44bc],
        gain_a: [0x4088, 0x4488],
        gain_g_mask: 0xff,
        gain_a_mask: 0xff00,
    },
    Rtw8922aBbGain {
        gain_g: [0x40bc, 0x44bc],
        gain_a: [0x4088, 0x4488],
        gain_g_mask: 0xff00,
        gain_a_mask: 0xff0000,
    },
];

pub(crate) static BBRST_MASK: [u32; 2] = [B_BE_FEN_BBPLAT_RSTB, B_BE_FEN_BB1PLAT_RSTB];

pub(crate) static DMAC_SYS_MASK: [u32; 2] = [B_BE_DMAC_BB_PHY0_MASK, B_BE_DMAC_BB_PHY1_MASK];

pub(crate) static GLBRST_MASK: [u32; 2] = [B_BE_FEN_BB_IP_RSTN, B_BE_FEN_BB1_IP_RSTN];

pub(crate) static MCU_BOOTRDY_MASK: [u32; 2] = [B_BE_BOOT_RDY0, B_BE_BOOT_RDY1];

pub(crate) static RPL_COMP_BW160: [RegDef; 8] = [
    RegDef {
        addr: 0x41e8,
        mask: 0xff00,
    },
    RegDef {
        addr: 0x41e8,
        mask: 0xff0000,
    },
    RegDef {
        addr: 0x41e8,
        mask: 0xff000000,
    },
    RegDef {
        addr: 0x41ec,
        mask: 0xff,
    },
    RegDef {
        addr: 0x41ec,
        mask: 0xff00,
    },
    RegDef {
        addr: 0x41ec,
        mask: 0xff0000,
    },
    RegDef {
        addr: 0x41ec,
        mask: 0xff000000,
    },
    RegDef {
        addr: 0x41f0,
        mask: 0xff,
    },
];

pub(crate) static RPL_COMP_BW20: [RegDef; 1] = [RegDef {
    addr: 0x41f0,
    mask: 0xff00,
}];

pub(crate) static RPL_COMP_BW40: [RegDef; 2] = [
    RegDef {
        addr: 0x41f0,
        mask: 0xff0000,
    },
    RegDef {
        addr: 0x41f0,
        mask: 0xff000000,
    },
];

pub(crate) static RPL_COMP_BW80: [RegDef; 4] = [
    RegDef {
        addr: 0x41f4,
        mask: 0xff,
    },
    RegDef {
        addr: 0x41f4,
        mask: 0xff00,
    },
    RegDef {
        addr: 0x41f4,
        mask: 0xff0000,
    },
    RegDef {
        addr: 0x41f4,
        mask: 0xff000000,
    },
];

pub(crate) static C2H_REGS: [u32; 4] = [
    R_BE_C2HREG_DATA0,
    R_BE_C2HREG_DATA1,
    R_BE_C2HREG_DATA2,
    R_BE_C2HREG_DATA3,
];

pub(crate) static CHIP_INFO: ChipInfo = ChipInfo {
    chip_id: RTL8922A,
    chip_gen: RTW89_CHIP_BE,
    mac_def: &mac_be::MAC_GEN_BE,
    phy_def: &phy_be::PHY_GEN_BE,
    fifo_size: 0x90000,
    dle_scc_rsvd_size: 0,
    rsvd_ple_ofst: 0x8f800,
    qta_def: QtaDef {
        hfc_param_ini: [
            &HFC_PARAM_INI_PCIE,
            &HFC_PARAM_INI_USB2,
            &HFC_PARAM_INI_USB3,
            &[],
        ],
        dle_mem: [&DLE_MEM_PCIE, &DLE_MEM_USB2, &DLE_MEM_USB3, &[]],
    },
    wde_qempty_acq_grpnum: 4,
    wde_qempty_mgq_grpsel: 4,
    rf_base_addr: [0xe000, 0xf000],
    txpwr_factor_bb: 3,
    txpwr_factor_rf: 2,
    txpwr_factor_mac: 1,
    dig_regs: &DIG_REGS,
    tssi_dbw_table: &PhyTssiDbwTable::NONE,
    support_macid_num: 0x20,
    support_noise: false,
    ul_tb_waveform_ctrl: false,
    hw_sec_hdr: true,
    rf_path_num: 2,
    tx_nss: 2,
    rx_nss: 2,
    acam_num: 0x80,
    bacam_ver: RTW89_BACAM_V1,
    addrcam_ver: 0,
    ppdu_max_usr: 0x10,
    sec_ctrl_efuse_size: 4,
    physical_efuse_size: 0x1300,
    logical_efuse_size: 0x70000,
    limit_efuse_size: 0x40000,
    dav_phy_efuse_size: 0,
    dav_log_efuse_size: 0,
    phycap_addr: 0x1700,
    phycap_size: 0x38,
    para_ver: 0xf,
    h2c_cctl_func_id: H2C_FUNC_MAC_CCTLINFO_UD_G7,
    hci_func_en_addr: R_BE_HCI_FUNC_EN,
    h2c_ctrl_reg: R_BE_H2CREG_CTRL,
    h2c_counter_reg: RegDef {
        addr: R_BE_UDM1 + 1,
        mask: B_BE_UDM1_HALMAC_H2C_DEQ_CNT_MASK >> 8,
    },
    h2c_regs: &H2C_REGS,
    c2h_ctrl_reg: R_BE_C2HREG_CTRL,
    c2h_counter_reg: RegDef {
        addr: R_BE_UDM1 + 1,
        mask: B_BE_UDM1_HALMAC_C2H_ENQ_CNT_MASK >> 8,
    },
    c2h_regs: &C2H_REGS,
    page_regs: &PAGE_REGS,
    cfo_hw_comp: true,
    dcfo_comp: &RegDef::NONE,
    dcfo_comp_sft: 0,
    imr_info: &ImrInfo::NONE,
    imr_dmac_table: &IMR_DMAC_TABLE,
    imr_cmac_table: &IMR_CMAC_TABLE,
    rrsr_cfgs: &RRSR_CFGS,
    bss_clr_vld: RegDef {
        addr: R_BSS_CLR_VLD_V2,
        mask: B_BSS_CLR_VLD0_V2,
    },
    bss_clr_map_reg: R_BSS_CLR_MAP_V2,
    rfkill_init: &RFKILL_REGS,
    rfkill_get: RegDef {
        addr: R_BE_GPIO_EXT_CTRL,
        mask: B_BE_GPIO_IN_9,
    },
    dma_ch_mask: 0,
    edcca_regs: &EDCCA_REGS,
    xtal_info: &XtalInfo::NONE,
};

pub(crate) static DIG_REGS: DigRegs = DigRegs {
    seg0_pd_reg: R_SEG0R_PD_V2,
    pd_lower_bound_mask: B_SEG0R_PD_LOWER_BOUND_MSK,
    pd_spatial_reuse_en: B_SEG0R_PD_SPATIAL_REUSE_EN_MSK_V1,
    bmode_pd_reg: R_BMODE_PDTH_EN_V2,
    bmode_cca_rssi_limit_en: B_BMODE_PDTH_LIMIT_EN_MSK_V1,
    bmode_pd_lower_bound_reg: R_BMODE_PDTH_V2,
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
        addr: R_PATH0_P20_FOLLOW_BY_PAGCUGC_V3,
        mask: B_PATH0_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p0_s20_pagcugc_en: RegDef {
        addr: R_PATH0_S20_FOLLOW_BY_PAGCUGC_V3,
        mask: B_PATH0_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_p20_pagcugc_en: RegDef {
        addr: R_PATH1_P20_FOLLOW_BY_PAGCUGC_V3,
        mask: B_PATH1_P20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
    p1_s20_pagcugc_en: RegDef {
        addr: R_PATH1_S20_FOLLOW_BY_PAGCUGC_V3,
        mask: B_PATH1_S20_FOLLOW_BY_PAGCUGC_EN_MSK,
    },
};

pub(crate) static DIGITAL_PWR_COMP_2G_S0_VAL: [[u32; 22]; 2] = [
    [
        0x12c0064, 0x4b00258, 0x432710, 0x19000a7, 0x6400320, 0xd05091d, 0x14d50fa0, 0, 0x1010000,
        0x101, 0x1010101, 0x2020201, 0x2010000, 0x3030202, 0x303, 0x3020101, 0x6060504, 0x1010000,
        0x6050403, 0x1000606, 0x5040202, 0x7070706,
    ],
    [
        0x12c0064, 0x4b00258, 0x432710, 0x19000a7, 0x6400320, 0xd05091d, 0x14d50fa0, 0, 0x1010100,
        0x101, 0x1000000, 0x1010101, 0x1010000, 0x2020202, 0x404, 0x3020101, 0x4040303, 0x2010000,
        0x3030303, 0x505, 0x3030201, 0x5050303,
    ],
];

pub(crate) static DIGITAL_PWR_COMP_2G_S1_VAL: [[u32; 22]; 2] = [
    [
        0x12c0064, 0x4b00258, 0x432710, 0x19000a7, 0x6400320, 0xd05091d, 0x14d50fa0, 0x1010000,
        0x1010101, 0x101, 0x1010100, 0x1010101, 0x1010000, 0x2020202, 0x1000202, 0x2020101,
        0x3030202, 0x2010000, 0x5040403, 0x1000606, 0x5040302, 0x7070605,
    ],
    [
        0x12c0064, 0x4b00258, 0x432710, 0x19000a7, 0x6400320, 0xd05091d, 0x14d50fa0, 0, 0x1010100,
        0x101, 0x1010000, 0x2020201, 0x2010100, 0x3030202, 0x1000404, 0x4030201, 0x5050404,
        0x1010100, 0x4030303, 0x1000505, 0x3030101, 0x5050404,
    ],
];

pub(crate) static DIGITAL_PWR_COMP_VAL: [[u32; 22]; 2] = [
    [
        0x12c0096, 0x44c02bc, 0x322710, 0x15e0096, 0x3c8028a, 0xbb80708, 0x17701194, 0x2020100,
        0x3030303, 0x1000303, 0x5030302, 0x6060605, 0x6050300, 0xa090807, 0x2000b0b, 0x9080604,
        0xd0d0c0b, 0x8060400, 0x110f0c0b, 0x5001111, 0xd0c0907, 0x12121210,
    ],
    [
        0x12c0096, 0x44c02bc, 0x322710, 0x15e0096, 0x3c8028a, 0xbb80708, 0x17701194, 0x4030201,
        0x5050505, 0x1000505, 0x7060504, 0x9090908, 0x9070400, 0xe0d0c0b, 0x3000e0e, 0xd0b0907,
        0x1010100f, 0xb080500, 0x1512100d, 0x5001515, 0x100d0b08, 0x15151512,
    ],
];

pub(crate) static DLE_MEM_PCIE: [DleMem; 5] = [
    DleMem {
        mode: RTW89_QTA_SCC,
        wde_size: &mac_be::MAC_SIZE.wde_size0_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size0_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt0_v1,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt0_v1,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt0,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt1,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt0,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size0,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_DBCC,
        wde_size: &mac_be::MAC_SIZE.wde_size0_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size0_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt0_v1,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt0_v1,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt0,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt1,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt0,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size0,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac_be::MAC_SIZE.wde_size3_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size3_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt4,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt4,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt9,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt9,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt1,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size0,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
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
        wde_size: &mac_be::MAC_SIZE.wde_size7_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size6_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt7_v1,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt7_v1,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt12_v1,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt13_v1,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt2,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size5,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_DBCC,
        wde_size: &mac_be::MAC_SIZE.wde_size8_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size7_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt8_v1,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt8_v1,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt14_v1,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt15_v1,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt2,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size6,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac_be::MAC_SIZE.wde_size3_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size3_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt4,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt4,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt9,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt9,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt1,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size0,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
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
        wde_size: &mac_be::MAC_SIZE.wde_size4_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size4_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt4_v1,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt4_v1,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt6_v1,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt7_v1,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt2,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size3,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_DBCC,
        wde_size: &mac_be::MAC_SIZE.wde_size5_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size4_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt5_v1,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt5_v1,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt8_v1,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt9_v1,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt2,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size3,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
        ..DleMem::NONE
    },
    DleMem {
        mode: RTW89_QTA_DLFW,
        wde_size: &mac_be::MAC_SIZE.wde_size3_v1,
        ple_size: &mac_be::MAC_SIZE.ple_size3_v1,
        wde_min_qt: &mac_be::MAC_SIZE.wde_qt4,
        wde_max_qt: &mac_be::MAC_SIZE.wde_qt4,
        ple_min_qt: &mac_be::MAC_SIZE.ple_qt9,
        ple_max_qt: &mac_be::MAC_SIZE.ple_qt9,
        rsvd_qt: &mac_be::MAC_SIZE.ple_rsvd_qt1,
        rsvd0_size: &mac_be::MAC_SIZE.rsvd0_size0,
        rsvd1_size: &mac_be::MAC_SIZE.rsvd1_size0,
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
    edcca_level: R_SEG0R_EDCCA_LVL_BE,
    edcca_mask: B_EDCCA_LVL_MSK0,
    edcca_p_mask: B_EDCCA_LVL_MSK1,
    ppdu_level: R_SEG0R_PPDU_LVL_BE,
    ppdu_mask: B_EDCCA_LVL_MSK1,
    tx_collision_t2r_st: R_TX_COLLISION_T2R_ST_BE,
    tx_collision_t2r_st_mask: B_TX_COLLISION_T2R_ST_BE_M,
};

pub(crate) static H2C_REGS: [u32; 4] = [
    R_BE_H2CREG_DATA0,
    R_BE_H2CREG_DATA1,
    R_BE_H2CREG_DATA2,
    R_BE_H2CREG_DATA3,
];

pub(crate) static HFC_CHCFG_CH4: [HfcChCfg; 15] = [
    HfcChCfg {
        min: 0x36,
        max: 0x25e,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x25e,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x25e,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x25e,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x25e,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x25e,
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
];

pub(crate) static HFC_CHCFG_CH5: [HfcChCfg; 15] = [
    HfcChCfg {
        min: 0x36,
        max: 0x137,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x137,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x137,
        grp: 1,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 1,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x137,
        grp: 1,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 1,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x137,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0x137,
        grp: 1,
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
];

pub(crate) static HFC_CHCFG_CH7: [HfcChCfg; 15] = [
    HfcChCfg {
        min: 0x36,
        max: 0xde,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xde,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xde,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xde,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xde,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xde,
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
];

pub(crate) static HFC_CHCFG_CH8: [HfcChCfg; 15] = [
    HfcChCfg {
        min: 0x18,
        max: 0xc4,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xe2,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xc4,
        grp: 1,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 1,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xc4,
        grp: 1,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 1,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xe2,
        grp: 0,
    },
    HfcChCfg {
        min: 0,
        max: 0,
        grp: 0,
    },
    HfcChCfg {
        min: 0x36,
        max: 0xc4,
        grp: 1,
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
];

pub(crate) static HFC_CHCFG_PCIE: [HfcChCfg; 15] = [
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 0,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 0,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 0,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 0,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 1,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 1,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 1,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 1,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 0,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 0,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 1,
    },
    HfcChCfg {
        min: 2,
        max: 0x669,
        grp: 1,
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
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c0,
        mode: 0,
    },
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_PCIE,
        pub_cfg: &HFC_PUBCFG_PCIE,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c0,
        mode: 0,
    },
    HfcParamIni {
        ch_cfg: &[],
        pub_cfg: &HfcPubCfg::NONE,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c2,
        mode: 0,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        ..HfcParamIni::NONE
    },
];

pub(crate) static HFC_PARAM_INI_USB2: [HfcParamIni; 5] = [
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_CH7,
        pub_cfg: &HFC_PUBCFG_P7,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c5,
        mode: 1,
    },
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_CH8,
        pub_cfg: &HFC_PUBCFG_P8,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c6,
        mode: 1,
    },
    HfcParamIni {
        ch_cfg: &[],
        pub_cfg: &HfcPubCfg::NONE,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c2,
        mode: 0,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        ..HfcParamIni::NONE
    },
];

pub(crate) static HFC_PARAM_INI_USB3: [HfcParamIni; 5] = [
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_CH4,
        pub_cfg: &HFC_PUBCFG_P4,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c3,
        mode: 1,
    },
    HfcParamIni {
        ch_cfg: &HFC_CHCFG_CH5,
        pub_cfg: &HFC_PUBCFG_P5,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c3,
        mode: 1,
    },
    HfcParamIni {
        ch_cfg: &[],
        pub_cfg: &HfcPubCfg::NONE,
        prec_cfg: &mac_be::MAC_SIZE.hfc_prec_cfg_c2,
        mode: 0,
    },
    HfcParamIni::NONE,
    HfcParamIni {
        ch_cfg: &[],
        ..HfcParamIni::NONE
    },
];

pub(crate) static HFC_PUBCFG_P4: HfcPubCfg = HfcPubCfg {
    grp0: 0x36c,
    grp1: 0,
    pub_max: 0x36c,
    wp_thrd: 0,
};

pub(crate) static HFC_PUBCFG_P5: HfcPubCfg = HfcPubCfg {
    grp0: 0x1a3,
    grp1: 0x1a3,
    pub_max: 0x346,
    wp_thrd: 0,
};

pub(crate) static HFC_PUBCFG_P7: HfcPubCfg = HfcPubCfg {
    grp0: 0x1ec,
    grp1: 0,
    pub_max: 0x1ec,
    wp_thrd: 0,
};

pub(crate) static HFC_PUBCFG_P8: HfcPubCfg = HfcPubCfg {
    grp0: 0x130,
    grp1: 0x130,
    pub_max: 0x260,
    wp_thrd: 0x60,
};

pub(crate) static HFC_PUBCFG_PCIE: HfcPubCfg = HfcPubCfg {
    grp0: 0x673,
    grp1: 0x673,
    pub_max: 0xce6,
    wp_thrd: 0,
};

pub(crate) static IMR_CMAC_REGS: [RegImr; 12] = [
    RegImr {
        addr: R_BE_RESP_IMR,
        clr: B_BE_RESP_IMR_CLR,
        set: B_BE_RESP_IMR_SET,
    },
    RegImr {
        addr: R_BE_RX_ERROR_FLAG_IMR,
        clr: B_BE_RX_ERROR_FLAG_IMR_CLR,
        set: B_BE_RX_ERROR_FLAG_IMR_SET,
    },
    RegImr {
        addr: R_BE_TX_ERROR_FLAG_IMR,
        clr: B_BE_TX_ERROR_FLAG_IMR_CLR,
        set: B_BE_TX_ERROR_FLAG_IMR_SET,
    },
    RegImr {
        addr: R_BE_RX_ERROR_FLAG_IMR_1,
        clr: B_BE_TX_ERROR_FLAG_IMR_1_CLR,
        set: B_BE_TX_ERROR_FLAG_IMR_1_SET,
    },
    RegImr {
        addr: R_BE_PTCL_IMR1,
        clr: B_BE_PTCL_IMR1_CLR,
        set: B_BE_PTCL_IMR1_SET,
    },
    RegImr {
        addr: R_BE_PTCL_IMR0,
        clr: B_BE_PTCL_IMR0_CLR,
        set: B_BE_PTCL_IMR0_SET,
    },
    RegImr {
        addr: R_BE_PTCL_IMR_2,
        clr: B_BE_PTCL_IMR_2_CLR,
        set: B_BE_PTCL_IMR_2_SET,
    },
    RegImr {
        addr: R_BE_SCHEDULE_ERR_IMR,
        clr: B_BE_SCHEDULE_ERR_IMR_CLR,
        set: B_BE_SCHEDULE_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_C0_TXPWR_IMR,
        clr: B_BE_C0_TXPWR_IMR_CLR,
        set: B_BE_C0_TXPWR_IMR_SET,
    },
    RegImr {
        addr: R_BE_TRXPTCL_ERROR_INDICA_MASK,
        clr: B_BE_TRXPTCL_ERROR_INDICA_MASK_CLR,
        set: B_BE_TRXPTCL_ERROR_INDICA_MASK_SET,
    },
    RegImr {
        addr: R_BE_RX_ERR_IMR,
        clr: B_BE_RX_ERR_IMR_CLR,
        set: B_BE_RX_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_PHYINFO_ERR_IMR_V1,
        clr: B_BE_PHYINFO_ERR_IMR_V1_CLR,
        set: B_BE_PHYINFO_ERR_IMR_V1_SET,
    },
];

pub(crate) static IMR_CMAC_TABLE: ImrTable = ImrTable {
    regs: &IMR_CMAC_REGS,
    n_regs: 0xc,
};

pub(crate) static IMR_DMAC_REGS: [RegImr; 24] = [
    RegImr {
        addr: R_BE_DISP_HOST_IMR,
        clr: B_BE_DISP_HOST_IMR_CLR,
        set: B_BE_DISP_HOST_IMR_SET,
    },
    RegImr {
        addr: R_BE_DISP_CPU_IMR,
        clr: B_BE_DISP_CPU_IMR_CLR,
        set: B_BE_DISP_CPU_IMR_SET,
    },
    RegImr {
        addr: R_BE_DISP_OTHER_IMR,
        clr: B_BE_DISP_OTHER_IMR_CLR,
        set: B_BE_DISP_OTHER_IMR_SET,
    },
    RegImr {
        addr: R_BE_PKTIN_ERR_IMR,
        clr: B_BE_PKTIN_ERR_IMR_CLR,
        set: B_BE_PKTIN_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_INTERRUPT_MASK_REG,
        clr: B_BE_INTERRUPT_MASK_REG_CLR,
        set: B_BE_INTERRUPT_MASK_REG_SET,
    },
    RegImr {
        addr: R_BE_MLO_ERR_IDCT_IMR,
        clr: B_BE_MLO_ERR_IDCT_IMR_CLR,
        set: B_BE_MLO_ERR_IDCT_IMR_SET,
    },
    RegImr {
        addr: R_BE_MPDU_TX_ERR_IMR,
        clr: B_BE_MPDU_TX_ERR_IMR_CLR,
        set: B_BE_MPDU_TX_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_MPDU_RX_ERR_IMR,
        clr: B_BE_MPDU_RX_ERR_IMR_CLR,
        set: B_BE_MPDU_RX_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_SEC_ERROR_IMR,
        clr: B_BE_SEC_ERROR_IMR_CLR,
        set: B_BE_SEC_ERROR_IMR_SET,
    },
    RegImr {
        addr: R_BE_CPUIO_ERR_IMR,
        clr: B_BE_CPUIO_ERR_IMR_CLR,
        set: B_BE_CPUIO_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_WDE_ERR_IMR,
        clr: B_BE_WDE_ERR_IMR_CLR,
        set: B_BE_WDE_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_WDE_ERR1_IMR,
        clr: B_BE_WDE_ERR1_IMR_CLR,
        set: B_BE_WDE_ERR1_IMR_SET,
    },
    RegImr {
        addr: R_BE_PLE_ERR_IMR,
        clr: B_BE_PLE_ERR_IMR_CLR,
        set: B_BE_PLE_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_PLE_ERRFLAG1_IMR,
        clr: B_BE_PLE_ERRFLAG1_IMR_CLR,
        set: B_BE_PLE_ERRFLAG1_IMR_SET,
    },
    RegImr {
        addr: R_BE_WDRLS_ERR_IMR,
        clr: B_BE_WDRLS_ERR_IMR_CLR,
        set: B_BE_WDRLS_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_TXPKTCTL_B0_ERRFLAG_IMR,
        clr: B_BE_TXPKTCTL_B0_ERRFLAG_IMR_CLR,
        set: B_BE_TXPKTCTL_B0_ERRFLAG_IMR_SET,
    },
    RegImr {
        addr: R_BE_TXPKTCTL_B1_ERRFLAG_IMR,
        clr: B_BE_TXPKTCTL_B1_ERRFLAG_IMR_CLR,
        set: B_BE_TXPKTCTL_B1_ERRFLAG_IMR_SET,
    },
    RegImr {
        addr: R_BE_BBRPT_COM_ERR_IMR,
        clr: B_BE_BBRPT_COM_ERR_IMR_CLR,
        set: B_BE_BBRPT_COM_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_BBRPT_CHINFO_ERR_IMR,
        clr: B_BE_BBRPT_CHINFO_ERR_IMR_CLR,
        set: B_BE_BBRPT_CHINFO_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_BBRPT_DFS_ERR_IMR,
        clr: B_BE_BBRPT_DFS_ERR_IMR_CLR,
        set: B_BE_BBRPT_DFS_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_LA_ERRFLAG_IMR,
        clr: B_BE_LA_ERRFLAG_IMR_CLR,
        set: B_BE_LA_ERRFLAG_IMR_SET,
    },
    RegImr {
        addr: R_BE_CH_INFO_DBGFLAG_IMR,
        clr: B_BE_CH_INFO_DBGFLAG_IMR_CLR,
        set: B_BE_CH_INFO_DBGFLAG_IMR_SET,
    },
    RegImr {
        addr: R_BE_PLRLS_ERR_IMR,
        clr: B_BE_PLRLS_ERR_IMR_CLR,
        set: B_BE_PLRLS_ERR_IMR_SET,
    },
    RegImr {
        addr: R_BE_HAXI_IDCT_MSK,
        clr: B_BE_HAXI_IDCT_MSK_CLR,
        set: B_BE_HAXI_IDCT_MSK_SET,
    },
];

pub(crate) static IMR_DMAC_TABLE: ImrTable = ImrTable {
    regs: &IMR_DMAC_REGS,
    n_regs: 0x18,
};

pub(crate) static NBI_REG_DEF: [NbiRegDef; 2] = [
    NbiRegDef {
        notch1_idx: RegDef {
            addr: 0x41a0,
            mask: 0xff,
        },
        notch1_frac_idx: RegDef {
            addr: 0x41a0,
            mask: 0xc00,
        },
        notch1_en: RegDef {
            addr: 0x41a0,
            mask: 0x1000,
        },
        notch2_idx: RegDef {
            addr: 0x41ac,
            mask: 0xff,
        },
        notch2_frac_idx: RegDef {
            addr: 0x41ac,
            mask: 0xc00,
        },
        notch2_en: RegDef {
            addr: 0x41ac,
            mask: 0x1000,
        },
    },
    NbiRegDef {
        notch1_idx: RegDef {
            addr: 0x45a0,
            mask: 0xff,
        },
        notch1_frac_idx: RegDef {
            addr: 0x45a0,
            mask: 0xc00,
        },
        notch1_en: RegDef {
            addr: 0x45a0,
            mask: 0x1000,
        },
        notch2_idx: RegDef {
            addr: 0x45ac,
            mask: 0xff,
        },
        notch2_frac_idx: RegDef {
            addr: 0x45ac,
            mask: 0xc00,
        },
        notch2_en: RegDef {
            addr: 0x45ac,
            mask: 0x1000,
        },
    },
];

pub(crate) static PAGE_REGS: PageRegs = PageRegs {
    hci_fc_ctrl: R_BE_HCI_FC_CTRL,
    ch_page_ctrl: R_BE_CH_PAGE_CTRL,
    ach_page_ctrl: R_BE_CH0_PAGE_CTRL,
    ach_page_info: R_BE_CH0_PAGE_INFO,
    pub_page_info3: R_BE_PUB_PAGE_INFO3,
    pub_page_ctrl1: R_BE_PUB_PAGE_CTRL1,
    pub_page_ctrl2: R_BE_PUB_PAGE_CTRL2,
    pub_page_info1: R_BE_PUB_PAGE_INFO1,
    pub_page_info2: R_BE_PUB_PAGE_INFO2,
    wp_page_ctrl1: R_BE_WP_PAGE_CTRL1,
    wp_page_ctrl2: R_BE_WP_PAGE_CTRL2,
    wp_page_info1: R_BE_WP_PAGE_INFO1,
};

pub(crate) static RFKILL_REGS: RfkillRegs = RfkillRegs {
    pinmux: Reg3Def {
        addr: R_BE_GPIO8_15_FUNC_SEL,
        mask: B_BE_PINMUX_GPIO9_FUNC_SEL_MASK,
        data: 0xf,
    },
    mode: Reg3Def {
        addr: R_BE_GPIO_EXT_CTRL + 2,
        mask: (B_BE_GPIO_MOD_9 | B_BE_GPIO_IO_SEL_9) >> 0x10,
        data: 0,
    },
};

pub(crate) static RRSR_CFGS: RrsrCfgs = RrsrCfgs {
    ref_rate: Reg3Def {
        addr: R_BE_TRXPTCL_RESP_1,
        mask: B_BE_WMAC_RESP_REF_RATE_SEL,
        data: 0,
    },
    rsc: Reg3Def {
        addr: R_BE_PTCL_RRSR1,
        mask: B_BE_RSC_MASK,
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

pub(crate) static TXPWR_REF: [[RegDef; 3]; 2] = [
    [
        RegDef {
            addr: R_TXAGC_REF_DBM_P0,
            mask: B_TXAGC_OFDM_REF_DBM_P0,
        },
        RegDef {
            addr: R_TXAGC_REF_DBM_P0,
            mask: B_TXAGC_CCK_REF_DBM_P0,
        },
        RegDef {
            addr: R_TSSI_K_P0,
            mask: B_TSSI_K_OFDM_P0,
        },
    ],
    [
        RegDef {
            addr: R_TXAGC_REF_DBM_RF1_P0,
            mask: B_TXAGC_OFDM_REF_DBM_RF1_P0,
        },
        RegDef {
            addr: R_TXAGC_REF_DBM_RF1_P0,
            mask: B_TXAGC_CCK_REF_DBM_RF1_P0,
        },
        RegDef {
            addr: R_TSSI_K_RF1_P0,
            mask: B_TSSI_K_OFDM_RF1_P0,
        },
    ],
];
