//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::card::{Card, Done, sure};
use crate::chip::Chip;
use crate::firmware::{self, Code, Program};
use crate::link::{Link, Way};
use crate::names::*;
use crate::order::{Home, Why};
use crate::parts::{MacAxCoexGnt, MacAxGnt, MacAxPlt, MacAxWlAct};
use crate::radio::channel;
use crate::tables::List;
use crate::{Failure, Model, Result, mac, mac_be, phy, seven};
use wifi::{Band, Channel};
use wifi_card::wide::Place;

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Giving it power.
    Open,
    Code,
    /// What was written in it when it was made. It says it with its program already working.
    FindOut,
    /// Its memory and its queues.
    Prepare,
    Radio,
    Ready,
}

/// Which frames it takes: those for this computer and those for everyone.
const USUAL_FILTER: u32 = B_AX_A_A1_MATCH
    | B_AX_A_BC
    | B_AX_A_MC
    | B_AX_A_UC_CAM_MATCH
    | B_AX_A_BC_CAM_MATCH
    | B_AX_A_PWR_MGNT
    | B_AX_A_FTM_REQ
    | 3 << B_AX_UID_FILTER_MASK.trailing_zeros()
    | B_AX_A_BCN_CHK_EN;

/// It is there where the radio is until somebody wants something else.
pub(crate) const FIRST: Place = Place {
    channel: Channel {
        band: Band::Two,
        number: 1,
    },
    width: wifi_card::wide::Width::Twenty,
};

/// Who can use the antennas: this, or the Bluetooth that is in the same chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turns {
    Ours,
    Theirs,
    /// In 5 GHz they do not disturb each other.
    Both,
}

/// It can always speak, and Bluetooth never.
pub(crate) const OWN_TURNS: MacAxCoexGnt = turns(true, false);

const fn turns(ours: bool, theirs: bool) -> MacAxCoexGnt {
    let ours = MacAxGnt {
        gnt_bt_sw_en: 1,
        gnt_bt: theirs as u8,
        gnt_wl_sw_en: 1,
        gnt_wl: ours as u8,
    };
    let speaks = MacAxWlAct {
        wlan_act_en: 1,
        wlan_act: !theirs as u8,
    };
    MacAxCoexGnt {
        band: [ours; 2],
        bt: [speaks; 2],
    }
}

impl<L: Link> Chip<L> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is, and with that the file that it needs.
    pub fn identify(&mut self) -> Result<Model, L::Error> {
        self.step = Step::Identify;
        let version = self.card.read(R_AX_SYS_CFG1)?;
        if [0, !0].contains(&version) {
            return Err(Failure::Silent);
        }
        self.card.hal.cv = (version >> 12 & 0xF) as u8;
        self.card.learn_cut()?;
        Ok(self.card.model)
    }

    /// Leaves it as when the computer is turned on, and with its program working.
    pub fn start(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            let result = self.start_once(file);
            if result.is_err() {
                // What has failed is what is of interest, not whether it can be turned off.
                let _ = self.card.turn_off();
            }
            match result {
                Err(failure @ (Failure::File | Failure::Model(_))) => return Err(failure),
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, file: &[u8]) -> Result<(), L::Error> {
        self.identify()?;
        self.card.know_way();
        if self.card.wire.speed_up(self.card.model)? {
            // From here on it is not known when it will go away, nor whether it will.
            const PATIENCE: u64 = 2000;
            self.card.wire.sleep(PATIENCE);
            self.identify()?;
        }
        // First only to know what is written in it, and then from the beginning.
        self.step = Step::Open;
        let (model, cut) = (self.card.model, self.card.hal.cv);
        let is_seven = self.card.chip.is_seven();
        self.card.turn_on()?;
        self.card.read_lock()?;
        let (lock, has_newer) = (self.card.lock, model.has_newer());
        let program = firmware::read(file, cut, has_newer, lock, model.shortens(), is_seven);
        let program = program.ok_or(Failure::File)?;
        if is_seven && !seven::start::is_known(program.version) {
            return Err(Failure::File);
        }
        self.card.version = program.version;
        self.step = Step::Code;
        self.card.load(&program, false)?;
        self.step = Step::FindOut;
        self.card.read_fuse()?;
        self.card.learn_abilities()?;
        let board = self.card.efuse.rfe_type;
        self.card.check_lists(&program.elements)?;
        self.card.read_heats(&program.elements)?;
        if !self.card.powers.read(&program.elements, board) {
            return Err(Failure::Model(board.into()));
        }
        self.card.turn_off()?;

        self.step = Step::Open;
        self.card.turn_on()?;
        self.step = Step::Code;
        self.card.load(&program, true)?;
        self.step = Step::Prepare;
        self.card.prepare()?;
        self.step = Step::Radio;
        self.card.prepare_radio(&program)?;
        let own = self.mac();
        self.card.introduce(own)?;
        self.card.go(FIRST, true)?;
        self.place = Some(FIRST);
        self.watch.start(self.card.wire.now());
        self.step = Step::Ready;
        Ok(())
    }

    /// It is not going to be used again. It may already have been taken out.
    pub fn stop(&mut self) {
        let _ = self.card.turn_off();
    }
}

