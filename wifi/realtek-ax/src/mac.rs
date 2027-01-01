// Made from `mac.h`, `mac.c`, `efuse.c`
// of Linux `rtw89` by a small program that turns that C into Rust, a function at a time: the order of the registers, the waits and the sums are those of the guide, and each function says
// which one it was. It is not meant to be edited by hand.

// It keeps the shape of the C, also where Rust would say it in another way.
#![allow(unused, unreachable_code, clippy::all)]

use crate::card::{Card, Done};
use crate::link::Link;
use crate::names::*;
use crate::parts::*;
use crate::phy;

/// `rtw89_mac_enable_bb_rf`
pub(crate) fn mac_enable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    card.on8(R_AX_SYS_FUNC_EN, 3)?;
    card.on(
        R_AX_WLRF_CTRL,
        ((B_AX_WLRF1_CTRL_7 | B_AX_WLRF1_CTRL_1) | B_AX_WLRF_CTRL_7) | B_AX_WLRF_CTRL_1,
    )?;
    card.on8(R_AX_PHYREG_SET, 8)?;
    Ok(0)
}

/// `rtw89_mac_disable_bb_rf`
pub(crate) fn mac_disable_bb_rf<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    card.off8(R_AX_SYS_FUNC_EN, 3)?;
    card.off(
        R_AX_WLRF_CTRL,
        ((B_AX_WLRF1_CTRL_7 | B_AX_WLRF1_CTRL_1) | B_AX_WLRF_CTRL_7) | B_AX_WLRF_CTRL_1,
    )?;
    card.off8(R_AX_PHYREG_SET, 8)?;
    Ok(0)
}

/// `rtw89_mac_power_switch_boot_mode`
pub(crate) fn mac_power_switch_boot_mode<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut boot_mode: u32 = 0;
    if card.hci.kind != RTW89_HCI_TYPE_USB {
        return Ok(());
    }
    boot_mode = card.get(R_AX_GPIO_MUXCFG, B_AX_BOOT_MODE)?;
    if boot_mode == 0 {
        return Ok(());
    }
    card.off(R_AX_SYS_PW_CTRL, B_AX_APFN_ONMAC)?;
    card.off(R_AX_SYS_STATUS1, B_AX_AUTO_WLPON)?;
    card.off(R_AX_GPIO_MUXCFG, B_AX_BOOT_MODE)?;
    card.off(R_AX_RSV_CTRL, B_AX_R_DIS_PRST)?;
    Ok(())
}

/// `rtw89_mac_hci_func_en_ax`
pub(crate) fn mac_hci_func_en<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip_id: u32 = card.chip.chip_id;
    let mut val: u32 = 0;
    if chip_id == RTL8852C {
        val = (((B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) | B_AX_DISPATCHER_EN) | B_AX_PKT_BUF_EN)
            | B_AX_H_AXIDMA_EN;
    } else {
        val = ((B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) | B_AX_DISPATCHER_EN) | B_AX_PKT_BUF_EN;
    }
    card.write(R_AX_DMAC_FUNC_EN, val)?;
    Ok(())
}

/// `rtw89_mac_dmac_func_pre_en_ax`
pub(crate) fn mac_dmac_func_pre_en<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip_id: u32 = card.chip.chip_id;
    let mut val: u32 = 0;
    if chip_id == RTL8851B || chip_id == RTL8852BT {
        val = B_AX_DISPATCHER_CLK_EN | B_AX_AXIDMA_CLK_EN;
    } else {
        val = B_AX_DISPATCHER_CLK_EN;
    }
    card.write(R_AX_DMAC_CLK_EN, val)?;
    if chip_id != RTL8852C {
        return Ok(());
    }
    val = card.read(R_AX_HAXI_INIT_CFG1)?;
    val &= !(B_AX_DMA_MODE_MASK | B_AX_STOP_AXI_MST);
    val |= B_AX_TXHCI_EN_V1 | B_AX_RXHCI_EN_V1;
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        val |= 0;
    } else if card.hci.kind == RTW89_HCI_TYPE_USB {
        val |= 0x80000;
    } else {
        val |= 0xc0000;
    }
    card.write(R_AX_HAXI_INIT_CFG1, val)?;
    card.off(
        R_AX_HAXI_DMA_STOP1,
        (((((((((B_AX_STOP_ACH0 | B_AX_STOP_ACH1) | B_AX_STOP_ACH3) | B_AX_STOP_ACH4)
            | B_AX_STOP_ACH5)
            | B_AX_STOP_ACH6)
            | B_AX_STOP_ACH7)
            | B_AX_STOP_CH8)
            | B_AX_STOP_CH9)
            | B_AX_STOP_CH12)
            | B_AX_STOP_ACH2,
    )?;
    card.off(R_AX_HAXI_DMA_STOP2, B_AX_STOP_CH10 | B_AX_STOP_CH11)?;
    card.on(R_AX_PLATFORM_ENABLE, B_AX_AXIDMA_EN)?;
    Ok(())
}

/// `rtw89_mac_dle_init`
pub(crate) fn mac_dle_init<L: Link>(card: &mut Card<L>, mode: u32, ext_mode: u32) -> Done<L, i32> {
    let mac = card.chip.mac_def;
    let mut ext_wde_min_qt_wcpu: u16 = 0xffff;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    let cfg = card.room_for(mode);
    if mode == RTW89_QTA_DLFW {
        let ext_cfg = card.room_for(ext_mode);
        ext_wde_min_qt_wcpu = ext_cfg.wde_min_qt.wcpu;
    }
    'error: {
        if dle_used_size(&cfg) != dle_expected_used_size(card, mode)? {
            ret = -22;
            break 'error;
        }
        dle_func_en(card, false)?;
        dle_clk_en(card, true)?;
        ret = dle_mix_cfg(card, &cfg)?;
        if ret != 0 {
            break 'error;
        }
        dle_quota_cfg(card, &cfg, ext_wde_min_qt_wcpu)?;
        dle_func_en(card, true)?;
        ret = chk_dle_rdy(card, true)?;
        if ret != 0 {
            return Ok(ret);
        }
        ret = chk_dle_rdy(card, false)?;
        if ret != 0 {
            return Ok(ret);
        }
        return Ok(0);
    }
    dle_func_en(card, false)?;
    Ok(ret)
}

