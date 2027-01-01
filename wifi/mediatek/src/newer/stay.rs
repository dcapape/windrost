//! The turn to stay in a channel. Until it has come into a network, the program of the chip only goes
//! to its channel if it is asked to, and for a while. Once it has said that it stays, it has to be told
//! when it is no longer needed: otherwise it fails.

use super::records;
use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use crate::message::Order;

#[derive(Default)]
pub struct Stay {
    /// That of the last time that it was asked.
    number: u8,
    is_asked: bool,
    /// Until when it stays, once it has said so.
    until: Option<u64>,
}

impl Stay {
    /// It says that it stays. It may be about one that is no longer wanted.
    pub fn begin(&mut self, number: u8, most: u32, now: u64) {
        if self.is_asked && number == self.number {
            self.until = Some(now + u64::from(most));
        }
    }

    pub fn is_over(&self, now: u64) -> bool {
        self.until.is_some_and(|until| now >= until)
    }
}

impl<L: Link> Chip<L> {
    /// Asks it to stay in the channel of the network, if it is not already there, and waits until it
    /// is. What is sent then goes out in any case: if it does not arrive, whoever sends it insists.
    pub fn stay(&mut self) -> Result<(), L::Error> {
        /// How long it is asked for, and how long it may take to find a moment.
        const WHILE: u32 = 1000;
        const PATIENCE: u64 = 4000;
        let Some(place) = self.place else {
            return Ok(());
        };
        if self.known.stay.is_asked {
            return Ok(());
        }
        let number = self.known.stay.number.wrapping_add(1);
        self.known.stay = Stay {
            number,
            is_asked: true,
            until: None,
        };
        self.ask(Order::NEWER_STAY, &records::stay(place, number, WHILE))?;
        let start = self.link.now();
        while self.known.stay.until.is_none() && !self.is_fallen {
            let waited = self.link.now().saturating_sub(start);
            if waited >= PATIENCE {
                return self.stop_staying();
            }
            if !self.look()? {
                self.link.rest(waited);
            }
        }
        Ok(())
    }

    pub fn stop_staying(&mut self) -> Result<(), L::Error> {
        if core::mem::take(&mut self.known.stay.is_asked) {
            self.known.stay.until = None;
            let number = self.known.stay.number;
            self.ask(Order::NEWER_STAY, &records::stop_staying(number))?;
        }
        Ok(())
    }
}
