// Made from `phy.h`, `core.h`, `util.h`, `phy.c`, `phy_be.c`
// of Linux `rtw89` by a small program that turns that C into Rust, a function at a time: the order of the registers, the waits and the sums are those of the guide, and each function says
// which one it was. It is not meant to be edited by hand.

// It keeps the shape of the C, also where Rust would say it in another way.
#![allow(unused, unreachable_code, clippy::all)]

use crate::card::{Card, Done};
use crate::link::Link;
use crate::mac_be;
use crate::names::*;
use crate::parts::*;

/// `rtw89_encode_chan_idx`
pub(crate) fn encode_chan_idx<L: Link>(
    card: &mut Card<L>,
    central_ch: u8,
    band: u8,
) -> Done<L, u8> {
    let mut chan_idx: u8 = 0;
    let mut last: u8 = 0;
    let mut first: u8 = 0;
    let mut idx: u8 = 0;
    match band as u32 {
        RTW89_BAND_2G => {
            chan_idx = (0 | (central_ch as u32 & RTW89_CH_OFFSET_MASK)) as u8;
            return Ok(chan_idx);
        }
        RTW89_BAND_5G => {
            first = 2;
            last = 5;
        }
        RTW89_BAND_6G => {
            first = 7;
            last = 0xe;
        }
        _ => {
            return Ok(0);
        }
    }
    idx = last;
    while idx >= first {
        if central_ch >= CH_BASE_TABLE[idx as usize] {
            break;
        }
        idx = (idx as i32 - 1) as u8;
    }
    if idx < first {
        return Ok(0);
    }
    chan_idx = ((((idx as u32) << 4) & RTW89_CH_BASE_IDX_MASK)
        | (((central_ch as i32 - CH_BASE_TABLE[idx as usize] as i32) >> 1) as u32
            & RTW89_CH_OFFSET_MASK)) as u8;
    Ok(chan_idx)
}

/// `rtw89_phy_env_monitor_init`
pub(crate) fn whole_phy_env_monitor_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    for k in 0..2 {
        card.bb.phy_idx = k as u32;
        phy_env_monitor_init(card)?;
    }
    card.bb.phy_idx = 0;
    Ok(())
}

/// `rtw89_physts_parsing_init`
pub(crate) fn whole_physts_parsing_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    physts_parsing_init(card, RTW89_PHY_0)?;
    physts_parsing_init(card, RTW89_PHY_1)?;
    Ok(())
}

/// `rtw89_phy_dig_init`
pub(crate) fn whole_phy_dig_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    for k in 0..2 {
        card.bb.phy_idx = k as u32;
        phy_dig_init(card)?;
    }
    card.bb.phy_idx = 0;
    Ok(())
}

/// `rtw89_phy_cfo_init`
pub(crate) fn phy_cfo_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.cfo_tracking.crystal_cap_default = (card.efuse.xtal_cap as u32 & B_AX_XTAL_SC_MASK) as u8;
    card.cfo_tracking.crystal_cap = card.cfo_tracking.crystal_cap_default;
    card.cfo_tracking.def_x_cap = card.cfo_tracking.crystal_cap;
    card.cfo_tracking.x_cap_ub =
        ((card.cfo_tracking.def_x_cap as u32 + CFO_BOUND) as i32).min(0x7f) as u8;
    card.cfo_tracking.x_cap_lb = (card.cfo_tracking.def_x_cap as i32 - 0x40).max(1) as u8;
    card.cfo_tracking.is_adjust = false;
    card.cfo_tracking.divergence_lock_en = false;
    card.cfo_tracking.x_cap_ofst = 0;
    card.cfo_tracking.lock_cnt = 0;
    card.cfo_tracking.rtw89_multi_cfo_mode = RTW89_TP_BASED_AVG_MODE;
    card.cfo_tracking.apply_compensation = false;
    card.cfo_tracking.residual_cfo_acc = 0;
    {
        let v142 = card.cfo_tracking.crystal_cap_default;
        phy_cfo_set_crystal_cap(card, v142, true)?
    };
    dcfo_comp_init(card)?;
    card.cfo_tracking.cfo_timer_ms = 0x7d0;
    card.cfo_tracking.cfo_trig_by_timer_en = false;
    card.cfo_tracking.phy_cfo_trk_cnt = 0;
    card.cfo_tracking.phy_cfo_status = RTW89_PHY_DCFO_STATE_NORMAL;
    card.cfo_tracking.cfo_ul_ofdma_acc_mode = RTW89_CFO_UL_OFDMA_ACC_ENABLE;
    Ok(())
}

/// `rtw89_phy_edcca_init`
pub(crate) fn whole_phy_edcca_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    for k in 0..2 {
        card.bb.phy_idx = k as u32;
        phy_edcca_init(card)?;
    }
    card.bb.phy_idx = 0;
    Ok(())
}

/// `rtw89_phy_preinit_rf_nctl_be`
pub(crate) fn phy_preinit_rf_nctl<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_GOTX_IQKDPK_C0, B_GOTX_IQKDPK, 3)?;
    card.bb_set(R_GOTX_IQKDPK_C1, B_GOTX_IQKDPK, 3)?;
    card.bb_set(R_IQKDPK_HC, B_IQKDPK_HC, 1)?;
    card.bb_set(R_CLK_GCK, B_CLK_GCK, 0xfffff)?;
    card.bb_set(R_IOQ_IQK_DPK, B_IOQ_IQK_DPK_CLKEN, 3)?;
    card.bb_set(R_IQK_DPK_RST, B_IQK_DPK_RST, 1)?;
    card.bb_set(R_IQK_DPK_PRST, B_IQK_DPK_PRST, 1)?;
    card.bb_set(R_IQK_DPK_PRST_C1, B_IQK_DPK_PRST, 1)?;
    card.bb_set(R_TXRFC, B_TXRFC_RST, 1)?;
    card.bb_set(R_IQK_DPK_RST_C1, B_IQK_DPK_RST, 1)?;
    card.bb_set(R_TXRFC_C1, B_TXRFC_RST, 1)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, B_RX_CFIR_PATH_EN, 1)?;
    card.bb_set(R_TX_COLLISION_T2R_ST, B_RX_CFIR_PATH, 3)?;
    phy_preinit_rf_nctl_check(card)?;
    Ok(())
}

/// `rtw89_phy_bb_wrap_init_be`
pub(crate) fn whole_phy_bb_wrap_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    phy_bb_wrap_init(card, RTW89_MAC_0)?;
    phy_bb_wrap_init(card, RTW89_MAC_1)?;
    Ok(())
}

/// `rtw89_phy_ch_info_init_be`
pub(crate) fn phy_ch_info_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb_set(R_CHINFO_SEG, B_CHINFO_SEG_LEN, 0)?;
    card.bb_set(R_CHINFO_SEG, B_CHINFO_SEG, 0xf)?;
    card.bb_set(R_CHINFO_DATA, B_CHINFO_DATA_BITMAP, 1)?;
    phy_set_phy_regs(card, R_CHINFO_ELM_SRC, B_CHINFO_ELM_BITMAP, 0x40303)?;
    phy_set_phy_regs(card, R_CHINFO_ELM_SRC, B_CHINFO_SRC, 0)?;
    phy_set_phy_regs(card, R_CHINFO_TYPE_SCAL, B_CHINFO_TYPE, 3)?;
    phy_set_phy_regs(card, R_CHINFO_TYPE_SCAL, B_CHINFO_SCAL, 0)?;
    Ok(())
}

/// `__rtw89_phy_dig`
pub(crate) fn phy_dig<L: Link>(card: &mut Card<L>) -> Done<L> {
    let is_linked: bool = card.total_sta_assoc > 0;
    let mut mode: u32 = 0;
    if card.bb.dig.bypass_dig {
        card.bb.dig.bypass_dig = false;
        return Ok(());
    }
    phy_dig_update_rssi_info(card)?;
    mode = 0;
    if mode == RTW89_ENTITY_MODE_MCC {
        return Ok(());
    }
    if card.bb.dig.pause_dig {
        return Ok(());
    }
    if !card.bb.dig.is_linked_pre && is_linked {
        phy_dig_update_para(card)?;
        card.bb.dig.igi_fa_rssi = card.bb.dig.igi_rssi;
    } else if card.bb.dig.is_linked_pre && !is_linked {
        phy_dig_update_para(card)?;
        card.bb.dig.igi_fa_rssi = card.bb.dig.igi_rssi;
    }
    card.bb.dig.is_linked_pre = is_linked;
    phy_cal_igi_fa_rssi(card, is_linked)?;
    phy_dig_config_igi(card)?;
    {
        let v143 = card.bb.dig.igi_fa_rssi;
        let v144 = card.bb.dig.dyn_pd_th_en;
        whole_phy_dig_dyn_pd_th(card, v143, v144)?
    };
    if card.bb.dig.dyn_pd_th_en && card.bb.dig.igi_fa_rssi > card.bb.dig.dyn_pd_th_max {
        phy_dig_sdagc_follow_pagc_config(card, true)?;
    } else {
        phy_dig_sdagc_follow_pagc_config(card, false)?;
    }
    Ok(())
}

/// `rtw89_phy_cfo_parse`
pub(crate) fn phy_cfo_parse<L: Link>(
    card: &mut Card<L>,
    cfo_val: i16,
    phy_ppdu: &RxPhyPpdu,
) -> Done<L> {
    let macid: u8 = phy_ppdu.mac_id;
    if macid >= 0x40 {
        return Ok(());
    }
    card.cfo_tracking.cfo_tail[macid as usize] =
        card.cfo_tracking.cfo_tail[macid as usize].wrapping_add(cfo_val as i32);
    card.cfo_tracking.cfo_cnt[macid as usize] =
        (card.cfo_tracking.cfo_cnt[macid as usize] as u32 + 1) as u16;
    card.cfo_tracking.packet_count = card.cfo_tracking.packet_count.wrapping_add(1);
    Ok(())
}

/// `rtw89_phy_cfo_track`
pub(crate) fn phy_cfo_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut is_ul_ofdma: bool = false;
    let mut ofdma_acc_en: bool = false;
    if card.stats.rx_tf_periodic > CFO_TF_CNT_TH {
        is_ul_ofdma = true;
    }
    if card.cfo_tracking.cfo_ul_ofdma_acc_mode == RTW89_CFO_UL_OFDMA_ACC_ENABLE && is_ul_ofdma {
        ofdma_acc_en = true;
    }
    match card.cfo_tracking.phy_cfo_status {
        RTW89_PHY_DCFO_STATE_NORMAL => {
            if card.stats.tx_throughput >= CFO_TP_UPPER {
                card.cfo_tracking.phy_cfo_status = RTW89_PHY_DCFO_STATE_ENHANCE;
                card.cfo_tracking.cfo_trig_by_timer_en = true;
                card.cfo_tracking.cfo_timer_ms = 0xfa;
            }
        }
        RTW89_PHY_DCFO_STATE_ENHANCE => {
            if card.stats.tx_throughput <= CFO_TP_LOWER {
                card.cfo_tracking.phy_cfo_status = RTW89_PHY_DCFO_STATE_NORMAL;
            } else if ofdma_acc_en && card.cfo_tracking.phy_cfo_trk_cnt >= 0xf {
                card.cfo_tracking.phy_cfo_status = RTW89_PHY_DCFO_STATE_HOLD;
            } else {
                card.cfo_tracking.phy_cfo_trk_cnt =
                    (card.cfo_tracking.phy_cfo_trk_cnt as u32 + 1) as u8;
            }
            if card.cfo_tracking.phy_cfo_status == RTW89_PHY_DCFO_STATE_NORMAL {
                card.cfo_tracking.phy_cfo_trk_cnt = 0;
                card.cfo_tracking.cfo_trig_by_timer_en = false;
            }
        }
        RTW89_PHY_DCFO_STATE_HOLD => {
            if card.stats.tx_throughput <= CFO_TP_LOWER {
                card.cfo_tracking.phy_cfo_status = RTW89_PHY_DCFO_STATE_NORMAL;
                card.cfo_tracking.phy_cfo_trk_cnt = 0;
                card.cfo_tracking.cfo_trig_by_timer_en = false;
            } else {
                card.cfo_tracking.phy_cfo_trk_cnt =
                    (card.cfo_tracking.phy_cfo_trk_cnt as u32 + 1) as u8;
            }
        }
        _ => {
            card.cfo_tracking.phy_cfo_status = RTW89_PHY_DCFO_STATE_NORMAL;
            card.cfo_tracking.phy_cfo_trk_cnt = 0;
        }
    }
    if card.cfo_tracking.cfo_trig_by_timer_en {
        return Ok(());
    }
    phy_cfo_dm(card)?;
    Ok(())
}

