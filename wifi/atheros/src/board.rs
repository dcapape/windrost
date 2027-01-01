//! What is known of the board from what is written in it, and what is done with it in each channel.

use crate::link::Link;
use crate::old::board::Old;
use crate::old::registers as old;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::spur::SPURS;
use crate::tables::boards::{SIZE, at, band};
use crate::{Kind, Model, Result};
use alloc::vec;
use alloc::vec::Vec;
use wifi::Mac;

pub struct Board {
    /// They do not fit well where the kernel runs.
    bytes: Vec<u8>,
    kind: Kind,
    /// What is written in the boards of the older chips. Then the rest does not matter.
    pub old: Option<Old>,
}

/// The frequencies where the numbers of 5 GHz are written.
const MIDDLES: [i32; 3] = [5180, 5500, 5785];

/// What corresponds to a place, from what is known of some others. Outside of them, that of the closest.
pub fn between(place: i32, known: impl IntoIterator<Item = (i32, i32)>) -> i32 {
    let mut below: Option<(i32, i32)> = None;
    let mut above: Option<(i32, i32)> = None;
    for one in known {
        if one.0 >= place && above.is_none_or(|best| one.0 < best.0) {
            above = Some(one);
        }
        if one.0 <= place && below.is_none_or(|best| one.0 > best.0) {
            below = Some(one);
        }
    }
    match (below, above) {
        (Some((left, first)), Some((right, last))) if left != right => {
            let twice = 2 * (last - first) * (place - left) / (right - left);
            first + twice / 2 + twice % 2
        }
        (Some((_, value)), _) | (None, Some((_, value))) => value,
        (None, None) => 0,
    }
}

impl Board {
    pub fn new(bytes: Vec<u8>, kind: Kind) -> Self {
        Self {
            bytes,
            kind,
            old: None,
        }
    }

    pub fn of_old(old: Old, kind: Kind) -> Self {
        Self {
            old: Some(old),
            ..Self::new(vec![0; SIZE], kind)
        }
    }

    pub fn byte(&self, at: usize) -> u8 {
        self.bytes[at]
    }

    pub fn signed(&self, at: usize) -> i32 {
        i32::from(self.bytes[at] as i8)
    }

    pub fn some<const N: usize>(&self, at: usize) -> [u8; N] {
        core::array::from_fn(|own| self.bytes[at + own])
    }

