//! What the boards of the older chips have written, and what is done with it. There are three ways of
//! writing it, each one with its things in other places.

use super::registers::*;
use super::spur::SPURS;
use crate::link::Link;
use crate::phy::PATIENCE;
use crate::radio::{Channel, Radio};
use crate::tables::old_boards::{MIDDLE, SMALL, WHOLE};
use crate::{Failure, Kind, Model, Result};
use alloc::vec::Vec;
use wifi::Mac;

/// Where each thing is. Those of a band count from the start of what there is of it, and there is one for
/// each antenna. The lists go with how many there are, those of 2.4 GHz first.
pub struct Layout {
    /// The first word, in the memory of the board.
    pub start: usize,
    pub size: usize,
    pub chains: usize,
    /// Where that of 2.4 GHz starts, and that of 5 GHz.
    pub bands: [usize; 2],
    pub switches: usize,
    pub common: usize,
    pub gain: usize,
    pub settling: usize,
    pub attenuation: usize,
    pub margin: usize,
    pub adc: usize,
    pub xpa_off: usize,
    pub receive_on: usize,
    pub xpa_on: usize,
    pub threshold: usize,
    pub pd_gains: usize,
    pub even_i: usize,
    pub even_q: usize,
    pub overlap: usize,
    pub data_start: usize,
    pub pa_on: usize,
    pub loss: usize,
    pub loss_margin: usize,
    pub loss2: usize,
    pub loss2_margin: usize,
    pub spurs: usize,
    /// What only this one has.
    pub own: usize,
    pub piers: [(usize, usize); 2],
    pub measures: [(usize, usize); 2],
    pub usual: [(usize, usize); 2],
    pub faster: [(usize, usize); 2],
    pub slow: (usize, usize),
    pub countries: (usize, usize),
    pub edges: (usize, usize),
}

/// In the part that is the same in all of them.
mod base {
    pub const LENGTH: usize = 0;
    pub const VERSION: usize = 4;
    pub const FLAGS: usize = 6;
    pub const HOW: usize = 7;
    pub const MAC: usize = 12;
    pub const HEARS: usize = 18;
    pub const SPEAKS: usize = 19;
    pub const SWITCH: usize = 20;
}

/// From this one on, the boards say what each antenna loses.
pub const SURE: u32 = 3;

pub struct Old {
    pub bytes: Vec<u8>,
    pub layout: &'static Layout,
    kind: Kind,
    /// Whether its numbers have the upper half first.
    is_big: bool,
}

