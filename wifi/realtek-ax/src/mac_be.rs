// Made from `mac.h`, `mac.c`, `mac_be.c`, `efuse_be.c`
// of Linux `rtw89` by a small program that turns that C into Rust, a function at a time: the order of the registers, the waits and the sums are those of the guide, and each function says
// which one it was. It is not meant to be edited by hand.

// It keeps the shape of the C, also where Rust would say it in another way.
#![allow(unused, unreachable_code, clippy::all)]

use crate::card::{Card, Done};
use crate::link::Link;
use crate::names::*;
use crate::parts::*;
use crate::phy_be;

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

/// `rtw89_mac_reset_pwr_state_be`
pub(crate) fn mac_reset_pwr_state<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    val32 = card.read(R_BE_SYSON_FSM_MON)?;
    val32 &= WLAN_FSM_MASK;
    val32 |= WLAN_FSM_SET;
    card.write(R_BE_SYSON_FSM_MON, val32)?;
    ret = card.poll(0x3e8, 0x1e8480, |card| {
        val32 = card.get(R_BE_SYSON_FSM_MON, WLAN_FSM_STATE_MASK)?;
        Ok(val32 == WLAN_FSM_IDLE)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    val32 = card.get(R_BE_IC_PWR_STATE, B_BE_WLMAC_PWR_STE_MASK)?;
    if val32 == MAC_AX_MAC_OFF {
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(
                R_BE_HCI_OPT_CTRL,
                B_BE_HAXIDMA_IO_ST | B_BE_HAXIDMA_BACKUP_RESTORE_ST,
            )?;
            Ok(val32 == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_ST)?;
            Ok(val32 == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.off(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
        card.off(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS)?;
    } else if val32 == MAC_AX_MAC_ON {
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(
                R_BE_HCI_OPT_CTRL,
                B_BE_HAXIDMA_IO_ST | B_BE_HAXIDMA_BACKUP_RESTORE_ST,
            )?;
            Ok(val32 == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_ST)?;
            Ok(val32 == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.on(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
        card.on(R_BE_SYS_PW_CTRL, B_BE_APFM_OFFMAC)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(R_BE_SYS_PW_CTRL, B_BE_APFM_OFFMAC)?;
            Ok(val32 == MAC_AX_MAC_OFF)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.off(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
        card.off(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS)?;
    } else if val32 == MAC_AX_MAC_LPS {
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HAXIDMA_IO_EN)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(
                R_BE_HCI_OPT_CTRL,
                B_BE_HAXIDMA_IO_ST | B_BE_HAXIDMA_BACKUP_RESTORE_ST,
            )?;
            Ok(val32 == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.off(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_EN)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(R_BE_HCI_OPT_CTRL, B_BE_HCI_WLAN_IO_ST)?;
            Ok(val32 == 0)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.on(R_BE_WLLPS_CTRL, B_BE_FORCE_LEAVE_LPS)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(R_BE_IC_PWR_STATE, B_BE_WLMAC_PWR_STE_MASK)?;
            Ok(val32 == MAC_AX_MAC_ON)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.on(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
        card.on(R_BE_SYS_PW_CTRL, B_BE_APFM_OFFMAC)?;
        ret = card.poll(0x3e8, 0x1e8480, |card| {
            val32 = card.get(R_BE_SYS_PW_CTRL, B_BE_APFM_OFFMAC)?;
            Ok(val32 == MAC_AX_MAC_OFF)
        })?;
        if ret != 0 {
            return Ok(ret);
        }
        card.off(R_BE_WLLPS_CTRL, B_BE_FORCE_LEAVE_LPS)?;
        card.off(R_BE_SYS_PW_CTRL, B_BE_EN_WLON)?;
        card.off(R_BE_SYS_PW_CTRL, B_BE_APFM_SWLPS)?;
    }
    Ok(0)
}

/// `rtw89_mac_hci_func_en_be`
pub(crate) fn mac_hci_func_en<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.on(R_BE_HCI_FUNC_EN, B_BE_HCI_TXDMA_EN | B_BE_HCI_RXDMA_EN)?;
    Ok(())
}

/// `rtw89_mac_dmac_func_pre_en_be`
pub(crate) fn mac_dmac_func_pre_en<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let mut mask: u32 = 0;
    let mut val: u32 = 0;
    val = card.read(R_BE_HAXI_INIT_CFG1)?;
    match card.hci.kind {
        RTW89_HCI_TYPE_PCIE => {
            val = (val & !B_BE_DMA_MODE_MASK) | 0;
        }
        RTW89_HCI_TYPE_USB => {
            val = (val & !B_BE_DMA_MODE_MASK) | 0x400;
            val = ((val & !B_BE_STOP_AXI_MST) | B_BE_TXDMA_EN) | B_BE_RXDMA_EN;
        }
        RTW89_HCI_TYPE_SDIO => {
            val = (val & !B_BE_DMA_MODE_MASK) | 0x600;
            val = ((val & !B_BE_STOP_AXI_MST) | B_BE_TXDMA_EN) | B_BE_RXDMA_EN;
        }
        _ => {
            return Ok(());
        }
    }
    card.write(R_BE_HAXI_INIT_CFG1, val)?;
    if chip.chip_id == RTL8922A {
        mask = B_BE_TX_STOP1_MASK;
    } else {
        mask = B_BE_TX_STOP1_MASK_V1;
    }
    card.off(R_BE_HAXI_DMA_STOP1, mask)?;
    card.on(R_BE_DMAC_TABLE_CTRL, B_BE_DMAC_ADDR_MODE)?;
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

/// `rtw89_mac_disable_cpu_be`
pub(crate) fn mac_disable_cpu<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val32: u32 = 0;
    card.is_awake = false;
    card.off(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN)?;
    card.on(R_BE_PLATFORM_ENABLE, B_BE_HOLD_AFTER_RESET)?;
    card.on(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN)?;
    val32 = card.read(R_BE_WCPU_FW_CTRL)?;
    val32 &= B_BE_RUN_ENV_MASK;
    card.write(R_BE_WCPU_FW_CTRL, val32)?;
    card.on(R_BE_DCPU_PLATFORM_ENABLE, B_BE_DCPU_PLATFORM_EN)?;
    card.write(R_BE_UDM0, 0)?;
    card.write(R_BE_HALT_C2H, 0)?;
    card.write(R_BE_UDM2, 0)?;
    Ok(())
}

/// `rtw89_mac_fwdl_enable_wcpu_be`
pub(crate) fn mac_fwdl_enable_wcpu<L: Link>(
    card: &mut Card<L>,
    boot_reason: u8,
    dlfw: bool,
    include_bb: bool,
) -> Done<L, i32> {
    set_cpu_en(card, include_bb)?;
    Ok(wcpu_on(card, boot_reason, dlfw)?)
}

/// `rtw89_mac_fwdl_preconfig_be`
pub(crate) fn mac_fwdl_preconfig<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.off(R_BE_FW_AUTO_CAL_DELAY, B_BE_WCPU_FW_DELAY_COUNT_VALID)?;
    card.set(R_BE_FW_AUTO_CAL_DELAY, B_BE_WCPU_FW_DELAY_COUNT_MASK, 0)?;
    Ok(())
}

/// `rtw89_fwdl_check_path_ready_be`
pub(crate) fn fwdl_check_path_ready<L: Link>(
    card: &mut Card<L>,
    h2c_or_fwdl: bool,
) -> Done<L, i32> {
    let check: u32 = if h2c_or_fwdl {
        B_BE_H2C_PATH_RDY
    } else {
        B_BE_DLFW_PATH_RDY
    };
    let mut val: u32 = 0;
    Ok(card.poll(1, 0xf4240, |card| {
        val = card.read(R_BE_WCPU_FW_CTRL)?;
        Ok((val & check) != 0)
    })?)
}

/// `fwdl_get_status_be`
pub(crate) fn fwdl_get_status<L: Link>(card: &mut Card<L>, kind: u32) -> Done<L, u8> {
    let mut check_pass: bool = false;
    let mut val32: u32 = 0;
    let mut st: u8 = 0;
    val32 = card.read(R_BE_WCPU_FW_CTRL)?;
    match kind {
        RTW89_FWDL_CHECK_WCPU_FWDL_DONE => {
            check_pass = (val32 & B_BE_WLANCPU_FWDL_EN) == 0;
        }
        RTW89_FWDL_CHECK_DCPU_FWDL_DONE => {
            check_pass = (val32 & B_BE_DATACPU_FWDL_EN) == 0;
        }
        RTW89_FWDL_CHECK_BB0_FWDL_DONE => {
            check_pass = (val32 & B_BE_BBMCU0_FWDL_EN) == 0;
        }
        RTW89_FWDL_CHECK_BB1_FWDL_DONE => {
            check_pass = (val32 & B_BE_BBMCU1_FWDL_EN) == 0;
        }
        _ => {}
    }
    if check_pass {
        return Ok(7);
    }
    st = ((val32 & B_BE_WCPU_FWDL_STATUS_MASK) >> 26) as u8;
    if st < 0xa {
        return Ok(FWDL_STATUS_MAP[st as usize]);
    }
    Ok(st)
}

/// `sys_init_be`
pub(crate) fn sys_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = dmac_func_en(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_share_func_en(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_pwr_en(card, 0, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_func_en(card, 0, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(chip_func_en(card)?)
}

/// `trx_init_be`
pub(crate) fn trx_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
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
    ret = dbcc_enable(card, true)?;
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
    card.off(R_BE_RSP_CHK_SIG, B_BE_RSP_STATIC_RTS_CHK_SERV_BW_EN)?;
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

/// `clr_aon_intr_be`
pub(crate) fn clr_aon_intr<L: Link>(card: &mut Card<L>) -> Done<L> {
    if card.hci.kind != RTW89_HCI_TYPE_PCIE {
        return Ok(());
    }
    card.off(R_BE_FWS0IMR, B_BE_FS_GPIOA_INT_EN)?;
    card.on(R_BE_FWS0ISR, B_BE_FS_GPIOA_INT)?;
    Ok(())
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

/// `rtw89_mac_cfg_ppdu_status_be`
pub(crate) fn mac_cfg_ppdu_status<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    enable: bool,
) -> Done<L, i32> {
    let reg: u32 = card.by_band(R_BE_PPDU_STAT, mac_idx);
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if !enable {
        card.off(reg, B_BE_PPDU_STAT_RPT_EN)?;
        return Ok(0);
    }
    card.set(R_BE_HW_PPDU_STATUS, B_BE_FWD_PPDU_STAT_MASK, 3)?;
    card.write(
        reg,
        (((B_BE_PPDU_STAT_RPT_EN | B_BE_APP_RX_CNT_RPT) | B_BE_APP_PLCP_HDR_RPT)
            | B_BE_PPDU_STAT_RPT_CRC32)
            | B_BE_PPDU_STAT_RPT_DMA,
    )?;
    Ok(0)
}

/// `rtw89_mac_cfg_phy_rpt_be`
pub(crate) fn mac_cfg_phy_rpt<L: Link>(card: &mut Card<L>, mac_idx: u8, enable: bool) -> Done<L> {
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    reg = card.by_band(R_BE_RCR, mac_idx);
    val = if enable {
        MAC_AX_PHY_RPT_SIZE_8
    } else {
        MAC_AX_PHY_RPT_SIZE_0
    };
    card.set(reg, B_BE_PHY_RPT_SZ_MASK, val)?;
    card.set(reg, B_BE_HDR_CNV_SZ_MASK, MAC_AX_HDR_CNV_SIZE_0)?;
    reg = card.by_band(R_BE_DRV_INFO_OPTION, mac_idx);
    card.set(reg, B_BE_DRV_INFO_PHYRPT_EN, u32::from(enable))?;
    Ok(())
}

/// `rtw89_mac_set_edcca_mode_be`
pub(crate) fn mac_set_edcca_mode<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    normal: bool,
) -> Done<L> {
    let mut resp_ack: u16 = 0;
    let mut resp_rts: u16 = 0;
    let mut resp_rts_punc: u16 = 0;
    let mut resp_normal: u16 = 0;
    let mut resp_normal_punc: u16 = 0;
    return Ok(());
    resp_ack = 0x9000;
    resp_rts = 0xff3f;
    resp_rts_punc = 0xf0c3;
    resp_normal = 0xbf3f;
    resp_normal_punc = 0xb0c3;
    if normal {
        write16_idx(card, R_BE_WMAC_ACK_BA_RESP_LEGACY, resp_ack, mac_idx)?;
        write16_idx(card, R_BE_WMAC_ACK_BA_RESP_HE, resp_ack, mac_idx)?;
        write16_idx(card, R_BE_WMAC_ACK_BA_RESP_EHT_LEG_PUNC, resp_ack, mac_idx)?;
        write16_idx(card, R_BE_WMAC_RX_RTS_RESP_LEGACY, resp_rts, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_RX_RTS_RESP_LEGACY_PUNC,
            resp_rts_punc,
            mac_idx,
        )?;
        write16_idx(card, R_BE_WMAC_RX_MURTS_RESP_LEGACY, resp_normal, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_RX_MURTS_RESP_LEGACY_PUNC,
            resp_normal_punc,
            mac_idx,
        )?;
        write16_idx(card, R_BE_WMAC_OTHERS_RESP_LEGACY, resp_normal, mac_idx)?;
        write16_idx(card, R_BE_WMAC_OTHERS_RESP_HE, resp_normal_punc, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_OTHERS_RESP_EHT_LEG_PUNC,
            resp_normal_punc,
            mac_idx,
        )?;
    } else {
        write16_idx(card, R_BE_WMAC_ACK_BA_RESP_LEGACY, resp_normal, mac_idx)?;
        write16_idx(card, R_BE_WMAC_ACK_BA_RESP_HE, resp_normal_punc, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_ACK_BA_RESP_EHT_LEG_PUNC,
            resp_normal_punc,
            mac_idx,
        )?;
        write16_idx(card, R_BE_WMAC_RX_RTS_RESP_LEGACY, resp_rts, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_RX_RTS_RESP_LEGACY_PUNC,
            resp_rts_punc,
            mac_idx,
        )?;
        write16_idx(card, R_BE_WMAC_RX_MURTS_RESP_LEGACY, resp_normal, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_RX_MURTS_RESP_LEGACY_PUNC,
            resp_normal_punc,
            mac_idx,
        )?;
        write16_idx(card, R_BE_WMAC_OTHERS_RESP_LEGACY, resp_normal, mac_idx)?;
        write16_idx(card, R_BE_WMAC_OTHERS_RESP_HE, resp_normal_punc, mac_idx)?;
        write16_idx(
            card,
            R_BE_WMAC_OTHERS_RESP_EHT_LEG_PUNC,
            resp_normal_punc,
            mac_idx,
        )?;
    }
    Ok(())
}

/// `rtw89_mac_cfg_gnt_v2`
pub(crate) fn mac_cfg_gnt_v2<L: Link>(card: &mut Card<L>, gnt_cfg: &MacAxCoexGnt) -> Done<L, i32> {
    let mut val: u32 = 0;
    if gnt_cfg.band[0].gnt_bt != 0 {
        val |= (B_BE_GNT_BT_BB0_VAL | B_BE_GNT_BT_RX_BB0_VAL) | B_BE_GNT_BT_TX_BB0_VAL;
    }
    if gnt_cfg.band[0].gnt_bt_sw_en != 0 {
        val |= (B_BE_GNT_BT_BB0_SWCTRL | B_BE_GNT_BT_RX_BB0_SWCTRL) | B_BE_GNT_BT_TX_BB0_SWCTRL;
    }
    if gnt_cfg.band[0].gnt_wl != 0 {
        val |= ((B_BE_GNT_WL_BB0_VAL | B_BE_GNT_WL_RX_VAL) | B_BE_GNT_WL_TX_VAL)
            | B_BE_GNT_WL_BB_PWR_VAL;
    }
    if gnt_cfg.band[0].gnt_wl_sw_en != 0 {
        val |= ((B_BE_GNT_WL_BB0_SWCTRL | B_BE_GNT_WL_RX_SWCTRL) | B_BE_GNT_WL_TX_SWCTRL)
            | B_BE_GNT_WL_BB_PWR_SWCTRL;
    }
    if gnt_cfg.band[1].gnt_bt != 0 {
        val |= (B_BE_GNT_BT_BB1_VAL | B_BE_GNT_BT_RX_BB1_VAL) | B_BE_GNT_BT_TX_BB1_VAL;
    }
    if gnt_cfg.band[1].gnt_bt_sw_en != 0 {
        val |= (B_BE_GNT_BT_BB1_SWCTRL | B_BE_GNT_BT_RX_BB1_SWCTRL) | B_BE_GNT_BT_TX_BB1_SWCTRL;
    }
    if gnt_cfg.band[1].gnt_wl != 0 {
        val |= ((B_BE_GNT_WL_BB1_VAL | B_BE_GNT_WL_RX_VAL) | B_BE_GNT_WL_TX_VAL)
            | B_BE_GNT_WL_BB_PWR_VAL;
    }
    if gnt_cfg.band[1].gnt_wl_sw_en != 0 {
        val |= ((B_BE_GNT_WL_BB1_SWCTRL | B_BE_GNT_WL_RX_SWCTRL) | B_BE_GNT_WL_TX_SWCTRL)
            | B_BE_GNT_WL_BB_PWR_SWCTRL;
    }
    if gnt_cfg.bt[0].wlan_act_en != 0 {
        val |= B_BE_WL_ACT_SWCTRL;
    }
    if gnt_cfg.bt[0].wlan_act != 0 {
        val |= B_BE_WL_ACT_VAL;
    }
    if gnt_cfg.bt[1].wlan_act_en != 0 {
        val |= B_BE_WL_ACT2_SWCTRL;
    }
    if gnt_cfg.bt[1].wlan_act != 0 {
        val |= B_BE_WL_ACT2_VAL;
    }
    card.write(R_BE_GNT_SW_CTRL, val)?;
    Ok(0)
}

/// `rtw89_mac_cfg_plt_be`
pub(crate) fn mac_cfg_plt<L: Link>(card: &mut Card<L>, plt: &MacAxPlt) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut val: u16 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, plt.band, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_BT_PLT, plt.band);
    val = (((((((((if (plt.tx as u32 & RTW89_MAC_AX_PLT_LTE_RX) != 0 {
        B_BE_TX_PLT_GNT_LTE_RX
    } else {
        0
    }) | (if (plt.tx as u32 & RTW89_MAC_AX_PLT_GNT_BT_TX) != 0 {
        B_BE_TX_PLT_GNT_BT_TX
    } else {
        0
    })) | (if (plt.tx as u32 & RTW89_MAC_AX_PLT_GNT_BT_RX) != 0 {
        B_BE_TX_PLT_GNT_BT_RX
    } else {
        0
    })) | (if (plt.tx as u32 & RTW89_MAC_AX_PLT_GNT_WL) != 0 {
        B_BE_TX_PLT_GNT_WL
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_LTE_RX) != 0 {
        B_BE_RX_PLT_GNT_LTE_RX
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_GNT_BT_TX) != 0 {
        B_BE_RX_PLT_GNT_BT_TX
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_GNT_BT_RX) != 0 {
        B_BE_RX_PLT_GNT_BT_RX
    } else {
        0
    })) | (if (plt.rx as u32 & RTW89_MAC_AX_PLT_GNT_WL) != 0 {
        B_BE_RX_PLT_GNT_WL
    } else {
        0
    })) | B_BE_PLT_EN) as u16;
    card.write16(reg, val)?;
    Ok(0)
}

/// `rtw89_mac_cfg_ctrl_path_v2`
pub(crate) fn mac_cfg_ctrl_path_v2<L: Link>(card: &mut Card<L>, wl: bool) -> Done<L, i32> {
    let chip = card.chip;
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
        gnt.bt[i as usize].wlan_act = 1;
        gnt.bt[i as usize].wlan_act_en = 0;
    }
    if chip.chip_id == RTL8922A {
        return Ok(mac_cfg_gnt_v2(card, &gnt)?);
    } else {
        return Ok(mac_cfg_gnt_v3(card, &gnt)?);
    }
    Ok(0)
}

/// `rtw89_mac_stop_sch_tx_v2`
pub(crate) fn mac_stop_sch_tx_v2<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: &mut u32,
    sel: u32,
) -> Done<L, i32> {
    let mut ret: i32 = 0;
    *tx_en = {
        let v141 = card.by_band(R_BE_CTN_DRV_TXEN, mac_idx);
        card.read(v141)?
    };
    match sel {
        RTW89_SCH_TX_SEL_ALL => {
            ret = set_hw_sch_tx_en_v2(card, mac_idx, 0, B_BE_CTN_TXEN_ALL_MASK)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_HIQ => {
            ret = set_hw_sch_tx_en_v2(card, mac_idx, 0, B_BE_CTN_TXEN_HGQ)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_MG0 => {
            ret = set_hw_sch_tx_en_v2(card, mac_idx, 0, B_BE_CTN_TXEN_MGQ)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        RTW89_SCH_TX_SEL_MACID => {
            ret = set_hw_sch_tx_en_v2(card, mac_idx, 0, B_BE_CTN_TXEN_ALL_MASK)?;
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

/// `rtw89_mac_resume_sch_tx_v2`
pub(crate) fn mac_resume_sch_tx_v2<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: u32,
) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = set_hw_sch_tx_en_v2(card, mac_idx, tx_en, B_BE_CTN_TXEN_ALL_MASK)?;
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
    reg = card.by_band(mac.rx_fltr, mac_idx);
    val = card.read(reg)?;
    val = (val & 0x3f0000) | (rx_fltr & 0xffc0ffff);
    card.write(reg, val)?;
    Ok(())
}

/// `rtw89_mac_init_drv_txen_be`
pub(crate) fn mac_init_drv_txen<L: Link>(card: &mut Card<L>) -> Done<L> {
    let active_bands: u8 = phy_be::get_active_phy_bitmap(card)?;
    let mut tx_en: u32 = 0;
    for i in 0..2 {
        if (active_bands as u32 & (1u32 << i as u32)) != 0 {
            card.go_on_sending(i as u8, B_BE_CTN_TXEN_ALL_MASK)?;
        } else {
            card.hold_sending(i as u8, &mut tx_en, RTW89_SCH_TX_SEL_ALL)?;
        }
    }
    Ok(())
}

/// `chk_dle_rdy_be`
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

/// `dle_clk_en_be`
pub(crate) fn dle_clk_en<L: Link>(card: &mut Card<L>, enable: bool) -> Done<L> {
    if enable {
        card.on(R_BE_DMAC_CLK_EN, B_BE_DLE_WDE_CLK_EN | B_BE_DLE_PLE_CLK_EN)?;
    } else {
        card.off(R_BE_DMAC_CLK_EN, B_BE_DLE_WDE_CLK_EN | B_BE_DLE_PLE_CLK_EN)?;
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

/// `dle_func_en_be`
pub(crate) fn dle_func_en<L: Link>(card: &mut Card<L>, enable: bool) -> Done<L> {
    if enable {
        card.on(R_BE_DMAC_FUNC_EN, B_BE_DLE_WDE_EN | B_BE_DLE_PLE_EN)?;
    } else {
        card.off(R_BE_DMAC_FUNC_EN, B_BE_DLE_WDE_EN | B_BE_DLE_PLE_EN)?;
    }
    Ok(())
}

/// `dle_mix_cfg_be`
pub(crate) fn dle_mix_cfg<L: Link>(card: &mut Card<L>, cfg: &DleMem) -> Done<L, i32> {
    let mut wde_size_cfg: &'static DleSize = &DleSize::NONE;
    let mut ple_size_cfg: &'static DleSize = &DleSize::NONE;
    let mut bound: u32 = 0;
    let mut val: u32 = 0;
    wde_size_cfg = cfg.wde_size;
    ple_size_cfg = cfg.ple_size;
    val = card.read(R_BE_WDE_PKTBUF_CFG)?;
    match wde_size_cfg.pge_size as u32 {
        RTW89_WDE_PG_128 => {
            val = (val & !B_BE_WDE_PAGE_SEL_MASK) | 1;
        }
        RTW89_WDE_PG_256 => {
            return Ok(-22);
        }
        _ => {
            val = (val & !B_BE_WDE_PAGE_SEL_MASK) | 0;
        }
    }
    bound = wde_size_cfg.srt_ofst / DLE_BOUND_UNIT;
    val = (val & !B_BE_WDE_START_BOUND_MASK) | ((bound << 8) & B_BE_WDE_START_BOUND_MASK);
    val = (val & !B_BE_WDE_FREE_PAGE_NUM_MASK)
        | (((wde_size_cfg.lnk_pge_num as u32) << 16) & B_BE_WDE_FREE_PAGE_NUM_MASK);
    card.write(R_BE_WDE_PKTBUF_CFG, val)?;
    val = card.read(R_BE_PLE_PKTBUF_CFG)?;
    match ple_size_cfg.pge_size as u32 {
        RTW89_PLE_PG_128 => {
            val = (val & !B_BE_PLE_PAGE_SEL_MASK) | 1;
        }
        RTW89_PLE_PG_256 => {
            val = (val & !B_BE_PLE_PAGE_SEL_MASK) | 2;
        }
        _ => {
            return Ok(-22);
        }
    }
    bound = ple_size_cfg.srt_ofst / DLE_BOUND_UNIT;
    val = (val & !B_BE_PLE_START_BOUND_MASK) | ((bound << 8) & B_BE_PLE_START_BOUND_MASK);
    val = (val & !B_BE_PLE_FREE_PAGE_NUM_MASK)
        | (((ple_size_cfg.lnk_pge_num as u32) << 16) & B_BE_PLE_FREE_PAGE_NUM_MASK);
    card.write(R_BE_PLE_PKTBUF_CFG, val)?;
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

/// `rtw89_mac_check_mac_en_be`
pub(crate) fn mac_check_mac_en<L: Link>(card: &mut Card<L>, mac_idx: u8, sel: u32) -> Done<L, i32> {
    if sel == RTW89_DMAC_SEL && card.has_dmac {
        return Ok(0);
    }
    if sel == RTW89_CMAC_SEL && mac_idx == 0 && card.has_band[0] {
        return Ok(0);
    }
    if sel == RTW89_CMAC_SEL && mac_idx == 1 && card.has_band[1] {
        return Ok(0);
    }
    Ok(-14)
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

/// `hfc_func_en_be`
pub(crate) fn hfc_func_en<L: Link>(card: &mut Card<L>, en: bool, h2c_en: bool) -> Done<L> {
    let mut val: u32 = 0;
    val = card.read(R_BE_HCI_FC_CTRL)?;
    card.mac.hfc_param.en = en;
    card.mac.hfc_param.h2c_en = h2c_en;
    val = if en {
        val | B_BE_HCI_FC_EN
    } else {
        val & !B_BE_HCI_FC_EN
    };
    val = if h2c_en {
        val | B_BE_HCI_FC_CH12_EN
    } else {
        val & !B_BE_HCI_FC_CH12_EN
    };
    card.write(R_BE_HCI_FC_CTRL, val)?;
    Ok(())
}

/// `hfc_h2c_cfg_be`
pub(crate) fn hfc_h2c_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut val: u32 = 0;
    val = ((card.mac.hfc_param.prec_cfg.h2c_prec as u32) << 16) & B_BE_PREC_PAGE_CH12_V1_MASK;
    card.write(R_BE_CH_PAGE_CTRL, val)?;
    Ok(())
}

/// `hfc_mix_cfg_be`
pub(crate) fn hfc_mix_cfg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let mut val: u32 = 0;
    val = (card.mac.hfc_param.prec_cfg.ch011_prec as u32 & B_BE_PREC_PAGE_CH011_V1_MASK)
        | (((card.mac.hfc_param.prec_cfg.h2c_prec as u32) << 16) & B_BE_PREC_PAGE_CH12_V1_MASK);
    if chip.chip_id == RTL8922D {
        val = (val & !B_BE_FULL_WD_PG_MASK)
            | (((card.mac.hfc_param.prec_cfg.ch011_full_page as u32) << 8) & B_BE_FULL_WD_PG_MASK);
    }
    card.write(R_BE_CH_PAGE_CTRL, val)?;
    val = card.mac.hfc_param.pub_cfg.pub_max as u32 & B_BE_PUBPG_ALL_MASK;
    card.write(R_BE_PUB_PAGE_CTRL2, val)?;
    if chip.chip_id == RTL8922D {
        val = (((card.mac.hfc_param.prec_cfg.wp_ch07_prec as u32
            & B_BE_PREC_PAGE_WP_CH07_V1_MASK)
            | (((card.mac.hfc_param.prec_cfg.wp_ch07_full_page as u32) << 8)
                & B_BE_FULL_PAGE_WP_CH07_MASK))
            | (((card.mac.hfc_param.prec_cfg.wp_ch811_prec as u32) << 16)
                & B_BE_PREC_PAGE_WP_CH811_V1_MASK))
            | (((card.mac.hfc_param.prec_cfg.wp_ch811_full_page as u32) << 24)
                & B_BE_FULL_PAGE_WP_CH811_MASK);
    } else {
        val = (card.mac.hfc_param.prec_cfg.wp_ch07_prec as u32 & B_BE_PREC_PAGE_WP_CH07_MASK)
            | (((card.mac.hfc_param.prec_cfg.wp_ch811_prec as u32) << 16)
                & B_BE_PREC_PAGE_WP_CH811_MASK);
    }
    card.write(R_BE_WP_PAGE_CTRL1, val)?;
    val = (card.read(R_BE_HCI_FC_CTRL)? & !B_BE_HCI_FC_MODE_MASK)
        | (((card.mac.hfc_param.mode as u32) << 1) & B_BE_HCI_FC_MODE_MASK);
    val = (val & !B_BE_HCI_FC_WD_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.ch011_full_cond as u32) << 4)
            & B_BE_HCI_FC_WD_FULL_COND_MASK);
    val = (val & !B_BE_HCI_FC_CH12_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.h2c_full_cond as u32) << 10)
            & B_BE_HCI_FC_CH12_FULL_COND_MASK);
    val = (val & !B_BE_HCI_FC_WP_CH07_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.wp_ch07_full_cond as u32) << 6)
            & B_BE_HCI_FC_WP_CH07_FULL_COND_MASK);
    val = (val & !B_BE_HCI_FC_WP_CH811_FULL_COND_MASK)
        | (((card.mac.hfc_param.prec_cfg.wp_ch811_full_cond as u32) << 8)
            & B_BE_HCI_FC_WP_CH811_FULL_COND_MASK);
    card.write(R_BE_HCI_FC_CTRL, val)?;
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

/// `set_cpu_en`
pub(crate) fn set_cpu_en<L: Link>(card: &mut Card<L>, include_bb: bool) -> Done<L> {
    let mut set: u32 = B_BE_WLANCPU_FWDL_EN;
    if include_bb {
        set |= B_BE_BBMCU0_FWDL_EN;
    }
    card.on(R_BE_WCPU_FW_CTRL, set)?;
    Ok(())
}

/// `wcpu_on`
pub(crate) fn wcpu_on<L: Link>(card: &mut Card<L>, boot_reason: u8, dlfw: bool) -> Done<L, i32> {
    let chip = card.chip;
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    val32 = card.read(R_BE_HALT_C2H)?;
    val32 = card.read(R_BE_UDM1)?;
    val32 = card.read(R_BE_UDM2)?;
    card.write(R_BE_UDM1, 0)?;
    card.write(R_BE_UDM2, 0)?;
    card.write(R_BE_BOOT_DBG, 0)?;
    card.write(R_BE_HALT_H2C, 0)?;
    card.write(R_BE_HALT_C2H, 0)?;
    card.write(R_BE_HALT_H2C_CTRL, 0)?;
    card.write(R_BE_HALT_C2H_CTRL, 0)?;
    val32 = card.read(R_BE_HISR0)?;
    card.write(R_BE_HISR0, B_BE_HALT_C2H_INT)?;
    card.on(R_BE_SYS_CLK_CTRL, B_BE_CPU_CLK_EN)?;
    card.off(R_BE_SYS_CFG5, B_BE_WDT_WAKE_PCIE_EN | B_BE_WDT_WAKE_USB_EN)?;
    card.off(
        R_BE_WCPU_FW_CTRL,
        B_BE_WDT_PLT_RST_EN | B_BE_WCPU_ROM_CUT_GET,
    )?;
    card.write(R_BE_SECURE_BOOT_MALLOC_INFO, 0)?;
    card.off(R_BE_GPIO_MUXCFG, B_BE_BOOT_MODE)?;
    if chip.chip_id != RTL8922A {
        card.on(R_BE_WCPU_FW_CTRL, B_BE_HOST_EXIST)?;
    }
    card.set(
        R_BE_WCPU_FW_CTRL,
        B_BE_WCPU_ROM_CUT_VAL_MASK,
        card.hal.cv as u32 + 1,
    )?;
    card.set16(R_BE_BOOT_REASON, B_BE_BOOT_REASON_MASK, boot_reason as u16)?;
    card.off(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN)?;
    card.off(R_BE_PLATFORM_ENABLE, B_BE_HOLD_AFTER_RESET)?;
    card.on(R_BE_PLATFORM_ENABLE, B_BE_WCPU_EN)?;
    if !dlfw {
        ret = card.firmware_answers(0)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    Ok(0)
}

/// `chip_func_en_be`
pub(crate) fn chip_func_en<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    Ok(0)
}

/// `cmac_func_en_be`
pub(crate) fn cmac_func_en<L: Link>(card: &mut Card<L>, mac_idx: u8, en: bool) -> Done<L, i32> {
    let mut reg: u32 = 0;
    if mac_idx > 1 {
        return Ok(-22);
    }
    if !card.feeds_band[usize::from(mac_idx & 1)] {
        return Ok(0);
    }
    if en {
        reg = card.by_band(R_BE_CK_EN, mac_idx);
        card.on(reg, B_BE_CK_EN_SET)?;
        reg = card.by_band(R_BE_CMAC_FUNC_EN, mac_idx);
        card.on(reg, B_BE_CMAC_FUNC_EN_SET)?;
        card.has_band[usize::from(mac_idx & 1)] = true;
    } else {
        reg = card.by_band(R_BE_CMAC_FUNC_EN, mac_idx);
        card.off(reg, B_BE_CMAC_FUNC_EN_SET)?;
        reg = card.by_band(R_BE_CK_EN, mac_idx);
        card.off(reg, B_BE_CK_EN_SET)?;
        card.has_band[usize::from(mac_idx & 1)] = false;
    }
    Ok(0)
}

/// `cmac_pwr_en_be`
pub(crate) fn cmac_pwr_en<L: Link>(card: &mut Card<L>, mac_idx: u8, en: bool) -> Done<L, i32> {
    if mac_idx > 1 {
        return Ok(-22);
    }
    if mac_idx == 0 {
        if en == card.feeds_band[0] {
            return Ok(0);
        }
        if en {
            card.on(R_BE_AFE_CTRL1, B_BE_R_SYM_WLCMAC0_ALL_EN)?;
            card.off(R_BE_FEN_RST_ENABLE, B_BE_R_SYM_ISO_CMAC02PP)?;
            card.on(R_BE_FEN_RST_ENABLE, B_BE_CMAC0_FEN)?;
            card.feeds_band[0] = true;
        } else {
            card.off(R_BE_FEN_RST_ENABLE, B_BE_CMAC0_FEN)?;
            card.on(R_BE_FEN_RST_ENABLE, B_BE_R_SYM_ISO_CMAC02PP)?;
            card.off(R_BE_AFE_CTRL1, B_BE_R_SYM_WLCMAC0_ALL_EN)?;
            card.feeds_band[0] = false;
        }
    } else {
        if en == card.feeds_band[1] {
            return Ok(0);
        }
        if en {
            card.on(R_BE_AFE_CTRL1, B_BE_R_SYM_WLCMAC1_ALL_EN)?;
            card.off(R_BE_FEN_RST_ENABLE, B_BE_R_SYM_ISO_CMAC12PP)?;
            card.on(R_BE_FEN_RST_ENABLE, B_BE_CMAC1_FEN)?;
            card.feeds_band[1] = true;
        } else {
            card.off(R_BE_FEN_RST_ENABLE, B_BE_CMAC1_FEN)?;
            card.on(R_BE_FEN_RST_ENABLE, B_BE_R_SYM_ISO_CMAC12PP)?;
            card.off(R_BE_AFE_CTRL1, B_BE_R_SYM_WLCMAC1_ALL_EN)?;
            card.feeds_band[1] = false;
        }
    }
    Ok(0)
}

/// `cmac_share_func_en_be`
pub(crate) fn cmac_share_func_en<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip = card.chip;
    if chip.chip_id == RTL8922A {
        return Ok(0);
    }
    card.on(
        R_BE_CMAC_SHARE_FUNC_EN,
        ((B_BE_CMAC_SHARE_EN | B_BE_RESPBA_EN) | B_BE_ADDRSRCH_EN) | B_BE_BTCOEX_EN,
    )?;
    Ok(0)
}

/// `dmac_func_en_be`
pub(crate) fn dmac_func_en<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip = card.chip;
    if chip.chip_id == RTL8922A {
        return Ok(0);
    }
    card.on(
        R_BE_DMAC_FUNC_EN,
        ((((((((((((((((((B_BE_MAC_FUNC_EN | B_BE_DMAC_FUNC_EN)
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
            | B_BE_DLE_DATACPUIO_EN,
    )?;
    Ok(0)
}

/// `cmac_init_be`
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
    ret = nav_ctrl_init(card, mac_idx)?;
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
    ret = resp_pktctl_init(card, mac_idx)?;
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

/// `dbcc_enable_be`
pub(crate) fn dbcc_enable<L: Link>(card: &mut Card<L>, enable: bool) -> Done<L, i32> {
    let mut ret: i32 = 0;
    if enable {
        ret = band1_enable(card)?;
        if ret != 0 {
            return Ok(ret);
        }
        if card.is_awake {
            ret = card.say_both_bands(true)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
    } else {
        if card.is_awake {
            ret = card.say_both_bands(false)?;
            if ret != 0 {
                return Ok(ret);
            }
        }
        ret = band1_disable(card)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    Ok(0)
}

/// `dmac_init_be`
pub(crate) fn dmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = {
        let v145 = card.mac.qta_mode;
        mac_dle_init(card, v145, RTW89_QTA_INVALID)?
    };
    if ret != 0 {
        return Ok(ret);
    }
    ret = {
        let v146 = card.mac.qta_mode;
        mac_preload_init(card, mac_idx as u32, v146)?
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
    ret = txpktctrl_init(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = mlo_init(card)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(ret)
}

/// `enable_imr_be`
pub(crate) fn enable_imr<L: Link>(card: &mut Card<L>, mac_idx: u8, sel: u32) -> Done<L, i32> {
    let chip = card.chip;
    let mut table: &'static ImrTable = &ImrTable::NONE;
    let mut reg: &'static RegImr = &RegImr::NONE;
    let mut addr: u32 = 0;
    let mut val: u32 = 0;
    if sel == RTW89_DMAC_SEL {
        table = chip.imr_dmac_table;
    } else if sel == RTW89_CMAC_SEL {
        table = chip.imr_cmac_table;
    } else {
        return Ok(-22);
    }
    if chip.chip_id == RTL8922D {
        card.set(R_BE_NO_RX_ERR_CFG, B_BE_NO_RX_ERR_TO_MASK, 0)?;
    }
    for i in 0..table.n_regs as i32 {
        reg = &table.regs[i as usize];
        addr = card.by_band(reg.addr, mac_idx);
        val = card.read(addr)?;
        val &= !reg.clr;
        val |= reg.set;
        card.write(addr, val)?;
    }
    Ok(0)
}

/// `err_imr_ctrl_be`
pub(crate) fn err_imr_ctrl<L: Link>(card: &mut Card<L>, en: bool) -> Done<L> {
    let mut v32_dmac: u32 = if en {
        DMAC_ERR_IMR_EN
    } else {
        DMAC_ERR_IMR_DIS
    };
    let v32_cmac0: u32 = if en {
        CMAC0_ERR_IMR_EN
    } else {
        CMAC0_ERR_IMR_DIS
    };
    let v32_cmac1: u32 = if en {
        CMAC1_ERR_IMR_EN
    } else {
        CMAC1_ERR_IMR_DIS
    };
    v32_dmac &= !B_BE_DMAC_NOTX_ERR_INT_EN;
    card.write(R_BE_DMAC_ERR_IMR, v32_dmac)?;
    card.write(R_BE_CMAC_ERR_IMR, v32_cmac0)?;
    card.write(R_BE_CMAC_ERR_IMR_C1, v32_cmac1)?;
    Ok(())
}

/// `set_host_rpr_be`
pub(crate) fn set_host_rpr<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut mode: u32 = 0;
    let mut fltr: u32 = 0;
    let mut qid: u32 = 0;
    let mut poh: bool = false;
    poh = is_qta_poh(card)?;
    if poh {
        mode = RTW89_RPR_MODE_POH;
        qid = WDRLS_DEST_QID_POH;
    } else {
        mode = RTW89_RPR_MODE_STF;
        fltr = 0;
        qid = WDRLS_DEST_QID_STF;
    }
    fltr = ((S_BE_WDRLS_FLTR_TXOK | S_BE_WDRLS_FLTR_RTYLMT) | S_BE_WDRLS_FLTR_LIFTIM)
        | S_BE_WDRLS_FLTR_MACID;
    card.set(R_BE_WDRLS_CFG, B_BE_WDRLS_MODE_MASK, mode)?;
    card.set(R_BE_RLSRPT0_CFG0, B_BE_RLSRPT0_QID_MASK, qid)?;
    val32 = card.read(R_BE_RLSRPT0_CFG1)?;
    val32 = (val32 & !B_BE_RLSRPT0_FLTR_MAP_MASK) | ((fltr << 24) & B_BE_RLSRPT0_FLTR_MAP_MASK);
    val32 = (val32 & !B_BE_RLSRPT0_AGGNUM_MASK) | 0x1e;
    val32 = (val32 & !B_BE_RLSRPT0_TO_MASK) | 0xff0000;
    card.write(R_BE_RLSRPT0_CFG1, val32)?;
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
    reg = card.by_band(
        p.bcn_psr_rpt.wrapping_add(card.link.port as u32 * 4),
        card.link.mac_idx,
    );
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
    reg = card.by_band(reg_base, card.link.mac_idx);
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
    reg = card.by_band(p.mbssid_drop, card.link.mac_idx);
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
    addr = card.by_band(p.md_tsft, card.link.mac_idx);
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
    reg = card.by_band(p.hiq_win[port as usize], card.link.mac_idx);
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
        reg = card.by_band(p.mbssid, card.link.mac_idx);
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

/// `rtw89_write16_idx`
pub(crate) fn write16_idx<L: Link>(
    card: &mut Card<L>,
    mut addr: u32,
    data: u16,
    band: u8,
) -> Done<L> {
    addr = card.by_band(addr, band);
    card.write16(addr, data)?;
    Ok(())
}

/// `rtw89_mac_cfg_gnt_v3`
pub(crate) fn mac_cfg_gnt_v3<L: Link>(card: &mut Card<L>, gnt_cfg: &MacAxCoexGnt) -> Done<L, i32> {
    let mut val: u32 = 0;
    if gnt_cfg.band[0].gnt_bt != 0 {
        val |=
            (B_BE_PTA_GNT_BT0_BB_VAL | B_BE_PTA_GNT_BT0_RX_BB0_VAL) | B_BE_PTA_GNT_BT0_TX_BB0_VAL;
    }
    if gnt_cfg.band[0].gnt_bt_sw_en != 0 {
        val |= (B_BE_PTA_GNT_BT0_BB_SWCTRL | B_BE_PTA_GNT_BT0_RX_BB0_SWCTRL)
            | B_BE_PTA_GNT_BT0_TX_BB0_SWCTRL;
    }
    if gnt_cfg.band[0].gnt_wl != 0 {
        val |= B_BE_PTA_GNT_WL_BB0_VAL;
    }
    if gnt_cfg.band[0].gnt_wl_sw_en != 0 {
        val |= B_BE_PTA_GNT_WL_BB0_SWCTRL;
    }
    if gnt_cfg.band[1].gnt_bt != 0 {
        val |=
            (B_BE_PTA_GNT_BT0_BB_VAL | B_BE_PTA_GNT_BT0_RX_BB1_VAL) | B_BE_PTA_GNT_BT0_TX_BB1_VAL;
    }
    if gnt_cfg.band[1].gnt_bt_sw_en != 0 {
        val |= (B_BE_PTA_GNT_BT0_BB_SWCTRL | B_BE_PTA_GNT_BT0_RX_BB1_SWCTRL)
            | B_BE_PTA_GNT_BT0_TX_BB1_SWCTRL;
    }
    if gnt_cfg.band[1].gnt_wl != 0 {
        val |= B_BE_PTA_GNT_WL_BB1_VAL;
    }
    if gnt_cfg.band[1].gnt_wl_sw_en != 0 {
        val |= B_BE_PTA_GNT_WL_BB1_SWCTRL;
    }
    if gnt_cfg.bt[0].wlan_act_en != 0 {
        val |= (B_BE_PTA_WL_ACT0_SWCTRL | B_BE_PTA_WL_ACT_RX_BT0_SWCTRL)
            | B_BE_PTA_WL_ACT_TX_BT0_SWCTRL;
    }
    if gnt_cfg.bt[0].wlan_act != 0 {
        val |= (B_BE_PTA_WL_ACT0_VAL | B_BE_PTA_WL_ACT_RX_BT0_VAL) | B_BE_PTA_WL_ACT_TX_BT0_VAL;
    }
    if gnt_cfg.bt[1].wlan_act_en != 0 {
        val |= (B_BE_PTA_WL_ACT1_SWCTRL | B_BE_PTA_WL_ACT_RX_BT1_SWCTRL)
            | B_BE_PTA_WL_ACT_TX_BT1_SWCTRL;
    }
    if gnt_cfg.bt[1].wlan_act != 0 {
        val |= (B_BE_PTA_WL_ACT1_VAL | B_BE_PTA_WL_ACT_RX_BT1_VAL) | B_BE_PTA_WL_ACT_TX_BT1_VAL;
    }
    card.write(R_BE_PTA_GNT_SW_CTRL, val)?;
    Ok(0)
}

/// `rtw89_set_hw_sch_tx_en_v2`
pub(crate) fn set_hw_sch_tx_en_v2<L: Link>(
    card: &mut Card<L>,
    mac_idx: u8,
    tx_en: u32,
    tx_en_mask: u32,
) -> Done<L, i32> {
    let reg: u32 = card.by_band(R_BE_CTN_DRV_TXEN, mac_idx);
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

/// `ple_quota_cfg_be`
pub(crate) fn ple_quota_cfg<L: Link>(
    card: &mut Card<L>,
    min_cfg: &PleQuota,
    max_cfg: &PleQuota,
) -> Done<L> {
    let mut val: u32 = 0;
    val = (min_cfg.cma0_tx as u32 & B_BE_PLE_Q0_MIN_SIZE_MASK)
        | (((max_cfg.cma0_tx as u32) << 16) & B_BE_PLE_Q0_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA0_CFG, val)?;
    val = (min_cfg.cma1_tx as u32 & B_BE_PLE_Q1_MIN_SIZE_MASK)
        | (((max_cfg.cma1_tx as u32) << 16) & B_BE_PLE_Q1_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA1_CFG, val)?;
    val = (min_cfg.c2h as u32 & B_BE_PLE_Q2_MIN_SIZE_MASK)
        | (((max_cfg.c2h as u32) << 16) & B_BE_PLE_Q2_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA2_CFG, val)?;
    val = (min_cfg.h2c as u32 & B_BE_PLE_Q3_MIN_SIZE_MASK)
        | (((max_cfg.h2c as u32) << 16) & B_BE_PLE_Q3_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA3_CFG, val)?;
    val = (min_cfg.wcpu as u32 & B_BE_PLE_Q4_MIN_SIZE_MASK)
        | (((max_cfg.wcpu as u32) << 16) & B_BE_PLE_Q4_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA4_CFG, val)?;
    val = (min_cfg.mpdu_proc as u32 & B_BE_PLE_Q5_MIN_SIZE_MASK)
        | (((max_cfg.mpdu_proc as u32) << 16) & B_BE_PLE_Q5_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA5_CFG, val)?;
    val = (min_cfg.cma0_dma as u32 & B_BE_PLE_Q6_MIN_SIZE_MASK)
        | (((max_cfg.cma0_dma as u32) << 16) & B_BE_PLE_Q6_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA6_CFG, val)?;
    val = (min_cfg.cma1_dma as u32 & B_BE_PLE_Q7_MIN_SIZE_MASK)
        | (((max_cfg.cma1_dma as u32) << 16) & B_BE_PLE_Q7_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA7_CFG, val)?;
    val = (min_cfg.bb_rpt as u32 & B_BE_PLE_Q8_MIN_SIZE_MASK)
        | (((max_cfg.bb_rpt as u32) << 16) & B_BE_PLE_Q8_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA8_CFG, val)?;
    val = (min_cfg.wd_rel as u32 & B_BE_PLE_Q9_MIN_SIZE_MASK)
        | (((max_cfg.wd_rel as u32) << 16) & B_BE_PLE_Q9_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA9_CFG, val)?;
    val = (min_cfg.cpu_io as u32 & B_BE_PLE_Q10_MIN_SIZE_MASK)
        | (((max_cfg.cpu_io as u32) << 16) & B_BE_PLE_Q10_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA10_CFG, val)?;
    val = (min_cfg.tx_rpt as u32 & B_BE_PLE_Q11_MIN_SIZE_MASK)
        | (((max_cfg.tx_rpt as u32) << 16) & B_BE_PLE_Q11_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA11_CFG, val)?;
    val = (min_cfg.h2d as u32 & B_BE_PLE_Q12_MIN_SIZE_MASK)
        | (((max_cfg.h2d as u32) << 16) & B_BE_PLE_Q12_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA12_CFG, val)?;
    return Ok(());
    val = (min_cfg.snrpt as u32 & B_BE_PLE_Q13_MIN_SIZE_MASK)
        | (((max_cfg.snrpt as u32) << 16) & B_BE_PLE_Q13_MAX_SIZE_MASK);
    card.write(R_BE_PLE_QTA13_CFG, val)?;
    Ok(())
}

/// `wde_quota_cfg_be`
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
    let max_qt_wcpu: u16 = max_cfg.wcpu.max(min_qt_wcpu);
    let mut val: u32 = 0;
    val = (min_cfg.hif as u32 & B_BE_WDE_Q0_MIN_SIZE_MASK)
        | (((max_cfg.hif as u32) << 16) & B_BE_WDE_Q0_MAX_SIZE_MASK);
    card.write(R_BE_WDE_QTA0_CFG, val)?;
    val = (min_qt_wcpu as u32 & B_BE_WDE_Q1_MIN_SIZE_MASK)
        | (((max_qt_wcpu as u32) << 16) & B_BE_WDE_Q1_MAX_SIZE_MASK);
    card.write(R_BE_WDE_QTA1_CFG, val)?;
    val = 0;
    card.write(R_BE_WDE_QTA2_CFG, val)?;
    val = (min_cfg.pkt_in as u32 & B_BE_WDE_Q3_MIN_SIZE_MASK)
        | (((max_cfg.pkt_in as u32) << 16) & B_BE_WDE_Q3_MAX_SIZE_MASK);
    card.write(R_BE_WDE_QTA3_CFG, val)?;
    val = (min_cfg.cpu_io as u32 & B_BE_WDE_Q4_MIN_SIZE_MASK)
        | (((max_cfg.cpu_io as u32) << 16) & B_BE_WDE_Q4_MAX_SIZE_MASK);
    card.write(R_BE_WDE_QTA4_CFG, val)?;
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

/// `hfc_get_mix_info_be`
pub(crate) fn hfc_get_mix_info<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    let mut val: u32 = 0;
    val = card.read(R_BE_PUB_PAGE_INFO1)?;
    card.mac.hfc_param.pub_info.g0_used = (val & B_BE_G0_USE_PG_MASK) as u16;
    card.mac.hfc_param.pub_info.g1_used = ((val & B_BE_G1_USE_PG_MASK) >> 16) as u16;
    val = card.read(R_BE_PUB_PAGE_INFO3)?;
    card.mac.hfc_param.pub_info.g0_aval = (val & B_BE_G0_AVAL_PG_MASK) as u16;
    card.mac.hfc_param.pub_info.g1_aval = ((val & B_BE_G1_AVAL_PG_MASK) >> 16) as u16;
    card.mac.hfc_param.pub_info.pub_aval =
        (card.read(R_BE_PUB_PAGE_INFO2)? & B_BE_PUB_AVAL_PG_MASK) as u16;
    card.mac.hfc_param.pub_info.wp_aval =
        ((card.read(R_BE_WP_PAGE_INFO1)? & B_BE_WP_AVAL_PG_MASK) >> 16) as u16;
    val = card.read(R_BE_HCI_FC_CTRL)?;
    card.mac.hfc_param.en = (val & B_BE_HCI_FC_EN) != 0;
    card.mac.hfc_param.h2c_en = (val & B_BE_HCI_FC_CH12_EN) != 0;
    card.mac.hfc_param.mode = ((val & B_BE_HCI_FC_MODE_MASK) >> 1) as u8;
    card.mac.hfc_param.prec_cfg.ch011_full_cond =
        ((val & B_BE_HCI_FC_WD_FULL_COND_MASK) >> 4) as u8;
    card.mac.hfc_param.prec_cfg.h2c_full_cond =
        ((val & B_BE_HCI_FC_CH12_FULL_COND_MASK) >> 10) as u8;
    card.mac.hfc_param.prec_cfg.wp_ch07_full_cond =
        ((val & B_BE_HCI_FC_WP_CH07_FULL_COND_MASK) >> 6) as u8;
    card.mac.hfc_param.prec_cfg.wp_ch811_full_cond =
        ((val & B_BE_HCI_FC_WP_CH811_FULL_COND_MASK) >> 8) as u8;
    val = card.read(R_BE_CH_PAGE_CTRL)?;
    card.mac.hfc_param.prec_cfg.ch011_prec = (val & B_BE_PREC_PAGE_CH011_V1_MASK) as u16;
    if chip.chip_id == RTL8922D {
        card.mac.hfc_param.prec_cfg.ch011_full_page = ((val & B_BE_FULL_WD_PG_MASK) >> 8) as u16;
    }
    card.mac.hfc_param.prec_cfg.h2c_prec = ((val & B_BE_PREC_PAGE_CH12_V1_MASK) >> 16) as u16;
    val = card.read(R_BE_PUB_PAGE_CTRL2)?;
    card.mac.hfc_param.pub_cfg.pub_max = (val & B_BE_PUBPG_ALL_MASK) as u16;
    val = card.read(R_BE_WP_PAGE_CTRL1)?;
    if chip.chip_id == RTL8922D {
        card.mac.hfc_param.prec_cfg.wp_ch07_prec = (val & B_BE_PREC_PAGE_WP_CH07_V1_MASK) as u16;
        card.mac.hfc_param.prec_cfg.wp_ch07_full_page =
            ((val & B_BE_FULL_PAGE_WP_CH07_MASK) >> 8) as u16;
        card.mac.hfc_param.prec_cfg.wp_ch811_prec =
            ((val & B_BE_PREC_PAGE_WP_CH811_V1_MASK) >> 16) as u16;
        card.mac.hfc_param.prec_cfg.wp_ch811_full_page =
            ((val & B_BE_FULL_PAGE_WP_CH811_MASK) >> 24) as u16;
    } else {
        card.mac.hfc_param.prec_cfg.wp_ch07_prec = (val & B_BE_PREC_PAGE_WP_CH07_MASK) as u16;
        card.mac.hfc_param.prec_cfg.wp_ch811_prec =
            ((val & B_BE_PREC_PAGE_WP_CH811_MASK) >> 16) as u16;
    }
    val = card.read(R_BE_WP_PAGE_CTRL2)?;
    card.mac.hfc_param.pub_cfg.wp_thrd = (val & B_BE_WP_THRD_MASK) as u16;
    val = card.read(R_BE_PUB_PAGE_CTRL1)?;
    card.mac.hfc_param.pub_cfg.grp0 = (val & B_BE_PUBPG_G0_MASK) as u16;
    card.mac.hfc_param.pub_cfg.grp1 = ((val & B_BE_PUBPG_G1_MASK) >> 16) as u16;
    Ok(())
}

/// `hfc_pub_info_chk`
pub(crate) fn hfc_pub_info_chk<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    if (card.mac.hfc_param.pub_info.g0_used as u32 + card.mac.hfc_param.pub_info.g1_used as u32)
        + card.mac.hfc_param.pub_info.pub_aval as u32
        != card.mac.hfc_param.pub_cfg.pub_max as u32
    {
        return Ok(-14);
    }
    Ok(0)
}

/// `addr_cam_init_be`
pub(crate) fn addr_cam_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut val16: u16 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_ADDR_CAM_CTRL, mac_idx);
    val32 = card.read(reg)?;
    val32 = (val32 & !B_BE_ADDR_CAM_RANGE_MASK) | 0x7f0000;
    val32 |= B_BE_ADDR_CAM_EN;
    if mac_idx == 0 {
        val32 |= B_BE_ADDR_CAM_CLR;
    }
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_ADDR_CAM_CTRL, mac_idx);
    ret = card.poll(1, TRXCFG_WAIT_CNT, |card| {
        val16 = card.read16(reg)?;
        Ok((val16 as u32 & B_BE_ADDR_CAM_CLR) == 0)
    })?;
    Ok(ret)
}

/// `cca_ctrl_init_be`
pub(crate) fn cca_ctrl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    Ok(0)
}

/// `cmac_com_init_be`
pub(crate) fn cmac_com_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if mac_idx == 0 {
        val32 = card.read(R_BE_TX_SUB_BAND_VALUE)?;
        val32 = (val32 & !B_BE_TXSB_20M_MASK) | 8;
        val32 = (val32 & !B_BE_TXSB_40M_MASK) | 0x40;
        val32 = (val32 & !B_BE_TXSB_80M_MASK) | 0x200;
        val32 = (val32 & !B_BE_TXSB_160M_MASK) | 0x1000;
        card.write(R_BE_TX_SUB_BAND_VALUE, val32)?;
    } else {
        val32 = card.read(R_BE_TX_SUB_BAND_VALUE_C1)?;
        val32 = (val32 & !B_BE_TXSB_20M_MASK) | 2;
        val32 = (val32 & !B_BE_TXSB_40M_MASK) | 0x10;
        val32 = (val32 & !B_BE_TXSB_80M_MASK) | 0;
        val32 = (val32 & !B_BE_TXSB_160M_MASK) | 0;
        card.write(R_BE_TX_SUB_BAND_VALUE_C1, val32)?;
    }
    Ok(0)
}

/// `cmac_dma_init_be`
pub(crate) fn cmac_dma_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_RX_CTRL_1, mac_idx);
    val32 = card.read(reg)?;
    val32 = (val32 & !B_BE_RXDMA_TXRPT_QUEUE_ID_SW_MASK) | 0x14000000;
    val32 = (val32 & !B_BE_RXDMA_F2PCMDRPT_QUEUE_ID_SW_MASK) | 0x280000;
    card.write(reg, val32)?;
    Ok(0)
}

/// `nav_ctrl_init_be`
pub(crate) fn nav_ctrl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut reg: u32 = 0;
    reg = card.by_band(R_BE_WMAC_NAV_CTL, mac_idx);
    val32 = card.read(reg)?;
    val32 &= !B_BE_WMAC_PLCP_UP_NAV_EN;
    val32 |= B_BE_WMAC_TF_UP_NAV_EN | B_BE_WMAC_NAV_UPPER_EN;
    val32 = (val32 & !B_BE_WMAC_NAV_UPPER_MASK) | 0xc400;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_SPECIAL_TX_SETTING, mac_idx);
    card.off(reg, B_BE_BMC_NAV_PROTECT)?;
    reg = card.by_band(R_BE_TRXPTCL_RESP_0, mac_idx);
    card.on(reg, B_BE_WMAC_MBA_DUR_FORCE)?;
    Ok(0)
}

/// `ptcl_init_be`
pub(crate) fn ptcl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip = card.chip;
    let mut val32: u32 = 0;
    let mut val8: u8 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if is_qta_poh(card)? {
        reg = card.by_band(R_BE_SIFS_SETTING, mac_idx);
        val32 = card.read(reg)?;
        val32 = (val32 & 0xffffff) | 0x4000000;
        if chip.chip_id == RTL8922A {
            val32 = (val32 & !B_BE_HW_CTS2SELF_PKT_LEN_TH_TWW_MASK) | 0x40000;
        }
        val32 |= B_BE_HW_CTS2SELF_EN;
        card.write(reg, val32)?;
        reg = card.by_band(R_BE_PTCL_FSM_MON, mac_idx);
        val32 = card.read(reg)?;
        val32 = (val32 & !B_BE_PTCL_TX_ARB_TO_THR_MASK) | 0x3f;
        val32 &= !B_BE_PTCL_TX_ARB_TO_MODE;
        card.write(reg, val32)?;
    }
    reg = card.by_band(R_BE_PTCL_COMMON_SETTING_0, mac_idx);
    val8 = card.read8(reg)?;
    val8 |= 3;
    val8 &= 0xe3;
    card.write8(reg, val8)?;
    reg = card.by_band(R_BE_AMPDU_AGG_LIMIT, mac_idx);
    if chip.chip_id == RTL8922A {
        val32 = AMPDU_MAX_TIME;
    } else {
        val32 = AMPDU_MAX_TIME_V1;
    }
    card.set(reg, B_BE_AMPDU_MAX_TIME_MASK, val32)?;
    if chip.chip_id == RTL8922D {
        reg = card.by_band(R_BE_AGG_BK_0, mac_idx);
        card.off(reg, (B_BE_WDBK_CFG | B_BE_EN_RTY_BK) | B_BE_EN_RTY_BK_COD)?;
        reg = card.by_band(R_BE_AMPDU_AGG_LIMIT, mac_idx);
        card.set(reg, B_BE_MAX_AGG_NUM_MASK, MAX_TX_AMPDU_NUM_V1 - 1)?;
    }
    if mac_chk_preload_allow(card)? {
        reg = card.by_band(R_BE_AGG_BK_0, mac_idx);
        card.on(
            reg,
            (((((((((((((((((((B_BE_PRELD_MGQ0_EN | B_BE_PRELD_HIQ_P4_EN)
                | B_BE_PRELD_HIQ_P3_EN)
                | B_BE_PRELD_HIQ_P2_EN)
                | B_BE_PRELD_HIQ_P1_EN)
                | B_BE_PRELD_HIQ_P0MB15_EN)
                | B_BE_PRELD_HIQ_P0MB14_EN)
                | B_BE_PRELD_HIQ_P0MB13_EN)
                | B_BE_PRELD_HIQ_P0MB12_EN)
                | B_BE_PRELD_HIQ_P0MB11_EN)
                | B_BE_PRELD_HIQ_P0MB10_EN)
                | B_BE_PRELD_HIQ_P0MB9_EN)
                | B_BE_PRELD_HIQ_P0MB8_EN)
                | B_BE_PRELD_HIQ_P0MB7_EN)
                | B_BE_PRELD_HIQ_P0MB6_EN)
                | B_BE_PRELD_HIQ_P0MB5_EN)
                | B_BE_PRELD_HIQ_P0MB4_EN)
                | B_BE_PRELD_HIQ_P0MB3_EN)
                | B_BE_PRELD_HIQ_P0MB2_EN)
                | B_BE_PRELD_HIQ_P0MB1_EN)
                | B_BE_PRELD_HIQ_P0_EN,
        )?;
    }
    Ok(0)
}

/// `resp_pktctl_init_be`
pub(crate) fn resp_pktctl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut qt_cfg: MacDleRsvdQtCfg = MacDleRsvdQtCfg::NONE;
    let mut kind: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    if mac_idx == 1 {
        kind = DLE_RSVD_QT_B1_CSI;
    } else {
        kind = DLE_RSVD_QT_B0_CSI;
    }
    ret = mac_get_dle_rsvd_qt_cfg(card, kind, &mut qt_cfg)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_RESP_CSI_RESERVED_PAGE, mac_idx);
    card.set(reg, B_BE_CSI_RESERVED_START_PAGE_MASK, qt_cfg.pktid as u32)?;
    card.set(
        reg,
        B_BE_CSI_RESERVED_PAGE_NUM_MASK,
        qt_cfg.pg_num as u32 + 1,
    )?;
    Ok(0)
}

/// `rmac_init_be`
pub(crate) fn rmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip = card.chip;
    let mut rx_min_qta: u32 = 0;
    let mut rx_max_len: u32 = 0;
    let mut rx_max_pg: u32 = 0;
    let mut val16: u16 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    if mac_idx == 0 {
        ret = rst_bacam(card)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    reg = card.by_band(R_BE_DLK_PROTECT_CTL, mac_idx);
    val16 = card.read16(reg)?;
    val16 = ((val16 as u32 & !B_BE_RX_DLK_DATA_TIME_MASK) | 0xf0) as u16;
    val16 = ((val16 as u32 & !B_BE_RX_DLK_CCA_TIME_MASK) | 0x2000) as u16;
    val16 |= 2;
    card.write16(reg, val16)?;
    if mac_idx == 0 {
        rx_min_qta = card.mac.dle_info.c0_rx_qta as u32;
    } else {
        rx_min_qta = card.mac.dle_info.c1_rx_qta as u32;
    }
    rx_max_pg = rx_min_qta.min(PLD_RLS_MAX_PG);
    rx_max_len = rx_max_pg.wrapping_mul(card.mac.dle_info.ple_pg_size as u32);
    rx_max_len = rx_max_len.min(RX_SPEC_MAX_LEN);
    rx_max_len = rx_max_len / RX_MAX_LEN_UNIT;
    reg = card.by_band(R_BE_RX_FLTR_OPT, mac_idx);
    card.set(reg, B_BE_RX_MPDU_MAX_LEN_MASK, rx_max_len)?;
    reg = card.by_band(R_BE_PLCP_HDR_FLTR, mac_idx);
    card.off8(reg, 0x10)?;
    reg = card.by_band(R_BE_RCR, mac_idx);
    card.on16(reg, 0x8000)?;
    reg = card.by_band(R_BE_RX_PLCP_EXT_OPTION_1, mac_idx);
    card.on16(reg, 0x100)?;
    if chip.chip_id == RTL8922D {
        reg = card.by_band(R_BE_BSR_UPD_CTRL, mac_idx);
        card.on(reg, B_BE_QSIZE_RULE)?;
        reg = card.by_band(R_BE_RXGCK_CTRL, mac_idx);
        card.set16(reg, B_BE_RXGCK_GCK_RATE_LIMIT_MASK, 2)?;
        reg = card.by_band(R_BE_PLCP_HDR_FLTR, mac_idx);
        card.on(reg, B_BE_DIS_CHK_MIN_LEN)?;
    }
    Ok(0)
}

/// `rx_fltr_init_be`
pub(crate) fn rx_fltr_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut val: u32 = 0;
    mac_typ_fltr_opt(card, RTW89_MGNT, RTW89_FWD_TO_HOST, mac_idx)?;
    mac_typ_fltr_opt(card, RTW89_CTRL, RTW89_FWD_TO_HOST, mac_idx)?;
    mac_typ_fltr_opt(card, RTW89_DATA, RTW89_FWD_TO_HOST, mac_idx)?;
    reg = card.by_band(R_BE_RX_FLTR_OPT, mac_idx);
    card.write(reg, card.hal.rx_fltr)?;
    reg = card.by_band(R_BE_PLCP_HDR_FLTR, mac_idx);
    val = (((((B_BE_HE_SIGB_CRC_CHK | B_BE_VHT_MU_SIGB_CRC_CHK) | B_BE_VHT_SU_SIGB_CRC_CHK)
        | B_BE_SIGA_CRC_CHK)
        | B_BE_LSIG_PARITY_CHK_EN)
        | B_BE_CCK_SIG_CHK)
        | B_BE_CCK_CRC_CHK;
    card.write16(reg, val as u16)?;
    Ok(0)
}

/// `scheduler_init_be`
pub(crate) fn scheduler_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip = card.chip;
    let mut val32: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_MISC_1, mac_idx);
    card.on(reg, B_BE_EN_TX_FINISH_PRD_RESP)?;
    if chip.chip_id == RTL8922D {
        reg = card.by_band(R_BE_SCH_EXT_CTRL, mac_idx);
        card.on(reg, B_BE_CWCNT_PLUS_MODE)?;
    }
    reg = card.by_band(R_BE_HE_CTN_CHK_CCA_NAV, mac_idx);
    val32 = ((((((B_BE_HE_CTN_CHK_CCA_P20 | B_BE_HE_CTN_CHK_EDCCA_P20)
        | B_BE_HE_CTN_CHK_CCA_BITMAP)
        | B_BE_HE_CTN_CHK_EDCCA_BITMAP)
        | B_BE_HE_CTN_CHK_NO_GNT_WL)
        | B_BE_HE_CTN_CHK_BASIC_NAV)
        | B_BE_HE_CTN_CHK_INTRA_NAV)
        | B_BE_HE_CTN_CHK_TX_NAV;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_HE_SIFS_CHK_CCA_NAV, mac_idx);
    val32 =
        (B_BE_HE_SIFS_CHK_EDCCA_P20 | B_BE_HE_SIFS_CHK_EDCCA_BITMAP) | B_BE_HE_SIFS_CHK_NO_GNT_WL;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_TB_CHK_CCA_NAV, mac_idx);
    val32 = (B_BE_TB_CHK_EDCCA_BITMAP | B_BE_TB_CHK_NO_GNT_WL) | B_BE_TB_CHK_BASIC_NAV;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_CCA_CFG_0, mac_idx);
    card.off(reg, B_BE_NO_GNT_WL_EN)?;
    if is_qta_poh(card)? {
        reg = card.by_band(R_BE_PREBKF_CFG_0, mac_idx);
        card.set(reg, B_BE_PREBKF_TIME_MASK, SCH_PREBKF_24US)?;
        reg = card.by_band(R_BE_CTN_CFG_0, mac_idx);
        card.set(reg, B_BE_PREBKF_TIME_NONAC_MASK, SCH_PREBKF_24US)?;
    }
    reg = card.by_band(R_BE_EDCA_BCNQ_PARAM, mac_idx);
    card.set(reg, B_BE_BCNQ_CW_MASK, 0x32)?;
    card.set(reg, B_BE_BCNQ_AIFS_MASK, BCN_IFS_25US)?;
    if chip.chip_id == RTL8922D {
        reg = card.by_band(R_BE_SCH_EDCA_RST_CFG, mac_idx);
        card.on(reg, B_BE_TX_NAV_RST_EDCA_EN)?;
    }
    Ok(0)
}

/// `spatial_reuse_init_be`
pub(crate) fn spatial_reuse_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_RX_SR_CTRL, mac_idx);
    card.off8(reg, 3)?;
    reg = card.by_band(R_BE_BSSID_SRC_CTRL, mac_idx);
    card.on8(reg, 1)?;
    Ok(0)
}

/// `tmac_init_be`
pub(crate) fn tmac_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip = card.chip;
    let mut reg: u32 = 0;
    reg = card.by_band(R_BE_TB_PPDU_CTRL, mac_idx);
    card.off(reg, B_BE_QOSNULL_UPD_MUEDCA_EN)?;
    if chip.chip_id == RTL8922A {
        reg = card.by_band(R_BE_WMTX_TCR_BE_4, mac_idx);
        card.set(reg, B_BE_EHT_HE_PPDU_4XLTF_ZLD_USTIMER_MASK, 0x12)?;
        card.set(reg, B_BE_EHT_HE_PPDU_2XLTF_ZLD_USTIMER_MASK, 0xe)?;
    }
    if chip.chip_id == RTL8922D && card.hal.cid != 0x79 {
        reg = card.by_band(R_BE_COMMON_PHYINTF_CTRL_0, mac_idx);
        card.off(reg, CLEAR_DTOP_DIS)?;
    }
    Ok(0)
}

/// `trxptcl_init_be`
pub(crate) fn trxptcl_init<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let chip = card.chip;
    let rrsr = chip.rrsr_cfgs;
    let mut val32: u32 = 0;
    let mut reg: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_MAC_LOOPBACK, mac_idx);
    val32 = card.read(reg)?;
    val32 = (val32 & !B_BE_MACLBK_PLCP_DLY_MASK) | 0x2800;
    val32 &= !B_BE_MACLBK_EN;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_CMAC_FUNC_EN, mac_idx);
    card.on(reg, B_BE_PHYINTF_EN)?;
    if chip.chip_id == RTL8922D {
        reg = card.by_band(R_BE_RX_PLCP_EXT_OPTION_2, mac_idx);
        card.on(
            reg,
            B_BE_PLCP_PHASE_B_CRC_CHK_EN | B_BE_PLCP_PHASE_A_CRC_CHK_EN,
        )?;
    }
    reg = card.by_band(R_BE_TRXPTCL_RESP_0, mac_idx);
    val32 = card.read(reg)?;
    val32 = (val32 & !B_BE_WMAC_SPEC_SIFS_CCK_MASK) | 0xa;
    val32 = (val32 & !B_BE_WMAC_SPEC_SIFS_OFDM_MASK) | 0x1100;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_WMAC_ACK_BA_RESP_LEGACY, mac_idx);
    card.off(reg, B_BE_ACK_BA_RESP_LEGACY_CHK_EDCCA)?;
    reg = card.by_band(R_BE_WMAC_ACK_BA_RESP_HE, mac_idx);
    card.off(reg, B_BE_ACK_BA_RESP_HE_CHK_EDCCA)?;
    reg = card.by_band(R_BE_WMAC_ACK_BA_RESP_EHT_LEG_PUNC, mac_idx);
    card.off(reg, B_BE_ACK_BA_EHT_LEG_PUNC_CHK_EDCCA)?;
    reg = card.by_band(R_BE_RXTRIG_TEST_USER_2, mac_idx);
    card.on(reg, B_BE_RXTRIG_FCSCHK_EN)?;
    reg = card.by_band(R_BE_TRXPTCL_RESP_1, mac_idx);
    val32 = card.read(reg)?;
    val32 &= ((B_BE_FTM_RRSR_RATE_EN_MASK | B_BE_WMAC_RESP_DOPPLEB_BE_EN) | B_BE_WMAC_RESP_DCM_EN)
        | B_BE_WMAC_RESP_REF_RATE_MASK;
    card.write(reg, val32)?;
    card.set(reg, rrsr.ref_rate.mask, rrsr.ref_rate.data)?;
    reg = card.by_band(R_BE_PTCL_RRSR1, mac_idx);
    val32 = card.read(reg)?;
    val32 &= (B_BE_RRSR_RATE_EN_MASK | B_BE_RRSR_CCK_MASK) | B_BE_RSC_MASK;
    card.write(reg, val32)?;
    reg = card.by_band(R_BE_PTCL_RRSR0, mac_idx);
    val32 = card.read(reg)?;
    val32 &= ((B_BE_RRSR_OFDM_MASK | B_BE_RRSR_HT_MASK) | B_BE_RRSR_VHT_MASK) | B_BE_RRSR_HE_MASK;
    card.write(reg, val32)?;
    if chip.chip_id == RTL8922A && card.hal.cv == 0 {
        reg = card.by_band(R_BE_PTCL_RRSR1, mac_idx);
        card.set(reg, B_BE_RSC_MASK, 1)?;
    }
    Ok(0)
}