    fn half(&self, at: usize) -> u32 {
        u16::from_le_bytes(self.some(at)).into()
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.some(at))
    }

    /// Where the numbers of a band are.
    fn band(is_five: bool) -> usize {
        if is_five {
            at::MODAL_HEADER5_G
        } else {
            at::MODAL_HEADER2_G
        }
    }

    /// `None` if it has not been written.
    pub fn mac(&self) -> Option<Mac> {
        if let Some(old) = &self.old {
            return old.mac();
        }
        const USUAL: Mac = [0, 2, 3, 4, 5, 6];
        let mac: Mac = self.some(at::MAC_ADDR);
        let is_good = mac[0] & 1 == 0 && mac != [0; 6] && mac != USUAL;
        is_good.then_some(mac)
    }

    /// The antennas with which it hears and speaks.
    pub fn chains(&self) -> (u8, u8) {
        if let Some(old) = &self.old {
            return old.chains();
        }
        let both = self.byte(at::BASE_TXRX_MASK);
        (both & 0xF, both >> 4)
    }

    /// Whether it has 2.4 GHz, and 5 GHz.
    pub fn bands(&self) -> (bool, bool) {
        if let Some(old) = &self.old {
            return old.bands();
        }
        let flags = self.byte(at::BASE_OP_CAP_FLAGS_OP_FLAGS);
        (flags & 1 << 1 != 0, flags & 1 << 0 != 0)
    }

    /// It was made for the countries where there are more limits.
    pub fn is_strict(&self) -> bool {
        self.half(at::BASE_REG_DMN) & 0xF0 == 0x10
    }

    /// The pin of the switch of the radio, and how it is when it is off.
    pub fn switch(&self) -> Option<(u32, bool)> {
        if let Some(old) = &self.old {
            return old.switch();
        }
        let how = self.byte(at::BASE_RF_SILENT);
        let most = if self.kind.has_bluetooth() { 0x3F } else { 7 };
        (how & 1 != 0).then_some((u32::from(how >> 2 & most), how & 2 != 0))
    }

    /// What its antenna adds, in half decibels.
    pub fn gain(&self, is_five: bool) -> i32 {
        if let Some(old) = &self.old {
            return old.gain(is_five);
        }
        self.signed(Self::band(is_five) + band::ANTENNA_GAIN)
    }

    pub fn saves_chains(&self) -> bool {
        self.byte(at::BASE_MISC_CONFIGURATION) & 1 << 3 != 0
    }

    pub fn sent_gain(&self) -> u8 {
        if let Some(old) = &self.old {
            return old.sent_gain();
        }
        self.byte(at::BASE_TXRXGAIN) >> 4
    }

    pub fn heard_gain(&self) -> u8 {
        if let Some(old) = &self.old {
            return old.heard_gain();
        }
        self.byte(at::BASE_TXRXGAIN) & 0xF
    }

    pub fn spurs(&self, is_five: bool) -> [u8; SPURS] {
        self.some(Self::band(is_five) + band::SPUR_CHANS)
    }

    /// How two antennas are used as if they were one, in those that have only one way in.
    fn mixes(&self) -> u32 {
        const OF_9565: u32 = 0xC9;
        if self.kind.is_9565() {
            OF_9565
        } else {
            self.byte(at::BASE_EXT1_ANT_DIV_CONTROL).into()
        }
    }

    fn has(&self, at: usize, bit: u32) -> bool {
        self.byte(at) >> bit & 1 != 0
    }

    /// What is written of the middle of 5 GHz, and of its two ends if it is.
    fn in_five(&self, channel: Channel, low: usize, middle: usize, high: usize) -> i32 {
        let place = channel.frequency() as i32;
        let known = MIDDLES
            .into_iter()
            .zip([low, middle, high].map(|at| self.signed(at)));
        between(place, known)
    }

    /// The same, for what has no sign, which has its ends only if the first one is not zero.
    fn of_chain(&self, channel: Channel, chain: usize, places: [usize; 3]) -> u32 {
        let [low, own, high] = places;
        let middle = Self::band(channel.is_five()) + own + chain;
        let [low, middle, high] =
            [low + chain, middle, high + chain].map(|at| i32::from(self.byte(at)));
        if !channel.is_five() || low == 0 {
            return middle as u32;
        }
        let known = MIDDLES.into_iter().zip([low, middle, high]);
        between(channel.frequency() as i32, known) as u32
    }

    /// How the power changes with the heat.
    pub fn slope(&self, channel: Channel) -> i32 {
        const LOW: usize = at::BASE_EXT2_TEMP_SLOPE_LOW;
        const HIGH: usize = at::BASE_EXT2_TEMP_SLOPE_HIGH;
        let middle = Self::band(channel.is_five()) + band::TEMP_SLOPE;
        if !channel.is_five() {
            self.signed(middle)
        } else if self.has(at::BASE_MISC_CONFIGURATION, 5) {
            let known = (0..8).map(|which| {
                let bin = self.byte(at::CAL_FREQ_PIER5_G + which);
                let value = self.signed(at::BASE_EXT1_TEMPSLOPEXTENSION + which);
                (4800 + 5 * i32::from(bin), value)
            });
            between(channel.frequency() as i32, known)
        } else if self.signed(LOW) != 0 {
            self.in_five(channel, LOW, middle, HIGH)
        } else {
            self.signed(middle)
        }
    }
}

impl<L: Link> Radio<L> {
    /// Tells the chip what there is around it.
    pub fn set_board(&mut self, channel: Channel) -> Result<(), L::Error> {
        self.set_amplifier(channel.is_five())?;
        self.set_antennas(channel.is_five())?;
        self.set_strength()?;
        self.set_attenuation(channel)?;
        self.set_regulator()?;
        self.set_crystal()?;
        self.set_threshold(channel.is_five())?;
        let value = self.of_band(channel.is_five(), band::TX_END_TO_XPA_OFF);
        let link = &mut self.link;
        for part in [
            AR_PHY_XPA_TIMING_CTL_TX_END_XPAB_OFF,
            AR_PHY_XPA_TIMING_CTL_TX_END_XPAA_OFF,
        ] {
            link.put(AR_PHY_XPA_TIMING_CTL, part, value.into())?;
        }
        self.set_thermometer()
    }

