//! Sharing the antenna with Bluetooth. In the AR9462 and the AR9565 it is in the same chip, and both sides
//! send messages to each other; the AR9485 has three wires for it.
//!
//! What Bluetooth is doing is not looked at: each one always has the same priority, and that is enough for
//! both to work, but not for it to be the best in each moment.

use crate::Result;
use crate::link::Link;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::reset::ASLEEP;

/// How many long messages can be waiting to be read.
pub const NOTES: u32 = 16;

pub struct Mci {
    pub is_on: bool,
    /// Bluetooth answers.
    is_awake: bool,
    is_ready: bool,
    /// The next long message to read.
    next: u32,
    is_two: bool,
    /// Bluetooth does not know yet in which band this is.
    says_band: bool,
    knows_version: bool,
    asked: u32,
    ended: u32,
    recovered: u64,
}

/// The short messages.
mod message {
    pub const WAKING: u8 = 0x70;
    pub const NOTE: u8 = 0x80;
    pub const TAKES_ANTENNA: u8 = 0x98;
    pub const GIVES_ANTENNA: u8 = 0x9C;
    pub const SLEEPING: u8 = 0xA0;
    pub const WAKE: u8 = 0xC0;
    pub const RESET: u8 = 0xFF;
}

/// The long ones. Those that find something out of the radio need the other one to be quiet.
mod note {
    pub const ITS_REQUEST: u8 = 0;
    pub const ITS_PERMISSION: u8 = 1;
    pub const ITS_END: u8 = 2;
    pub const REQUEST: u8 = 3;
    pub const PERMISSION: u8 = 4;
    pub const END: u8 = 5;
    pub const TALK: u8 = 0x0C;
    pub const NOTHING: u8 = 0xFE;
}

/// What is said in a talk.
mod talk {
    pub const ASKS_VERSION: u8 = 0;
    pub const VERSION: u8 = 1;
    pub const ASKS_STATE: u8 = 2;
    pub const MAY_TALK: u8 = 3;
    pub const CHANNELS: u8 = 4;
    pub const CHANGES: u8 = 7;
}

impl Mci {
    pub fn new() -> Self {
        Self {
            is_on: false,
            is_awake: false,
            is_ready: false,
            next: 0,
            is_two: true,
            says_band: true,
            knows_version: false,
            asked: 0,
            ended: 0,
            recovered: 0,
        }
    }
}

const HEARD: u32 = AR_MCI_INTERRUPT_RX_MSG_RAW;
const DONE: u32 = AR_MCI_INTERRUPT_RAW;

fn talk(what: u8, rest: [u8; 6]) -> [u32; 4] {
    let [a, b, c, d, e, f] = rest;
    [
        0,
        u32::from_le_bytes([note::TALK, what, a, b]),
        u32::from_le_bytes([c, d, e, f]),
        0,
    ]
}

impl<L: Link> Radio<L> {
    /// Waits for something to happen, and takes note that it has been seen.
    fn has_happened(&mut self, register: u32, bit: u32, patience: u64) -> Result<bool, L::Error> {
        let link = &mut self.link;
        if !link.settles(register, bit, bit, patience)? {
            return Ok(false);
        }
        link.write(register, bit)?;
        if register == HEARD {
            const SLEEP: u32 =
                AR_MCI_INTERRUPT_RX_MSG_SYS_SLEEPING | AR_MCI_INTERRUPT_RX_MSG_SYS_WAKING;
            if bit & SLEEP != 0 {
                link.write(DONE, AR_MCI_INTERRUPT_REMOTE_SLEEP_UPDATE)?;
            }
            link.write(DONE, AR_MCI_INTERRUPT_RX_MSG)?;
        }
        Ok(true)
    }