/// `rtw89_mac_hfc_init`
pub(crate) fn mac_hfc_init<L: Link>(
    card: &mut Card<L>,
    reset: bool,
    en: bool,
    h2c_en: bool,
) -> Done<L, i32> {
    let mac = card.chip.mac_def;
    let chip = card.chip;
    let dma_ch_mask: u32 = chip.dma_ch_mask;
    let mut ret: i32 = 0;
    if reset {
        ret = hfc_reset_param(card)?;
    }
    if ret != 0 {
        return Ok(ret);
    }
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    hfc_func_en(card, false, false)?;
    if !en && h2c_en {
        hfc_h2c_cfg(card)?;
        hfc_func_en(card, en, h2c_en)?;
        return Ok(0);
    }
    for ch in 0..12 {
        if (dma_ch_mask & (1u32 << ch as u32)) != 0 {
            continue;
        }
        ret = hfc_ch_ctrl(card, ch)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    ret = hfc_pub_ctrl(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    hfc_mix_cfg(card)?;
    if en || h2c_en {
        hfc_func_en(card, en, h2c_en)?;
        card.wait(0xa)?;
    }
    for ch in 0..12 {
        if (dma_ch_mask & (1u32 << ch as u32)) != 0 {
            continue;
        }
        ret = hfc_upd_ch_info(card, ch)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    ret = hfc_upd_mix_info(card)?;
    Ok(ret)
}

/// `rtw89_mac_disable_cpu_ax`
pub(crate) fn mac_disable_cpu<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.is_awake = false;
    card.off(R_AX_PLATFORM_ENABLE, B_AX_WCPU_EN)?;
    card.off(
        R_AX_WCPU_FW_CTRL,
        (B_AX_WCPU_FWDL_EN | B_AX_H2C_PATH_RDY) | B_AX_FWDL_PATH_RDY,
    )?;
    card.off(R_AX_SYS_CLK_CTRL, B_AX_CPU_CLK_EN)?;
    disable_fw_watchdog(card)?;
    card.off(R_AX_PLATFORM_ENABLE, B_AX_PLATFORM_EN)?;
    card.on(R_AX_PLATFORM_ENABLE, B_AX_PLATFORM_EN)?;
    Ok(())
}

/// `rtw89_mac_enable_cpu_ax`
pub(crate) fn mac_enable_cpu<L: Link>(
    card: &mut Card<L>,
    boot_reason: u8,
    dlfw: bool,
    include_bb: bool,
) -> Done<L, i32> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    if (card.read(R_AX_PLATFORM_ENABLE)? & B_AX_WCPU_EN) != 0 {
        return Ok(-14);
    }
    card.write(R_AX_UDM1, 0)?;
    card.write(R_AX_UDM2, 0)?;
    card.write(R_AX_HALT_H2C_CTRL, 0)?;
    card.write(R_AX_HALT_C2H_CTRL, 0)?;
    card.write(R_AX_HALT_H2C, 0)?;
    card.write(R_AX_HALT_C2H, 0)?;
    card.on(R_AX_SYS_CLK_CTRL, B_AX_CPU_CLK_EN)?;
    val = card.read(R_AX_WCPU_FW_CTRL)?;
    val &= !((B_AX_WCPU_FWDL_EN | B_AX_H2C_PATH_RDY) | B_AX_FWDL_PATH_RDY);
    val = (val & !B_AX_WCPU_FWDL_STS_MASK) | 0;
    if dlfw {
        val |= B_AX_WCPU_FWDL_EN;
    }
    card.write(R_AX_WCPU_FW_CTRL, val)?;
    if phy::is_rtl885xb(card)? {
        card.set(R_AX_SEC_CTRL, B_AX_SEC_IDMEM_SIZE_CONFIG_MASK, 2)?;
    }
    card.set16(R_AX_BOOT_REASON, B_AX_BOOT_REASON_MASK, boot_reason as u16)?;
    card.on(R_AX_PLATFORM_ENABLE, B_AX_WCPU_EN)?;
    if !dlfw {
        card.wait(0x1388)?;
        ret = card.firmware_answers(0)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    Ok(0)
}

/// `sys_init_ax`
pub(crate) fn sys_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = dmac_func_en(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_func_en(card, 0, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(chip_func_en(card)?)
}

/// `trx_init_ax`
pub(crate) fn trx_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    let qta_mode: u32 = card.mac.qta_mode;
    let mut ret: i32 = 0;
    ret = dmac_init(card, 0)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_init(card, 0)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = enable_imr(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = enable_imr(card, 0, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    err_imr_ctrl(card, true)?;
    ret = set_host_rpr(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    if chip_id == RTL8852C {
        card.off(R_AX_RSP_CHK_SIG, B_AX_RSP_STATIC_RTS_CHK_SERV_BW_EN)?;
    }
    Ok(0)
}

/// `rtw89_mac_feat_init`
pub(crate) fn mac_feat_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip = card.chip;
    let mut users: u8 = 0;
    let mut offset: u8 = 0;
    if !(chip.bacam_ver == RTW89_BACAM_V1 || chip.bacam_ver == RTW89_BACAM_G7) {
        return Ok(0);
    }
    offset = 0;
    users = 1;
    card.init_group_users(users, offset, 0)?;
    offset = (offset as u32 + users as u32 * BACAM_1024BMP_OCC_ENTRY) as u8;
    users = 1;
    card.init_group_users(users, offset, 1)?;
    Ok(0)
}

/// `rtw89_mac_port_update`
pub(crate) fn mac_port_update<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let port: u8 = card.link.port;
    if port >= 5 {
        return Ok(-22);
    }
    mac_port_cfg_func_sw(card)?;
    mac_port_cfg_tx_rpt(card, false)?;
    mac_port_cfg_rx_rpt(card, false)?;
    mac_port_cfg_net_type(card)?;
    mac_port_cfg_bcn_prct(card)?;
    mac_port_cfg_rx_sw(card)?;
    mac_port_cfg_rx_sync_by_nettype(card)?;
    mac_port_cfg_tx_sw_by_nettype(card)?;
    mac_port_cfg_bcn_intv(card)?;
    mac_port_cfg_hiq_win(card)?;
    mac_port_cfg_hiq_dtim(card)?;
    mac_port_cfg_hiq_drop(card)?;
    mac_port_cfg_bcn_setup_time(card)?;
    mac_port_cfg_bcn_hold_time(card)?;
    mac_port_cfg_bcn_mask_area(card)?;
    mac_port_cfg_tbtt_early(card)?;
    mac_port_cfg_tbtt_agg(card)?;
    mac_port_cfg_bss_color(card)?;
    mac_port_cfg_mbssid(card)?;
    mac_port_cfg_func_en(card, true)?;
    card.wait(BCN_ERLY_SET_DLY)?;
    mac_port_cfg_bcn_early(card)?;
    mac_port_cfg_bcn_psr_rpt(card)?;
    Ok(0)
}

/// `rtw89_mac_cfg_ppdu_status_ax`
pub(crate) fn mac_cfg_ppdu_status<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    enable: bool,
) -> Done<L, i32> {
    let reg: u32 = R_AX_PPDU_STAT;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if !enable {
        card.off(reg, B_AX_PPDU_STAT_RPT_EN)?;
        return Ok(0);
    }
    card.write(
        reg,
        ((B_AX_PPDU_STAT_RPT_EN | B_AX_APP_MAC_INFO_RPT) | B_AX_APP_PLCP_HDR_RPT)
            | B_AX_PPDU_STAT_RPT_CRC32,
    )?;
    card.set(
        R_AX_HW_RPT_FWD,
        B_AX_FWD_PPDU_STAT_MASK,
        RTW89_PRPT_DEST_HOST,
    )?;
    Ok(0)
}

/// `rtw89_mac_coex_init`
pub(crate) fn mac_coex_init<L: Link>(card: &mut Card<L>, coex: &MacAxCoex) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    let mut val: u8 = 0;
    let mut val16: u16 = 0;
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    card.on8(R_AX_GPIO_MUXCFG, 0x20)?;
    if chip_id != RTL8851B && chip_id != RTL8852BT {
        card.on8(R_AX_BTC_FUNC_EN, 2)?;
    }
    card.on8(R_AX_BT_COEX_CFG_2 + 1, 1)?;
    card.on8(R_AX_CSR_MODE, 0xc)?;
    card.on8(R_AX_CSR_MODE + 2, 1)?;
    if chip_id != RTL8851B && chip_id != RTL8852BT {
        card.off8(R_AX_TRXPTCL_RESP_0 + 3, 2)?;
    }
    val16 = card.read16(R_AX_CCA_CFG_0)?;
    val16 = ((val16 as u32 | B_AX_BTCCA_EN) & !B_AX_BTCCA_BRK_TXOP_EN) as u16;
    card.write16(R_AX_CCA_CFG_0, val16)?;
    ret = mac_read_lte(card, R_AX_LTE_SW_CFG_2, &mut val32)?;
    if ret != 0 {
        return Ok(ret);
    }
    val32 = val32 & B_AX_WL_RX_CTRL;
    ret = mac_write_lte(card, R_AX_LTE_SW_CFG_2, val32)?;
    if ret != 0 {
        return Ok(ret);
    }
    match coex.pta_mode as u32 {
        RTW89_MAC_AX_COEX_RTK_MODE => {
            val = card.read8(R_AX_GPIO_MUXCFG)?;
            val &= 0x3f;
            val |= 0;
            card.write8(R_AX_GPIO_MUXCFG, val)?;
            val = card.read8(R_AX_TDMA_MODE)?;
            card.write8(R_AX_TDMA_MODE, (val as u32 | B_AX_RTK_BT_ENABLE) as u8)?;
            val = card.read8(R_AX_BT_COEX_CFG_5)?;
            val &= 0xc0;
            val |= 5;
            card.write8(R_AX_BT_COEX_CFG_5, val)?;
        }
        RTW89_MAC_AX_COEX_CSR_MODE => {
            val = card.read8(R_AX_GPIO_MUXCFG)?;
            val &= 0x3f;
            val |= 0x80;
            card.write8(R_AX_GPIO_MUXCFG, val)?;
            val16 = card.read16(R_AX_CSR_MODE)?;
            val16 &= 0xff0f;
            val16 |= 0x50;
            val16 &= 0xf0ff;
            val16 |= 0x400;
            val16 &= 0xfff;
            val16 |= 0;
            val16 |= 1;
            card.write16(R_AX_CSR_MODE, val16)?;
            card.write8(R_AX_BT_COEX_CFG_2, 0x50)?;
        }
        _ => {
            return Ok(-22);
        }
    }
    match coex.direction as u32 {
        RTW89_MAC_AX_COEX_INNER => {
            val = card.read8(R_AX_GPIO_MUXCFG + 1)?;
            val = ((val as u32 & 0xfffffffb) | 2) as u8;
            card.write8(R_AX_GPIO_MUXCFG + 1, val)?;
        }
        RTW89_MAC_AX_COEX_OUTPUT => {
            val = card.read8(R_AX_GPIO_MUXCFG + 1)?;
            val = ((val as u32 | 2) | 1) as u8;
            card.write8(R_AX_GPIO_MUXCFG + 1, val)?;
        }
        RTW89_MAC_AX_COEX_INPUT => {
            val = card.read8(R_AX_GPIO_MUXCFG + 1)?;
            val = (val as u32 & 0xfffffff9) as u8;
            card.write8(R_AX_GPIO_MUXCFG + 1, val)?;
        }
        _ => {
            return Ok(-22);
        }
    }
    Ok(0)
}

/// `rtw89_mac_coex_init_v1`
pub(crate) fn mac_coex_init_v1<L: Link>(card: &mut Card<L>, coex: &MacAxCoex) -> Done<L, i32> {
    card.on(R_AX_BTC_CFG, B_AX_BTC_EN | B_AX_BTG_LNA1_GAIN_SEL)?;
    card.on(R_AX_BT_CNT_CFG, B_AX_BT_CNT_EN)?;
    card.on16(R_AX_CCA_CFG_0, 0x20)?;
    card.off16(R_AX_CCA_CFG_0, 0x200)?;
    match coex.pta_mode as u32 {
        RTW89_MAC_AX_COEX_RTK_MODE => {
            card.set(R_AX_BTC_CFG, B_AX_BTC_MODE_MASK, MAC_AX_RTK_MODE)?;
            card.set(R_AX_RTK_MODE_CFG_V1, B_AX_SAMPLE_CLK_MASK, MAC_AX_RTK_RATE)?;
        }
        RTW89_MAC_AX_COEX_CSR_MODE => {
            card.set(R_AX_BTC_CFG, B_AX_BTC_MODE_MASK, MAC_AX_CSR_MODE)?;
        }
        _ => {
            return Ok(-22);
        }
    }
    Ok(0)
}

/// `rtw89_mac_cfg_gnt`
pub(crate) fn mac_cfg_gnt<L: Link>(card: &mut Card<L>, gnt_cfg: &MacAxCoexGnt) -> Done<L, i32> {
    let mut val: u32 = 0;
    let mut ret: u32 = 0;
    if gnt_cfg.band[0].gnt_bt != 0 {
        val |= B_AX_GNT_BT_RFC_S0_SW_VAL | B_AX_GNT_BT_BB_S0_SW_VAL;
    }
    if gnt_cfg.band[0].gnt_bt_sw_en != 0 {
        val |= B_AX_GNT_BT_RFC_S0_SW_CTRL | B_AX_GNT_BT_BB_S0_SW_CTRL;
    }
    if gnt_cfg.band[0].gnt_wl != 0 {
        val |= B_AX_GNT_WL_RFC_S0_SW_VAL | B_AX_GNT_WL_BB_S0_SW_VAL;
    }
    if gnt_cfg.band[0].gnt_wl_sw_en != 0 {
        val |= B_AX_GNT_WL_RFC_S0_SW_CTRL | B_AX_GNT_WL_BB_S0_SW_CTRL;
    }
    if gnt_cfg.band[1].gnt_bt != 0 {
        val |= B_AX_GNT_BT_RFC_S1_SW_VAL | B_AX_GNT_BT_BB_S1_SW_VAL;
    }
    if gnt_cfg.band[1].gnt_bt_sw_en != 0 {
        val |= B_AX_GNT_BT_RFC_S1_SW_CTRL | B_AX_GNT_BT_BB_S1_SW_CTRL;
    }
    if gnt_cfg.band[1].gnt_wl != 0 {
        val |= B_AX_GNT_WL_RFC_S1_SW_VAL | B_AX_GNT_WL_BB_S1_SW_VAL;
    }
    if gnt_cfg.band[1].gnt_wl_sw_en != 0 {
        val |= B_AX_GNT_WL_RFC_S1_SW_CTRL | B_AX_GNT_WL_BB_S1_SW_CTRL;
    }
    ret = mac_write_lte(card, R_AX_LTE_SW_CFG_1, val)? as u32;
    if ret != 0 {
        return Ok(ret as i32);
    }
    Ok(0)
}

/// `rtw89_mac_cfg_gnt_v1`
pub(crate) fn mac_cfg_gnt_v1<L: Link>(card: &mut Card<L>, gnt_cfg: &MacAxCoexGnt) -> Done<L, i32> {
    let mut val: u32 = 0;
    if gnt_cfg.band[0].gnt_bt != 0 {
        val |= (B_AX_GNT_BT_RFC_S0_VAL | B_AX_GNT_BT_RX_VAL) | B_AX_GNT_BT_TX_VAL;
    }
    if gnt_cfg.band[0].gnt_bt_sw_en != 0 {
        val |= ((B_AX_GNT_BT_RFC_S0_SWCTRL | B_AX_GNT_BT_RX_SWCTRL) | B_AX_GNT_BT_TX_SWCTRL)
            | B_AX_WL_ACT_SWCTRL;
    }
    if gnt_cfg.band[0].gnt_wl != 0 {
        val |= ((B_AX_GNT_WL_RFC_S0_VAL | B_AX_GNT_WL_RX_VAL) | B_AX_GNT_WL_TX_VAL)
            | B_AX_GNT_WL_BB_VAL;
    }
    if gnt_cfg.band[0].gnt_wl_sw_en != 0 {
        val |= ((B_AX_GNT_WL_RFC_S0_SWCTRL | B_AX_GNT_WL_RX_SWCTRL) | B_AX_GNT_WL_TX_SWCTRL)
            | B_AX_GNT_WL_BB_SWCTRL;
    }
    if gnt_cfg.band[1].gnt_bt != 0 {
        val |= (B_AX_GNT_BT_RFC_S1_VAL | B_AX_GNT_BT_RX_VAL) | B_AX_GNT_BT_TX_VAL;
    }
    if gnt_cfg.band[1].gnt_bt_sw_en != 0 {
        val |= ((B_AX_GNT_BT_RFC_S1_SWCTRL | B_AX_GNT_BT_RX_SWCTRL) | B_AX_GNT_BT_TX_SWCTRL)
            | B_AX_WL_ACT_SWCTRL;
    }
    if gnt_cfg.band[1].gnt_wl != 0 {
        val |= ((B_AX_GNT_WL_RFC_S1_VAL | B_AX_GNT_WL_RX_VAL) | B_AX_GNT_WL_TX_VAL)
            | B_AX_GNT_WL_BB_VAL;
    }
    if gnt_cfg.band[1].gnt_wl_sw_en != 0 {
        val |= ((B_AX_GNT_WL_RFC_S1_SWCTRL | B_AX_GNT_WL_RX_SWCTRL) | B_AX_GNT_WL_TX_SWCTRL)
            | B_AX_GNT_WL_BB_SWCTRL;
    }
    if gnt_cfg.bt[0].wlan_act_en != 0 {
        val |= B_AX_WL_ACT_SWCTRL;
    }
    if gnt_cfg.bt[0].wlan_act != 0 {
        val |= B_AX_WL_ACT_VAL;
    }
    if gnt_cfg.bt[1].wlan_act_en != 0 {
        val |= B_AX_WL_ACT2_SWCTRL;
    }
    if gnt_cfg.bt[1].wlan_act != 0 {
        val |= B_AX_WL_ACT2_VAL;
    }
    card.write(R_AX_GNT_SW_CTRL, val)?;
    Ok(0)
}

/// `rtw89_mac_cfg_plt_ax`
pub(crate) fn mac_cfg_plt<L: Link>(card: &mut Card<L>, plt: &MacAxPlt) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut val: u16 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, plt.band, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_BT_PLT;
    val = (((((((((if (plt.tx as u32 & RTW89_MAC_AX_PLT_LTE_RX) != 0 {
        B_AX_TX_PLT_GNT_LTE_RX
    } else {
        0
    }) | (if (plt.tx as u32 & RTW89_MAC_AX_PLT_GNT_BT_TX) != 0 {
        B_AX_TX_PLT_GNT_BT_TX
    } else {
        0
    })) | (if (plt.tx as u32 & RTW89_MAC_AX_PLT_GNT_BT_RX) != 0 {
        B_AX_TX_PLT_GNT_BT_RX
    } else {
        0
    })) | (if (plt.tx as u32 & RTW89_MAC_AX_PLT_GNT_WL) != 0 {
        B_AX_TX_PLT_GNT_WL
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_LTE_RX) != 0 {
        B_AX_RX_PLT_GNT_LTE_RX
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_GNT_BT_TX) != 0 {
        B_AX_RX_PLT_GNT_BT_TX
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_GNT_BT_RX) != 0 {
        B_AX_RX_PLT_GNT_BT_RX
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_GNT_WL) != 0 {
        B_AX_RX_PLT_GNT_WL
    } else {
        0
    })) | B_AX_PLT_EN) as u16;
    card.write16(reg, val)?;
    Ok(0)
}

/// `rtw89_mac_cfg_ctrl_path`
pub(crate) fn mac_cfg_ctrl_path<L: Link>(card: &mut Card<L>, wl: bool) -> Done<L, i32> {
    let mut val: u8 = card.read8(R_AX_SYS_SDIO_CTRL + 3)?;
    val = (if wl {
        val as u32 | 4
    } else {
        val as u32 & 0xfffffffb
    }) as u8;
    card.write8(R_AX_SYS_SDIO_CTRL + 3, val)?;
    Ok(0)
}

/// `rtw89_mac_cfg_ctrl_path_v1`
pub(crate) fn mac_cfg_ctrl_path_v1<L: Link>(card: &mut Card<L>, wl: bool) -> Done<L, i32> {
    let mut gnt: MacAxCoexGnt = MacAxCoexGnt {
        ..MacAxCoexGnt::NONE
    };
    if wl {
        return Ok(0);
    }
    for i in 0..2 {
        gnt.band[i as usize].gnt_bt_sw_en = 1;
        gnt.band[i as usize].gnt_bt = 1;
        gnt.band[i as usize].gnt_wl_sw_en = 1;
        gnt.band[i as usize].gnt_wl = 0;
    }
    Ok(mac_cfg_gnt_v1(card, &gnt)?)
}

/// `rtw89_mac_stop_sch_tx`
pub(crate) fn mac_stop_sch_tx<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: &mut u32,
    sel: u32,
) -> Done<L, i32> {
    let mut ret: i32 = 0;
    *tx_en = card.read16(R_AX_CTN_TXEN)? as u32;
    match sel {
        RTW89_SCH_TX_SEL_ALL => {
            ret = set_hw_sch_tx_en(card, mac_idx, 0, 0xffff)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_HIQ => {
            ret = set_hw_sch_tx_en(card, mac_idx, 0, 0x800)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_MG0 => {
            ret = set_hw_sch_tx_en(card, mac_idx, 0, 0x100)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_MACID => {
            ret = set_hw_sch_tx_en(card, mac_idx, 0, 0xffff)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        _ => {
            return Ok(0);
        }
    }
    Ok(0)
}

/// `rtw89_mac_stop_sch_tx_v1`
pub(crate) fn mac_stop_sch_tx_v1<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: &mut u32,
    sel: u32,
) -> Done<L, i32> {
    let mut ret: i32 = 0;
    *tx_en = card.read(R_AX_CTN_DRV_TXEN)?;
    match sel {
        RTW89_SCH_TX_SEL_ALL => {
            ret = set_hw_sch_tx_en_v1(card, mac_idx, 0, B_AX_CTN_TXEN_ALL_MASK_V1)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_HIQ => {
            ret = set_hw_sch_tx_en_v1(card, mac_idx, 0, B_AX_CTN_TXEN_HGQ)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_MG0 => {
            ret = set_hw_sch_tx_en_v1(card, mac_idx, 0, B_AX_CTN_TXEN_MGQ)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_MACID => {
            ret = set_hw_sch_tx_en_v1(card, mac_idx, 0, B_AX_CTN_TXEN_ALL_MASK_V1)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        _ => {
            return Ok(0);
        }
    }
    Ok(0)
}

/// `rtw89_mac_resume_sch_tx`
pub(crate) fn mac_resume_sch_tx<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: u32,
) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = set_hw_sch_tx_en(card, mac_idx, tx_en as u16, 0xffff)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `rtw89_mac_resume_sch_tx_v1`
pub(crate) fn mac_resume_sch_tx_v1<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: u32,
) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = set_hw_sch_tx_en_v1(card, mac_idx, tx_en, B_AX_CTN_TXEN_ALL_MASK_V1)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `rtw89_mac_set_rx_fltr`
pub(crate) fn mac_set_rx_fltr<L: Link>(card: &mut Card<L>, mac_idx: u8, rx_fltr: u32) -> Done<L> {
    let mac = card.chip.mac_def;
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    reg = mac.rx_fltr;
    val = card.read(reg)?;
    val = (val & 0x3f0000) | (rx_fltr & 0xffc0ffff);
    card.write(reg, val)?;
    Ok(())
}

/// `rtw89_fwdl_check_path_ready_ax`
pub(crate) fn fwdl_check_path_ready<L: Link>(
    card: &mut Card<L>,
    h2c_or_fwdl: bool,
) -> Done<L, i32> {
    let check: u8 = (if h2c_or_fwdl {
        B_AX_H2C_PATH_RDY
    } else {
        B_AX_FWDL_PATH_RDY
    }) as u8;
    let mut timeout: u32 = 0;
    let mut val: u8 = 0;
    if card.hci.kind == RTW89_HCI_TYPE_USB {
        timeout = FWDL_WAIT_CNT_USB;
    } else {
        timeout = FWDL_WAIT_CNT;
    }
    Ok(card.poll(1, timeout, |card| {
        val = card.read8(R_AX_WCPU_FW_CTRL)?;
        Ok((val as u32 & check as u32) != 0)
    })?)
}

/// `rtw89_fw_get_rdy_ax`
pub(crate) fn fw_get_rdy<L: Link>(card: &mut Card<L>, kind: u32) -> Done<L, u8> {
    let val: u8 = card.read8(R_AX_WCPU_FW_CTRL)?;
    Ok(((val as u32 & B_AX_WCPU_FWDL_STS_MASK) >> 5) as u8)
}

/// `rtw89_read_efuse_ver`
pub(crate) fn read_efuse_ver<L: Link>(card: &mut Card<L>, ecv: &mut u8) -> Done<L, i32> {
    let mut ret: i32 = 0;
    let mut val: u8 = 0;
    ret = {
        val = card.fuse_byte(EF_FV_OFSET)?;
        0
    };
    if ret != 0 {
        return Ok(ret);
    }
    *ecv = ((val as u32 & EF_CV_MASK) >> 4) as u8;
    if *ecv == 0xf {
        return Ok(-2);
    }
    Ok(0)
}

/// `chk_dle_rdy_ax`
pub(crate) fn chk_dle_rdy<L: Link>(card: &mut Card<L>, wde_or_ple: bool) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut mask: u32 = 0;
    let mut ini: u32 = 0;
    if wde_or_ple {
        reg = R_AX_WDE_INI_STATUS;
        mask = WDE_MGN_INI_RDY;
    } else {
        reg = R_AX_PLE_INI_STATUS;
        mask = PLE_MGN_INI_RDY;
    }
    Ok(card.poll(1, 0x7d0, |card| {
        ini = card.read(reg)?;
        Ok(ini & mask == mask)
    })?)
}

/// `dle_clk_en_ax`
pub(crate) fn dle_clk_en<L: Link>(card: &mut Card<L>, enable: bool) -> Done<L> {
    let mut val: u32 = B_AX_DLE_WDE_CLK_EN | B_AX_DLE_PLE_CLK_EN;
    if enable {
        if card.chip.chip_id == RTL8851B {
            val |= B_AX_AXIDMA_CLK_EN;
        }
        card.on(R_AX_DMAC_CLK_EN, val)?;
    } else {
        card.off(R_AX_DMAC_CLK_EN, val)?;
    }
    Ok(())
}

/// `dle_expected_used_size`
pub(crate) fn dle_expected_used_size<L: Link>(card: &mut Card<L>, mode: u32) -> Done<L, u32> {
    let mut size: u32 = card.chip.fifo_size;
    if mode == RTW89_QTA_SCC && card.hci.kind != RTW89_HCI_TYPE_USB {
        size = size.wrapping_sub(card.chip.dle_scc_rsvd_size);
    }
    Ok(size)
}

/// `dle_func_en_ax`
pub(crate) fn dle_func_en<L: Link>(card: &mut Card<L>, enable: bool) -> Done<L> {
    if enable {
        card.on(R_AX_DMAC_FUNC_EN, B_AX_DLE_WDE_EN | B_AX_DLE_PLE_EN)?;
    } else {
        card.off(R_AX_DMAC_FUNC_EN, B_AX_DLE_WDE_EN | B_AX_DLE_PLE_EN)?;
    }
    Ok(())
}

/// `dle_mix_cfg_ax`
pub(crate) fn dle_mix_cfg<L: Link>(card: &mut Card<L>, cfg: &DleMem) -> Done<L, i32> {
    let mut size_cfg: &'static DleSize = &DleSize::NONE;
    let mut val: u32 = 0;
    let mut bound: u8 = 0;
    val = card.read(R_AX_WDE_PKTBUF_CFG)?;
    size_cfg = cfg.wde_size;
    match size_cfg.pge_size as u32 {
        RTW89_WDE_PG_128 => {
            val = (val & !B_AX_WDE_PAGE_SEL_MASK) | 1;
        }
        RTW89_WDE_PG_256 => {
            return Ok(-22);
        }
        _ => {
            val = (val & !B_AX_WDE_PAGE_SEL_MASK) | 0;
        }
    }
    val = (val & !B_AX_WDE_START_BOUND_MASK) | (((bound as u32) << 8) & B_AX_WDE_START_BOUND_MASK);
    val = (val & !B_AX_WDE_FREE_PAGE_NUM_MASK)
        | (((size_cfg.lnk_pge_num as u32) << 16) & B_AX_WDE_FREE_PAGE_NUM_MASK);
    card.write(R_AX_WDE_PKTBUF_CFG, val)?;
    val = card.read(R_AX_PLE_PKTBUF_CFG)?;
    bound = ((size_cfg.lnk_pge_num as u32 + size_cfg.unlnk_pge_num as u32)
        .wrapping_mul(size_cfg.pge_size as u32)
        / DLE_BOUND_UNIT) as u8;
    size_cfg = cfg.ple_size;
    match size_cfg.pge_size as u32 {
        RTW89_PLE_PG_128 => {
            val = (val & !B_AX_PLE_PAGE_SEL_MASK) | 1;
        }
        RTW89_PLE_PG_256 => {
            val = (val & !B_AX_PLE_PAGE_SEL_MASK) | 2;
        }
        _ => {
            return Ok(-22);
        }
    }
    val = (val & !B_AX_PLE_START_BOUND_MASK) | (((bound as u32) << 8) & B_AX_PLE_START_BOUND_MASK);
    val = (val & !B_AX_PLE_FREE_PAGE_NUM_MASK)
        | (((size_cfg.lnk_pge_num as u32) << 16) & B_AX_PLE_FREE_PAGE_NUM_MASK);
    card.write(R_AX_PLE_PKTBUF_CFG, val)?;
    Ok(0)
}

/// `dle_quota_cfg`
pub(crate) fn dle_quota_cfg<L: Link>(
    card: &mut Card<L>,
    cfg: &DleMem,
    ext_wde_min_qt_wcpu: u16,
) -> Done<L> {
    let mac = card.chip.mac_def;
    wde_quota_cfg(card, cfg.wde_min_qt, cfg.wde_max_qt, ext_wde_min_qt_wcpu)?;
    ple_quota_cfg(card, cfg.ple_min_qt, cfg.ple_max_qt)?;
    Ok(())
}

/// `dle_used_size`
pub(crate) fn dle_used_size(cfg: &DleMem) -> u32 {
    let wde = cfg.wde_size;
    let ple = cfg.ple_size;
    let mut used: u32 = 0;
    used = (wde.pge_size as u32)
        .wrapping_mul(wde.lnk_pge_num as u32 + wde.unlnk_pge_num as u32)
        .wrapping_add(
            (ple.pge_size as u32).wrapping_mul(ple.lnk_pge_num as u32 + ple.unlnk_pge_num as u32),
        );
    if *cfg.rsvd1_size != DleRsvdSize::NONE {
        used = used.wrapping_add(cfg.rsvd0_size.size);
        used = used.wrapping_add(cfg.rsvd1_size.size);
    }
    used
}

/// `rtw89_mac_check_mac_en_ax`
pub(crate) fn mac_check_mac_en<L: Link>(card: &mut Card<L>, mac_idx: u8, sel: u32) -> Done<L, i32> {
    let mut val: u32 = 0;
    let mut r_val: u32 = 0;
    if sel == RTW89_DMAC_SEL {
        r_val = card.read(R_AX_DMAC_FUNC_EN)?;
        val = B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN;
    } else if sel == RTW89_CMAC_SEL && mac_idx == 0 {
        r_val = card.read(R_AX_CMAC_FUNC_EN)?;
        val = B_AX_CMAC_EN;
    } else if sel == RTW89_CMAC_SEL && mac_idx == 1 {
        r_val = card.read(R_AX_SYS_ISO_CTRL_EXTEND)?;
        val = B_AX_CMAC1_FEN;
    } else {
        return Ok(-22);
    }
    if r_val == RTW89_R32_EA || r_val == RTW89_R32_DEAD || val & r_val != val {
        return Ok(-14);
    }
    Ok(0)
}

/// `hfc_ch_ctrl`
pub(crate) fn hfc_ch_ctrl<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, i32> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut ret: i32 = 0;
    let mut val: u32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = hfc_ch_cfg_chk(card, ch)?;
    if ret != 0 {
        return Ok(ret);
    }
    if ch > 0xb {
        return Ok(-22);
    }
    val = ((card.mac.hfc_param.ch_cfg[ch as usize].min as u32 & B_AX_MIN_PG_MASK)
        | (((card.mac.hfc_param.ch_cfg[ch as usize].max as u32) << 16) & B_AX_MAX_PG_MASK))
        | (if card.mac.hfc_param.ch_cfg[ch as usize].grp != 0 {
            B_AX_GRP
        } else {
            0
        });
    card.write(regs.ach_page_ctrl.wrapping_add(ch as u32 * 4), val)?;
    Ok(0)
}

/// `hfc_func_en_ax`
pub(crate) fn hfc_func_en<L: Link>(card: &mut Card<L>, en: bool, h2c_en: bool) -> Done<L> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut val: u32 = 0;
    val = card.read(regs.hci_fc_ctrl)?;
    card.mac.hfc_param.en = en;
    card.mac.hfc_param.h2c_en = h2c_en;
    val = if en {
        val | B_AX_HCI_FC_EN
    } else {
        val & !B_AX_HCI_FC_EN
    };
    val = if h2c_en {
        val | B_AX_HCI_FC_CH12_EN
    } else {
        val & !B_AX_HCI_FC_CH12_EN
    };
    card.write(regs.hci_fc_ctrl, val)?;
    Ok(())
}

/// `hfc_h2c_cfg_ax`
pub(crate) fn hfc_h2c_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut val: u32 = 0;
    val = ((card.mac.hfc_param.prec_cfg.h2c_prec as u32) << 16) & B_AX_PREC_PAGE_CH12_MASK;
    card.write(regs.ch_page_ctrl, val)?;
    card.set(
        regs.hci_fc_ctrl,
        B_AX_HCI_FC_CH12_FULL_COND_MASK,
        card.mac.hfc_param.prec_cfg.h2c_full_cond as u32,
    )?;
    Ok(())
}

/// `hfc_mix_cfg_ax`
pub(crate) fn hfc_mix_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut val: u32 = 0;
    val = (card.mac.hfc_param.prec_cfg.ch011_prec as u32 & B_AX_PREC_PAGE_CH011_MASK)
        | (((card.mac.hfc_param.prec_cfg.h2c_prec as u32) << 16) & B_AX_PREC_PAGE_CH12_MASK);
    card.write(regs.ch_page_ctrl, val)?;
    val = card.mac.hfc_param.pub_cfg.pub_max as u32 & B_AX_PUBPG_ALL_MASK;
    card.write(regs.pub_page_ctrl2, val)?;
    val = (card.mac.hfc_param.prec_cfg.wp_ch07_prec as u32 & B_AX_PREC_PAGE_WP_CH07_MASK)
        | (((card.mac.hfc_param.prec_cfg.wp_ch811_prec as u32) << 16)
            & B_AX_PREC_PAGE_WP_CH811_MASK);
    card.write(regs.wp_page_ctrl1, val)?;
    val = (card.read(regs.hci_fc_ctrl)? & !B_AX_HCI_FC_MODE_MASK)
        | (((card.mac.hfc_param.mode as u32) << 1) & B_AX_HCI_FC_MODE_MASK);
    val = (val & !B_AX_HCI_FC_WD_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.ch011_full_cond as u32) << 4)
            & B_AX_HCI_FC_WD_FULL_COND_MASK);
    val = (val & !B_AX_HCI_FC_CH12_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.h2c_full_cond as u32) << 10)
            & B_AX_HCI_FC_CH12_FULL_COND_MASK);
    val = (val & !B_AX_HCI_FC_WP_CH07_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.wp_ch07_full_cond as u32) << 6)
            & B_AX_HCI_FC_WP_CH07_FULL_COND_MASK);
    val = (val & !B_AX_HCI_FC_WP_CH811_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.wp_ch811_full_cond as u32) << 8)
            & B_AX_HCI_FC_WP_CH811_FULL_COND_MASK);
    card.write(regs.hci_fc_ctrl, val)?;
    Ok(())
}