impl<L: Link> Card<L> {
    /// How it is reached, which changes how its memory is shared out.
    fn know_way(&mut self) {
        (self.hci.kind, self.hci.dle_type) = match L::WAY {
            Way::Pci => (RTW89_HCI_TYPE_PCIE, RTW89_HCI_DLE_TYPE_PCIE),
            Way::Usb if self.wire.is_super() => (RTW89_HCI_TYPE_USB, RTW89_HCI_DLE_TYPE_USB3),
            Way::Usb => (RTW89_HCI_TYPE_USB, RTW89_HCI_DLE_TYPE_USB2),
        };
    }

    /// The first ones of one of the models do not say well which version they are.
    fn learn_cut(&mut self) -> Done<L> {
        const NOTHING: u32 = 0xDEAD_BEEF;
        if self.chip.chip_id == RTL8852A && u32::from(self.hal.cv) <= CHIP_CBV {
            let is_first = self.read(R_AX_GPIO0_7_FUNC_SEL)? == NOTHING;
            self.hal.cv = if is_first { CHIP_CAV } else { CHIP_CBV } as u8;
        }
        Ok(())
    }

    fn turn_on(&mut self) -> Done<L> {
        // If it was already on, it is turned off first.
        if self.try_on()? == 0 {
            return Ok(());
        }
        self.cut_power()?;
        sure(self.try_on()?)
    }

    fn try_on(&mut self) -> Done<L, i32> {
        const BUSY: i32 = -16;
        if self.chip.is_seven() {
            return self.try_on_seven();
        }
        self.is_on = true;
        mac::mac_power_switch_boot_mode(self)?;
        if self.get(R_AX_IC_PWR_STATE, B_AX_WLMAC_PWR_STE_MASK)? == MAC_AX_MAC_ON {
            return Ok(BUSY);
        }
        let result = self.switch_on()?;
        if result == 0 {
            self.write8(R_AX_SCOREBOARD + 3, MAC_AX_NOTIFY_TP_MAJOR as u8)?;
        }
        Ok(result)
    }

    fn cut_power(&mut self) -> Done<L> {
        if self.chip.is_seven() {
            return self.cut_power_seven();
        }
        mac::mac_power_switch_boot_mode(self)?;
        self.is_awake = false;
        sure(self.switch_off()?)?;
        self.write8(R_AX_SCOREBOARD + 3, MAC_AX_NOTIFY_PWR_MAJOR as u8)?;
        self.is_on = false;
        Ok(())
    }

    pub fn turn_off(&mut self) -> Done<L> {
        if !self.is_on {
            return Ok(());
        }
        let result = self.wire.close();
        self.cut_power()?;
        result
    }

