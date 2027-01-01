// What the modules made from the guide remember and read: its structures, only with the fields that
// they use.
#![allow(dead_code)]

/// `rtw89_agc_gaincode_set`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AgcGaincodeSet {
    pub lna_idx: u8,
    pub tia_idx: u8,
    pub rxb_idx: u8,
}

impl AgcGaincodeSet {
    pub const NONE: Self = Self {
        lna_idx: 0,
        tia_idx: 0,
        rxb_idx: 0,
    };
}

/// `anon_ax_be`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gains {
    pub ax: PhyBbGainInfo,
    pub be: PhyBbGainInfoBe,
}

impl Gains {
    pub const NONE: Self = Self {
        ax: PhyBbGainInfo::NONE,
        be: PhyBbGainInfoBe::NONE,
    };
}

/// `anon_lna_tia_lna_mask`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AnonLnaTiaLnaMask {
    pub lna: [u32; 2],
    pub tia_lna: [u32; 2],
    pub mask: u32,
}

impl AnonLnaTiaLnaMask {
    pub const NONE: Self = Self {
        lna: [0; 2],
        tia_lna: [0; 2],
        mask: 0,
    };
}

/// `rtw89_antdiv_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AntdivInfo {
    pub target_stats: AntdivStats,
    pub main_stats: AntdivStats,
    pub aux_stats: AntdivStats,
    pub rssi_pre: u8,
    pub get_stats: bool,
}

impl AntdivInfo {
    pub const NONE: Self = Self {
        target_stats: AntdivStats::NONE,
        main_stats: AntdivStats::NONE,
        aux_stats: AntdivStats::NONE,
        rssi_pre: 0,
        get_stats: false,
    };
}

/// `rtw89_antdiv_stats`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AntdivStats {
    pub pkt_cnt_cck: u16,
    pub pkt_cnt_ofdm: u16,
    pub pkt_cnt_non_legacy: u16,
    pub evm: u32,
}

impl AntdivStats {
    pub const NONE: Self = Self {
        pkt_cnt_cck: 0,
        pkt_cnt_ofdm: 0,
        pkt_cnt_non_legacy: 0,
        evm: 0,
    };
}

/// `rtw89_bb_ctx`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BbCtx {
    pub phy_idx: u32,
    pub env_monitor: EnvMonitorInfo,
    pub dig: DigInfo,
    pub ch_info: PhyChInfo,
    pub edcca_bak: EdccaBak,
    pub diag: DiagBb,
    pub chan_idx_code: ChanIdxCode,
}

impl BbCtx {
    pub const NONE: Self = Self {
        phy_idx: 0,
        env_monitor: EnvMonitorInfo::NONE,
        dig: DigInfo::NONE,
        ch_info: PhyChInfo::NONE,
        edcca_bak: EdccaBak::NONE,
        diag: DiagBb::NONE,
        chan_idx_code: ChanIdxCode::NONE,
    };
}

/// `rtw89_bb_wrap_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BbWrapRegs {
    pub pwr_macid_lmt: u32,
    pub pwr_macid_path: u32,
}

impl BbWrapRegs {
    pub const NONE: Self = Self {
        pwr_macid_lmt: 0,
        pwr_macid_path: 0,
    };
}

/// `rtw89_btc`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Btc {
    pub dm: BtcDm,
    pub mdinfo: BtcModule,
    pub ant_type: u8,
    pub btg_pos: u8,
}

impl Btc {
    pub const NONE: Self = Self {
        dm: BtcDm::NONE,
        mdinfo: BtcModule::NONE,
        ant_type: 0,
        btg_pos: 0,
    };
}

/// `rtw89_btc_ant_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BtcAntInfo {
    pub kind: u8,
    pub num: u8,
    pub isolation: u8,
    pub single_pos: u8,
    pub stream_cnt: u8,
    pub btg_pos: u8,
    pub diversity: u8,
}

impl BtcAntInfo {
    pub const NONE: Self = Self {
        kind: 0,
        num: 0,
        isolation: 0,
        single_pos: 0,
        stream_cnt: 0,
        btg_pos: 0,
        diversity: 0,
    };
}

/// `rtw89_btc_dm`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BtcDm {
    pub error: BtcDmErrorMap,
    pub ant_xmap: [[u8; 3]; 2],
}

impl BtcDm {
    pub const NONE: Self = Self {
        error: BtcDmErrorMap::NONE,
        ant_xmap: [[0; 3]; 2],
    };
}

/// `rtw89_btc_dm_emap`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BtcDmEmap {
    pub rfe_type0: u32,
}

impl BtcDmEmap {
    pub const NONE: Self = Self { rfe_type0: 0 };
}

/// `rtw89_btc_dm_error_map`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BtcDmErrorMap {
    pub map: BtcDmEmap,
}

impl BtcDmErrorMap {
    pub const NONE: Self = Self {
        map: BtcDmEmap::NONE,
    };
}

/// `rtw89_btc_module`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BtcModule {
    pub rfe_type: u8,
    pub wa_type: u8,
    pub kt_ver: u8,
    pub kt_ver_adie: u8,
    pub bt0_pos: u8,
    pub bt0_sw_type: u8,
    pub bt_solo: u8,
    pub ant: BtcAntInfo,
}

impl BtcModule {
    pub const NONE: Self = Self {
        rfe_type: 0,
        wa_type: 0,
        kt_ver: 0,
        kt_ver_adie: 0,
        bt0_pos: 0,
        bt0_sw_type: 0,
        bt_solo: 0,
        ant: BtcAntInfo::NONE,
    };
}

/// `rtw89_ccx_para_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CcxParaInfo {
    pub rac_lv: u32,
    pub mntr_time: u16,
    pub ifs_clm_app: u32,
    pub ifs_clm_manual_th_times: u32,
    pub ifs_clm_manual_th0: u32,
}

impl CcxParaInfo {
    pub const NONE: Self = Self {
        rac_lv: 0,
        mntr_time: 0,
        ifs_clm_app: 0,
        ifs_clm_manual_th_times: 0,
        ifs_clm_manual_th0: 0,
    };
}

/// `rtw89_ccx_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CcxRegs {
    pub setting_addr: u32,
    pub edcca_opt_mask: u32,
    pub measurement_trig_mask: u32,
    pub trig_opt_mask: u32,
    pub en_mask: u32,
    pub ifs_cnt_addr: u32,
    pub ifs_clm_period_mask: u32,
    pub ifs_clm_cnt_unit_mask: u32,
    pub ifs_clm_cnt_clear_mask: u32,
    pub ifs_collect_en_mask: u32,
    pub ifs_t1_addr: u32,
    pub ifs_t1_th_h_mask: u32,
    pub ifs_t1_en_mask: u32,
    pub ifs_t1_th_l_mask: u32,
    pub ifs_t2_addr: u32,
    pub ifs_t2_th_h_mask: u32,
    pub ifs_t2_en_mask: u32,
    pub ifs_t2_th_l_mask: u32,
    pub ifs_t3_addr: u32,
    pub ifs_t3_th_h_mask: u32,
    pub ifs_t3_en_mask: u32,
    pub ifs_t3_th_l_mask: u32,
    pub ifs_t4_addr: u32,
    pub ifs_t4_th_h_mask: u32,
    pub ifs_t4_en_mask: u32,
    pub ifs_t4_th_l_mask: u32,
    pub ifs_clm_tx_cnt_addr: u32,
    pub ifs_clm_edcca_excl_cca_fa_mask: u32,
    pub ifs_clm_tx_cnt_msk: u32,
    pub ifs_clm_cca_addr: u32,
    pub ifs_clm_ofdmcca_excl_fa_mask: u32,
    pub ifs_clm_cckcca_excl_fa_mask: u32,
    pub ifs_clm_fa_addr: u32,
    pub ifs_clm_ofdm_fa_mask: u32,
    pub ifs_clm_cck_fa_mask: u32,
    pub ifs_his_addr: u32,
    pub ifs_his_addr2: u32,
    pub ifs_t4_his_mask: u32,
    pub ifs_t3_his_mask: u32,
    pub ifs_t2_his_mask: u32,
    pub ifs_t1_his_mask: u32,
    pub ifs_avg_l_addr: u32,
    pub ifs_t2_avg_mask: u32,
    pub ifs_t1_avg_mask: u32,
    pub ifs_avg_h_addr: u32,
    pub ifs_t4_avg_mask: u32,
    pub ifs_t3_avg_mask: u32,
    pub ifs_cca_l_addr: u32,
    pub ifs_t2_cca_mask: u32,
    pub ifs_t1_cca_mask: u32,
    pub ifs_cca_h_addr: u32,
    pub ifs_t4_cca_mask: u32,
    pub ifs_t3_cca_mask: u32,
    pub ifs_total_addr: u32,
    pub ifs_cnt_done_mask: u32,
    pub ifs_total_mask: u32,
    pub nhm_config: u32,
    pub nhm_en_mask: u32,
    pub nhm_method: u32,
    pub nhm_pwr_method_msk: u32,
}

impl CcxRegs {
    pub const NONE: Self = Self {
        setting_addr: 0,
        edcca_opt_mask: 0,
        measurement_trig_mask: 0,
        trig_opt_mask: 0,
        en_mask: 0,
        ifs_cnt_addr: 0,
        ifs_clm_period_mask: 0,
        ifs_clm_cnt_unit_mask: 0,
        ifs_clm_cnt_clear_mask: 0,
        ifs_collect_en_mask: 0,
        ifs_t1_addr: 0,
        ifs_t1_th_h_mask: 0,
        ifs_t1_en_mask: 0,
        ifs_t1_th_l_mask: 0,
        ifs_t2_addr: 0,
        ifs_t2_th_h_mask: 0,
        ifs_t2_en_mask: 0,
        ifs_t2_th_l_mask: 0,
        ifs_t3_addr: 0,
        ifs_t3_th_h_mask: 0,
        ifs_t3_en_mask: 0,
        ifs_t3_th_l_mask: 0,
        ifs_t4_addr: 0,
        ifs_t4_th_h_mask: 0,
        ifs_t4_en_mask: 0,
        ifs_t4_th_l_mask: 0,
        ifs_clm_tx_cnt_addr: 0,
        ifs_clm_edcca_excl_cca_fa_mask: 0,
        ifs_clm_tx_cnt_msk: 0,
        ifs_clm_cca_addr: 0,
        ifs_clm_ofdmcca_excl_fa_mask: 0,
        ifs_clm_cckcca_excl_fa_mask: 0,
        ifs_clm_fa_addr: 0,
        ifs_clm_ofdm_fa_mask: 0,
        ifs_clm_cck_fa_mask: 0,
        ifs_his_addr: 0,
        ifs_his_addr2: 0,
        ifs_t4_his_mask: 0,
        ifs_t3_his_mask: 0,
        ifs_t2_his_mask: 0,
        ifs_t1_his_mask: 0,
        ifs_avg_l_addr: 0,
        ifs_t2_avg_mask: 0,
        ifs_t1_avg_mask: 0,
        ifs_avg_h_addr: 0,
        ifs_t4_avg_mask: 0,
        ifs_t3_avg_mask: 0,
        ifs_cca_l_addr: 0,
        ifs_t2_cca_mask: 0,
        ifs_t1_cca_mask: 0,
        ifs_cca_h_addr: 0,
        ifs_t4_cca_mask: 0,
        ifs_t3_cca_mask: 0,
        ifs_total_addr: 0,
        ifs_cnt_done_mask: 0,
        ifs_total_mask: 0,
        nhm_config: 0,
        nhm_en_mask: 0,
        nhm_method: 0,
        nhm_pwr_method_msk: 0,
    };
}

