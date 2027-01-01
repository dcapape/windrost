//! Leaving the chip as new. It is done each time that it goes to another channel, and each time that it
//! stops doing what it should.

use crate::Result;
use crate::ini::start;
use crate::link::Link;
use crate::phy::PATIENCE;
use crate::queue;
use crate::radio::{Channel, Known, Radio};
use crate::registers::*;
use crate::{Failure, Kind};
use wifi::Mac;

const AWAKE: u32 = AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT;

/// Who this computer is, and in which network.
#[derive(Clone, Copy, Default)]
pub struct Place {
    pub mac: Mac,
    pub network: Mac,
    /// The number that the network has given it.
    pub number: u16,
}

fn word(mac: Mac) -> (u32, u32) {
    let [a, b, c, d, e, f] = mac;
    (
        u32::from_le_bytes([a, b, c, d]),
        u32::from_le_bytes([e, f, 0, 0]),
    )
}

impl<L: Link> Radio<L> {
    /// The first time, when nothing is known about how it was left.
    pub fn open(&mut self) -> Result<(), L::Error> {
        if self.kind.is_old() {
            return self.open_old();
        }
        const STAYS_AWAKE: u32 = AR_WA_D3_L1_DISABLE | AR_WA_ASPM_TIMER_BASED_DISABLE;
        self.bus_fixes = self.link.read(AR_WA)? | STAYS_AWAKE;
        self.turn_on()?;
        if self.kind.is_9565() {
            self.bus_fixes |= AR_WA_BIT22;
            self.link.write(AR_WA, self.bus_fixes)?;
        }
        self.wake()?;
        let link = &mut self.link;
        link.set(AR_PCIE_PM_CTRL, AR_PCIE_PM_CTRL_ENA)?;
        link.write(AR_WA, self.bus_fixes)?;
        link.write_all(start(self.kind).bus)?;
        Ok(())
    }

    /// The computer decrypts by itself: the chip has no key.
    pub fn forget_keys(&mut self) -> Result<(), L::Error> {
        const FIRST: u32 = 0x8800;
        const COUNT: u32 = 128;
        const EACH: u32 = 32;
        const KIND: u32 = 5;
        const NONE: u32 = 7;
        for key in 0..COUNT {
            for part in 0..8 {
                let value = if part == KIND { NONE } else { 0 };
                let register = FIRST + key * EACH + part * 4;
                self.link.write(register, value)?;
            }
        }
        Ok(())
    }

    fn turn_on(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.write(AR_WA, self.bus_fixes)?;
        link.pause(10)?;
        link.write(AR_RTC_FORCE_WAKE, AWAKE)?;
        link.write(AR_RTC_RESET, 0)?;
        link.pause(2)?;
        link.write(AR_RTC_RESET, 1)?;
        link.until(AR_RTC_STATUS, AR_RTC_STATUS_M, AR_RTC_STATUS_ON, PATIENCE)?;
        self.begin_again(false)
    }

    /// Empties it. If it was doing something, it has to be emptied whole.
    fn begin_again(&mut self, whole: bool) -> Result<(), L::Error> {
        const LOST: u32 = AR_INTR_SYNC_LOCAL_TIMEOUT | AR_INTR_SYNC_RADM_CPL_TIMEOUT;
        const LONG: u64 = 2000;
        if self.has_mci() {
            self.check_notes()?;
        }
        let link = &mut self.link;
        link.write(AR_WA, self.bus_fixes)?;
        link.pause(10)?;
        link.write(AR_RTC_FORCE_WAKE, AWAKE)?;
        if link.read(AR_INTR_SYNC_CAUSE)? & LOST != 0 {
            link.write(AR_INTR_SYNC_ENABLE, 0)?;
            link.write(AR_RC, AR_RC_HOSTIF)?;
        }
        if self.kind.is_9300() {
            // With something half read of the memory of the computer, it would fail.
            link.set(AR_CFG, AR_CFG_HALT_REQ)?;
            link.settles(AR_CFG, AR_CFG_HALT_ACK, AR_CFG_HALT_ACK, LONG)?;
            link.clear(AR_CFG, AR_CFG_HALT_REQ)?;
        }
        let how = if whole {
            AR_RTC_RC_MAC_WARM | AR_RTC_RC_MAC_COLD
        } else {
            AR_RTC_RC_MAC_WARM
        };
        link.write(AR_RTC_RC, how)?;
        link.pause(50)?;
        link.write(AR_RTC_RC, 0)?;
        link.until(AR_RTC_RC, AR_RTC_RC_M, 0, PATIENCE)?;
        link.write(AR_RC, 0)
    }