/// `rtw89_phy_config_edcca`
pub(crate) fn phy_config_edcca<L: Link>(card: &mut Card<L>, scan: bool) -> Done<L> {
    let edcca_regs = card.chip.edcca_regs;
    if scan {
        card.bb.edcca_bak.a = card.bb_get_at(
            edcca_regs.edcca_level,
            edcca_regs.edcca_mask,
            card.bb.phy_idx as u8,
        )? as u8;
        card.bb.edcca_bak.p = card.bb_get_at(
            edcca_regs.edcca_level,
            edcca_regs.edcca_p_mask,
            card.bb.phy_idx as u8,
        )? as u8;
        card.bb.edcca_bak.ppdu = card.bb_get_at(
            edcca_regs.ppdu_level,
            edcca_regs.ppdu_mask,
            card.bb.phy_idx as u8,
        )? as u8;
        card.bb_set_at(
            edcca_regs.edcca_level,
            edcca_regs.edcca_mask,
            EDCCA_MAX,
            card.bb.phy_idx as u8,
        )?;
        card.bb_set_at(
            edcca_regs.edcca_level,
            edcca_regs.edcca_p_mask,
            EDCCA_MAX,
            card.bb.phy_idx as u8,
        )?;
        card.bb_set_at(
            edcca_regs.ppdu_level,
            edcca_regs.ppdu_mask,
            EDCCA_MAX,
            card.bb.phy_idx as u8,
        )?;
    } else {
        card.bb_set_at(
            edcca_regs.edcca_level,
            edcca_regs.edcca_mask,
            card.bb.edcca_bak.a as u32,
            card.bb.phy_idx as u8,
        )?;
        card.bb_set_at(
            edcca_regs.edcca_level,
            edcca_regs.edcca_p_mask,
            card.bb.edcca_bak.p as u32,
            card.bb.phy_idx as u8,
        )?;
        card.bb_set_at(
            edcca_regs.ppdu_level,
            edcca_regs.ppdu_mask,
            card.bb.edcca_bak.ppdu as u32,
            card.bb.phy_idx as u8,
        )?;
    }
    Ok(())
}

/// `rtw89_phy_dig_suspend`
pub(crate) fn phy_dig_suspend<L: Link>(card: &mut Card<L>) -> Done<L> {
    phy_dig_ctrl(card, true, false)?;
    Ok(())
}

/// `rtw89_phy_dig_resume`
pub(crate) fn phy_dig_resume<L: Link>(card: &mut Card<L>, restore: bool) -> Done<L> {
    phy_dig_ctrl(card, false, restore)?;
    Ok(())
}

/// `rtw89_phy_edcca_track`
pub(crate) fn whole_phy_edcca_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    if (card.hal.disabled_dm_bitmap & 1) != 0 {
        return Ok(());
    }
    phy_edcca_track(card)?;
    Ok(())
}

/// `rtw89_phy_ifs_clm_get_result`
pub(crate) fn phy_ifs_clm_get_result<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    if card.bb_get_at(
        ccx.ifs_total_addr,
        ccx.ifs_cnt_done_mask,
        card.bb.phy_idx as u8,
    )? == 0
    {
        return Ok(false);
    }
    card.bb.env_monitor.ifs_clm_tx = card.bb_get_at(
        ccx.ifs_clm_tx_cnt_addr,
        ccx.ifs_clm_tx_cnt_msk,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_edcca_excl_cca = card.bb_get_at(
        ccx.ifs_clm_tx_cnt_addr,
        ccx.ifs_clm_edcca_excl_cca_fa_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_cckcca_excl_fa = card.bb_get_at(
        ccx.ifs_clm_cca_addr,
        ccx.ifs_clm_cckcca_excl_fa_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_ofdmcca_excl_fa = card.bb_get_at(
        ccx.ifs_clm_cca_addr,
        ccx.ifs_clm_ofdmcca_excl_fa_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_cckfa = card.bb_get_at(
        ccx.ifs_clm_fa_addr,
        ccx.ifs_clm_cck_fa_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_ofdmfa = card.bb_get_at(
        ccx.ifs_clm_fa_addr,
        ccx.ifs_clm_ofdm_fa_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_his[0] =
        card.bb_get_at(ccx.ifs_his_addr, ccx.ifs_t1_his_mask, card.bb.phy_idx as u8)? as u16;
    card.bb.env_monitor.ifs_clm_his[1] =
        card.bb_get_at(ccx.ifs_his_addr, ccx.ifs_t2_his_mask, card.bb.phy_idx as u8)? as u16;
    card.bb.env_monitor.ifs_clm_his[2] = card.bb_get_at(
        ccx.ifs_his_addr2,
        ccx.ifs_t3_his_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_his[3] = card.bb_get_at(
        ccx.ifs_his_addr2,
        ccx.ifs_t4_his_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_avg[0] = card.bb_get_at(
        ccx.ifs_avg_l_addr,
        ccx.ifs_t1_avg_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_avg[1] = card.bb_get_at(
        ccx.ifs_avg_l_addr,
        ccx.ifs_t2_avg_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_avg[2] = card.bb_get_at(
        ccx.ifs_avg_h_addr,
        ccx.ifs_t3_avg_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_avg[3] = card.bb_get_at(
        ccx.ifs_avg_h_addr,
        ccx.ifs_t4_avg_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_cca[0] = card.bb_get_at(
        ccx.ifs_cca_l_addr,
        ccx.ifs_t1_cca_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_cca[1] = card.bb_get_at(
        ccx.ifs_cca_l_addr,
        ccx.ifs_t2_cca_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_cca[2] = card.bb_get_at(
        ccx.ifs_cca_h_addr,
        ccx.ifs_t3_cca_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_cca[3] = card.bb_get_at(
        ccx.ifs_cca_h_addr,
        ccx.ifs_t4_cca_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    card.bb.env_monitor.ifs_clm_total_ifs = card.bb_get_at(
        ccx.ifs_total_addr,
        ccx.ifs_total_mask,
        card.bb.phy_idx as u8,
    )? as u16;
    phy_ifs_clm_get_utility(card)?;
    Ok(true)
}

/// `rtw89_phy_ccx_racing_release`
pub(crate) fn phy_ccx_racing_release<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb.env_monitor.ccx_ongoing = false;
    card.bb.env_monitor.ccx_rac_lv = 0;
    card.bb.env_monitor.ifs_clm_app = RTW89_IFS_CLM_BACKGROUND;
    Ok(())
}

/// `rtw89_phy_ifs_clm_set`
pub(crate) fn phy_ifs_clm_set<L: Link>(card: &mut Card<L>, para: &CcxParaInfo) -> Done<L, i32> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    let mut period: u32 = 0;
    let mut unit_idx: u32 = 0;
    if para.mntr_time == 0 {
        return Ok(-22);
    }
    if phy_ccx_racing_ctrl(card, para.rac_lv)? != 0 {
        return Ok(-22);
    }
    if para.mntr_time != card.bb.env_monitor.ifs_clm_mntr_time {
        phy_ccx_ms_to_period_unit(card, para.mntr_time, &mut period, &mut unit_idx)?;
        card.bb_set_at(
            ccx.ifs_cnt_addr,
            ccx.ifs_clm_period_mask,
            period,
            card.bb.phy_idx as u8,
        )?;
        card.bb_set_at(
            ccx.ifs_cnt_addr,
            ccx.ifs_clm_cnt_unit_mask,
            unit_idx,
            card.bb.phy_idx as u8,
        )?;
        card.bb.env_monitor.ifs_clm_mntr_time = para.mntr_time;
        card.bb.env_monitor.ccx_period = period as u16;
        card.bb.env_monitor.ccx_unit_idx = unit_idx as u8;
    }
    if phy_ifs_clm_th_update_check(card, para)? {
        card.bb.env_monitor.ifs_clm_app = para.ifs_clm_app;
        phy_ifs_clm_set_th_reg(card)?;
    }
    Ok(0)
}

/// `rtw89_phy_ccx_trigger`
pub(crate) fn phy_ccx_trigger<L: Link>(card: &mut Card<L>, sel: u8) -> Done<L> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    card.bb_set_at(
        ccx.ifs_cnt_addr,
        ccx.ifs_clm_cnt_clear_mask,
        0,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.setting_addr,
        ccx.measurement_trig_mask,
        0,
        card.bb.phy_idx as u8,
    )?;
    if (sel as u32 & RTW89_PHY_ENV_MON_NHM) != 0 {
        card.bb_off_at(ccx.nhm_config, ccx.nhm_en_mask, card.bb.phy_idx as u8)?;
    }
    card.bb_set_at(
        ccx.ifs_cnt_addr,
        ccx.ifs_clm_cnt_clear_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.setting_addr,
        ccx.measurement_trig_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    if (sel as u32 & RTW89_PHY_ENV_MON_NHM) != 0 {
        card.bb_on_at(ccx.nhm_config, ccx.nhm_en_mask, card.bb.phy_idx as u8)?;
    }
    card.bb.env_monitor.ccx_ongoing = true;
    Ok(())
}

/// `rtw89_phy_nhm_setting_init`
pub(crate) fn whole_phy_nhm_setting_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let chip = card.chip;
    if !chip.support_noise {
        return Ok(());
    }
    phy_nhm_setting_init(card)?;
    Ok(())
}

/// `rtw89_chan_get`
pub(crate) fn chan_get<L: Link>(card: &mut Card<L>, idx: u32) -> Done<L, &Chan> {
    Ok(&card.hal.chanctx[idx as usize].chan)
}

/// `rtw89_is_mlo_1_1`
pub(crate) fn is_mlo_1_1<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    match card.mlo_dbcc_mode {
        MLO_1_PLUS_1_1RF | MLO_1_PLUS_1_2RF | DBCC_LEGACY => {
            return Ok(true);
        }
        _ => {
            return Ok(false);
        }
    }
    Ok(false)
}

/// `rtw89_phy_get_kpath`
pub(crate) fn phy_get_kpath<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L, u32> {
    match card.mlo_dbcc_mode {
        MLO_1_PLUS_1_1RF => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_A);
            } else {
                return Ok(RF_B);
            }
        }
        MLO_1_PLUS_1_2RF => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_A);
            } else {
                return Ok(RF_D);
            }
        }
        MLO_0_PLUS_2_1RF | MLO_2_PLUS_0_1RF => {
            return Ok(RF_AB);
        }
        _ => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_AB);
            } else {
                return Ok(RF_CD);
            }
        }
    }
    Ok(0)
}

/// `rtw89_phy_get_syn_sel`
pub(crate) fn phy_get_syn_sel<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L, u32> {
    match card.mlo_dbcc_mode {
        MLO_1_PLUS_1_1RF => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_PATH_A);
            } else {
                return Ok(RF_PATH_B);
            }
        }
        MLO_1_PLUS_1_2RF => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_PATH_A);
            } else {
                return Ok(RF_PATH_D);
            }
        }
        MLO_0_PLUS_2_1RF | MLO_2_PLUS_0_1RF => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_PATH_A);
            } else {
                return Ok(RF_PATH_B);
            }
        }
        _ => {
            if phy_idx == RTW89_PHY_0 {
                return Ok(RF_PATH_A);
            } else {
                return Ok(RF_PATH_C);
            }
        }
    }
    Ok(0)
}