impl Old {
    pub fn layout(kind: Kind) -> &'static Layout {
        match kind.model {
            Model::Ar9287 => &MIDDLE,
            _ if kind.has_whole_board() => &WHOLE,
            _ => &SMALL,
        }
    }

    /// `None` if it is not whole, or it is written in a way that is not known.
    fn new(bytes: Vec<u8>, kind: Kind) -> Option<Self> {
        const IS_BIG: u8 = 1 << 0;
        const VERSION: u32 = 0xE;
        const SUM: u16 = 0xFFFF;
        let layout = Self::layout(kind);
        if bytes.len() != layout.size {
            return None;
        }
        let own = Self {
            is_big: bytes[base::HOW] & IS_BIG != 0,
            bytes,
            layout,
            kind,
        };
        let size = (own.half(base::LENGTH) as usize).min(layout.size);
        let words = own.bytes[..size].as_chunks::<2>().0;
        let sum = words
            .iter()
            .fold(0, |sum, &word| sum ^ u16::from_le_bytes(word));
        let version = own.half(base::VERSION);
        let is_good = sum == SUM && version >> 12 == VERSION && own.minor() > 0;
        (is_good && own.is_usable()).then_some(own)
    }

    /// Whether what is written of its power makes sense.
    fn is_usable(&self) -> bool {
        let (two, five) = self.bands();
        [(two, false), (five, true)]
            .into_iter()
            .filter(|band| band.0)
            .all(|(_, is_five)| {
                let count = self.steps(is_five).len();
                let most = if self.kind.has_whole_board() { 4 } else { 2 };
                self.is_open() || (1..=most).contains(&count) && self.kind.model != Model::Ar9287
            })
    }

    pub fn byte(&self, at: usize) -> u8 {
        self.bytes[at]
    }

    fn signed(&self, at: usize) -> i32 {
        i32::from(self.bytes[at] as i8)
    }

    fn half(&self, at: usize) -> u32 {
        let own = [self.bytes[at], self.bytes[at + 1]];
        let value = if self.is_big {
            u16::from_be_bytes(own)
        } else {
            u16::from_le_bytes(own)
        };
        value.into()
    }

    fn word(&self, at: usize) -> u32 {
        let own = core::array::from_fn(|which| self.bytes[at + which]);
        if self.is_big {
            u32::from_be_bytes(own)
        } else {
            u32::from_le_bytes(own)
        }
    }

    pub fn has_radio_outside(&self) -> bool {
        self.kind.has_radio_outside()
    }

    /// They have been adding things.
    pub fn minor(&self) -> u32 {
        self.half(base::VERSION) & 0xFFF
    }

    pub fn band(&self, is_five: bool) -> usize {
        self.layout.bands[usize::from(is_five)]
    }

    pub fn of(&self, is_five: bool, own: usize) -> u32 {
        self.byte(self.band(is_five) + own).into()
    }

    pub fn mac(&self) -> Option<Mac> {
        let mac: Mac = core::array::from_fn(|at| self.bytes[base::MAC + at]);
        (mac[0] & 1 == 0 && mac != [0; 6]).then_some(mac)
    }

    pub fn chains(&self) -> (u8, u8) {
        (self.byte(base::HEARS), self.byte(base::SPEAKS))
    }

    pub fn bands(&self) -> (bool, bool) {
        let flags = self.byte(base::FLAGS);
        let has_five = self.kind.has_whole_board() && flags & 1 << 0 != 0;
        (flags & 1 << 1 != 0, has_five)
    }

    pub fn switch(&self) -> Option<(u32, bool)> {
        let how = self.half(base::SWITCH);
        (how & 1 != 0).then_some((how >> 2 & 7, how & 2 != 0))
    }

    /// The one of the antenna that adds the most.
    pub fn gain(&self, is_five: bool) -> i32 {
        let first = self.band(is_five) + self.layout.gain;
        let all = (0..self.layout.chains).map(|chain| self.signed(first + chain));
        all.max().unwrap_or(0)
    }

    pub fn sent_gain(&self) -> u8 {
        match self.kind.model {
            Model::Ar9280 if self.minor() >= 0x13 => self.byte(38),
            _ if !self.kind.has_small_board() => 0,
            _ => self.byte(31),
        }
    }

    pub fn heard_gain(&self) -> u8 {
        const USUAL: u8 = 2;
        if self.kind.model == Model::Ar9280 && self.minor() >= 0x11 {
            self.byte(34)
        } else {
            USUAL
        }
    }

    /// Whether it makes up for the heat by itself, instead of measuring what goes out.
    pub fn is_open(&self) -> bool {
        match self.kind.model {
            Model::Ar9287 => self.byte(31) != 0,
            Model::Ar9280 => self.minor() >= 0x13 && self.byte(36) != 0,
            _ => false,
        }
    }

    /// Where its power starts, in decibels. The AR9287 has it written too, but the maker does not look at it.
    pub fn first_power(&self) -> i32 {
        const USUAL: i32 = -5;
        match self.kind.model {
            Model::Ar9280 if self.minor() >= 0x15 => self.signed(41),
            _ if self.kind.has_radio_outside() => 0,
            _ => USUAL,
        }
    }

    /// How the power of the AR9287 changes with the heat.
    pub fn heat_slope(&self) -> i32 {
        if self.minor() >= 2 {
            self.signed(33)
        } else {
            0
        }
    }

    /// Whether what converts the signal of the AR9280 goes with more power in 5 GHz.
    pub fn is_loud_in_five(&self) -> bool {
        self.minor() >= 0x14 && self.byte(35) != 0
    }

    /// Whether 5 GHz has to go always by fractions.
    pub fn wants_fraction(&self) -> bool {
        self.kind.model == Model::Ar9280 && self.minor() >= 0x16 && self.byte(42) != 0
    }

    /// Whether the clock of the AR9280 comes from another place when it goes by the old PCI.
    pub fn has_other_clock(&self) -> bool {
        const KNOWN: u32 = 0x0A;
        let version = self.half(base::VERSION) & 0xFF;
        self.kind.model == Model::Ar9280 && version > KNOWN && self.byte(31) == 0
    }

    /// How much current the two steps of the amplifier have.
    pub fn current(&self, is_five: bool) -> (u32, u32) {
        let own = self.layout.own;
        (self.of(is_five, own), self.of(is_five, own + 1))
    }

    /// How much the amplifier outside of the AR9160 is pushed, which can depend on the channel.
    pub fn amplifier_level(&self, channel: Channel) -> u32 {
        const DEPENDS: u32 = 0xFF;
        const COUNT: usize = 3;
        let is_five = channel.is_five();
        let own = self.layout.own;
        let usual = self.of(is_five, own + 2);
        if usual != DEPENDS {
            return usual & 3;
        }
        let first = self.band(is_five) + own + 25;
        let all: [u32; COUNT] = core::array::from_fn(|at| self.half(first + at * 2));
        let place = super::power::bin(channel) as u32;
        let is_reached = |&&own: &&u32| own != 0 && place >= own & 0xFF;
        let later = all[1..].iter().take_while(is_reached).last();
        later.unwrap_or(&all[0]) >> 14
    }

    /// With how many amplifications its power was measured, and which ones, from the most to the least.
    pub fn steps(&self, is_five: bool) -> Vec<u32> {
        let mask = self.of(is_five, self.layout.pd_gains);
        (0..4).rev().filter(|bit| mask >> bit & 1 != 0).collect()
    }

    /// `None` if it does not say it.
    pub fn overlap(&self, is_five: bool) -> Option<u32> {
        (self.minor() >= 2).then(|| self.of(is_five, self.layout.overlap))
    }

    /// How much less each antenna has when there are two, and three.
    pub fn less(&self, is_five: bool) -> (u32, u32) {
        let own = self.layout.own;
        (self.of(is_five, own + 3), self.of(is_five, own + 4))
    }

    /// The tones that the board makes, in tenths of a megahertz.
    pub fn tones(&self, is_five: bool) -> impl Iterator<Item = i32> + '_ {
        const END: u32 = 0x8000;
        const EACH: usize = 4;
        let first = self.band(is_five) + self.layout.spurs;
        // The first ones have them as they are.
        let start = match (self.kind.has_radio_outside(), is_five) {
            (true, _) => 0,
            (false, true) => 49_000,
            (false, false) => 23_000,
        };
        (0..SPURS)
            .map(move |which| self.half(first + which * EACH))
            .take_while(|&tone| tone != END)
            .map(move |tone| start + tone as i32)
    }
}