/// `band1_disable_be`
pub(crate) fn band1_disable<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = dbcc_bb_ctrl(card, false)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_func_en(card, 1, false)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_pwr_en(card, 1, false)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = {
        let v161 = card.mac.qta_mode;
        mac_dle_quota_change(card, v161, false)?
    };
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `band1_enable_be`
pub(crate) fn band1_enable<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut ret: i32 = 0;
    ret = tx_idle_poll_band(card, 0)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = {
        let v162 = card.mac.qta_mode;
        mac_dle_quota_change(card, v162, true)?
    };
    if ret != 0 {
        return Ok(ret);
    }
    ret = {
        let v163 = card.mac.qta_mode;
        preload_init(card, 1, v163)?
    };
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_pwr_en(card, 1, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_func_en(card, 1, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = cmac_init(card, 1)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = dbcc_bb_ctrl(card, true)?;
    if ret != 0 {
        return Ok(ret);
    }
    ret = enable_imr(card, 1, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    Ok(0)
}

/// `mlo_init_be`
pub(crate) fn mlo_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    val32 = card.read(R_BE_MLO_INIT_CTL)?;
    val32 |= B_BE_MLO_TABLE_REINIT;
    card.write(R_BE_MLO_INIT_CTL, val32)?;
    val32 &= !B_BE_MLO_TABLE_REINIT;
    card.write(R_BE_MLO_INIT_CTL, val32)?;
    ret = card.poll(1, 0x3e8, |card| {
        val32 = card.read(R_BE_MLO_INIT_CTL)?;
        Ok((val32 & B_BE_MLO_TABLE_INIT_DONE) != 0)
    })?;
    card.on(R_BE_CMAC_SHARE_ACQCHK_CFG_0, B_BE_R_MACID_ACQ_CHK_EN)?;
    Ok(ret)
}

/// `mpdu_proc_init_be`
pub(crate) fn mpdu_proc_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_BE_MPDU_PROC, B_BE_APPEND_FCS)?;
    card.write(
        R_BE_CUT_AMSDU_CTRL,
        TRXCFG_MPDU_PROC_CUT_CTRL | B_BE_CA_CHK_ADDRCAM_EN,
    )?;
    val32 = card.read(R_BE_HDR_SHCUT_SETTING)?;
    val32 |= (B_BE_TX_HW_SEQ_EN | B_BE_TX_HW_ACK_POLICY_EN) | B_BE_TX_MAC_MPDU_PROC_EN;
    val32 &= !B_BE_TX_ADDR_MLD_TO_LIK;
    card.on(R_BE_HDR_SHCUT_SETTING, val32)?;
    card.write(
        R_BE_RX_HDRTRNS,
        TRXCFG_MPDU_PROC_RX_HDR_CONV | B_BE_HC_ADDR_HIT_EN,
    )?;
    val32 = card.read(R_BE_DISP_FWD_WLAN_0)?;
    val32 = (val32 & !B_BE_FWD_WLAN_CPU_TYPE_0_DATA_MASK) | 1;
    val32 = (val32 & !B_BE_FWD_WLAN_CPU_TYPE_0_MNG_MASK) | 4;
    val32 = (val32 & !B_BE_FWD_WLAN_CPU_TYPE_0_CTL_MASK) | 0x10;
    val32 = (val32 & !B_BE_FWD_WLAN_CPU_TYPE_1_MASK) | 0x40;
    card.write(R_BE_DISP_FWD_WLAN_0, val32)?;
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
    if chip.chip_id == RTL8852A || phy_be::is_rtl885xb(card)? || !is_qta_poh(card)? {
        return Ok(0);
    }
    Ok(preload_init(card, mac_idx as u8, mode)?)
}