    /// Whether it has gone.
    fn tell(&mut self, what: u8, size: u32, data: &[u32]) -> Result<bool, L::Error> {
        const HAS_NO_TIME: [u8; 3] = [message::WAKE, message::WAKING, message::SLEEPING];
        let link = &mut self.link;
        let how = link.read(AR_BTCOEX_CTRL)?;
        if how == ASLEEP || how & AR_BTCOEX_CTRL_MCI_MODE_EN == 0 {
            return Ok(false);
        }
        link.write(
            DONE,
            AR_MCI_INTERRUPT_SW_MSG_DONE | AR_MCI_INTERRUPT_MSG_FAIL_MASK,
        )?;
        for (register, &word) in (AR_MCI_TX_PAYLOAD0..).step_by(4).zip(data) {
            link.write(register, word)?;
        }
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        link.write(
            AR_MCI_COMMAND0,
            part(
                AR_MCI_COMMAND0_DISABLE_TIMESTAMP,
                HAS_NO_TIME.contains(&what).into(),
            ) | part(AR_MCI_COMMAND0_LEN, size)
                | part(AR_MCI_COMMAND0_HEADER, what.into()),
        )?;
        self.has_happened(DONE, AR_MCI_INTERRUPT_SW_MSG_DONE, 1)
    }

    fn tell_note(&mut self, note: [u32; 4]) -> Result<bool, L::Error> {
        self.tell(message::NOTE, 16, &note)
    }

    fn talk(&mut self, what: u8, rest: [u8; 6]) -> Result<bool, L::Error> {
        if !self.mci.is_awake {
            return Ok(false);
        }
        self.tell_note(talk(what, rest))
    }

    fn tell_reset(&mut self) -> Result<(), L::Error> {
        self.tell(message::RESET, 16, &[!0, !0, !0, 0xFFFF_FF00])?;
        self.link.pause(5)
    }

    fn give_antenna(&mut self) -> Result<(), L::Error> {
        self.tell(message::GIVES_ANTENNA, 1, &[0])?;
        self.link.pause(5)
    }

    fn take_antenna(&mut self) -> Result<(), L::Error> {
        self.tell(message::TAKES_ANTENNA, 1, &[0x7000_0000])?;
        self.link.pause(5)
    }

    fn is_bluetooth_asleep(&mut self) -> Result<bool, L::Error> {
        Ok(self.link.read(AR_MCI_RX_STATUS)? & AR_MCI_RX_REMOTE_SLEEP != 0)
    }

    /// Before the part that has the messages is emptied. If some have been lost, it does not matter.
    pub fn check_notes(&mut self) -> Result<(), L::Error> {
        let next = self.link.get(AR_MCI_GPM_1, AR_MCI_GPM_WRITE_PTR)?;
        if self.mci.next != next {
            self.mci.next = 0;
        }
        Ok(())
    }

    /// The next long message, if there is one.
    fn next_note(&mut self) -> Result<Option<[u32; 4]>, L::Error> {
        self.link.write(HEARD, AR_MCI_INTERRUPT_RX_MSG_GPM)?;
        let end = self.link.get(AR_MCI_GPM_1, AR_MCI_GPM_WRITE_PTR)?;
        let end = if end >= NOTES { 0 } else { end };
        for _ in 0..NOTES {
            let own = self.mci.next;
            if own == end {
                break;
            }
            self.mci.next = (own + 1) % NOTES;
            let note = self.link.take_note(own);
            if note[1] as u8 != note::NOTHING {
                return Ok(Some(note));
            }
        }
        Ok(None)
    }

    /// What Bluetooth says that does not have to do with being quiet.
    fn hear_talk(&mut self, note: [u32; 4]) -> Result<(), L::Error> {
        const OWN: [u8; 6] = [3, 0, 0, 0, 0, 0];
        let [kind, what, ..] = note[1].to_le_bytes();
        if kind != note::TALK {
            return Ok(());
        }
        match what {
            talk::ASKS_VERSION => {
                self.talk(talk::VERSION, OWN)?;
            }
            talk::VERSION => self.mci.knows_version = true,
            talk::ASKS_STATE => self.say_channels()?,
            _ => {}
        }
        Ok(())
    }