/// `rtw89_cfo_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CfoRegs {
    pub comp: u32,
    pub weighting_mask: u32,
    pub comp_seg0: u32,
    pub valid_0_mask: u32,
}

impl CfoRegs {
    pub const NONE: Self = Self {
        comp: 0,
        weighting_mask: 0,
        comp_seg0: 0,
        valid_0_mask: 0,
    };
}

/// `rtw89_cfo_tracking_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CfoTrackingInfo {
    pub cfo_timer_ms: u16,
    pub cfo_trig_by_timer_en: bool,
    pub phy_cfo_status: u32,
    pub cfo_ul_ofdma_acc_mode: u32,
    pub phy_cfo_trk_cnt: u8,
    pub is_adjust: bool,
    pub rtw89_multi_cfo_mode: u32,
    pub apply_compensation: bool,
    pub crystal_cap: u8,
    pub crystal_cap_default: u8,
    pub def_x_cap: u8,
    pub x_cap_ofst: i8,
    pub cfo_tail: [i32; 64],
    pub cfo_cnt: [u16; 64],
    pub cfo_avg_pre: i32,
    pub cfo_avg: [i32; 64],
    pub pre_cfo_avg: [i32; 64],
    pub dcfo_avg: i32,
    pub dcfo_avg_pre: i32,
    pub packet_count: u32,
    pub packet_count_pre: u32,
    pub residual_cfo_acc: i32,
    pub divergence_lock_en: bool,
    pub x_cap_lb: u8,
    pub x_cap_ub: u8,
    pub lock_cnt: u8,
}

impl CfoTrackingInfo {
    pub const NONE: Self = Self {
        cfo_timer_ms: 0,
        cfo_trig_by_timer_en: false,
        phy_cfo_status: 0,
        cfo_ul_ofdma_acc_mode: 0,
        phy_cfo_trk_cnt: 0,
        is_adjust: false,
        rtw89_multi_cfo_mode: 0,
        apply_compensation: false,
        crystal_cap: 0,
        crystal_cap_default: 0,
        def_x_cap: 0,
        x_cap_ofst: 0,
        cfo_tail: [0; 64],
        cfo_cnt: [0; 64],
        cfo_avg_pre: 0,
        cfo_avg: [0; 64],
        pre_cfo_avg: [0; 64],
        dcfo_avg: 0,
        dcfo_avg_pre: 0,
        packet_count: 0,
        packet_count_pre: 0,
        residual_cfo_acc: 0,
        divergence_lock_en: false,
        x_cap_lb: 0,
        x_cap_ub: 0,
        lock_cnt: 0,
    };
}

/// `rtw89_chan`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chan {
    pub channel: u8,
    pub primary_channel: u8,
    pub band_type: u32,
    pub band_width: u32,
    pub freq: u32,
    pub subband_type: u32,
    pub tx_comp_band: u32,
    pub pri_ch_idx: u32,
    pub pri_sb_idx: u8,
}

impl Chan {
    pub const NONE: Self = Self {
        channel: 0,
        primary_channel: 0,
        band_type: 0,
        band_width: 0,
        freq: 0,
        subband_type: 0,
        tx_comp_band: 0,
        pri_ch_idx: 0,
        pri_sb_idx: 0,
    };
}

/// `rtw89_chan_idx_code`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChanIdxCode {
    pub center_ch: u8,
    pub primary_ch: u8,
}

impl ChanIdxCode {
    pub const NONE: Self = Self {
        center_ch: 0,
        primary_ch: 0,
    };
}

/// `rtw89_chanctx`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chanctx {
    pub chan: Chan,
}

impl Chanctx {
    pub const NONE: Self = Self { chan: Chan::NONE };
}

/// `rtw89_channel_help_params`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChannelHelpParams {
    pub tx_en: u32,
}

impl ChannelHelpParams {
    pub const NONE: Self = Self { tx_en: 0 };
}

/// `rtw89_chip_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChipInfo {
    pub chip_id: u32,
    pub chip_gen: u32,
    pub mac_def: &'static MacGenDef,
    pub phy_def: &'static PhyGenDef,
    pub fifo_size: u32,
    pub dle_scc_rsvd_size: u32,
    pub rsvd_ple_ofst: u32,
    pub qta_def: QtaDef,
    pub wde_qempty_acq_grpnum: u8,
    pub wde_qempty_mgq_grpsel: u8,
    pub rf_base_addr: [u32; 2],
    pub support_macid_num: u8,
    pub support_noise: bool,
    pub ul_tb_waveform_ctrl: bool,
    pub hw_sec_hdr: bool,
    pub rf_path_num: u8,
    pub tx_nss: u8,
    pub rx_nss: u8,
    pub acam_num: u8,
    pub bacam_ver: u32,
    pub addrcam_ver: u8,
    pub ppdu_max_usr: u8,
    pub sec_ctrl_efuse_size: u8,
    pub physical_efuse_size: u32,
    pub logical_efuse_size: u32,
    pub limit_efuse_size: u32,
    pub dav_phy_efuse_size: u32,
    pub dav_log_efuse_size: u32,
    pub phycap_addr: u32,
    pub phycap_size: u32,
    pub dig_regs: &'static DigRegs,
    pub tssi_dbw_table: &'static PhyTssiDbwTable,
    pub txpwr_factor_bb: u8,
    pub txpwr_factor_rf: u8,
    pub txpwr_factor_mac: u8,
    pub para_ver: u32,
    pub h2c_cctl_func_id: u32,
    pub hci_func_en_addr: u32,
    pub h2c_ctrl_reg: u32,
    pub h2c_regs: &'static [u32],
    pub h2c_counter_reg: RegDef,
    pub c2h_ctrl_reg: u32,
    pub c2h_regs: &'static [u32],
    pub c2h_counter_reg: RegDef,
    pub page_regs: &'static PageRegs,
    pub cfo_hw_comp: bool,
    pub dcfo_comp: &'static RegDef,
    pub dcfo_comp_sft: u8,
    pub imr_info: &'static ImrInfo,
    pub imr_dmac_table: &'static ImrTable,
    pub imr_cmac_table: &'static ImrTable,
    pub rrsr_cfgs: &'static RrsrCfgs,
    pub bss_clr_vld: RegDef,
    pub bss_clr_map_reg: u32,
    pub rfkill_init: &'static RfkillRegs,
    pub rfkill_get: RegDef,
    pub dma_ch_mask: u32,
    pub edcca_regs: &'static EdccaRegs,
    pub xtal_info: &'static XtalInfo,
}

impl ChipInfo {
    pub const NONE: Self = Self {
        chip_id: 0,
        chip_gen: 0,
        mac_def: &MacGenDef::NONE,
        phy_def: &PhyGenDef::NONE,
        fifo_size: 0,
        dle_scc_rsvd_size: 0,
        rsvd_ple_ofst: 0,
        qta_def: QtaDef::NONE,
        wde_qempty_acq_grpnum: 0,
        wde_qempty_mgq_grpsel: 0,
        rf_base_addr: [0; 2],
        support_macid_num: 0,
        support_noise: false,
        ul_tb_waveform_ctrl: false,
        hw_sec_hdr: false,
        rf_path_num: 0,
        tx_nss: 0,
        rx_nss: 0,
        acam_num: 0,
        bacam_ver: 0,
        addrcam_ver: 0,
        ppdu_max_usr: 0,
        sec_ctrl_efuse_size: 0,
        physical_efuse_size: 0,
        logical_efuse_size: 0,
        limit_efuse_size: 0,
        dav_phy_efuse_size: 0,
        dav_log_efuse_size: 0,
        phycap_addr: 0,
        phycap_size: 0,
        dig_regs: &DigRegs::NONE,
        tssi_dbw_table: &PhyTssiDbwTable::NONE,
        txpwr_factor_bb: 0,
        txpwr_factor_rf: 0,
        txpwr_factor_mac: 0,
        para_ver: 0,
        h2c_cctl_func_id: 0,
        hci_func_en_addr: 0,
        h2c_ctrl_reg: 0,
        h2c_regs: &[],
        h2c_counter_reg: RegDef::NONE,
        c2h_ctrl_reg: 0,
        c2h_regs: &[],
        c2h_counter_reg: RegDef::NONE,
        page_regs: &PageRegs::NONE,
        cfo_hw_comp: false,
        dcfo_comp: &RegDef::NONE,
        dcfo_comp_sft: 0,
        imr_info: &ImrInfo::NONE,
        imr_dmac_table: &ImrTable::NONE,
        imr_cmac_table: &ImrTable::NONE,
        rrsr_cfgs: &RrsrCfgs::NONE,
        bss_clr_vld: RegDef::NONE,
        bss_clr_map_reg: 0,
        rfkill_init: &RfkillRegs::NONE,
        rfkill_get: RegDef::NONE,
        dma_ch_mask: 0,
        edcca_regs: &EdccaRegs::NONE,
        xtal_info: &XtalInfo::NONE,
    };
}

