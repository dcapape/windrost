//! The part that turns bits into a signal: its numbers at the start, and the channel.

use crate::ini::{heard_gain, sent_gain, start};
use crate::link::Link;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::{Failure, Model, Result};

/// How long is waited for almost everything, in milliseconds.
pub const PATIENCE: u64 = 100;

impl<L: Link> Radio<L> {
    pub fn write_start(&mut self, channel: Channel) -> Result<(), L::Error> {
        let is_five = channel.is_five();
        let start = start(self.kind);
        let link = &mut self.link;
        for (time, parts) in start.parts.iter().enumerate() {
            for rows in parts {
                for [register, value] in rows.each(is_five) {
                    link.write(register, value)?;
                }
            }
            if time == 2 {
                for [register, value] in start.antennas.each(is_five) {
                    link.write(register, value)?;
                }
            }
        }
        self.fix_doubler()?;

        let heard = heard_gain(self.kind, self.board.heard_gain());
        let link = &mut self.link;
        link.write_all(heard.gain)?;
        link.write_all(heard.mixed)?;
        for [register, value] in heard.mixed_bands.each(is_five) {
            link.write(register, value)?;
        }
        for [register, value] in heard.five.each(is_five) {
            link.write(register, value)?;
        }
        let sent = sent_gain(self.kind, self.board.sent_gain())
            .ok_or(Failure::Model(self.board.sent_gain().into()))?;
        for &[register, five, two] in sent {
            link.write(register, if is_five { five } else { two })?;
        }
        if is_five {
            link.write_all(start.fast_clock)?;
        }
        if channel.0 == 14 {
            link.write_all(start.last_channel)?;
        }
        self.correct_start()?;
        self.set_width()?;
        self.set_chains(self.hears, self.speaks)?;
        self.set_power(channel)
    }

    /// What doubles the clock of the radio does not always wake up well.
    fn fix_doubler(&mut self) -> Result<(), L::Error> {
        if !self.kind.is_9300() {
            return Ok(());
        }
        const ON: u32 = AR_PHY_65NM_CH0_RXTX2_SYNTHON_MASK;
        const BOTH: u32 = ON | AR_PHY_65NM_CH0_RXTX2_SYNTHOVR_MASK;
        let link = &mut self.link;
        for chain in 0..3 {
            link.set(AR_PHY_65NM_RXTX2(chain), BOTH)?;
        }
        link.pause(200)?;
        for chain in 0..3 {
            link.clear(AR_PHY_65NM_RXTX2(chain), ON)?;
        }
        link.pause(1)?;
        for chain in 0..3 {
            link.set(AR_PHY_65NM_RXTX2(chain), ON)?;
        }
        link.pause(200)?;
        link.put(
            AR_PHY_65NM_CH0_SYNTH12,
            AR_PHY_65NM_CH0_SYNTH12_VREFMUL3,
            0xF,
        )?;
        for chain in 0..3 {
            link.clear(AR_PHY_65NM_RXTX2(chain), BOTH)?;
        }
        Ok(())
    }

    fn correct_start(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        // Nothing comes in until there is somewhere to put it.
        link.set(AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT)?;
        link.change(
            AR_PCU_MISC_MODE2,
            AR_ADHOC_MCAST_KEYID_ENABLE,
            AR_AGG_WEP_ENABLE_FIX | AR_AGG_WEP_ENABLE | AR_PCU_MISC_MODE2_CFP_IGNORE,
        )?;
        if self.kind.has_bluetooth() {
            link.write(AR_GLB_SWREG_DISCONT_MODE, AR_GLB_SWREG_DISCONT_EN_BT_WLAN)?;
        }
        Ok(())
    }

    /// Channels of 20 MHz.
    fn set_width(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.change(
            AR_PHY_GEN_CTRL,
            AR_PHY_GC_GF_DETECT_EN,
            AR_PHY_GC_HT_EN | AR_PHY_GC_SHORT_GI_40 | AR_PHY_GC_SINGLE_HT_LTF1,
        )?;
        link.write(AR_2040_MODE, 0)?;
        link.write(AR_GTXTO, 25 << AR_GTXTO_TIMEOUT_LIMIT.trailing_zeros())?;
        link.write(AR_CST, 0xF << AR_CST_TIMEOUT_LIMIT.trailing_zeros())
    }

