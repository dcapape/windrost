//! What is told to its program.

use crate::chip::Chip;
use crate::link::{Link, Order, Way};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi::Band;

mod number {
    pub const SET: u8 = 1;
    pub const LOAD_USUAL: u8 = 2;
    pub const SET_GAINS: u8 = 3;
    pub const READ_MANY: u8 = 10;
    pub const WRITE_MANY: u8 = 12;
    pub const SAVE_POWER: u8 = 20;
    pub const GO: u8 = 30;
    pub const MEASURE: u8 = 31;
}

/// The parts of the radio that it measures by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum Part {
    Resistor = 1,
    Heat = 2,
    Offset = 3,
    Filter = 4,
    Oscillator = 6,
    SentLeak = 7,
    SentBalance = 8,
    Power = 9,
    PowerDifference = 10,
    Distortion = 11,
    HeardBalance = 12,
    SentShape = 15,
}

/// The same, in those with a single antenna.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum SinglePart {
    Resistor = 1,
    Offset = 2,
    Tank = 3,
    SentLeak = 4,
    SentBalance = 5,
    Distortion = 7,
    HeardBalance = 8,
    HeardDelay = 10,
    SentDelay = 11,
}

/// To which channel it goes.
#[derive(Clone, Copy)]
pub(crate) struct Goal {
    /// The one in the middle.
    pub center: u8,
    /// 0, 1 and 2 for 20, 40 and 80 MHz.
    pub width: u8,
    /// How its own channel is inside.
    pub how: u8,
    pub is_search: bool,
}

/// What it needs to correct the power with what goes out.
#[derive(Clone, Copy, Default)]
pub(crate) struct Correction {
    pub has_sender_outside: bool,
    pub asks: bool,
    pub slopes: [u8; 2],
    pub offsets: [u8; 2],
}

impl<L: Link> Chip<L> {
    fn next_turn(&mut self) -> u8 {
        // 0 is for those that do not have an answer.
        self.turn = self.turn % 15 + 1;
        self.turn
    }

    /// Tells it something and waits until it has done it.
    fn ask(&mut self, number: u8, data: &[u8]) -> Result<(), L::Error> {
        self.ask_for(number, data)?;
        Ok(())
    }

    /// The same, for those whose answer says something more.
    fn ask_for(&mut self, number: u8, data: &[u8]) -> Result<Vec<u8>, L::Error> {
        const TURN: u32 = 0xF << 16;
        const KIND: u32 = 0xF << 20;
        let patience = if L::WAY == Way::Usb { 1500 } else { 1000 };
        let turn = self.next_turn();
        self.link.order(&Order { number, turn, data })?;
        let start = self.link.now();
        loop {
            let waited = self.link.now().saturating_sub(start);
            while let Some(answer) = self.link.answer()? {
                // The others are of something that is no longer waited for.
                if answer.about & (TURN | KIND) == u32::from(turn) << 16 {
                    return Ok(answer.data);
                }
            }
            if waited >= patience {
                return Err(Failure::Silent);
            }
            self.link.rest(waited);
        }
    }

    fn tell(&mut self, number: u8, data: &[u8]) -> Result<(), L::Error> {
        let turn = 0;
        self.link.order(&Order { number, turn, data })
    }

    /// The answers come through a way of their own.
    pub(crate) fn choose_answers(&mut self) -> Result<(), L::Error> {
        self.tell(number::SET, &words([1, 1]))
    }

    pub(crate) fn set_radio(&mut self, is_on: bool) -> Result<(), L::Error> {
        let how = if is_on { 0x31 } else { 0x30 };
        self.tell(number::SAVE_POWER, &words([how, 0]))
    }

    /// What the radio needs, for how this card is.
    pub(crate) fn load_usual(&mut self) -> Result<(), L::Error> {
        const BOTH: u32 = 2;
        self.ask(number::LOAD_USUAL, &words([BOTH, self.fuse.configs()]))
    }

