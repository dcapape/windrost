//! The Bluetooth of the RTL8821A. It shares the antenna with fewer things to say to each other: neither
//! leaves anything written for the other, so whether it is on is known from what it does.

use crate::chip::Chip;
use crate::coex::Whose;
use crate::link::Link;
use crate::{Model, Result};

impl<L: Link> Chip<L> {
    /// The RTL8812A may go next to a chip with Bluetooth, but the time is not shared with it.
    pub(super) fn has_turns(&self) -> bool {
        self.model == Model::Rtl8821a && self.fuse.has_bluetooth
    }

    /// Returns whether there is anything to share.
    pub(crate) fn prepare_older_antenna(&mut self) -> Result<bool, L::Error> {
        const COUNTS: u8 = 1 << 2;
        const LETS_ALL: u8 = 1 << 3;
        const ASKS_BLUETOOTH: u8 = 1 << 5;
        self.older.still = 0;
        if !self.has_turns() {
            return Ok(false);
        }
        self.link.change_byte(0x02, 0, 0b11)?;
        self.give_older_antenna(Whose::Bluetooth)?;
        self.share_out(true)?;
        self.link.write_byte(0xFF1A, 0)?;

        self.link
            .change_byte(crate::mac::BEACONS, 0, crate::mac::WITH_BEACONS)?;
        self.link.change_byte(0x790, 0x3F, 5)?;
        let lets = if self.fuse.shares_antenna {
            LETS_ALL
        } else {
            0
        };
        self.link.write_byte(0x76E, COUNTS | lets)?;
        self.link.write_byte(0x778, 3)?;
        self.link.change_byte(0x40, 0, ASKS_BLUETOOTH)?;
        self.set_priorities()?;
        self.give_older_antenna(Whose::Bluetooth)?;
        Ok(true)
    }

    /// Moves its switch, which the chip can also move by itself.
    pub(crate) fn give_older_antenna(&mut self, whose: Whose) -> Result<(), L::Error> {
        const SWITCH: u16 = 0xCB4;
        const BY_CHIP: u8 = 0x66;
        const BY_HAND: u8 = 0x77;
        const BY_PROGRAM: u8 = 0b11 << 3;
        let is_shared = self.fuse.shares_antenna;
        let is_five = whose == Whose::Five;
        let program = if whose == Whose::Both { 0 } else { BY_PROGRAM };
        let by = if is_shared && !is_five {
            BY_CHIP
        } else {
            BY_HAND
        };
        let to = if is_shared && is_five { 2 } else { 1 };
        self.link.change(0x4C, 1 << 23, 1 << 24)?;
        self.link.change_byte(0x765, BY_PROGRAM, program)?;
        self.link.write_byte(SWITCH, by)?;
        self.link.put(SWITCH, 0b11 << 28, to)
    }

    /// Nothing is counted while it is off. It has to be so several times.
    pub(crate) fn watch_older_bluetooth(&mut self) -> Result<(), L::Error> {
        const TIMES: u8 = 10;
        let counts = &self.turns.counts;
        let mut all = counts.urgent.iter().chain(&counts.rest);
        let first = counts.urgent[0];
        let is_still = [0, 0xFFFF].contains(&first) && all.all(|&one| one == first);
        self.older.still = match is_still {
            true => (self.older.still + 1).min(TIMES),
            false => 0,
        };
        self.turns.set_on(self.older.still < TIMES, self.link.now());
        match self.turns.is_on {
            // It does not always say by itself what it does.
            true => self.ask_bluetooth(),
            false => Ok(()),
        }
    }
}