    pub fn set_chains(&mut self, hears: u8, speaks: u8) -> Result<(), L::Error> {
        const SAVES: u8 = 0b011;
        const ALL: u8 = 0b111;
        let link = &mut self.link;
        if self.speaks == 0b101 || self.hears == 0b101 {
            link.set(AR_PHY_ANALOG_SWAP, AR_PHY_SWAP_ALT_CHAIN)?;
        }
        link.write(AR_PHY_RX_CHAINMASK, hears.into())?;
        link.write(AR_PHY_CAL_CHAINMASK, hears.into())?;
        // The answers do not need all of them if the board says that it is too much.
        let answers = if self.board.saves_chains() && speaks == ALL {
            SAVES
        } else {
            speaks
        };
        link.write(AR_SELFGEN_MASK, answers.into())
    }

    pub fn set_mode(&mut self, channel: Channel) -> Result<(), L::Error> {
        let mode = if channel.is_five() {
            AR_PHY_MODE_OFDM | AR_PHY_MODE_DYNAMIC | AR_PHY_MODE_DYN_CCK_DISABLE
        } else {
            AR_PHY_MODE_DYNAMIC
        };
        self.link.write(AR_PHY_MODE, mode)
    }

    /// How the clock of the signal goes with regard to that of the channel.
    pub fn set_slope(&mut self, channel: Channel) -> Result<(), L::Error> {
        const CLOCK: u32 = 0x6400_0000;
        let whole = CLOCK / channel.frequency();
        let (man, exp) = slope(whole);
        self.link.put(AR_PHY_TIMING3, AR_PHY_TIMING3_DSC_MAN, man)?;
        self.link.put(AR_PHY_TIMING3, AR_PHY_TIMING3_DSC_EXP, exp)?;
        // With the short pause between symbols it is nine tenths of it.
        let (man, exp) = slope(9 * whole / 10);
        self.link.put(AR_PHY_SGI_DELTA, AR_PHY_SGI_DSC_MAN, man)?;
        self.link.put(AR_PHY_SGI_DELTA, AR_PHY_SGI_DSC_EXP, exp)
    }

    pub fn set_frequency(&mut self, channel: Channel) -> Result<(), L::Error> {
        const IS_TWO: u32 = 1 << 29;
        const FRACTION: u32 = 1 << 30;
        const LOAD: u32 = 1 << 31;
        let frequency = channel.frequency();
        let is_five = channel.is_five();
        let select = if is_five {
            (frequency * 0x8000 / 15) >> 1
        } else if matches!(self.kind.model, Model::Ar9485 | Model::Ar9565) {
            const DIVIDER: u32 = 120;
            let whole = frequency * 4 / DIVIDER;
            let rest = frequency * 4 % DIVIDER * 0x2_0000 / DIVIDER;
            whole << 17 | rest
        } else {
            frequency * 0x1_0000 / 15
        };
        let link = &mut self.link;
        link.write(AR_PHY_SYNTH_CONTROL, if is_five { 0 } else { IS_TWO })?;
        link.put(
            AR_PHY_65NM_CH0_SYNTH4,
            AR_PHY_SYNTH4_LONG_SHIFT_SELECT(self.kind),
            1,
        )?;
        let value = select << 2 | FRACTION;
        link.write(AR_PHY_65NM_CH0_SYNTH7, value)?;
        link.write(AR_PHY_65NM_CH0_SYNTH7, value | LOAD)?;
        self.channel = channel;
        Ok(())
    }

    /// Waits for the frequency to be right.
    fn wait_for_frequency(&mut self) -> Result<(), L::Error> {
        const BASE: u32 = 100;
        let delay = self.link.read(AR_PHY_RX_DELAY)? & AR_PHY_RX_DELAY_DELAY;
        self.link.pause(delay / 10 + BASE)
    }

