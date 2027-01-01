//! What the made-up chip does when it is one of wifi 7, as the guide says that the real one does.

use super::names::*;
use super::{Fake, LINK, Load, OWN, Order, REGISTERS, file, word};

/// Where the registers of the signal start, and how far those of its second half are.
pub const SIGNAL: u32 = 0x2_0000;
const B_BE_PLATFORM_EN: u32 = 1;
const B_HWSI_DATA_ADDR: u32 = 0xFF;
const B_HWSI_DATA_VAL: u32 = 0xFFF_FF00;
const BE_RXD_A1_MATCH: u32 = 1 << 10;
const SPEAKERS: [u32; 2] = [0x1_0000, 0x1_4000];

/// Where its address is, by each way.
const ADDRESSES: [u32; 2] = [0x3104, 0x4078];

/// How many bytes each of the orders of the calibrations has: the powers, the two sides, the distortion,
/// the gaps, the converter, its zero, and where it is going to be.
const CALIBRATIONS: [(u32, usize); 7] = [
    (H2C_FUNC_RFK_TSSI_OFFLOAD, 300),
    (H2C_FUNC_RFK_IQK_OFFLOAD, 8),
    (H2C_FUNC_RFK_DPK_OFFLOAD, 8),
    (H2C_FUNC_RFK_TXGAPK_OFFLOAD, 8),
    (H2C_FUNC_RFK_DACK_OFFLOAD, 3),
    (H2C_FUNC_RFK_RXDCK_OFFLOAD, 9),
    (H2C_FUNC_RFK_PRE_NOTIFY, 84),
];

impl Fake {
    pub fn is_seven(&self) -> bool {
        self.model == wifi_realtek_ax::Model::Rtl8922a
    }

    pub fn begin_seven(&mut self) {
        self.set(R_BE_SYS_PW_CTRL, B_BE_RDY_SYSPWR);
        // It has to be told to go to its first state.
        self.set(R_BE_SYSON_FSM_MON, 5);
        self.put(
            R_BE_IC_PWR_STATE,
            B_BE_WHOLE_SYS_PWR_STE_MASK,
            MAC_AX_SYS_ACT,
        );
        self.set(
            R_BE_SYS_WL_EFUSE_CTRL & !3,
            B_BE_AUTOLOAD_SUS << ((R_BE_SYS_WL_EFUSE_CTRL & 3) * 8),
        );
        self.set(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN);
        self.leave_address();
    }

    /// Nobody wrote its address.
    pub fn forget_address(&mut self) {
        self.is_nameless = true;
        self.leave_address();
    }

    fn leave_address(&mut self) {
        let own = if self.is_nameless { [0xFF; 6] } else { OWN };
        for at in ADDRESSES {
            self.registers[at as usize..at as usize + 6].copy_from_slice(&own);
        }
    }

    /// Its board, its powers, its crystal and its version.
    pub fn write_fuse_seven(&mut self) {
        let mut map = vec![0xFF; 0x240];
        map[0x10..0x2C].fill(4);
        map[0x3A..0x56].fill(0xFC);
        map[0xB9] = 0x40;
        map[0xCA] = 1;
        map[0xD0..0xD2].copy_from_slice(&[0x20, 0x21]);
        self.fuse = vec![0xFF; 0x1800];
        let mut at = 4;
        // Something of another part, that has to be jumped over.
        self.fuse[at..at + 5].copy_from_slice(&[0, 0, 0x0E, 7, 7]);
        at += 5;
        for (number, piece) in map.chunks(8).enumerate() {
            if piece.iter().all(|&byte| byte == 0xFF) {
                continue;
            }
            let header = (1 << 17 | (number as u32) << 4).to_be_bytes();
            self.fuse[at..at + 3].copy_from_slice(&header[1..]);
            self.fuse[at + 3..at + 11].copy_from_slice(piece);
            at += 11;
        }
        self.fuse[0x17CA] = 0x1F;
        for at in [0x1706, 0x1707, 0x1733, 0x1734, 0x1700, 0x1708, 0x1735] {
            self.fuse[at] = 0x42;
        }
    }

    /// The part that speaks has no clock, and nothing can be known of it.
    pub fn is_asleep_seven(&self, at: u32) -> bool {
        SPEAKERS.into_iter().any(|start| {
            let own = start..start + 0x4000;
            let is_awake = self.register(start) & B_BE_CMAC_EN != 0;
            own.contains(&at) && at & !3 > start + 4 && !is_awake
        })
    }