    /// Which of the channels of Bluetooth are free of this network. The others it will not use, if it can
    /// avoid it.
    pub fn say_channels(&mut self) -> Result<(), L::Error> {
        /// Bluetooth has 79, of one megahertz each, and this takes 20 and something more on each side.
        const COUNT: i32 = 79;
        const HALF: i32 = 10 + 7;
        let mut free: u128 = (1 << COUNT) - 1;
        if let Some(home) = self.home
            && !home.is_five()
        {
            let middle = home.frequency() as i32 - 2402;
            for channel in (middle - HALF).max(0)..(middle + HALF).min(COUNT - 1) {
                free &= !(1 << channel);
            }
        }
        // The map starts in the middle of a word.
        let kind = u32::from_le_bytes([note::TALK, talk::CHANNELS, 0, 0]);
        let free = free << 16;
        let note = [
            0,
            free as u32 | kind,
            (free >> 32) as u32,
            (free >> 64) as u32,
        ];
        if self.mci.is_awake {
            self.tell_note(note)?;
        }
        Ok(())
    }

    fn say_band(&mut self) -> Result<(), L::Error> {
        /// What it has to look at only while both are in the same band.
        const TOGETHER: u16 = 0x40E;
        const SETS: u8 = 1;
        const CLEARS: u8 = 2;
        if !self.mci.says_band {
            return Ok(());
        }
        let [a, b] = TOGETHER.to_le_bytes();
        let how = if self.mci.is_two { SETS } else { CLEARS };
        if self.talk(talk::CHANGES, [a, b, 0, 0, how, 0])? {
            self.mci.says_band = false;
        }
        Ok(())
    }

    /// Who has the antenna, according to the band.
    fn share_by_band(&mut self) -> Result<(), L::Error> {
        const ITS: u32 = AR_BTCOEX_CTRL_BT_OWN_SPDT_CTRL;
        if self.mci.is_two {
            self.say_band()?;
            self.give_antenna()?;
            let link = &mut self.link;
            link.clear(AR_MCI_TX_CTRL, AR_MCI_TX_CTRL_DISABLE_LNA_UPDATE)?;
            link.clear(AR_PHY_GLB_CONTROL, ITS)?;
            self.look_ahead(true)?;
            // Its answers go out through the antenna that is not shared.
            if self.kind.is_9462() && self.speaks & 0b10 != 0 {
                self.link.write(AR_SELFGEN_MASK, 0b10)?;
            }
        } else {
            self.take_antenna()?;
            let link = &mut self.link;
            link.set(AR_MCI_TX_CTRL, AR_MCI_TX_CTRL_DISABLE_LNA_UPDATE)?;
            link.set(AR_PHY_GLB_CONTROL, ITS)?;
            self.look_ahead(false)?;
            self.say_band()?;
        }
        Ok(())
    }

    /// Before it speaks, whether there is time until the next turn of Bluetooth. The AR9565 does without.
    fn look_ahead(&mut self, does: bool) -> Result<(), L::Error> {
        const LEAST: u32 = 2;
        let link = &mut self.link;
        if !does || self.kind.is_9565() {
            return link.clear(AR_BTCOEX_CTRL, AR_BTCOEX_CTRL_ONE_STEP_LOOK_AHEAD_EN);
        }
        link.put(AR_MCI_SCHD_TABLE_2, AR_MCI_SCHD_TABLE_2_HW_BASED, 1)?;
        link.put(AR_MCI_SCHD_TABLE_2, AR_MCI_SCHD_TABLE_2_MEM_BASED, 1)?;
        link.put(AR_BTCOEX_CTRL, AR_BTCOEX_CTRL_AGGR_THRESH, LEAST)?;
        link.put(AR_BTCOEX_CTRL, AR_BTCOEX_CTRL_TIME_TO_NEXT_BT_THRESH_EN, 1)?;
        link.put(AR_BTCOEX_CTRL, AR_BTCOEX_CTRL_ONE_STEP_LOOK_AHEAD_EN, 1)
    }