/// The two numbers of four bits that there are in one.
fn halves(byte: u8) -> [u32; 2] {
    [u32::from(byte & 0xF), u32::from(byte >> 4)]
}

impl<L: Link> Radio<L> {
    /// Reads what the board has written.
    pub fn read_old_board(&mut self) -> Result<Old, L::Error> {
        const MAGIC: u16 = 0xA55A;
        const MIDDLE_BY_USB: usize = 256;
        let layout = Old::layout(self.kind);
        let start = if self.kind.is_behind() {
            MIDDLE_BY_USB
        } else {
            layout.start
        };
        // There are some with all of the words the other way round.
        let is_turned = match self.read_word_old(0)? {
            MAGIC => false,
            own if own.swap_bytes() == MAGIC => true,
            _ => return Err(Failure::Model(0)),
        };
        let mut bytes = Vec::with_capacity(layout.size);
        for word in 0..layout.size / 2 {
            let word = self.read_word_old(start + word)?;
            let word = if is_turned { word.swap_bytes() } else { word };
            bytes.extend(word.to_le_bytes());
        }
        Old::new(bytes, self.kind).ok_or(Failure::Model(1))
    }

    fn read_word_old(&mut self, word: usize) -> Result<u16, L::Error> {
        const MEMORY: u32 = 0x2000;
        const WORKS: u32 = AR_EEPROM_STATUS_DATA_BUSY
            | AR_EEPROM_STATUS_DATA_BUSY_ACCESS
            | AR_EEPROM_STATUS_DATA_PROT_ACCESS
            | AR_EEPROM_STATUS_DATA_ABSENT_ACCESS;
        let link = &mut self.link;
        link.read(MEMORY + word as u32 * 4)?;
        let start = link.now();
        loop {
            let value = link.read(AR_EEPROM_STATUS_DATA)?;
            if value & WORKS == 0 {
                return Ok(value as u16);
            }
            let waited = link.now().saturating_sub(start);
            if waited > PATIENCE {
                return Err(Failure::Silent);
            }
            link.rest(waited);
        }
    }