    /// Gives it its program, for which it needs part of its memory and its way to this computer.
    fn load(&mut self, program: &Program, is_whole: bool) -> Done<L> {
        const TRIES: u32 = 5;
        if self.chip.is_seven() {
            self.open_ways_seven(is_whole)?;
        } else {
            self.open_ways()?;
        }
        for _ in 1..TRIES {
            match self.load_once(program, is_whole) {
                Err(Failure::Silent | Failure::Nonsense) => {}
                result => return result,
            }
        }
        match self.load_once(program, is_whole) {
            Err(Failure::Silent) if self.is_refused()? => Err(Failure::Refused),
            result => result,
        }
    }

    fn open_ways(&mut self) -> Done<L> {
        self.mac.qta_mode = RTW89_QTA_SCC;
        self.hal.rx_fltr = USUAL_FILTER;
        let moves = B_AX_HCI_TXDMA_EN | B_AX_HCI_RXDMA_EN;
        self.on(self.chip.hci_func_en_addr, moves)?;
        mac::mac_hci_func_en(self)?;
        mac::mac_dmac_func_pre_en(self)?;
        sure(mac::mac_dle_init(self, RTW89_QTA_DLFW, RTW89_QTA_SCC)?)?;
        sure(mac::mac_hfc_init(self, true, false, true)?)?;
        self.wire.prepare(self.model, self.hal.cv)
    }

    /// Whether it says that the signature or the sum of the program is wrong.
    fn is_refused(&mut self) -> Done<L, bool> {
        const REASONS: [u32; 3] = [
            RTW89_FWDL_CHECKSUM_FAIL,
            RTW89_FWDL_SECURITY_FAIL,
            RTW89_FWDL_CV_NOT_MATCH,
        ];
        let state = match self.chip.is_seven() {
            true => self.why_refused_seven()?,
            false => self.get(R_AX_WCPU_FW_CTRL, B_AX_WCPU_FWDL_STS_MASK)?,
        };
        Ok(REASONS.contains(&state))
    }

    fn load_once(&mut self, program: &Program, is_whole: bool) -> Done<L> {
        if self.chip.is_seven() {
            self.load_seven(program, is_whole)?;
        } else {
            self.load_usual(program)?;
        }
        (self.sequence, self.said, self.heard) = (0, 0, 0);
        self.wait(5000)?;
        sure(self.firmware_answers(RTW89_FWDL_CHECK_FREERTOS_DONE as u8)?)
    }

    fn load_usual(&mut self, program: &Program) -> Done<L> {
        mac::mac_disable_cpu(self)?;
        sure(mac::mac_enable_cpu(self, 0, true, false)?)?;
        if self.lock.is_some() {
            const SHARE: u32 = B_AX_IDMEM_SHARE_MODE_RECORD_MASK;
            self.set(R_AX_WCPU_FW_CTRL, SHARE, program.share)?;
            self.on(R_AX_WCPU_FW_CTRL, B_AX_IDMEM_SHARE_MODE_RECORD_VALID)?;
        }
        sure(mac::fwdl_check_path_ready(self, true)?)?;
        self.send_first(&program.code.header)?;
        sure(mac::fwdl_check_path_ready(self, false)?)?;
        self.write(R_AX_HALT_H2C_CTRL, 0)?;
        self.write(R_AX_HALT_C2H_CTRL, 0)?;
        self.send_sections(&program.code)
    }

    pub fn send_sections(&mut self, code: &Code) -> Done<L> {
        for section in &code.sections {
            for piece in section.chunks(code.piece) {
                self.send_code(piece)?;
            }
        }
        Ok(())
    }