/// `rtw89_phy_get_txsb`
pub(crate) fn phy_get_txsb<L: Link>(card: &mut Card<L>, chan: &Chan, dbw: u32) -> Done<L, u8> {
    let cbw: u32 = chan.band_width;
    let pri_ch: u8 = chan.primary_channel;
    let central_ch: u8 = chan.channel;
    let mut txsb_idx: u8 = 0;
    if cbw == dbw || cbw == RTW89_CHANNEL_WIDTH_20 {
        return Ok(txsb_idx);
    }
    match cbw {
        RTW89_CHANNEL_WIDTH_40 => {
            txsb_idx = (if pri_ch > central_ch { 1 } else { 0 }) as u8;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            if dbw == RTW89_CHANNEL_WIDTH_20 {
                txsb_idx = (((pri_ch as i32 - central_ch as i32) + 6) / 4) as u8;
            } else {
                txsb_idx = (if pri_ch > central_ch { 1 } else { 0 }) as u8;
            }
        }
        RTW89_CHANNEL_WIDTH_160 => {
            if dbw == RTW89_CHANNEL_WIDTH_20 {
                txsb_idx = (((pri_ch as i32 - central_ch as i32) + 0xe) / 4) as u8;
            } else if dbw == RTW89_CHANNEL_WIDTH_40 {
                txsb_idx = (((pri_ch as i32 - central_ch as i32) + 0xc) / 8) as u8;
            } else {
                txsb_idx = (if pri_ch > central_ch { 1 } else { 0 }) as u8;
            }
        }
        RTW89_CHANNEL_WIDTH_320 => {
            if dbw == RTW89_CHANNEL_WIDTH_20 {
                txsb_idx = (((pri_ch as i32 - central_ch as i32) + 0x1e) / 4) as u8;
            } else if dbw == RTW89_CHANNEL_WIDTH_40 {
                txsb_idx = (((pri_ch as i32 - central_ch as i32) + 0x1c) / 8) as u8;
            } else if dbw == RTW89_CHANNEL_WIDTH_80 {
                txsb_idx = (((pri_ch as i32 - central_ch as i32) + 0x18) / 0x10) as u8;
            } else {
                txsb_idx = (if pri_ch > central_ch { 1 } else { 0 }) as u8;
            }
        }
        _ => {}
    }
    Ok(txsb_idx)
}

/// `rtw89_phy_set_phy_regs`
pub(crate) fn phy_set_phy_regs<L: Link>(
    card: &mut Card<L>,
    addr: u32,
    mask: u32,
    val: u32,
) -> Done<L> {
    card.bb_set_at(addr, mask, val, 0)?;
    card.bb_set_at(addr, mask, val, 1)?;
    Ok(())
}

/// `rtw89_phy_txpwr_bb_to_rf`
pub(crate) fn phy_txpwr_bb_to_rf<L: Link>(card: &mut Card<L>, txpwr_bb: i8) -> Done<L, i8> {
    let chip = card.chip;
    Ok((txpwr_bb as i32)
        .wrapping_shr((chip.txpwr_factor_bb as i32 - chip.txpwr_factor_rf as i32) as u32)
        as i8)
}

/// `rtw89_phy_txpwr_mac_to_rf`
pub(crate) fn phy_txpwr_mac_to_rf<L: Link>(card: &mut Card<L>, txpwr_mac: i8) -> Done<L, i16> {
    let chip = card.chip;
    Ok((txpwr_mac as i32)
        .wrapping_shl((chip.txpwr_factor_rf as i32 - chip.txpwr_factor_mac as i32) as u32)
        as i16)
}

/// `rtw89_subband_to_gain_band_be`
pub(crate) fn subband_to_gain_band(subband: u32) -> u32 {
    match subband {
        RTW89_CH_5G_BAND_1 => {
            return RTW89_BB_GAIN_BAND_5G_L_BE;
        }
        RTW89_CH_5G_BAND_3 => {
            return RTW89_BB_GAIN_BAND_5G_M_BE;
        }
        RTW89_CH_5G_BAND_4 => {
            return RTW89_BB_GAIN_BAND_5G_H_BE;
        }
        RTW89_CH_6G_BAND_IDX0 => {
            return RTW89_BB_GAIN_BAND_6G_L0_BE;
        }
        RTW89_CH_6G_BAND_IDX1 => {
            return RTW89_BB_GAIN_BAND_6G_L1_BE;
        }
        RTW89_CH_6G_BAND_IDX2 => {
            return RTW89_BB_GAIN_BAND_6G_M0_BE;
        }
        RTW89_CH_6G_BAND_IDX3 => {
            return RTW89_BB_GAIN_BAND_6G_M1_BE;
        }
        RTW89_CH_6G_BAND_IDX4 => {
            return RTW89_BB_GAIN_BAND_6G_H0_BE;
        }
        RTW89_CH_6G_BAND_IDX5 => {
            return RTW89_BB_GAIN_BAND_6G_H1_BE;
        }
        RTW89_CH_6G_BAND_IDX6 => {
            return RTW89_BB_GAIN_BAND_6G_UH0_BE;
        }
        RTW89_CH_6G_BAND_IDX7 => {
            return RTW89_BB_GAIN_BAND_6G_UH1_BE;
        }
        _ => {
            return RTW89_BB_GAIN_BAND_2G_BE;
        }
    }
}

/// `rtw89_subband_to_gain_offset_band_of_ofdm`
pub(crate) fn subband_to_gain_offset_band_of_ofdm(subband: u32) -> u32 {
    match subband {
        RTW89_CH_5G_BAND_1 => {
            return RTW89_GAIN_OFFSET_5G_LOW;
        }
        RTW89_CH_5G_BAND_3 => {
            return RTW89_GAIN_OFFSET_5G_MID;
        }
        RTW89_CH_5G_BAND_4 => {
            return RTW89_GAIN_OFFSET_5G_HIGH;
        }
        RTW89_CH_6G_BAND_IDX0 => {
            return RTW89_GAIN_OFFSET_6G_L0;
        }
        RTW89_CH_6G_BAND_IDX1 => {
            return RTW89_GAIN_OFFSET_6G_L1;
        }
        RTW89_CH_6G_BAND_IDX2 => {
            return RTW89_GAIN_OFFSET_6G_M0;
        }
        RTW89_CH_6G_BAND_IDX3 => {
            return RTW89_GAIN_OFFSET_6G_M1;
        }
        RTW89_CH_6G_BAND_IDX4 => {
            return RTW89_GAIN_OFFSET_6G_H0;
        }
        RTW89_CH_6G_BAND_IDX5 => {
            return RTW89_GAIN_OFFSET_6G_H1;
        }
        RTW89_CH_6G_BAND_IDX6 => {
            return RTW89_GAIN_OFFSET_6G_UH0;
        }
        RTW89_CH_6G_BAND_IDX7 => {
            return RTW89_GAIN_OFFSET_6G_UH1;
        }
        _ => {
            return RTW89_GAIN_OFFSET_2G_OFDM;
        }
    }
}

/// `s32_div_u32_round_closest`
pub(crate) fn s32_div_u32_round_closest(dividend: i32, divisor: u32) -> i32 {
    let mut rest: i32 = 0;
    s32_div_u32_round_down(
        (dividend as u32).wrapping_add(divisor / 2) as i32,
        divisor,
        &mut rest,
    )
}

/// `s32_div_u32_round_down`
pub(crate) fn s32_div_u32_round_down(dividend: i32, divisor: u32, remainder: &mut i32) -> i32 {
    let i_divisor: i32 = divisor as i32;
    let mut i_remainder: i32 = 0;
    let mut quotient: i32 = 0;
    quotient = dividend.checked_div(i_divisor).unwrap_or(0);
    i_remainder = dividend.checked_rem(i_divisor).unwrap_or(0);
    if i_remainder < 0 {
        quotient = quotient.wrapping_sub(1);
        i_remainder = i_remainder.wrapping_add(i_divisor);
    }
    *remainder = i_remainder;
    quotient
}

/// `rtw89_get_active_phy_bitmap`
pub(crate) fn get_active_phy_bitmap<L: Link>(card: &mut Card<L>) -> Done<L, u8> {
    match card.mlo_dbcc_mode {
        MLO_0_PLUS_2_1RF | MLO_0_PLUS_2_2RF => {
            return Ok(2);
        }
        MLO_1_PLUS_1_1RF | MLO_1_PLUS_1_2RF | MLO_2_PLUS_2_2RF | DBCC_LEGACY => {
            return Ok(3);
        }
        _ => {
            return Ok(1);
        }
    }
    Ok(0)
}

/// `__rtw89_phy_env_monitor_init`
pub(crate) fn phy_env_monitor_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    phy_ccx_top_setting_init(card)?;
    phy_ifs_clm_setting_init(card)?;
    Ok(())
}

/// `__rtw89_physts_parsing_init`
pub(crate) fn physts_parsing_init<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let phy = card.chip.phy_def;
    let chip = card.chip;
    let mut monitor_mode_mu_ies: u32 = 0;
    let mut monitor_mode_su_ies: u32 = 0;
    let mut val: u32 = 0;
    physts_enable_fail_report(card, false, phy_idx)?;
    physts_enable_hdr_2(card, phy_idx)?;
    for i in 0..17 {
        if i == 9 || (i == 0x10 && chip.chip_gen == RTW89_CHIP_AX) {
            continue;
        }
        val = physts_get_ie_bitmap(card, i as u32, phy_idx)?;
        if i == 6 || i == 7 {
            val |= 0x2000;
            val |= monitor_mode_mu_ies;
        } else if i == 0xa {
            val |= 0x2002;
        } else if i >= 0xb {
            val &= 0xffffff0f;
            if i == 0xb {
                val |= 2;
            } else if i >= 0xd {
                val |= 0x100000;
            }
        }
        if i == 0xf || i == 0xe {
            val |= monitor_mode_su_ies;
        }
        physts_set_ie_bitmap(card, i as u32, val, phy_idx)?;
    }
    Ok(())
}

/// `__rtw89_phy_dig_init`
pub(crate) fn phy_dig_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    phy_dig_update_gain_para(card)?;
    phy_dig_reset(card)?;
    Ok(())
}

/// `rtw89_dcfo_comp_init`
pub(crate) fn dcfo_comp_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let chip = card.chip;
    let cfo = phy.cfo;
    phy_set_phy_regs(card, cfo.comp_seg0, cfo.valid_0_mask, 1)?;
    phy_set_phy_regs(card, cfo.comp, cfo.weighting_mask, 8)?;
    if chip.chip_gen == RTW89_CHIP_AX {
        if chip.cfo_hw_comp {
            card.set(R_AX_PWR_UL_CTRL2, B_AX_PWR_UL_CFO_MASK, 6)?;
        } else {
            phy_set_phy_regs(card, R_DCFO, B_DCFO, 1)?;
            card.off(R_AX_PWR_UL_CTRL2, B_AX_PWR_UL_CFO_MASK)?;
        }
    }
    Ok(())
}

/// `rtw89_phy_cfo_set_crystal_cap`
pub(crate) fn phy_cfo_set_crystal_cap<L: Link>(
    card: &mut Card<L>,
    crystal_cap: u8,
    force: bool,
) -> Done<L> {
    let chip = card.chip;
    let mut sc_xi_val: u8 = 0;
    let mut sc_xo_val: u8 = 0;
    if !force && card.cfo_tracking.crystal_cap == crystal_cap {
        return Ok(());
    }
    if chip.chip_id == RTL8852A || chip.chip_id == RTL8851B {
        phy_cfo_set_xcap_reg(card, true, crystal_cap)?;
        phy_cfo_set_xcap_reg(card, false, crystal_cap)?;
        sc_xo_val = phy_cfo_get_xcap_reg(card, true)?;
        sc_xi_val = phy_cfo_get_xcap_reg(card, false)?;
    } else {
        card.side_set(5, crystal_cap, 0xff)?;
        card.side_set(4, crystal_cap, 0xff)?;
        card.side_get(5, &mut sc_xo_val)?;
        card.side_get(4, &mut sc_xi_val)?;
    }
    card.cfo_tracking.crystal_cap = sc_xi_val;
    card.cfo_tracking.x_cap_ofst =
        (card.cfo_tracking.crystal_cap as i32 - card.cfo_tracking.def_x_cap as i32) as i8;
    Ok(())
}