    pub(crate) fn set_gains(&mut self, center: u8, gains: u32) -> Result<(), L::Error> {
        const ALWAYS: u32 = 1 << 31;
        self.ask(
            number::SET_GAINS,
            &words([u32::from(center) | ALWAYS, gains]),
        )
    }

    /// First without saying which one is the other half, and then saying it.
    pub(crate) fn go_to(&mut self, goal: Goal) -> Result<(), L::Error> {
        const TWO_ANTENNAS: u8 = 2;
        const HAS_OTHER: u8 = 0xE0;
        let mut data = [
            goal.center,
            goal.is_search.into(),
            goal.width,
            0,
            TWO_ANTENNAS,
            TWO_ANTENNAS,
            0,
            0,
        ];
        self.ask(number::GO, &data)?;
        self.link.sleep(5);
        data[6] = HAS_OTHER + goal.how;
        self.ask(number::GO, &data)
    }

    pub(crate) fn measure(&mut self, part: Part, about: u32) -> Result<(), L::Error> {
        const DONE: u32 = 0x730;
        const IS_DONE: u32 = 1 << 31;
        if L::WAY == Way::Pci {
            self.link.change(DONE, IS_DONE, 0)?;
        }
        self.ask(number::MEASURE, &words([part as u32, about]))?;
        match L::WAY {
            Way::Usb => Ok(()),
            Way::Pci => self.link.until(DONE, IS_DONE, IS_DONE, 100),
        }
    }

    pub(crate) fn measure_single(&mut self, part: SinglePart, about: u32) -> Result<(), L::Error> {
        self.ask(number::MEASURE, &words([part as u32, about]))
    }

    /// How wide the channel is: 0, 1 and 2 for 20, 40 and 80 MHz.
    pub(crate) fn set_width(&mut self, width: u8) -> Result<(), L::Error> {
        const WIDTH: u32 = 2;
        self.ask(number::SET, &words([WIDTH, width.into()]))
    }

    /// Writes in places of the radio: each one goes with its value.
    pub(crate) fn write_radio(&mut self, pairs: &[u8], waits: bool) -> Result<(), L::Error> {
        match waits {
            true => self.ask(number::WRITE_MANY, pairs),
            false => self.tell(number::WRITE_MANY, pairs),
        }
    }

    pub(crate) fn read_radio(&mut self, place: u32) -> Result<u8, L::Error> {
        let data = self.ask_for(number::READ_MANY, &words([place, 0]))?;
        match data.as_chunks::<4>().0 {
            [at, value, ..] if u32::from_le_bytes(*at) == place => Ok(value[0]),
            _ => Err(Failure::Nonsense),
        }
    }

    pub(crate) fn measure_power(&mut self, band: Band) -> Result<(), L::Error> {
        const IS_FIVE: u32 = 1 << 0;
        const IS_OUTSIDE: u32 = 1 << 8;
        let mut about = if band == Band::Two { 0 } else { IS_FIVE };
        if self.fuse.has_sender_outside(band) {
            about |= IS_OUTSIDE;
        }
        self.measure(Part::Power, about)
    }

    pub(crate) fn correct_power(&mut self, how: Correction) -> Result<(), L::Error> {
        const ASKS: u8 = 1 << 0;
        const CORRECTS: u8 = 1 << 1;
        let mut data = [0; 12];
        data[0] = Part::PowerDifference as u8;
        data[4] = how.has_sender_outside.into();
        data[5] = if how.asks { ASKS } else { CORRECTS };
        data[8..10].copy_from_slice(&how.slopes);
        data[10..].copy_from_slice(&how.offsets);
        self.ask(number::MEASURE, &data)
    }
}

fn words(both: [u32; 2]) -> [u8; 8] {
    let mut data = [0; 8];
    for (four, word) in data.as_chunks_mut().0.iter_mut().zip(both) {
        *four = word.to_le_bytes();
    }
    data
}