/// `sec_eng_init_be`
pub(crate) fn sec_eng_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    val32 = card.read(R_BE_SEC_ENG_CTRL)?;
    val32 |= ((((((((B_BE_CLK_EN_CGCMP | B_BE_CLK_EN_WAPI) | B_BE_CLK_EN_WEP_TKIP)
        | B_BE_SEC_TX_ENC)
        | B_BE_SEC_RX_DEC)
        | B_BE_MC_DEC)
        | B_BE_BC_DEC)
        | B_BE_BMC_MGNT_DEC)
        | B_BE_UC_MGNT_DEC)
        | B_BE_SEC_PRE_ENQUE_TX;
    card.write(R_BE_SEC_ENG_CTRL, val32)?;
    card.on(R_BE_SEC_MPDU_PROC, B_BE_APPEND_ICV | B_BE_APPEND_MIC)?;
    Ok(0)
}

/// `sta_sch_init_be`
pub(crate) fn sta_sch_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut p_val: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, 0, RTW89_DMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on8(R_BE_SS_CTRL, 1)?;
    ret = card.poll(1, TRXCFG_WAIT_CNT, |card| {
        p_val = card.read(R_BE_SS_CTRL)?;
        Ok((p_val & B_BE_SS_INIT_DONE) != 0)
    })?;
    if ret != 0 {
        return Ok(ret);
    }
    card.on(R_BE_SS_CTRL, B_BE_WARM_INIT)?;
    card.off(R_BE_SS_CTRL, B_BE_BAND_TRIG_EN | B_BE_BAND1_TRIG_EN)?;
    Ok(0)
}