/// `rtw89_dack_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DackInfo {
    pub dack_done: bool,
    pub msbk_d: [[[u8; 16]; 2]; 2],
    pub dadck_d: [[u8; 2]; 2],
    pub addck_d: [[u16; 2]; 2],
    pub biask_d: [[u16; 2]; 2],
    pub dack_cnt: u32,
    pub addck_timeout: [bool; 2],
    pub dadck_timeout: [bool; 2],
    pub msbk_timeout: [bool; 2],
}

impl DackInfo {
    pub const NONE: Self = Self {
        dack_done: false,
        msbk_d: [[[0; 16]; 2]; 2],
        dadck_d: [[0; 2]; 2],
        addck_d: [[0; 2]; 2],
        biask_d: [[0; 2]; 2],
        dack_cnt: 0,
        addck_timeout: [false; 2],
        dadck_timeout: [false; 2],
        msbk_timeout: [false; 2],
    };
}

/// `rtw89_diag_bb`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DiagBb {
    pub diag_bb_bitmap: u32,
    pub diag_bb_cnt: [u32; 5],
}

impl DiagBb {
    pub const NONE: Self = Self {
        diag_bb_bitmap: 0,
        diag_bb_cnt: [0; 5],
    };
}

/// `rtw89_dig_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DigInfo {
    pub cur_gaincode: AgcGaincodeSet,
    pub force_gaincode_idx_en: bool,
    pub force_gaincode: AgcGaincodeSet,
    pub noisy_lv: u32,
    pub igi_rssi_th: [u8; 5],
    pub fa_th: [u16; 4],
    pub igi_rssi: u8,
    pub igi_fa_rssi: u8,
    pub fa_rssi_ofst: u8,
    pub dyn_igi_max: u8,
    pub dyn_igi_min: u8,
    pub dyn_pd_th_en: bool,
    pub dyn_pd_th_max: u8,
    pub dyn_pd_max_cnt: u8,
    pub pd_low_th_ofst: u8,
    pub ib_pbk: u8,
    pub ib_pkpwr: i8,
    pub lna_gain_a: [i8; 7],
    pub lna_gain_g: [i8; 7],
    pub lna_gain: [i8; 7],
    pub tia_gain_a: [i8; 2],
    pub tia_gain_g: [i8; 2],
    pub tia_gain: [i8; 2],
    pub bak_dig: u32,
    pub is_linked_pre: bool,
    pub bypass_dig: bool,
    pub pause_dig: bool,
}

impl DigInfo {
    pub const NONE: Self = Self {
        cur_gaincode: AgcGaincodeSet::NONE,
        force_gaincode_idx_en: false,
        force_gaincode: AgcGaincodeSet::NONE,
        noisy_lv: 0,
        igi_rssi_th: [0; 5],
        fa_th: [0; 4],
        igi_rssi: 0,
        igi_fa_rssi: 0,
        fa_rssi_ofst: 0,
        dyn_igi_max: 0,
        dyn_igi_min: 0,
        dyn_pd_th_en: false,
        dyn_pd_th_max: 0,
        dyn_pd_max_cnt: 0,
        pd_low_th_ofst: 0,
        ib_pbk: 0,
        ib_pkpwr: 0,
        lna_gain_a: [0; 7],
        lna_gain_g: [0; 7],
        lna_gain: [0; 7],
        tia_gain_a: [0; 2],
        tia_gain_g: [0; 2],
        tia_gain: [0; 2],
        bak_dig: 0,
        is_linked_pre: false,
        bypass_dig: false,
        pause_dig: false,
    };
}

/// `rtw89_dig_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DigRegs {
    pub seg0_pd_reg: u32,
    pub pd_lower_bound_mask: u32,
    pub pd_spatial_reuse_en: u32,
    pub bmode_pd_reg: u32,
    pub bmode_cca_rssi_limit_en: u32,
    pub bmode_pd_lower_bound_reg: u32,
    pub bmode_rssi_nocca_low_th_mask: u32,
    pub p0_lna_init: RegDef,
    pub p1_lna_init: RegDef,
    pub p0_tia_init: RegDef,
    pub p1_tia_init: RegDef,
    pub p0_rxb_init: RegDef,
    pub p1_rxb_init: RegDef,
    pub p0_p20_pagcugc_en: RegDef,
    pub p0_s20_pagcugc_en: RegDef,
    pub p1_p20_pagcugc_en: RegDef,
    pub p1_s20_pagcugc_en: RegDef,
}

impl DigRegs {
    pub const NONE: Self = Self {
        seg0_pd_reg: 0,
        pd_lower_bound_mask: 0,
        pd_spatial_reuse_en: 0,
        bmode_pd_reg: 0,
        bmode_cca_rssi_limit_en: 0,
        bmode_pd_lower_bound_reg: 0,
        bmode_rssi_nocca_low_th_mask: 0,
        p0_lna_init: RegDef::NONE,
        p1_lna_init: RegDef::NONE,
        p0_tia_init: RegDef::NONE,
        p1_tia_init: RegDef::NONE,
        p0_rxb_init: RegDef::NONE,
        p1_rxb_init: RegDef::NONE,
        p0_p20_pagcugc_en: RegDef::NONE,
        p0_s20_pagcugc_en: RegDef::NONE,
        p1_p20_pagcugc_en: RegDef::NONE,
        p1_s20_pagcugc_en: RegDef::NONE,
    };
}

/// `rtw89_dle_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DleInfo {
    pub rsvd_qt: &'static RsvdQuota,
    pub dle_input: &'static DleInput,
    pub qta_mode: u32,
    pub ple_pg_size: u16,
    pub ple_free_pg: u16,
    pub c0_rx_qta: u16,
    pub c1_rx_qta: u16,
}

impl DleInfo {
    pub const NONE: Self = Self {
        rsvd_qt: &RsvdQuota::NONE,
        dle_input: &DleInput::NONE,
        qta_mode: 0,
        ple_pg_size: 0,
        ple_free_pg: 0,
        c0_rx_qta: 0,
        c1_rx_qta: 0,
    };
}

/// `rtw89_dle_input`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DleInput {
    pub mpdu_info_tbl_b0: u32,
}

impl DleInput {
    pub const NONE: Self = Self {
        mpdu_info_tbl_b0: 0,
    };
}

/// `rtw89_dle_mem`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DleMem {
    pub mode: u32,
    pub wde_size: &'static DleSize,
    pub ple_size: &'static DleSize,
    pub wde_min_qt: &'static WdeQuota,
    pub wde_max_qt: &'static WdeQuota,
    pub ple_min_qt: &'static PleQuota,
    pub ple_max_qt: &'static PleQuota,
    pub rsvd_qt: &'static RsvdQuota,
    pub rsvd0_size: &'static DleRsvdSize,
    pub rsvd1_size: &'static DleRsvdSize,
    pub dle_input: &'static DleInput,
}

impl DleMem {
    pub const NONE: Self = Self {
        mode: 0,
        wde_size: &DleSize::NONE,
        ple_size: &DleSize::NONE,
        wde_min_qt: &WdeQuota::NONE,
        wde_max_qt: &WdeQuota::NONE,
        ple_min_qt: &PleQuota::NONE,
        ple_max_qt: &PleQuota::NONE,
        rsvd_qt: &RsvdQuota::NONE,
        rsvd0_size: &DleRsvdSize::NONE,
        rsvd1_size: &DleRsvdSize::NONE,
        dle_input: &DleInput::NONE,
    };
}

/// `rtw89_dle_rsvd_size`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DleRsvdSize {
    pub size: u32,
}

impl DleRsvdSize {
    pub const NONE: Self = Self { size: 0 };
}

/// `rtw89_dle_size`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DleSize {
    pub pge_size: u16,
    pub lnk_pge_num: u16,
    pub unlnk_pge_num: u16,
    pub srt_ofst: u32,
}

impl DleSize {
    pub const NONE: Self = Self {
        pge_size: 0,
        lnk_pge_num: 0,
        unlnk_pge_num: 0,
        srt_ofst: 0,
    };
}

/// `rtw89_dpk_bkup_para`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DpkBkupPara {
    pub band: u32,
    pub bw: u32,
    pub ch: u8,
    pub path_ok: u8,
    pub mdpd_en: u8,
    pub txagc_dpk: u8,
    pub ther_dpk: u8,
    pub gs: u8,
    pub pwsf: u16,
}

impl DpkBkupPara {
    pub const NONE: Self = Self {
        band: 0,
        bw: 0,
        ch: 0,
        path_ok: 0,
        mdpd_en: 0,
        txagc_dpk: 0,
        ther_dpk: 0,
        gs: 0,
        pwsf: 0,
    };
}

/// `rtw89_dpk_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DpkInfo {
    pub is_dpk_enable: bool,
    pub is_dpk_reload_en: bool,
    pub dpk_gs: [u8; 2],
    pub dc_i: [[u16; 2]; 2],
    pub dc_q: [[u16; 2]; 2],
    pub corr_val: [[u8; 2]; 2],
    pub corr_idx: [[u8; 2]; 2],
    pub cur_idx: [u8; 2],
    pub cur_k_set: u8,
    pub bp: [[DpkBkupPara; 2]; 2],
    pub max_dpk_txagc: [u8; 2],
    pub dpk_order: [u32; 2],
}

impl DpkInfo {
    pub const NONE: Self = Self {
        is_dpk_enable: false,
        is_dpk_reload_en: false,
        dpk_gs: [0; 2],
        dc_i: [[0; 2]; 2],
        dc_q: [[0; 2]; 2],
        corr_val: [[0; 2]; 2],
        corr_idx: [[0; 2]; 2],
        cur_idx: [0; 2],
        cur_k_set: 0,
        bp: [[DpkBkupPara::NONE; 2]; 2],
        max_dpk_txagc: [0; 2],
        dpk_order: [0; 2],
    };
}

/// `rtw89_edcca_bak`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EdccaBak {
    pub a: u8,
    pub p: u8,
    pub ppdu: u8,
    pub th_old: u8,
}

impl EdccaBak {
    pub const NONE: Self = Self {
        a: 0,
        p: 0,
        ppdu: 0,
        th_old: 0,
    };
}

/// `rtw89_edcca_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EdccaRegs {
    pub edcca_level: u32,
    pub edcca_mask: u32,
    pub edcca_p_mask: u32,
    pub ppdu_level: u32,
    pub ppdu_mask: u32,
    pub tx_collision_t2r_st: u32,
    pub tx_collision_t2r_st_mask: u32,
}