    pub fn check_seven(&self, at: u32) {
        assert!((at as usize) < REGISTERS, "{at:x}");
        if at >= 0x8000 {
            assert!(self.has_power, "it has no power: {at:x}");
        }
        if (SIGNAL..2 * SIGNAL).contains(&at) {
            const ON: u32 = B_BE_FEN_BB_IP_RSTN | B_BE_FEN_BBPLAT_RSTB;
            let on = self.register(R_BE_FEN_RST_ENABLE);
            // The small computer of this part is above, and only needs one of them.
            let is_computer = at >= SIGNAL + 0x1_0000;
            let wanted = if is_computer { B_BE_FEN_BB_IP_RSTN } else { ON };
            assert_eq!(on & wanted, wanted, "{at:x}");
        }
        if (0x8C00..0xB000).contains(&at) {
            const WORKS: u32 = B_BE_MAC_FUNC_EN | B_BE_DMAC_FUNC_EN;
            let on = self.register(R_BE_DMAC_FUNC_EN);
            assert_eq!(on & WORKS, WORKS, "{at:x}");
        }
    }

    /// Each thing that it is asked for with one bit, it says with another one that it is so.
    fn follow(&mut self, at: u32, asked: u32, said: u32) {
        let value = self.register(at);
        let new = if value & asked != 0 {
            value | said
        } else {
            value & !said
        };
        self.set(at, new);
    }

    pub fn obey_seven(&mut self, at: u32) {
        let value = self.register(at);
        match at {
            R_BE_SYSON_FSM_MON if value & WLAN_FSM_SET != 0 => self.set(at, WLAN_FSM_IDLE),
            R_BE_SYS_PW_CTRL => {
                if value & B_BE_APFN_ONMAC != 0 {
                    assert_eq!(value & (B_BE_APFM_SWLPS | B_BE_APDM_HPDN), 0);
                    assert_ne!(value & B_BE_EN_WLON, 0);
                    self.has_power = true;
                    self.put(R_BE_IC_PWR_STATE, B_BE_WLMAC_PWR_STE_MASK, 1);
                    self.set(at, value & !B_BE_APFN_ONMAC);
                }
                if value & B_BE_APFM_OFFMAC != 0 {
                    self.begin();
                }
            }
            R_BE_HCI_OPT_CTRL => {
                self.follow(at, B_BE_HAXIDMA_IO_EN, B_BE_HAXIDMA_IO_ST);
                self.follow(at, B_BE_HCI_WLAN_IO_EN, B_BE_HCI_WLAN_IO_ST);
            }
            R_BE_PLATFORM_ENABLE => {
                let is_on = value & B_BE_WCPU_EN != 0 && value & B_BE_HOLD_AFTER_RESET == 0;
                let how = self.register(R_BE_WCPU_FW_CTRL);
                if value & B_BE_WCPU_EN == 0 {
                    self.load = Load::Off;
                } else if is_on && self.load == Load::Off {
                    assert_ne!(value & B_BE_PLATFORM_EN, 0);
                    assert_ne!(self.register(R_BE_SYS_CLK_CTRL) & B_BE_CPU_CLK_EN, 0);
                    assert_ne!(how & B_BE_WLANCPU_FWDL_EN, 0);
                    assert_eq!(how & B_BE_WDT_PLT_RST_EN, 0);
                    let cut = self.field(R_BE_WCPU_FW_CTRL, B_BE_WCPU_ROM_CUT_VAL_MASK);
                    assert_eq!(cut, 2, "its version is the second one");
                    self.wait_for_header();
                }
            }
            R_BE_DMAC_FUNC_EN if value & B_BE_DLE_WDE_EN != 0 => {
                // Its memory is shared out when it is turned on.
                self.set(R_AX_WDE_INI_STATUS, 3);
                self.set(R_AX_PLE_INI_STATUS, 3);
            }
            R_BE_HCI_FC_CTRL if value & B_BE_HCI_FC_EN != 0 => {
                let all = self.field(R_BE_PUB_PAGE_CTRL2, B_BE_PUBPG_ALL_MASK);
                assert_ne!(all, 0);
                self.set(0xB7A0, all);
            }
            R_BE_SS_CTRL => self.set(at, value | B_BE_SS_INIT_DONE),
            R_BE_MLO_INIT_CTL if value & B_BE_MLO_TABLE_REINIT == 0 => {
                self.set(at, value | B_BE_MLO_TABLE_INIT_DONE);
            }
            R_BE_RESPBA_CAM_CTRL => self.put(at, B_BE_BACAM_RST_MASK, 0),
            R_BE_ADDR_CAM_CTRL => self.set(at, value & !B_BE_ADDR_CAM_CLR),
            R_BE_PLE_BUFMGN_CTL => self.set(at, value & !B_BE_PLE_AVAL_UPD_REQ),
            R_BE_WDE_BUFMGN_CTL => self.set(at, value & !B_BE_WDE_AVAL_UPD_REQ),
            R_AX_WLAN_XTAL_SI_CTRL => self.obey_side(value),
            R_BE_EFUSE_CTRL => {
                // Bluetooth has to be awake, and it has to have its electricity.
                let asleep = self.register(R_BE_WL_BT_PWR_CTRL) & B_BE_BT_DISN_EN;
                assert_eq!(asleep, 0);
                let feeds = self.register(R_BE_SYS_ISO_CTRL & !3);
                let feeds = feeds >> ((R_BE_SYS_ISO_CTRL & 3) * 8);
                assert_ne!(feeds & B_BE_PWC_EV2EF_B, 0);
                assert_eq!(feeds & B_BE_ISO_EB2CORE, 0);
                let place = self.field(at, B_BE_EF_ADDR_MASK) as usize;
                let read = word(&self.fuse, place);
                self.set(R_BE_EFUSE_CTRL_1_V1, read);
                self.set(at, value | B_BE_EF_RDY);
            }
            R_BE_H2CREG_CTRL if value & 0xFF != 0 => {
                let asked = self.register(R_BE_H2CREG_DATA0);
                assert_eq!(asked >> 8 & 0xF, 2, "how long it is");
                let asleep = self.register(R_BE_WL_BT_PWR_CTRL) & B_BE_BT_DISN_EN;
                assert_eq!(asleep, 0);
                self.answer([
                    R_BE_H2CREG_CTRL,
                    R_BE_H2CREG_DATA0,
                    R_BE_C2HREG_DATA0,
                    R_BE_C2HREG_CTRL,
                ]);
            }
            _ => {}
        }
    }