/// `__rtw89_phy_edcca_init`
pub(crate) fn phy_edcca_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let edcca_regs = card.chip.edcca_regs;
    card.bb.edcca_bak = EdccaBak::NONE;
    if card.hal.cv == 0 {
        phy_set_phy_regs(card, R_TXGATING, B_TXGATING_EN, 0)?;
        phy_set_phy_regs(card, R_CTLTOP, B_CTLTOP_VAL, 2)?;
        phy_set_phy_regs(card, R_CTLTOP, B_CTLTOP_ON, 1)?;
        phy_set_phy_regs(card, R_SPOOF_CG, B_SPOOF_CG_EN, 0)?;
        phy_set_phy_regs(card, R_DFS_FFT_CG, B_DFS_CG_EN, 0)?;
        phy_set_phy_regs(card, R_DFS_FFT_CG, B_DFS_FFT_EN, 0)?;
        phy_set_phy_regs(card, R_SEGSND, B_SEGSND_EN, 0)?;
        phy_set_phy_regs(card, R_SEGSND, B_SEGSND_EN, 1)?;
        phy_set_phy_regs(card, R_DFS_FFT_CG, B_DFS_FFT_EN, 1)?;
    }
    card.bb_set_at(
        edcca_regs.tx_collision_t2r_st,
        edcca_regs.tx_collision_t2r_st_mask,
        0x29,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_preinit_rf_nctl_check_be`
pub(crate) fn phy_preinit_rf_nctl_check<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let nctl = phy.nctl;
    let mut val: u32 = 0;
    card.bb_write(nctl.cfg, B_NCTL_CHK_EN)?;
    for poll in 0..10000 {
        card.bb_write(nctl.rw, B_NCTL_CHECK)?;
        card.wait(0xa)?;
        val = card.bb_read(nctl.rw)?;
        if val == B_NCTL_CHECK {
            return Ok(());
        }
    }
    Ok(())
}

/// `__rtw89_phy_bb_wrap_init_be`
pub(crate) fn phy_bb_wrap_init<L: Link>(card: &mut Card<L>, mac_idx: u32) -> Done<L> {
    phy_bb_wrap_tx_path_by_macid_init(card)?;
    phy_bb_wrap_pwr_by_macid_init(card)?;
    phy_bb_wrap_tpu_set_all(card, mac_idx)?;
    phy_bb_wrap_force_cr_init(card, mac_idx)?;
    phy_bb_wrap_ftm_init(card, mac_idx)?;
    phy_bb_wrap_listen_path_en_init(card)?;
    phy_bb_wrap_ul_pwr(card)?;
    Ok(())
}

/// `rtw89_phy_cal_igi_fa_rssi`
pub(crate) fn phy_cal_igi_fa_rssi<L: Link>(card: &mut Card<L>, is_linked: bool) -> Done<L> {
    let mut igi_min: u8 = 0;
    phy_dig_igi_offset_by_env(card)?;
    igi_min = (card.bb.dig.igi_rssi as i32 - 0xa).max(0) as u8;
    card.bb.dig.dyn_igi_max =
        (igi_min as u32 + IGI_OFFSET_MAX).min(IGI_MAX_PERFORMANCE_MODE as u32) as u8;
    card.bb.dig.dyn_igi_min = igi_min.max(0xc);
    if card.bb.dig.dyn_igi_max >= card.bb.dig.dyn_igi_min {
        card.bb.dig.igi_fa_rssi =
            (card.bb.dig.igi_fa_rssi as u32 + card.bb.dig.fa_rssi_ofst as u32) as u8;
        card.bb.dig.igi_fa_rssi = card
            .bb
            .dig
            .igi_fa_rssi
            .clamp(card.bb.dig.dyn_igi_min, card.bb.dig.dyn_igi_max);
    } else {
        card.bb.dig.igi_fa_rssi = card.bb.dig.dyn_igi_max;
    }
    phy_dig_diag(card, is_linked)?;
    Ok(())
}

/// `rtw89_phy_dig_config_igi`
pub(crate) fn phy_dig_config_igi<L: Link>(card: &mut Card<L>) -> Done<L> {
    if !card.hal.support_igi {
        return Ok(());
    }
    if card.bb.dig.force_gaincode_idx_en {
        {
            let v147 = card.bb.dig.force_gaincode;
            phy_dig_set_igi_cr(card, v147)?
        };
    } else {
        {
            let v148 = card.bb.dig.igi_fa_rssi;
            let mut set = card.bb.dig.cur_gaincode;
            phy_dig_gaincode_by_rssi(card, v148, &mut set)?;
            card.bb.dig.cur_gaincode = set
        };
        {
            let v149 = card.bb.dig.cur_gaincode;
            phy_dig_set_igi_cr(card, v149)?
        };
    }
    Ok(())
}

/// `rtw89_phy_dig_dyn_pd_th`
pub(crate) fn whole_phy_dig_dyn_pd_th<L: Link>(
    card: &mut Card<L>,
    rssi: u8,
    enable: bool,
) -> Done<L> {
    let dig_regs = card.chip.dig_regs;
    let mut final_rssi: u8 = 0;
    let mut under_region: u8 = card.bb.dig.pd_low_th_ofst;
    let mut cck_cca_th: i8 = 0;
    let mut pd_val: u32 = 0;
    let chan = &{ card.channel };
    if (card.hal.disabled_dm_bitmap & 0x40) != 0 {
        pd_val = card.hal.fixed_dig_pd_th as u32;
    } else {
        pd_val = phy_dig_dyn_pd_th(card, rssi, enable, chan)?;
    }
    card.bb.dig.bak_dig = pd_val;
    card.bb_set_at(
        dig_regs.seg0_pd_reg,
        dig_regs.pd_lower_bound_mask,
        pd_val,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.seg0_pd_reg,
        dig_regs.pd_spatial_reuse_en,
        u32::from(enable),
        card.bb.phy_idx as u8,
    )?;
    if !card.hal.support_cckpd {
        return Ok(());
    }
    if (card.hal.disabled_dm_bitmap & 0x40) != 0 {
        pd_val = card.hal.fixed_dig_cck_pd_th as u32;
    } else {
        final_rssi = rssi.min(card.bb.dig.igi_rssi);
        under_region = phy_dig_cal_under_region(card, chan)?;
        cck_cca_th = ((final_rssi as i32 - under_region as i32) as i8).max(-18);
        pd_val = (cck_cca_th as i32 - 0x6e) as u32;
    }
    card.bb_set_at(
        dig_regs.bmode_pd_reg,
        dig_regs.bmode_cca_rssi_limit_en,
        u32::from(enable),
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.bmode_pd_lower_bound_reg,
        dig_regs.bmode_rssi_nocca_low_th_mask,
        pd_val,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_dig_sdagc_follow_pagc_config`
pub(crate) fn phy_dig_sdagc_follow_pagc_config<L: Link>(
    card: &mut Card<L>,
    enable: bool,
) -> Done<L> {
    let dig_regs = card.chip.dig_regs;
    return Ok(());
    card.bb_set_at(
        dig_regs.p0_p20_pagcugc_en.addr,
        dig_regs.p0_p20_pagcugc_en.mask,
        u32::from(enable),
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.p0_s20_pagcugc_en.addr,
        dig_regs.p0_s20_pagcugc_en.mask,
        u32::from(enable),
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.p1_p20_pagcugc_en.addr,
        dig_regs.p1_p20_pagcugc_en.mask,
        u32::from(enable),
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.p1_s20_pagcugc_en.addr,
        dig_regs.p1_s20_pagcugc_en.mask,
        u32::from(enable),
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_dig_update_para`
pub(crate) fn phy_dig_update_para<L: Link>(card: &mut Card<L>) -> Done<L> {
    let is_linked: bool = card.total_sta_assoc > 0;
    let mut fa_th_src: &[u16] = &[];
    let chan = &{ card.channel };
    match chan.band_type {
        RTW89_BAND_2G => {
            card.bb.dig.lna_gain = card.bb.dig.lna_gain_g;
            card.bb.dig.tia_gain = card.bb.dig.tia_gain_g;
            fa_th_src = if is_linked { &FA_TH_2G } else { &FA_TH_NOLINK };
            card.bb.dig.force_gaincode_idx_en = false;
            card.bb.dig.dyn_pd_th_en = true;
        }
        _ => {
            card.bb.dig.lna_gain = card.bb.dig.lna_gain_a;
            card.bb.dig.tia_gain = card.bb.dig.tia_gain_a;
            fa_th_src = if is_linked { &FA_TH_5G } else { &FA_TH_NOLINK };
            card.bb.dig.force_gaincode_idx_en = true;
            card.bb.dig.dyn_pd_th_en = true;
        }
    }
    card.bb.dig.fa_th.copy_from_slice(&fa_th_src);
    card.bb.dig.igi_rssi_th = IGI_RSSI_TH;
    Ok(())
}

/// `rtw89_phy_dig_update_rssi_info`
pub(crate) fn phy_dig_update_rssi_info<L: Link>(card: &mut Card<L>) -> Done<L> {
    let is_linked: bool = card.total_sta_assoc > 0;
    if is_linked {
        card.bb.dig.igi_rssi = (card.bb.ch_info.rssi_min as u32 >> 1) as u8;
    } else {
        card.bb.dig.igi_rssi = RSSI_NOLINK;
    }
    Ok(())
}

/// `rtw89_phy_cfo_dm`
pub(crate) fn phy_cfo_dm<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut new_cfo: i32 = 0;
    let mut x_cap_update: bool = false;
    let pre_x_cap: u8 = card.cfo_tracking.crystal_cap;
    let dcfo_comp_sft: u8 = card.chip.dcfo_comp_sft;
    card.cfo_tracking.dcfo_avg = 0;
    if card.total_sta_assoc == 0 || is_mlo_1_1(card)? {
        phy_cfo_reset(card)?;
        return Ok(());
    }
    if card.cfo_tracking.packet_count == 0 {
        return Ok(());
    }
    if card.cfo_tracking.packet_count == card.cfo_tracking.packet_count_pre {
        return Ok(());
    }
    if card.total_sta_assoc == 1 {
        new_cfo = phy_average_cfo_calc(card)?;
    } else {
        new_cfo = 0;
    }
    if card.cfo_tracking.divergence_lock_en {
        card.cfo_tracking.lock_cnt = (card.cfo_tracking.lock_cnt as u32 + 1) as u8;
        if card.cfo_tracking.lock_cnt > 0xf {
            card.cfo_tracking.divergence_lock_en = false;
            card.cfo_tracking.lock_cnt = 0;
        } else {
            phy_cfo_reset(card)?;
        }
        return Ok(());
    }
    if card.cfo_tracking.crystal_cap >= card.cfo_tracking.x_cap_ub
        || card.cfo_tracking.crystal_cap <= card.cfo_tracking.x_cap_lb
    {
        card.cfo_tracking.divergence_lock_en = true;
        phy_cfo_reset(card)?;
        return Ok(());
    }
    phy_cfo_crystal_cap_adjust(card, new_cfo)?;
    card.cfo_tracking.cfo_avg_pre = new_cfo;
    card.cfo_tracking.dcfo_avg_pre = card.cfo_tracking.dcfo_avg;
    x_cap_update = card.cfo_tracking.crystal_cap != pre_x_cap;
    if x_cap_update {
        if card.cfo_tracking.dcfo_avg > 0 {
            card.cfo_tracking.dcfo_avg = (card.cfo_tracking.dcfo_avg as u32)
                .wrapping_sub(CFO_SW_COMP_FINE_TUNE.wrapping_shl(dcfo_comp_sft as u32))
                as i32;
        } else {
            card.cfo_tracking.dcfo_avg = (card.cfo_tracking.dcfo_avg as u32)
                .wrapping_add(CFO_SW_COMP_FINE_TUNE.wrapping_shl(dcfo_comp_sft as u32))
                as i32;
        }
    }
    {
        let v150 = card.cfo_tracking.dcfo_avg;
        dcfo_comp(card, v150)?
    };
    phy_cfo_statistics_reset(card)?;
    Ok(())
}

/// `rtw89_phy_dig_ctrl`
pub(crate) fn phy_dig_ctrl<L: Link>(card: &mut Card<L>, pause_dig: bool, restore: bool) -> Done<L> {
    let dig_regs = card.chip.dig_regs;
    let mut en_dig: bool = false;
    let mut pd_val: u32 = 0;
    if card.bb.dig.pause_dig == pause_dig {
        return Ok(());
    }
    if pause_dig {
        en_dig = false;
        if (card.hal.disabled_dm_bitmap & 0x40) != 0 {
            pd_val = card.hal.fixed_dig_pd_th as u32;
        } else {
            pd_val = 0;
        }
    } else {
        en_dig = card.total_sta_assoc > 0;
        if (card.hal.disabled_dm_bitmap & 0x40) != 0 {
            pd_val = card.hal.fixed_dig_pd_th as u32;
        } else {
            pd_val = if restore { card.bb.dig.bak_dig } else { 0 };
        }
    }
    card.bb_set_at(
        dig_regs.seg0_pd_reg,
        dig_regs.pd_lower_bound_mask,
        pd_val,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.seg0_pd_reg,
        dig_regs.pd_spatial_reuse_en,
        u32::from(en_dig),
        card.bb.phy_idx as u8,
    )?;
    card.bb.dig.pause_dig = pause_dig;
    Ok(())
}

/// `__rtw89_phy_edcca_track`
pub(crate) fn phy_edcca_track<L: Link>(card: &mut Card<L>) -> Done<L> {
    phy_edcca_thre_calc(card)?;
    Ok(())
}

/// `rtw89_phy_ifs_clm_get_utility`
pub(crate) fn phy_ifs_clm_get_utility<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut res: u32 = 0;
    card.bb.env_monitor.ifs_clm_tx_ratio = {
        let v151 = card.bb.env_monitor.ifs_clm_tx;
        phy_ccx_get_report(card, v151, 0x64)?
    } as u8;
    card.bb.env_monitor.ifs_clm_edcca_excl_cca_ratio = {
        let v152 = card.bb.env_monitor.ifs_clm_edcca_excl_cca;
        phy_ccx_get_report(card, v152, 0x64)?
    } as u8;
    card.bb.env_monitor.ifs_clm_cck_fa_ratio = {
        let v153 = card.bb.env_monitor.ifs_clm_cckfa;
        phy_ccx_get_report(card, v153, 0x64)?
    } as u8;
    card.bb.env_monitor.ifs_clm_ofdm_fa_ratio = {
        let v154 = card.bb.env_monitor.ifs_clm_ofdmfa;
        phy_ccx_get_report(card, v154, 0x64)?
    } as u8;
    card.bb.env_monitor.ifs_clm_cck_cca_excl_fa_ratio = {
        let v155 = card.bb.env_monitor.ifs_clm_cckcca_excl_fa;
        phy_ccx_get_report(card, v155, 0x64)?
    } as u8;
    card.bb.env_monitor.ifs_clm_ofdm_cca_excl_fa_ratio = {
        let v156 = card.bb.env_monitor.ifs_clm_ofdmcca_excl_fa;
        phy_ccx_get_report(card, v156, 0x64)?
    } as u8;
    card.bb.env_monitor.ifs_clm_cck_fa_permil = {
        let v157 = card.bb.env_monitor.ifs_clm_cckfa;
        phy_ccx_get_report(card, v157, 0x3e8)?
    };
    card.bb.env_monitor.ifs_clm_ofdm_fa_permil = {
        let v158 = card.bb.env_monitor.ifs_clm_ofdmfa;
        phy_ccx_get_report(card, v158, 0x3e8)?
    };
    for i in 0..4 {
        if card.bb.env_monitor.ifs_clm_his[i as usize] > 0x7f {
            card.bb.env_monitor.ifs_clm_ifs_avg[i as usize] = ENV_MNTR_FAIL_DWORD;
        } else {
            card.bb.env_monitor.ifs_clm_ifs_avg[i as usize] = {
                let v159 = card.bb.env_monitor.ifs_clm_avg[i as usize];
                phy_ccx_idx_to_us(card, v159)?
            };
        }
        res = {
            let v160 = card.bb.env_monitor.ifs_clm_cca[i as usize];
            phy_ccx_idx_to_us(card, v160)?
        };
        res = res.wrapping_add(card.bb.env_monitor.ifs_clm_his[i as usize] as u32 >> 1);
        if card.bb.env_monitor.ifs_clm_his[i as usize] != 0 {
            res = res
                .checked_div(card.bb.env_monitor.ifs_clm_his[i as usize] as u32)
                .unwrap_or(0);
        } else {
            res = 0;
        }
        card.bb.env_monitor.ifs_clm_cca_avg[i as usize] = res;
    }
    Ok(())
}

/// `rtw89_phy_ccx_ms_to_period_unit`
pub(crate) fn phy_ccx_ms_to_period_unit<L: Link>(
    card: &mut Card<L>,
    mut time_ms: u16,
    period: &mut u32,
    unit_idx: &mut u32,
) -> Done<L> {
    let mut idx: u32 = 0;
    let mut quotient: u8 = 0;
    if time_ms >= 0x831 {
        time_ms = 0x831;
    }
    quotient = (CCX_MAX_PERIOD_UNIT * time_ms as u32 / CCX_MAX_PERIOD) as u8;
    if quotient < 4 {
        idx = RTW89_CCX_4_US;
    } else if quotient < 8 {
        idx = RTW89_CCX_8_US;
    } else if quotient < 0x10 {
        idx = RTW89_CCX_16_US;
    } else {
        idx = RTW89_CCX_32_US;
    }
    *unit_idx = idx;
    *period = (time_ms as u32 * MS_TO_4US_RATIO).wrapping_shr(idx);
    Ok(())
}

/// `rtw89_phy_ccx_racing_ctrl`
pub(crate) fn phy_ccx_racing_ctrl<L: Link>(card: &mut Card<L>, level: u32) -> Done<L, i32> {
    let mut ret: i32 = 0;
    if level >= RTW89_RAC_MAX_NUM {
        return Ok(-22);
    }
    if card.bb.env_monitor.ccx_ongoing {
        if level <= card.bb.env_monitor.ccx_rac_lv as u32 {
            ret = -22;
        } else {
            card.bb.env_monitor.ccx_ongoing = false;
        }
    }
    if ret == 0 {
        card.bb.env_monitor.ccx_rac_lv = level as u8;
    }
    Ok(ret)
}

/// `rtw89_phy_ifs_clm_set_th_reg`
pub(crate) fn phy_ifs_clm_set_th_reg<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    card.bb_set_at(
        ccx.ifs_t1_addr,
        ccx.ifs_t1_th_l_mask,
        card.bb.env_monitor.ifs_clm_th_l[0] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t2_addr,
        ccx.ifs_t2_th_l_mask,
        card.bb.env_monitor.ifs_clm_th_l[1] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t3_addr,
        ccx.ifs_t3_th_l_mask,
        card.bb.env_monitor.ifs_clm_th_l[2] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t4_addr,
        ccx.ifs_t4_th_l_mask,
        card.bb.env_monitor.ifs_clm_th_l[3] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t1_addr,
        ccx.ifs_t1_th_h_mask,
        card.bb.env_monitor.ifs_clm_th_h[0] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t2_addr,
        ccx.ifs_t2_th_h_mask,
        card.bb.env_monitor.ifs_clm_th_h[1] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t3_addr,
        ccx.ifs_t3_th_h_mask,
        card.bb.env_monitor.ifs_clm_th_h[2] as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t4_addr,
        ccx.ifs_t4_th_h_mask,
        card.bb.env_monitor.ifs_clm_th_h[3] as u32,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_ifs_clm_th_update_check`
pub(crate) fn phy_ifs_clm_th_update_check<L: Link>(
    card: &mut Card<L>,
    para: &CcxParaInfo,
) -> Done<L, bool> {
    let is_update: bool = card.bb.env_monitor.ifs_clm_app != para.ifs_clm_app;
    let mut ifs_th0_us: u32 = 0;
    let mut ifs_th_times: u32 = 0;
    let mut ifs_th_h_us: [u32; 4] = [0, 0, 0, 0];
    'ifs_update_finished: {
        if !is_update {
            break 'ifs_update_finished;
        }
        match para.ifs_clm_app {
            RTW89_IFS_CLM_INIT
            | RTW89_IFS_CLM_BACKGROUND
            | RTW89_IFS_CLM_ACS
            | RTW89_IFS_CLM_DBG
            | RTW89_IFS_CLM_DIG
            | RTW89_IFS_CLM_TDMA_DIG => {
                ifs_th0_us = IFS_CLM_TH0_UPPER;
                ifs_th_times = IFS_CLM_TH_MUL;
            }
            RTW89_IFS_CLM_DBG_MANUAL => {
                ifs_th0_us = para.ifs_clm_manual_th0;
                ifs_th_times = para.ifs_clm_manual_th_times;
            }
            _ => {}
        }
        card.bb.env_monitor.ifs_clm_th_l[0] = 0;
        ifs_th_h_us[0] = ifs_th0_us;
        card.bb.env_monitor.ifs_clm_th_h[0] = phy_ccx_us_to_idx(card, ifs_th0_us)?;
        for i in 1..4 {
            card.bb.env_monitor.ifs_clm_th_l[i as usize] =
                (card.bb.env_monitor.ifs_clm_th_h[(i as u32 - 1) as usize] as u32 + 1) as u16;
            ifs_th_h_us[i as usize] =
                ifs_th_h_us[(i as u32 - 1) as usize].wrapping_mul(ifs_th_times);
            card.bb.env_monitor.ifs_clm_th_h[i as usize] =
                phy_ccx_us_to_idx(card, ifs_th_h_us[i as usize])?;
        }
    }
    Ok(is_update)
}

/// `__rtw89_phy_nhm_setting_init`
pub(crate) fn phy_nhm_setting_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    card.bb.env_monitor.nhm_include_cca = false;
    card.bb.env_monitor.nhm_mntr_time = 0;
    card.bb.env_monitor.nhm_sum = 0;
    card.bb_on_at(ccx.nhm_config, ccx.nhm_en_mask, card.bb.phy_idx as u8)?;
    card.bb_on_at(
        ccx.nhm_method,
        ccx.nhm_pwr_method_msk,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_ccx_top_setting_init`
pub(crate) fn phy_ccx_top_setting_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    card.bb.env_monitor.ccx_manual_ctrl = false;
    card.bb.env_monitor.ccx_ongoing = false;
    card.bb.env_monitor.ccx_rac_lv = 0;
    card.bb.env_monitor.ccx_period = 0;
    card.bb.env_monitor.ccx_unit_idx = 3;
    card.bb_set_at(ccx.setting_addr, ccx.en_mask, 1, card.bb.phy_idx as u8)?;
    card.bb_set_at(
        ccx.setting_addr,
        ccx.trig_opt_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.setting_addr,
        ccx.measurement_trig_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.setting_addr,
        ccx.edcca_opt_mask,
        RTW89_CCX_EDCCA_BW20_0,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_ifs_clm_setting_init`
pub(crate) fn phy_ifs_clm_setting_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let ccx = phy.ccx;
    let mut para: CcxParaInfo = CcxParaInfo {
        ..CcxParaInfo::NONE
    };
    card.bb.env_monitor.ifs_clm_app = RTW89_IFS_CLM_BACKGROUND;
    card.bb.env_monitor.ifs_clm_mntr_time = 0;
    para.ifs_clm_app = RTW89_IFS_CLM_INIT;
    if phy_ifs_clm_th_update_check(card, &para)? {
        phy_ifs_clm_set_th_reg(card)?;
    }
    card.bb_set_at(
        ccx.ifs_cnt_addr,
        ccx.ifs_collect_en_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t1_addr,
        ccx.ifs_t1_en_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t2_addr,
        ccx.ifs_t2_en_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t3_addr,
        ccx.ifs_t3_en_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        ccx.ifs_t4_addr,
        ccx.ifs_t4_en_mask,
        1,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_physts_enable_fail_report`
pub(crate) fn physts_enable_fail_report<L: Link>(
    card: &mut Card<L>,
    enable: bool,
    phy_idx: u32,
) -> Done<L> {
    let phy = card.chip.phy_def;
    let physts = phy.physts;
    if enable {
        card.bb_off_at(
            physts.setting_addr,
            physts.dis_trigger_fail_mask,
            phy_idx as u8,
        )?;
        card.bb_off_at(
            physts.setting_addr,
            physts.dis_trigger_brk_mask,
            phy_idx as u8,
        )?;
    } else {
        card.bb_on_at(
            physts.setting_addr,
            physts.dis_trigger_fail_mask,
            phy_idx as u8,
        )?;
        card.bb_on_at(
            physts.setting_addr,
            physts.dis_trigger_brk_mask,
            phy_idx as u8,
        )?;
    }
    Ok(())
}

/// `rtw89_physts_enable_hdr_2`
pub(crate) fn physts_enable_hdr_2<L: Link>(card: &mut Card<L>, phy_idx: u32) -> Done<L> {
    let chip = card.chip;
    if chip.chip_gen == RTW89_CHIP_AX || chip.chip_id == RTL8922A {
        return Ok(());
    }
    card.bb_on_at(
        R_STS_HDR2_PARSING_BE4,
        B_STS_HDR2_PARSING_BE4,
        phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_physts_get_ie_bitmap`
pub(crate) fn physts_get_ie_bitmap<L: Link>(
    card: &mut Card<L>,
    mut ie_page: u32,
    phy_idx: u32,
) -> Done<L, u32> {
    let mut addr: u32 = 0;
    if !physts_ie_page_valid(card, &mut ie_page)? {
        return Ok(0);
    }
    addr = phy_get_ie_bitmap_addr(card, ie_page)?;
    Ok(card.bb_get_at(addr, MASKDWORD, phy_idx as u8)?)
}

/// `rtw89_physts_set_ie_bitmap`
pub(crate) fn physts_set_ie_bitmap<L: Link>(
    card: &mut Card<L>,
    mut ie_page: u32,
    mut val: u32,
    phy_idx: u32,
) -> Done<L> {
    let chip = card.chip;
    let mut addr: u32 = 0;
    if !physts_ie_page_valid(card, &mut ie_page)? {
        return Ok(());
    }
    if chip.chip_id == RTL8852A {
        val &= B_PHY_STS_BITMAP_MSK_52A;
    }
    addr = phy_get_ie_bitmap_addr(card, ie_page)?;
    card.bb_set_at(addr, MASKDWORD, val, phy_idx as u8)?;
    Ok(())
}

/// `rtw89_phy_dig_reset`
pub(crate) fn phy_dig_reset<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb.dig.bypass_dig = false;
    phy_dig_para_reset(card)?;
    {
        let v164 = card.bb.dig.force_gaincode;
        phy_dig_set_igi_cr(card, v164)?
    };
    whole_phy_dig_dyn_pd_th(card, RSSI_NOLINK, false)?;
    phy_dig_sdagc_follow_pagc_config(card, false)?;
    phy_dig_update_para(card)?;
    Ok(())
}

/// `rtw89_phy_dig_update_gain_para`
pub(crate) fn phy_dig_update_gain_para<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut tmp: u32 = 0;
    if !card.hal.support_igi {
        return Ok(());
    }
    tmp = card.bb_get_at(R_PATH0_IB_PKPW, B_PATH0_IB_PKPW_MSK, card.bb.phy_idx as u8)?;
    card.bb.dig.ib_pkpwr = ((((tmp >> 2) << 24) as i32) >> 24) as i8;
    card.bb.dig.ib_pbk =
        card.bb_get_at(R_PATH0_IB_PBK, B_PATH0_IB_PBK_MSK, card.bb.phy_idx as u8)? as u8;
    for i in 0..4 {
        card.read_gains(i as u32)?;
    }
    Ok(())
}

/// `rtw89_phy_cfo_get_xcap_reg`
pub(crate) fn phy_cfo_get_xcap_reg<L: Link>(card: &mut Card<L>, sc_xo: bool) -> Done<L, u8> {
    let xtal = card.chip.xtal_info;
    let mut reg_mask: u32 = 0;
    if sc_xo {
        reg_mask = xtal.sc_xo_mask;
    } else {
        reg_mask = xtal.sc_xi_mask;
    }
    Ok(card.get(xtal.xcap_reg, reg_mask)? as u8)
}

/// `rtw89_phy_cfo_set_xcap_reg`
pub(crate) fn phy_cfo_set_xcap_reg<L: Link>(card: &mut Card<L>, sc_xo: bool, val: u8) -> Done<L> {
    let xtal = card.chip.xtal_info;
    let mut reg_mask: u32 = 0;
    if sc_xo {
        reg_mask = xtal.sc_xo_mask;
    } else {
        reg_mask = xtal.sc_xi_mask;
    }
    card.set(xtal.xcap_reg, reg_mask, val as u32)?;
    Ok(())
}

/// `rtw89_phy_bb_wrap_force_cr_init`
pub(crate) fn phy_bb_wrap_force_cr_init<L: Link>(card: &mut Card<L>, mac_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    addr = card.by_band(R_BE_PWR_FORCE_LMT, mac_idx as u8);
    card.set(addr, B_BE_PWR_FORCE_LMT_ON, 0)?;
    addr = card.by_band(R_BE_PWR_RATE_CTRL, mac_idx as u8);
    card.set(addr, B_BE_FORCE_PWR_BY_RATE_EN, 0)?;
    addr = card.by_band(R_BE_PWR_OFST_RULMT, mac_idx as u8);
    card.set(addr, B_BE_PWR_FORCE_RU_ENON, 0)?;
    card.set(addr, B_BE_PWR_FORCE_RU_ON, 0)?;
    addr = card.by_band(R_BE_PWR_FORCE_MACID, mac_idx as u8);
    card.set(addr, B_BE_PWR_FORCE_MACID_ALL, 0)?;
    addr = card.by_band(R_BE_PWR_COEX_CTRL, mac_idx as u8);
    card.set(addr, B_BE_PWR_FORCE_COEX_ON, 0)?;
    addr = card.by_band(R_BE_PWR_BOOST, mac_idx as u8);
    card.set(addr, B_BE_PWR_FORCE_RATE_ON, 0)?;
    Ok(())
}

/// `rtw89_phy_bb_wrap_ftm_init`
pub(crate) fn phy_bb_wrap_ftm_init<L: Link>(card: &mut Card<L>, mac_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    addr = card.by_band(R_BE_PWR_FTM, mac_idx as u8);
    card.write(addr, 0xe4e431)?;
    addr = card.by_band(R_BE_PWR_FTM_SS, mac_idx as u8);
    card.set(addr, 7, 0)?;
    Ok(())
}

/// `rtw89_phy_bb_wrap_listen_path_en_init`
pub(crate) fn phy_bb_wrap_listen_path_en_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut addr: u32 = 0;
    let mut ret: i32 = 0;
    ret = mac_be::mac_check_mac_en(card, 1, RTW89_CMAC_SEL)?;
    if ret != 0 {
        return Ok(());
    }
    addr = card.by_band(R_BE_PWR_LISTEN_PATH, 1);
    card.set(addr, B_BE_PWR_LISTEN_PATH_EN, 2)?;
    Ok(())
}

/// `rtw89_phy_bb_wrap_pwr_by_macid_init`
pub(crate) fn phy_bb_wrap_pwr_by_macid_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let bb_wrap = phy.bb_wrap;
    let max_macid: u32 = card.chip.support_macid_num as u32;
    let mut macid_idx: u32 = 0;
    let mut cr: u32 = 0;
    let mut base_macid_lmt: u32 = 0;
    base_macid_lmt = bb_wrap.pwr_macid_lmt;
    macid_idx = 0;
    while macid_idx < 4u32.wrapping_mul(max_macid) {
        cr = base_macid_lmt.wrapping_add(macid_idx);
        write_bb_wrap_flush(card, cr, 0)?;
        macid_idx = macid_idx.wrapping_add(4);
    }
    Ok(())
}