/// `hfc_pub_ctrl`
pub(crate) fn hfc_pub_ctrl<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = hfc_pub_cfg_chk(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    val = (card.mac.hfc_param.pub_cfg.grp0 as u32 & B_AX_PUBPG_G0_MASK)
        | (((card.mac.hfc_param.pub_cfg.grp1 as u32) << 16) & B_AX_PUBPG_G1_MASK);
    card.write(regs.pub_page_ctrl1, val)?;
    val = card.mac.hfc_param.pub_cfg.wp_thrd as u32 & B_AX_WP_THRD_MASK;
    card.write(regs.wp_page_ctrl2, val)?;
    Ok(0)
}

/// `hfc_reset_param`
pub(crate) fn hfc_reset_param<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let qta_mode: u8 = card.mac.dle_info.qta_mode as u8;
    let param_ini = card.chip.qta_def.hfc_param_ini[card.hci.dle_type as usize][qta_mode as usize];
    card.mac.hfc_param.en = false;
    card.mac.hfc_param.pub_cfg = *param_ini.pub_cfg;
    card.mac.hfc_param.prec_cfg = *param_ini.prec_cfg;
    if !param_ini.ch_cfg.is_empty() {
        card.mac.hfc_param.ch_cfg = param_ini.ch_cfg;
    }
    card.mac.hfc_param.ch_info = [HfcChInfo::NONE; 13];
    card.mac.hfc_param.pub_info = HfcPubInfo::NONE;
    card.mac.hfc_param.mode = param_ini.mode;
    Ok(0)
}

/// `hfc_upd_ch_info`
pub(crate) fn hfc_upd_ch_info<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, i32> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if ch > 0xc {
        return Ok(-22);
    }
    val = card.read(regs.ach_page_info.wrapping_add(ch as u32 * 4))?;
    card.mac.hfc_param.ch_info[ch as usize].aval = ((val & B_AX_AVAL_PG_MASK) >> 16) as u16;
    if ch < 0xc {
        card.mac.hfc_param.ch_info[ch as usize].used = (val & B_AX_USE_PG_MASK) as u16;
    } else {
        card.mac.hfc_param.ch_info[ch as usize].used =
            (card.mac.hfc_param.ch_cfg[ch as usize].min as i32
                - card.mac.hfc_param.ch_info[ch as usize].aval as i32) as u16;
    }
    Ok(0)
}

/// `hfc_upd_mix_info`
pub(crate) fn hfc_upd_mix_info<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mac = card.chip.mac_def;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    hfc_get_mix_info(card)?;
    ret = hfc_pub_info_chk(card)?;
    if card.mac.hfc_param.en && ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `rtw89_disable_fw_watchdog`
pub(crate) fn disable_fw_watchdog<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val32: u32 = 0;
    if phy::is_rtl885xb(card)? {
        card.off(R_AX_PLATFORM_ENABLE, B_AX_APB_WRAP_EN)?;
        card.on(R_AX_PLATFORM_ENABLE, B_AX_APB_WRAP_EN)?;
        return Ok(());
    }
    mac_mem_write(
        card,
        R_AX_WDT_CTRL,
        WDT_CTRL_ALL_DIS,
        RTW89_MAC_MEM_CPU_LOCAL,
    )?;
    val32 = mac_mem_read(card, R_AX_WDT_STATUS, RTW89_MAC_MEM_CPU_LOCAL)?;
    val32 |= B_AX_FS_WDT_INT;
    val32 &= !B_AX_FS_WDT_INT_MSK;
    mac_mem_write(card, R_AX_WDT_STATUS, val32, RTW89_MAC_MEM_CPU_LOCAL)?;
    Ok(())
}

/// `chip_func_en_ax`
pub(crate) fn chip_func_en<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    if chip_id == RTL8852A || phy::is_rtl885xb(card)? {
        card.on(R_AX_SPS_DIG_ON_CTRL0, B_AX_OCP_L1_MASK)?;
    }
    Ok(0)
}