impl EdccaRegs {
    pub const NONE: Self = Self {
        edcca_level: 0,
        edcca_mask: 0,
        edcca_p_mask: 0,
        ppdu_level: 0,
        ppdu_mask: 0,
        tx_collision_t2r_st: 0,
        tx_collision_t2r_st_mask: 0,
    };
}

/// `rtw89_efuse`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Efuse {
    pub valid: bool,
    pub power_k_valid: bool,
    pub xtal_cap: u8,
    pub rfe_type: u8,
    pub country_code: [i8; 2],
    pub adc_td: u8,
}

impl Efuse {
    pub const NONE: Self = Self {
        valid: false,
        power_k_valid: false,
        xtal_cap: 0,
        rfe_type: 0,
        country_code: [0; 2],
        adc_td: 0,
    };
}

/// `rtw89_env_monitor_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EnvMonitorInfo {
    pub ccx_ongoing: bool,
    pub ccx_rac_lv: u8,
    pub ccx_manual_ctrl: bool,
    pub ifs_clm_mntr_time: u16,
    pub ifs_clm_app: u32,
    pub ccx_period: u16,
    pub ccx_unit_idx: u8,
    pub ifs_clm_th_l: [u16; 4],
    pub ifs_clm_th_h: [u16; 4],
    pub ifs_clm_tx: u16,
    pub ifs_clm_edcca_excl_cca: u16,
    pub ifs_clm_ofdmfa: u16,
    pub ifs_clm_ofdmcca_excl_fa: u16,
    pub ifs_clm_cckfa: u16,
    pub ifs_clm_cckcca_excl_fa: u16,
    pub ifs_clm_total_ifs: u16,
    pub ifs_clm_his: [u16; 4],
    pub ifs_clm_avg: [u16; 4],
    pub ifs_clm_cca: [u16; 4],
    pub ifs_clm_tx_ratio: u8,
    pub ifs_clm_edcca_excl_cca_ratio: u8,
    pub ifs_clm_cck_fa_ratio: u8,
    pub ifs_clm_ofdm_fa_ratio: u8,
    pub ifs_clm_cck_cca_excl_fa_ratio: u8,
    pub ifs_clm_ofdm_cca_excl_fa_ratio: u8,
    pub ifs_clm_cck_fa_permil: u16,
    pub ifs_clm_ofdm_fa_permil: u16,
    pub ifs_clm_ifs_avg: [u32; 4],
    pub ifs_clm_cca_avg: [u32; 4],
    pub nhm_include_cca: bool,
    pub nhm_sum: u32,
    pub nhm_mntr_time: u32,
}

impl EnvMonitorInfo {
    pub const NONE: Self = Self {
        ccx_ongoing: false,
        ccx_rac_lv: 0,
        ccx_manual_ctrl: false,
        ifs_clm_mntr_time: 0,
        ifs_clm_app: 0,
        ccx_period: 0,
        ccx_unit_idx: 0,
        ifs_clm_th_l: [0; 4],
        ifs_clm_th_h: [0; 4],
        ifs_clm_tx: 0,
        ifs_clm_edcca_excl_cca: 0,
        ifs_clm_ofdmfa: 0,
        ifs_clm_ofdmcca_excl_fa: 0,
        ifs_clm_cckfa: 0,
        ifs_clm_cckcca_excl_fa: 0,
        ifs_clm_total_ifs: 0,
        ifs_clm_his: [0; 4],
        ifs_clm_avg: [0; 4],
        ifs_clm_cca: [0; 4],
        ifs_clm_tx_ratio: 0,
        ifs_clm_edcca_excl_cca_ratio: 0,
        ifs_clm_cck_fa_ratio: 0,
        ifs_clm_ofdm_fa_ratio: 0,
        ifs_clm_cck_cca_excl_fa_ratio: 0,
        ifs_clm_ofdm_cca_excl_fa_ratio: 0,
        ifs_clm_cck_fa_permil: 0,
        ifs_clm_ofdm_fa_permil: 0,
        ifs_clm_ifs_avg: [0; 4],
        ifs_clm_cca_avg: [0; 4],
        nhm_include_cca: false,
        nhm_sum: 0,
        nhm_mntr_time: 0,
    };
}

/// `rtw89_fem_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FemInfo {
    pub elna_2g: bool,
    pub elna_5g: bool,
    pub epa_2g: bool,
    pub epa_5g: bool,
    pub epa_6g: bool,
}

impl FemInfo {
    pub const NONE: Self = Self {
        elna_2g: false,
        elna_5g: false,
        epa_2g: false,
        epa_5g: false,
        epa_6g: false,
    };
}

/// `rtw89_fw_txpwr_track_cfg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FwTxpwrTrackCfg {
    pub delta: [[[i8; 30]; 4]; 16],
}

impl FwTxpwrTrackCfg {
    pub const NONE: Self = Self {
        delta: [[[0; 30]; 4]; 16],
    };
}

/// `rtw89_hal`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hal {
    pub rx_fltr: u32,
    pub cv: u8,
    pub cid: u8,
    pub acv: u8,
    pub antenna_tx: u32,
    pub antenna_rx: u32,
    pub tx_nss: u8,
    pub rx_nss: u8,
    pub ant_diversity: bool,
    pub support_cckpd: bool,
    pub support_igi: bool,
    pub chanctx: [Chanctx; 2],
    pub disabled_dm_bitmap: u32,
    pub fixed_dig_pd_th: u8,
    pub fixed_dig_cck_pd_th: i8,
}

impl Hal {
    pub const NONE: Self = Self {
        rx_fltr: 0,
        cv: 0,
        cid: 0,
        acv: 0,
        antenna_tx: 0,
        antenna_rx: 0,
        tx_nss: 0,
        rx_nss: 0,
        ant_diversity: false,
        support_cckpd: false,
        support_igi: false,
        chanctx: [Chanctx::NONE; 2],
        disabled_dm_bitmap: 0,
        fixed_dig_pd_th: 0,
        fixed_dig_cck_pd_th: 0,
    };
}

/// `rtw89_hci_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HciInfo {
    pub kind: u32,
    pub dle_type: u32,
}

impl HciInfo {
    pub const NONE: Self = Self {
        kind: 0,
        dle_type: 0,
    };
}

/// `rtw89_hfc_ch_cfg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcChCfg {
    pub min: u16,
    pub max: u16,
    pub grp: u8,
}

impl HfcChCfg {
    pub const NONE: Self = Self {
        min: 0,
        max: 0,
        grp: 0,
    };
}

/// `rtw89_hfc_ch_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcChInfo {
    pub aval: u16,
    pub used: u16,
}

impl HfcChInfo {
    pub const NONE: Self = Self { aval: 0, used: 0 };
}

/// `rtw89_hfc_param`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcParam {
    pub en: bool,
    pub h2c_en: bool,
    pub mode: u8,
    pub ch_cfg: &'static [HfcChCfg],
    pub ch_info: [HfcChInfo; 13],
    pub pub_cfg: HfcPubCfg,
    pub pub_info: HfcPubInfo,
    pub prec_cfg: HfcPrecCfg,
}

impl HfcParam {
    pub const NONE: Self = Self {
        en: false,
        h2c_en: false,
        mode: 0,
        ch_cfg: &[],
        ch_info: [HfcChInfo::NONE; 13],
        pub_cfg: HfcPubCfg::NONE,
        pub_info: HfcPubInfo::NONE,
        prec_cfg: HfcPrecCfg::NONE,
    };
}

/// `rtw89_hfc_param_ini`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcParamIni {
    pub ch_cfg: &'static [HfcChCfg],
    pub pub_cfg: &'static HfcPubCfg,
    pub prec_cfg: &'static HfcPrecCfg,
    pub mode: u8,
}

impl HfcParamIni {
    pub const NONE: Self = Self {
        ch_cfg: &[],
        pub_cfg: &HfcPubCfg::NONE,
        prec_cfg: &HfcPrecCfg::NONE,
        mode: 0,
    };
}

/// `rtw89_hfc_prec_cfg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcPrecCfg {
    pub ch011_prec: u16,
    pub h2c_prec: u16,
    pub wp_ch07_prec: u16,
    pub wp_ch811_prec: u16,
    pub ch011_full_cond: u8,
    pub h2c_full_cond: u8,
    pub wp_ch07_full_cond: u8,
    pub wp_ch811_full_cond: u8,
    pub ch011_full_page: u16,
    pub wp_ch07_full_page: u16,
    pub wp_ch811_full_page: u16,
}

impl HfcPrecCfg {
    pub const NONE: Self = Self {
        ch011_prec: 0,
        h2c_prec: 0,
        wp_ch07_prec: 0,
        wp_ch811_prec: 0,
        ch011_full_cond: 0,
        h2c_full_cond: 0,
        wp_ch07_full_cond: 0,
        wp_ch811_full_cond: 0,
        ch011_full_page: 0,
        wp_ch07_full_page: 0,
        wp_ch811_full_page: 0,
    };
}

/// `rtw89_hfc_pub_cfg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcPubCfg {
    pub grp0: u16,
    pub grp1: u16,
    pub pub_max: u16,
    pub wp_thrd: u16,
}

impl HfcPubCfg {
    pub const NONE: Self = Self {
        grp0: 0,
        grp1: 0,
        pub_max: 0,
        wp_thrd: 0,
    };
}

/// `rtw89_hfc_pub_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HfcPubInfo {
    pub g0_used: u16,
    pub g1_used: u16,
    pub g0_aval: u16,
    pub g1_aval: u16,
    pub pub_aval: u16,
    pub wp_aval: u16,
}

impl HfcPubInfo {
    pub const NONE: Self = Self {
        g0_used: 0,
        g1_used: 0,
        g0_aval: 0,
        g1_aval: 0,
        pub_aval: 0,
        wp_aval: 0,
    };
}

/// `ieee80211_bss_conf`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ieee80211BssConf {
    pub beacon_int: u16,
    pub dtim_period: u8,
    pub nontransmitted: bool,
    pub bssid_index: u8,
}

impl Ieee80211BssConf {
    pub const NONE: Self = Self {
        beacon_int: 0,
        dtim_period: 0,
        nontransmitted: false,
        bssid_index: 0,
    };
}