    /// With how many antennas it can speak and hear.
    fn learn_abilities(&mut self) -> Done<L> {
        // Those of wifi 7 want to know how long the question is, and that Bluetooth is awake.
        const LENGTH: u32 = 2 << 8;
        let is_seven = self.chip.is_seven();
        let asked = [if is_seven { LENGTH } else { 0 }, 0, 0, 0];
        let (kind, answer) = (
            RTW89_FWCMD_H2CREG_FUNC_GET_FEATURE,
            RTW89_FWCMD_C2HREG_FUNC_PHY_CAP,
        );
        if is_seven {
            self.off(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN)?;
        }
        let said = self.ask(kind, asked, answer)?.ok_or(Failure::Silent)?;
        if is_seven {
            self.on(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN)?;
        }
        let byte = |word: u32, at: u32| (word >> (at * 8)) as u8;
        let (hears, speaks) = (byte(said[0], 2), byte(said[1], 0));
        let mut antennas = [byte(said[3], 1), byte(said[3], 2)];
        if self.has_one_antenna {
            antennas = [1, 1];
        }
        let chip = self.chip;
        let least = |said: u8, own: u8| if said == 0 { own } else { said.min(own) };
        let hal = &mut self.hal;
        hal.tx_nss = least(speaks, chip.tx_nss);
        hal.rx_nss = least(hears, chip.rx_nss);
        if antennas[0] == 1 || speaks == 1 && antennas == [2, 2] {
            hal.antenna_tx = RF_B;
        }
        if antennas[1] == 1 {
            hal.antenna_rx = RF_B;
        }
        if chip.rf_path_num == 1 {
            (hal.antenna_tx, hal.antenna_rx) = (RF_A, RF_A);
            hal.ant_diversity = self.efuse.rfe_type % 3 == 2;
        }
        let cut = u32::from(hal.cv);
        hal.support_igi = chip.chip_id == RTL8852A && cut <= CHIP_CBV;
        let is_first = chip.chip_id == RTL8852B && cut == CHIP_CAV;
        hal.support_cckpd = !hal.support_igi && !is_first;
        Ok(())
    }

    /// The parts that make and read the frames, once its program works.
    fn prepare(&mut self) -> Done<L> {
        if self.chip.is_seven() {
            return self.prepare_seven();
        }
        sure(self.start_signal()?)?;
        sure(mac::sys_init(self)?)?;
        sure(mac::trx_init(self)?)?;
        sure(mac::mac_feat_init(self)?)?;
        self.wire.open(self.model)?;
        self.order_help()
    }

    fn prepare_radio(&mut self, program: &Program) -> Done<L> {
        if self.chip.is_seven() {
            return self.prepare_radio_seven(program);
        }
        let elements = &program.elements;
        sure(self.stop_signal()?)?;
        sure(self.start_signal()?)?;
        self.write_list(elements, List::Signal)?;
        sure(self.init_powers()?)?;
        self.read_errors(elements)?;
        self.reset_signal(0)?;
        for radio in 0..self.chip.rf_path_num {
            self.write_radio(elements, radio)?;
        }
        self.set_place(channel(FIRST));
        self.keep_antennas()?;

        self.set_signal()?;
        phy::whole_phy_env_monitor_init(self)?;
        phy::whole_physts_parsing_init(self)?;
        phy::whole_phy_dig_init(self)?;
        phy::phy_cfo_init(self)?;
        phy::whole_phy_edcca_init(self)?;
        phy::phy_ul_tb_info_init(self)?;
        phy::phy_antdiv_init(self)?;
        self.set_board()?;
        phy::phy_antdiv_set_ant(self)?;
        phy::phy_preinit_rf_nctl(self)?;
        self.write_list(elements, List::Calibrations)?;
        self.finish_list()?;
        self.calibrate_first()?;
        self.set_reference(0)?;
        self.trim()?;
        self.set_antennas()?;

        sure(mac::mac_cfg_ppdu_status(self, 0, true)?)?;
        self.set_first_asks(R_AX_AGG_LEN_HT_0)
    }

    /// From which size on a frame asks for silence before it goes.
    pub fn set_first_asks(&mut self, at: u32) -> Done<L> {
        const TIME: u16 = 88 >> 5;
        const SIZE: u16 = 4080 >> 4;
        self.set16(at, B_AX_RTS_TXTIME_TH_MASK, TIME)?;
        self.set16(at, B_AX_RTS_LEN_TH_MASK, SIZE)
    }

