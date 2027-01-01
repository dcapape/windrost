//! What has to be looked at from time to time while it works.

use crate::Result;
use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::mac::register;
use crate::model::{Kind, version};
use wifi::Band;

#[derive(Default)]
pub(crate) struct Watch {
    /// How strongly the network is heard, in sixteenths of dBm.
    signal: Option<i32>,
    /// How much what is heard is amplified now.
    level: Option<u8>,
    pub switched: u64,
    pub tuned: u64,
    heated: u64,
    drifted: u64,
}

impl Watch {
    pub fn hear(&mut self, signal: i8) {
        const EACH: i32 = 16;
        let own = i32::from(signal);
        self.signal = Some(match self.signal {
            None => own * EACH,
            Some(before) => before + own - before / EACH,
        });
    }

    pub fn signal(&self) -> Option<i8> {
        self.signal.map(|signal| (signal / 16) as i8)
    }

    pub fn forget_network(&mut self) {
        self.signal = None;
    }

    /// The channel has just been changed.
    pub fn forget_level(&mut self) {
        self.level = None;
    }
}

/// Whether it is time, and then it is counted from now.
pub(crate) fn is_time(last: &mut u64, now: u64, each: u64) -> bool {
    let is_so = now.saturating_sub(*last) >= each;
    if is_so {
        *last = now;
    }
    is_so
}

impl<L: Link> Chip<L> {
    /// Whether the switch of the computer, or that of the card, lets it speak.
    pub(crate) fn is_allowed(&mut self) -> Result<bool, L::Error> {
        const OF_3290: u16 = 0x80;
        if !self.fuse.has_switch {
            return Ok(true);
        }
        Ok(match self.which.kind {
            Kind::Rt3290 => self.link.read(OF_3290)? & 1 << 8 != 0,
            _ => self.link.read(register::PINS)? & 1 << 2 != 0,
        })
    }

    pub(crate) fn look_after_2800(&mut self) -> Result<(), L::Error> {
        let now = self.link.now();
        if is_time(&mut self.watch.switched, now, 1000) && !self.is_allowed()? {
            return Err(crate::Failure::SwitchedOff);
        }
        // Looking for networks, it is as in the beginning of each channel.
        if self.is_searching() {
            return Ok(());
        }
        let Some(channel) = self.channel else {
            return Ok(());
        };
        let is_five = channel.band != Band::Two;
        if is_time(&mut self.watch.tuned, now, 1000) {
            self.set_level(is_five)?;
        }
        if is_time(&mut self.watch.heated, now, 4000) {
            self.set_powers(channel.band)?;
        }
        if is_time(&mut self.watch.drifted, now, 10_000) {
            self.tune_again(is_five)?;
        }
        Ok(())
    }

    /// How much what is heard is amplified: less if the network is near, because then so is the noise.
    pub(crate) fn set_level(&mut self, is_five: bool) -> Result<(), L::Error> {
        let kind = self.which.kind;
        let gain = u16::from(self.gain);
        let usual = match (is_five, kind) {
            (false, Kind::Rt2860 | Kind::Rt2872) => 0x2E + gain,
            (false, _) => 0x1C + 2 * gain,
            (true, Kind::Rt5592) => 0x24 + 2 * gain,
            (true, _) => 0x32 + gain * 5 / 3,
        };
        // One of the first ones always leaves it as it is. In another channel, that of its network does not
        // matter.
        let is_first = kind == Kind::Rt2860 && self.which.version == version::RT2860_C;
        let is_there = self.is_in() && !self.is_searching() && !is_first;
        let signal = self.watch.signal().filter(|_| is_there);
        let is_over = |limit: i8| signal.is_some_and(|signal| signal > limit);
        let more = match kind {
            Kind::Rt3572 if is_over(-65) => 0x20 >> u8::from(is_five),
            Kind::Rt5592 if is_over(-65) => 0x20,
            Kind::Rt3572 | Kind::Rt5592 => 0,
            _ if is_over(-80) => 0x10,
            _ => 0,
        };
        let level = (usual + more) as u8;
        if self.watch.level == Some(level) {
            return Ok(());
        }
        match kind {
            Kind::Rt3572 => self.write_each(66, level)?,
            Kind::Rt5592 => {
                self.write_base(83, if is_over(-65) { 0x4A } else { 0x7A })?;
                self.write_each(66, level)?;
            }
            _ => self.write_base(66, level)?,
        }
        self.watch.level = Some(level);
        Ok(())
    }

    /// Whether it says what became of each frame: by USB, asking takes a while.
    pub(crate) fn asks_each(&self) -> u64 {
        match L::WAY {
            Way::Usb => 2,
            Way::Pci => 0,
        }
    }
}