/// `txpktctrl_init_be`
pub(crate) fn txpktctrl_init<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut qt_cfg: MacDleRsvdQtCfg = MacDleRsvdQtCfg::NONE;
    let mut dle_input: &'static DleInput = &DleInput::NONE;
    let mut mpdu_info_b1_ofst: u32 = 0;
    let mut val32: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_get_dle_rsvd_qt_cfg(card, DLE_RSVD_QT_MPDU_INFO, &mut qt_cfg)?;
    if ret != 0 {
        return Ok(ret);
    }
    dle_input = card.mac.dle_info.dle_input;
    if *dle_input != DleInput::NONE {
        mpdu_info_b1_ofst = dle_input.mpdu_info_tbl_b0.wrapping_add(7) / 8;
    } else {
        mpdu_info_b1_ofst = MPDU_INFO_B1_OFST;
    }
    val32 = card.read(R_BE_TXPKTCTL_MPDUINFO_CFG)?;
    val32 = (val32 & !B_BE_MPDUINFO_PKTID_MASK)
        | (((qt_cfg.pktid as u32) << 16) & B_BE_MPDUINFO_PKTID_MASK);
    val32 =
        (val32 & !B_BE_MPDUINFO_B1_BADDR_MASK) | (mpdu_info_b1_ofst & B_BE_MPDUINFO_B1_BADDR_MASK);
    val32 |= B_BE_MPDUINFO_FEN;
    card.write(R_BE_TXPKTCTL_MPDUINFO_CFG, val32)?;
    Ok(0)
}