/// `rtw89_imr_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ImrInfo {
    pub wdrls_imr_set: u32,
    pub wsec_imr_reg: u32,
    pub wsec_imr_set: u32,
    pub mpdu_tx_imr_set: u32,
    pub mpdu_rx_imr_set: u32,
    pub sta_sch_imr_set: u32,
    pub txpktctl_imr_b0_reg: u32,
    pub txpktctl_imr_b0_clr: u32,
    pub txpktctl_imr_b0_set: u32,
    pub txpktctl_imr_b1_reg: u32,
    pub txpktctl_imr_b1_clr: u32,
    pub txpktctl_imr_b1_set: u32,
    pub wde_imr_clr: u32,
    pub wde_imr_set: u32,
    pub ple_imr_clr: u32,
    pub ple_imr_set: u32,
    pub host_disp_imr_clr: u32,
    pub host_disp_imr_set: u32,
    pub cpu_disp_imr_clr: u32,
    pub cpu_disp_imr_set: u32,
    pub other_disp_imr_clr: u32,
    pub other_disp_imr_set: u32,
    pub bbrpt_com_err_imr_reg: u32,
    pub bbrpt_chinfo_err_imr_reg: u32,
    pub bbrpt_err_imr_set: u32,
    pub bbrpt_dfs_err_imr_reg: u32,
    pub ptcl_imr_clr: u32,
    pub ptcl_imr_set: u32,
    pub cdma_imr_0_reg: u32,
    pub cdma_imr_0_clr: u32,
    pub cdma_imr_0_set: u32,
    pub cdma_imr_1_reg: u32,
    pub cdma_imr_1_clr: u32,
    pub cdma_imr_1_set: u32,
    pub phy_intf_imr_reg: u32,
    pub phy_intf_imr_clr: u32,
    pub phy_intf_imr_set: u32,
    pub rmac_imr_reg: u32,
    pub rmac_imr_clr: u32,
    pub rmac_imr_set: u32,
    pub tmac_imr_reg: u32,
    pub tmac_imr_clr: u32,
    pub tmac_imr_set: u32,
}

impl ImrInfo {
    pub const NONE: Self = Self {
        wdrls_imr_set: 0,
        wsec_imr_reg: 0,
        wsec_imr_set: 0,
        mpdu_tx_imr_set: 0,
        mpdu_rx_imr_set: 0,
        sta_sch_imr_set: 0,
        txpktctl_imr_b0_reg: 0,
        txpktctl_imr_b0_clr: 0,
        txpktctl_imr_b0_set: 0,
        txpktctl_imr_b1_reg: 0,
        txpktctl_imr_b1_clr: 0,
        txpktctl_imr_b1_set: 0,
        wde_imr_clr: 0,
        wde_imr_set: 0,
        ple_imr_clr: 0,
        ple_imr_set: 0,
        host_disp_imr_clr: 0,
        host_disp_imr_set: 0,
        cpu_disp_imr_clr: 0,
        cpu_disp_imr_set: 0,
        other_disp_imr_clr: 0,
        other_disp_imr_set: 0,
        bbrpt_com_err_imr_reg: 0,
        bbrpt_chinfo_err_imr_reg: 0,
        bbrpt_err_imr_set: 0,
        bbrpt_dfs_err_imr_reg: 0,
        ptcl_imr_clr: 0,
        ptcl_imr_set: 0,
        cdma_imr_0_reg: 0,
        cdma_imr_0_clr: 0,
        cdma_imr_0_set: 0,
        cdma_imr_1_reg: 0,
        cdma_imr_1_clr: 0,
        cdma_imr_1_set: 0,
        phy_intf_imr_reg: 0,
        phy_intf_imr_clr: 0,
        phy_intf_imr_set: 0,
        rmac_imr_reg: 0,
        rmac_imr_clr: 0,
        rmac_imr_set: 0,
        tmac_imr_reg: 0,
        tmac_imr_clr: 0,
        tmac_imr_set: 0,
    };
}

/// `rtw89_imr_table`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ImrTable {
    pub regs: &'static [RegImr],
    pub n_regs: u32,
}

impl ImrTable {
    pub const NONE: Self = Self {
        regs: &[],
        n_regs: 0,
    };
}

/// `rtw89_iqk_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct IqkInfo {
    pub lok_cor_fail: [[bool; 4]; 2],
    pub lok_fin_fail: [[bool; 4]; 2],
    pub lok_fail: [bool; 4],
    pub iqk_tx_fail: [[bool; 4]; 2],
    pub iqk_rx_fail: [[bool; 4]; 2],
    pub iqk_fail_cnt: u32,
    pub is_iqk_init: bool,
    pub iqk_channel: [u32; 2],
    pub iqk_band: [u8; 4],
    pub iqk_ch: [u8; 4],
    pub iqk_bw: [u8; 4],
    pub iqk_times: u8,
    pub version: u8,
    pub nb_txcfir: [u32; 4],
    pub nb_rxcfir: [u32; 4],
    pub bp_txkresult: [u32; 4],
    pub bp_rxkresult: [u32; 4],
    pub bp_iqkenable: [u32; 4],
    pub is_wb_txiqk: [bool; 4],
    pub is_wb_rxiqk: [bool; 4],
    pub is_nbiqk: bool,
    pub iqk_fft_en: bool,
    pub iqk_xym_en: bool,
    pub iqk_sram_en: bool,
    pub iqk_cfir_en: bool,
    pub syn1to2: u32,
    pub iqk_mcc_ch: [[u8; 4]; 2],
    pub iqk_table_idx: [u8; 4],
    pub lok_idac: [[u32; 4]; 2],
    pub lok_vbuf: [[u32; 4]; 2],
}

impl IqkInfo {
    pub const NONE: Self = Self {
        lok_cor_fail: [[false; 4]; 2],
        lok_fin_fail: [[false; 4]; 2],
        lok_fail: [false; 4],
        iqk_tx_fail: [[false; 4]; 2],
        iqk_rx_fail: [[false; 4]; 2],
        iqk_fail_cnt: 0,
        is_iqk_init: false,
        iqk_channel: [0; 2],
        iqk_band: [0; 4],
        iqk_ch: [0; 4],
        iqk_bw: [0; 4],
        iqk_times: 0,
        version: 0,
        nb_txcfir: [0; 4],
        nb_rxcfir: [0; 4],
        bp_txkresult: [0; 4],
        bp_rxkresult: [0; 4],
        bp_iqkenable: [0; 4],
        is_wb_txiqk: [false; 4],
        is_wb_rxiqk: [false; 4],
        is_nbiqk: false,
        iqk_fft_en: false,
        iqk_xym_en: false,
        iqk_sram_en: false,
        iqk_cfir_en: false,
        syn1to2: 0,
        iqk_mcc_ch: [[0; 4]; 2],
        iqk_table_idx: [0; 4],
        lok_idac: [[0; 4]; 2],
        lok_vbuf: [[0; 4]; 2],
    };
}

/// `rtw89_lck_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LckInfo {
    pub thermal: [u8; 4],
}

impl LckInfo {
    pub const NONE: Self = Self { thermal: [0; 4] };
}

/// `rtw89_mac_ax_coex`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacAxCoex {
    pub pta_mode: u8,
    pub direction: u8,
}

impl MacAxCoex {
    pub const NONE: Self = Self {
        pta_mode: 0,
        direction: 0,
    };
}

/// `rtw89_mac_ax_coex_gnt`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacAxCoexGnt {
    pub band: [MacAxGnt; 2],
    pub bt: [MacAxWlAct; 2],
}

impl MacAxCoexGnt {
    pub const NONE: Self = Self {
        band: [MacAxGnt::NONE; 2],
        bt: [MacAxWlAct::NONE; 2],
    };
}

/// `rtw89_mac_ax_gnt`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacAxGnt {
    pub gnt_bt_sw_en: u8,
    pub gnt_bt: u8,
    pub gnt_wl_sw_en: u8,
    pub gnt_wl: u8,
}

impl MacAxGnt {
    pub const NONE: Self = Self {
        gnt_bt_sw_en: 0,
        gnt_bt: 0,
        gnt_wl_sw_en: 0,
        gnt_wl: 0,
    };
}

/// `rtw89_mac_ax_plt`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacAxPlt {
    pub band: u8,
    pub tx: u8,
    pub rx: u8,
}

impl MacAxPlt {
    pub const NONE: Self = Self {
        band: 0,
        tx: 0,
        rx: 0,
    };
}

/// `rtw89_mac_ax_wl_act`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacAxWlAct {
    pub wlan_act_en: u8,
    pub wlan_act: u8,
}

impl MacAxWlAct {
    pub const NONE: Self = Self {
        wlan_act_en: 0,
        wlan_act: 0,
    };
}

/// `rtw89_mac_dle_rsvd_qt_cfg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacDleRsvdQtCfg {
    pub pktid: u16,
    pub pg_num: u16,
    pub size: u32,
}

impl MacDleRsvdQtCfg {
    pub const NONE: Self = Self {
        pktid: 0,
        pg_num: 0,
        size: 0,
    };
}

/// `rtw89_mac_gen_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacGenDef {
    pub filter_model_addr: u32,
    pub indir_access_addr: u32,
    pub mem_base_addrs: &'static [u32],
    pub rx_fltr: u32,
    pub port_base: &'static PortReg,
}

impl MacGenDef {
    pub const NONE: Self = Self {
        filter_model_addr: 0,
        indir_access_addr: 0,
        mem_base_addrs: &[],
        rx_fltr: 0,
        port_base: &PortReg::NONE,
    };
}

/// `rtw89_mac_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacInfo {
    pub dle_info: DleInfo,
    pub hfc_param: HfcParam,
    pub qta_mode: u32,
}

impl MacInfo {
    pub const NONE: Self = Self {
        dle_info: DleInfo::NONE,
        hfc_param: HfcParam::NONE,
        qta_mode: 0,
    };
}

