//! Leaving an older chip as new: the order of the steps, and where each thing is, are others.

use super::ini::BUS;
use super::registers::*;
use crate::link::Link;
use crate::phy::PATIENCE;
use crate::radio::{Channel, Radio};
use crate::{Failure, Model, Result};

const AWAKE: u32 = AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT;

/// How it is emptied.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// As when it is given power.
    Power,
    Whole,
    Light,
}

impl<L: Link> Radio<L> {
    /// How many times its clock goes in a microsecond.
    pub fn clock(&self) -> u32 {
        const USUAL: u32 = 44;
        const FAST: u32 = 117;
        const IN_FIVE: u32 = 40;
        if self.kind.has_queue_between() {
            FAST
        } else if self.kind.has_radio_outside() && self.channel.is_five() {
            IN_FIVE
        } else {
            USUAL
        }
    }

    pub fn open_old(&mut self) -> Result<(), L::Error> {
        self.turn_on_old()?;
        self.wake_old()?;
        if self.kind.is_9285() {
            const IS_LATER: u32 = 1;
            if self.link.read(AR_AN_SYNTH9)? & 7 == IS_LATER {
                self.kind.revision = crate::Kind::LATER_9285;
            }
        }
        if self.kind.is_9271() {
            return Ok(());
        }
        if self.kind.has_radio_outside() {
            return self.open_bus_outside();
        }
        if !self.kind.is_express {
            return Ok(());
        }
        const OF_9285: u32 = 0x004A_050B;
        const OF_9280: u32 = 0x0040_073B;
        let fixes = if self.kind.model == Model::Ar9280 {
            OF_9280 & !AR_WA_D3_L1_DISABLE
        } else {
            OF_9285 & !AR_WA_D3_L1_DISABLE | AR_WA_BIT6 | AR_WA_BIT7
        };
        let later = if self.kind.is_9285e() { AR_WA_BIT23 } else { 0 };
        let link = &mut self.link;
        link.write_all(BUS)?;
        link.pause(1000)?;
        link.write(AR_WA, fixes | later)?;
        link.set(AR_PCIE_PM_CTRL, AR_PCIE_PM_CTRL_ENA)
    }

    fn turn_on_old(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.write(AR_RTC_FORCE_WAKE, AWAKE)?;
        link.write(AR_RC, AR_RC_AHB)?;
        link.write(AR_RTC_RESET, 0)?;
        link.pause(2)?;
        link.write(AR_RC, 0)?;
        link.write(AR_RTC_RESET, 1)?;
        link.until(AR_RTC_STATUS, AR_RTC_STATUS_M, AR_RTC_STATUS_ON, PATIENCE)?;
        self.empty_old(How::Light)
    }

    fn empty_old(&mut self, how: How) -> Result<(), L::Error> {
        const LOST: u32 = AR_INTR_SYNC_LOCAL_TIMEOUT | AR_INTR_SYNC_RADM_CPL_TIMEOUT;
        let link = &mut self.link;
        link.write(AR_RTC_FORCE_WAKE, AWAKE)?;
        if link.read(AR_INTR_SYNC_CAUSE)? & LOST != 0 {
            link.write(AR_INTR_SYNC_ENABLE, 0)?;
            link.write(AR_RC, AR_RC_AHB | AR_RC_HOSTIF)?;
        } else {
            link.write(AR_RC, AR_RC_AHB)?;
        }
        let what = match how {
            How::Light => AR_RTC_RC_MAC_WARM,
            _ => AR_RTC_RC_MAC_WARM | AR_RTC_RC_MAC_COLD,
        };
        link.write(AR_RTC_RC, what)?;
        link.pause(100)?;
        link.write(AR_RTC_RC, 0)?;
        link.until(AR_RTC_RC, AR_RTC_RC_M, 0, PATIENCE)?;
        link.write(AR_RC, 0)
    }

    pub fn wake_old(&mut self) -> Result<(), L::Error> {
        const SOON: u64 = 10;
        if self.link.read(AR_RTC_STATUS)? & AR_RTC_STATUS_M == AR_RTC_STATUS_SHUTDOWN {
            self.turn_on_old()?;
            self.set_clock_old(None)?;
        }
        let link = &mut self.link;
        let start = link.now();
        loop {
            link.set(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN)?;
            link.pause(50)?;
            if link.read(AR_RTC_STATUS)? & AR_RTC_STATUS_M == AR_RTC_STATUS_ON {
                break;
            }
            if link.now().saturating_sub(start) > SOON {
                return Err(Failure::Silent);
            }
        }
        link.clear(AR_STA_ID1, AR_STA_ID1_PWR_SAV)
    }

    pub fn sleep_old(&mut self) -> Result<(), L::Error> {
        self.is_asleep = true;
        let has_reset = !self.kind.is_9271() && !self.kind.is_5416();
        let link = &mut self.link;
        link.set(AR_STA_ID1, AR_STA_ID1_PWR_SAV)?;
        link.clear(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN)?;
        link.write(AR_RC, AR_RC_AHB | AR_RC_HOSTIF)?;
        if has_reset {
            link.clear(AR_RTC_RESET, AR_RTC_RESET_EN)?;
        }
        link.pause(2)
    }

