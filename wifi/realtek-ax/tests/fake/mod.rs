//! A made-up chip that asks for what the guide says that the real one needs, and in the same order. It
//! knows nothing of how this crate does it.
#![allow(dead_code)]

pub mod board;
pub mod file;
#[path = "../../src/names.rs"]
mod names;
pub mod seven;
pub mod stick;

use names::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_realtek_ax::{Chip, Link, Model};

pub const OWN: Mac = [2, 0, 0, 0, 0, 1];
pub const SPARE: Mac = [0x31, 2, 3, 4, 5, 6];

const BB: u32 = 0x1_0000;
const REGISTERS: usize = 0x8_0000;
/// Bigger than any register, for those that are behind a window.
const WINDOW: u32 = 0x4_0000;
const LINK: std::ops::Range<usize> = 0x3000..0x4000;

/// An order for its program: what it is for, and what it says.
#[derive(Clone, Debug)]
pub struct Order {
    pub part: u32,
    pub class: u32,
    pub order: u32,
    pub content: Vec<u8>,
}

impl Order {
    pub fn is(&self, part: u32, class: u32, order: u32) -> bool {
        [self.part, self.class, self.order] == [part, class, order]
    }

    pub fn word(&self, at: usize) -> u32 {
        word(&self.content, at * 4)
    }
}

#[derive(Clone, Debug)]
pub struct Sent {
    pub ring: usize,
    /// What went before the frame.
    pub words: Vec<u32>,
    pub frame: Vec<u8>,
}

impl Sent {
    /// The last part of what goes before it, which is the same in all of them.
    pub fn info(&self) -> &[u32] {
        match self.words.len() {
            16 => &self.words[8..],
            size => &self.words[size - 6..],
        }
    }
}

pub fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[derive(Default, PartialEq, Clone, Copy, Debug)]
enum Load {
    #[default]
    Off,
    /// It waits for the header.
    Header,
    Pieces,
    Works,
}

/// How many antennas each one has.
pub fn antennas(model: Model) -> usize {
    match model {
        Model::Rtl8851b => 1,
        _ => 2,
    }
}

pub struct Fake {
    pub model: Model,
    registers: Vec<u8>,
    cut: u32,
    pub now: u64,
    micros: u64,
    pub radios: [HashMap<u32, u32>; 2],
    side: [u8; 256],
    pub fuse: Vec<u8>,
    /// What is written near the radio.
    pub near: Vec<u8>,
    has_power: bool,
    load: Load,
    header: Vec<u8>,
    loaded: Vec<u8>,
    /// Nobody wrote its address.
    pub is_nameless: bool,
    /// What it has to receive, if it is known.
    pub wanted: Option<Vec<Vec<u8>>>,
    pub tables: HashMap<u32, u32>,
    pub turns: HashMap<u32, u32>,
    /// How many orders it has been given.
    told: u32,
    pub orders: Vec<Order>,
    pub sent: Vec<Sent>,
    /// What it is going to give.
    pub out: VecDeque<Vec<u8>>,
    /// In which channel it has been told to be, each time that it changes.
    pub channels: Vec<u8>,
    pub shots: Vec<u32>,
    pub starts: u32,
    /// What it answers is nonsense, or nothing.
    pub is_mute: bool,
    turn: u32,
    /// How many times it can still be asked something before it is taken out.
    pub left: u32,
    /// If it is not 0, what the radio parts say is made up, from this number.
    pub noise: u64,
    /// What it has been asked in vain, many times.
    pub stuck: BTreeSet<u32>,
    asked: (u32, u32),
    /// How many packets each endpoint takes in a row, if it is by USB.
    pub bursts: HashMap<u32, u32>,
    /// The last things that were asked and told, to know where it has gone wrong.
    trail: VecDeque<(char, u32, u32)>,
}