    /// Bluetooth will not hear anything for a moment.
    fn quiet_bluetooth(&mut self) -> Result<(), L::Error> {
        let link = &mut self.link;
        link.write(AR_MCI_MSG_ATTRIBUTES_TABLE, 0xFFFF_0000)?;
        for register in [
            AR_BTCOEX_WL_WEIGHTS0,
            AR_BTCOEX_WL_WEIGHTS1,
            AR_BTCOEX_WL_WEIGHTS2,
            AR_BTCOEX_WL_WEIGHTS3,
        ] {
            link.write(register, !0)?;
        }
        link.set(AR_MCI_TX_CTRL, AR_MCI_TX_CTRL_DISABLE_LNA_UPDATE)?;
        link.pause(10)?;
        self.tell(message::SLEEPING, 0, &[])?;
        Ok(())
    }

    /// Before the chip is emptied.
    pub fn stop_mci(&mut self) -> Result<(), L::Error> {
        self.link.write(AR_MCI_INTERRUPT_EN, 0)?;
        self.link.write(AR_MCI_INTERRUPT_RX_MSG_EN, 0)?;
        if self.mci.is_ready && !self.is_asleep {
            self.quiet_bluetooth()?;
            self.link.pause(20)?;
            self.link.write(AR_BTCOEX_CTRL, 0)?;
        }
        (self.mci.is_awake, self.mci.is_ready) = (false, false);
        Ok(())
    }

    /// Right after waking up: what Bluetooth had of the antenna may have stayed half way.
    pub fn wake_mci(&mut self) -> Result<(), L::Error> {
        const LOOKS: u32 = 1 << 23;
        const SHOWS: u32 = 1 << 27 | 1 << 19 | 1 << 18;
        const IS_ITS: u32 = 2;
        let link = &mut self.link;
        let how = link.read(AR_BTCOEX_CTRL2)?;
        let shown = link.read(AR_DIAG_SW)?;
        if how == ASLEEP || shown == ASLEEP {
            return Ok(());
        }
        link.write(AR_BTCOEX_CTRL2, how | LOOKS)?;
        link.write(AR_DIAG_SW, shown | SHOWS)?;
        let whose = link.read(AR_OBS_BUS_CTRL)? & 3;
        let sleeps = link.read(AR_MCI_RX_STATUS)? & AR_MCI_RX_REMOTE_SLEEP != 0;
        link.write(AR_BTCOEX_CTRL2, how)?;
        link.write(AR_DIAG_SW, shown)?;
        if sleeps && whose == IS_ITS {
            link.set(AR_BTCOEX_RC, 1)?;
            link.clear(AR_BTCOEX_RC, 1)?;
            link.pause(50)?;
        }
        Ok(())
    }