    /// Gives the antennas to somebody else, or takes them back. The guide shares them out all the time,
    /// with a program of its own: here Bluetooth has them while there is no network, and in one of
    /// 5 GHz. Those of wifi 7 share them out in another way, which is not here.
    pub fn give_antennas(&mut self, to: Turns) -> Done<L> {
        if self.turns == to || self.chip.is_seven() {
            return Ok(());
        }
        let turns = turns(to != Turns::Theirs, to != Turns::Ours);
        if self.chip.chip_id == RTL8852C {
            sure(mac::mac_cfg_gnt_v1(self, &turns)?)?;
        } else {
            sure(mac::mac_cfg_gnt(self, &turns)?)?;
        }
        self.turns = to;
        Ok(())
    }

    /// The antennas are only for this: Bluetooth, which is in the same chip, is told and has to wait.
    pub fn keep_antennas(&mut self) -> Done<L> {
        const NOTICE: u32 = 1 << 14 | 1 << 1 | 1;
        const OWNER: u32 = B_AX_TOGGLE | MAC_AX_NOTIFY_TP_MAJOR << 24;
        const KEEP: u32 = B_MAC_AX_SB_FW_MASK & !(B_MAC_AX_BTGS1_NOTIFY << 24);
        self.learn_bluetooth()?;
        self.start_bluetooth()?;
        let said = self.read(R_AX_SCOREBOARD)? & KEEP;
        self.write(R_AX_SCOREBOARD, said | OWNER | NOTICE)?;
        self.wait(1000)?;
        self.turns = Turns::Ours;
        if self.chip.is_seven() {
            return self.take_turns_seven();
        }
        if self.chip.chip_id == RTL8852C {
            sure(mac::mac_cfg_gnt_v1(self, &OWN_TURNS)?)?;
            sure(mac::mac_cfg_ctrl_path_v1(self, true)?)?;
        } else {
            sure(mac::mac_cfg_gnt(self, &OWN_TURNS)?)?;
            sure(mac::mac_cfg_ctrl_path(self, true)?)?;
        }
        let hides = RTW89_MAC_AX_PLT_GNT_WL as u8;
        let hidden = MacAxPlt {
            band: 0,
            tx: hides,
            rx: hides,
        };
        sure(mac::mac_cfg_plt(self, &hidden)?)?;
        self.share_antenna(false, 0)
    }

    /// Who it is, and with whom it speaks: with nobody yet.
    fn introduce(&mut self, own: [u8; 6]) -> Done<L> {
        self.link.net_type = RTW89_NET_TYPE_NO_LINK as u8;
        self.link.wifi_role = RTW89_WIFI_ROLE_STATION as u8;
        self.link.self_role = RTW89_SELF_ROLE_CLIENT as u8;
        (self.network.beacon_int, self.network.dtim_period) = (100, 1);
        sure(self.update_port()?)?;
        if !self.chip.is_seven() {
            self.clear_tables()?;
        }
        self.order_flow()?;
        self.order_role(true)?;
        let nobody = Home {
            own,
            ..Home::default()
        };
        self.order_joined(&nobody)?;
        self.order_addresses(&nobody, Why::Begins)?;
        self.order_usual()
    }

    /// What the chip does by itself with the beacons of its network.
    pub fn update_port(&mut self) -> Done<L, i32> {
        match self.chip.is_seven() {
            true => mac_be::mac_port_update(self),
            false => mac::mac_port_update(self),
        }
    }

    /// The tables with how each one is spoken to, in the only place that is used.
    fn clear_tables(&mut self) -> Done<L> {
        const USUAL: [u32; 8] = [4, 0x400A_0004, 0, 0, 0, 0xE43_000B, 0, 0xB_8109];
        if self.lock.is_some() {
            // Only its program can.
            return Ok(());
        }
        for at in 0..4 {
            self.write(R_AX_FILTER_MODEL_ADDR, DMAC_TBL_BASE_ADDR + (at << 2))?;
            self.write(R_AX_INDIR_ACCESS_ENTRY, 0)?;
        }
        self.write(R_AX_FILTER_MODEL_ADDR, CMAC_TBL_BASE_ADDR)?;
        for (at, word) in (0..).zip(USUAL) {
            self.write(R_AX_INDIR_ACCESS_ENTRY + (at << 2), word)?;
        }
        Ok(())
    }
}