/// `rtw89_phy_bb_wrap_tpu_set_all`
pub(crate) fn phy_bb_wrap_tpu_set_all<L: Link>(card: &mut Card<L>, mac_idx: u32) -> Done<L> {
    let mut addr: u32 = 0;
    let mut t: u32 = 0;
    addr = card.by_band(R_BE_PWR_FTM_SS, mac_idx as u8);
    card.set(addr, B_BE_PWR_BY_RATE_DBW_ON, 3)?;
    addr = R_BE_PWR_BY_RATE;
    while addr <= R_BE_PWR_BY_RATE_END {
        t = card.by_band(addr, mac_idx as u8);
        card.write(t, 0)?;
        addr = addr.wrapping_add(4);
    }
    addr = R_BE_PWR_RULMT_START;
    while addr <= R_BE_PWR_RULMT_END {
        t = card.by_band(addr, mac_idx as u8);
        card.write(t, 0)?;
        addr = addr.wrapping_add(4);
    }
    addr = R_BE_PWR_RATE_OFST_CTRL;
    while addr <= R_BE_PWR_RATE_OFST_END {
        t = card.by_band(addr, mac_idx as u8);
        card.write(t, 0)?;
        addr = addr.wrapping_add(4);
    }
    addr = card.by_band(R_BE_PWR_REF_CTRL, mac_idx as u8);
    card.set(addr, B_BE_PWR_OFST_LMT_DB, 0)?;
    addr = card.by_band(R_BE_PWR_OFST_LMTBF, mac_idx as u8);
    card.set(addr, B_BE_PWR_OFST_LMTBF_DB, 0)?;
    addr = card.by_band(R_BE_PWR_RATE_CTRL, mac_idx as u8);
    card.set(addr, B_BE_PWR_OFST_BYRATE_DB, 0)?;
    addr = card.by_band(R_BE_PWR_OFST_RULMT, mac_idx as u8);
    card.set(addr, B_BE_PWR_OFST_RULMT_DB, 0)?;
    addr = card.by_band(R_BE_PWR_OFST_SW, mac_idx as u8);
    card.set(addr, B_BE_PWR_OFST_SW_DB, 0)?;
    Ok(())
}