    pub fn reset_mci(&mut self, channel: Channel, was_asleep: bool) -> Result<(), L::Error> {
        const SPEED: u32 = 2;
        const MOST: u32 = 0x7F7F_7F7F;
        /// Three milliseconds and a bit.
        const LONG: u32 = 0x3_D090;
        let is_two = !channel.is_five();
        self.mci.says_band |= self.mci.is_two != is_two;
        self.mci.is_two = is_two;
        let address = self.link.notes();
        let is_9565 = self.kind.is_9565();
        let link = &mut self.link;
        link.write(AR_MCI_SCHD_TABLE_0, address)?;
        link.write(AR_MCI_GPM_0, address + 256)?;
        link.write(AR_MCI_GPM_1, NOTES)?;
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        // In the AR9462 there are two antennas, and one is of both. In the AR9565, each one has its own.
        let shared = u32::from(!is_9565);
        let hears = if is_9565 { 1 } else { 3 };
        let how = part(AR_BTCOEX_CTRL_AR9462_MODE, 1)
            | part(AR_BTCOEX_CTRL_WBTIMER_EN, 1)
            | part(AR_BTCOEX_CTRL_PA_SHARED, shared)
            | part(AR_BTCOEX_CTRL_LNA_SHARED, shared)
            | part(AR_BTCOEX_CTRL_NUM_ANTENNAS, 2)
            | part(AR_BTCOEX_CTRL_RX_CHAIN_MASK, hears);
        if is_9565 {
            link.put(AR_BTCOEX_CTRL2, AR_BTCOEX_CTRL2_TX_CHAIN_MASK, 0)?;
        }
        link.write(AR_BTCOEX_CTRL, how)?;
        self.look_ahead(is_two)?;
        let link = &mut self.link;
        link.set(AR_PHY_GLB_CONTROL, AR_BTCOEX_CTRL_SPDT_ENABLE)?;
        link.put(AR_BTCOEX_CTRL3, AR_BTCOEX_CTRL3_CONT_INFO_TIMEOUT, 20)?;
        link.put(AR_BTCOEX_CTRL2, AR_BTCOEX_CTRL2_RX_DEWEIGHT, 0)?;
        link.put(AR_PCU_MISC, AR_PCU_BT_ANT_PREVENT_RX, 0)?;
        link.put(AR_BTCOEX_WL_LNA, AR_BTCOEX_WL_LNA_TIMEOUT, LONG)?;
        link.put(AR_BTCOEX_CTRL2, AR_BTCOEX_CTRL2_DESC_BASED_TXPWR_ENABLE, 0)?;
        link.put(AR_BTCOEX_CTRL2, AR_BTCOEX_CTRL2_TXPWR_THRESH, 0x7F)?;
        link.put(AR_BTCOEX_CTRL, AR_BTCOEX_CTRL_REDUCE_TXPWR, 0)?;
        for at in 0..8 {
            link.write(AR_BTCOEX_MAX_TXPWR(at), MOST)?;
        }
        link.put(AR_MCI_TX_CTRL, AR_MCI_TX_CTRL_CLK_DIV, SPEED)?;
        link.set(AR_BTCOEX_CTRL, AR_BTCOEX_CTRL_MCI_MODE_EN)?;
        link.set(AR_MCI_COMMAND2, AR_MCI_COMMAND2_RESET_TX)?;
        link.pause(1)?;
        link.clear(AR_MCI_COMMAND2, AR_MCI_COMMAND2_RESET_TX)?;
        if was_asleep {
            self.quiet_bluetooth()?;
            self.link.pause(100)?;
        }
        self.check_notes()?;
        let link = &mut self.link;
        link.set(AR_MCI_COMMAND2, AR_MCI_COMMAND2_RESET_RX)?;
        link.pause(1)?;
        link.clear(AR_MCI_COMMAND2, AR_MCI_COMMAND2_RESET_RX)?;
        let next = link.get(AR_MCI_GPM_1, AR_MCI_GPM_WRITE_PTR)?;
        self.mci.next = if next < NOTES { next } else { 0 };
        let link = &mut self.link;
        const BAD: u32 = 0xE801;
        link.write(
            AR_MCI_MSG_ATTRIBUTES_TABLE,
            part(AR_MCI_MSG_ATTRIBUTES_TABLE_INVALID_HDR, BAD),
        )?;
        link.set(AR_MCI_TX_CTRL, AR_MCI_TX_CTRL_DISABLE_LNA_UPDATE)?;
        self.mci.is_ready = true;
        self.greet()?;
        if is_9565 {
            self.link
                .put(AR_MCI_DBG_CNT_CTRL, AR_MCI_DBG_CNT_CTRL_ENABLE, 0)?;
        }
        Ok(())
    }