    /// The frequency from which all of the others come.
    fn set_clock_old(&mut self, channel: Option<Channel>) -> Result<(), L::Error> {
        const USUAL: u32 = 0x2C | 5 << 10;
        const OF_9271: u32 = 0x5_0040;
        let is_9271 = self.kind.is_9271();
        let value = if self.kind.has_radio_outside() {
            self.clock_word_outside(channel)
        } else {
            USUAL
        };
        let link = &mut self.link;
        link.write(AR_RTC_PLL_CONTROL, value)?;
        if is_9271 {
            link.pause(500)?;
            link.write(OF_9271, 0x304)?;
        }
        link.pause(100)?;
        link.write(AR_RTC_SLEEP_CLK, AR_RTC_FORCE_DERIVED_CLK)
    }

    /// The first time, the AR9271 has the radio still, and later the rest, while it is emptied.
    fn hold_9271(&mut self, what: u32) -> Result<(), L::Error> {
        if !self.kind.is_9271() || !self.is_asleep {
            return Ok(());
        }
        self.link.write(AR9271_RESET_POWER_DOWN_CONTROL, what)?;
        self.link.pause(50)
    }

    /// Takes it to a channel, whatever it was doing.
    pub fn go_old(&mut self, channel: Channel) -> Result<(), L::Error> {
        const LIGHT: u32 = AR_CFG_LED_ASSOC_CTL
            | AR_CFG_LED_MODE_SEL
            | AR_CFG_LED_BLINK_THRESH_SEL
            | AR_CFG_LED_BLINK_SLOW;
        self.wake_old()?;
        if !self.is_asleep {
            self.take_noise()?;
        }
        self.remember(channel);
        let link = &mut self.link;
        let antenna = link.read(AR_DEF_ANTENNA)?.max(1);
        let slow = link.read(AR_STA_ID1)? & AR_STA_ID1_BASE_RATE_11B;
        let light = link.read(AR_CFG_LED)? & LIGHT;
        self.rest_signal_old()?;

        self.hold_9271(AR9271_RADIO_RF_RST)?;
        let link = &mut self.link;
        let works = link.read(AR_Q_TXE)? != 0 || link.read(AR_CR)? & AR_CR_RXE != 0;
        let how = match self.kind.model {
            Model::Ar9280 if self.board.old.as_ref().is_some_and(|own| own.is_open()) => How::Power,
            Model::Ar9280 => How::Whole,
            _ if self.is_asleep || works => How::Whole,
            _ => How::Light,
        };
        if how == How::Power {
            self.turn_on_old()?;
        } else {
            self.empty_old(how)?;
        }
        self.wake_old()?;
        self.set_clock_old(Some(channel))?;
        self.hold_9271(AR9271_GATE_MAC_CTL)?;
        self.is_asleep = false;

        let is_outside = self.kind.has_radio_outside();
        if !is_outside {
            self.link.set(AR_GPIO_INPUT_EN_VAL, AR_GPIO_JTAG_DISABLE)?;
        }
        let has_queue_between = self.kind.has_queue_between();
        let link = &mut self.link;
        if has_queue_between {
            const HOW: u32 = AR_MAC_PCU_ASYNC_FIFO_REG3;
            link.set(HOW, AR_MAC_PCU_ASYNC_FIFO_REG3_DATAPATH_SEL)?;
            link.set(AR_PHY_MODE, AR_PHY_MODE_ASYNCFIFO)?;
            link.clear(HOW, AR_MAC_PCU_ASYNC_FIFO_REG3_SOFT_RESET)?;
            link.set(HOW, AR_MAC_PCU_ASYNC_FIFO_REG3_SOFT_RESET)?;
        }
        self.write_start_old(channel)?;
        self.set_mode_old(channel)?;
        // Of the frames about the network, what their signature does not cover.
        const COVERED: u32 = 0xC7FF;
        if !is_outside {
            self.link
                .put(AR_AES_MUTE_MASK1, AR_AES_MUTE_MASK1_FC_MGMT, COVERED)?;
        } else if !self.kind.is_5416() {
            // It does not know how to encrypt them, and must not touch them.
            self.link.change(
                AR_PCU_MISC_MODE2,
                AR_PCU_MISC_MODE2_MGMT_CRYPTO_ENABLE,
                AR_PCU_MISC_MODE2_NO_CRYPTO_FOR_NON_DATA_PKT,
            )?;
        }
        self.set_slope_old(channel)?;
        self.avoid_spurs_old(channel)?;
        self.set_board_old(channel)?;
        self.say_place(slow, antenna)?;
        self.set_frequency_old(channel)?;
        self.set_queues()?;
        self.set_interrupts_old()?;
        self.remember_usual()?;
        self.set_priorities()?;
        if let Some((pin, _)) = self.board.switch() {
            self.use_pin(pin, None)?;
        }
        self.set_times(channel)?;
        let link = &mut self.link;
        if has_queue_between {
            link.set(
                AR_MAC_PCU_LOGIC_ANALYZER,
                AR_MAC_PCU_LOGIC_ANALYZER_DISBUG20768,
            )?;
            link.put(
                AR_AHB_MODE,
                AR_AHB_CUSTOM_BURST_EN,
                AR_AHB_CUSTOM_BURST_ASYNC_FIFO_VAL,
            )?;
            link.set(AR_PCU_MISC_MODE2, AR_PCU_MISC_MODE2_ENABLE_AGGWEP)?;
        }
        link.set(AR_STA_ID1, AR_STA_ID1_PRESERVE_SEQNUM)?;
        self.set_memory_old()?;
        let link = &mut self.link;
        link.write(AR_OBS, 8)?;
        if self.kind.is_usb {
            const RARELY: u32 = 500;
            const FIRST: u32 = 2000;
            self.link.put(AR_RIMT, AR_RIMT_LAST, RARELY)?;
            self.link.put(AR_RIMT, AR_RIMT_FIRST, FIRST)?;
        }
        self.wake_signal_old()?;
        if !self.calibrate_old()? {
            return Err(Failure::Silent);
        }
        self.link.write(AR_CFG_LED, light | AR_CFG_SCLK_32KHZ)?;
        if self.kind.is_usb {
            // The computer that they have inside keeps things the other way round: the frames, or what is
            // said of them.
            let turned = if self.kind.is_9271() {
                AR_CFG_SWRB | AR_CFG_SWTB
            } else {
                AR_CFG_SWRD | AR_CFG_SWTD
            };
            self.link.write(AR_CFG, turned)?;
        }
        Ok(())
    }

