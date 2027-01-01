//! What has to be done with one of wifi 7 before it can be used. Its two halves work apart while it
//! starts, and then the first one takes both radios.

use crate::card::{Card, Done, sure};
use crate::firmware::{Code, Program};
use crate::link::Link;
use crate::names::*;
use crate::parts::MacAxPlt;
use crate::radio::channel;
use crate::start::{FIRST, OWN_TURNS};
use crate::tables::List;
use crate::{mac_be, phy_be, rtl8922a};

const HALVES: [u32; 2] = [RTW89_PHY_0, RTW89_PHY_1];

/// The first programs are ordered in another way, which is not here.
const OLDEST_PROGRAM: u32 = 64 << 8;
/// Its first two numbers.
const KIND: u32 = 35;

/// Which frames it takes: those for this computer and those for everyone.
pub(crate) const USUAL_FILTER: u32 = B_BE_A_BC_CAM_MATCH
    | B_BE_A_UC_CAM_MATCH
    | B_BE_A_MC
    | B_BE_A_BC
    | B_BE_A_A1_MATCH
    | 15 << B_BE_UID_FILTER_MASK.trailing_zeros()
    | B_BE_A_FTM_REQ
    | B_BE_A_BCN_CHK_EN;

/// Whether this knows how to speak to that program.
pub(crate) fn is_known(version: u32) -> bool {
    version >> 16 == KIND && version & 0xFFFF >= OLDEST_PROGRAM
}

impl<L: Link> Card<L> {
    pub fn try_on_seven(&mut self) -> Done<L, i32> {
        self.is_on = true;
        mac_be::mac_power_switch_boot_mode(self)?;
        let result = mac_be::mac_reset_pwr_state(self)?;
        if result != 0 {
            return Ok(result);
        }
        let result = self.switch_on()?;
        if result != 0 {
            return Ok(result);
        }
        (self.has_dmac, self.has_band[0]) = (true, true);
        self.write8(R_BE_SCOREBOARD + 3, MAC_AX_NOTIFY_TP_MAJOR as u8)?;
        mac_be::clr_aon_intr(self)?;
        Ok(0)
    }

    pub fn cut_power_seven(&mut self) -> Done<L> {
        mac_be::mac_power_switch_boot_mode(self)?;
        sure(self.switch_off()?)?;
        self.has_dmac = false;
        (self.has_band, self.feeds_band) = Default::default();
        self.is_awake = false;
        self.write8(R_BE_SCOREBOARD + 3, MAC_AX_NOTIFY_PWR_MAJOR as u8)?;
        self.is_on = false;
        Ok(())
    }

    /// What each time its program is loaded needs before. The first time the part that speaks by radio
    /// is not woken up.
    pub fn open_ways_seven(&mut self, is_whole: bool) -> Done<L> {
        self.mac.qta_mode = RTW89_QTA_DBCC;
        self.hal.rx_fltr = USUAL_FILTER;
        let moves = B_BE_HCI_TXDMA_EN | B_BE_HCI_RXDMA_EN;
        self.on(self.chip.hci_func_en_addr, moves)?;
        if is_whole {
            for half in HALVES {
                rtl8922a::bb_preinit(self, half)?;
            }
        }
        mac_be::mac_hci_func_en(self)?;
        mac_be::mac_dmac_func_pre_en(self)?;
        sure(mac_be::mac_dle_init(self, RTW89_QTA_DLFW, RTW89_QTA_DBCC)?)?;
        sure(mac_be::mac_hfc_init(self, true, false, true)?)?;
        self.wire.prepare(self.model, self.hal.cv)?;
        mac_be::mac_fwdl_preconfig(self)
    }

    /// Which of its computers says why it does not want its program.
    pub fn why_refused_seven(&mut self) -> Done<L, u32> {
        let state = mac_be::fwdl_get_status(self, RTW89_FWDL_CHECK_FREERTOS_DONE)?;
        Ok(state.into())
    }