    /// Finds out whether Bluetooth is there.
    fn greet(&mut self) -> Result<(), L::Error> {
        const WAKES: u32 = AR_MCI_INTERRUPT_RX_MSG_SYS_WAKING;
        self.mci.is_awake = false;
        let link = &mut self.link;
        for register in [HEARD, DONE] {
            let seen = link.read(register)?;
            link.write(register, seen)?;
        }
        self.tell_reset()?;
        self.tell(message::WAKE, 0, &[])?;
        self.link.pause(5)?;
        if !self.has_happened(HEARD, WAKES, 1)? {
            return Ok(());
        }
        self.mci.is_awake = true;
        self.tell(message::WAKING, 0, &[])?;
        let link = &mut self.link;
        link.pause(10)?;
        for register in [
            AR_MCI_BT_PRI0,
            AR_MCI_BT_PRI1,
            AR_MCI_BT_PRI2,
            AR_MCI_BT_PRI3,
        ] {
            link.write(register, !0)?;
        }
        link.write(AR_MCI_BT_PRI, 0xFF)?;
        link.write(HEARD, AR_MCI_INTERRUPT_RX_MSG_CONT_RST)?;
        link.write(DONE, AR_MCI_INTERRUPT_BT_PRI)?;
        // It may have said it twice.
        let heard = link.read(HEARD)?;
        if heard & WAKES != 0 && heard & AR_MCI_INTERRUPT_RX_MSG_SYS_SLEEPING == 0 {
            link.write(HEARD, WAKES)?;
            link.write(DONE, AR_MCI_INTERRUPT_REMOTE_SLEEP_UPDATE)?;
        }
        Ok(())
    }

    fn wait_for_note(&mut self, mut wanted: u8, patience: u64) -> Result<bool, L::Error> {
        let start = self.link.now();
        let mut waits_for_its_end = false;
        loop {
            while let Some(note) = self.next_note()? {
                let kind = note[1] as u8;
                if kind == wanted {
                    if waits_for_its_end {
                        (wanted, waits_for_its_end) = (note::ITS_PERMISSION, false);
                        continue;
                    }
                    return Ok(true);
                }
                if wanted == note::ITS_PERMISSION && kind == note::ITS_REQUEST {
                    // Both want it at the same time: Bluetooth goes first, which hardly ever does it.
                    self.tell_note([0, note::PERMISSION.into(), 0, 0])?;
                    (wanted, waits_for_its_end) = (note::ITS_END, true);
                } else {
                    self.hear_talk(note)?;
                }
            }
            let waited = self.link.now().saturating_sub(start);
            if waited >= patience {
                return Ok(false);
            }
            self.link.rest(waited);
        }
    }

    /// Asks Bluetooth to be quiet. False if it does not say that it is, and then what is found out cannot
    /// be kept.
    pub fn ask_for_quiet(&mut self) -> Result<bool, L::Error> {
        const PATIENCE: u64 = 50;
        if !self.mci.is_awake {
            return Ok(true);
        }
        let number = self.mci.asked;
        self.mci.asked = number.wrapping_add(1);
        self.tell_note([0, note::REQUEST.into(), number, 0])?;
        self.wait_for_note(note::ITS_PERMISSION, PATIENCE)
    }

    pub fn end_quiet(&mut self) -> Result<(), L::Error> {
        if self.mci.is_awake {
            let number = self.mci.ended;
            self.mci.ended = number.wrapping_add(1);
            self.tell_note([0, note::END.into(), number, 0])?;
        }
        Ok(())
    }