    fn of_band(&self, is_five: bool, own: usize) -> u8 {
        self.board.byte(Board::band(is_five) + own)
    }

    /// The amplifiers that are outside the chip.
    fn set_amplifier(&mut self, is_five: bool) -> Result<(), L::Error> {
        let kind = self.kind;
        if self.board.has(at::BASE_FEATURE_ENABLE, 7) && kind.is_9300() {
            let part = if is_five {
                AR_PHY_XPA_TIMING_CTL_FRAME_XPAA_ON
            } else {
                AR_PHY_XPA_TIMING_CTL_FRAME_XPAB_ON
            };
            let value = self.of_band(is_five, band::TX_FRAME_TO_XPA_ON);
            self.link.put(AR_PHY_XPA_TIMING_CTL, part, value.into())?;
        }
        let bias = u32::from(self.of_band(is_five, band::XPA_BIAS_LVL));
        let link = &mut self.link;
        if kind.is_9485() {
            link.put(AR_CH0_TOP2, AR_CH0_TOP2_XPABIASLVL, bias)?;
        } else {
            link.put(AR_CH0_TOP(kind), AR_CH0_TOP_XPABIASLVL, bias)?;
        }
        if kind.is_9300() {
            let register = AR_CH0_THERM(kind);
            link.put(register, AR_CH0_THERM_XPABIASLVL_MSB, bias >> 2)?;
            link.put(register, AR_CH0_THERM_XPASHORT2GND, 1)?;
        }
        Ok(())
    }

    fn set_antennas(&mut self, is_five: bool) -> Result<(), L::Error> {
        /// The pin of the amplifier that is outside, and what goes out through it.
        const AMPLIFIER: u32 = 9;
        const ATTENTION: u32 = 1;
        let kind = self.kind;
        let own = Board::band(is_five);
        if kind.is_9485() && self.board.heard_gain() == 0 {
            self.use_pin(AMPLIFIER, Some(ATTENTION))?;
        }
        let common = self.board.word(own + band::ANT_CTRL_COMMON);
        let mask = if kind.has_bluetooth() {
            AR_SWITCH_TABLE_COM_AR9462_ALL
        } else {
            AR_SWITCH_TABLE_COM_ALL
        };
        self.link.put(AR_PHY_SWITCH_COM, mask, common)?;
        if kind.has_bluetooth() {
            let value = self.board.half(own + band::SWITCHCOMSPDT);
            let link = &mut self.link;
            link.put(AR_PHY_GLB_CONTROL, AR_SWITCH_TABLE_COM_SPDT_ALL, value)?;
            link.set(AR_PHY_GLB_CONTROL, AR_BTCOEX_CTRL_SPDT_ENABLE)?;
        }
        let second = self.board.word(own + band::ANT_CTRL_COMMON2);
        self.link
            .put(AR_PHY_SWITCH_COM_2, AR_SWITCH_TABLE_COM2_ALL, second)?;
        if kind.is_9462() && self.hears == 0b10 {
            let value = self.board.half(own + band::ANT_CTRL_CHAIN + 2);
            self.link
                .put(AR_PHY_SWITCH_CHAIN(0), AR_SWITCH_TABLE_ALL, value)?;
        }
        for chain in Self::chains(self.hears | self.speaks) {
            let place = own + band::ANT_CTRL_CHAIN + 2 * chain as usize;
            let value = self.board.half(place);
            self.link
                .put(AR_PHY_SWITCH_CHAIN(chain), AR_SWITCH_TABLE_ALL, value)?;
        }
        if kind.is_9485() || kind.is_9565() {
            self.set_mix()?;
        }
        Ok(())
    }