impl Fake {
    pub fn new(model: Model) -> Self {
        let mut fake = Self {
            model,
            registers: vec![0; REGISTERS],
            cut: 1,
            now: 1000,
            micros: 0,
            radios: Default::default(),
            side: [0; 256],
            fuse: vec![0xFF; 0x800],
            near: vec![0xFF; 0x60],
            has_power: false,
            load: Load::Off,
            header: Vec::new(),
            loaded: Vec::new(),
            is_nameless: false,
            wanted: None,
            tables: HashMap::new(),
            turns: HashMap::new(),
            told: 0,
            orders: Vec::new(),
            sent: Vec::new(),
            out: VecDeque::new(),
            channels: Vec::new(),
            shots: Vec::new(),
            starts: 0,
            is_mute: false,
            turn: 0,
            left: u32::MAX,
            noise: 0,
            stuck: BTreeSet::new(),
            asked: (0, 0),
            bursts: HashMap::new(),
            trail: VecDeque::new(),
        };
        fake.write_fuse(&whole_fuse());
        if fake.is_seven() {
            fake.write_fuse_seven();
        }
        fake.begin();
        fake
    }

    /// As it is when it has just been given electricity.
    fn begin(&mut self) {
        // The part of its link does not lose what it has.
        let link = self.registers[LINK].to_vec();
        self.registers.fill(0);
        self.registers[LINK].copy_from_slice(&link);
        self.set(R_AX_SYS_CFG1, self.cut << 12 | 1 << 20);
        self.set(R_AX_SYS_PW_CTRL, B_AX_RDY_SYSPWR);
        self.set(R_AX_AFE_LDO_CTRL, B_AX_AON_OFF_PC_EN);
        self.registers[R_AX_SYS_WL_EFUSE_CTRL as usize] = B_AX_AUTOLOAD_SUS as u8;
        self.set(R_AX_LTE_CTRL, 0x20 << 24);
        self.radios = Default::default();
        self.load = Load::Off;
        self.has_power = false;
        if self.is_seven() {
            self.begin_seven();
        }
    }

    /// Writes the pieces that are not empty as they are written in the real one.
    pub fn write_fuse(&mut self, map: &[u8]) {
        let mut at = 4;
        self.fuse[..0x4C0].fill(0xFF);
        for (number, piece) in map.chunks(8).enumerate() {
            if piece.iter().all(|&byte| byte == 0xFF) {
                continue;
            }
            self.fuse[at] = 0x30 | (number >> 4) as u8;
            self.fuse[at + 1] = (number << 4) as u8;
            self.fuse[at + 2..at + 10].copy_from_slice(piece);
            at += 10;
        }
        assert!(at < 0x4C0);
    }

    pub fn register(&self, at: u32) -> u32 {
        word(&self.registers, at as usize & !3)
    }

    /// Where those of the signal start.
    fn signal_start(&self) -> u32 {
        if self.is_seven() { seven::SIGNAL } else { BB }
    }

    /// One of those of the signal.
    pub fn signal_register(&self, at: u32) -> u32 {
        self.register(self.signal_start() + at)
    }