    /// In those of USB whoever is inside has to be told of everything. In the others, whoever uses them looks
    /// now and then.
    fn set_interrupts_old(&mut self) -> Result<(), L::Error> {
        const QUEUES: u32 = 0xF;
        const WANTED: u32 = AR_IMR_TXERR
            | AR_IMR_TXURN
            | AR_IMR_RXERR
            | AR_IMR_RXORN
            | AR_IMR_BCNMISC
            | AR_IMR_RXINTM
            | AR_IMR_RXMINTR
            | AR_IMR_TXOK;
        let is_usb = self.kind.is_usb;
        let link = &mut self.link;
        if !is_usb {
            link.write(AR_IER, 0)?;
        }
        let (wanted, late, sync) = if is_usb {
            (WANTED, AR_IMR_S2_GTT, AR_INTR_SYNC_DEFAULT)
        } else {
            (0, 0, 0)
        };
        if is_usb {
            // When something has gone out, and when a queue is left empty.
            link.write(AR_IMR_S0, QUEUES << 16)?;
            link.write(AR_IMR_S1, QUEUES << 16)?;
        }
        link.write(AR_IMR, wanted)?;
        link.write(AR_IMR_S2, late)?;
        link.write(AR_INTR_SYNC_CAUSE, !0)?;
        link.write(AR_INTR_SYNC_ENABLE, sync)?;
        link.write(AR_INTR_SYNC_MASK, 0)
    }

    /// How it reads and writes the memory that it shares.
    fn set_memory_old(&mut self) -> Result<(), L::Error> {
        const EACH: u32 = 64;
        let is_small = self.kind.has_small_board();
        // How much of a frame it has to have before it starts to send it.
        let start = if is_small { 256 } else { 512 } / EACH;
        let link = &mut self.link;
        link.set(AR_AHB_MODE, AR_AHB_PREFETCH_RD_EN)?;
        link.change(AR_TXCFG, AR_TXCFG_DMASZ_MASK, AR_TXCFG_DMASZ_128B)?;
        link.put(AR_TXCFG, AR_FTRIG, start)?;
        link.change(AR_RXCFG, AR_RXCFG_DMASZ_MASK, AR_RXCFG_DMASZ_128B)?;
        link.write(AR_RXFIFO_CFG, 0x200)?;
        if !self.kind.is_9271() {
            let size = if is_small {
                AR_9285_PCU_TXBUF_CTRL_USABLE_SIZE
            } else {
                AR_PCU_TXBUF_CTRL_USABLE_SIZE
            };
            self.link.write(AR_PCU_TXBUF_CTRL, size)?;
        }
        self.link.prepare()
    }

    /// Whether it does nothing more. The AR9280 and those before it stop now and then without saying so.
    pub fn has_stopped_old(&mut self) -> Result<bool, L::Error> {
        if !self.kind.has_whole_board() || self.kind.is_usb {
            return Ok(false);
        }
        const TIMES: u32 = 50;
        let link = &mut self.link;
        let first = link.read(AR_OBS_BUS_1)?;
        for _ in 0..TIMES {
            let now = link.read(AR_OBS_BUS_1)?;
            if now != first {
                return Ok(false);
            }
            link.pause(1)?;
        }
        let is_waiting = first & 0x7E7F_FFEF == 0x0070_2400;
        let is_lost = matches!(first & 0x7E00_0B00, 0x1E00_0000 | 0x5200_0B00 | 0x1800_0B00);
        Ok(is_waiting || is_lost)
    }
}