/// `rtw89_phy_bb_wrap_tx_path_by_macid_init`
pub(crate) fn phy_bb_wrap_tx_path_by_macid_init<L: Link>(card: &mut Card<L>) -> Done<L> {
    let phy = card.chip.phy_def;
    let bb_wrap = phy.bb_wrap;
    let max_macid: u32 = card.chip.support_macid_num as u32;
    let mut cr: u32 = bb_wrap.pwr_macid_path;
    let mut i: i32 = 0;
    i = 0;
    while (i as u32) < max_macid {
        write_bb_wrap_flush(card, cr, 0)?;
        i = i.wrapping_add(1);
        cr = cr.wrapping_add(4);
    }
    Ok(())
}

/// `rtw89_phy_bb_wrap_ul_pwr`
pub(crate) fn phy_bb_wrap_ul_pwr<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut addr: u32 = 0;
    for mac_idx in 0..2 {
        addr = card.by_band(R_BE_PWR_RSSI_TARGET_LMT, mac_idx);
        card.write(addr, 0x201fe00)?;
        addr = card.by_band(R_BE_PWR_TH, mac_idx);
        card.write(addr, 0xffec7e)?;
    }
    Ok(())
}

/// `rtw89_phy_dig_diag`
pub(crate) fn phy_dig_diag<L: Link>(card: &mut Card<L>, is_linked: bool) -> Done<L> {
    card.bb.diag.diag_bb_bitmap &= 0xfffffffd;
    if card.bb.dig.dyn_igi_max != card.bb.dig.igi_fa_rssi
        || card.bb.dig.noisy_lv < RTW89_DIG_NOISY_LEVEL_MAX
    {
        card.bb.dig.dyn_pd_max_cnt = 0;
        return Ok(());
    }
    if ({
        card.bb.dig.dyn_pd_max_cnt = (card.bb.dig.dyn_pd_max_cnt as u32 + 1) as u8;
        card.bb.dig.dyn_pd_max_cnt
    }) < 5
        || !is_linked
    {
        return Ok(());
    }
    card.bb.diag.diag_bb_bitmap |= 2;
    card.bb.diag.diag_bb_cnt[1] = card.bb.diag.diag_bb_cnt[1].wrapping_add(1);
    Ok(())
}

/// `rtw89_phy_dig_igi_offset_by_env`
pub(crate) fn phy_dig_igi_offset_by_env<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut noisy_lv: u32 = 0;
    let mut igi_offset: u8 = card.bb.dig.fa_rssi_ofst;
    let mut fa_ratio: u16 = 0;
    fa_ratio = (card.bb.env_monitor.ifs_clm_cck_fa_permil as u32
        + card.bb.env_monitor.ifs_clm_ofdm_fa_permil as u32) as u16;
    if fa_ratio < card.bb.dig.fa_th[0] {
        noisy_lv = 0xffffffff;
    } else if fa_ratio < card.bb.dig.fa_th[1] {
        noisy_lv = RTW89_DIG_NOISY_LEVEL1;
    } else if fa_ratio < card.bb.dig.fa_th[2] {
        noisy_lv = RTW89_DIG_NOISY_LEVEL2;
    } else if fa_ratio < card.bb.dig.fa_th[3] {
        noisy_lv = RTW89_DIG_NOISY_LEVEL3;
    } else {
        noisy_lv = RTW89_DIG_NOISY_LEVEL_MAX;
    }
    if noisy_lv == 0xffffffff && igi_offset < 2 {
        igi_offset = 0;
    } else {
        igi_offset = (igi_offset as u32).wrapping_add(noisy_lv.wrapping_mul(IGI_OFFSET_MUL)) as u8;
    }
    igi_offset = igi_offset.min(0x19);
    card.bb.dig.fa_rssi_ofst = igi_offset;
    card.bb.dig.noisy_lv = noisy_lv;
    Ok(())
}

/// `rtw89_phy_dig_gaincode_by_rssi`
pub(crate) fn phy_dig_gaincode_by_rssi<L: Link>(
    card: &mut Card<L>,
    rssi: u8,
    set: &mut AgcGaincodeSet,
) -> Done<L> {
    set.lna_idx = phy_dig_lna_idx_by_rssi(card, rssi)?;
    set.tia_idx = phy_dig_tia_idx_by_rssi(card, rssi)?;
    set.rxb_idx = phy_dig_rxb_idx_by_rssi(card, rssi, set)?;
    Ok(())
}