/// `rtw89_mac_size_set`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MacSizeSet {
    pub hfc_preccfg_pcie: HfcPrecCfg,
    pub hfc_prec_cfg_c0: HfcPrecCfg,
    pub hfc_prec_cfg_c2: HfcPrecCfg,
    pub hfc_prec_cfg_c3: HfcPrecCfg,
    pub hfc_prec_cfg_c5: HfcPrecCfg,
    pub hfc_prec_cfg_c6: HfcPrecCfg,
    pub wde_size0: DleSize,
    pub wde_size1: DleSize,
    pub wde_size0_v1: DleSize,
    pub wde_size3_v1: DleSize,
    pub wde_size4: DleSize,
    pub wde_size4_v1: DleSize,
    pub wde_size5_v1: DleSize,
    pub wde_size6: DleSize,
    pub wde_size7: DleSize,
    pub wde_size7_v1: DleSize,
    pub wde_size8_v1: DleSize,
    pub wde_size9: DleSize,
    pub wde_size17: DleSize,
    pub wde_size18: DleSize,
    pub wde_size19: DleSize,
    pub wde_size23: DleSize,
    pub wde_size30: DleSize,
    pub wde_size31: DleSize,
    pub ple_size0: DleSize,
    pub ple_size1: DleSize,
    pub ple_size0_v1: DleSize,
    pub ple_size3_v1: DleSize,
    pub ple_size4_v1: DleSize,
    pub ple_size4: DleSize,
    pub ple_size6: DleSize,
    pub ple_size6_v1: DleSize,
    pub ple_size7_v1: DleSize,
    pub ple_size8: DleSize,
    pub ple_size9: DleSize,
    pub ple_size17: DleSize,
    pub ple_size18: DleSize,
    pub ple_size19: DleSize,
    pub ple_size27: DleSize,
    pub ple_size31: DleSize,
    pub ple_size34: DleSize,
    pub wde_qt0: WdeQuota,
    pub wde_qt1: WdeQuota,
    pub wde_qt0_v1: WdeQuota,
    pub wde_qt4: WdeQuota,
    pub wde_qt4_v1: WdeQuota,
    pub wde_qt5_v1: WdeQuota,
    pub wde_qt6: WdeQuota,
    pub wde_qt7: WdeQuota,
    pub wde_qt7_v1: WdeQuota,
    pub wde_qt8_v1: WdeQuota,
    pub wde_qt16: WdeQuota,
    pub wde_qt17: WdeQuota,
    pub wde_qt18: WdeQuota,
    pub wde_qt23: WdeQuota,
    pub wde_qt30: WdeQuota,
    pub wde_qt31: WdeQuota,
    pub ple_qt0: PleQuota,
    pub ple_qt1: PleQuota,
    pub ple_qt4: PleQuota,
    pub ple_qt5: PleQuota,
    pub ple_qt6_v1: PleQuota,
    pub ple_qt7_v1: PleQuota,
    pub ple_qt8_v1: PleQuota,
    pub ple_qt9: PleQuota,
    pub ple_qt9_v1: PleQuota,
    pub ple_qt12_v1: PleQuota,
    pub ple_qt13: PleQuota,
    pub ple_qt13_v1: PleQuota,
    pub ple_qt14_v1: PleQuota,
    pub ple_qt15_v1: PleQuota,
    pub ple_qt18: PleQuota,
    pub ple_qt25: PleQuota,
    pub ple_qt26: PleQuota,
    pub ple_qt27: PleQuota,
    pub ple_qt28: PleQuota,
    pub ple_qt42: PleQuota,
    pub ple_qt43: PleQuota,
    pub ple_qt44: PleQuota,
    pub ple_qt45: PleQuota,
    pub ple_qt46: PleQuota,
    pub ple_qt47: PleQuota,
    pub ple_qt57: PleQuota,
    pub ple_qt58: PleQuota,
    pub ple_qt59: PleQuota,
    pub ple_qt61: PleQuota,
    pub ple_qt62: PleQuota,
    pub ple_qt78: PleQuota,
    pub ple_qt79: PleQuota,
    pub ple_qt_52a_wow: PleQuota,
    pub ple_qt_52b_wow: PleQuota,
    pub ple_qt_52bt_wow: PleQuota,
    pub ple_qt_51b_wow: PleQuota,
    pub ple_rsvd_qt0: RsvdQuota,
    pub ple_rsvd_qt1: RsvdQuota,
    pub ple_rsvd_qt2: RsvdQuota,
    pub rsvd0_size0: DleRsvdSize,
    pub rsvd0_size3: DleRsvdSize,
    pub rsvd0_size5: DleRsvdSize,
    pub rsvd0_size6: DleRsvdSize,
    pub rsvd1_size0: DleRsvdSize,
}

impl MacSizeSet {
    pub const NONE: Self = Self {
        hfc_preccfg_pcie: HfcPrecCfg::NONE,
        hfc_prec_cfg_c0: HfcPrecCfg::NONE,
        hfc_prec_cfg_c2: HfcPrecCfg::NONE,
        hfc_prec_cfg_c3: HfcPrecCfg::NONE,
        hfc_prec_cfg_c5: HfcPrecCfg::NONE,
        hfc_prec_cfg_c6: HfcPrecCfg::NONE,
        wde_size0: DleSize::NONE,
        wde_size1: DleSize::NONE,
        wde_size0_v1: DleSize::NONE,
        wde_size3_v1: DleSize::NONE,
        wde_size4: DleSize::NONE,
        wde_size4_v1: DleSize::NONE,
        wde_size5_v1: DleSize::NONE,
        wde_size6: DleSize::NONE,
        wde_size7: DleSize::NONE,
        wde_size7_v1: DleSize::NONE,
        wde_size8_v1: DleSize::NONE,
        wde_size9: DleSize::NONE,
        wde_size17: DleSize::NONE,
        wde_size18: DleSize::NONE,
        wde_size19: DleSize::NONE,
        wde_size23: DleSize::NONE,
        wde_size30: DleSize::NONE,
        wde_size31: DleSize::NONE,
        ple_size0: DleSize::NONE,
        ple_size1: DleSize::NONE,
        ple_size0_v1: DleSize::NONE,
        ple_size3_v1: DleSize::NONE,
        ple_size4_v1: DleSize::NONE,
        ple_size4: DleSize::NONE,
        ple_size6: DleSize::NONE,
        ple_size6_v1: DleSize::NONE,
        ple_size7_v1: DleSize::NONE,
        ple_size8: DleSize::NONE,
        ple_size9: DleSize::NONE,
        ple_size17: DleSize::NONE,
        ple_size18: DleSize::NONE,
        ple_size19: DleSize::NONE,
        ple_size27: DleSize::NONE,
        ple_size31: DleSize::NONE,
        ple_size34: DleSize::NONE,
        wde_qt0: WdeQuota::NONE,
        wde_qt1: WdeQuota::NONE,
        wde_qt0_v1: WdeQuota::NONE,
        wde_qt4: WdeQuota::NONE,
        wde_qt4_v1: WdeQuota::NONE,
        wde_qt5_v1: WdeQuota::NONE,
        wde_qt6: WdeQuota::NONE,
        wde_qt7: WdeQuota::NONE,
        wde_qt7_v1: WdeQuota::NONE,
        wde_qt8_v1: WdeQuota::NONE,
        wde_qt16: WdeQuota::NONE,
        wde_qt17: WdeQuota::NONE,
        wde_qt18: WdeQuota::NONE,
        wde_qt23: WdeQuota::NONE,
        wde_qt30: WdeQuota::NONE,
        wde_qt31: WdeQuota::NONE,
        ple_qt0: PleQuota::NONE,
        ple_qt1: PleQuota::NONE,
        ple_qt4: PleQuota::NONE,
        ple_qt5: PleQuota::NONE,
        ple_qt6_v1: PleQuota::NONE,
        ple_qt7_v1: PleQuota::NONE,
        ple_qt8_v1: PleQuota::NONE,
        ple_qt9: PleQuota::NONE,
        ple_qt9_v1: PleQuota::NONE,
        ple_qt12_v1: PleQuota::NONE,
        ple_qt13: PleQuota::NONE,
        ple_qt13_v1: PleQuota::NONE,
        ple_qt14_v1: PleQuota::NONE,
        ple_qt15_v1: PleQuota::NONE,
        ple_qt18: PleQuota::NONE,
        ple_qt25: PleQuota::NONE,
        ple_qt26: PleQuota::NONE,
        ple_qt27: PleQuota::NONE,
        ple_qt28: PleQuota::NONE,
        ple_qt42: PleQuota::NONE,
        ple_qt43: PleQuota::NONE,
        ple_qt44: PleQuota::NONE,
        ple_qt45: PleQuota::NONE,
        ple_qt46: PleQuota::NONE,
        ple_qt47: PleQuota::NONE,
        ple_qt57: PleQuota::NONE,
        ple_qt58: PleQuota::NONE,
        ple_qt59: PleQuota::NONE,
        ple_qt61: PleQuota::NONE,
        ple_qt62: PleQuota::NONE,
        ple_qt78: PleQuota::NONE,
        ple_qt79: PleQuota::NONE,
        ple_qt_52a_wow: PleQuota::NONE,
        ple_qt_52b_wow: PleQuota::NONE,
        ple_qt_52bt_wow: PleQuota::NONE,
        ple_qt_51b_wow: PleQuota::NONE,
        ple_rsvd_qt0: RsvdQuota::NONE,
        ple_rsvd_qt1: RsvdQuota::NONE,
        ple_rsvd_qt2: RsvdQuota::NONE,
        rsvd0_size0: DleRsvdSize::NONE,
        rsvd0_size3: DleRsvdSize::NONE,
        rsvd0_size5: DleRsvdSize::NONE,
        rsvd0_size6: DleRsvdSize::NONE,
        rsvd1_size0: DleRsvdSize::NONE,
    };
}

/// `rtw89_nbi_reg_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NbiRegDef {
    pub notch1_idx: RegDef,
    pub notch1_frac_idx: RegDef,
    pub notch1_en: RegDef,
    pub notch2_idx: RegDef,
    pub notch2_frac_idx: RegDef,
    pub notch2_en: RegDef,
}

impl NbiRegDef {
    pub const NONE: Self = Self {
        notch1_idx: RegDef::NONE,
        notch1_frac_idx: RegDef::NONE,
        notch1_en: RegDef::NONE,
        notch2_idx: RegDef::NONE,
        notch2_frac_idx: RegDef::NONE,
        notch2_en: RegDef::NONE,
    };
}

/// `rtw89_nctl_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NctlRegs {
    pub cfg: u32,
    pub rw: u32,
}

impl NctlRegs {
    pub const NONE: Self = Self { cfg: 0, rw: 0 };
}