/// `cmac_func_en_ax`
pub(crate) fn cmac_func_en<L: Link>(card: &mut Card<L>, mac_idx: u8, en: bool) -> Done<L, i32> {
    let mut func_en: u32 = 0;
    let mut ck_en: u32 = 0;
    let mut c1pc_en: u32 = 0;
    let mut addrl_func_en: [u32; 2] = [R_AX_CMAC_FUNC_EN, R_AX_CMAC_FUNC_EN_C1];
    let mut addrl_ck_en: [u32; 2] = [R_AX_CK_EN, R_AX_CK_EN_C1];
    func_en = ((((((((B_AX_CMAC_EN | B_AX_CMAC_TXEN) | B_AX_CMAC_RXEN) | B_AX_PHYINTF_EN)
        | B_AX_CMAC_DMA_EN)
        | B_AX_PTCLTOP_EN)
        | B_AX_SCHEDULER_EN)
        | B_AX_TMAC_EN)
        | B_AX_RMAC_EN)
        | B_AX_CMAC_CRPRT;
    ck_en = (((((B_AX_CMAC_CKEN | B_AX_PHYINTF_CKEN) | B_AX_CMAC_DMA_CKEN) | B_AX_PTCLTOP_CKEN)
        | B_AX_SCHEDULER_CKEN)
        | B_AX_TMAC_CKEN)
        | B_AX_RMAC_CKEN;
    c1pc_en = (((B_AX_R_SYM_WLCMAC1_PC_EN | B_AX_R_SYM_WLCMAC1_P1_PC_EN)
        | B_AX_R_SYM_WLCMAC1_P2_PC_EN)
        | B_AX_R_SYM_WLCMAC1_P3_PC_EN)
        | B_AX_R_SYM_WLCMAC1_P4_PC_EN;
    if en {
        if mac_idx == 1 {
            card.on(R_AX_AFE_CTRL1, c1pc_en)?;
            card.off(R_AX_SYS_ISO_CTRL_EXTEND, B_AX_R_SYM_ISO_CMAC12PP)?;
            card.on(R_AX_SYS_ISO_CTRL_EXTEND, B_AX_CMAC1_FEN)?;
        }
        card.on(addrl_ck_en[mac_idx as usize], ck_en)?;
        card.on(addrl_func_en[mac_idx as usize], func_en)?;
    } else {
        card.off(addrl_func_en[mac_idx as usize], func_en)?;
        card.off(addrl_ck_en[mac_idx as usize], ck_en)?;
        if mac_idx == 1 {
            card.off(R_AX_SYS_ISO_CTRL_EXTEND, B_AX_CMAC1_FEN)?;
            card.on(R_AX_SYS_ISO_CTRL_EXTEND, B_AX_R_SYM_ISO_CMAC12PP)?;
            card.off(R_AX_AFE_CTRL1, c1pc_en)?;
        }
    }
    Ok(0)
}

/// `dmac_func_en_ax`
pub(crate) fn dmac_func_en<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    let mut val32: u32 = 0;
    if chip_id == RTL8852C {
        val32 = ((((((((((((B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) | B_AX_MAC_SEC_EN)
            | B_AX_DISPATCHER_EN)
            | B_AX_DLE_CPUIO_EN)
            | B_AX_PKT_IN_EN)
            | B_AX_DMAC_TBL_EN)
            | B_AX_PKT_BUF_EN)
            | B_AX_STA_SCH_EN)
            | B_AX_TXPKT_CTRL_EN)
            | B_AX_WD_RLS_EN)
            | B_AX_MPDU_PROC_EN)
            | B_AX_DMAC_CRPRT)
            | B_AX_H_AXIDMA_EN;
    } else {
        val32 = (((((((((((B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) | B_AX_MAC_SEC_EN)
            | B_AX_DISPATCHER_EN)
            | B_AX_DLE_CPUIO_EN)
            | B_AX_PKT_IN_EN)
            | B_AX_DMAC_TBL_EN)
            | B_AX_PKT_BUF_EN)
            | B_AX_STA_SCH_EN)
            | B_AX_TXPKT_CTRL_EN)
            | B_AX_WD_RLS_EN)
            | B_AX_MPDU_PROC_EN)
            | B_AX_DMAC_CRPRT;
    }
    card.write(R_AX_DMAC_FUNC_EN, val32)?;
    val32 = ((((((B_AX_MAC_SEC_CLK_EN | B_AX_DISPATCHER_CLK_EN) | B_AX_DLE_CPUIO_CLK_EN)
        | B_AX_PKT_IN_CLK_EN)
        | B_AX_STA_SCH_CLK_EN)
        | B_AX_TXPKT_CTRL_CLK_EN)
        | B_AX_WD_RLS_CLK_EN)
        | B_AX_BBRPT_CLK_EN;
    if chip_id == RTL8852BT {
        val32 |= B_AX_AXIDMA_CLK_EN;
    }
    card.write(R_AX_DMAC_CLK_EN, val32)?;
    Ok(0)
}

/// `cmac_init_ax`
pub(crate) fn cmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = scheduler_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = addr_cam_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = rx_fltr_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cca_ctrl_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = nav_ctrl_init(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = spatial_reuse_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = tmac_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = trxptcl_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = rmac_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_com_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = ptcl_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_dma_init(card, mac_idx)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(ret)
}

/// `dmac_init_ax`
pub(crate) fn dmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = {
        let v100 = card.mac.qta_mode;
        mac_dle_init(card, v100, RTW89_QTA_INVALID)?
    };
    if ret != 0 {
        return Ok(ret);
    }
    ret = {
        let v101 = card.mac.qta_mode;
        mac_preload_init(card, RTW89_MAC_0, v101)?
    };
    if ret != 0 {
        return Ok(ret);
    }
    ret = mac_hfc_init(card, true, true, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = sta_sch_init(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = mpdu_proc_init(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = sec_eng_init(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(ret)
}

/// `enable_imr_ax`
pub(crate) fn enable_imr<L: Link>(card: &mut Card<L>, mac_idx: u8, sel: u32) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, sel)?;
    if ret != 0 {
        return Ok(ret);
    }
    if sel == RTW89_DMAC_SEL {
        wdrls_imr_enable(card)?;
        wsec_imr_enable(card)?;
        mpdu_trx_imr_enable(card)?;
        sta_sch_imr_enable(card)?;
        txpktctl_imr_enable(card)?;
        wde_imr_enable(card)?;
        ple_imr_enable(card)?;
        pktin_imr_enable(card)?;
        dispatcher_imr_enable(card)?;
        cpuio_imr_enable(card)?;
        bbrpt_imr_enable(card)?;
    } else if sel == RTW89_CMAC_SEL {
        scheduler_imr_enable(card, mac_idx)?;
        ptcl_imr_enable(card, mac_idx)?;
        cdma_imr_enable(card, mac_idx)?;
        phy_intf_imr_enable(card, mac_idx)?;
        rmac_imr_enable(card, mac_idx)?;
        tmac_imr_enable(card, mac_idx)?;
    } else {
        return Ok(-22);
    }
    Ok(0)
}

/// `err_imr_ctrl_ax`
pub(crate) fn err_imr_ctrl<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    card.write(
        R_AX_DMAC_ERR_IMR,
        if en {
            DMAC_ERR_IMR_EN
        } else {
            DMAC_ERR_IMR_DIS
        },
    )?;
    card.write(
        R_AX_CMAC_ERR_IMR,
        if en {
            CMAC0_ERR_IMR_EN
        } else {
            CMAC0_ERR_IMR_DIS
        },
    )?;
    if !phy::is_rtl885xb(card)? && card.mac.dle_info.c1_rx_qta != 0 {
        card.write(
            R_AX_CMAC_ERR_IMR_C1,
            if en {
                CMAC1_ERR_IMR_EN
            } else {
                CMAC1_ERR_IMR_DIS
            },
        )?;
    }
    Ok(())
}

/// `set_host_rpr_ax`
pub(crate) fn set_host_rpr<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        card.set(R_AX_WDRLS_CFG, B_AX_WDRLS_MODE_MASK, RTW89_RPR_MODE_POH)?;
        card.on(R_AX_RLSRPT0_CFG0, B_AX_RLSRPT0_FLTR_MAP_MASK)?;
    } else {
        card.set(R_AX_WDRLS_CFG, B_AX_WDRLS_MODE_MASK, RTW89_RPR_MODE_STF)?;
        card.off(R_AX_RLSRPT0_CFG0, B_AX_RLSRPT0_FLTR_MAP_MASK)?;
    }
    card.set(R_AX_RLSRPT0_CFG1, B_AX_RLSRPT0_AGGNUM_MASK, 0x1e)?;
    card.set(R_AX_RLSRPT0_CFG1, B_AX_RLSRPT0_TO_MASK, 0xff)?;
    Ok(0)
}