/// `rtw89_phy_dig_set_igi_cr`
pub(crate) fn phy_dig_set_igi_cr<L: Link>(card: &mut Card<L>, set: AgcGaincodeSet) -> Done<L> {
    if !card.hal.support_igi {
        return Ok(());
    }
    phy_dig_set_lna_idx(card, set.lna_idx)?;
    phy_dig_set_tia_idx(card, set.tia_idx)?;
    phy_dig_set_rxb_idx(card, set.rxb_idx)?;
    Ok(())
}

/// `__rtw89_phy_dig_dyn_pd_th`
pub(crate) fn phy_dig_dyn_pd_th<L: Link>(
    card: &mut Card<L>,
    rssi: u8,
    enable: bool,
    chan: &Chan,
) -> Done<L, u32> {
    let mut ofdm_cca_th: u8 = 0;
    let mut under_region: u8 = 0;
    let mut final_rssi: u8 = 0;
    let mut pd_val: u32 = 0;
    under_region = phy_dig_cal_under_region(card, chan)?;
    card.bb.dig.dyn_pd_th_max = card.bb.dig.igi_rssi;
    final_rssi = rssi.min(card.bb.dig.igi_rssi);
    ofdm_cca_th = final_rssi.clamp(
        (PD_TH_MIN_RSSI + under_region as u32) as u8,
        (PD_TH_MAX_RSSI + under_region as u32) as u8,
    );
    if enable {
        pd_val = (((ofdm_cca_th as i32 - under_region as i32) - 8) >> 1) as u32;
    } else {
        pd_val = 0;
    }
    Ok(pd_val)
}

/// `rtw89_phy_dig_cal_under_region`
pub(crate) fn phy_dig_cal_under_region<L: Link>(card: &mut Card<L>, chan: &Chan) -> Done<L, u8> {
    let cbw: u32 = chan.band_width;
    let mut under_region: u8 = card.bb.dig.pd_low_th_ofst;
    match cbw {
        RTW89_CHANNEL_WIDTH_40 => {
            under_region = (under_region as u32 + PD_TH_BW40_CMP_VAL) as u8;
        }
        RTW89_CHANNEL_WIDTH_80 => {
            under_region = (under_region as u32 + PD_TH_BW80_CMP_VAL) as u8;
        }
        RTW89_CHANNEL_WIDTH_160 => {
            under_region = (under_region as u32 + PD_TH_BW160_CMP_VAL) as u8;
        }
        RTW89_CHANNEL_WIDTH_20 => {
            under_region = (under_region as u32 + PD_TH_BW20_CMP_VAL) as u8;
        }
        _ => {
            under_region = (under_region as u32 + PD_TH_BW20_CMP_VAL) as u8;
        }
    }
    Ok(under_region)
}

/// `rtw89_dcfo_comp`
pub(crate) fn dcfo_comp<L: Link>(card: &mut Card<L>, curr_cfo: i32) -> Done<L> {
    let dcfo_comp = card.chip.dcfo_comp;
    let is_linked: bool = card.total_sta_assoc > 0;
    let mut cfo_avg_312: i32 = 0;
    let mut dcfo_comp_val: i32 = 0;
    let mut sign: i32 = 0;
    if *dcfo_comp == RegDef::NONE {
        return Ok(());
    }
    if !is_linked {
        return Ok(());
    }
    if curr_cfo == 0 {
        return Ok(());
    }
    dcfo_comp_val = card.bb_get(R_DCFO, B_DCFO)? as i32;
    sign = if curr_cfo > 0 { 1 } else { -1 };
    cfo_avg_312 = (curr_cfo / 0x271).wrapping_add(sign.wrapping_mul(dcfo_comp_val));
    phy_set_phy_regs(card, dcfo_comp.addr, dcfo_comp.mask, cfo_avg_312 as u32)?;
    Ok(())
}

/// `rtw89_phy_average_cfo_calc`
pub(crate) fn phy_average_cfo_calc<L: Link>(card: &mut Card<L>) -> Done<L, i32> {
    let chip = card.chip;
    let mut cfo_khz_all: i32 = 0;
    let mut cfo_cnt_all: i32 = 0;
    let mut cfo_all_avg: i32 = 0;
    if card.total_sta_assoc != 1 {
        return Ok(0);
    }
    for i in 0..64 {
        if card.cfo_tracking.cfo_cnt[i as usize] == 0 {
            continue;
        }
        cfo_khz_all = cfo_khz_all.wrapping_add(card.cfo_tracking.cfo_tail[i as usize]);
        cfo_cnt_all = cfo_cnt_all.wrapping_add(card.cfo_tracking.cfo_cnt[i as usize] as i32);
        cfo_all_avg = if cfo_cnt_all != 0 {
            cfo_khz_all.checked_div(cfo_cnt_all).unwrap_or(0)
        } else {
            0
        };
        card.cfo_tracking.pre_cfo_avg[i as usize] = card.cfo_tracking.cfo_avg[i as usize];
        card.cfo_tracking.dcfo_avg = if cfo_cnt_all != 0 {
            cfo_khz_all
                .wrapping_shl(chip.dcfo_comp_sft as u32)
                .checked_div(cfo_cnt_all)
                .unwrap_or(0)
        } else {
            0
        };
    }
    Ok(cfo_all_avg)
}

/// `rtw89_phy_cfo_crystal_cap_adjust`
pub(crate) fn phy_cfo_crystal_cap_adjust<L: Link>(card: &mut Card<L>, curr_cfo: i32) -> Done<L> {
    let mut crystal_cap: i32 = card.cfo_tracking.crystal_cap as i32;
    let cfo_abs: i32 = curr_cfo.wrapping_abs();
    let mut sign: i32 = 0;
    if curr_cfo == 0 {
        return Ok(());
    }
    if !card.cfo_tracking.is_adjust {
        if cfo_abs > 8 {
            card.cfo_tracking.is_adjust = true;
        }
    } else {
        if cfo_abs <= 8 {
            card.cfo_tracking.is_adjust = false;
        }
    }
    if !card.cfo_tracking.is_adjust {
        return Ok(());
    }
    sign = if curr_cfo > 0 { 1 } else { -1 };
    if cfo_abs > 0x78 {
        crystal_cap = crystal_cap.wrapping_add(3i32.wrapping_mul(sign));
    } else if cfo_abs > 0x50 {
        crystal_cap = crystal_cap.wrapping_add(3i32.wrapping_mul(sign));
    } else if cfo_abs > 0x28 {
        crystal_cap = crystal_cap.wrapping_add(1 * sign);
    } else if cfo_abs > 0xc {
        crystal_cap = crystal_cap.wrapping_add(1 * sign);
    } else {
        return Ok(());
    }
    crystal_cap = crystal_cap.clamp(0, 0x7f);
    phy_cfo_set_crystal_cap(card, crystal_cap as u8, false)?;
    Ok(())
}

/// `rtw89_phy_cfo_reset`
pub(crate) fn phy_cfo_reset<L: Link>(card: &mut Card<L>) -> Done<L> {
    let mut cap: u8 = 0;
    card.cfo_tracking.def_x_cap =
        (card.cfo_tracking.crystal_cap_default as u32 & B_AX_XTAL_SC_MASK) as u8;
    card.cfo_tracking.is_adjust = false;
    if card.cfo_tracking.crystal_cap == card.cfo_tracking.def_x_cap {
        return Ok(());
    }
    cap = card.cfo_tracking.crystal_cap;
    cap = (cap as i32
        + (if cap > card.cfo_tracking.def_x_cap {
            -1
        } else {
            1
        })) as u8;
    phy_cfo_set_crystal_cap(card, cap, false)?;
    Ok(())
}

/// `rtw89_phy_cfo_statistics_reset`
pub(crate) fn phy_cfo_statistics_reset<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.cfo_tracking.cfo_tail = [0; 64];
    card.cfo_tracking.cfo_cnt = [0; 64];
    card.cfo_tracking.packet_count = 0;
    card.cfo_tracking.packet_count_pre = 0;
    card.cfo_tracking.cfo_avg_pre = 0;
    Ok(())
}