/// `rtw89_page_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PageRegs {
    pub hci_fc_ctrl: u32,
    pub ch_page_ctrl: u32,
    pub ach_page_ctrl: u32,
    pub ach_page_info: u32,
    pub pub_page_info3: u32,
    pub pub_page_ctrl1: u32,
    pub pub_page_ctrl2: u32,
    pub pub_page_info1: u32,
    pub pub_page_info2: u32,
    pub wp_page_ctrl1: u32,
    pub wp_page_ctrl2: u32,
    pub wp_page_info1: u32,
}

impl PageRegs {
    pub const NONE: Self = Self {
        hci_fc_ctrl: 0,
        ch_page_ctrl: 0,
        ach_page_ctrl: 0,
        ach_page_info: 0,
        pub_page_info3: 0,
        pub_page_ctrl1: 0,
        pub_page_ctrl2: 0,
        pub_page_info1: 0,
        pub_page_info2: 0,
        wp_page_ctrl1: 0,
        wp_page_ctrl2: 0,
        wp_page_info1: 0,
    };
}

/// `rtw89_phy_bb_gain_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyBbGainInfo {
    pub lna_gain: [[[i8; 7]; 4]; 8],
    pub tia_gain: [[[i8; 2]; 4]; 8],
    pub lna_gain_bypass: [[[i8; 7]; 4]; 8],
    pub lna_op1db: [[[i8; 7]; 4]; 8],
    pub tia_lna_op1db: [[[i8; 8]; 4]; 8],
    pub rpl_ofst_20: [[i8; 4]; 8],
    pub rpl_ofst_40: [[[i8; 9]; 4]; 8],
    pub rpl_ofst_80: [[[i8; 13]; 4]; 8],
    pub rpl_ofst_160: [[[i8; 15]; 4]; 8],
}

impl PhyBbGainInfo {
    pub const NONE: Self = Self {
        lna_gain: [[[0; 7]; 4]; 8],
        tia_gain: [[[0; 2]; 4]; 8],
        lna_gain_bypass: [[[0; 7]; 4]; 8],
        lna_op1db: [[[0; 7]; 4]; 8],
        tia_lna_op1db: [[[0; 8]; 4]; 8],
        rpl_ofst_20: [[0; 4]; 8],
        rpl_ofst_40: [[[0; 9]; 4]; 8],
        rpl_ofst_80: [[[0; 13]; 4]; 8],
        rpl_ofst_160: [[[0; 15]; 4]; 8],
    };
}

/// `rtw89_phy_bb_gain_info_be`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyBbGainInfoBe {
    pub lna_gain: [[[[i8; 7]; 4]; 2]; 12],
    pub tia_gain: [[[[i8; 2]; 4]; 2]; 12],
    pub lna_op1db: [[[[i8; 7]; 4]; 2]; 12],
    pub tia_lna_op1db: [[[[i8; 8]; 4]; 2]; 12],
    pub rpl_ofst_20: [[[i8; 1]; 4]; 12],
    pub rpl_ofst_40: [[[i8; 2]; 4]; 12],
    pub rpl_ofst_80: [[[i8; 4]; 4]; 12],
    pub rpl_ofst_160: [[[i8; 8]; 4]; 12],
}

impl PhyBbGainInfoBe {
    pub const NONE: Self = Self {
        lna_gain: [[[[0; 7]; 4]; 2]; 12],
        tia_gain: [[[[0; 2]; 4]; 2]; 12],
        lna_op1db: [[[[0; 7]; 4]; 2]; 12],
        tia_lna_op1db: [[[[0; 8]; 4]; 2]; 12],
        rpl_ofst_20: [[[0; 1]; 4]; 12],
        rpl_ofst_40: [[[0; 2]; 4]; 12],
        rpl_ofst_80: [[[0; 4]; 4]; 12],
        rpl_ofst_160: [[[0; 8]; 4]; 12],
    };
}

/// `rtw89_phy_ch_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyChInfo {
    pub rssi_min: u8,
}

impl PhyChInfo {
    pub const NONE: Self = Self { rssi_min: 0 };
}

/// `rtw89_phy_efuse_gain`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyEfuseGain {
    pub offset_valid: bool,
    pub comp_valid: bool,
    pub offset: [[i8; 13]; 4],
    pub offset_base: [i8; 2],
    pub rssi_base: [i8; 2],
    pub comp: [[i8; 13]; 4],
}

impl PhyEfuseGain {
    pub const NONE: Self = Self {
        offset_valid: false,
        comp_valid: false,
        offset: [[0; 13]; 4],
        offset_base: [0; 2],
        rssi_base: [0; 2],
        comp: [[0; 13]; 4],
    };
}

/// `rtw89_phy_gen_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyGenDef {
    pub physt_bmp_start: u32,
    pub physt_bmp_eht: u32,
    pub ccx: &'static CcxRegs,
    pub physts: &'static PhystsRegs,
    pub cfo: &'static CfoRegs,
    pub bb_wrap: &'static BbWrapRegs,
    pub nctl: &'static NctlRegs,
}

impl PhyGenDef {
    pub const NONE: Self = Self {
        physt_bmp_start: 0,
        physt_bmp_eht: 0,
        ccx: &CcxRegs::NONE,
        physts: &PhystsRegs::NONE,
        cfo: &CfoRegs::NONE,
        bb_wrap: &BbWrapRegs::NONE,
        nctl: &NctlRegs::NONE,
    };
}

/// `rtw89_phy_stat`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyStat {
    pub avg_thermal: [u8; 4],
}

impl PhyStat {
    pub const NONE: Self = Self {
        avg_thermal: [0; 4],
    };
}

/// `rtw89_phy_tssi_dbw_table`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyTssiDbwTable {
    pub data: [[u32; 15]; 4],
}

impl PhyTssiDbwTable {
    pub const NONE: Self = Self { data: [[0; 15]; 4] };
}

/// `rtw89_phy_ul_tb_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhyUlTbInfo {
    pub dyn_tb_tri_en: bool,
    pub def_if_bandedge: u8,
}

impl PhyUlTbInfo {
    pub const NONE: Self = Self {
        dyn_tb_tri_en: false,
        def_if_bandedge: 0,
    };
}

/// `rtw89_physts_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PhystsRegs {
    pub setting_addr: u32,
    pub dis_trigger_fail_mask: u32,
    pub dis_trigger_brk_mask: u32,
}

impl PhystsRegs {
    pub const NONE: Self = Self {
        setting_addr: 0,
        dis_trigger_fail_mask: 0,
        dis_trigger_brk_mask: 0,
    };
}

/// `rtw89_ple_quota`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PleQuota {
    pub cma0_tx: u16,
    pub cma1_tx: u16,
    pub c2h: u16,
    pub h2c: u16,
    pub wcpu: u16,
    pub mpdu_proc: u16,
    pub cma0_dma: u16,
    pub cma1_dma: u16,
    pub bb_rpt: u16,
    pub wd_rel: u16,
    pub cpu_io: u16,
    pub tx_rpt: u16,
    pub h2d: u16,
    pub snrpt: u16,
}

impl PleQuota {
    pub const NONE: Self = Self {
        cma0_tx: 0,
        cma1_tx: 0,
        c2h: 0,
        h2c: 0,
        wcpu: 0,
        mpdu_proc: 0,
        cma0_dma: 0,
        cma1_dma: 0,
        bb_rpt: 0,
        wd_rel: 0,
        cpu_io: 0,
        tx_rpt: 0,
        h2d: 0,
        snrpt: 0,
    };
}

/// `rtw89_port_reg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PortReg {
    pub port_cfg: u32,
    pub tbtt_prohib: u32,
    pub bcn_area: u32,
    pub bcn_early: u32,
    pub tbtt_early: u32,
    pub tbtt_agg: u32,
    pub bcn_space: u32,
    pub dtim_ctrl: u32,
    pub bcn_cnt_tmr: u32,
    pub md_tsft: u32,
    pub bss_color: u32,
    pub mbssid: u32,
    pub mbssid_drop: u32,
    pub bcn_psr_rpt: u32,
    pub hiq_win: [u32; 5],
}

impl PortReg {
    pub const NONE: Self = Self {
        port_cfg: 0,
        tbtt_prohib: 0,
        bcn_area: 0,
        bcn_early: 0,
        tbtt_early: 0,
        tbtt_agg: 0,
        bcn_space: 0,
        dtim_ctrl: 0,
        bcn_cnt_tmr: 0,
        md_tsft: 0,
        bss_color: 0,
        mbssid: 0,
        mbssid_drop: 0,
        bcn_psr_rpt: 0,
        hiq_win: [0; 5],
    };
}

/// `rtw89_power_trim_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PowerTrimInfo {
    pub pg_thermal_trim: bool,
    pub pg_pa_bias_trim: bool,
    pub thermal_trim: [u8; 4],
    pub pa_bias_trim: [u8; 4],
    pub pad_bias_trim: [u8; 4],
}

impl PowerTrimInfo {
    pub const NONE: Self = Self {
        pg_thermal_trim: false,
        pg_pa_bias_trim: false,
        thermal_trim: [0; 4],
        pa_bias_trim: [0; 4],
        pad_bias_trim: [0; 4],
    };
}

/// `rtw89_pwr_cfg`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PwrCfg {
    pub addr: u16,
    pub cv_msk: u8,
    pub intf_msk: u8,
    pub base: u8,
    pub cmd: u8,
    pub msk: u8,
    pub val: u8,
}

impl PwrCfg {
    pub const NONE: Self = Self {
        addr: 0,
        cv_msk: 0,
        intf_msk: 0,
        base: 0,
        cmd: 0,
        msk: 0,
        val: 0,
    };
}

/// `rtw89_qta_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct QtaDef {
    pub hfc_param_ini: [&'static [HfcParamIni]; 4],
    pub dle_mem: [&'static [DleMem]; 4],
}

impl QtaDef {
    pub const NONE: Self = Self {
        hfc_param_ini: [&[]; 4],
        dle_mem: [&[]; 4],
    };
}

/// `rtw89_reg2_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reg2Def {
    pub addr: u32,
    pub data: u32,
}

impl Reg2Def {
    pub const NONE: Self = Self { addr: 0, data: 0 };
}

/// `rtw89_reg3_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reg3Def {
    pub addr: u32,
    pub mask: u32,
    pub data: u32,
}