/// `rtw89_mac_port_cfg_bcn_early`
pub(crate) fn mac_port_cfg_bcn_early<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set(p.bcn_early, B_AX_BCNERLY_MASK, BCN_ERLY_DEF)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_bcn_hold_time`
pub(crate) fn mac_port_cfg_bcn_hold_time<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set(p.tbtt_prohib, B_AX_TBTT_HOLD_MASK, BCN_HOLD_DEF)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_bcn_intv`
pub(crate) fn mac_port_cfg_bcn_intv<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let mut bcn_int: u16 = 0;
    if card.network.beacon_int != 0 {
        bcn_int = card.network.beacon_int;
    } else {
        bcn_int = 0x64;
    }
    card.set(p.bcn_space, B_AX_BCN_SPACE_MASK, bcn_int as u32)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_bcn_mask_area`
pub(crate) fn mac_port_cfg_bcn_mask_area<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set(p.bcn_area, B_AX_BCN_MSK_AREA_MASK, BCN_MASK_DEF)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_bcn_prct`
pub(crate) fn mac_port_cfg_bcn_prct<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let en: bool = card.link.net_type != 0;
    let bits: u32 = B_AX_TBTT_PROHIB_EN | B_AX_BRK_SETUP;
    if en {
        card.on(p.port_cfg, bits)?;
    } else {
        card.off(p.port_cfg, bits)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_bcn_psr_rpt`
pub(crate) fn mac_port_cfg_bcn_psr_rpt<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let mut bssid_index: u8 = 0;
    let mut reg: u32 = 0;
    if card.network.nontransmitted {
        bssid_index = card.network.bssid_index;
    } else {
        bssid_index = 0;
    }
    reg = p.bcn_psr_rpt.wrapping_add(card.link.port as u32 * 4);
    card.set(reg, B_AX_BCAID_P0_MASK, bssid_index as u32)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_bcn_setup_time`
pub(crate) fn mac_port_cfg_bcn_setup_time<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set(p.tbtt_prohib, B_AX_TBTT_SETUP_MASK, BCN_SETUP_DEF)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_bss_color`
pub(crate) fn mac_port_cfg_bss_color<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let mut masks: [u32; 5] = [
        B_AX_BSS_COLOB_AX_PORT_0_MASK,
        B_AX_BSS_COLOB_AX_PORT_1_MASK,
        B_AX_BSS_COLOB_AX_PORT_2_MASK,
        B_AX_BSS_COLOB_AX_PORT_3_MASK,
        B_AX_BSS_COLOB_AX_PORT_4_MASK,
    ];
    let port: u8 = card.link.port;
    let mut reg_base: u32 = 0;
    let mut reg: u32 = 0;
    let mut bss_color: u8 = 0;
    bss_color = 0;
    reg_base = if port >= 4 {
        p.bss_color.wrapping_add(4)
    } else {
        p.bss_color
    };
    reg = reg_base;
    card.set(reg, masks[port as usize], bss_color as u32)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_func_en`
pub(crate) fn mac_port_cfg_func_en<L: Link>(card: &mut Card<L>, enable: bool) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    if enable {
        card.on(p.port_cfg, B_AX_PORT_FUNC_EN)?;
    } else {
        card.off(p.port_cfg, B_AX_PORT_FUNC_EN)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_func_sw`
pub(crate) fn mac_port_cfg_func_sw<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let chip = card.chip;
    let mut need_backup: bool = false;
    let mut backup_val: u32 = 0;
    let mut beacon_int: u16 = 0;
    if card.get(p.port_cfg, B_AX_PORT_FUNC_EN)? == 0 {
        return Ok(());
    }
    if chip.chip_id == RTL8852A && card.link.port != 0 {
        need_backup = true;
        backup_val = card.read(p.tbtt_prohib)?;
    }
    if chip.chip_id == RTL8852A {
        card.off(p.tbtt_prohib, B_AX_TBTT_SETUP_MASK)?;
        card.set(p.tbtt_prohib, B_AX_TBTT_HOLD_MASK, 1)?;
        card.off16(p.tbtt_early, 0xfff)?;
        card.off16(p.bcn_early, 0xfff)?;
    }
    beacon_int = card.network.beacon_int;
    card.wait((beacon_int as u32 + 1) * 0x3e8)?;
    card.off(p.port_cfg, B_AX_PORT_FUNC_EN | B_AX_BRK_SETUP)?;
    card.on(p.port_cfg, B_AX_TSFTR_RST)?;
    card.write(p.bcn_cnt_tmr, 0)?;
    if need_backup {
        card.write(p.tbtt_prohib, backup_val)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_hiq_drop`
pub(crate) fn mac_port_cfg_hiq_drop<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let port: u8 = card.link.port;
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    reg = p.mbssid_drop;
    val = card.read(reg)?;
    val &= !((1u32.wrapping_shl(port as u32) << 16) & B_AX_PORT_DROP_4_0_MASK);
    if port == 0 {
        val &= 0xfffffffe;
    }
    card.write(reg, val)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_hiq_dtim`
pub(crate) fn mac_port_cfg_hiq_dtim<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let mut dtim_period: u8 = 0;
    let mut addr: u32 = 0;
    dtim_period = card.network.dtim_period;
    addr = p.md_tsft;
    card.on8(addr, 3)?;
    card.set16(p.dtim_ctrl, B_AX_DTIM_NUM_MASK, dtim_period as u16)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_hiq_win`
pub(crate) fn mac_port_cfg_hiq_win<L: Link>(card: &mut Card<L>) -> Done<L> {
    let win: u8 = (if card.link.net_type == 3 { 0x10 } else { 0 }) as u8;
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let port: u8 = card.link.port;
    let mut reg: u32 = 0;
    reg = p.hiq_win[port as usize];
    card.write8(reg, win)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_mbssid`
pub(crate) fn mac_port_cfg_mbssid<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let port: u8 = card.link.port;
    let mut reg: u32 = 0;
    if card.link.net_type == 3 {
        return Ok(());
    }
    if port == 0 {
        reg = p.mbssid;
        card.off(reg, B_AX_P0MB_ALL_MASK)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_net_type`
pub(crate) fn mac_port_cfg_net_type<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set(p.port_cfg, B_AX_NET_TYPE_MASK, card.link.net_type as u32)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_rx_rpt`
pub(crate) fn mac_port_cfg_rx_rpt<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    if en {
        card.on(p.port_cfg, B_AX_RXBCN_RPT_EN)?;
    } else {
        card.off(p.port_cfg, B_AX_RXBCN_RPT_EN)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_rx_sw`
pub(crate) fn mac_port_cfg_rx_sw<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    let en: bool = card.link.net_type == 2 || card.link.net_type == 1;
    let bit: u32 = B_AX_RX_BSSID_FIT_EN;
    if en {
        card.on(p.port_cfg, bit)?;
    } else {
        card.off(p.port_cfg, bit)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_rx_sync_by_nettype`
pub(crate) fn mac_port_cfg_rx_sync_by_nettype<L: Link>(card: &mut Card<L>) -> Done<L> {
    let en: bool = card.link.net_type == 2 || card.link.net_type == 1;
    mac_port_cfg_rx_sync(card, en)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_tbtt_agg`
pub(crate) fn mac_port_cfg_tbtt_agg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set16(p.tbtt_agg, B_AX_TBTT_AGG_NUM_MASK, 1)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_tbtt_early`
pub(crate) fn mac_port_cfg_tbtt_early<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    card.set16(p.tbtt_early, B_AX_TBTTERLY_MASK, 5)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_tx_rpt`
pub(crate) fn mac_port_cfg_tx_rpt<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    if en {
        card.on(p.port_cfg, B_AX_TXBCN_RPT_EN)?;
    } else {
        card.off(p.port_cfg, B_AX_TXBCN_RPT_EN)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_tx_sw_by_nettype`
pub(crate) fn mac_port_cfg_tx_sw_by_nettype<L: Link>(card: &mut Card<L>) -> Done<L> {
    let en: bool = card.link.net_type == 3 || card.link.net_type == 1;
    mac_port_cfg_tx_sw(card, en)?;
    Ok(())
}

/// `rtw89_mac_read_lte`
pub(crate) fn mac_read_lte<L: Link>(
    card: &mut Card<L>,
    offset: u32,
    val: &mut u32,
) -> Done<L, i32> {
    let mut lte_ctrl: u8 = 0;
    let mut ret: i32 = 0;
    ret = card.poll(0x32, 0xc350, |card| {
        lte_ctrl = card.read8(R_AX_LTE_CTRL + 3)?;
        Ok(lte_ctrl as u32 & 0x20 != 0)
    })?;
    card.write(R_AX_LTE_CTRL, 0x800f0000 | offset)?;
    *val = card.read(R_AX_LTE_RDATA)?;
    Ok(ret)
}

/// `rtw89_mac_write_lte`
pub(crate) fn mac_write_lte<L: Link>(card: &mut Card<L>, offset: u32, val: u32) -> Done<L, i32> {
    let mut lte_ctrl: u8 = 0;
    let mut ret: i32 = 0;
    ret = card.poll(0x32, 0xc350, |card| {
        lte_ctrl = card.read8(R_AX_LTE_CTRL + 3)?;
        Ok(lte_ctrl as u32 & 0x20 != 0)
    })?;
    card.write(R_AX_LTE_WDATA, val)?;
    card.write(R_AX_LTE_CTRL, 0xc00f0000 | offset)?;
    Ok(ret)
}

/// `rtw89_set_hw_sch_tx_en`
pub(crate) fn set_hw_sch_tx_en<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: u16,
    tx_en_mask: u16,
) -> Done<L, i32> {
    let reg: u32 = R_AX_CTN_TXEN;
    let mut val: u16 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.is_awake {
        return Ok(card.ask_sending(mac_idx, tx_en, tx_en_mask)?);
    }
    val = card.read16(reg)?;
    val = ((val as u32 & !(tx_en_mask as u32)) | (tx_en as u32 & tx_en_mask as u32)) as u16;
    card.write16(reg, val)?;
    Ok(0)
}

/// `rtw89_set_hw_sch_tx_en_v1`
pub(crate) fn set_hw_sch_tx_en_v1<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: u32,
    tx_en_mask: u32,
) -> Done<L, i32> {
    let reg: u32 = R_AX_CTN_DRV_TXEN;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    val = card.read(reg)?;
    val = (val & !tx_en_mask) | (tx_en & tx_en_mask);
    card.write(reg, val)?;
    Ok(0)
}

/// `ple_quota_cfg_ax`
pub(crate) fn ple_quota_cfg<L: Link>(
    card: &mut Card<L>,
    min_cfg: &PleQuota,
    max_cfg: &PleQuota,
) -> Done<L> {
    let mut val: u32 = 0;
    val = (min_cfg.cma0_tx as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.cma0_tx as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA0_CFG, val)?;
    val = (min_cfg.cma1_tx as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.cma1_tx as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA1_CFG, val)?;
    val = (min_cfg.c2h as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.c2h as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA2_CFG, val)?;
    val = (min_cfg.h2c as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.h2c as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA3_CFG, val)?;
    val = (min_cfg.wcpu as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.wcpu as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA4_CFG, val)?;
    val = (min_cfg.mpdu_proc as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.mpdu_proc as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA5_CFG, val)?;
    val = (min_cfg.cma0_dma as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.cma0_dma as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA6_CFG, val)?;
    val = (min_cfg.cma1_dma as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.cma1_dma as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA7_CFG, val)?;
    val = (min_cfg.bb_rpt as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.bb_rpt as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA8_CFG, val)?;
    val = (min_cfg.wd_rel as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.wd_rel as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA9_CFG, val)?;
    val = (min_cfg.cpu_io as u32 & B_AX_PLE_MIN_SIZE_MASK)
        | (((max_cfg.cpu_io as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
    card.write(R_AX_PLE_QTA10_CFG, val)?;
    if card.chip.chip_id == RTL8852C {
        val = (min_cfg.tx_rpt as u32 & B_AX_PLE_MIN_SIZE_MASK)
            | (((max_cfg.tx_rpt as u32) << 16) & B_AX_PLE_MAX_SIZE_MASK);
        card.write(R_AX_PLE_QTA11_CFG, val)?;
    }
    Ok(())
}

/// `wde_quota_cfg_ax`
pub(crate) fn wde_quota_cfg<L: Link>(
    card: &mut Card<L>,
    min_cfg: &WdeQuota,
    max_cfg: &WdeQuota,
    ext_wde_min_qt_wcpu: u16,
) -> Done<L> {
    let min_qt_wcpu: u16 = if ext_wde_min_qt_wcpu != 0xffff {
        ext_wde_min_qt_wcpu
    } else {
        min_cfg.wcpu
    };
    let mut val: u32 = 0;
    val = (min_cfg.hif as u32 & B_AX_WDE_MIN_SIZE_MASK)
        | (((max_cfg.hif as u32) << 16) & B_AX_WDE_MAX_SIZE_MASK);
    card.write(R_AX_WDE_QTA0_CFG, val)?;
    val = (min_qt_wcpu as u32 & B_AX_WDE_MIN_SIZE_MASK)
        | (((max_cfg.wcpu as u32) << 16) & B_AX_WDE_MAX_SIZE_MASK);
    card.write(R_AX_WDE_QTA1_CFG, val)?;
    val = (min_cfg.pkt_in as u32 & B_AX_WDE_MIN_SIZE_MASK)
        | (((max_cfg.pkt_in as u32) << 16) & B_AX_WDE_MAX_SIZE_MASK);
    card.write(R_AX_WDE_QTA3_CFG, val)?;
    val = (min_cfg.cpu_io as u32 & B_AX_WDE_MIN_SIZE_MASK)
        | (((max_cfg.cpu_io as u32) << 16) & B_AX_WDE_MAX_SIZE_MASK);
    card.write(R_AX_WDE_QTA4_CFG, val)?;
    Ok(())
}

/// `hfc_ch_cfg_chk`
pub(crate) fn hfc_ch_cfg_chk<L: Link>(card: &mut Card<L>, ch: u8) -> Done<L, i32> {
    if ch >= 0xd {
        return Ok(-22);
    }
    if (card.mac.hfc_param.ch_cfg[ch as usize].min != 0
        && (card.mac.hfc_param.ch_cfg[ch as usize].min) < card.mac.hfc_param.prec_cfg.ch011_prec)
        || card.mac.hfc_param.ch_cfg[ch as usize].max > card.mac.hfc_param.pub_cfg.pub_max
    {
        return Ok(-22);
    }
    if card.mac.hfc_param.ch_cfg[ch as usize].grp >= 2 {
        return Ok(-22);
    }
    Ok(0)
}

/// `hfc_pub_cfg_chk`
pub(crate) fn hfc_pub_cfg_chk<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    if card.mac.hfc_param.pub_cfg.grp0 as u32 + card.mac.hfc_param.pub_cfg.grp1 as u32
        != card.mac.hfc_param.pub_cfg.pub_max as u32
    {
        return Ok(-14);
    }
    Ok(0)
}

/// `hfc_get_mix_info_ax`
pub(crate) fn hfc_get_mix_info<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let regs = chip.page_regs;
    let mut val: u32 = 0;
    val = card.read(regs.pub_page_info1)?;
    card.mac.hfc_param.pub_info.g0_used = (val & B_AX_G0_USE_PG_MASK) as u16;
    card.mac.hfc_param.pub_info.g1_used = ((val & B_AX_G1_USE_PG_MASK) >> 16) as u16;
    val = card.read(regs.pub_page_info3)?;
    card.mac.hfc_param.pub_info.g0_aval = (val & B_AX_G0_AVAL_PG_MASK) as u16;
    card.mac.hfc_param.pub_info.g1_aval = ((val & B_AX_G1_AVAL_PG_MASK) >> 16) as u16;
    card.mac.hfc_param.pub_info.pub_aval =
        (card.read(regs.pub_page_info2)? & B_AX_PUB_AVAL_PG_MASK) as u16;
    card.mac.hfc_param.pub_info.wp_aval =
        ((card.read(regs.wp_page_info1)? & B_AX_WP_AVAL_PG_MASK) >> 16) as u16;
    val = card.read(regs.hci_fc_ctrl)?;
    card.mac.hfc_param.en = (if (val & B_AX_HCI_FC_EN) != 0 { 1 } else { 0 }) != 0;
    card.mac.hfc_param.h2c_en = (if (val & B_AX_HCI_FC_CH12_EN) != 0 {
        1
    } else {
        0
    }) != 0;
    card.mac.hfc_param.mode = ((val & B_AX_HCI_FC_MODE_MASK) >> 1) as u8;
    card.mac.hfc_param.prec_cfg.ch011_full_cond =
        ((val & B_AX_HCI_FC_WD_FULL_COND_MASK) >> 4) as u8;
    card.mac.hfc_param.prec_cfg.h2c_full_cond =
        ((val & B_AX_HCI_FC_CH12_FULL_COND_MASK) >> 10) as u8;
    card.mac.hfc_param.prec_cfg.wp_ch07_full_cond =
        ((val & B_AX_HCI_FC_WP_CH07_FULL_COND_MASK) >> 6) as u8;
    card.mac.hfc_param.prec_cfg.wp_ch811_full_cond =
        ((val & B_AX_HCI_FC_WP_CH811_FULL_COND_MASK) >> 8) as u8;
    val = card.read(regs.ch_page_ctrl)?;
    card.mac.hfc_param.prec_cfg.ch011_prec = (val & B_AX_PREC_PAGE_CH011_MASK) as u16;
    card.mac.hfc_param.prec_cfg.h2c_prec = ((val & B_AX_PREC_PAGE_CH12_MASK) >> 16) as u16;
    val = card.read(regs.pub_page_ctrl2)?;
    card.mac.hfc_param.pub_cfg.pub_max = (val & B_AX_PUBPG_ALL_MASK) as u16;
    val = card.read(regs.wp_page_ctrl1)?;
    card.mac.hfc_param.prec_cfg.wp_ch07_prec = (val & B_AX_PREC_PAGE_WP_CH07_MASK) as u16;
    card.mac.hfc_param.prec_cfg.wp_ch811_prec = ((val & B_AX_PREC_PAGE_WP_CH811_MASK) >> 16) as u16;
    val = card.read(regs.wp_page_ctrl2)?;
    card.mac.hfc_param.pub_cfg.wp_thrd = (val & B_AX_WP_THRD_MASK) as u16;
    val = card.read(regs.pub_page_ctrl1)?;
    card.mac.hfc_param.pub_cfg.grp0 = (val & B_AX_PUBPG_G0_MASK) as u16;
    card.mac.hfc_param.pub_cfg.grp1 = ((val & B_AX_PUBPG_G1_MASK) >> 16) as u16;
    Ok(())
}

/// `hfc_pub_info_chk`
pub(crate) fn hfc_pub_info_chk<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    if (card.mac.hfc_param.pub_info.g0_used as u32 + card.mac.hfc_param.pub_info.g1_used as u32)
        + card.mac.hfc_param.pub_info.pub_aval as u32
        != card.mac.hfc_param.pub_cfg.pub_max as u32
    {
        if card.chip.chip_id == RTL8852A {
            return Ok(0);
        } else {
            return Ok(-14);
        }
    }
    Ok(0)
}

/// `rtw89_mac_mem_read`
pub(crate) fn mac_mem_read<L: Link>(card: &mut Card<L>, offset: u32, sel: u32) -> Done<L, u32> {
    let mac = card.chip.mac_def;
    let addr: u32 = mac_mem_base_addrs(card, sel as u8)?.wrapping_add(offset);
    card.write(mac.filter_model_addr, addr)?;
    Ok(card.read(mac.indir_access_addr)?)
}

/// `rtw89_mac_mem_write`
pub(crate) fn mac_mem_write<L: Link>(
    card: &mut Card<L>,
    offset: u32,
    val: u32,
    sel: u32,
) -> Done<L> {
    let mac = card.chip.mac_def;
    let addr: u32 = mac_mem_base_addrs(card, sel as u8)?.wrapping_add(offset);
    card.write(mac.filter_model_addr, addr)?;
    card.write(mac.indir_access_addr, val)?;
    Ok(())
}

/// `addr_cam_init_ax`
pub(crate) fn addr_cam_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut val: u32 = 0;
    let mut reg: u32 = 0;
    let mut p_val: u16 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_ADDR_CAM_CTRL;
    val = card.read(reg)?;
    val |= (0x7f0000 | B_AX_ADDR_CAM_CLR) | B_AX_ADDR_CAM_EN;
    card.write(reg, val)?;
    ret = card.poll(1, TRXCFG_WAIT_CNT, |card| {
        p_val = card.read16(reg)?;
        Ok((p_val as u32 & B_AX_ADDR_CAM_CLR) == 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `cca_ctrl_init_ax`
pub(crate) fn cca_ctrl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut val: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_CCA_CONTROL;
    val = card.read(reg)?;
    val |= ((((((((((((B_AX_TB_CHK_BASIC_NAV | B_AX_TB_CHK_BTCCA) | B_AX_TB_CHK_EDCCA)
        | B_AX_TB_CHK_CCA_P20)
        | B_AX_SIFS_CHK_BTCCA)
        | B_AX_SIFS_CHK_CCA_P20)
        | B_AX_CTN_CHK_INTRA_NAV)
        | B_AX_CTN_CHK_BASIC_NAV)
        | B_AX_CTN_CHK_BTCCA)
        | B_AX_CTN_CHK_EDCCA)
        | B_AX_CTN_CHK_CCA_S80)
        | B_AX_CTN_CHK_CCA_S40)
        | B_AX_CTN_CHK_CCA_S20)
        | B_AX_CTN_CHK_CCA_P20;
    val &= 0x71e1feff;
    card.write(reg, val)?;
    patch_dis_resp_chk(card, mac_idx)?;
    Ok(0)
}

/// `cmac_com_init_ax`
pub(crate) fn cmac_com_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    let mut val: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_TX_SUB_CARRIER_VALUE;
    val = card.read(reg)?;
    val = (val & !B_AX_TXSC_20M_MASK) | 0;
    val = (val & !B_AX_TXSC_40M_MASK) | 0;
    val = (val & !B_AX_TXSC_80M_MASK) | 0;
    card.write(reg, val)?;
    if chip_id == RTL8852A || phy::is_rtl885xb(card)? {
        reg = R_AX_PTCL_RRSR1;
        card.set(reg, B_AX_RRSR_RATE_EN_MASK, RRSR_OFDM_CCK_EN)?;
    }
    Ok(0)
}

/// `cmac_dma_init_ax`
pub(crate) fn cmac_dma_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    if !phy::is_rtl885xb(card)? {
        return Ok(0);
    }
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_RXDMA_CTRL_0;
    card.off8(reg, 0x3f)?;
    Ok(0)
}

/// `nav_ctrl_init_ax`
pub(crate) fn nav_ctrl_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    card.on(
        R_AX_WMAC_NAV_CTL,
        (B_AX_WMAC_PLCP_UP_NAV_EN | B_AX_WMAC_TF_UP_NAV_EN) | B_AX_WMAC_NAV_UPPER_EN,
    )?;
    card.set(R_AX_WMAC_NAV_CTL, B_AX_WMAC_NAV_UPPER_MASK, NAV_25MS)?;
    Ok(0)
}

/// `ptcl_init_ax`
pub(crate) fn ptcl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    let mut val: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if card.hci.kind == RTW89_HCI_TYPE_PCIE {
        reg = R_AX_SIFS_SETTING;
        val = card.read(reg)?;
        val = (val & 0xffffff) | 0x4000000;
        val = (val & !B_AX_HW_CTS2SELF_PKT_LEN_TH_TWW_MASK) | 0x40000;
        val |= B_AX_HW_CTS2SELF_EN;
        card.write(reg, val)?;
        reg = R_AX_PTCL_FSM_MON;
        val = card.read(reg)?;
        val = (val & !B_AX_PTCL_TX_ARB_TO_THR_MASK) | 0x3f;
        val &= !B_AX_PTCL_TX_ARB_TO_MODE;
        card.write(reg, val)?;
    }
    if mac_idx == 0 {
        card.on8(R_AX_PTCL_COMMON_SETTING_0, 3)?;
        card.off8(R_AX_PTCL_COMMON_SETTING_0, 0x1c)?;
        card.set8(R_AX_PTCLRPT_FULL_HDL, B_AX_SPE_RPT_PATH_MASK, 1)?;
    } else if mac_idx == 1 {
        card.set8(R_AX_PTCLRPT_FULL_HDL_C1, B_AX_SPE_RPT_PATH_MASK, 1)?;
    }
    if chip_id == RTL8852A || phy::is_rtl885xb(card)? {
        reg = R_AX_AGG_LEN_VHT_0;
        card.set(reg, B_AX_AMPDU_MAX_LEN_VHT_MASK, 0x3ff80)?;
    }
    Ok(0)
}

/// `rmac_init_ax`
pub(crate) fn rmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip_id: u32 = card.chip.chip_id;
    let mut ret: i32 = 0;
    let mut reg: u32 = 0;
    let mut rx_max_len: u32 = 0;
    let mut rx_qta: u32 = 0;
    let mut val: u16 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if mac_idx == 0 {
        rst_bacam(card)?;
    }
    reg = R_AX_RESPBA_CAM_CTRL;
    card.on8(reg, 4)?;
    reg = R_AX_DLK_PROTECT_CTL;
    val = card.read16(reg)?;
    val = ((val as u32 & !B_AX_RX_DLK_DATA_TIME_MASK) | 0xf0) as u16;
    val = ((val as u32 & !B_AX_RX_DLK_CCA_TIME_MASK) | 0x2000) as u16;
    if chip_id == RTL8852BT {
        val |= 2;
    }
    card.write16(reg, val)?;
    reg = R_AX_RCR;
    card.set8(reg, B_AX_CH_EN_MASK, 1)?;
    reg = R_AX_RX_FLTR_OPT;
    if mac_idx == 0 {
        rx_qta = card.mac.dle_info.c0_rx_qta as u32;
    } else {
        rx_qta = card.mac.dle_info.c1_rx_qta as u32;
    }
    rx_qta = rx_qta.min(PLD_RLS_MAX_PG);
    rx_max_len = rx_qta.wrapping_mul(card.mac.dle_info.ple_pg_size as u32);
    rx_max_len = rx_max_len.min(RX_SPEC_MAX_LEN);
    rx_max_len = rx_max_len / RX_MAX_LEN_UNIT;
    card.set(reg, B_AX_RX_MPDU_MAX_LEN_MASK, rx_max_len)?;
    if chip_id == RTL8852A && card.hal.cv == 1 {
        card.set16(R_AX_DLK_PROTECT_CTL, B_AX_RX_DLK_CCA_TIME_MASK, 0)?;
        card.on16(R_AX_RCR, 0x1000)?;
    }
    reg = R_AX_PLCP_HDR_FLTR;
    card.off8(reg, 0x10)?;
    Ok(ret)
}

/// `rx_fltr_init_ax`
pub(crate) fn rx_fltr_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut ret: i32 = 0;
    let mut mac_ftlr: u32 = 0;
    let mut plcp_ftlr: u32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    for i in 0..=2 {
        ret = mac_typ_fltr_opt(card, i as u32, RTW89_FWD_TO_HOST, mac_idx)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    mac_ftlr = card.hal.rx_fltr;
    plcp_ftlr = (((((B_AX_CCK_CRC_CHK | B_AX_CCK_SIG_CHK) | B_AX_LSIG_PARITY_CHK_EN)
        | B_AX_SIGA_CRC_CHK)
        | B_AX_VHT_SU_SIGB_CRC_CHK)
        | B_AX_VHT_MU_SIGB_CRC_CHK)
        | B_AX_HE_SIGB_CRC_CHK;
    card.write(R_AX_RX_FLTR_OPT, mac_ftlr)?;
    card.write16(R_AX_PLCP_HDR_FLTR, plcp_ftlr as u16)?;
    Ok(0)
}

/// `scheduler_init_ax`
pub(crate) fn scheduler_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut ret: i32 = 0;
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_PREBKF_CFG_1;
    if card.chip.chip_id == RTL8852C {
        card.set(reg, B_AX_SIFS_MACTXEN_T1_MASK, SIFS_MACTXEN_T1_V1)?;
    } else {
        card.set(reg, B_AX_SIFS_MACTXEN_T1_MASK, SIFS_MACTXEN_T1)?;
    }
    if phy::is_rtl885xb(card)? {
        reg = R_AX_SCH_EXT_CTRL;
        card.on(reg, B_AX_PORT_RST_TSF_ADV)?;
    }
    reg = R_AX_CCA_CFG_0;
    card.off(reg, B_AX_BTCCA_EN)?;
    reg = R_AX_PREBKF_CFG_0;
    if card.chip.chip_id == RTL8852C {
        val = card.get(R_AX_SEC_ENG_CTRL, B_AX_TX_PARTIAL_MODE)?;
        if val == 0 {
            card.set(reg, B_AX_PREBKF_TIME_MASK, SCH_PREBKF_24US)?;
        }
    } else {
        card.set(reg, B_AX_PREBKF_TIME_MASK, SCH_PREBKF_24US)?;
    }
    Ok(0)
}

/// `spatial_reuse_init_ax`
pub(crate) fn spatial_reuse_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_RX_SR_CTRL;
    card.off8(reg, 1)?;
    reg = R_AX_BSSID_SRC_CTRL;
    card.on8(reg, 1)?;
    Ok(0)
}

/// `tmac_init_ax`
pub(crate) fn tmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_MAC_LOOPBACK;
    card.off(reg, B_AX_MACLBK_EN)?;
    reg = R_AX_TCR0;
    card.set(reg, B_AX_TCR_UDF_THSD_MASK, TCR_UDF_THSD)?;
    reg = R_AX_TXD_FIFO_CTRL;
    card.set(reg, B_AX_TXDFIFO_HIGH_MCS_THRE_MASK, TXDFIFO_HIGH_MCS_THRE)?;
    card.set(reg, B_AX_TXDFIFO_LOW_MCS_THRE_MASK, TXDFIFO_LOW_MCS_THRE)?;
    Ok(0)
}

/// `trxptcl_init_ax`
pub(crate) fn trxptcl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip = card.chip;
    let rrsr = chip.rrsr_cfgs;
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    let mut sifs: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = R_AX_TRXPTCL_RESP_0;
    val = card.read(reg)?;
    val &= !B_AX_WMAC_SPEC_SIFS_CCK_MASK;
    val |= 0xa;
    match card.chip.chip_id {
        RTL8852A => {
            sifs = WMAC_SPEC_SIFS_OFDM_52A;
        }
        RTL8851B | RTL8852B | RTL8852BT => {
            sifs = WMAC_SPEC_SIFS_OFDM_52B;
        }
        _ => {
            sifs = WMAC_SPEC_SIFS_OFDM_52C;
        }
    }
    val &= !B_AX_WMAC_SPEC_SIFS_OFDM_MASK;
    val |= (sifs << 8) & B_AX_WMAC_SPEC_SIFS_OFDM_MASK;
    card.write(reg, val)?;
    reg = R_AX_RXTRIG_TEST_USER_2;
    card.on(reg, B_AX_RXTRIG_FCSCHK_EN)?;
    reg = rrsr.ref_rate.addr;
    card.set(reg, rrsr.ref_rate.mask, rrsr.ref_rate.data)?;
    reg = rrsr.rsc.addr;
    card.set(reg, rrsr.rsc.mask, rrsr.rsc.data)?;
    Ok(0)
}

/// `mpdu_proc_init_ax`
pub(crate) fn mpdu_proc_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.write(R_AX_ACTION_FWD0, TRXCFG_MPDU_PROC_ACT_FRWD)?;
    card.write(R_AX_TF_FWD, TRXCFG_MPDU_PROC_TF_FRWD)?;
    card.on(R_AX_MPDU_PROC, B_AX_APPEND_FCS | B_AX_A_ICV_ERR)?;
    card.write(R_AX_CUT_AMSDU_CTRL, TRXCFG_MPDU_PROC_CUT_CTRL)?;
    Ok(0)
}

/// `rtw89_mac_preload_init`
pub(crate) fn mac_preload_init<L: Link>(
    card: &mut Card<L>,
    mac_idx: u32,
    mode: u32,
) -> Done<L, i32> {
    let mac = card.chip.mac_def;
    let chip = card.chip;
    if chip.chip_id == RTL8852A || phy::is_rtl885xb(card)? || !is_qta_poh(card)? {
        return Ok(0);
    }
    Ok(preload_init_set(card, mac_idx as u8, mode)?)
}

/// `sec_eng_init_ax`
pub(crate) fn sec_eng_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip = card.chip;
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    val = card.read(R_AX_SEC_ENG_CTRL)?;
    val |= (B_AX_CLK_EN_CGCMP | B_AX_CLK_EN_WAPI) | B_AX_CLK_EN_WEP_TKIP;
    val |= B_AX_SEC_TX_ENC | B_AX_SEC_RX_DEC;
    val |= B_AX_MC_DEC | B_AX_BC_DEC;
    if chip.chip_id == RTL8852C {
        val |= B_AX_UC_MGNT_DEC;
    }
    if chip.chip_id == RTL8852A
        || chip.chip_id == RTL8852B
        || chip.chip_id == RTL8851B
        || (chip.chip_id == RTL8852C && card.hci.kind == RTW89_HCI_TYPE_USB)
    {
        val &= !B_AX_TX_PARTIAL_MODE;
    }
    card.write(R_AX_SEC_ENG_CTRL, val)?;
    val = card.read(R_AX_SEC_MPDU_PROC)?;
    val |= B_AX_APPEND_ICV | B_AX_APPEND_MIC;
    card.write(R_AX_SEC_MPDU_PROC, val)?;
    if chip.chip_id == RTL8852C {
        card.set(R_AX_SEC_DEBUG1, B_AX_TX_TIMEOUT_SEL_MASK, AX_TX_TO_VAL)?;
    }
    Ok(0)
}

/// `sta_sch_init_ax`
pub(crate) fn sta_sch_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut p_val: u32 = 0;
    let mut val: u8 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    val = card.read8(R_AX_SS_CTRL)?;
    val |= 1;
    card.write8(R_AX_SS_CTRL, val)?;
    ret = card.poll(1, TRXCFG_WAIT_CNT, |card| {
        p_val = card.read(R_AX_SS_CTRL)?;
        Ok((p_val & B_AX_SS_INIT_DONE_1) != 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_AX_SS_CTRL, B_AX_SS_WARM_INIT_FLG)?;
    card.off(R_AX_SS_CTRL, B_AX_SS_NONEMPTY_SS2FINFO_EN)?;
    patch_ss2f_path(card)?;
    Ok(0)
}

/// `rtw89_bbrpt_imr_enable`
pub(crate) fn bbrpt_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.on(
        imr.bbrpt_com_err_imr_reg,
        B_AX_BBRPT_COM_NULL_PLPKTID_ERR_INT_EN,
    )?;
    card.off(imr.bbrpt_chinfo_err_imr_reg, B_AX_BBRPT_CHINFO_IMR_CLR)?;
    card.on(imr.bbrpt_chinfo_err_imr_reg, imr.bbrpt_err_imr_set)?;
    card.on(imr.bbrpt_dfs_err_imr_reg, B_AX_BBRPT_DFS_TO_ERR_INT_EN)?;
    card.on(R_AX_LA_ERRFLAG, B_AX_LA_IMR_DATA_LOSS_ERR)?;
    Ok(())
}

/// `rtw89_cdma_imr_enable`
pub(crate) fn cdma_imr_enable<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let imr = card.chip.imr_info;
    let chip_id: u32 = card.chip.chip_id;
    let mut reg: u32 = 0;
    reg = imr.cdma_imr_0_reg;
    card.off(reg, imr.cdma_imr_0_clr)?;
    card.on(reg, imr.cdma_imr_0_set)?;
    if chip_id == RTL8852C {
        reg = imr.cdma_imr_1_reg;
        card.off(reg, imr.cdma_imr_1_clr)?;
        card.on(reg, imr.cdma_imr_1_set)?;
    }
    Ok(())
}

/// `rtw89_cpuio_imr_enable`
pub(crate) fn cpuio_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.off(R_AX_CPUIO_ERR_IMR, B_AX_CPUIO_IMR_CLR)?;
    card.on(R_AX_CPUIO_ERR_IMR, B_AX_CPUIO_IMR_SET)?;
    Ok(())
}

/// `rtw89_dispatcher_imr_enable`
pub(crate) fn dispatcher_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.off(R_AX_HOST_DISPATCHER_ERR_IMR, imr.host_disp_imr_clr)?;
    card.on(R_AX_HOST_DISPATCHER_ERR_IMR, imr.host_disp_imr_set)?;
    card.off(R_AX_CPU_DISPATCHER_ERR_IMR, imr.cpu_disp_imr_clr)?;
    card.on(R_AX_CPU_DISPATCHER_ERR_IMR, imr.cpu_disp_imr_set)?;
    card.off(R_AX_OTHER_DISPATCHER_ERR_IMR, imr.other_disp_imr_clr)?;
    card.on(R_AX_OTHER_DISPATCHER_ERR_IMR, imr.other_disp_imr_set)?;
    Ok(())
}

/// `rtw89_mpdu_trx_imr_enable`
pub(crate) fn mpdu_trx_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip_id: u32 = card.chip.chip_id;
    let imr = card.chip.imr_info;
    card.off(
        R_AX_MPDU_TX_ERR_IMR,
        (((B_AX_TX_GET_ERRPKTID_INT_EN | B_AX_TX_NXT_ERRPKTID_INT_EN)
            | B_AX_TX_MPDU_SIZE_ZERO_INT_EN)
            | B_AX_TX_OFFSET_ERR_INT_EN)
            | B_AX_TX_HDR3_SIZE_ERR_INT_EN,
    )?;
    if chip_id == RTL8852C {
        card.off(
            R_AX_MPDU_TX_ERR_IMR,
            ((B_AX_TX_ETH_TYPE_ERR_EN | B_AX_TX_LLC_PRE_ERR_EN) | B_AX_TX_NW_TYPE_ERR_EN)
                | B_AX_TX_KSRCH_ERR_EN,
        )?;
    }
    card.on(R_AX_MPDU_TX_ERR_IMR, imr.mpdu_tx_imr_set)?;
    card.off(
        R_AX_MPDU_RX_ERR_IMR,
        (B_AX_GETPKTID_ERR_INT_EN | B_AX_MHDRLEN_ERR_INT_EN) | B_AX_RPT_ERR_INT_EN,
    )?;
    card.on(R_AX_MPDU_RX_ERR_IMR, imr.mpdu_rx_imr_set)?;
    Ok(())
}

/// `rtw89_phy_intf_imr_enable`
pub(crate) fn phy_intf_imr_enable<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let imr = card.chip.imr_info;
    let mut reg: u32 = 0;
    reg = imr.phy_intf_imr_reg;
    card.off(reg, imr.phy_intf_imr_clr)?;
    card.on(reg, imr.phy_intf_imr_set)?;
    Ok(())
}

/// `rtw89_pktin_imr_enable`
pub(crate) fn pktin_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.on(R_AX_PKTIN_ERR_IMR, B_AX_PKTIN_GETPKTID_ERR_INT_EN)?;
    Ok(())
}

/// `rtw89_ple_imr_enable`
pub(crate) fn ple_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.off(R_AX_PLE_ERR_IMR, imr.ple_imr_clr)?;
    card.on(R_AX_PLE_ERR_IMR, imr.ple_imr_set)?;
    Ok(())
}

/// `rtw89_ptcl_imr_enable`
pub(crate) fn ptcl_imr_enable<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let imr = card.chip.imr_info;
    let mut reg: u32 = 0;
    reg = R_AX_PTCL_IMR0;
    card.off(reg, imr.ptcl_imr_clr)?;
    card.on(reg, imr.ptcl_imr_set)?;
    Ok(())
}

/// `rtw89_rmac_imr_enable`
pub(crate) fn rmac_imr_enable<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let imr = card.chip.imr_info;
    let mut reg: u32 = 0;
    reg = imr.rmac_imr_reg;
    card.off(reg, imr.rmac_imr_clr)?;
    card.on(reg, imr.rmac_imr_set)?;
    Ok(())
}

/// `rtw89_scheduler_imr_enable`
pub(crate) fn scheduler_imr_enable<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let mut reg: u32 = 0;
    reg = R_AX_SCHEDULE_ERR_IMR;
    card.off(
        reg,
        B_AX_SORT_NON_IDLE_ERR_INT_EN | B_AX_FSM_TIMEOUT_ERR_INT_EN,
    )?;
    card.on(reg, B_AX_FSM_TIMEOUT_ERR_INT_EN)?;
    Ok(())
}

/// `rtw89_sta_sch_imr_enable`
pub(crate) fn sta_sch_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.off(
        R_AX_STA_SCHEDULER_ERR_IMR,
        (B_AX_SEARCH_HANG_TIMEOUT_INT_EN | B_AX_RPT_HANG_TIMEOUT_INT_EN)
            | B_AX_PLE_B_PKTID_ERR_INT_EN,
    )?;
    card.on(R_AX_STA_SCHEDULER_ERR_IMR, imr.sta_sch_imr_set)?;
    Ok(())
}

/// `rtw89_tmac_imr_enable`
pub(crate) fn tmac_imr_enable<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let imr = card.chip.imr_info;
    let mut reg: u32 = 0;
    reg = imr.tmac_imr_reg;
    card.off(reg, imr.tmac_imr_clr)?;
    card.on(reg, imr.tmac_imr_set)?;
    Ok(())
}

/// `rtw89_txpktctl_imr_enable`
pub(crate) fn txpktctl_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.off(imr.txpktctl_imr_b0_reg, imr.txpktctl_imr_b0_clr)?;
    card.on(imr.txpktctl_imr_b0_reg, imr.txpktctl_imr_b0_set)?;
    card.off(imr.txpktctl_imr_b1_reg, imr.txpktctl_imr_b1_clr)?;
    card.on(imr.txpktctl_imr_b1_reg, imr.txpktctl_imr_b1_set)?;
    Ok(())
}

/// `rtw89_wde_imr_enable`
pub(crate) fn wde_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.off(R_AX_WDE_ERR_IMR, imr.wde_imr_clr)?;
    card.on(R_AX_WDE_ERR_IMR, imr.wde_imr_set)?;
    Ok(())
}

/// `rtw89_wdrls_imr_enable`
pub(crate) fn wdrls_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.off(R_AX_WDRLS_ERR_IMR, B_AX_WDRLS_IMR_EN_CLR)?;
    card.on(R_AX_WDRLS_ERR_IMR, imr.wdrls_imr_set)?;
    Ok(())
}

/// `rtw89_wsec_imr_enable`
pub(crate) fn wsec_imr_enable<L: Link>(card: &mut Card<L>) -> Done<L> {
    let imr = card.chip.imr_info;
    card.on(imr.wsec_imr_reg, imr.wsec_imr_set)?;
    Ok(())
}

/// `rtw89_mac_port_cfg_rx_sync`
pub(crate) fn mac_port_cfg_rx_sync<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    if en {
        card.on(p.port_cfg, B_AX_TSF_UDT_EN)?;
    } else {
        card.off(p.port_cfg, B_AX_TSF_UDT_EN)?;
    }
    Ok(())
}

/// `rtw89_mac_port_cfg_tx_sw`
pub(crate) fn mac_port_cfg_tx_sw<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    let mac = card.chip.mac_def;
    let p = mac.port_base;
    if en {
        card.on(p.port_cfg, B_AX_BCNTX_EN)?;
    } else {
        card.off(p.port_cfg, B_AX_BCNTX_EN)?;
    }
    Ok(())
}

/// `rtw89_mac_mem_base_addrs`
pub(crate) fn mac_mem_base_addrs<L: Link>(card: &mut Card<L>, sel: u8) -> Done<L, u32> {
    let mac = card.chip.mac_def;
    if card.chip.chip_id == RTL8922D && sel == 6 {
        return Ok(SEC_CAM_BASE_ADDR_BE_8922D);
    }
    Ok(mac.mem_base_addrs[sel as usize])
}

/// `_patch_dis_resp_chk`
pub(crate) fn patch_dis_resp_chk<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L> {
    let mut reg: u32 = 0;
    let mut val32: u32 = 0;
    let mut b_rsp_chk_nav: u32 = 0;
    let mut b_rsp_chk_cca: u32 = 0;
    b_rsp_chk_nav = (B_AX_RSP_CHK_TXNAV | B_AX_RSP_CHK_INTRA_NAV) | B_AX_RSP_CHK_BASIC_NAV;
    b_rsp_chk_cca = ((((B_AX_RSP_CHK_SEC_CCA_80 | B_AX_RSP_CHK_SEC_CCA_40)
        | B_AX_RSP_CHK_SEC_CCA_20)
        | B_AX_RSP_CHK_BTCCA)
        | B_AX_RSP_CHK_EDCCA)
        | B_AX_RSP_CHK_CCA;
    match card.chip.chip_id {
        RTL8852A | RTL8852B => {
            reg = R_AX_RSP_CHK_SIG;
            val32 = card.read(reg)? & !b_rsp_chk_nav;
            card.write(reg, val32)?;
            reg = R_AX_TRXPTCL_RESP_0;
            val32 = card.read(reg)? & !b_rsp_chk_cca;
            card.write(reg, val32)?;
        }
        _ => {
            reg = R_AX_RSP_CHK_SIG;
            val32 = card.read(reg)? | b_rsp_chk_nav;
            card.write(reg, val32)?;
            reg = R_AX_TRXPTCL_RESP_0;
            val32 = card.read(reg)? | b_rsp_chk_cca;
            card.write(reg, val32)?;
        }
    }
    Ok(())
}

/// `rst_bacam`
pub(crate) fn rst_bacam<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    card.set(
        R_AX_RESPBA_CAM_CTRL,
        B_AX_BACAM_RST_MASK,
        S_AX_BACAM_RST_ALL,
    )?;
    ret = card.poll(1, 0x3e8, |card| {
        val32 = card.get(R_AX_RESPBA_CAM_CTRL, B_AX_BACAM_RST_MASK)?;
        Ok(val32 == 0)
    })?;
    Ok(())
}

/// `rtw89_mac_typ_fltr_opt_ax`
pub(crate) fn mac_typ_fltr_opt<L: Link>(
    card: &mut Card<L>,
    kind: u32,
    fwd_target: u32,
    mac_idx: u8,
) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    match fwd_target {
        RTW89_FWD_DONT_CARE => {
            val = RX_FLTR_FRAME_DROP;
        }
        RTW89_FWD_TO_HOST => {
            val = RX_FLTR_FRAME_TO_HOST;
        }
        RTW89_FWD_TO_WLAN_CPU => {
            val = RX_FLTR_FRAME_TO_WLCPU;
        }
        _ => {
            return Ok(-22);
        }
    }
    match kind {
        RTW89_MGNT => {
            reg = R_AX_MGNT_FLTR;
        }
        RTW89_CTRL => {
            reg = R_AX_CTRL_FLTR;
        }
        RTW89_DATA => {
            reg = R_AX_DATA_FLTR;
        }
        _ => {
            return Ok(-22);
        }
    }
    card.write(reg, val)?;
    Ok(0)
}

/// `is_qta_poh`
pub(crate) fn is_qta_poh<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    Ok(card.hci.kind == RTW89_HCI_TYPE_PCIE)
}

/// `preload_init_set_ax`
pub(crate) fn preload_init_set<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    mode: u32,
) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut max_preld_size: u32 = 0;
    let mut min_rsvd_size: u32 = 0;
    max_preld_size = (if mac_idx == 0 {
        PRELD_B0_ENT_NUM
    } else {
        PRELD_B1_ENT_NUM
    }) * PRELD_AMSDU_SIZE;
    reg = if mac_idx == 0 {
        R_AX_TXPKTCTL_B0_PRELD_CFG0
    } else {
        R_AX_TXPKTCTL_B1_PRELD_CFG0
    };
    card.set(reg, B_AX_B0_PRELD_USEMAXSZ_MASK, max_preld_size)?;
    card.on(reg, B_AX_B0_PRELD_FEN)?;
    min_rsvd_size = PRELD_AMSDU_SIZE;
    reg = if mac_idx == 0 {
        R_AX_TXPKTCTL_B0_PRELD_CFG1
    } else {
        R_AX_TXPKTCTL_B1_PRELD_CFG1
    };
    card.set(reg, B_AX_B0_PRELD_NXT_TXENDWIN_MASK, PRELD_NEXT_WND)?;
    card.set(reg, B_AX_B0_PRELD_NXT_RSVMINSZ_MASK, min_rsvd_size)?;
    Ok(0)
}

/// `_patch_ss2f_path`
pub(crate) fn patch_ss2f_path<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    if chip.chip_id == RTL8852A || phy::is_rtl885xb(card)? {
        return Ok(());
    }
    card.set(R_AX_SS2FINFO_PATH, B_AX_SS_DEST_QUEUE_MASK, SS2F_PATH_WLCPU)?;
    Ok(())
}

pub(crate) static MAC_GEN_AX: MacGenDef = MacGenDef {
    filter_model_addr: R_AX_FILTER_MODEL_ADDR,
    indir_access_addr: R_AX_INDIR_ACCESS_ENTRY,
    mem_base_addrs: &MAC_MEM_BASE_ADDRS,
    rx_fltr: R_AX_RX_FLTR_OPT,
    port_base: &PORT_BASE,
};

pub(crate) static MAC_MEM_BASE_ADDRS: [u32; 23] = [
    AXIDMA_BASE_ADDR,
    SHARED_BUF_BASE_ADDR,
    DMAC_TBL_BASE_ADDR,
    SHCUT_MACHDR_BASE_ADDR,
    STA_SCHED_BASE_ADDR,
    RXPLD_FLTR_CAM_BASE_ADDR,
    SECURITY_CAM_BASE_ADDR,
    WOW_CAM_BASE_ADDR,
    CMAC_TBL_BASE_ADDR,
    ADDR_CAM_BASE_ADDR,
    BA_CAM_BASE_ADDR,
    BCN_IE_CAM0_BASE_ADDR,
    BCN_IE_CAM1_BASE_ADDR,
    TXD_FIFO_0_BASE_ADDR,
    TXD_FIFO_1_BASE_ADDR,
    TXDATA_FIFO_0_BASE_ADDR,
    TXDATA_FIFO_1_BASE_ADDR,
    CPU_LOCAL_BASE_ADDR,
    BSSID_CAM_BASE_ADDR,
    TXD_FIFO_0_BASE_ADDR_V1,
    TXD_FIFO_1_BASE_ADDR_V1,
    0,
    0,
];

pub(crate) static MAC_SIZE: MacSizeSet = MacSizeSet {
    hfc_preccfg_pcie: HfcPrecCfg {
        ch011_prec: 2,
        h2c_prec: 0x28,
        wp_ch07_prec: 0,
        wp_ch811_prec: 0,
        ch011_full_cond: 1,
        h2c_full_cond: 0,
        wp_ch07_full_cond: 0,
        wp_ch811_full_cond: 0,
        ..HfcPrecCfg::NONE
    },
    hfc_prec_cfg_c0: HfcPrecCfg {
        ch011_prec: 2,
        h2c_prec: 0x20,
        wp_ch07_prec: 0,
        wp_ch811_prec: 0,
        ch011_full_cond: 0,
        h2c_full_cond: 0,
        wp_ch07_full_cond: 0,
        wp_ch811_full_cond: 0,
        ch011_full_page: 2,
        wp_ch07_full_page: 0,
        wp_ch811_full_page: 0,
    },
    hfc_prec_cfg_c2: HfcPrecCfg {
        ch011_prec: 0,
        h2c_prec: 0x100,
        wp_ch07_prec: 0,
        wp_ch811_prec: 0,
        ch011_full_cond: 0,
        h2c_full_cond: 0,
        wp_ch07_full_cond: 0,
        wp_ch811_full_cond: 0,
        ch011_full_page: 0,
        wp_ch07_full_page: 0,
        wp_ch811_full_page: 0,
    },
    hfc_prec_cfg_c3: HfcPrecCfg {
        ch011_prec: 0x12,
        h2c_prec: 0x20,
        wp_ch07_prec: 0x94,
        wp_ch811_prec: 0x94,
        ch011_full_cond: 1,
        h2c_full_cond: 1,
        wp_ch07_full_cond: 1,
        wp_ch811_full_cond: 1,
        ..HfcPrecCfg::NONE
    },
    hfc_prec_cfg_c5: HfcPrecCfg {
        ch011_prec: 0x12,
        h2c_prec: 0x20,
        wp_ch07_prec: 0x94,
        wp_ch811_prec: 0x94,
        ch011_full_cond: 1,
        h2c_full_cond: 1,
        wp_ch07_full_cond: 0,
        wp_ch811_full_cond: 1,
        ..HfcPrecCfg::NONE
    },
    hfc_prec_cfg_c6: HfcPrecCfg {
        ch011_prec: 8,
        h2c_prec: 0x20,
        wp_ch07_prec: 0x94,
        wp_ch811_prec: 0x94,
        ch011_full_cond: 1,
        h2c_full_cond: 1,
        wp_ch07_full_cond: 0,
        wp_ch811_full_cond: 1,
        ..HfcPrecCfg::NONE
    },
    wde_size0: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0xfff,
        unlnk_pge_num: 1,
        ..DleSize::NONE
    },
    wde_size0_v1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0xd00,
        unlnk_pge_num: 0,
        srt_ofst: 0,
    },
    wde_size1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x300,
        unlnk_pge_num: 0,
        ..DleSize::NONE
    },
    wde_size3_v1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0,
        unlnk_pge_num: 0xd00,
        srt_ofst: 0,
    },
    wde_size4: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0,
        unlnk_pge_num: 0x1000,
        ..DleSize::NONE
    },
    wde_size4_v1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x37c,
        unlnk_pge_num: 4,
        srt_ofst: 0,
    },
    wde_size5_v1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x360,
        unlnk_pge_num: 0x20,
        srt_ofst: 0,
    },
    wde_size6: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x200,
        unlnk_pge_num: 0,
        ..DleSize::NONE
    },
    wde_size7: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x1fe,
        unlnk_pge_num: 2,
        ..DleSize::NONE
    },
    wde_size7_v1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x1fc,
        unlnk_pge_num: 4,
        ..DleSize::NONE
    },
    wde_size8_v1: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x27a,
        unlnk_pge_num: 6,
        ..DleSize::NONE
    },
    wde_size9: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0,
        unlnk_pge_num: 0x400,
        ..DleSize::NONE
    },
    wde_size17: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x162,
        unlnk_pge_num: 0x1e,
        ..DleSize::NONE
    },
    wde_size18: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0,
        unlnk_pge_num: 0x800,
        ..DleSize::NONE
    },
    wde_size19: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0xd00,
        unlnk_pge_num: 0,
        ..DleSize::NONE
    },
    wde_size23: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x3fe,
        unlnk_pge_num: 2,
        ..DleSize::NONE
    },
    wde_size30: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0xdc,
        unlnk_pge_num: 0x24,
        ..DleSize::NONE
    },
    wde_size31: DleSize {
        pge_size: 0x40,
        lnk_pge_num: 0x180,
        unlnk_pge_num: 0,
        ..DleSize::NONE
    },
    ple_size0: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x5f0,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size0_v1: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0xa80,
        unlnk_pge_num: 0xf0,
        srt_ofst: 0x34000,
    },
    ple_size1: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0xc70,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size3_v1: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0xb70,
        unlnk_pge_num: 0,
        srt_ofst: 0x34000,
    },
    ple_size4: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x40,
        unlnk_pge_num: 0x5c0,
        ..DleSize::NONE
    },
    ple_size4_v1: DleSize {
        pge_size: 0x100,
        lnk_pge_num: 0x7ab,
        unlnk_pge_num: 0x6d,
        srt_ofst: 0xe000,
    },
    ple_size6: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x1f0,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size6_v1: DleSize {
        pge_size: 0x100,
        lnk_pge_num: 0x80b,
        unlnk_pge_num: 0x6d,
        srt_ofst: 0x8000,
    },
    ple_size7_v1: DleSize {
        pge_size: 0x100,
        lnk_pge_num: 0x7eb,
        unlnk_pge_num: 0x6d,
        srt_ofst: 0xa000,
    },
    ple_size8: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x40,
        unlnk_pge_num: 0x3c0,
        ..DleSize::NONE
    },
    ple_size9: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x8f0,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size17: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0xd28,
        unlnk_pge_num: 0x18,
        ..DleSize::NONE
    },
    ple_size18: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x9f0,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size19: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x770,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size27: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x574,
        unlnk_pge_num: 0xc,
        ..DleSize::NONE
    },
    ple_size31: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0x570,
        unlnk_pge_num: 0x10,
        ..DleSize::NONE
    },
    ple_size34: DleSize {
        pge_size: 0x80,
        lnk_pge_num: 0xd2e,
        unlnk_pge_num: 0x12,
        ..DleSize::NONE
    },
    wde_qt0: WdeQuota {
        hif: 0xed0,
        wcpu: 0xc4,
        pkt_in: 0,
        cpu_io: 0x6b,
    },
    wde_qt0_v1: WdeQuota {
        hif: 0xce6,
        wcpu: 6,
        pkt_in: 0,
        cpu_io: 0x14,
    },
    wde_qt1: WdeQuota {
        hif: 0x200,
        wcpu: 0xc4,
        pkt_in: 0,
        cpu_io: 0x3c,
    },
    wde_qt4: WdeQuota {
        hif: 0,
        wcpu: 0,
        pkt_in: 0,
        cpu_io: 0,
    },
    wde_qt4_v1: WdeQuota {
        hif: 0x36c,
        wcpu: 6,
        pkt_in: 0,
        cpu_io: 0xa,
    },
    wde_qt5_v1: WdeQuota {
        hif: 0x346,
        wcpu: 6,
        pkt_in: 0,
        cpu_io: 0x14,
    },
    wde_qt6: WdeQuota {
        hif: 0x1c0,
        wcpu: 0x30,
        pkt_in: 0,
        cpu_io: 0x10,
    },
    wde_qt7: WdeQuota {
        hif: 0x1be,
        wcpu: 0x30,
        pkt_in: 0,
        cpu_io: 0x10,
    },
    wde_qt7_v1: WdeQuota {
        hif: 0x1ec,
        wcpu: 6,
        pkt_in: 0,
        cpu_io: 0xa,
    },
    wde_qt8_v1: WdeQuota {
        hif: 0x260,
        wcpu: 6,
        pkt_in: 0,
        cpu_io: 0x14,
    },
    wde_qt16: WdeQuota {
        hif: 0x158,
        wcpu: 2,
        pkt_in: 0,
        cpu_io: 8,
    },
    wde_qt17: WdeQuota {
        hif: 0,
        wcpu: 0,
        pkt_in: 0,
        cpu_io: 0,
    },
    wde_qt18: WdeQuota {
        hif: 0xc9c,
        wcpu: 0x3c,
        pkt_in: 0,
        cpu_io: 0x28,
    },
    wde_qt23: WdeQuota {
        hif: 0x3be,
        wcpu: 0x30,
        pkt_in: 0,
        cpu_io: 0x10,
    },
    wde_qt30: WdeQuota {
        hif: 0xd2,
        wcpu: 2,
        pkt_in: 0,
        cpu_io: 8,
    },
    wde_qt31: WdeQuota {
        hif: 0x152,
        wcpu: 6,
        pkt_in: 0,
        cpu_io: 0x28,
    },
    ple_qt0: PleQuota {
        cma0_tx: 0x140,
        cma1_tx: 0x140,
        c2h: 0x20,
        h2c: 0x10,
        wcpu: 0xd,
        mpdu_proc: 0xd,
        cma0_dma: 0x124,
        cma1_dma: 0x124,
        bb_rpt: 0x40,
        wd_rel: 0x12,
        cpu_io: 1,
        tx_rpt: 4,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt1: PleQuota {
        cma0_tx: 0x140,
        cma1_tx: 0x140,
        c2h: 0x20,
        h2c: 0x10,
        wcpu: 0x524,
        mpdu_proc: 0x524,
        cma0_dma: 0x63b,
        cma1_dma: 0x63b,
        bb_rpt: 0x557,
        wd_rel: 0x529,
        cpu_io: 1,
        tx_rpt: 0x51b,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt4: PleQuota {
        cma0_tx: 0x108,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0x1a,
        mpdu_proc: 0xd,
        cma0_dma: 0x164,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0x28,
        cpu_io: 8,
        ..PleQuota::NONE
    },
    ple_qt5: PleQuota {
        cma0_tx: 0x108,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x14,
        wcpu: 0x40,
        mpdu_proc: 0xd,
        cma0_dma: 0x44d,
        cma1_dma: 0,
        bb_rpt: 0x40,
        wd_rel: 0x80,
        cpu_io: 0x78,
        ..PleQuota::NONE
    },
    ple_qt6_v1: PleQuota {
        cma0_tx: 0x70e,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 7,
        mpdu_proc: 0xe,
        cma0_dma: 0x39,
        cma1_dma: 0,
        bb_rpt: 0xc,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 4,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt7_v1: PleQuota {
        cma0_tx: 0x70e,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 0x14,
        mpdu_proc: 0x1b,
        cma0_dma: 0x46,
        cma1_dma: 0,
        bb_rpt: 0x19,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 0x11,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt8_v1: PleQuota {
        cma0_tx: 0x666,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 7,
        mpdu_proc: 0xe,
        cma0_dma: 0x63,
        cma1_dma: 0x63,
        bb_rpt: 0x18,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 4,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt9: PleQuota {
        cma0_tx: 0,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x100,
        wcpu: 0,
        mpdu_proc: 0,
        cma0_dma: 0,
        cma1_dma: 0,
        bb_rpt: 0,
        wd_rel: 0,
        cpu_io: 1,
        tx_rpt: 0,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt9_v1: PleQuota {
        cma0_tx: 0x666,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 0x23,
        mpdu_proc: 0x2a,
        cma0_dma: 0x7f,
        cma1_dma: 0x7f,
        bb_rpt: 0x34,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 0x20,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt12_v1: PleQuota {
        cma0_tx: 0x1cf,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 7,
        mpdu_proc: 0xe,
        cma0_dma: 0x39,
        cma1_dma: 0,
        bb_rpt: 0xc,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 4,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt13: PleQuota {
        cma0_tx: 0,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x30,
        wcpu: 0,
        mpdu_proc: 0,
        cma0_dma: 0,
        cma1_dma: 0,
        bb_rpt: 0,
        wd_rel: 0,
        cpu_io: 0,
        ..PleQuota::NONE
    },
    ple_qt13_v1: PleQuota {
        cma0_tx: 0x1cf,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 0x5b3,
        mpdu_proc: 0x5ba,
        cma0_dma: 0x5e5,
        cma1_dma: 0,
        bb_rpt: 0x5b8,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 0x5b0,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt14_v1: PleQuota {
        cma0_tx: 0x3ab,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 7,
        mpdu_proc: 0xe,
        cma0_dma: 0x39,
        cma1_dma: 0x39,
        bb_rpt: 0x18,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 4,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt15_v1: PleQuota {
        cma0_tx: 0x3ab,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x18,
        wcpu: 0x372,
        mpdu_proc: 0x379,
        cma0_dma: 0x3a4,
        cma1_dma: 0x3a4,
        bb_rpt: 0x383,
        wd_rel: 9,
        cpu_io: 1,
        tx_rpt: 0x36f,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt18: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0x11,
        mpdu_proc: 0xd,
        cma0_dma: 0x59,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0xe,
        cpu_io: 8,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt25: PleQuota {
        cma0_tx: 0x600,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x30,
        wcpu: 0xd,
        mpdu_proc: 0xd,
        cma0_dma: 0x168,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0x28,
        cpu_io: 8,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt26: PleQuota {
        cma0_tx: 0xa5e,
        cma1_tx: 0,
        c2h: 0x46e,
        h2c: 0x30,
        wcpu: 0x40,
        mpdu_proc: 0xd,
        cma0_dma: 0x5c6,
        cma1_dma: 0,
        bb_rpt: 0x40,
        wd_rel: 0x80,
        cpu_io: 0x78,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt27: PleQuota {
        cma0_tx: 0x410,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x30,
        wcpu: 0xd,
        mpdu_proc: 0xd,
        cma0_dma: 0xb2,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0xe,
        cpu_io: 8,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt28: PleQuota {
        cma0_tx: 0x410,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x30,
        wcpu: 0x2b,
        mpdu_proc: 0xd,
        cma0_dma: 0xd0,
        cma1_dma: 0,
        bb_rpt: 0x3e,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt42: PleQuota {
        cma0_tx: 0x42c,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x30,
        wcpu: 4,
        mpdu_proc: 0xd,
        cma0_dma: 0xb2,
        cma1_dma: 0,
        bb_rpt: 0x10,
        wd_rel: 1,
        cpu_io: 8,
        tx_rpt: 0x10,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt43: PleQuota {
        cma0_tx: 0xbfc,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x30,
        wcpu: 4,
        mpdu_proc: 0xd,
        cma0_dma: 0xb2,
        cma1_dma: 0,
        bb_rpt: 0x10,
        wd_rel: 1,
        cpu_io: 8,
        tx_rpt: 0x10,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt44: PleQuota {
        cma0_tx: 0,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x100,
        wcpu: 0,
        mpdu_proc: 0,
        cma0_dma: 0,
        cma1_dma: 0,
        bb_rpt: 0,
        wd_rel: 0,
        cpu_io: 0,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt45: PleQuota {
        cma0_tx: 0,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x100,
        wcpu: 0,
        mpdu_proc: 0,
        cma0_dma: 0,
        cma1_dma: 0,
        bb_rpt: 0,
        wd_rel: 0,
        cpu_io: 0,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt46: PleQuota {
        cma0_tx: 0x20d,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0xd,
        mpdu_proc: 0xd,
        cma0_dma: 0xb2,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0x3e,
        cpu_io: 8,
        tx_rpt: 0x10,
        ..PleQuota::NONE
    },
    ple_qt47: PleQuota {
        cma0_tx: 0x20d,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x14,
        wcpu: 0x40a,
        mpdu_proc: 0xd,
        cma0_dma: 0x4af,
        cma1_dma: 0,
        bb_rpt: 0x41d,
        wd_rel: 0x3e,
        cpu_io: 0xa0,
        tx_rpt: 0x40d,
        ..PleQuota::NONE
    },
    ple_qt57: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0xd,
        mpdu_proc: 0xd,
        cma0_dma: 0xb2,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0xe,
        cpu_io: 8,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt58: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0x9d,
        mpdu_proc: 0xd,
        cma0_dma: 0xe5,
        cma1_dma: 0,
        bb_rpt: 0xac,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt59: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x14,
        wcpu: 0x744,
        mpdu_proc: 0xd,
        cma0_dma: 0x7e9,
        cma1_dma: 0,
        bb_rpt: 0x757,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt61: PleQuota {
        cma0_tx: 0x35a,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x30,
        wcpu: 4,
        mpdu_proc: 0xd,
        cma0_dma: 0x172,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0xe,
        cpu_io: 8,
        tx_rpt: 0,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt62: PleQuota {
        cma0_tx: 0x35a,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x30,
        wcpu: 0x25,
        mpdu_proc: 0xd,
        cma0_dma: 0x193,
        cma1_dma: 0,
        bb_rpt: 0x41,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt78: PleQuota {
        cma0_tx: 0x618,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x30,
        wcpu: 0xd,
        mpdu_proc: 0xd,
        cma0_dma: 0x186,
        cma1_dma: 0,
        bb_rpt: 0x20,
        wd_rel: 0x26,
        cpu_io: 8,
        tx_rpt: 0x10,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt79: PleQuota {
        cma0_tx: 0x618,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x30,
        wcpu: 0x4e5,
        mpdu_proc: 0xd,
        cma0_dma: 0x65e,
        cma1_dma: 0,
        bb_rpt: 0x4f8,
        wd_rel: 0x26,
        cpu_io: 0x78,
        tx_rpt: 0x4e8,
        h2d: 0,
        ..PleQuota::NONE
    },
    ple_qt_52a_wow: PleQuota {
        cma0_tx: 0x108,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x14,
        wcpu: 0x40,
        mpdu_proc: 0xd,
        cma0_dma: 0x3ed,
        cma1_dma: 0,
        bb_rpt: 0x40,
        wd_rel: 0x80,
        cpu_io: 0x78,
        ..PleQuota::NONE
    },
    ple_qt_52b_wow: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0x9d,
        mpdu_proc: 0xd,
        cma0_dma: 0x85,
        cma1_dma: 0,
        bb_rpt: 0xac,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt_52bt_wow: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x20,
        h2c: 0x14,
        wcpu: 0x744,
        mpdu_proc: 0xd,
        cma0_dma: 0x789,
        cma1_dma: 0,
        bb_rpt: 0x757,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_qt_51b_wow: PleQuota {
        cma0_tx: 0x93,
        cma1_tx: 0,
        c2h: 0x10,
        h2c: 0x14,
        wcpu: 0x9d,
        mpdu_proc: 0xd,
        cma0_dma: 0x85,
        cma1_dma: 0,
        bb_rpt: 0xac,
        wd_rel: 0xe,
        cpu_io: 0x18,
        tx_rpt: 0,
        ..PleQuota::NONE
    },
    ple_rsvd_qt0: RsvdQuota {
        mpdu_info_tbl: 2,
        b0_csi: 0x6b,
        b1_csi: 0x6b,
        b0_lmr: 6,
        b1_lmr: 6,
        b0_ftm: 6,
        b1_ftm: 6,
    },
    ple_rsvd_qt1: RsvdQuota {
        mpdu_info_tbl: 0,
        b0_csi: 0,
        b1_csi: 0,
        b0_lmr: 0,
        b1_lmr: 0,
        b0_ftm: 0,
        b1_ftm: 0,
    },
    ple_rsvd_qt2: RsvdQuota {
        mpdu_info_tbl: 1,
        b0_csi: 0x38,
        b1_csi: 0x1c,
        b0_lmr: 6,
        b1_lmr: 6,
        b0_ftm: 6,
        b1_ftm: 6,
    },
    rsvd0_size0: DleRsvdSize { size: 0 },
    rsvd0_size3: DleRsvdSize { size: 0 },
    rsvd0_size5: DleRsvdSize { size: 0 },
    rsvd0_size6: DleRsvdSize { size: 0 },
    rsvd1_size0: DleRsvdSize { size: 0x800 },
};

pub(crate) static PORT_BASE: PortReg = PortReg {
    port_cfg: R_AX_PORT_CFG_P0,
    tbtt_prohib: R_AX_TBTT_PROHIB_P0,
    bcn_area: R_AX_BCN_AREA_P0,
    bcn_early: R_AX_BCNERLYINT_CFG_P0,
    tbtt_early: R_AX_TBTTERLYINT_CFG_P0,
    tbtt_agg: R_AX_TBTT_AGG_P0,
    bcn_space: R_AX_BCN_SPACE_CFG_P0,
    dtim_ctrl: R_AX_DTIM_CTRL_P0,
    bcn_cnt_tmr: R_AX_BCN_CNT_TMR_P0,
    md_tsft: R_AX_MD_TSFT_STMP_CTL,
    bss_color: R_AX_PTCL_BSS_COLOR_0,
    mbssid: R_AX_MBSSID_CTRL,
    mbssid_drop: R_AX_MBSSID_DROP_0,
    bcn_psr_rpt: R_AX_BCN_PSR_RPT_P0,
    hiq_win: [
        R_AX_P0MB_HGQ_WINDOW_CFG_0,
        R_AX_PORT_HGQ_WINDOW_CFG,
        R_AX_PORT_HGQ_WINDOW_CFG + 1,
        R_AX_PORT_HGQ_WINDOW_CFG + 2,
        R_AX_PORT_HGQ_WINDOW_CFG + 3,
    ],
};