    pub fn wake_signal(&mut self) -> Result<(), L::Error> {
        self.link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_EN)?;
        self.wait_for_frequency()
    }

    pub fn rest_signal(&mut self) -> Result<(), L::Error> {
        if self.kind.is_old() {
            return self.rest_signal_old();
        }
        self.link.write(AR_PHY_ACTIVE, AR_PHY_ACTIVE_DIS)
    }

    /// Asks it to leave the radio alone. It may be in the middle of something.
    pub fn take_radio(&mut self) -> Result<bool, L::Error> {
        self.link.write(AR_PHY_RFBUS_REQ, AR_PHY_RFBUS_REQ_EN)?;
        self.link.settles(
            AR_PHY_RFBUS_GRANT,
            AR_PHY_RFBUS_GRANT_EN,
            AR_PHY_RFBUS_GRANT_EN,
            PATIENCE,
        )
    }

    pub fn give_radio_back(&mut self) -> Result<(), L::Error> {
        self.wait_for_frequency()?;
        self.link.write(AR_PHY_RFBUS_REQ, 0)
    }

    /// The chip notices by itself if this part stops for longer than it should.
    pub fn set_watchdog(&mut self) -> Result<(), L::Error> {
        const MILLISECONDS: u32 = 25;
        const COUNT: u32 = 100 * MILLISECONDS / 74;
        let link = &mut self.link;
        let value = link.read(AR_PHY_WATCHDOG_CTL_2)? & AR_PHY_WATCHDOG_CNTL2_MASK;
        link.write(
            AR_PHY_WATCHDOG_CTL_2,
            (value | AR_PHY_WATCHDOG_IRQ_ENABLE) & !AR_PHY_WATCHDOG_RST_ENABLE,
        )?;
        link.write(
            AR_PHY_WATCHDOG_CTL_1,
            AR_PHY_WATCHDOG_NON_IDLE_ENABLE
                | AR_PHY_WATCHDOG_IDLE_MASK
                | AR_PHY_WATCHDOG_NON_IDLE_MASK & COUNT << 2,
        )
    }

    /// Whether it has stopped, and it has to begin again.
    pub fn has_stopped(&mut self) -> Result<bool, L::Error> {
        const RADAR: u32 = 0x0400_0539;
        const NOTHING: u32 = 0x1300_000A;
        const LOST: u32 = 0xB;
        if self.kind.is_old() {
            return self.has_stopped_old();
        }
        let link = &mut self.link;
        if link.read(AR_ISR_S2)? & AR_ISR_S2_BB_WATCHDOG == 0 {
            return Ok(false);
        }
        link.write(AR_ISR_S2, AR_ISR_S2_BB_WATCHDOG)?;
        let status = link.read(AR_PHY_WATCHDOG_STATUS)?;
        link.write(AR_PHY_WATCHDOG_STATUS, status & !AR_PHY_WATCHDOG_STATUS_CLR)?;
        let state =
            (status & AR_PHY_WATCHDOG_RX_OFDM_SM) >> AR_PHY_WATCHDOG_RX_OFDM_SM.trailing_zeros();
        if state == LOST && self.kind.model == Model::Ar9300 && self.kind.revision == 3 {
            self.hangs = true;
        }
        match status {
            RADAR => {
                const USUAL: u32 = -28_i32 as u32;
                link.put(AR_PHY_RADAR_0, AR_PHY_RADAR_0_FIRPWR, 0x7F)?;
                link.pause(1)?;
                link.put(AR_PHY_RADAR_0, AR_PHY_RADAR_0_FIRPWR, USUAL)?;
                Ok(false)
            }
            NOTHING => Ok(false),
            _ => Ok(true),
        }
    }
}

/// As the chip wants it: a number, and how many places it is moved.
pub fn slope(value: u32) -> (u32, u32) {
    const SCALE: i32 = 24;
    let top = 31 - (value | 1).leading_zeros() as i32;
    let exp = 14 - (top - SCALE);
    let shift = SCALE - exp;
    let man = value + (1 << (shift - 1));
    (man >> shift, (exp - 16) as u32)
}