    /// If Bluetooth has woken up while the radio was finding things out, it has to be done again.
    pub fn end_mci_reset(&mut self, channel: Channel) -> Result<(), L::Error> {
        const BOTH: u32 = AR_MCI_INTERRUPT_RX_MSG_REMOTE_RESET | AR_MCI_INTERRUPT_RX_MSG_REQ_WAKE;
        if channel.is_five() || self.mci.is_awake || self.link.read(HEARD)? & BOTH == 0 {
            return Ok(());
        }
        self.link.write(HEARD, BOTH)?;
        self.tell_reset()?;
        self.tell(message::WAKING, 0, &[])?;
        self.link.pause(1)?;
        self.give_antenna()?;
        self.mci.is_awake = true;
        self.link.clear(AR_PHY_TIMING4, AR_PHY_TIMING4_DO_CAL)?;
        self.known.kept = Default::default();
        if self.calibrate(channel)? {
            Ok(())
        } else {
            Err(crate::Failure::Silent)
        }
    }

    pub fn check_bluetooth(&mut self) -> Result<(), L::Error> {
        self.mci.is_awake = !self.is_bluetooth_asleep()?;
        self.introduce_to_bluetooth()?;
        self.share_by_band()
    }

    fn introduce_to_bluetooth(&mut self) -> Result<(), L::Error> {
        if !self.mci.knows_version {
            self.talk(talk::ASKS_VERSION, [0; 6])?;
        }
        self.say_channels()?;
        self.talk(talk::MAY_TALK, [0; 6])?;
        Ok(())
    }

    /// Now and then: Bluetooth may want something.
    pub fn look_at_bluetooth(&mut self) -> Result<(), L::Error> {
        const ITS_PATIENCE: u64 = 25;
        const OFTEN: u64 = 100;
        const LOST: u32 = AR_MCI_INTERRUPT_RX_INVALID_HDR | AR_MCI_INTERRUPT_CONT_INFO_TIMEOUT;
        if !self.has_mci() || !self.mci.is_ready {
            return Ok(());
        }
        let link = &mut self.link;
        let heard = link.read(HEARD)?;
        let done = link.read(DONE)?;
        if heard == ASLEEP || done == ASLEEP || heard | done == 0 {
            return Ok(());
        }
        link.write(HEARD, heard)?;
        link.write(DONE, done)?;
        if heard & AR_MCI_INTERRUPT_RX_MSG_REQ_WAKE != 0 {
            self.tell_reset()?;
            self.tell(message::WAKING, 0, &[])?;
            let link = &mut self.link;
            link.put(AR_MCI_COMMAND2, AR_MCI_COMMAND2_RESET_REQ_WAKEUP, 1)?;
            link.pause(1)?;
            link.put(AR_MCI_COMMAND2, AR_MCI_COMMAND2_RESET_REQ_WAKEUP, 0)?;
            (self.mci.is_awake, self.mci.says_band) = (true, true);
            self.introduce_to_bluetooth()?;
            self.share_by_band()?;
        }
        let sleeps = self.is_bluetooth_asleep()?;
        if heard & AR_MCI_INTERRUPT_RX_MSG_SYS_WAKING != 0 && !self.mci.is_awake && !sleeps {
            self.mci.is_awake = true;
            self.introduce_to_bluetooth()?;
            if self.mci.says_band {
                self.share_by_band()?;
            }
        }
        if heard & AR_MCI_INTERRUPT_RX_MSG_SYS_SLEEPING != 0 && sleeps {
            self.mci.is_awake = false;
        }
        if done & LOST != 0 {
            let now = self.link.now();
            if now.saturating_sub(self.mci.recovered) > OFTEN {
                self.mci.recovered = now;
                self.greet()?;
                self.say_channels()?;
                self.share_by_band()?;
            }
        }
        while let Some(note) = self.next_note()? {
            match note[1] as u8 {
                note::ITS_REQUEST if self.mci.is_awake => {
                    self.tell_note([0, note::PERMISSION.into(), 0, 0])?;
                    self.wait_for_note(note::ITS_END, ITS_PATIENCE)?;
                }
                note::ITS_PERMISSION => {
                    self.tell_note([0, note::END.into(), 0, 0])?;
                }
                _ => self.hear_talk(note)?,
            }
        }
        Ok(())
    }

