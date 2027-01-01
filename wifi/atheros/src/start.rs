//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::board::Board;
use crate::chip::Chip;
use crate::link::Link;
use crate::phy;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::{Failure, Kind, Model, Result};

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Giving it its program, in the one that needs it.
    Program,
    Identify,
    /// Giving it power.
    Open,
    /// What was written in its board when it was made.
    FindOut,
    Radio,
    Ready,
}

impl<L: Link> Chip<L> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is. Those that go by USB say nothing until they have their program.
    pub fn identify(&mut self) -> Result<Model, L::Error> {
        self.step = Step::Identify;
        if !self.radio.kind.is_usb {
            self.radio.kind = self.find_kind()?;
        }
        Ok(self.model())
    }

    fn find_kind(&mut self) -> Result<Kind, L::Error> {
        let found = self.radio.identify()?;
        let Kind {
            model: before,
            is_usb,
            ..
        } = self.radio.kind;
        // Only the link with the computer says that it is an AR2427.
        if before == Model::Ar2427 && found.is_9285() {
            return Ok(Kind {
                model: before,
                ..found
            });
        }
        // Through each way there are only some.
        let is_known = match (is_usb, before) {
            (false, _) => !found.is_9271(),
            (true, Model::Ar9271) => found.is_9271(),
            (true, _) => matches!(found.model, Model::Ar9280 | Model::Ar9287),
        };
        if !is_known {
            return Err(Failure::Model(0x9271));
        }
        Ok(Kind {
            is_express: found.is_express && !is_usb,
            is_usb,
            ..found
        })
    }

    /// Leaves it as when the computer is turned on, and listening.
    pub fn start(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once() {
                Err(failure @ (Failure::Model(_) | Failure::File | Failure::SwitchedOff)) => {
                    return Err(failure);
                }
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self) -> Result<(), L::Error> {
        self.step = Step::Program;
        self.radio.link.begin()?;
        self.step = Step::Identify;
        self.radio.kind = self.find_kind()?;
        self.step = Step::Open;
        self.radio.forget();
        self.radio.open()?;
        self.step = Step::FindOut;
        if !self.is_known {
            self.find_out()?;
            self.is_known = true;
        }
        self.step = Step::Radio;
        if let Some((pin, _)) = self.radio.board.switch() {
            self.radio.use_pin(pin, None)?;
        }
        if self.radio.is_switched_off()? {
            return Err(Failure::SwitchedOff);
        }
        self.radio.forget_keys()?;
        self.go(Channel(1), true)?;
        self.step = Step::Ready;
        Ok(())
    }

    fn find_out(&mut self) -> Result<(), L::Error> {
        let radio = &mut self.radio;
        radio.board = if radio.kind.is_old() {
            let old = radio.read_old_board()?;
            Board::of_old(old, radio.kind)
        } else {
            radio.read_board()?
        };
        let (mut hears, speaks) = radio.board.chains();
        if radio.kind.model == Model::Ar5416 && !radio.board.bands().1 {
            hears = radio.count_hearing()?;
        }
        let all = Radio::<L>::most_chains(radio.kind);
        let fit = |own: u8| if own & all == 0 { all } else { own & all };
        (radio.hears, radio.speaks) = (fit(hears), fit(speaks));
        if radio.board.bands() == (false, false) {
            return Err(Failure::Model(2));
        }
        if !radio.has_tables() {
            return Err(Failure::Model(3));
        }
        // Some of those that have Bluetooth inside were sold without it.
        radio.mci.is_on = radio.kind.has_bluetooth()
            && radio.link.read(AR_ENT_OTP)? & AR_ENT_OTP_49GHZ_DISABLE == 0;
        radio.place.mac = radio.board.mac().unwrap_or(self.spare);
        Ok(())
    }

    /// It is not going to be used again.
    pub fn stop(&mut self) {
        let _ = self.radio.quiet();
        let _ = self.radio.rest_signal();
        if self.radio.has_mci() {
            let _ = self.radio.stop_mci();
        }
        // It is given time to finish with the memory that it shares.
        self.radio.link.sleep(phy::PATIENCE.min(5));
        let _ = self.radio.sleep();
    }
}