/// `rtw89_phy_edcca_thre_calc`
pub(crate) fn phy_edcca_thre_calc<L: Link>(card: &mut Card<L>) -> Done<L> {
    let edcca_regs = card.chip.edcca_regs;
    let mut th: u8 = 0;
    th = phy_edcca_get_thre_by_rssi(card)?;
    if th == card.bb.edcca_bak.th_old {
        return Ok(());
    }
    card.bb.edcca_bak.th_old = th;
    card.bb_set_at(
        edcca_regs.edcca_level,
        edcca_regs.edcca_mask,
        th as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        edcca_regs.edcca_level,
        edcca_regs.edcca_p_mask,
        th as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        edcca_regs.ppdu_level,
        edcca_regs.ppdu_mask,
        th as u32,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_ccx_get_report`
pub(crate) fn phy_ccx_get_report<L: Link>(
    card: &mut Card<L>,
    report: u16,
    score: u16,
) -> Done<L, u16> {
    let mut numer: u32 = 0;
    let mut ret: u16 = 0;
    numer = report as u32 * score as u32 + (card.bb.env_monitor.ccx_period as u32 >> 1);
    if card.bb.env_monitor.ccx_period != 0 {
        ret = numer
            .checked_div(card.bb.env_monitor.ccx_period as u32)
            .unwrap_or(0) as u16;
    }
    Ok((if ret >= score {
        score as i32 - 1
    } else {
        ret as i32
    }) as u16)
}

/// `rtw89_phy_ccx_idx_to_us`
pub(crate) fn phy_ccx_idx_to_us<L: Link>(card: &mut Card<L>, idx: u16) -> Done<L, u32> {
    Ok((idx as u32).wrapping_shl(2 + card.bb.env_monitor.ccx_unit_idx as u32))
}

/// `rtw89_phy_ccx_us_to_idx`
pub(crate) fn phy_ccx_us_to_idx<L: Link>(card: &mut Card<L>, time_us: u32) -> Done<L, u16> {
    Ok(time_us.wrapping_shr(2 + card.bb.env_monitor.ccx_unit_idx as u32) as u16)
}

/// `rtw89_is_rtl885xb`
pub(crate) fn is_rtl885xb<L: Link>(card: &mut Card<L>) -> Done<L, bool> {
    Ok(false)
}

/// `rtw89_phy_get_ie_bitmap_addr`
pub(crate) fn phy_get_ie_bitmap_addr<L: Link>(card: &mut Card<L>, ie_page: u32) -> Done<L, u32> {
    let phy = card.chip.phy_def;
    let ie_page_shift: u8 = 2;
    if ie_page == RTW89_EHT_PKT {
        return Ok(phy.physt_bmp_eht);
    }
    Ok(phy
        .physt_bmp_start
        .wrapping_add(ie_page.wrapping_shl(ie_page_shift as u32)))
}

/// `rtw89_physts_ie_page_valid`
pub(crate) fn physts_ie_page_valid<L: Link>(
    card: &mut Card<L>,
    ie_page: &mut u32,
) -> Done<L, bool> {
    let chip = card.chip;
    if *ie_page >= RTW89_PHYSTS_BITMAP_NUM || *ie_page == RTW89_RSVD_9 {
        return Ok(false);
    } else if *ie_page > RTW89_RSVD_9 && *ie_page < RTW89_EHT_PKT {
        *ie_page = (*ie_page).wrapping_sub(1);
    }
    if *ie_page == RTW89_EHT_PKT && chip.chip_gen == RTW89_CHIP_AX {
        return Ok(false);
    }
    Ok(true)
}

/// `rtw89_phy_dig_para_reset`
pub(crate) fn phy_dig_para_reset<L: Link>(card: &mut Card<L>) -> Done<L> {
    card.bb.dig.cur_gaincode.lna_idx = 6;
    card.bb.dig.cur_gaincode.tia_idx = 1;
    card.bb.dig.cur_gaincode.rxb_idx = 0x1f;
    card.bb.dig.force_gaincode.lna_idx = 6;
    card.bb.dig.force_gaincode.tia_idx = 1;
    card.bb.dig.force_gaincode.rxb_idx = 0x1f;
    card.bb.dig.dyn_igi_max = IGI_MAX_PERFORMANCE_MODE;
    card.bb.dig.dyn_igi_min = 0x20;
    card.bb.dig.dyn_pd_th_max = 0;
    card.bb.dig.dyn_pd_max_cnt = 0;
    card.bb.dig.pd_low_th_ofst = PD_LOW_TH_OFFSET;
    card.bb.dig.is_linked_pre = false;
    Ok(())
}

/// `rtw89_write_bb_wrap_flush`
pub(crate) fn write_bb_wrap_flush<L: Link>(card: &mut Card<L>, addr: u32, data: u32) -> Done<L> {
    let mut flush_addr: u32 = 0;
    let mut val32: u32 = 0;
    flush_addr = 0;
    if flush_addr != 0 {
        val32 = card.read(flush_addr)?;
        card.write(flush_addr, val32)?;
    }
    card.write(addr, data)?;
    Ok(())
}

/// `rtw89_phy_dig_lna_idx_by_rssi`
pub(crate) fn phy_dig_lna_idx_by_rssi<L: Link>(card: &mut Card<L>, rssi: u8) -> Done<L, u8> {
    let mut lna_idx: u8 = 0;
    if rssi < card.bb.dig.igi_rssi_th[0] {
        lna_idx = 6;
    } else if rssi < card.bb.dig.igi_rssi_th[1] {
        lna_idx = 5;
    } else if rssi < card.bb.dig.igi_rssi_th[2] {
        lna_idx = 4;
    } else if rssi < card.bb.dig.igi_rssi_th[3] {
        lna_idx = 3;
    } else if rssi < card.bb.dig.igi_rssi_th[4] {
        lna_idx = 2;
    } else {
        lna_idx = 1;
    }
    Ok(lna_idx)
}

/// `rtw89_phy_dig_rxb_idx_by_rssi`
pub(crate) fn phy_dig_rxb_idx_by_rssi<L: Link>(
    card: &mut Card<L>,
    rssi: u8,
    set: &AgcGaincodeSet,
) -> Done<L, u8> {
    let lna_gain: i8 = card.bb.dig.lna_gain[set.lna_idx as usize];
    let tia_gain: i8 = card.bb.dig.tia_gain[set.tia_idx as usize];
    let wb_rssi: i32 = (rssi as i32 + lna_gain as i32) + tia_gain as i32;
    let mut rxb_idx_tmp: i32 = 0x78;
    let mut rxb_idx: u8 = 0;
    rxb_idx_tmp = rxb_idx_tmp.wrapping_add(
        (card.bb.dig.ib_pkpwr as i32 - card.bb.dig.ib_pbk as i32).wrapping_sub(wb_rssi),
    );
    rxb_idx = rxb_idx_tmp.clamp(0, 0x1f) as u8;
    Ok(rxb_idx)
}

/// `rtw89_phy_dig_tia_idx_by_rssi`
pub(crate) fn phy_dig_tia_idx_by_rssi<L: Link>(card: &mut Card<L>, rssi: u8) -> Done<L, u8> {
    let mut tia_idx: u8 = 0;
    if rssi < card.bb.dig.igi_rssi_th[0] {
        tia_idx = 1;
    } else {
        tia_idx = 0;
    }
    Ok(tia_idx)
}

/// `rtw89_phy_dig_set_lna_idx`
pub(crate) fn phy_dig_set_lna_idx<L: Link>(card: &mut Card<L>, lna_idx: u8) -> Done<L> {
    let dig_regs = card.chip.dig_regs;
    card.bb_set_at(
        dig_regs.p0_lna_init.addr,
        dig_regs.p0_lna_init.mask,
        lna_idx as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.p1_lna_init.addr,
        dig_regs.p1_lna_init.mask,
        lna_idx as u32,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_dig_set_rxb_idx`
pub(crate) fn phy_dig_set_rxb_idx<L: Link>(card: &mut Card<L>, rxb_idx: u8) -> Done<L> {
    let dig_regs = card.chip.dig_regs;
    card.bb_set_at(
        dig_regs.p0_rxb_init.addr,
        dig_regs.p0_rxb_init.mask,
        rxb_idx as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.p1_rxb_init.addr,
        dig_regs.p1_rxb_init.mask,
        rxb_idx as u32,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_dig_set_tia_idx`
pub(crate) fn phy_dig_set_tia_idx<L: Link>(card: &mut Card<L>, tia_idx: u8) -> Done<L> {
    let dig_regs = card.chip.dig_regs;
    card.bb_set_at(
        dig_regs.p0_tia_init.addr,
        dig_regs.p0_tia_init.mask,
        tia_idx as u32,
        card.bb.phy_idx as u8,
    )?;
    card.bb_set_at(
        dig_regs.p1_tia_init.addr,
        dig_regs.p1_tia_init.mask,
        tia_idx as u32,
        card.bb.phy_idx as u8,
    )?;
    Ok(())
}

/// `rtw89_phy_edcca_get_thre_by_rssi`
pub(crate) fn phy_edcca_get_thre_by_rssi<L: Link>(card: &mut Card<L>) -> Done<L, u8> {
    let is_linked: bool = card.total_sta_assoc > 0;
    let rssi_min: u8 = (card.bb.ch_info.rssi_min as u32 >> 1) as u8;
    let mut edcca_thre: u8 = 0;
    if !is_linked {
        edcca_thre = 0xf9;
    } else {
        edcca_thre = (((rssi_min as i32 - 0x6e) + 0x80) as u32 - EDCCA_TH_REF) as u8;
        edcca_thre = edcca_thre.max(0x42);
    }
    Ok(edcca_thre)
}

pub(crate) static FA_TH_2G: [u16; 4] = [0x16, 0x2c, 0x42, 0x58];

pub(crate) static FA_TH_5G: [u16; 4] = [4, 8, 0xc, 0x10];

pub(crate) static FA_TH_NOLINK: [u16; 4] = [0xc4, 0x160, 0x1b8, 0x210];

pub(crate) static IGI_MAX_PERFORMANCE_MODE: u8 = 0x5a;

pub(crate) static IGI_RSSI_TH: [u8; 5] = [0x44, 0x54, 0x5a, 0x62, 0x68];

pub(crate) static PD_LOW_TH_OFFSET: u8 = 0x10;

pub(crate) static RSSI_NOLINK: u8 = 0x16;

pub(crate) static BB_WRAP_REGS: BbWrapRegs = BbWrapRegs {
    pwr_macid_lmt: R_BE_PWR_MACID_LMT_BASE,
    pwr_macid_path: R_BE_PWR_MACID_PATH_BASE,
};

pub(crate) static CCX_REGS: CcxRegs = CcxRegs {
    setting_addr: R_CCX,
    edcca_opt_mask: B_CCX_EDCCA_OPT_MSK_V1,
    measurement_trig_mask: B_MEASUREMENT_TRIG_MSK,
    trig_opt_mask: B_CCX_TRIG_OPT_MSK,
    en_mask: B_CCX_EN_MSK,
    ifs_cnt_addr: R_IFS_COUNTER,
    ifs_clm_period_mask: B_IFS_CLM_PERIOD_MSK,
    ifs_clm_cnt_unit_mask: B_IFS_CLM_COUNTER_UNIT_MSK,
    ifs_clm_cnt_clear_mask: B_IFS_COUNTER_CLR_MSK,
    ifs_collect_en_mask: B_IFS_COLLECT_EN,
    ifs_t1_addr: R_IFS_T1,
    ifs_t1_th_h_mask: B_IFS_T1_TH_HIGH_MSK,
    ifs_t1_en_mask: B_IFS_T1_EN_MSK,
    ifs_t1_th_l_mask: B_IFS_T1_TH_LOW_MSK,
    ifs_t2_addr: R_IFS_T2,
    ifs_t2_th_h_mask: B_IFS_T2_TH_HIGH_MSK,
    ifs_t2_en_mask: B_IFS_T2_EN_MSK,
    ifs_t2_th_l_mask: B_IFS_T2_TH_LOW_MSK,
    ifs_t3_addr: R_IFS_T3,
    ifs_t3_th_h_mask: B_IFS_T3_TH_HIGH_MSK,
    ifs_t3_en_mask: B_IFS_T3_EN_MSK,
    ifs_t3_th_l_mask: B_IFS_T3_TH_LOW_MSK,
    ifs_t4_addr: R_IFS_T4,
    ifs_t4_th_h_mask: B_IFS_T4_TH_HIGH_MSK,
    ifs_t4_en_mask: B_IFS_T4_EN_MSK,
    ifs_t4_th_l_mask: B_IFS_T4_TH_LOW_MSK,
    ifs_clm_tx_cnt_addr: R_IFS_CLM_TX_CNT_V1,
    ifs_clm_edcca_excl_cca_fa_mask: B_IFS_CLM_EDCCA_EXCLUDE_CCA_FA_MSK,
    ifs_clm_tx_cnt_msk: B_IFS_CLM_TX_CNT_MSK,
    ifs_clm_cca_addr: R_IFS_CLM_CCA_V1,
    ifs_clm_ofdmcca_excl_fa_mask: B_IFS_CLM_OFDMCCA_EXCLUDE_FA_MSK,
    ifs_clm_cckcca_excl_fa_mask: B_IFS_CLM_CCKCCA_EXCLUDE_FA_MSK,
    ifs_clm_fa_addr: R_IFS_CLM_FA_V1,
    ifs_clm_ofdm_fa_mask: B_IFS_CLM_OFDM_FA_MSK,
    ifs_clm_cck_fa_mask: B_IFS_CLM_CCK_FA_MSK,
    ifs_his_addr: R_IFS_HIS_V1,
    ifs_his_addr2: R_IFS_HIS_V1,
    ifs_t4_his_mask: B_IFS_T4_HIS_MSK,
    ifs_t3_his_mask: B_IFS_T3_HIS_MSK,
    ifs_t2_his_mask: B_IFS_T2_HIS_MSK,
    ifs_t1_his_mask: B_IFS_T1_HIS_MSK,
    ifs_avg_l_addr: R_IFS_AVG_L_V1,
    ifs_t2_avg_mask: B_IFS_T2_AVG_MSK,
    ifs_t1_avg_mask: B_IFS_T1_AVG_MSK,
    ifs_avg_h_addr: R_IFS_AVG_H_V1,
    ifs_t4_avg_mask: B_IFS_T4_AVG_MSK,
    ifs_t3_avg_mask: B_IFS_T3_AVG_MSK,
    ifs_cca_l_addr: R_IFS_CCA_L_V1,
    ifs_t2_cca_mask: B_IFS_T2_CCA_MSK,
    ifs_t1_cca_mask: B_IFS_T1_CCA_MSK,
    ifs_cca_h_addr: R_IFS_CCA_H_V1,
    ifs_t4_cca_mask: B_IFS_T4_CCA_MSK,
    ifs_t3_cca_mask: B_IFS_T3_CCA_MSK,
    ifs_total_addr: R_IFSCNT_V1,
    ifs_cnt_done_mask: B_IFSCNT_DONE_MSK,
    ifs_total_mask: B_IFSCNT_TOTAL_CNT_MSK,
    nhm_config: R_NHM_CFG,
    nhm_en_mask: B_NHM_EN_MSK,
    nhm_method: R_NHM_TH9,
    nhm_pwr_method_msk: B_NHM_PWDB_METHOD_MSK,
};

pub(crate) static CFO_REGS: CfoRegs = CfoRegs {
    comp: R_DCFO_WEIGHT_BE,
    weighting_mask: B_DCFO_WEIGHT_MSK_BE,
    comp_seg0: R_DCFO_OPT_BE,
    valid_0_mask: B_DCFO_OPT_EN_BE,
};

pub(crate) static CH_BASE_TABLE: [u8; 16] = [
    1, 0xff, 0x24, 0x64, 0x84, 0x95, 0xff, 1, 0x21, 0x41, 0x61, 0x81, 0xa1, 0xc1, 0xe1, 0xff,
];

pub(crate) static NCTL_REGS: NctlRegs = NctlRegs {
    cfg: R_NCTL_CFG,
    rw: R_NCTL_RW,
};

pub(crate) static PHY_GEN_BE: PhyGenDef = PhyGenDef {
    physt_bmp_start: R_PHY_STS_BITMAP_ADDR_START,
    physt_bmp_eht: R_PHY_STS_BITMAP_EHT,
    ccx: &CCX_REGS,
    physts: &PHYSTS_REGS,
    cfo: &CFO_REGS,
    bb_wrap: &BB_WRAP_REGS,
    nctl: &NCTL_REGS,
};

pub(crate) static PHYSTS_REGS: PhystsRegs = PhystsRegs {
    setting_addr: R_PLCP_HISTOGRAM,
    dis_trigger_fail_mask: B_STS_DIS_TRIG_BY_FAIL,
    dis_trigger_brk_mask: B_STS_DIS_TRIG_BY_BRK,
};