    /// How much what is sent and heard here matters, compared with what Bluetooth does.
    pub fn share_antenna(&mut self) -> Result<(), L::Error> {
        const WEIGHTS: [u32; 4] = [0x0101_7D01, 0x3B3B_3B01, 0x3B3B_3B01, 0x3B3B_3B3B];
        if self.has_mci() {
            // In 5 GHz they do not bother each other.
            const NONE: [u32; 4] = [0x0101_7D01, 0x0101_0101, 0x0101_0101, 0x0101_0101];
            let weights = if self.mci.is_two { WEIGHTS } else { NONE };
            for (at, weight) in (0..).zip(weights) {
                self.link.write(AR_BTCOEX_WL_WEIGHTS0 + 4 * at, weight)?;
            }
            return self.link.put(AR_QUIET1, AR_QUIET1_QUIET_ACK_CTS_ENABLE, 1);
        }
        if self.kind.is_9485() {
            return self.share_by_wires();
        }
        Ok(())
    }

    fn share_by_wires(&mut self) -> Result<(), L::Error> {
        const ITS_TURN: u32 = 4;
        const TURN: u32 = 5;
        const ITS_IS_IMPORTANT: u32 = 8;
        const IS_FREE: u32 = 4;
        const OWN: u32 = 0x8888_8880;
        const ITS: u32 = 0xCCCC_4444;
        const BY_TURNS: u32 = 2;
        const PULLED_DOWN: u32 = 2;
        let part = |mask: u32, value: u32| value << mask.trailing_zeros() & mask;
        let link = &mut self.link;
        link.set(
            AR_GPIO_INPUT_EN_VAL,
            AR_GPIO_INPUT_EN_VAL_BT_PRIORITY_BB | AR_GPIO_INPUT_EN_VAL_BT_ACTIVE_BB,
        )?;
        link.put(AR_GPIO_INPUT_MUX1, AR_GPIO_INPUT_MUX1_BT_ACTIVE, ITS_TURN)?;
        link.put(
            AR_GPIO_INPUT_MUX1,
            AR_GPIO_INPUT_MUX1_BT_PRIORITY,
            ITS_IS_IMPORTANT,
        )?;
        self.use_pin(ITS_TURN, None)?;
        self.use_pin(ITS_IS_IMPORTANT, None)?;
        let link = &mut self.link;
        link.write(
            AR_BT_COEX_MODE,
            part(AR_BT_TXSTATE_EXTEND, 1)
                | part(AR_BT_TX_FRAME_EXTEND, 1)
                | part(AR_BT_MODE, BY_TURNS)
                | part(AR_BT_QUIET, 1)
                | part(AR_BT_PRIORITY_TIME, 2)
                | part(AR_BT_FIRST_SLOT_TIME, 5)
                | part(AR_BT_QCU_THRESH, crate::queue::USUAL),
        )?;
        link.write(
            AR_BT_COEX_MODE2,
            part(AR_BT_HOLD_RX_CLEAR, 1) | part(AR_BT_BCN_MISS_THRESH, 50) | AR_BT_DISABLE_BT_ANT,
        )?;
        link.write(AR_BT_COEX_WL_WEIGHTS0, OWN)?;
        link.write(AR_BT_COEX_WL_WEIGHTS1, OWN)?;
        for at in 0..4 {
            link.write(AR_BT_COEX_BT_WEIGHTS(at), ITS)?;
        }
        link.put(AR_QUIET1, AR_QUIET1_QUIET_ACK_CTS_ENABLE, 1)?;
        link.put(AR_PCU_MISC, AR_PCU_BT_ANT_PREVENT_RX, 0)?;
        self.use_pin(TURN, Some(IS_FREE))?;
        let shift = ITS_TURN * 2;
        self.link
            .change(AR_GPIO_PDPU, 3 << shift, PULLED_DOWN << shift)
    }
}
