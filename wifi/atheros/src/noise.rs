//! How much noise there is in a channel. The chip measures it, and it is told the middle of the last
//! ones, so that it knows from where something is a signal.

use crate::board::Board;
use crate::link::Link;
use crate::radio::{Channel, Known, Radio};
use crate::registers::*;
use crate::retention::Kept;
use crate::tables::old_registers::{AR_PHY_CCA as OLD_CCA, AR9002_PHY_AGC_CONTROL};
use crate::{Failure, Kind, Model, Result};

/// What can be believed, in decibels, and what is taken when it cannot.
pub struct Limits {
    pub most: i16,
    pub least: i16,
    pub usual: i16,
}

impl Limits {
    /// In some countries it cannot speak over so much noise.
    pub fn of(kind: Kind, is_five: bool, is_strict: bool) -> Self {
        if kind.is_old() {
            let (most, least, usual) = match (kind.model, is_five) {
                (_, true) if kind.has_radio_outside() => (-90, -110, -100),
                (_, false) if kind.has_radio_outside() => (-80, -100, -90),
                (Model::Ar9271, _) => (-116, -127, -118),
                (Model::Ar9280, true) => (-102, -122, -112),
                (Model::Ar9280 | Model::Ar9287, _) => (-97, -127, -112),
                _ => (-108, -127, -118),
            };
            return Self { most, least, usual };
        }
        let (least, usual) = match (kind.has_bluetooth(), is_five) {
            (true, _) => (-127, -127),
            (false, false) => (-125, -110),
            (false, true) => (-125, -115),
        };
        let most = match (is_strict, is_five) {
            (false, _) => -60,
            (true, false) => -95,
            (true, true) => -100,
        };
        Self { most, least, usual }
    }
}

const COUNT: usize = 5;

#[derive(Clone, Copy)]
struct Measures {
    last: [i16; COUNT],
    next: usize,
    /// How many are missing until the middle one means something.
    missing: u8,
    taken: i16,
}

/// Of each antenna.
pub struct Noise([Measures; 3]);

impl Noise {
    pub fn new(usual: i16) -> Self {
        Self(
            [Measures {
                last: [usual; COUNT],
                next: 0,
                missing: COUNT as u8,
                taken: usual,
            }; 3],
        )
    }

    fn add(&mut self, chain: usize, value: i16, most: i16) {
        let own = &mut self.0[chain];
        own.last[own.next] = value;
        own.next = (own.next + 1) % COUNT;
        if own.missing > 0 {
            own.missing -= 1;
            own.taken = value;
        } else {
            let mut sorted = own.last;
            sorted.sort_unstable();
            own.taken = sorted[COUNT / 2];
        }
        own.taken = own.taken.min(most);
    }
}

impl Known {
    pub fn nothing(kind: Kind, board: &Board, channel: Channel) -> Self {
        let limits = Limits::of(kind, channel.is_five(), board.is_strict());
        Self {
            channel,
            noise: Noise::new(limits.usual),
            is_even: false,
            kept: Kept::default(),
        }
    }
}

/// Where what is measured is asked for.
fn control(kind: Kind) -> u32 {
    if kind.is_old() {
        AR9002_PHY_AGC_CONTROL
    } else {
        AR_PHY_AGC_CONTROL
    }
}

/// Where the noise of an antenna is.
fn floor_of(kind: Kind, chain: u32) -> u32 {
    if kind.is_old() {
        OLD_CCA + chain * 0x1000
    } else {
        AR_PHY_CCA(chain)
    }
}

impl<L: Link> Radio<L> {
    fn limits(&self, channel: Channel) -> Limits {
        Limits::of(self.kind, channel.is_five(), self.board.is_strict())
    }

    /// Nothing is known yet of a channel.
    pub fn nothing_known(&self, channel: Channel) -> Known {
        Known::nothing(self.kind, &self.board, channel)
    }