    /// Those that have two antennas and only one way in.
    fn set_mix(&mut self) -> Result<(), L::Error> {
        /// The first one, and the second one.
        const MAIN: u32 = 2;
        const OTHER: u32 = 1;
        let how = self.board.mixes();
        let is_9565 = self.kind.is_9565();
        let link = &mut self.link;
        let all = (how & 0x3F) << AR_ANT_DIV_CTRL_ALL.trailing_zeros();
        let mut set = all & AR_ANT_DIV_CTRL_ALL;
        let mut cleared = AR_ANT_DIV_CTRL_ALL | AR_PHY_ANT_DIV_LNADIV;
        if is_9565 {
            cleared |= AR_PHY_ANT_SW_RX_PROT;
            link.clear(AR_BTCOEX_WL_LNADIV, AR_BTCOEX_WL_LNADIV_FORCE_ON)?;
        } else if how >> 6 & 1 != 0 {
            set |= AR_PHY_ANT_DIV_LNADIV;
        }
        link.change(AR_PHY_MC_GAIN_CTRL, cleared, set)?;
        let fast = if how >> 7 & 1 != 0 {
            AR_FAST_DIV_ENABLE
        } else {
            0
        };
        link.change(AR_PHY_CCK_DETECT, AR_FAST_DIV_ENABLE, fast)?;
        if how >> 6 == 0b11 {
            link.change(
                AR_PHY_MC_GAIN_CTRL,
                AR_PHY_ANT_DIV_MAIN_LNACONF
                    | AR_PHY_ANT_DIV_ALT_LNACONF
                    | AR_PHY_ANT_DIV_ALT_GAINTB
                    | AR_PHY_ANT_DIV_MAIN_GAINTB,
                MAIN << AR_PHY_ANT_DIV_MAIN_LNACONF.trailing_zeros()
                    | OTHER << AR_PHY_ANT_DIV_ALT_LNACONF.trailing_zeros(),
            )?;
        }
        Ok(())
    }

    fn set_strength(&mut self) -> Result<(), L::Error> {
        const PLACES: [(u32, u32, u32); 3] = [
            (AR_PHY_65NM_CH0_BIAS1, 0x00FF_FFC0, 6),
            (AR_PHY_65NM_CH0_BIAS2, 0xFFFF_FFE0, 9),
            (AR_PHY_65NM_CH0_BIAS4, 0xFF80_0000, 3),
        ];
        if !self.board.has(at::BASE_MISC_CONFIGURATION, 0) {
            return Ok(());
        }
        for (register, mask, count) in PLACES {
            // The same number many times, each one with three bits.
            let value = (0..count).fold(0, |all, _| all << 3 | 5);
            self.link.put(register, mask, value)?;
        }
        Ok(())
    }

    fn set_attenuation(&mut self, channel: Channel) -> Result<(), L::Error> {
        const LOSS: [usize; 3] = [
            at::BASE_EXT2_XATTEN1_DBLOW,
            band::XATTEN1_DB,
            at::BASE_EXT2_XATTEN1_DBHIGH,
        ];
        const MARGIN: [usize; 3] = [
            at::BASE_EXT2_XATTEN1_MARGIN_LOW,
            band::XATTEN1_MARGIN,
            at::BASE_EXT2_XATTEN1_MARGIN_HIGH,
        ];
        let kind = self.kind;
        if self.board.has(at::BASE_MISC_CONFIGURATION, 6) && kind.is_9300_itself() {
            let bias = u32::from(self.of_band(channel.is_five(), band::XLNA_BIAS_STRENGTH));
            for (chain, register) in (0..).zip(RXTX4) {
                let value = bias >> (2 * chain) & 3;
                self.link
                    .put(register, AR_PHY_65NM_RXTX4_XLNA_BIAS, value)?;
            }
        }
        // One that hears only with the second one uses the numbers of that one in the first too.
        let borrows = kind.is_9462() && self.hears == 0b10;
        let borrowed = borrows.then_some((0, 1));
        let own = Self::chains(self.speaks).map(|chain| (chain, chain as usize));
        for (chain, from) in borrowed.into_iter().chain(own) {
            let register = AR_PHY_EXT_ATTEN_CTL(chain);
            let loss = self.board.of_chain(channel, from, LOSS);
            let margin = self.board.of_chain(channel, from, MARGIN);
            let link = &mut self.link;
            link.put(register, AR_PHY_EXT_ATTEN_CTL_XATTEN1_DB, loss)?;
            link.put(register, AR_PHY_EXT_ATTEN_CTL_XATTEN1_MARGIN, margin)?;
        }
        if self.board.has(at::BASE_MISC_CONFIGURATION, 4) && kind.is_9300() {
            let middle = Board::band(channel.is_five()) + band::QUICK_DROP;
            let value = if channel.is_five() {
                let low = at::BASE_EXT1_QUICK_DROP_LOW;
                let high = at::BASE_EXT1_QUICK_DROP_HIGH;
                self.board.in_five(channel, low, middle, high)
            } else {
                self.board.signed(middle)
            };
            self.link
                .put(AR_PHY_AGC, AR_PHY_AGC_QUICK_DROP, value as u32)?;
        }
        Ok(())
    }

