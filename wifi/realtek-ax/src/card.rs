//! What the parts made from the guide work with: the registers of the chip, in its four kinds, and
//! what is remembered of it.
//!
//! Those parts keep the names of the guide for what they remember, and speak of time in microseconds.

use crate::fuse::Lock;
use crate::link::{Link, Way};
use crate::names::*;
use crate::parts::*;
use crate::power::Powers;
use crate::start::Turns;
use crate::{Failure, Model, mac, mac_be};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ops::{Deref, DerefMut};
use core::slice;

/// What comes out of anything that speaks with the chip.
pub(crate) type Done<L, T = ()> = Result<T, Failure<<L as Link>::Error>>;

/// What the guide returns when something does not happen in time.
const TOO_LATE: i32 = -110;
/// Or when what it is asked for makes no sense.
const NONSENSE: i32 = -22;

/// The registers of the part that speaks by radio are after the others.
const BB: u32 = 0x1_0000;
/// And in those of wifi 7, where there is also a small computer after them.
const BB_SEVEN: u32 = 0x2_0000;
const BB_COMPUTER: u32 = 0x3_0000;
/// In those, where the registers of the second half are, seen from those of the first.
const SECOND_BAND: u32 = 0x4000;
const SECOND_BB: u32 = 0x1000;
/// Where the radios of one of wifi 7 are asked for their registers: the first one.
const R_RADIO_ORDER: u32 = 0x2ADC;
const R_RADIO_DATA: u32 = 0x2AE0;
const R_RADIO_ANSWER: u32 = 0x2C24;
/// How many bits those of the radios have.
const RADIO: u32 = 0xF_FFFF;

/// Something long, that is never in the stack, not even while it is made: there is little of it.
pub(crate) struct Big<T>(Box<[T]>);

impl<T: Copy> Big<T> {
    pub fn new(start: &'static T) -> Self {
        Self(Box::from(slice::from_ref(start)))
    }
}

impl<T> Deref for Big<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0[0]
    }
}

impl<T> DerefMut for Big<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0[0]
    }
}