    /// The noise of the channel, in decibels, for whoever wants to know how strong something came.
    pub fn floor(&self) -> i32 {
        const USUAL: i32 = -95;
        const MARGIN: i32 = 6;
        let above = i32::from(self.known.noise.0[0].taken)
            - MARGIN
            - i32::from(self.limits(self.channel).usual);
        USUAL + above.max(0)
    }

    /// Takes what it has measured, if it has finished.
    pub fn take_noise(&mut self) -> Result<bool, L::Error> {
        let (kind, control) = (self.kind, control(self.kind));
        let measure = if kind.has_radio_outside() {
            0x0FF8_0000
        } else {
            0x1FF0_0000
        };
        if self.link.read(control)? & AR_PHY_AGC_CONTROL_NF != 0 {
            return Ok(false);
        }
        let limits = self.limits(self.channel);
        for chain in Self::chains(self.hears) {
            let value = self.link.get(floor_of(kind, chain), measure)? as i16;
            // It has nine bits, and the first one is the sign.
            let mut value = value << 7 >> 7;
            if value > limits.most {
                value = limits.most;
            } else if value != 0 && value < limits.least {
                value = limits.usual;
            }
            self.known.noise.add(chain as usize, value, limits.most);
        }
        Ok(true)
    }

    pub fn measure_noise(&mut self, updates: bool) -> Result<(), L::Error> {
        let control = control(self.kind);
        let link = &mut self.link;
        link.set(control, AR_PHY_AGC_CONTROL_ENABLE_NF)?;
        if updates {
            link.clear(control, AR_PHY_AGC_CONTROL_NO_UPDATE_NF)?;
        } else {
            link.set(control, AR_PHY_AGC_CONTROL_NO_UPDATE_NF)?;
        }
        link.set(control, AR_PHY_AGC_CONTROL_NF)
    }

    /// Tells it how much noise there is. If something is arriving it may take as long as it lasts: then
    /// it is left for the next time.
    pub fn tell_noise(&mut self) -> Result<bool, L::Error> {
        let (kind, control) = (self.kind, control(self.kind));
        const VALUE: u32 = 0x1FF;
        const MOST: i16 = -50;
        /// The longest frame, and a bit more.
        const LONGEST: u64 = 25;
        let before = self.link.read(control)?;
        for chain in Self::chains(self.hears) {
            let value = self.known.noise.0[chain as usize].taken;
            let value = (i32::from(value) << 1) as u32 & VALUE;
            self.link.change(floor_of(kind, chain), VALUE, value)?;
        }
        let link = &mut self.link;
        let was_measuring = before & AR_PHY_AGC_CONTROL_NF != 0;
        if was_measuring {
            link.clear(control, AR_PHY_AGC_CONTROL_NF)?;
        }
        link.clear(control, AR_PHY_AGC_CONTROL_ENABLE_NF)?;
        link.clear(control, AR_PHY_AGC_CONTROL_NO_UPDATE_NF)?;
        link.set(control, AR_PHY_AGC_CONTROL_NF)?;
        let is_told = link.settles(control, AR_PHY_AGC_CONTROL_NF, 0, LONGEST)?;
        if was_measuring {
            let how = AR_PHY_AGC_CONTROL_ENABLE_NF | AR_PHY_AGC_CONTROL_NO_UPDATE_NF;
            link.set(control, before & how)?;
            link.set(control, AR_PHY_AGC_CONTROL_NF)?;
        }
        if !is_told {
            return Ok(false);
        }
        // This is the most that the next measure can be.
        for chain in Self::chains(self.hears) {
            let value = (i32::from(MOST) << 1) as u32 & VALUE;
            self.link.change(floor_of(kind, chain), VALUE, value)?;
        }
        Ok(true)
    }

    /// Now and then, while it stays in a channel.
    pub fn look_at_noise(&mut self) -> Result<(), L::Error> {
        if self.take_noise()? {
            if !self.tell_noise()? {
                return Err(Failure::Silent);
            }
            self.measure_noise(false)?;
        }
        Ok(())
    }
}