    pub fn load_seven(&mut self, program: &Program, is_whole: bool) -> Done<L> {
        const KEPT: u32 = 0x2024_8000;
        mac_be::mac_disable_cpu(self)?;
        sure(mac_be::mac_fwdl_enable_wcpu(self, 0, true, is_whole)?)?;
        self.write(R_BE_SECURE_BOOT_MALLOC_INFO, KEPT)?;
        self.load_one(&program.code, RTW89_FWDL_CHECK_WCPU_FWDL_DONE)?;
        if let Some(radio) = program.radio.as_ref().filter(|_| is_whole) {
            self.load_one(radio, RTW89_FWDL_CHECK_BB0_FWDL_DONE)?;
        }
        Ok(())
    }

    fn load_one(&mut self, code: &Code, ends: u32) -> Done<L> {
        sure(mac_be::fwdl_check_path_ready(self, true)?)?;
        self.send_first(&code.header)?;
        sure(mac_be::fwdl_check_path_ready(self, false)?)?;
        self.write(R_AX_HALT_H2C_CTRL, 0)?;
        self.write(R_AX_HALT_C2H_CTRL, 0)?;
        self.send_sections(code)?;
        sure(self.firmware_answers(ends as u8)?)
    }

    /// The parts that make and read the frames, once its program works.
    pub fn prepare_seven(&mut self) -> Done<L> {
        sure(self.start_signal()?)?;
        sure(mac_be::sys_init(self)?)?;
        sure(mac_be::trx_init(self)?)?;
        sure(mac_be::mac_feat_init(self)?)?;
        self.wire.open(self.model)?;
        self.order_help()
    }

    pub fn prepare_radio_seven(&mut self, program: &Program) -> Done<L> {
        let elements = &program.elements;
        sure(self.stop_signal()?)?;
        sure(self.start_signal()?)?;
        for half in HALVES {
            self.write_list_of(elements, List::Signal, half as u8)?;
        }
        self.read_errors(elements)?;
        for half in HALVES {
            self.reset_signal(half)?;
        }
        for half in HALVES {
            rtl8922a::bb_postinit(self, half)?;
        }
        for radio in 0..self.chip.rf_path_num {
            self.write_radio(elements, radio)?;
        }
        self.set_place(channel(FIRST));
        self.keep_antennas()?;

        self.set_signal()?;
        phy_be::whole_phy_env_monitor_init(self)?;
        phy_be::whole_phy_nhm_setting_init(self)?;
        phy_be::whole_physts_parsing_init(self)?;
        phy_be::whole_phy_dig_init(self)?;
        phy_be::phy_cfo_init(self)?;
        phy_be::whole_phy_bb_wrap_init(self)?;
        phy_be::whole_phy_edcca_init(self)?;
        phy_be::phy_ch_info_init(self)?;
        rtl8922a::rfk_hw_init(self)?;
        phy_be::phy_preinit_rf_nctl(self)?;
        self.write_list(elements, List::Calibrations)?;
        self.calibrate_first()?;
        for half in HALVES {
            self.set_reference(half)?;
        }
        self.trim()?;
        self.set_antennas()?;

        for half in [0, 1] {
            mac_be::mac_set_edcca_mode(self, half, true)?;
        }
        for half in [0, 1] {
            sure(mac_be::mac_cfg_ppdu_status(self, half, true)?)?;
        }
        for half in [0, 1] {
            mac_be::mac_cfg_phy_rpt(self, half, true)?;
        }
        for half in [0, 1] {
            let at = self.by_band(R_BE_AGG_LEN_HT_0, half);
            self.set_first_asks(at)?;
        }
        let chan = self.channel;
        self.calibrate_halves(&chan)?;
        // From here on the first half has both radios: it is told when it goes to its first channel.
        self.mlo_dbcc_mode = MLO_2_PLUS_0_1RF;
        Ok(())
    }

    /// The antennas are only for this.
    pub fn take_turns_seven(&mut self) -> Done<L> {
        let hides = RTW89_MAC_AX_PLT_GNT_WL as u8;
        sure(mac_be::mac_cfg_gnt_v2(self, &OWN_TURNS)?)?;
        sure(mac_be::mac_cfg_ctrl_path_v2(self, true)?)?;
        let hidden = MacAxPlt {
            band: 0,
            tx: hides,
            rx: hides,
        };
        sure(mac_be::mac_cfg_plt(self, &hidden)?)?;
        for half in HALVES {
            self.share_antenna(false, half)?;
        }
        Ok(())
    }
}