    pub fn wake(&mut self) -> Result<(), L::Error> {
        if self.kind.is_old() {
            return self.wake_old();
        }
        const SOON: u64 = 10;
        let link = &mut self.link;
        link.write(AR_WA, self.bus_fixes)?;
        link.pause(10)?;
        if link.read(AR_RTC_STATUS)? & AR_RTC_STATUS_M == AR_RTC_STATUS_SHUTDOWN {
            self.turn_on()?;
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
        if self.has_mci() {
            self.wake_mci()?;
        }
        self.link.clear(AR_STA_ID1, AR_STA_ID1_PWR_SAV)
    }

    /// It is not going to be used for a while.
    pub fn sleep(&mut self) -> Result<(), L::Error> {
        if self.kind.is_old() {
            return self.sleep_old();
        }
        self.is_asleep = true;
        let link = &mut self.link;
        link.set(AR_STA_ID1, AR_STA_ID1_PWR_SAV)?;
        if self.kind.has_bluetooth() {
            link.clear(AR_TIMER_MODE, 0xFF)?;
            link.clear(AR_NDP2_TIMER_MODE, 0xFF)?;
            link.clear(AR_SLP32_INC, 0xF_FFFF)?;
            link.write(AR_MCI_INTERRUPT_RX_MSG_EN, 0)?;
            link.pause(100)?;
        }
        link.clear(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN)?;
        link.pause(100)?;
        link.clear(AR_RTC_RESET, AR_RTC_RESET_EN)?;
        link.pause(2)?;
        link.write(AR_WA, self.bus_fixes & !AR_WA_D3_L1_DISABLE)
    }

    /// The frequency from which all of the others come.
    fn set_clock(&mut self) -> Result<(), L::Error> {
        const USUAL: u32 = 0x2C | 5 << 10;
        const OF_9565: u32 = 0x4_0000;
        let kind = self.kind;
        let link = &mut self.link;
        let has_one_chain = kind.is_9485() || kind.is_9565();
        if has_one_chain {
            for (register, part, value) in [
                (AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_PLL_PWD, 1),
                (AR_CH0_BB_DPLL2, AR_CH0_DPLL2_KD, 0x40),
                (AR_CH0_BB_DPLL2, AR_CH0_DPLL2_KI, 4),
                (AR_CH0_BB_DPLL1, AR_CH0_BB_DPLL1_REFDIV, 5),
                (AR_CH0_BB_DPLL1, AR_CH0_BB_DPLL1_NINI, 0x58),
                (AR_CH0_BB_DPLL1, AR_CH0_BB_DPLL1_NFRAC, 0),
                (AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_OUTDIV, 1),
                (AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_LOCAL_PLL, 1),
                (AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_EN_NEGTRIG, 1),
                (AR_CH0_BB_DPLL3, AR_CH0_BB_DPLL3_PHASE_SHIFT, 6),
                (AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_PLL_PWD, 0),
            ] {
                link.put(register, part, value)?;
            }
            link.pause(1000)?;
        }
        let value = if kind.is_9565() {
            USUAL | OF_9565
        } else {
            USUAL
        };
        link.write(AR_RTC_PLL_CONTROL, value)?;
        if kind.is_9485() {
            link.pause(1000)?;
        }
        link.pause(100)?;
        link.write(AR_RTC_SLEEP_CLK, AR_RTC_FORCE_DERIVED_CLK)
    }

    /// What is known of the channel where it is going, if it stays in one and goes to others.
    pub fn remember(&mut self, channel: Channel) {
        if self.known.channel == channel {
            return;
        }
        let is_kept = |known: &Known| known.channel == channel;
        let new = match self.resting.take_if(|known| is_kept(known)) {
            Some(known) => known,
            None => self.nothing_known(channel),
        };
        let old = core::mem::replace(&mut self.known, new);
        if self.home == Some(old.channel) {
            self.resting = Some(old);
        }
    }

    /// Takes it to a channel, whatever it was doing.
    pub fn go(&mut self, channel: Channel) -> Result<(), L::Error> {
        const LIGHT: u32 = AR_CFG_LED_ASSOC_CTL
            | AR_CFG_LED_MODE_SEL
            | AR_CFG_LED_BLINK_THRESH_SEL
            | AR_CFG_LED_BLINK_SLOW;
        if self.kind.is_old() {
            return self.go_old(channel);
        }
        const PINS_ARE_FREE: u32 = AR_GPIO_JTAG_DISABLE;
        self.wake()?;
        if !self.is_asleep {
            self.take_noise()?;
        }
        self.remember(channel);
        if self.has_mci() {
            self.stop_mci()?;
        }
        let link = &mut self.link;
        let antenna = link.read(AR_DEF_ANTENNA)?.max(1);
        let slow = link.read(AR_STA_ID1)? & AR_STA_ID1_BASE_RATE_11B;
        let light = link.read(AR_CFG_LED)? & LIGHT;
        self.rest_signal()?;

        let link = &mut self.link;
        let works = link.read(AR_Q_TXE)? != 0 || link.read(AR_CR)? & AR_CR_RXE != 0;
        self.begin_again(self.is_asleep || works)?;
        self.wake()?;
        let was_asleep = core::mem::take(&mut self.is_asleep);
        self.set_clock()?;
        self.link.set(AR_GPIO_INPUT_EN_VAL, PINS_ARE_FREE)?;
        self.write_start(channel)?;
        self.set_mode(channel)?;
        if self.has_mci() {
            self.reset_mci(channel, was_asleep)?;
        }
        // Of the frames about the network, what their signature does not cover.
        const COVERED: u32 = 0xC7FF;
        self.link
            .put(AR_AES_MUTE_MASK1, AR_AES_MUTE_MASK1_FC_MGMT, COVERED)?;
        self.set_slope(channel)?;
        self.avoid_spurs(channel)?;
        self.set_board(channel)?;
        self.say_place(slow, antenna)?;
        self.set_frequency(channel)?;
        self.set_queues()?;
        self.never_interrupt()?;
        self.remember_usual()?;
        self.set_priorities()?;
        if let Some((pin, _)) = self.board.switch() {
            self.use_pin(pin, None)?;
        }
        self.set_times(channel)?;
        let link = &mut self.link;
        link.set(AR_STA_ID1, AR_STA_ID1_PRESERVE_SEQNUM)?;
        self.set_memory()?;
        if !self.has_mci() {
            const USUAL: u32 = 8;
            self.link.write(AR_OBS, USUAL)?;
        }
        self.wake_signal()?;
        if !self.calibrate(channel)? {
            return Err(Failure::Silent);
        }
        if self.has_mci() {
            self.end_mci_reset(channel)?;
        }
        self.set_chains(self.hears, self.speaks)?;
        self.link.write(AR_CFG_LED, light | AR_CFG_SCLK_32KHZ)?;
        self.share_antenna()?;
        if self.has_mci() {
            self.check_bluetooth()?;
        }
        self.tell_noise()?;
        self.measure_noise(true)?;
        self.set_watchdog()?;
        if self.hangs {
            self.do_not_begin_again()?;
        }
        Ok(())
    }

    /// Lets frames in, once it is in the channel.
    pub fn listen(&mut self, stays: bool, all: bool) -> Result<(), L::Error> {
        if !self.kind.is_old() {
            self.link.write(AR_CR, 0)?;
        }
        self.link.goes_to(self.channel.is_five(), self.speaks);
        self.link.open()?;
        self.set_filter(all)?;
        self.link.write(AR_MCAST_FIL0, !0)?;
        self.link.write(AR_MCAST_FIL1, !0)?;
        self.begin_ani(stays)?;
        self.link
            .clear(AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT)?;
        self.link.go_on(self.place.mac)
    }

    /// Nothing else goes out nor comes in.
    pub fn quiet(&mut self) -> Result<(), L::Error> {
        const LINES: u32 = AR_MACMISC_DMA_OBS_LINE_8 << 5 | AR_MACMISC_MISC_OBS_BUS_1 << 15;
        const SOON: u64 = 10;
        const ALL: u32 = 0x3FF;
        const HURRIES: u32 = AR_PCU_FORCE_QUIET_COLL | AR_PCU_CLEAR_VMF;
        if self.kind.is_usb {
            // Whoever is inside does it.
            return self.link.quiet();
        }
        let link = &mut self.link;
        link.set(AR_DIAG_SW, AR_DIAG_RX_ABORT | AR_DIAG_RX_DIS)?;
        link.write(AR_RX_FILTER, 0)?;
        link.write(AR_PHY_ERR, 0)?;
        link.write(AR_MACMISC, LINES)?;
        link.write(AR_CR, AR_CR_RXD)?;
        // If it does not stop, it is emptied whole.
        link.settles(AR_CR, AR_CR_RXE, 0, SOON)?;
        link.write(AR_Q_TXD, ALL)?;
        link.set(AR_PCU_MISC, HURRIES)?;
        link.set(AR_DIAG_SW, AR_DIAG_FORCE_CH_IDLE_HIGH)?;
        link.set(AR_D_GBL_IFS_MISC, AR_D_GBL_IFS_MISC_IGNORE_BACKOFF)?;
        for number in 0..queue::COUNT {
            link.settles(AR_QSTS(number as u32), AR_Q_STS_PEND_FR_CNT, 0, SOON)?;
        }
        link.settles(AR_Q_TXE, ALL, 0, SOON)?;
        link.clear(AR_PCU_MISC, HURRIES)?;
        link.clear(AR_DIAG_SW, AR_DIAG_FORCE_CH_IDLE_HIGH)?;
        link.clear(AR_D_GBL_IFS_MISC, AR_D_GBL_IFS_MISC_IGNORE_BACKOFF)?;
        link.write(AR_Q_TXD, 0)
    }

    /// Which frames it wants: those for here and for everyone, and the beacons of its network, or those of
    /// all of them.
    pub fn set_filter(&mut self, all: bool) -> Result<(), L::Error> {
        const FOR_HERE: u32 = 1 << 0;
        const FOR_SOME: u32 = 1 << 1;
        const FOR_EVERYONE: u32 = 1 << 2;
        const BEACONS: u32 = 1 << 4;
        const ITS_BEACONS: u32 = 1 << 9;
        const SKIPS: u32 = 1 << 10;
        const WRAPPED: u32 = 1 << 19;
        let beacons = if all { BEACONS } else { ITS_BEACONS };
        let wrapped = if self.kind.has_bluetooth() {
            WRAPPED
        } else {
            0
        };
        let link = &mut self.link;
        link.write(
            AR_RX_FILTER,
            FOR_HERE | FOR_SOME | FOR_EVERYONE | SKIPS | beacons | wrapped,
        )?;
        link.write(AR_PHY_ERR, 0)?;
        link.clear(AR_RXCFG, AR_RXCFG_ZLFDMA)
    }

    pub fn say_place(&mut self, slow: u32, antenna: u32) -> Result<(), L::Error> {
        const KEPT: u32 = AR_STA_ID1_SADH_MASK;
        const USUAL: u32 =
            AR_STA_ID1_RTS_USE_DEF | AR_STA_ID1_CRPT_MIC_ENABLE | AR_STA_ID1_MCAST_KSRCH;
        const STRENGTH: u32 = 0x700;
        let link = &mut self.link;
        link.change(AR_STA_ID1, !KEPT, slow | USUAL)?;
        self.introduce()?;
        self.say_network()?;
        let link = &mut self.link;
        link.write(AR_DEF_ANTENNA, antenna)?;
        link.write(AR_ISR, !0)?;
        link.write(AR_RSSI_THR, STRENGTH)?;
        link.clear(AR_CFG, AR_CFG_AP_ADHOC_INDICATION)?;
        link.change(
            AR_STA_ID1,
            AR_STA_ID1_STA_AP | AR_STA_ID1_ADHOC,
            AR_STA_ID1_KSRCH_MODE,
        )
    }

    fn introduce(&mut self) -> Result<(), L::Error> {
        let (first, last) = word(self.place.mac);
        let link = &mut self.link;
        link.write(AR_STA_ID0, first)?;
        link.change(AR_STA_ID1, AR_STA_ID1_SADH_MASK, last)?;
        // All of its bits count.
        link.write(AR_BSSMSKL, !0)?;
        link.write(AR_BSSMSKU, 0xFFFF)
    }

    pub fn say_network(&mut self) -> Result<(), L::Error> {
        let (first, last) = word(self.place.network);
        let number = u32::from(self.place.number & 0x3FFF);
        self.link.write(AR_BSS_ID0, first)?;
        self.link.write(AR_BSS_ID1, last | number << 16)
    }

    /// Whoever uses it looks now and then.
    fn never_interrupt(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.write(AR_IER, AR_IER_DISABLE)?;
        link.write(AR_IMR, 0)?;
        link.write(AR_IMR_S2, 0)?;
        link.write(AR_INTR_SYNC_CAUSE, !0)?;
        for register in [
            AR_INTR_ASYNC_ENABLE,
            AR_INTR_ASYNC_MASK,
            AR_INTR_SYNC_ENABLE,
            AR_INTR_SYNC_MASK,
            AR_INTR_PRIO_ASYNC_ENABLE,
            AR_INTR_PRIO_ASYNC_MASK,
            AR_INTR_PRIO_SYNC_ENABLE,
            AR_INTR_PRIO_SYNC_MASK,
        ] {
            link.write(register, 0)?;
        }
        Ok(())
    }

    /// Where the priority is in the frames that have one.
    pub fn set_priorities(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.write(AR_MIC_QOS_CONTROL, 0x100AA)?;
        link.write(AR_MIC_QOS_SELECT, 0x3210)?;
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        link.write(
            AR_QOS_NO_ACK,
            part(AR_QOS_NO_ACK_TWO_BIT, 2) | part(AR_QOS_NO_ACK_BIT_OFF, 5),
        )?;
        link.write(AR_TXOP_X, AR_TXOP_X_VAL)?;
        for register in [AR_TXOP_0_3, AR_TXOP_4_7, AR_TXOP_8_11, AR_TXOP_12_15] {
            link.write(register, !0)?;
        }
        Ok(())
    }

    /// How long it waits before it speaks, and for an answer.
    pub fn set_times(&mut self, channel: Channel) -> Result<(), L::Error> {
        const ENABLED: u32 = AR_PCU_MIC_NEW_LOC_ENA | AR_PCU_ALWAYS_PERFORM_KEYSEARCH;
        /// With the queue in between, everything takes longer.
        const LATE: u32 = 363;
        const DELAYS: u32 = 0x12E0_0000;
        let clock = self.clock();
        let has_queue_between = self.kind.has_queue_between();
        let enabled = if self.kind.is_old() {
            AR_PCU_MIC_NEW_LOC_ENA
        } else {
            ENABLED
        };
        let slot = u32::from(self.slot);
        let pause = if channel.is_five() { 16 } else { 10 };
        let link = &mut self.link;
        link.set(AR_PCU_MISC, enabled)?;
        let after_bad = if has_queue_between {
            LATE
        } else {
            link.read(AR_D_GBL_IFS_EIFS)? / clock
        };
        // In 2.4 GHz some take longer to answer than they should.
        let (answer, permission) = if channel.is_five() {
            (slot + pause, slot + pause)
        } else {
            (64, 48)
        };
        link.write(AR_D_GBL_IFS_SIFS, (pause - 2) * clock)?;
        link.write(AR_D_GBL_IFS_SLOT, slot * clock)?;
        link.put(AR_TIME_OUT, AR_TIME_OUT_ACK, answer * clock)?;
        link.put(AR_TIME_OUT, AR_TIME_OUT_CTS, permission * clock)?;
        link.write(AR_D_GBL_IFS_EIFS, after_bad * clock)?;
        if has_queue_between {
            const ALL: u32 = 0x1FFF_C000;
            link.change(AR_USEC, ALL, DELAYS & ALL)?;
        }
        link.put(AR_USEC, AR_USEC_USEC, clock - 1)
    }

    /// The time between two turns to speak, in microseconds.
    pub fn set_slot(&mut self, slot: u8) -> Result<(), L::Error> {
        self.slot = slot;
        self.set_times(self.channel)
    }

    /// How it reads and writes the memory that it shares.
    fn set_memory(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.change(AR_TXCFG, AR_TXCFG_DMASZ_MASK, AR_TXCFG_DMASZ_128B)?;
        link.change(AR_RXCFG, AR_RXCFG_DMASZ_MASK, AR_RXCFG_DMASZ_128B)?;
        link.write(AR_RXFIFO_CFG, 0x200)?;
        link.put(AR_RXBP_THRESH, AR_RXBP_THRESH_HP, 1)?;
        link.put(AR_RXBP_THRESH, AR_RXBP_THRESH_LP, 1)?;
        link.write(AR_PCU_TXBUF_CTRL, AR_PCU_TXBUF_CTRL_USABLE_SIZE)?;
        link.prepare()
    }

    fn do_not_begin_again(&mut self) -> Result<(), L::Error> {
        self.link.clear(AR_PHY_RESTART, AR_PHY_RESTART_ENA)
    }

    pub fn set_queues(&mut self) -> Result<(), L::Error> {
        for number in 0..AR_NUM_DCU {
            self.link.write(AR_DQCUMASK(number), 1 << number)?;
        }
        for number in 0..queue::COUNT {
            self.set_queue(number as u32)?;
        }
        Ok(())
    }

    /// How a queue waits for its turn.
    pub fn set_queue(&mut self, number: u32) -> Result<(), L::Error> {
        const TRIES: u32 = 32;
        const FIRST_TRIES: u32 = 10;
        const HOW: u32 = AR_D_MISC_CW_BKOFF_EN | AR_D_MISC_FRAG_WAIT_EN | 2;
        let wait = self.waits[number as usize];
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        let link = &mut self.link;
        link.write(
            AR_DLCL_IFS(number),
            part(AR_D_LCL_IFS_CWMIN, wait.least.into())
                | part(AR_D_LCL_IFS_CWMAX, wait.longest.into())
                | part(AR_D_LCL_IFS_AIFS, wait.slots.into()),
        )?;
        link.write(
            AR_DRETRY_LIMIT(number),
            part(AR_D_RETRY_LIMIT_STA_SH, TRIES)
                | part(AR_D_RETRY_LIMIT_STA_LG, TRIES)
                | part(AR_D_RETRY_LIMIT_FR_SH, FIRST_TRIES),
        )?;
        link.write(AR_QMISC(number), AR_Q_MISC_DCU_EARLY_TERM_REQ)?;
        link.write(AR_DMISC(number), HOW)?;
        let most = u32::from(wait.most) * 32;
        let enabled = if most != 0 { AR_D_CHNTIME_EN } else { 0 };
        link.write(AR_DCHNTIME(number), part(AR_D_CHNTIME_DUR, most) | enabled)?;
        if self.kind.is_old() {
            return Ok(());
        }
        link.write(AR_Q_DESC_CRCCHK, AR_Q_DESC_CRCCHK_EN)
    }

    /// Whether it has stopped answering, or it does not wake up.
    pub fn is_dead(&mut self) -> Result<bool, L::Error> {
        Ok(self.link.read(AR_CFG)? == ASLEEP)
    }

    pub fn identify(&mut self) -> Result<Kind, L::Error> {
        let value = self.link.read(AR_SREV)?;
        Kind::of(value).ok_or(Failure::Model(value))
    }
}

/// What a register says when the part where it is sleeps.
pub const ASLEEP: u32 = 0xDEAD_BEEF;