/// `is_qta_poh`
pub(crate) fn is_qta_poh<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    Ok(card.hci.kind == RTW89_HCI_TYPE_PCIE)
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

/// `rtw89_mac_chk_preload_allow`
pub(crate) fn mac_chk_preload_allow<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    if card.hci.kind != RTW89_HCI_TYPE_PCIE {
        return Ok(false);
    }
    Ok(false)
}

/// `rtw89_mac_get_dle_rsvd_qt_cfg`
pub(crate) fn mac_get_dle_rsvd_qt_cfg<L: Link>(
    card: &mut Card<L>,
    kind: u32,
    cfg: &mut MacDleRsvdQtCfg,
) -> Done<L, i32> {
    let rsvd_qt = card.mac.dle_info.rsvd_qt;
    match kind {
        DLE_RSVD_QT_MPDU_INFO => {
            cfg.pktid = card.mac.dle_info.ple_free_pg;
            cfg.pg_num = rsvd_qt.mpdu_info_tbl;
        }
        DLE_RSVD_QT_B0_CSI => {
            cfg.pktid =
                (card.mac.dle_info.ple_free_pg as u32 + rsvd_qt.mpdu_info_tbl as u32) as u16;
            cfg.pg_num = rsvd_qt.b0_csi;
        }
        DLE_RSVD_QT_B1_CSI => {
            cfg.pktid = ((card.mac.dle_info.ple_free_pg as u32 + rsvd_qt.mpdu_info_tbl as u32)
                + rsvd_qt.b0_csi as u32) as u16;
            cfg.pg_num = rsvd_qt.b1_csi;
        }
        DLE_RSVD_QT_B0_LMR => {
            cfg.pktid = (((card.mac.dle_info.ple_free_pg as u32 + rsvd_qt.mpdu_info_tbl as u32)
                + rsvd_qt.b0_csi as u32)
                + rsvd_qt.b1_csi as u32) as u16;
            cfg.pg_num = rsvd_qt.b0_lmr;
        }
        DLE_RSVD_QT_B1_LMR => {
            cfg.pktid = ((((card.mac.dle_info.ple_free_pg as u32 + rsvd_qt.mpdu_info_tbl as u32)
                + rsvd_qt.b0_csi as u32)
                + rsvd_qt.b1_csi as u32)
                + rsvd_qt.b0_lmr as u32) as u16;
            cfg.pg_num = rsvd_qt.b1_lmr;
        }
        DLE_RSVD_QT_B0_FTM => {
            cfg.pktid = (((((card.mac.dle_info.ple_free_pg as u32
                + rsvd_qt.mpdu_info_tbl as u32)
                + rsvd_qt.b0_csi as u32)
                + rsvd_qt.b1_csi as u32)
                + rsvd_qt.b0_lmr as u32)
                + rsvd_qt.b1_lmr as u32) as u16;
            cfg.pg_num = rsvd_qt.b0_ftm;
        }
        DLE_RSVD_QT_B1_FTM => {
            cfg.pktid = ((((((card.mac.dle_info.ple_free_pg as u32
                + rsvd_qt.mpdu_info_tbl as u32)
                + rsvd_qt.b0_csi as u32)
                + rsvd_qt.b1_csi as u32)
                + rsvd_qt.b0_lmr as u32)
                + rsvd_qt.b1_lmr as u32)
                + rsvd_qt.b0_ftm as u32) as u16;
            cfg.pg_num = rsvd_qt.b1_ftm;
        }
        _ => {
            return Ok(-22);
        }
    }
    cfg.size = cfg.pg_num as u32 * card.mac.dle_info.ple_pg_size as u32;
    Ok(0)
}

