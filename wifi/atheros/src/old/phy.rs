//! The part of the older chips that turns bits into a signal: its numbers at the start, and the channel.

use super::board::Old;
use super::ini::{fast_clock, heard_gain, sent_gain, shape, start};
use super::registers::*;
use crate::link::Link;
use crate::phy::slope;
use crate::radio::{Channel, Radio};
use crate::{Model, Result};

impl<L: Link> Radio<L> {
    /// What is written in the part of the radio takes a while to get there.
    pub fn write_slow(&mut self, register: u32, value: u32) -> Result<(), L::Error> {
        const RADIO: core::ops::Range<u32> = 0x7800..0x78A0;
        self.link.write(register, value)?;
        // Over USB, each thing takes longer than this.
        if RADIO.contains(&register) && !self.kind.is_usb {
            self.link.pause(100)?;
        }
        Ok(())
    }

    /// Writes a number in a part of one of those registers.
    pub fn put_slow(&mut self, register: u32, mask: u32, number: u32) -> Result<(), L::Error> {
        let value = self.link.read(register)?;
        let number = number << mask.trailing_zeros() & mask;
        self.write_slow(register, value & !mask | number)
    }

    pub fn write_start_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        let is_five = channel.is_five();
        let own = |row: &[u32; 3]| (row[0], if is_five { row[1] } else { row[2] });
        let kind = self.kind;
        let start = start(kind);
        self.link.write(AR_PHY(0), 7)?;
        self.link
            .write(AR_PHY_ADC_SERIAL_CTL, AR_PHY_SEL_EXTERNAL_RADIO)?;
        let is_outside = kind.has_radio_outside();
        if is_outside {
            self.write_converter(channel)?;
        }
        self.link
            .write(AR_PHY_ADC_SERIAL_CTL, AR_PHY_SEL_INTERNAL_ADDAC)?;
        // On some boards with the old PCI, a clock must not come from where the others have it.
        let goes_by_pci = !kind.is_express && !kind.is_usb;
        let is_other = goes_by_pci && self.board.old.as_ref().is_some_and(Old::has_other_clock);
        for (register, mut value) in start.bands.iter().map(own) {
            if is_other && register == AR_AN_TOP2 {
                value &= !AR_AN_TOP2_PWDCLKIND;
            }
            self.write_slow(register, value)?;
        }
        let heard = heard_gain(kind, self.board.heard_gain());
        let sent = sent_gain(kind, self.board.sent_gain());
        for (register, value) in heard.iter().chain(sent).map(own) {
            self.write_slow(register, value)?;
        }
        for &[register, value] in start.same {
            self.write_slow(register, value)?;
        }
        if kind.is_9271() && kind.revision == 0 {
            let link = &mut self.link;
            link.set(AR_PHY_SPECTRAL_SCAN, AR_PHY_SPECTRAL_SCAN_ENA)?;
            link.put(AR_PHY_RF_CTL3, AR_PHY_TX_END_TO_ADC_ON, 0xA)?;
        }
        if is_five {
            for &[register, value] in fast_clock(kind) {
                self.write_slow(register, value)?;
            }
        }
        if is_outside {
            self.correct_start_outside(channel)?;
        } else {
            self.correct_start_old()?;
        }
        self.set_width_old()?;
        self.set_chains_old(self.hears, self.speaks)?;
        self.open_loop()?;
        self.set_power_old(channel)?;
        if is_outside {
            self.write_banks(channel)?;
        }
        Ok(())
    }

    fn correct_start_old(&mut self) -> Result<(), L::Error> {
        let mut cleared = AR_ADHOC_MCAST_KEYID_ENABLE;
        if !self.kind.is_9271() {
            cleared |= AR_PCU_MISC_MODE2_HWWAR1;
        }
        if self.kind.model == Model::Ar9287 {
            cleared |= AR_PCU_MISC_MODE2_HWWAR2;
        }
        let link = &mut self.link;
        // Nothing comes in until there is somewhere to put it.
        link.set(AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT)?;
        link.change(AR_PCU_MISC_MODE2, cleared, AR_PCU_MISC_MODE2_CFP_IGNORE)
    }

    /// Channels of 20 MHz.
    fn set_width_old(&mut self) -> Result<(), L::Error> {
        const HOW: u32 =
            AR_PHY_FC_HT_EN | AR_PHY_FC_SHORT_GI_40 | AR_PHY_FC_SINGLE_HT_LTF1 | AR_PHY_FC_WALSH;
        let keeps = !self.kind.has_whole_board();
        let link = &mut self.link;
        let kept = if keeps {
            link.read(AR_PHY_TURBO)? & AR_PHY_FC_ENABLE_DAC_FIFO
        } else {
            0
        };
        link.write(AR_PHY_TURBO, HOW | kept)?;
        link.write(AR_2040_MODE, 0)?;
        link.write(AR_GTXTO, 25 << AR_GTXTO_TIMEOUT_LIMIT.trailing_zeros())?;
        link.write(AR_CST, 0xF << AR_CST_TIMEOUT_LIMIT.trailing_zeros())
    }

    /// How far the registers of an antenna are. If only the first one and the last one are used, the last
    /// one is where the second one was.
    pub fn far(&self, chain: u32) -> u32 {
        const WITHOUT_SECOND: u8 = 0b101;
        let is_turned = self.hears == WITHOUT_SECOND || self.speaks == WITHOUT_SECOND;
        match chain {
            1 if is_turned => 2 * CHAIN,
            2 if is_turned => CHAIN,
            _ => chain * CHAIN,
        }
    }

    pub fn set_chains_old(&mut self, hears: u8, speaks: u8) -> Result<(), L::Error> {
        /// Without the one in the middle, the last one takes its place.
        const WITHOUT_SECOND: u8 = 0b101;
        let link = &mut self.link;
        if hears == WITHOUT_SECOND || speaks == WITHOUT_SECOND {
            link.set(AR_PHY_ANALOG_SWAP, AR_PHY_SWAP_ALT_CHAIN)?;
        }
        link.write(AR_PHY_RX_CHAINMASK, hears.into())?;
        link.write(AR_PHY_CAL_CHAINMASK, hears.into())?;
        link.write(AR_SELFGEN_MASK, speaks.into())
    }

    pub fn set_mode_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        let mode = if self.kind.has_radio_outside() {
            if channel.is_five() {
                AR_PHY_MODE_OFDM | AR_PHY_MODE_RF5GHZ
            } else {
                AR_PHY_MODE_DYNAMIC | AR_PHY_MODE_RF2GHZ
            }
        } else if channel.is_five() {
            AR_PHY_MODE_OFDM | AR_PHY_MODE_DYNAMIC | AR_PHY_MODE_DYN_CCK_DISABLE
        } else {
            AR_PHY_MODE_DYNAMIC
        };
        self.link.write(AR_PHY_MODE, mode)
    }

    /// How the clock of the signal goes with regard to that of the channel.
    pub fn set_slope_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        const CLOCK: u32 = 0x6400_0000;
        let whole = CLOCK / channel.frequency();
        let link = &mut self.link;
        let (man, exp) = slope(whole);
        link.put(AR_PHY_TIMING3, AR_PHY_TIMING3_DSC_MAN, man)?;
        link.put(AR_PHY_TIMING3, AR_PHY_TIMING3_DSC_EXP, exp)?;
        // With the short pause between symbols it is nine tenths of it.
        let (man, exp) = slope(9 * whole / 10);
        link.put(AR_PHY_HALFGI, AR_PHY_HALFGI_DSC_MAN, man)?;
        link.put(AR_PHY_HALFGI, AR_PHY_HALFGI_DSC_EXP, exp)
    }

    pub fn set_frequency_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        if self.kind.has_radio_outside() {
            return self.set_frequency_outside(channel);
        }
        const KEPT: u32 = 0xC000_0000;
        const IS_TWO: u32 = 1 << 29;
        const FRACTION: u32 = 1 << 28;
        const DIVIDER: u32 = 15;
        const LAST: u8 = 14;
        let frequency = channel.frequency();
        let kept = self.link.read(AR_PHY_SYNTH_CONTROL)? & KEPT;
        let value = if !channel.is_five() {
            let is_last = channel.0 == LAST;
            if self.kind.model == Model::Ar9287 {
                self.link.write_all(shape(is_last))?;
            } else {
                let japan = if is_last { AR_PHY_CCK_TX_CTRL_JAPAN } else { 0 };
                self.link
                    .change(AR_PHY_CCK_TX_CTRL, AR_PHY_CCK_TX_CTRL_JAPAN, japan)?;
            }
            IS_TWO | FRACTION | (frequency * 0x1_0000 / DIVIDER)
        } else {
            // Those that are a multiple of ten or twenty can be made exactly, unless the board does not want.
            let is_whole = self
                .board
                .old
                .as_ref()
                .is_none_or(|own| !own.wants_fraction());
            let step = match frequency {
                _ if !is_whole => None,
                own if own % 20 == 0 => Some(3),
                own if own % 10 == 0 => Some(2),
                _ => None,
            };
            match step {
                Some(step) => {
                    let whole = frequency * (24 >> step) / 60;
                    (whole & 0x1FF) << 17 | ((whole & !0x1FF) * 2) | step << 26
                }
                None => {
                    self.put_slow(AR_AN_SYNTH9, AR_AN_SYNTH9_REFDIVA, 1)?;
                    FRACTION | (frequency * 0x8000 / DIVIDER)
                }
            }
        };
        self.link.write(AR_PHY_SYNTH_CONTROL, kept | value)?;
        self.channel = channel;
        Ok(())
    }

    pub fn wake_signal_old(&mut self) -> Result<(), L::Error> {
        const BASE: u32 = 100;
        let link = &mut self.link;
        let delay = link.read(AR_PHY_RX_DELAY)? & AR_PHY_RX_DELAY_DELAY;
        link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_EN)?;
        link.pause(delay / 10 + BASE)
    }

    pub fn rest_signal_old(&mut self) -> Result<(), L::Error> {
        self.link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_DIS)
    }
}