    fn wait_for_header(&mut self) {
        let how = self.register(R_BE_WCPU_FW_CTRL) & !B_BE_DLFW_PATH_RDY;
        self.set(R_BE_WCPU_FW_CTRL, how | B_BE_H2C_PATH_RDY);
        self.load = Load::Header;
        self.loaded.clear();
    }

    pub fn take_header_seven(&mut self) {
        let how = self.register(R_BE_WCPU_FW_CTRL) & !B_BE_H2C_PATH_RDY;
        self.set(R_BE_WCPU_FW_CTRL, how | B_BE_DLFW_PATH_RDY);
        let is_first = how & B_BE_WLANCPU_FWDL_EN != 0;
        if is_first {
            assert_eq!(self.register(R_BE_SECURE_BOOT_MALLOC_INFO), 0x2024_8000);
        }
    }

    /// One of its programs is whole. The other one, if it is expected, comes then.
    pub fn finish_seven(&mut self, is_right: bool) {
        const BAD_SUM: u32 = 4;
        const WORKS: u32 = 3;
        let how = self.register(R_BE_WCPU_FW_CTRL);
        if !is_right {
            self.put(R_BE_WCPU_FW_CTRL, B_BE_WCPU_FWDL_STATUS_MASK, BAD_SUM);
            return;
        }
        let own = match how & B_BE_WLANCPU_FWDL_EN {
            0 => B_BE_BBMCU0_FWDL_EN,
            own => own,
        };
        let left = how & !own;
        self.set(R_BE_WCPU_FW_CTRL, left);
        if left & B_BE_BBMCU0_FWDL_EN != 0 {
            self.wait_for_header();
            return;
        }
        self.put(R_BE_WCPU_FW_CTRL, B_BE_WCPU_FWDL_STATUS_MASK, WORKS);
        self.load = Load::Works;
        self.starts += 1;
        self.told = 0;
        self.orders.clear();
    }