    /// Writes a number that takes a while to stay.
    fn insist(&mut self, register: u32, value: u32) -> Result<bool, L::Error> {
        const TRIES: u32 = 100;
        for _ in 0..TRIES {
            self.link.write(register, value)?;
            if self.link.read(register)? == value {
                return Ok(true);
            }
            self.link.pause(10)?;
        }
        Ok(false)
    }

    /// Who gives the voltage to the chip: itself, or the board.
    fn set_regulator(&mut self) -> Result<(), L::Error> {
        let kind = self.kind;
        let (first, second) = (AR_PHY_PMU1(kind), AR_PHY_PMU2(kind));
        let is_own = self.board.has(at::BASE_FEATURE_ENABLE, 4);
        let value = self.board.word(at::BASE_SWREG);
        if kind.is_9485() {
            const SETTINGS: u32 =
                5 << 1 | 7 << 4 | 2 << 8 | 2 << 14 | 6 << 17 | 1 << 20 | 3 << 24 | 1 << 28;
            if !is_own {
                let link = &mut self.link;
                for (register, bit, wanted) in [
                    (second, AR_PHY_PMU2_PGM, 0),
                    (first, AR_PHY_PMU1_PWD, AR_PHY_PMU1_PWD),
                    (second, AR_PHY_PMU2_PGM, AR_PHY_PMU2_PGM),
                ] {
                    link.change(register, bit, wanted)?;
                    link.until(register, bit, wanted, crate::phy::PATIENCE)?;
                }
                return Ok(());
            }
            let before = self.link.read(second)? & !AR_PHY_PMU2_PGM;
            if self.insist(second, before)? && self.insist(first, SETTINGS)? {
                let value = self.link.read(second)? & !0xFFC0_0000 | 4 << 26;
                if self.insist(second, value)? {
                    let value = self.link.read(second)? | 1 << 21;
                    self.insist(second, value)?;
                }
            }
            return Ok(());
        }
        let link = &mut self.link;
        match (kind.has_bluetooth(), is_own) {
            (true, true) => link.write(first, value),
            (true, false) => link.put(first, AR_PHY_PMU1_PWD, 1),
            (false, true) => {
                let writes = AR_RTC_REG_CONTROL1_SWREG_PROGRAM;
                link.clear(AR_RTC_REG_CONTROL1, writes)?;
                link.write(AR_RTC_REG_CONTROL0, value)?;
                link.set(AR_RTC_REG_CONTROL1, writes)
            }
            (false, false) => link.set(AR_RTC_SLEEP_CLK, AR_RTC_FORCE_SWREG_PRD),
        }
    }

    /// So that the crystal goes exactly at its frequency.
    fn set_crystal(&mut self) -> Result<(), L::Error> {
        if !self.board.has(at::BASE_FEATURE_ENABLE, 6) {
            return Ok(());
        }
        let value = u32::from(self.board.byte(at::BASE_PARAMS_FOR_TUNING_CAPS) & 0x7F);
        let register = AR_CH0_XTAL(self.kind);
        self.link.put(register, AR_CH0_XTAL_CAPINDAC, value)?;
        self.link.put(register, AR_CH0_XTAL_CAPOUTDAC, value)
    }

    fn set_threshold(&mut self, is_five: bool) -> Result<(), L::Error> {
        let bit = if is_five { 3 } else { 2 };
        if !self.board.has(at::BASE_EXT1_MISC_ENABLE, bit) {
            return Ok(());
        }
        for chain in Self::chains(self.speaks) {
            let value = self.of_band(is_five, band::NOISE_FLOOR_THRESH_CH + chain as usize);
            self.link.put(
                AR_PHY_CCA_CTRL(chain),
                AR_PHY_EXT_CCA0_THRESH62_1,
                value.into(),
            )?;
        }
        Ok(())
    }