    pub fn set(&mut self, at: u32, value: u32) {
        let at = at as usize;
        self.registers[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn set_signal(&mut self, at: u32, value: u32) {
        self.set(self.signal_start() + at, value);
    }

    fn field(&self, at: u32, mask: u32) -> u32 {
        (self.register(at) & mask) >> mask.trailing_zeros()
    }

    fn put(&mut self, at: u32, mask: u32, value: u32) {
        let old = self.register(at);
        self.set(at, old & !mask | value << mask.trailing_zeros() & mask);
    }

    /// Its program says that something has gone wrong.
    pub fn fall(&mut self, why: u32) {
        self.set(R_AX_HALT_C2H, why);
        self.set(R_AX_HALT_C2H_CTRL, 1);
    }

    /// How hot its radios are.
    pub fn warm(&mut self, warmth: u32) {
        for radio in &mut self.radios {
            radio.insert(0x42, warmth << 10 | warmth << 1);
        }
    }

    pub fn works(&self) -> bool {
        self.load == Load::Works
    }

    /// One of those of the crystal and what is around it.
    pub fn side(&self, at: usize) -> u8 {
        self.side[at]
    }

    /// Which version of the chip it is.
    pub fn set_cut(&mut self, cut: u32) {
        self.cut = cut;
        self.set(R_AX_SYS_CFG1, cut << 12 | 1 << 20);
    }

    /// Two of them have many of their registers in other places.
    pub fn is_newer(&self) -> bool {
        self.model == Model::Rtl8852c || self.is_seven()
    }

    /// How much goes before an order, and before a frame.
    pub fn before_order(&self) -> usize {
        match self.model {
            Model::Rtl8852c => 16,
            _ => 24,
        }
    }

    pub fn before_frame(&self) -> usize {
        match self.model {
            Model::Rtl8852c => 56,
            Model::Rtl8922a => 64,
            _ => 48,
        }
    }

    pub fn is_on(&self) -> bool {
        self.has_power
    }

    pub fn pass(&mut self, microseconds: u64) {
        self.micros += microseconds;
        self.now += self.micros / 1000;
        self.micros %= 1000;
    }

    /// The part that speaks has no clock, and nothing can be known of it.
    fn is_asleep(&self, at: u32) -> bool {
        if self.is_seven() {
            return self.is_asleep_seven(at);
        }
        let is_speaker = (0xC000..0x1_0000).contains(&at);
        is_speaker && !matches!(at & !3, 0xC000 | 0xC004) && self.register(R_AX_CK_EN) == 0
    }

    fn check(&self, at: u32) {
        if self.is_seven() {
            return self.check_seven(at);
        }
        assert!((at as usize) < REGISTERS, "{at:x}");
        if at >= 0x8000 {
            assert!(self.has_power, "it has no power: {at:x}");
        }
        if (BB..BB + 0x1_0000).contains(&at) {
            // Its two resets.
            let on = 0b11;
            assert_eq!(
                self.register(R_AX_SYS_FUNC_EN & !3) >> 16 & on,
                on,
                "{at:x}"
            );
        }
        if (0x8800..0xC000).contains(&at) {
            const WORKS: u32 = B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN;
            let on = self.register(R_AX_DMAC_FUNC_EN);
            assert_eq!(on & WORKS, WORKS, "{at:x}");
        }
    }

    fn note(&mut self, what: char, at: u32, value: u32) {
        if at != R_AX_SYS_CFG1 && self.trail.back() != Some(&(what, at, value)) {
            self.trail.push_back((what, at, value));
            if self.trail.len() > 400 {
                self.trail.pop_front();
            }
        }
    }

    pub fn say_trail(&self) {
        for (what, at, value) in &self.trail {
            eprintln!("{what} {at:05x} {value:08x}");
        }
    }

    pub fn read(&mut self, at: u32, size: usize) -> u32 {
        let value = self.read_any(at, size);
        self.note('r', at, value);
        const TOO_MANY: u32 = 50;
        // The first of these gives a byte each time, and the second, something else to add.
        if ![
            R_AX_SYS_CFG1,
            R_AX_EFUSE_CTRL,
            BB + R_DBG32_D,
            R_BE_EFUSE_CTRL,
        ]
        .contains(&at)
        {
            let count = if self.asked.0 == at {
                self.asked.1 + 1
            } else {
                0
            };
            self.asked = (at, count);
            if count == TOO_MANY {
                self.stuck.insert(at);
            }
        }
        value
    }

    fn read_any(&mut self, at: u32, size: usize) -> u32 {
        self.check(at);
        let start = self.signal_start();
        if self.noise != 0 && (start..2 * start).contains(&at) {
            self.pass(1);
            self.noise ^= self.noise << 13;
            self.noise ^= self.noise >> 7;
            self.noise ^= self.noise << 17;
            // Now and then it does say that it has ended.
            return match self.noise >> 60 {
                0..4 => 0x55 | 0x8000,
                4..6 => 0,
                6..8 => !0,
                _ => (self.noise >> 16) as u32,
            } >> (32 - size * 8);
        }
        assert_eq!(at as usize % size, 0);
        if at == R_AX_SYS_CFG1 {
            self.micros += 1;
        }
        self.pass(0);
        if self.is_asleep(at) {
            assert!(
                size == 4 || self.is_seven(),
                "it is not read in pieces: {at:x}"
            );
            return 0xDEAD_BEEF >> (32 - size * 8);
        }
        if self.is_window(at) {
            let place = self.register(R_AX_FILTER_MODEL_ADDR) + (at & 0xFFF);
            return self.tables.get(&place).copied().unwrap_or(0);
        }
        let radio = self.direct_radio(at);
        if let Some((radio, register)) = radio {
            return self.radios[radio].get(&register).copied().unwrap_or(0);
        }
        let mut bytes = [0; 4];
        let at = at as usize;
        bytes[..size].copy_from_slice(&self.registers[at..at + size]);
        u32::from_le_bytes(bytes)
    }

    fn is_window(&self, at: u32) -> bool {
        !self.is_seven() && (WINDOW..WINDOW + 0x1000).contains(&at)
    }

    /// Those of the radios that are seen from outside.
    fn direct_radio(&self, at: u32) -> Option<(usize, u32)> {
        let at = at.checked_sub(self.signal_start())?;
        // One of the models has all of them there, and the others have only the newest.
        let (radio, more) = match (self.model, at) {
            (Model::Rtl8852a, 0xC000..0xC400) => (0, 0),
            (Model::Rtl8852a, 0xD000..0xD400) => (1, 0),
            (Model::Rtl8852a, _) => return None,
            (_, 0xE000..0xE400) => (0, 0x1_0000),
            (_, 0xF000..0xF400) => (1, 0x1_0000),
            _ => return None,
        };
        Some((radio, more | (at & 0x3FF) >> 2))
    }

    pub fn write(&mut self, at: u32, value: u32, size: usize) {
        self.note('w', at, value);
        self.asked = (0, 0);
        self.check(at);
        assert_eq!(at as usize % size, 0);
        if self.is_window(at) {
            let place = self.register(R_AX_FILTER_MODEL_ADDR) + (at & 0xFFF);
            self.tables.insert(place, value);
            return;
        }
        if let Some((radio, register)) = self.direct_radio(at) {
            self.radios[radio].insert(register, value & 0xF_FFFF);
            if register < 0x100 {
                self.obey_radio(radio, register, value & 0xF_FFFF);
            }
            return;
        }
        let start = at as usize;
        self.registers[start..start + size].copy_from_slice(&value.to_le_bytes()[..size]);
        self.obey(at & !3);
        let signal = self.signal_start();
        if self.is_seven() && (signal..signal + 0x1_0000).contains(&at) {
            self.obey_signal_seven(at & !3 & 0xFFFF);
        } else if (signal..signal + 0x1_0000).contains(&at) {
            self.obey_signal(at & !3 & 0xFFFF);
        }
    }

    /// What some of the registers do by themselves.
    fn obey(&mut self, at: u32) {
        if self.is_seven() {
            return self.obey_seven(at);
        }
        let value = self.register(at);
        match at {
            R_AX_SYS_PW_CTRL => {
                if value & B_AX_APFN_ONMAC != 0 {
                    assert_eq!(value & (B_AX_APFM_SWLPS | B_AX_APDM_HPDN), 0);
                    self.has_power = true;
                    self.put(R_AX_IC_PWR_STATE, B_AX_WLMAC_PWR_STE_MASK, 1);
                    self.set(at, value & !B_AX_APFN_ONMAC);
                }
                if value & B_AX_APFM_OFFMAC != 0 {
                    self.begin();
                }
            }
            R_AX_PLATFORM_ENABLE => {
                let is_on = value & B_AX_WCPU_EN != 0;
                if !is_on {
                    self.load = Load::Off;
                } else if self.load == Load::Off {
                    let how = self.register(R_AX_WCPU_FW_CTRL);
                    assert_ne!(self.register(R_AX_SYS_CLK_CTRL) & B_AX_CPU_CLK_EN, 0);
                    assert_ne!(how & B_AX_WCPU_FWDL_EN, 0);
                    self.set(R_AX_WCPU_FW_CTRL, how | B_AX_H2C_PATH_RDY);
                    self.load = Load::Header;
                    self.loaded.clear();
                }
            }
            R_AX_DMAC_FUNC_EN => {
                // Its memory is shared out when it is turned on.
                if value & B_AX_DLE_WDE_EN != 0 {
                    self.set(R_AX_WDE_INI_STATUS, 3);
                    self.set(R_AX_PLE_INI_STATUS, 3);
                }
            }
            // How much of the memory is free for all the rings.
            R_AX_HCI_FC_CTRL if value & B_AX_HCI_FC_EN != 0 => {
                let all = self.field(R_AX_PUB_PAGE_CTRL2, B_AX_PUBPG_ALL_MASK);
                assert_ne!(all, 0);
                self.set(R_AX_PUB_PAGE_INFO2, all);
            }
            R_AX_HCI_FC_CTRL_V1 if self.is_newer() && value & B_AX_HCI_FC_EN != 0 => {
                let all = self.field(R_AX_PUB_PAGE_CTRL2_V1, B_AX_PUBPG_ALL_MASK);
                assert_ne!(all, 0);
                self.set(R_AX_PUB_PAGE_INFO2_V1, all);
            }
            // Those with which it is agreed who uses the antennas.
            R_AX_LTE_CTRL => {
                let place = value & 0xFFFF;
                if value >> 30 == 3 {
                    let new = self.register(R_AX_LTE_WDATA);
                    self.turns.insert(place, new);
                } else {
                    let own = self.turns.get(&place).copied().unwrap_or(0);
                    self.set(R_AX_LTE_RDATA, own);
                }
                self.set(at, value | 0x20 << 24);
            }
            R_AX_SS_CTRL => self.registers[at as usize + 3] |= 0x80,
            R_AX_RESPBA_CAM_CTRL => self.put(at, B_AX_BACAM_RST_MASK, 0),
            R_AX_WLAN_XTAL_SI_CTRL => self.obey_side(value),
            R_AX_EFUSE_CTRL => {
                let place = value >> B_AX_EF_ADDR_MASK.trailing_zeros() & 0x7FF;
                let byte = self.fuse[place as usize];
                self.set(at, value & !0xFF | u32::from(byte) | B_AX_EF_RDY);
            }
            R_AX_ADDR_CAM_CTRL => self.set(at, value & !B_AX_ADDR_CAM_CLR),
            R_AX_H2CREG_CTRL if !self.is_newer() && value & 0xFF != 0 => {
                self.answer([
                    R_AX_H2CREG_CTRL,
                    R_AX_H2CREG_DATA0,
                    R_AX_C2HREG_DATA0,
                    R_AX_C2HREG_CTRL,
                ]);
            }
            R_AX_H2CREG_CTRL_V1 if self.is_newer() && value & 0xFF != 0 => {
                self.answer([
                    R_AX_H2CREG_CTRL_V1,
                    R_AX_H2CREG_DATA0_V1,
                    R_AX_C2HREG_DATA0_V1,
                    R_AX_C2HREG_CTRL_V1,
                ]);
            }
            _ => {}
        }
    }

    fn obey_side(&mut self, value: u32) {
        let [place, new, mask, how] = value.to_le_bytes();
        let place = usize::from(place);
        let mut answer = value;
        if how & 1 != 0 {
            answer = value & !0xFF00 | u32::from(self.side[place]) << 8;
        } else {
            self.side[place] = self.side[place] & !mask | new & mask;
            if place == XTAL_SI_CTRL as usize && new & mask == 0 {
                self.read_near();
            }
        }
        self.set(R_AX_WLAN_XTAL_SI_CTRL, answer & !B_AX_WL_XTAL_SI_CMD_POLL);
    }

    /// The memory that is near the radio, a byte each time.
    fn read_near(&mut self) {
        let side = |at: u32| usize::from(self.side[at as usize]);
        let high = side(XTAL_SI_CTRL) & XTAL_SI_HIGH_ADDR_MASK as usize;
        let place = side(XTAL_SI_LOW_ADDR) | high << 8;
        self.side[XTAL_SI_READ_VAL as usize] = self.near.get(place).copied().unwrap_or(0xFF);
        self.side[XTAL_SI_CTRL as usize] |= XTAL_SI_RDY as u8;
    }

    fn obey_signal(&mut self, at: u32) {
        let value = self.signal_register(at);
        match at {
            R_SWSI_DATA_V1 => {
                let mask = match value >> 31 {
                    0 => 0xF_FFFF,
                    _ => self.signal_register(R_SWSI_BIT_MASK_V1) & 0xF_FFFF,
                };
                let place = value >> 20 & 0xFF;
                let radio = &mut self.radios[(value >> 28 & 7) as usize];
                let old = radio.get(&place).copied().unwrap_or(0);
                let new = old & !mask | value & mask;
                radio.insert(place, new);
                self.obey_radio((value >> 28 & 7) as usize, place, new);
            }
            R_SWSI_READ_ADDR_V1 => {
                let radio = &self.radios[(value >> 8 & 7) as usize];
                let own = radio.get(&(value & 0xFF)).copied().unwrap_or(0);
                self.set_signal(R_SWSI_V1, own | B_SWSI_R_DATA_DONE_V1);
            }
            // The calibrations, each one with its start and what says that it has ended.
            R_ADDCK0 if value & B_ADDCK0 != 0 => self.finish(R_ADDCKR0, 1),
            R_ADDCK1 if value & B_ADDCK1 != 0 => self.finish(R_ADDCKR1, 1),
            R_DRCK_V1 if value & B_DRCK_V1_KICK != 0 => self.finish(R_DRCK_RS, B_DRCK_RS_DONE),
            R_NCTL_CFG => {
                self.shots.push(value);
                self.set_signal(0xBFF8, 0x55);
                self.finish(0x80FC, 0x8000);
            }
            _ => {}
        }
        // These end soon after they start.
        if self.model == Model::Rtl8852a {
            for start in [0x5E00, 0x7E00] {
                for (at, bits) in [
                    (0x28, 0x8000),
                    (0x78, 0x8000),
                    (0x48, 0x2_0000),
                    (0x98, 0x2_0000),
                ] {
                    self.finish(start + at, bits);
                }
            }
            for at in [0x1E00, 0x3E00] {
                self.finish(at, 1);
            }
            return;
        }
        for (at, bits) in [
            (R_DRCK_RES, B_DRCK_POL),
            (R_DACK_S0P0, B_DACK_S0P0_OK),
            (R_DACK_S0P1, B_DACK_S0P1_OK),
            (R_DACK_S0P2, B_DACK_S0P2_OK),
            (R_DACK_S0P3, B_DACK_S0P3_OK),
            (R_DACK_S1P0, B_DACK_S1P0_OK),
            (R_DACK_S1P1, B_DACK_S1P1_OK),
            (R_DACK10S, B_DACK_S1P2_OK),
            (R_DACK11S, B_DACK_S1P3_OK),
        ] {
            self.finish(at, bits);
        }
    }

    fn finish(&mut self, at: u32, bits: u32) {
        let old = self.signal_register(at);
        self.set_signal(at, old | bits);
    }

    fn obey_radio(&mut self, radio: usize, at: u32, value: u32) {
        match at {
            RR_RCKC => {
                self.radios[radio].insert(RR_RCKS, 1 << 3);
            }
            RR_DCK => {
                self.radios[radio].insert(at, value | 1 << 8);
            }
            RR_CFGCH if radio == 0 => {
                assert!(!self.speakers().1, "Bluetooth is using the antennas");
                let channel = value as u8;
                if self.channels.last() != Some(&channel) {
                    self.channels.push(channel);
                }
            }
            _ => {}
        }
    }

    /// What is said to it through the registers.
    fn answer(&mut self, [start, asked, answers, end]: [u32; 4]) {
        self.put(start, 0xFF, 0);
        if self.is_mute {
            return;
        }
        assert!(self.works(), "nobody can answer");
        let more = self.register(asked + 4);
        let asked = self.register(asked);
        let answer = match asked & 0x7F {
            RTW89_FWCMD_H2CREG_FUNC_GET_FEATURE => {
                let each = antennas(self.model) as u32;
                let kind = RTW89_FWCMD_C2HREG_FUNC_PHY_CAP;
                [kind | each << 16, each, 0, each << 8 | each << 16]
            }
            RTW89_FWCMD_H2CREG_FUNC_SCH_TX_EN => {
                let open = asked >> 16;
                let which = more & 0xFFFF;
                self.put(R_AX_CTN_TXEN, which, 0);
                let old = self.register(R_AX_CTN_TXEN);
                self.set(R_AX_CTN_TXEN, old & !which | open & which);
                [RTW89_FWCMD_C2HREG_FUNC_TX_PAUSE_RPT, 0, 0, 0]
            }
            other => panic!("it does not know that: {other}"),
        };
        for (at, word) in (answers..).step_by(4).zip(answer) {
            self.set(at, word);
        }
        self.put(end, 0xFF, 1);
    }

    /// Something that comes through the ring of the orders.
    fn take_order(&mut self, before: &[u8], data: &[u8]) {
        const IS_CODE: u32 = 1 << 20;
        let first = word(before, 0);
        let is_code = if self.is_newer() {
            assert_eq!(first as usize & 0x3FFF, data.len());
            match first >> 24 {
                14 => true,
                13 => false,
                other => panic!("{other}"),
            }
        } else {
            assert_eq!(first >> 16 & 0xF, 12);
            assert_eq!(word(before, 8) as usize & 0x3FFF, data.len());
            first & IS_CODE != 0
        };
        if is_code {
            assert_eq!(self.load, Load::Pieces);
            assert!(data.len() <= self.piece());
            self.loaded.extend(data);
            self.finish_load();
            return;
        }
        let about = word(data, 0);
        let size = word(data, 4) as usize & 0x3FFF;
        assert_eq!(size, data.len());
        let order = Order {
            part: about & 3,
            class: about >> 2 & 0x3F,
            order: about >> 8 & 0xFF,
            content: data[8..].to_vec(),
        };
        if order.is(1, 3, 0) {
            assert_eq!(self.load, Load::Header);
            self.header = order.content;
            if !self.is_seven() {
                assert_eq!(self.piece(), file::piece(self.model));
            }
            self.load = Load::Pieces;
            if self.is_seven() {
                return self.take_header_seven();
            }
            let how = self.register(R_AX_WCPU_FW_CTRL);
            self.set(R_AX_WCPU_FW_CTRL, how | B_AX_FWDL_PATH_RDY);
            return;
        }
        assert!(self.works());
        assert_eq!(about >> 24, self.told & 0xFF, "its number");
        self.told += 1;
        if self.is_seven() {
            self.take_order_seven(&order);
        }
        self.orders.push(order);
    }

    /// How much of its program comes at once, as the header says.
    fn piece(&self) -> usize {
        word(&self.header, 28) as usize & 0xFFFF
    }

    fn finish_load(&mut self) {
        let count = usize::from(self.header[25]);
        let first = if self.is_seven() { 48 } else { 32 };
        let mut size = 0;
        for section in 0..count {
            let about = word(&self.header, first + section * 16 + 4);
            size += (about & 0xFF_FFFF) as usize + if about & 1 << 28 != 0 { 8 } else { 0 };
        }
        assert!(self.loaded.len() <= size);
        if self.loaded.len() < size {
            return;
        }
        let is_right = self
            .wanted
            .as_ref()
            .is_none_or(|all| all.concat() == self.loaded);
        if self.is_seven() {
            return self.finish_seven(is_right);
        }
        let state = if is_right {
            7
        } else {
            RTW89_FWDL_CHECKSUM_FAIL
        };
        self.put(R_AX_WCPU_FW_CTRL, B_AX_WCPU_FWDL_STS_MASK, state);
        if is_right {
            self.load = Load::Works;
            self.starts += 1;
            self.told = 0;
            self.orders.clear();
        }
    }

    /// The last thing that it has been told of a kind.
    pub fn last(&self, part: u32, class: u32, order: u32) -> Option<&Order> {
        self.orders.iter().rfind(|one| one.is(part, class, order))
    }

    /// Whether it can use the antennas, and whether the Bluetooth of the same chip can.
    pub fn speakers(&self) -> (bool, bool) {
        let (turns, ours, theirs) = match self.model {
            Model::Rtl8922a => return (true, false),
            Model::Rtl8852c => (self.register(0xDA48), 1 << 3, 1 << 5),
            _ => {
                let turns = self.turns.get(&0x38).copied().unwrap_or(0);
                (turns, 1 << 13, 1 << 15)
            }
        };
        (turns & ours != 0, turns & theirs != 0)
    }

    /// A frame arrives, and after it what is said of how it arrived.
    /// False if it does not let it in.
    pub fn hear(&mut self, flags: u32, speed: u32, dbm: i8, frame: &[u8]) -> bool {
        if !self.speakers().0 || !self.lets_in(frame) {
            return false;
        }
        self.turn = (self.turn + 1) % 8;
        let turn = self.turn;
        self.give(turn, flags, speed, frame);
        self.measure(turn, dbm);
        true
    }

    /// Those for others do not come in, and beacons only come in from its network, unless it has been
    /// told that it wants those of all.
    fn lets_in(&self, frame: &[u8]) -> bool {
        let filter = self.register(match self.is_seven() {
            true => R_BE_RX_FLTR_OPT,
            false => R_AX_RX_FLTR_OPT,
        });
        // How long a frame can be.
        const PARTS: u32 = 512;
        let most = (filter >> 16 & 0x3F) * PARTS;
        assert!(most >= 8192, "the longest one is {most}");
        let Some(home) = self.last(1, 6, 0) else {
            return false;
        };
        let (own, network) = (&home.content[16..22], &home.content[22..28]);
        let is_beacon = frame.first() == Some(&0x80);
        if is_beacon && filter & B_AX_A_BCN_CHK_EN != 0 {
            return frame[16..22] == *network;
        }
        frame.len() < 10 || frame[4] & 1 != 0 || frame[4..10] == *own
    }

    pub fn give(&mut self, turn: u32, flags: u32, speed: u32, frame: &[u8]) {
        if self.is_seven() {
            return self.give_seven(turn, flags, speed, frame);
        }
        const LONG: u32 = 1 << 31;
        const SUM: usize = 4;
        let is_for_us = frame.get(4..10).is_some_and(|to| to == OWN);
        let size = (frame.len() + SUM) as u32;
        let mut all = Vec::new();
        for word in [
            size | LONG,
            turn << 4 | speed << 16,
            0,
            flags | u32::from(is_for_us),
            0,
            0,
            0,
            0,
        ] {
            all.extend(word.to_le_bytes());
        }
        all.extend(frame);
        all.extend([0xCC; SUM]);
        self.out.push_back(all);
    }

    pub fn measure(&mut self, turn: u32, dbm: i8) {
        if self.is_seven() {
            return self.measure_seven(turn, dbm);
        }
        const HAS_USERS: u32 = 1 << 23;
        let signal = ((i32::from(dbm) + 110) * 2) as u32;
        // One user with its hole, a header, and what is measured with those of 802.11a.
        let body = [
            1,
            0,
            0x11,
            0,
            signal << 24 | 5 << 8 | 1 << 7 | 12,
            signal << 8 | signal,
            1,
            0x30 << 20 | 0x30 << 8,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let mut all = Vec::new();
        for word in [
            (body.len() as u32 * 4) | 1 << 24 | HAS_USERS,
            turn << 4,
            0,
            0,
        ] {
            all.extend(word.to_le_bytes());
        }
        all.extend(body.iter().flat_map(|word: &u32| word.to_le_bytes()));
        self.out.push_back(all);
    }
}

/// What is written in it: its address, its board, its powers and its crystal.
pub fn whole_fuse() -> Vec<u8> {
    let mut map = vec![0xFF; 0x800];
    map[0x400..0x406].copy_from_slice(&OWN);
    map[0x210..0x22C].fill(4);
    map[0x23A..0x256].fill(0xFC);
    map[0x2B9] = 0x40;
    map[0x2CA] = 1;
    map[0x2D0..0x2D2].copy_from_slice(&[0x20, 0x21]);
    map
}

pub type Shared = Rc<RefCell<Fake>>;

/// The ways of reaching it.
pub trait Reach: Link<Error: std::fmt::Debug + PartialEq> + Sized {
    fn to(fake: Shared) -> Self;
}

pub fn off<L: Reach>(model: Model) -> (Chip<L>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(model)));
    (Chip::new(L::to(fake.clone()), model, SPARE), fake)
}

pub fn started<L: Reach>(model: Model) -> (Chip<L>, Shared) {
    let (mut chip, fake) = off::<L>(model);
    let result = chip.start(&file::whole(model));
    if result.is_err() {
        fake.borrow().say_trail();
    }
    assert_eq!(result, Ok(()), "{:?}", chip.step());
    (chip, fake)
}