    pub fn obey_signal_seven(&mut self, at: u32) {
        let value = self.signal_register(at);
        // Each radio is asked through some registers, and answers in others.
        for (radio, [asks, tells, says]) in [[0x2ADC, 0x2AE0, 0x2C24], [0x2BDC, 0x2BE0, 0x2D24]]
            .into_iter()
            .enumerate()
        {
            if at == asks && value & B_HWSI_ADD_RD != 0 {
                let place = (value & B_HWSI_ADD_MASK) >> B_HWSI_ADD_MASK.trailing_zeros();
                let own = self.radios[radio].get(&place).copied().unwrap_or(0);
                self.set_signal(says, own | B_HWSI_VAL_RDONE);
            }
            if at == tells {
                let place = value & B_HWSI_DATA_ADDR;
                let new = (value & B_HWSI_DATA_VAL) >> B_HWSI_DATA_VAL.trailing_zeros();
                self.radios[radio].insert(place, new);
                self.obey_radio(radio, place, new);
            }
        }
    }

    /// It calibrates what it is told, and says that it has done it.
    pub fn take_order_seven(&mut self, order: &Order) {
        const TABLES: u32 = 5;
        let size = order.content.len();
        let expected = match (order.part, order.class, order.order) {
            (1, TABLES, _) => 4 + 2 * 16 * 4,
            // The table of addresses, with the program of this file.
            (1, 6, 0) => 15 * 4,
            (1, 8, 0) => 3 * 4,
            (1, 9, H2C_FUNC_MAC_MACID_PAUSE_SLEEP) => 64 * 4,
            (2, 1, 0) => 6 * 4,
            (2, 0xB, which) => {
                let found = CALIBRATIONS.iter().find(|one| one.0 == which);
                found.expect("it does not know that calibration").1
            }
            _ => size,
        };
        assert_eq!(size, expected, "{order:?}");
        if order.part == 2 && order.class == 0xB && !self.is_mute {
            const DONE: u32 = 2 | 9 << 2;
            let mut all = Vec::new();
            for word in [12 | 10 << 24, 0, 0, 0, 0, 0, DONE, 12, 1] {
                all.extend(word.to_le_bytes());
            }
            self.out.push_back(all);
        }
    }

    pub fn give_seven(&mut self, turn: u32, flags: u32, speed: u32, frame: &[u8]) {
        const LONG: u32 = 1 << 31;
        const SUM: usize = 4;
        let is_for_us = frame.get(4..10).is_some_and(|to| to == OWN);
        let size = (frame.len() + SUM) as u32;
        let flags = flags | if is_for_us { BE_RXD_A1_MATCH } else { 0 };
        let mut all = Vec::new();
        for word in [size | LONG, 0, 0, flags, turn << 8 | speed << 20] {
            all.extend(word.to_le_bytes());
        }
        all.extend([0; 5 * 4]);
        all.extend(frame);
        all.extend([0xCC; SUM]);
        self.out.push_back(all);
    }

    pub fn measure_seven(&mut self, turn: u32, dbm: i8) {
        const IS_VALID: u32 = 1 << 7;
        const OF_FRAME: u32 = 12;
        const TWENTY: u32 = 2;
        let signal = ((i32::from(dbm) + 110) * 2) as u32;
        // One user with its hole, what follows, a header, and what is measured of 802.11a or later.
        let body = [
            1,
            0,
            0,
            0,
            signal << 24 | 5 << 8 | IS_VALID | OF_FRAME,
            signal << 8 | signal,
            3 << 28 | signal << 8 | 1,
            0x30 << 8,
            0,
            0,
            0,
            TWENTY << 29,
            0,
            0,
            signal << 16 | signal << 4,
            0,
        ];
        let mut all = Vec::new();
        for word in [(body.len() as u32 * 4) | 1 << 24, 0, 0, 0, turn << 8, 0] {
            all.extend(word.to_le_bytes());
        }
        all.extend(body.iter().flat_map(|word: &u32| word.to_le_bytes()));
        self.out.push_back(all);
    }
}

/// How many bytes of its program go at once: each file says it.
pub const PIECE: usize = 1500;

/// The registers of its link do not lose what they have.
pub fn is_of_link(at: usize) -> bool {
    LINK.contains(&at)
}

/// What the program of the part that speaks has to be.
pub fn radio_program() -> Vec<Vec<u8>> {
    file::sections(7, None)
}