    /// In which of the antennas the heat is measured.
    fn set_thermometer(&mut self) -> Result<(), L::Error> {
        let which = u32::from(self.board.byte(at::BASE_MISC_CONFIGURATION) >> 1 & 3);
        let link = &mut self.link;
        let all = Self::most_chains(self.kind);
        for (chain, register) in (0..).zip(RXTX4) {
            if all >> chain & 1 == 0 {
                continue;
            }
            let has_any = u32::from(which != 0);
            let is_own = u32::from(which == chain + 1);
            link.put(register, AR_PHY_65NM_CH0_RXTX4_THERM_ON_OVR, has_any)?;
            link.put(register, AR_PHY_65NM_CH0_RXTX4_THERM_ON, is_own)?;
        }
        if !self.kind.is_9462() {
            return Ok(());
        }
        // How well that of each chip measures was found out in the factory.
        let known = self.read_inside(1)?.unwrap_or(0);
        let (from, by) = (known & 0xFF, known >> 8 & 0xFF);
        if from != 0 || by != 0 {
            const ONE: u32 = 256;
            let link = &mut self.link;
            let register = AR_PHY_BB_THERM_ADC_3;
            link.put(register, AR_PHY_BB_THERM_ADC_3_THERM_ADC_OFFSET, from)?;
            let scale = AR_PHY_BB_THERM_ADC_3_THERM_ADC_SCALE_GAIN;
            link.put(register, scale, by + ONE)?;
        }
        Ok(())
    }

    /// One of the pins that the chip has for what the board wants: something goes out through it, or it is
    /// only looked at.
    pub fn use_pin(&mut self, pin: u32, shows: Option<u32>) -> Result<(), L::Error> {
        const EACH: u32 = 0x1F;
        let (how, shift) = (AR_GPIO_OE_OUT_DRV, pin * 2);
        let direction = if self.kind.is_old() {
            old::AR_GPIO_OE_OUT
        } else {
            AR_GPIO_OE_OUT
        };
        if self.kind.is_behind() {
            // The pins are of the one that is in front, and it is said the other way round.
            const COMES_IN: u32 = 0x5_2000;
            let comes_in = u32::from(shows.is_none());
            return self.link.change(COMES_IN, 1 << pin, comes_in << pin);
        }
        let goes_out = if shows.is_some() {
            AR_GPIO_OE_OUT_DRV_ALL
        } else {
            0
        };
        self.link
            .change(direction, how << shift, goes_out << shift)?;
        // The older ones are only looked at.
        if let Some(what) = shows.filter(|_| !self.kind.is_old()) {
            let register = AR_GPIO_OUTPUT_MUX1 + pin / 6 * 4;
            let shift = pin % 6 * 5;
            self.link.change(register, EACH << shift, what << shift)?;
        }
        Ok(())
    }

    /// The computer has a switch for the radio, and it is off.
    pub fn is_switched_off(&mut self) -> Result<bool, L::Error> {
        let Some((pin, is_off_when_high)) = self.board.switch() else {
            return Ok(false);
        };
        // In each of the older ones they are in another place.
        let (register, first) = match self.kind.model {
            Model::Ar9271 => (old::AR_GPIO_IN_OUT, 16),
            Model::Ar9285 | Model::Ar2427 => (old::AR_GPIO_IN_OUT, 12),
            Model::Ar9287 => (old::AR_GPIO_IN_OUT, 11),
            Model::Ar9280 => (old::AR_GPIO_IN_OUT, 10),
            Model::Ar5416 | Model::Ar5418 | Model::Ar9160 => (old::AR_GPIO_IN_OUT, 14),
            _ => (AR_GPIO_IN, 0),
        };
        let is_high = self.link.read(register)? >> (first + pin) & 1 != 0;
        Ok(is_high == is_off_when_high)
    }
}

const RXTX4: [u32; 3] = [
    AR_PHY_65NM_CH0_RXTX4,
    AR_PHY_65NM_CH1_RXTX4,
    AR_PHY_65NM_CH2_RXTX4,
];