/// `rst_bacam_be`
pub(crate) fn rst_bacam<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let mut val: u32 = 0;
    let mut ret: i32 = 0;
    card.set(
        R_BE_RESPBA_CAM_CTRL,
        B_BE_BACAM_RST_MASK,
        S_BE_BACAM_RST_ALL,
    )?;
    ret = card.poll(1, 0x3e8, |card| {
        val = card.get(R_BE_RESPBA_CAM_CTRL, B_BE_BACAM_RST_MASK)?;
        Ok(val == S_BE_BACAM_RST_DONE)
    })?;
    Ok(ret)
}

/// `rtw89_mac_typ_fltr_opt_be`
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
            val = RX_FLTR_FRAME_DROP_BE;
        }
        RTW89_FWD_TO_HOST | RTW89_FWD_TO_WLAN_CPU => {
            val = RX_FLTR_FRAME_ACCEPT_BE;
        }
        _ => {
            return Ok(-22);
        }
    }
    match kind {
        RTW89_MGNT => {
            reg = card.by_band(R_BE_MGNT_FLTR, mac_idx);
        }
        RTW89_CTRL => {
            reg = card.by_band(R_BE_CTRL_FLTR, mac_idx);
        }
        RTW89_DATA => {
            reg = card.by_band(R_BE_DATA_FLTR, mac_idx);
        }
        _ => {
            return Ok(-22);
        }
    }
    card.write(reg, val)?;
    Ok(0)
}