    /// Tells the chip what there is around it.
    pub fn set_board_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        let Some(old) = self.board.old.take() else {
            return Err(Failure::Model(0));
        };
        let result = self.set_old(&old, channel.is_five());
        self.board.old = Some(old);
        result
    }

    fn set_old(&mut self, old: &Old, is_five: bool) -> Result<(), L::Error> {
        let layout = old.layout;
        let band = old.band(is_five);
        let of = |own: usize| u32::from(old.byte(band + own));
        let is_small = self.kind.has_small_board();
        let common = old.word(band + layout.common);
        let common = if self.kind.has_whole_board() {
            common & 0xFFFF
        } else {
            common
        };
        self.link.write(AR_PHY_SWITCH_COM, common)?;
        let is_outside = self.kind.has_radio_outside();
        for chain in 0..layout.chains.min(if is_outside { 3 } else { 2 }) {
            self.set_chain_old(old, is_five, chain)?;
        }
        match self.kind.model {
            Model::Ar9280 => self.set_9280(old, is_five)?,
            Model::Ar9287 => self.set_9287(old)?,
            _ if is_outside => {
                let wanted = of(layout.adc + 1);
                self.link
                    .put(AR_PHY_DESIRED_SZ, AR_PHY_DESIRED_SZ_PGA, wanted)?;
            }
            _ => self.set_small(old)?,
        }

        let (off, on) = (of(layout.xpa_off), of(layout.xpa_on));
        let amplifier = off << 24 | off << 16 | on << 8 | on;
        let link = &mut self.link;
        link.put(AR_PHY_SETTLING, AR_PHY_SETTLING_SWITCH, of(layout.settling))?;
        link.put(AR_PHY_DESIRED_SZ, AR_PHY_DESIRED_SZ_ADC, of(layout.adc))?;
        if is_small {
            link.set(AR_PHY_RF_CTL4, amplifier)?;
        } else {
            link.write(AR_PHY_RF_CTL4, amplifier)?;
        }
        let receive = of(layout.receive_on);
        link.put(AR_PHY_RF_CTL3, AR_PHY_TX_END_TO_A2_RX_ON, receive)?;
        let threshold = of(layout.threshold);
        if is_outside {
            link.put(AR_PHY_CCA, AR_PHY_CCA_THRESH62, threshold)?;
            link.put(AR_PHY_EXT_CCA, AR_PHY_EXT_CCA_THRESH62, threshold)?;
        } else {
            link.put(AR_PHY_CCA, AR9280_PHY_CCA_THRESH62, threshold)?;
            link.put(AR_PHY_EXT_CCA0, AR_PHY_EXT_CCA0_THRESH62, threshold)?;
        }
        if old.minor() >= 2 {
            let start = of(layout.data_start);
            link.put(AR_PHY_RF_CTL2, AR_PHY_TX_END_DATA_START, start)?;
            link.put(AR_PHY_RF_CTL2, AR_PHY_TX_END_PA_ON, of(layout.pa_on))?;
        }
        if is_small {
            self.set_scale(old)?;
        }
        Ok(())
    }

    /// What is written of each antenna.
    fn set_chain_old(&mut self, old: &Old, is_five: bool, chain: usize) -> Result<(), L::Error> {
        const LOSS: u32 = AR_PHY_GAIN_2GHZ_XATTEN1_MARGIN
            | AR_PHY_GAIN_2GHZ_XATTEN1_DB
            | AR_PHY_GAIN_2GHZ_XATTEN2_MARGIN
            | AR_PHY_GAIN_2GHZ_XATTEN2_DB;
        let layout = old.layout;
        let band = old.band(is_five);
        let of = |own: usize| u32::from(old.byte(band + own + chain));
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        let is_small = self.kind.has_small_board();
        let model = self.kind.model;
        let far = self.far(chain as u32);
        let switches = old.word(band + layout.switches + 4 * chain);
        let link = &mut self.link;
        if is_small {
            link.set(AR_PHY_SWITCH_CHAIN_0 + far, switches)?;
        } else {
            link.write(AR_PHY_SWITCH_CHAIN_0 + far, switches)?;
        }
        const EVEN: u32 = AR_PHY_TIMING_CTRL4_IQCORR_Q_Q_COFF | AR_PHY_TIMING_CTRL4_IQCORR_Q_I_COFF;
        link.change(
            AR_PHY_TIMING_CTRL4(0) + far,
            EVEN,
            part(AR_PHY_TIMING_CTRL4_IQCORR_Q_I_COFF, of(layout.even_i))
                | part(AR_PHY_TIMING_CTRL4_IQCORR_Q_Q_COFF, of(layout.even_q)),
        )?;

        if self.kind.has_radio_outside() {
            return self.set_loss_outside(old, is_five, chain);
        }

        let is_known = old.minor() >= SURE;
        let first = part(AR_PHY_GAIN_2GHZ_XATTEN1_MARGIN, of(layout.loss_margin))
            | part(AR_PHY_GAIN_2GHZ_XATTEN1_DB, of(layout.loss));
        let (mask, value) = if model == Model::Ar9287 {
            const FIRST: u32 = AR_PHY_GAIN_2GHZ_XATTEN1_MARGIN | AR_PHY_GAIN_2GHZ_XATTEN1_DB;
            (FIRST, first)
        } else {
            let second = part(AR_PHY_GAIN_2GHZ_XATTEN2_MARGIN, of(layout.loss2_margin))
                | part(AR_PHY_GAIN_2GHZ_XATTEN2_DB, of(layout.loss2));
            (LOSS, first | second)
        };
        // Those with one antenna have the second one written as the first.
        let places = if is_small { [0, CHAIN] } else { [far, far] };
        let count = if is_small { 2 } else { 1 };
        let attenuation = match (is_known || model == Model::Ar9287, is_five) {
            (true, _) => of(layout.attenuation),
            (false, false) => 23,
            (false, true) => 44,
        };
        for place in places.into_iter().take(count) {
            if is_known || model == Model::Ar9287 {
                link.change(AR_PHY_GAIN_2GHZ + place, mask, value)?;
            }
            let register = AR_PHY_RXGAIN + place;
            link.put(register, AR9280_PHY_RXGAIN_TXRX_ATTEN, attenuation)?;
            link.put(register, AR9280_PHY_RXGAIN_TXRX_MARGIN, of(layout.margin))?;
        }
        Ok(())
    }

    fn set_9280(&mut self, old: &Old, is_five: bool) -> Result<(), L::Error> {
        let own = old.band(is_five) + old.layout.own;
        let of = |at: usize| u32::from(old.byte(own + at));
        // Those of USB have it wrong in 5 GHz.
        let bias = if is_five && self.kind.is_usb {
            0
        } else {
            of(2)
        };
        let (ob, db) = (of(0), of(1));
        let [ob1, db1, lna, more] = [21, 22, 23, 24].map(of);
        let rows = if is_five {
            [
                (AR_AN_RF5G1_CH0, AR_AN_RF5G1_CH0_OB5, ob),
                (AR_AN_RF5G1_CH0, AR_AN_RF5G1_CH0_DB5, db),
                (AR_AN_RF5G1_CH1, AR_AN_RF5G1_CH1_OB5, ob1),
                (AR_AN_RF5G1_CH1, AR_AN_RF5G1_CH1_DB5, db1),
            ]
        } else {
            [
                (AR_AN_RF2G1_CH0, AR_AN_RF2G1_CH0_OB, ob),
                (AR_AN_RF2G1_CH0, AR_AN_RF2G1_CH0_DB, db),
                (AR_AN_RF2G1_CH1, AR_AN_RF2G1_CH1_OB, ob1),
                (AR_AN_RF2G1_CH1, AR_AN_RF2G1_CH1_DB, db1),
            ]
        };
        for (register, mask, value) in rows {
            self.put_slow(register, mask, value)?;
        }
        self.put_slow(AR_AN_TOP2, AR_AN_TOP2_XPABIAS_LVL, bias)?;
        self.put_slow(AR_AN_TOP2, AR_AN_TOP2_LOCALBIAS, lna >> 5 & 1)?;
        let link = &mut self.link;
        link.put(AR_PHY_XPA_CFG, AR_PHY_FORCE_XPA_CFG, lna >> 6 & 1)?;
        if old.minor() >= 0x13 {
            link.put(
                AR_PHY_CCK_TX_CTRL,
                AR_PHY_CCK_TX_CTRL_TX_DAC_SCALE_CCK,
                more & 3,
            )?;
        }
        if old.minor() >= 0x14 {
            let low = if is_five && old.is_loud_in_five() {
                0
            } else {
                u32::from(old.byte(37))
            };
            self.put_slow(AR_AN_TOP1, AR_AN_TOP1_DACIPMODE, low)?;
            self.link.pause(100)?;
            let link = &mut self.link;
            link.put(AR_PHY_FRAME_CTL, AR_PHY_FRAME_CTL_TX_CLIP, more >> 2 & 7)?;
            let scale = old.byte(40).into();
            link.put(AR_PHY_TX_PWRCTRL9, AR_PHY_TX_DESIRED_SCALE_CCK, scale)?;
        }
        Ok(())
    }

    fn set_9287(&mut self, old: &Old) -> Result<(), L::Error> {
        let own = old.band(false) + old.layout.own;
        let parts = [
            AR9287_AN_RF2G3_DB1,
            AR9287_AN_RF2G3_DB2,
            AR9287_AN_RF2G3_OB_CCK,
            AR9287_AN_RF2G3_OB_PSK,
            AR9287_AN_RF2G3_OB_QAM,
            AR9287_AN_RF2G3_OB_PAL_OFF,
        ];
        for register in [AR9287_AN_RF2G3_CH0, AR9287_AN_RF2G3_CH1] {
            for (at, mask) in parts.into_iter().enumerate() {
                self.put_slow(register, mask, old.byte(own + at).into())?;
            }
        }
        let bias = old.byte(old.band(false) + old.layout.overlap + 1);
        self.put_slow(AR9287_AN_TOP2, AR9287_AN_TOP2_XPABIAS_LVL, bias.into())
    }

    /// The AR9285 and the AR9271.
    fn set_small(&mut self, old: &Old) -> Result<(), L::Error> {
        let band = old.band(false);
        let of = |at: usize| halves(old.byte(band + at));
        let version = old.byte(band + 37);
        let [ob0, ob1] = of(25);
        let [db0, db1] = of(26);
        let [dc0, dc1] = of(36);
        let [ob2, ob3] = of(38);
        let [ob4, mixes] = of(39);
        let [db2, db3] = of(40);
        let [db4, how] = of(41);
        let [dc2, dc3] = of(42);
        let [dc4, _] = of(43);
        if version >= 3 {
            self.set_mix_old(mixes, how)?;
        }
        let (ob, db, dc) = match version {
            0 => ([ob0; 5], [db0; 5], [db0; 5]),
            1 => (
                [ob0, ob1, ob1, ob1, ob1],
                [db0, db1, db1, db1, db1],
                [dc0, dc1, dc1, dc1, dc1],
            ),
            _ => (
                [ob0, ob1, ob2, ob3, ob4],
                [db0, db1, db2, db3, db4],
                [dc0, dc1, dc2, dc3, dc4],
            ),
        };
        if self.kind.is_9271() {
            for (register, mask, value) in [
                (AR9285_AN_RF2G3, AR9271_AN_RF2G3_OB_cck, ob[0]),
                (AR9285_AN_RF2G3, AR9271_AN_RF2G3_OB_psk, ob[1]),
                (AR9285_AN_RF2G3, AR9271_AN_RF2G3_OB_qam, ob[2]),
                (AR9285_AN_RF2G3, AR9271_AN_RF2G3_DB_1, db[0]),
                (AR9285_AN_RF2G4, AR9271_AN_RF2G4_DB_2, dc[0]),
            ] {
                self.put_slow(register, mask, value)?;
            }
            return Ok(());
        }
        const FIRST: [u32; 8] = [
            AR9285_AN_RF2G3_OB_0,
            AR9285_AN_RF2G3_OB_1,
            AR9285_AN_RF2G3_OB_2,
            AR9285_AN_RF2G3_OB_3,
            AR9285_AN_RF2G3_OB_4,
            AR9285_AN_RF2G3_DB1_0,
            AR9285_AN_RF2G3_DB1_1,
            AR9285_AN_RF2G3_DB1_2,
        ];
        const SECOND: [u32; 7] = [
            AR9285_AN_RF2G4_DB1_3,
            AR9285_AN_RF2G4_DB1_4,
            AR9285_AN_RF2G4_DB2_0,
            AR9285_AN_RF2G4_DB2_1,
            AR9285_AN_RF2G4_DB2_2,
            AR9285_AN_RF2G4_DB2_3,
            AR9285_AN_RF2G4_DB2_4,
        ];
        let first = FIRST.map(|mask| (AR9285_AN_RF2G3, mask));
        let second = SECOND.map(|mask| (AR9285_AN_RF2G4, mask));
        let values = ob.into_iter().chain(db).chain(dc);
        for ((register, mask), value) in first.into_iter().chain(second).zip(values) {
            self.put_slow(register, mask, value)?;
        }
        Ok(())
    }

    /// How two antennas are used with only one way in.
    fn set_mix_old(&mut self, mixes: u32, how: u32) -> Result<(), L::Error> {
        const MAIN: u32 = 2;
        const OTHER: u32 = 1;
        const NAMES: u32 = AR_PHY_9285_ANT_DIV_MAIN_LNACONF | AR_PHY_9285_ANT_DIV_ALT_LNACONF;
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        let value = part(AR_PHY_9285_ANT_DIV_CTL, mixes)
            | part(AR_PHY_9285_ANT_DIV_ALT_LNACONF, how)
            | part(AR_PHY_9285_ANT_DIV_MAIN_LNACONF, how >> 2)
            | part(AR_PHY_9285_ANT_DIV_ALT_GAINTB, mixes >> 1)
            | part(AR_PHY_9285_ANT_DIV_MAIN_GAINTB, mixes >> 2);
        let can_combine = mixes & 1 != 0 && mixes >> 3 & 1 != 0 && !self.kind.is_9271();
        let link = &mut self.link;
        link.change(
            AR_PHY_MULTICHAIN_GAIN_CTL,
            AR_PHY_9285_ANT_DIV_CTL_ALL,
            value,
        )?;
        link.put(
            AR_PHY_CCK_DETECT,
            AR_PHY_CCK_DETECT_BB_ENABLE_ANT_FAST_DIV,
            mixes >> 3,
        )?;
        if can_combine {
            link.change(
                AR_PHY_MULTICHAIN_GAIN_CTL,
                NAMES | AR_PHY_9285_FAST_DIV_BIAS,
                part(AR_PHY_9285_ANT_DIV_MAIN_LNACONF, MAIN)
                    | part(AR_PHY_9285_ANT_DIV_ALT_LNACONF, OTHER),
            )?;
        }
        Ok(())
    }

    /// How strong the signal is before the amplifier, if the board says it.
    fn set_scale(&mut self, old: &Old) -> Result<(), L::Error> {
        let scale = u32::from(old.byte(old.band(false) + 46) & 0x1F);
        if old.sent_gain() != 0 || scale == 0 {
            return Ok(());
        }
        const SIX: u32 = 1 | 1 << 5 | 1 << 10 | 1 << 15 | 1 << 20 | 1 << 25;
        const FOUR: u32 = 1 | 1 << 5 | 1 << 15;
        const TWO: u32 = 1 | 1 << 5;
        for (register, places) in [
            (AR_PHY_TX_PWRCTRL8, SIX),
            (AR_PHY_TX_PWRCTRL10, SIX),
            (AR_PHY_CH0_TX_PWRCTRL12, SIX),
            (AR_PHY_TX_PWRCTRL9, FOUR),
            (AR_PHY_CH0_TX_PWRCTRL11, TWO),
            (AR_PHY_CH0_TX_PWRCTRL13, TWO),
        ] {
            self.link.change(register, places * 0x1F, places * scale)?;
        }
        Ok(())
    }
}