impl Reg3Def {
    pub const NONE: Self = Self {
        addr: 0,
        mask: 0,
        data: 0,
    };
}

/// `rtw89_reg5_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reg5Def {
    pub flag: u8,
    pub path: u8,
    pub addr: u32,
    pub mask: u32,
    pub data: u32,
}

impl Reg5Def {
    pub const NONE: Self = Self {
        flag: 0,
        path: 0,
        addr: 0,
        mask: 0,
        data: 0,
    };
}

/// `rtw89_reg_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RegDef {
    pub addr: u32,
    pub mask: u32,
}

impl RegDef {
    pub const NONE: Self = Self { addr: 0, mask: 0 };
}

/// `rtw89_reg_imr`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RegImr {
    pub addr: u32,
    pub clr: u32,
    pub set: u32,
}

impl RegImr {
    pub const NONE: Self = Self {
        addr: 0,
        clr: 0,
        set: 0,
    };
}

/// `rtw89_rfkill_regs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RfkillRegs {
    pub pinmux: Reg3Def,
    pub mode: Reg3Def,
}

impl RfkillRegs {
    pub const NONE: Self = Self {
        pinmux: Reg3Def::NONE,
        mode: Reg3Def::NONE,
    };
}

/// `rtw89_rrsr_cfgs`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RrsrCfgs {
    pub ref_rate: Reg3Def,
    pub rsc: Reg3Def,
}

impl RrsrCfgs {
    pub const NONE: Self = Self {
        ref_rate: Reg3Def::NONE,
        rsc: Reg3Def::NONE,
    };
}

/// `rtw89_rsvd_quota`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RsvdQuota {
    pub mpdu_info_tbl: u16,
    pub b0_csi: u16,
    pub b1_csi: u16,
    pub b0_lmr: u16,
    pub b1_lmr: u16,
    pub b0_ftm: u16,
    pub b1_ftm: u16,
}

impl RsvdQuota {
    pub const NONE: Self = Self {
        mpdu_info_tbl: 0,
        b0_csi: 0,
        b1_csi: 0,
        b0_lmr: 0,
        b1_lmr: 0,
        b0_ftm: 0,
        b1_ftm: 0,
    };
}

/// `rtw8851b_bb_gain`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8851bBbGain {
    pub gain_g: [u32; 1],
    pub gain_a: [u32; 1],
    pub gain_mask: u32,
}

impl Rtw8851bBbGain {
    pub const NONE: Self = Self {
        gain_g: [0; 1],
        gain_a: [0; 1],
        gain_mask: 0,
    };
}

/// `rtw8852a_bb_pmac_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852aBbPmacInfo {
    pub en_pmac_tx: u8,
    pub is_cck: u8,
    pub mode: u8,
    pub tx_cnt: u16,
    pub period: u16,
    pub tx_time: u16,
}

impl Rtw8852aBbPmacInfo {
    pub const NONE: Self = Self {
        en_pmac_tx: 0,
        is_cck: 0,
        mode: 0,
        tx_cnt: 0,
        period: 0,
        tx_time: 0,
    };
}

/// `rtw8852bx_bb_gain`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852bxBbGain {
    pub gain_g: [u32; 2],
    pub gain_a: [u32; 2],
    pub gain_mask: u32,
}

impl Rtw8852bxBbGain {
    pub const NONE: Self = Self {
        gain_g: [0; 2],
        gain_a: [0; 2],
        gain_mask: 0,
    };
}

/// `rtw8852bx_bb_pmac_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852bxBbPmacInfo {
    pub en_pmac_tx: u8,
    pub is_cck: u8,
    pub mode: u8,
    pub tx_cnt: u16,
    pub period: u16,
    pub tx_time: u16,
}

impl Rtw8852bxBbPmacInfo {
    pub const NONE: Self = Self {
        en_pmac_tx: 0,
        is_cck: 0,
        mode: 0,
        tx_cnt: 0,
        period: 0,
        tx_time: 0,
    };
}

/// `rtw8852bx_bb_tssi_bak`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852bxBbTssiBak {
    pub tx_path: u8,
    pub rx_path: u8,
    pub p0_rfmode: u32,
    pub p0_rfmode_ftm: u32,
    pub p1_rfmode: u32,
    pub p1_rfmode_ftm: u32,
    pub tx_pwr: i16,
}

impl Rtw8852bxBbTssiBak {
    pub const NONE: Self = Self {
        tx_path: 0,
        rx_path: 0,
        p0_rfmode: 0,
        p0_rfmode_ftm: 0,
        p1_rfmode: 0,
        p1_rfmode_ftm: 0,
        tx_pwr: 0,
    };
}

/// `rtw8852c_bb_gain`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852cBbGain {
    pub gain_g: [u32; 2],
    pub gain_a: [u32; 2],
    pub gain_mask: u32,
}

impl Rtw8852cBbGain {
    pub const NONE: Self = Self {
        gain_g: [0; 2],
        gain_a: [0; 2],
        gain_mask: 0,
    };
}

/// `rtw8852c_bb_gain_bypass`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852cBbGainBypass {
    pub gain_g: [u32; 2],
    pub gain_a: [u32; 2],
    pub gain_mask_g: u32,
    pub gain_mask_a: u32,
}

impl Rtw8852cBbGainBypass {
    pub const NONE: Self = Self {
        gain_g: [0; 2],
        gain_a: [0; 2],
        gain_mask_g: 0,
        gain_mask_a: 0,
    };
}

/// `rtw8852c_bb_gain_op1db`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8852cBbGainOp1db {
    pub reg: [AnonLnaTiaLnaMask; 7],
    pub reg_tia0_lna6: [u32; 2],
    pub mask_tia0_lna6: u32,
}

impl Rtw8852cBbGainOp1db {
    pub const NONE: Self = Self {
        reg: [AnonLnaTiaLnaMask::NONE; 7],
        reg_tia0_lna6: [0; 2],
        mask_tia0_lna6: 0,
    };
}

/// `rtw8922a_bb_gain`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rtw8922aBbGain {
    pub gain_g: [u32; 2],
    pub gain_a: [u32; 2],
    pub gain_g_mask: u32,
    pub gain_a_mask: u32,
}

impl Rtw8922aBbGain {
    pub const NONE: Self = Self {
        gain_g: [0; 2],
        gain_a: [0; 2],
        gain_g_mask: 0,
        gain_a_mask: 0,
    };
}

/// `rtw89_rx_dck_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RxDckInfo {
    pub thermal: [u8; 4],
}

impl RxDckInfo {
    pub const NONE: Self = Self { thermal: [0; 4] };
}

/// `rtw89_rx_phy_ppdu`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RxPhyPpdu {
    pub mac_id: u8,
}

impl RxPhyPpdu {
    pub const NONE: Self = Self { mac_id: 0 };
}

/// `rxck_def`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RxckDef {
    pub ctl: u32,
    pub en: u32,
    pub bw0: u32,
    pub bw1: u32,
    pub mul: u32,
    pub lp: u32,
}

impl RxckDef {
    pub const NONE: Self = Self {
        ctl: 0,
        en: 0,
        bw0: 0,
        bw1: 0,
        mul: 0,
        lp: 0,
    };
}

/// `rtw89_traffic_stats`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TrafficStats {
    pub tx_throughput: u32,
    pub rx_tf_periodic: u32,
}

impl TrafficStats {
    pub const NONE: Self = Self {
        tx_throughput: 0,
        rx_tf_periodic: 0,
    };
}

/// `rtw89_tssi_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TssiInfo {
    pub thermal: [u8; 4],
    pub tssi_trim: [[i8; 8]; 4],
    pub tssi_trim_6g: [[i8; 16]; 4],
    pub tssi_cck: [[i8; 6]; 4],
    pub tssi_mcs: [[i8; 19]; 4],
    pub tssi_6g_mcs: [[i8; 32]; 4],
    pub extra_ofst: [i8; 4],
    pub tssi_tracking_check: [bool; 4],
    pub default_txagc_offset: [u8; 4],
    pub base_thermal: [u32; 4],
    pub check_backup_aligmk: [[bool; 67]; 4],
    pub alignment_backup_by_ch: [[[u32; 8]; 67]; 4],
    pub alignment_value: [[[u32; 8]; 4]; 4],
    pub alignment_done: [[bool; 4]; 4],
}

impl TssiInfo {
    pub const NONE: Self = Self {
        thermal: [0; 4],
        tssi_trim: [[0; 8]; 4],
        tssi_trim_6g: [[0; 16]; 4],
        tssi_cck: [[0; 6]; 4],
        tssi_mcs: [[0; 19]; 4],
        tssi_6g_mcs: [[0; 32]; 4],
        extra_ofst: [0; 4],
        tssi_tracking_check: [false; 4],
        default_txagc_offset: [0; 4],
        base_thermal: [0; 4],
        check_backup_aligmk: [[false; 67]; 4],
        alignment_backup_by_ch: [[[0; 8]; 67]; 4],
        alignment_value: [[[0; 8]; 4]; 4],
        alignment_done: [[false; 4]; 4],
    };
}

/// `rtw89_vif_link`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VifLink {
    pub chanctx_idx: u32,
    pub mac_id: u8,
    pub port: u8,
    pub phy_idx: u8,
    pub mac_idx: u8,
    pub net_type: u8,
    pub wifi_role: u8,
    pub self_role: u8,
    pub wmm: u8,
}

impl VifLink {
    pub const NONE: Self = Self {
        chanctx_idx: 0,
        mac_id: 0,
        port: 0,
        phy_idx: 0,
        mac_idx: 0,
        net_type: 0,
        wifi_role: 0,
        self_role: 0,
        wmm: 0,
    };
}

/// `rtw89_wde_quota`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WdeQuota {
    pub hif: u16,
    pub wcpu: u16,
    pub pkt_in: u16,
    pub cpu_io: u16,
}

impl WdeQuota {
    pub const NONE: Self = Self {
        hif: 0,
        wcpu: 0,
        pkt_in: 0,
        cpu_io: 0,
    };
}

/// `rtw89_xtal_info`
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct XtalInfo {
    pub xcap_reg: u32,
    pub sc_xo_mask: u32,
    pub sc_xi_mask: u32,
}

impl XtalInfo {
    pub const NONE: Self = Self {
        xcap_reg: 0,
        sc_xo_mask: 0,
        sc_xi_mask: 0,
    };
}