/// `dbcc_bb_ctrl_be`
pub(crate) fn dbcc_bb_ctrl<L: Link>(card: &mut Card<L>, bb1_en: bool) -> Done<L, i32> {
    let set: u32 = B_BE_FEN_BB1PLAT_RSTB | B_BE_FEN_BB1_IP_RSTN;
    if bb1_en {
        card.on(R_BE_FEN_RST_ENABLE, set)?;
    } else {
        card.off(R_BE_FEN_RST_ENABLE, set)?;
    }
    Ok(0)
}

/// `rtw89_mac_dle_quota_change`
pub(crate) fn mac_dle_quota_change<L: Link>(
    card: &mut Card<L>,
    mode: u32,
    band1_en: bool,
) -> Done<L, i32> {
    let mac = card.chip.mac_def;
    let mut cfg: &'static DleMem = &DleMem::NONE;
    let cfg = card.room_for(mode);
    if dle_used_size(&cfg) != dle_expected_used_size(card, mode)? {
        return Ok(-22);
    }
    dle_quota_cfg(card, &cfg, 0xffff)?;
    Ok(dle_quota_change(card, band1_en)?)
}

/// `preload_init_be`
pub(crate) fn preload_init<L: Link>(card: &mut Card<L>, mac_idx: u8, mode: u32) -> Done<L, i32> {
    let chip = card.chip;
    let mut max_preld_size: u32 = 0;
    let mut min_rsvd_size: u32 = 0;
    let mut preld_acq: u8 = 0;
    let mut preld_miscq: u8 = 0;
    let mut val32: u32 = 0;
    let mut reg: u32 = 0;
    if !(chip.chip_id == RTL8922A || mac_chk_preload_allow(card)?) {
        return Ok(0);
    }
    max_preld_size = if mac_idx == 0 {
        PRELD_B0_ENT_NUM
    } else {
        PRELD_B1_ENT_NUM
    };
    if chip.chip_id == RTL8922D {
        max_preld_size = PRELD_B01_ENT_NUM_8922D;
    }
    max_preld_size = max_preld_size.wrapping_mul(PRELD_AMSDU_SIZE);
    min_rsvd_size = PRELD_NEXT_MIN_SIZE;
    reg = if mac_idx == 0 {
        R_BE_TXPKTCTL_B0_PRELD_CFG1
    } else {
        R_BE_TXPKTCTL_B1_PRELD_CFG1
    };
    val32 = card.read(reg)?;
    val32 = (val32 & !B_BE_B0_PRELD_NXT_TXENDWIN_MASK) | 0x100;
    val32 = (val32 & !B_BE_B0_PRELD_NXT_RSVMINSZ_MASK)
        | (min_rsvd_size & B_BE_B0_PRELD_NXT_RSVMINSZ_MASK);
    card.write(reg, val32)?;
    reg = if mac_idx == 0 {
        R_BE_TXPKTCTL_B0_PRELD_CFG0
    } else {
        R_BE_TXPKTCTL_B1_PRELD_CFG0
    };
    if chip.chip_id == RTL8922D {
        preld_acq = 1;
        preld_miscq = 1;
    } else {
        preld_acq = (if mac_idx == 0 {
            PRELD_B0_ACQ_ENT_NUM_8922A
        } else {
            PRELD_B1_ACQ_ENT_NUM_8922A
        }) as u8;
        preld_miscq = 2;
    }
    val32 = card.read(reg)?;
    val32 = (val32 & !B_BE_B0_PRELD_CAM_G0ENTNUM_MASK)
        | (preld_acq as u32 & B_BE_B0_PRELD_CAM_G0ENTNUM_MASK);
    val32 = (val32 & !B_BE_B0_PRELD_CAM_G1ENTNUM_MASK)
        | (((preld_miscq as u32) << 8) & B_BE_B0_PRELD_CAM_G1ENTNUM_MASK);
    val32 = (val32 & !B_BE_B0_PRELD_USEMAXSZ_MASK)
        | ((max_preld_size << 16) & B_BE_B0_PRELD_USEMAXSZ_MASK);
    val32 |= B_BE_B0_PRELD_FEN;
    card.write(reg, val32)?;
    Ok(0)
}