/// The card, and how to leave everything that it remembers as at the beginning.
macro_rules! card {
    ($($(#[$about:meta])* $name:ident: $kind:ty = $start:expr,)*) => {
        pub(crate) struct Card<L> {
            pub wire: L,
            pub model: Model,
            pub chip: &'static ChipInfo,
            $($(#[$about])* pub $name: $kind,)*
        }

        impl<L: Link> Card<L> {
            pub fn new(wire: L, model: Model) -> Self {
                Self { wire, model, chip: model.chip(), $($name: $start,)* }
            }

            pub fn forget(&mut self) {
                $(self.$name = $start;)*
            }
        }
    };
}

card! {
    // What the guide remembers, with its names.
    antdiv: AntdivInfo = AntdivInfo::NONE,
    bb: Big<BbCtx> = Big::new(&BbCtx::NONE),
    bb_gain: Big<Gains> = Big::new(&Gains::NONE),
    btc: Btc = Btc::NONE,
    cfo_tracking: Big<CfoTrackingInfo> = Big::new(&CfoTrackingInfo::NONE),
    dack: Big<DackInfo> = Big::new(&DackInfo::NONE),
    dpk: Big<DpkInfo> = Big::new(&DpkInfo::NONE),
    efuse: Efuse = Efuse::NONE,
    efuse_gain: PhyEfuseGain = PhyEfuseGain::NONE,
    fem: FemInfo = FemInfo::NONE,
    hal: Hal = Hal::NONE,
    hci: HciInfo = HciInfo::NONE,
    iqk: Big<IqkInfo> = Big::new(&IqkInfo::NONE),
    is_tssi_mode: [bool; 4] = [false; 4],
    link: VifLink = VifLink::NONE,
    mac: Big<MacInfo> = Big::new(&MacInfo::NONE),
    network: Ieee80211BssConf = Ieee80211BssConf::NONE,
    phystat: PhyStat = PhyStat::NONE,
    lck: LckInfo = LckInfo::NONE,
    rx_dck: RxDckInfo = RxDckInfo::NONE,
    /// Whether it goes from one channel to another to see what there is.
    scanning: bool = false,
    pwr_trim: PowerTrimInfo = PowerTrimInfo::NONE,
    stats: TrafficStats = TrafficStats::NONE,
    /// In those of wifi 7, how their two halves share the antennas.
    mlo_dbcc_mode: u32 = MLO_1_PLUS_1_1RF,
    total_sta_assoc: u8 = 0,
    tssi: Big<TssiInfo> = Big::new(&TssiInfo::NONE),
    ul_tb_info: PhyUlTbInfo = PhyUlTbInfo::NONE,

    /// How the power changes with the heat.
    swing: Big<FwTxpwrTrackCfg> = Big::new(&FwTxpwrTrackCfg::NONE),
    /// How hot each radio is, on average.
    warmth: [u8; 4] = [0; 4],
    channel: Chan = Chan::NONE,
    powers: Big<Powers> = Big::new(&Powers::NONE),
    has_one_antenna: bool = false,
    /// It has power, or it may have it.
    is_on: bool = false,
    /// Which parts of one of wifi 7 work: the one in common, and each of its halves.
    has_dmac: bool = false,
    /// Who can use the antennas.
    turns: Turns = Turns::Ours,
    has_band: [bool; 2] = [false; 2],
    feeds_band: [bool; 2] = [false; 2],
    /// Its program works.
    is_awake: bool = false,
    is_gone: bool = false,
    /// Its address, if it has one written.
    own: Option<[u8; 6]> = None,
    /// The signature that its program has to have.
    lock: Option<Lock> = None,
    /// The number of the next order.
    sequence: u8 = 0,
    /// How many messages have gone and come through the registers.
    said: u8 = 0,
    heard: u8 = 0,
    /// The version of its program: its last two numbers say which orders it knows.
    version: u32 = 0,
    /// What has arrived while something else was being waited for.
    arrived: VecDeque<Vec<u8>> = VecDeque::new(),
}

/// What the guide says that has not worked.
pub(crate) fn sure<E>(result: i32) -> Result<(), Failure<E>> {
    match result {
        0 => Ok(()),
        NONSENSE => Err(Failure::Nonsense),
        _ => Err(Failure::Silent),
    }
}

fn shift(mask: u32) -> u32 {
    mask.trailing_zeros() & 31
}

impl<L: Link> Card<L> {
    // The usual registers.

    pub fn read(&mut self, at: u32) -> Done<L, u32> {
        self.wire.read(at)
    }

    pub fn write(&mut self, at: u32, value: u32) -> Done<L> {
        self.wire.write(at, value)
    }

    pub fn set(&mut self, at: u32, mask: u32, value: u32) -> Done<L> {
        let old = self.read(at)?;
        self.write(at, old & !mask | value << shift(mask) & mask)
    }

    pub fn get(&mut self, at: u32, mask: u32) -> Done<L, u32> {
        Ok((self.read(at)? & mask) >> shift(mask))
    }

    pub fn on(&mut self, at: u32, bits: u32) -> Done<L> {
        let old = self.read(at)?;
        self.write(at, old | bits)
    }

    pub fn off(&mut self, at: u32, bits: u32) -> Done<L> {
        let old = self.read(at)?;
        self.write(at, old & !bits)
    }

    pub fn read16(&mut self, at: u32) -> Done<L, u16> {
        self.wire.read_half(at)
    }

    pub fn write16(&mut self, at: u32, value: u16) -> Done<L> {
        self.wire.write_half(at, value)
    }

    pub fn set16(&mut self, at: u32, mask: u32, value: u16) -> Done<L> {
        let old = u32::from(self.read16(at)?);
        let new = old & !mask | u32::from(value) << shift(mask) & mask;
        self.write16(at, new as u16)
    }

    pub fn on16(&mut self, at: u32, bits: u16) -> Done<L> {
        let old = self.read16(at)?;
        self.write16(at, old | bits)
    }

    pub fn off16(&mut self, at: u32, bits: u16) -> Done<L> {
        let old = self.read16(at)?;
        self.write16(at, old & !bits)
    }

    pub fn read8(&mut self, at: u32) -> Done<L, u8> {
        self.wire.read_byte(at)
    }

    pub fn write8(&mut self, at: u32, value: u8) -> Done<L> {
        self.wire.write_byte(at, value)
    }

    pub fn set8(&mut self, at: u32, mask: u32, value: u8) -> Done<L> {
        let old = u32::from(self.read8(at)?);
        let new = old & !mask | u32::from(value) << shift(mask) & mask;
        self.write8(at, new as u8)
    }

    pub fn on8(&mut self, at: u32, bits: u8) -> Done<L> {
        let old = self.read8(at)?;
        self.write8(at, old | bits)
    }

    pub fn off8(&mut self, at: u32, bits: u8) -> Done<L> {
        let old = self.read8(at)?;
        self.write8(at, old & !bits)
    }

    /// The same register, for the other half of one of wifi 7.
    pub fn by_band(&self, at: u32, band: u8) -> u32 {
        if band == 0 { at } else { at + SECOND_BAND }
    }

    // Those of the part that speaks by radio.

    fn bb(&self, at: u32) -> u32 {
        let start = if self.chip.is_seven() { BB_SEVEN } else { BB };
        start.wrapping_add(at)
    }

    pub fn bb_read(&mut self, at: u32) -> Done<L, u32> {
        self.read(self.bb(at))
    }

    pub fn bb_write(&mut self, at: u32, value: u32) -> Done<L> {
        self.write(self.bb(at), value)
    }

    pub fn bb_set(&mut self, at: u32, mask: u32, value: u32) -> Done<L> {
        self.set(self.bb(at), mask, value)
    }

    pub fn bb_get(&mut self, at: u32, mask: u32) -> Done<L, u32> {
        self.get(self.bb(at), mask)
    }

    pub fn bb_on(&mut self, at: u32, bits: u32) -> Done<L> {
        self.on(self.bb(at), bits)
    }

    pub fn bb_off(&mut self, at: u32, bits: u32) -> Done<L> {
        self.off(self.bb(at), bits)
    }

    // The same ones, for either half of one of wifi 7.

    pub fn bb_set_at(&mut self, at: u32, mask: u32, value: u32, half: u8) -> Done<L> {
        self.bb_set(of_half(at, half), mask, value)
    }

    pub fn bb_get_at(&mut self, at: u32, mask: u32, half: u8) -> Done<L, u32> {
        self.bb_get(of_half(at, half), mask)
    }

    pub fn bb_on_at(&mut self, at: u32, bits: u32, half: u8) -> Done<L> {
        self.bb_on(of_half(at, half), bits)
    }

    pub fn bb_off_at(&mut self, at: u32, bits: u32, half: u8) -> Done<L> {
        self.bb_off(of_half(at, half), bits)
    }

    /// What the small computer of that part finds when it starts.
    pub fn bbmcu_list(&mut self, list: &[Reg2Def], half: u8) -> Done<L> {
        const ITS_OWN: u32 = 0x1_0000;
        const SECOND: u32 = 0x2_0000;
        for one in list {
            let is_second = half != 0 && one.addr < ITS_OWN;
            let more = if is_second { SECOND } else { 0 };
            self.write(BB_COMPUTER + more + one.addr, one.data)?;
        }
        Ok(())
    }

    pub fn bb_list(&mut self, list: &[Reg3Def]) -> Done<L> {
        for one in list {
            self.bb_set(one.addr, one.mask, one.data)?;
        }
        Ok(())
    }

    /// Does what one of the lists of the calibrations says.
    pub fn follow(&mut self, list: &[Reg5Def]) -> Done<L> {
        for one in list {
            match u32::from(one.flag) {
                RTW89_RFK_F_WRF => {
                    self.rf_set(one.path, one.addr, one.mask, one.data)?;
                }
                RTW89_RFK_F_WM => self.bb_set(one.addr, one.mask, one.data)?,
                RTW89_RFK_F_WS => self.bb_on(one.addr, one.mask)?,
                RTW89_RFK_F_WC => self.bb_off(one.addr, one.mask)?,
                _ => self.wait(one.data)?,
            }
        }
        Ok(())
    }

    // Those of the radios: some of them are also seen from outside, and the others are asked for.

    fn is_ready(&mut self) -> Done<L, bool> {
        const BUSY: u32 = B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1;
        let late = self.poll(1, 30, |card| Ok(card.bb_read(R_SWSI_V1)? & BUSY == 0))?;
        Ok(late == 0)
    }

    /// Of one that does not answer it reads what the guide does.
    pub fn rf_get(&mut self, path: u8, at: u32, mask: u32) -> Done<L, u32> {
        const NOTHING: u32 = !0;
        let mask = mask & RADIO;
        let Some(start) = self.radio(path) else {
            return Ok(NOTHING);
        };
        if !self.chip.has_side_radio() {
            return self.bb_get(start + ((at & 0xFF) << 2), mask);
        }
        if at & RTW89_RF_ADDR_ADSEL_MASK != 0 {
            return self.bb_get(start + ((at & 0xFF) << 2), mask);
        }
        if self.chip.is_seven() {
            let value = self.ask_radio(path, at)?;
            return Ok(value.map_or(NOTHING, |value| (value & mask) >> shift(mask)));
        }
        if !self.is_ready()? {
            return Ok(NOTHING);
        }
        let place = u32::from(path) << 8 | at & 0xFF;
        self.bb_set(R_SWSI_READ_ADDR_V1, B_SWSI_READ_ADDR_V1, place)?;
        self.wait(2)?;
        let is_done = |card: &mut Self| Ok(card.bb_get(R_SWSI_V1, B_SWSI_R_DATA_DONE_V1)? != 0);
        if self.poll(1, 30, is_done)? != 0 {
            return Ok(NOTHING);
        }
        self.bb_get(R_SWSI_V1, mask)
    }

    pub fn rf_set(&mut self, path: u8, at: u32, mask: u32, value: u32) -> Done<L, bool> {
        let mask = mask & RADIO;
        let Some(start) = self.radio(path) else {
            return Ok(false);
        };
        if at & RTW89_RF_ADDR_ADSEL_MASK != 0 || !self.chip.has_side_radio() {
            self.bb_set(start + ((at & 0xFF) << 2), mask, value)?;
            self.wait(1)?;
            return Ok(true);
        }
        if self.chip.is_seven() {
            return self.tell_radio(path, at, mask, value);
        }
        if !self.is_ready()? {
            return Ok(false);
        }
        let mut value = value & RADIO;
        let mut order = u32::from(path) << 28 | (at & 0xFF) << 20;
        if mask != RADIO {
            self.bb_set(R_SWSI_BIT_MASK_V1, RADIO, mask)?;
            value = value << shift(mask) & RADIO;
            order |= B_SWSI_DATA_BIT_MASK_EN_V1;
        }
        self.bb_set(R_SWSI_DATA_V1, !0, order | value)?;
        Ok(true)
    }

    /// Those of wifi 7 have another way of asking.
    fn ask_radio(&mut self, path: u8, at: u32) -> Done<L, Option<u32>> {
        const PATIENCE: u32 = 3800;
        let more = u32::from(path) << 8;
        let (order, answer) = (R_RADIO_ORDER + more, R_RADIO_ANSWER + more);
        self.bb_set(order, B_HWSI_ADD_CTL_MASK, 1)?;
        let is_free = |card: &mut Self| Ok(card.bb_get(answer, B_HWSI_VAL_BUSY)? == 0);
        if self.poll(1, PATIENCE, is_free)? != 0 {
            return Ok(None);
        }
        self.bb_set(order, B_HWSI_ADD_MASK, at & 0xFF)?;
        self.bb_set(order, B_HWSI_ADD_RD, 1)?;
        self.wait(2)?;
        let is_done = |card: &mut Self| Ok(card.bb_get(answer, B_HWSI_VAL_RDONE)? != 0);
        let late = self.poll(1, PATIENCE, is_done)?;
        let value = if late == 0 {
            Some(self.bb_get(answer, RADIO)?)
        } else {
            None
        };
        self.bb_set(order, B_HWSI_ADD_POLL_MASK, 0)?;
        Ok(value)
    }

    fn tell_radio(&mut self, path: u8, at: u32, mask: u32, value: u32) -> Done<L, bool> {
        const PATIENCE: u32 = 3800;
        let more = u32::from(path) << 8;
        let value = if mask == RADIO {
            value & RADIO
        } else {
            // The guide goes on with what it reads, even if nothing has answered.
            let old = self.ask_radio(path, at)?.unwrap_or(!0);
            (old & !mask | value << shift(mask) & mask) & RADIO
        };
        let answer = R_RADIO_ANSWER + more;
        let is_free = |card: &mut Self| Ok(card.bb_get(answer, B_HWSI_VAL_BUSY)? == 0);
        if self.poll(1, PATIENCE, is_free)? != 0 {
            return Ok(false);
        }
        self.bb_write(R_RADIO_DATA + more, value << 8 | at & 0xFF)?;
        Ok(true)
    }

    fn radio(&self, path: u8) -> Option<u32> {
        let has_it = path < self.chip.rf_path_num;
        let start = self.chip.rf_base_addr.get(usize::from(path)).copied();
        start.filter(|_| has_it)
    }

    // Those of the crystal and what is around it, which are asked for with a register.

    fn side(&mut self, order: u32) -> Done<L, Option<u32>> {
        self.write(R_AX_WLAN_XTAL_SI_CTRL, order | B_AX_WL_XTAL_SI_CMD_POLL)?;
        let mut answer = 0;
        let late = self.poll(50, 50_000, |card| {
            answer = card.read(R_AX_WLAN_XTAL_SI_CTRL)?;
            Ok(answer & B_AX_WL_XTAL_SI_CMD_POLL == 0)
        })?;
        Ok((late == 0).then_some(answer))
    }

    pub fn side_set(&mut self, at: u8, value: u8, mask: u8) -> Done<L, i32> {
        let order = u32::from_le_bytes([at, value, mask, 0]);
        Ok(self.side(order)?.map_or(TOO_LATE, |_| 0))
    }

    pub fn side_get(&mut self, at: u8, value: &mut u8) -> Done<L, i32> {
        const READS: u32 = 1 << 24;
        let Some(answer) = self.side(READS | u32::from(at))? else {
            return Ok(TOO_LATE);
        };
        *value = (answer >> 8) as u8;
        Ok(0)
    }

    // The time.

    pub fn wait(&mut self, microseconds: u32) -> Done<L> {
        self.wire.pause(microseconds)
    }

    /// Asks until it is so. The question is asked once more after the time has run out.
    pub fn poll(
        &mut self,
        every: u32,
        most: u32,
        mut question: impl FnMut(&mut Self) -> Done<L, bool>,
    ) -> Done<L, i32> {
        // What is not ready soon can be asked less often: each question also takes its time.
        const SOON: u32 = 20_000;
        const LATER: u32 = 1000;
        // By USB each question takes at least this.
        const BY_USB: u32 = 100;
        let every = every.max(if L::WAY == Way::Usb { BY_USB } else { 1 });
        let mut waited = 0;
        while waited < most {
            if question(self)? {
                return Ok(0);
            }
            let pause = if waited < SOON {
                every
            } else {
                every.max(LATER)
            };
            self.wait(pause)?;
            waited += pause;
        }
        Ok(if question(self)? { 0 } else { TOO_LATE })
    }

    // What the program of the chip does for them.

    /// Says something through the registers and waits for its answer, which has to be of that kind.
    pub fn ask(&mut self, kind: u32, words: [u32; 4], answer: u32) -> Done<L, Option<[u32; 4]>> {
        const PATIENCE: u32 = 1_000_000;
        const GOES: u8 = 1;
        let chip = self.chip;
        let is_free = |card: &mut Self| Ok(card.read8(chip.h2c_ctrl_reg)? == 0);
        if self.poll(1000, 5000, is_free)? != 0 {
            return Ok(None);
        }
        for (&at, (number, word)) in chip.h2c_regs.iter().zip(words.into_iter().enumerate()) {
            self.write(at, if number == 0 { word | kind } else { word })?;
        }
        self.said = self.said.wrapping_add(1);
        let count = chip.h2c_counter_reg;
        self.set8(count.addr, count.mask, self.said)?;
        self.write8(chip.h2c_ctrl_reg, GOES)?;

        let has_answer = |card: &mut Self| Ok(card.read8(chip.c2h_ctrl_reg)? != 0);
        if self.poll(1, PATIENCE, has_answer)? != 0 {
            return Ok(None);
        }
        let mut said = [0; 4];
        for (&at, word) in chip.c2h_regs.iter().zip(&mut said) {
            *word = self.read(at)?;
        }
        self.write8(chip.c2h_ctrl_reg, 0)?;
        self.heard = self.heard.wrapping_add(1);
        let count = chip.c2h_counter_reg;
        self.set8(count.addr, count.mask, self.heard)?;
        Ok((said[0] & 0x7F == answer).then_some(said))
    }

    /// Which of the queues can send.
    pub fn ask_sending(&mut self, band: u8, open: u16, which: u16) -> Done<L, i32> {
        const LENGTH: u32 = 2 << 8;
        let words = [
            LENGTH | u32::from(open) << 16,
            u32::from(band) << 16 | u32::from(which),
            0,
            0,
        ];
        let answer = self.ask(
            RTW89_FWCMD_H2CREG_FUNC_SCH_TX_EN,
            words,
            RTW89_FWCMD_C2HREG_FUNC_TX_PAUSE_RPT,
        )?;
        Ok(answer.map_or(NONSENSE, |_| 0))
    }

    /// Nothing is sent until it is said again. Leaves what there was.
    pub fn hold_sending(&mut self, band: u8, before: &mut u32, which: u32) -> Done<L> {
        if self.chip.is_seven() {
            mac_be::mac_stop_sch_tx_v2(self, band, before, which)?;
        } else if self.chip.chip_id == RTL8852C {
            mac::mac_stop_sch_tx_v1(self, band, before, which)?;
        } else {
            mac::mac_stop_sch_tx(self, band, before, which)?;
        }
        Ok(())
    }

    pub fn go_on_sending(&mut self, band: u8, before: u32) -> Done<L> {
        if self.chip.is_seven() {
            mac_be::mac_resume_sch_tx_v2(self, band, before)?;
        } else if self.chip.chip_id == RTL8852C {
            mac::mac_resume_sch_tx_v1(self, band, before)?;
        } else {
            mac::mac_resume_sch_tx(self, band, before)?;
        }
        Ok(())
    }

    /// Whether its program has started.
    pub fn firmware_answers(&mut self, kind: u8) -> Done<L, i32> {
        const PATIENCE: u32 = 400_000;
        const WORKS: u32 = 7;
        let is_seven = self.chip.is_seven();
        let works = |card: &mut Self| {
            if is_seven {
                let state = mac_be::fwdl_get_status(card, kind.into())?;
                return Ok(u32::from(state) == WORKS);
            }
            let state = card.get(R_AX_WCPU_FW_CTRL, B_AX_WCPU_FWDL_STS_MASK)?;
            Ok(state == WORKS)
        };
        let late = self.poll(1, PATIENCE, works)?;
        self.is_awake |= late == 0 && u32::from(kind) == RTW89_FWDL_CHECK_FREERTOS_DONE;
        Ok(late)
    }

    /// How its memory is shared out in each moment.
    pub fn room_for(&mut self, moment: u32) -> DleMem {
        let ways = self.chip.qta_def.dle_mem;
        let way = ways.get(self.hci.dle_type as usize).copied();
        let one = way.and_then(|way| way.get(moment as usize));
        let one = one.copied().unwrap_or(DleMem::NONE);
        // The last one that is asked for counts afterwards: for example, for the longest frame.
        self.mac.dle_info = DleInfo {
            rsvd_qt: one.rsvd_qt,
            dle_input: one.dle_input,
            qta_mode: moment,
            ple_pg_size: one.ple_size.pge_size,
            ple_free_pg: one.ple_size.lnk_pge_num,
            c0_rx_qta: one.ple_min_qt.cma0_dma,
            c1_rx_qta: one.ple_min_qt.cma1_dma,
        };
        one
    }
}

impl ChipInfo {
    /// Whether some of the registers of its radios have to be asked for.
    pub fn has_side_radio(&self) -> bool {
        self.chip_id != RTL8852A
    }

    /// Whether it is one of wifi 7, which has two halves and other registers.
    pub fn is_seven(&self) -> bool {
        self.chip_id == RTL8922A
    }

    pub fn halves(&self) -> u32 {
        if self.is_seven() { 2 } else { 1 }
    }
}

/// The register of the part that speaks by radio, in that half: only some of them are twice.
pub(crate) fn of_half(at: u32, half: u8) -> u32 {
    let is_twice = matches!(
        at >> 8,
        0x4..=0xF | 0x20..=0x2B | 0x40..=0x4F | 0x60..=0x6F | 0xE4..=0xE5 | 0xE8..=0xED
    );
    if half == 1 && is_twice {
        at + SECOND_BB
    } else {
        at
    }
}

/// Four small numbers in a row, as one.
pub(crate) fn four(numbers: &[i8], at: usize) -> u32 {
    let one = |more: usize| numbers.get(at + more).map_or(0, |&one| one as u8);
    u32::from_le_bytes([one(0), one(1), one(2), one(3)])
}