/// `tx_idle_poll_band_be`
pub(crate) fn tx_idle_poll_band<L: Link>(card: &mut Card<L>, mac_idx: u8) -> Done<L, i32> {
    let mut reg: u32 = 0;
    let mut val8: u8 = 0;
    let mut ret: i32 = 0;
    ret = mac_check_mac_en(card, mac_idx, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(ret);
    }
    reg = card.by_band(R_BE_PTCL_TX_CTN_SEL, mac_idx);
    ret = card.poll(0x1e, 0x101d0, |card| {
        val8 = card.read8(reg)?;
        Ok((val8 as u32 & B_BE_PTCL_BUSY) == 0)
    })?;
    Ok(ret)
}

/// `dle_quota_change_be`
pub(crate) fn dle_quota_change<L: Link>(card: &mut Card<L>, band1_en: bool) -> Done<L, i32> {
    let mut ret: i32 = 0;
    if band1_en {
        ret = dle_upd_qta_aval_page(card, DLE_CTRL_TYPE_PLE, PLE_QTAID_B0_TXPL)?;
        if ret != 0 {
            return Ok(ret);
        }
        ret = dle_upd_qta_aval_page(card, DLE_CTRL_TYPE_PLE, PLE_QTAID_CMAC0_RX)?;
        if ret != 0 {
            return Ok(ret);
        }
    } else {
        ret = dle_upd_qta_aval_page(card, DLE_CTRL_TYPE_PLE, PLE_QTAID_B1_TXPL)?;
        if ret != 0 {
            return Ok(ret);
        }
        ret = dle_upd_qta_aval_page(card, DLE_CTRL_TYPE_PLE, PLE_QTAID_CMAC1_RX)?;
        if ret != 0 {
            return Ok(ret);
        }
    }
    Ok(0)
}

/// `dle_upd_qta_aval_page_be`
pub(crate) fn dle_upd_qta_aval_page<L: Link>(
    card: &mut Card<L>,
    kind: u32,
    quota_id: u32,
) -> Done<L, i32> {
    let mut val: u32 = 0;
    if kind == DLE_CTRL_TYPE_WDE {
        card.set(R_BE_WDE_BUFMGN_CTL, B_BE_WDE_AVAL_UPD_QTAID_MASK, quota_id)?;
        card.on(R_BE_WDE_BUFMGN_CTL, B_BE_WDE_AVAL_UPD_REQ)?;
        return Ok(card.poll(1, 0x7d0, |card| {
            val = card.read(R_BE_WDE_BUFMGN_CTL)?;
            Ok((val & B_BE_WDE_AVAL_UPD_REQ) == 0)
        })?);
    } else if kind == DLE_CTRL_TYPE_PLE {
        card.set(R_BE_PLE_BUFMGN_CTL, B_BE_PLE_AVAL_UPD_QTAID_MASK, quota_id)?;
        card.on(R_BE_PLE_BUFMGN_CTL, B_BE_PLE_AVAL_UPD_REQ)?;
        return Ok(card.poll(1, 0x7d0, |card| {
            val = card.read(R_BE_PLE_BUFMGN_CTL)?;
            Ok((val & B_BE_PLE_AVAL_UPD_REQ) == 0)
        })?);
    }
    Ok(-22)
}

pub(crate) static FWDL_STATUS_MAP: [u8; 10] = [0, 1, 6, 7, 2, 3, 3, 4, 5, 5];

pub(crate) static MAC_GEN_BE: MacGenDef = MacGenDef {
    filter_model_addr: R_BE_FILTER_MODEL_ADDR,
    indir_access_addr: R_BE_INDIR_ACCESS_ENTRY,
    mem_base_addrs: &MAC_MEM_BASE_ADDRS,
    rx_fltr: R_BE_RX_FLTR_OPT,
    port_base: &PORT_BASE,
};

pub(crate) static MAC_MEM_BASE_ADDRS: [u32; 23] = [
    AXIDMA_BASE_ADDR_BE,
    SHARED_BUF_BASE_ADDR_BE,
    DMAC_TBL_BASE_ADDR_BE,
    SHCUT_MACHDR_BASE_ADDR_BE,
    STA_SCHED_BASE_ADDR_BE,
    RXPLD_FLTR_CAM_BASE_ADDR_BE,
    SEC_CAM_BASE_ADDR_BE,
    WOW_CAM_BASE_ADDR_BE,
    CMAC_TBL_BASE_ADDR_BE,
    ADDR_CAM_BASE_ADDR_BE,
    BA_CAM_BASE_ADDR_BE,
    BCN_IE_CAM0_BASE_ADDR_BE,
    BCN_IE_CAM1_BASE_ADDR_BE,
    TXD_FIFO_0_BASE_ADDR_BE,
    TXD_FIFO_1_BASE_ADDR_BE,
    TXDATA_FIFO_0_BASE_ADDR_BE,
    TXDATA_FIFO_1_BASE_ADDR_BE,
    CPU_LOCAL_BASE_ADDR_BE,
    BSSID_CAM_BASE_ADDR_BE,
    0,
    0,
    WD_PAGE_BASE_ADDR_BE,
    MLD_TBL_BASE_ADDR_BE,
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
    port_cfg: R_BE_PORT_CFG_P0,
    tbtt_prohib: R_BE_TBTT_PROHIB_P0,
    bcn_area: R_BE_BCN_AREA_P0,
    bcn_early: R_BE_BCNERLYINT_CFG_P0,
    tbtt_early: R_BE_TBTTERLYINT_CFG_P0,
    tbtt_agg: R_BE_TBTT_AGG_P0,
    bcn_space: R_BE_BCN_SPACE_CFG_P0,
    dtim_ctrl: R_BE_DTIM_CTRL_P0,
    bcn_cnt_tmr: R_BE_BCN_CNT_TMR_P0,
    md_tsft: R_BE_WMTX_MOREDATA_TSFT_STMP_CTL,
    bss_color: R_BE_PTCL_BSS_COLOR_0,
    mbssid: R_BE_MBSSID_CTRL,
    mbssid_drop: R_BE_MBSSID_DROP_0,
    bcn_psr_rpt: R_BE_BCN_PSR_RPT_P0,
    hiq_win: [
        R_BE_P0MB_HGQ_WINDOW_CFG_0,
        R_BE_PORT_HGQ_WINDOW_CFG,
        R_BE_PORT_HGQ_WINDOW_CFG + 1,
        R_BE_PORT_HGQ_WINDOW_CFG + 2,
        R_BE_PORT_HGQ_WINDOW_CFG + 3,
    ],
};
