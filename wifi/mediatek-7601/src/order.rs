//! What is told to its program.

use crate::chip::Chip;
use crate::usb::{Bus, Order};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

mod number {
    pub const SET: u8 = 1;
    pub const LIGHTS: u8 = 16;
    pub const SAVE_POWER: u8 = 20;
    pub const MEASURE: u8 = 31;
}

/// How its light is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum Light {
    On = 0,
    /// It blinks with what is sent.
    Blinks = 2,
}

impl<B: Bus> Chip<B> {
    fn next_turn(&mut self) -> u8 {
        // 0 is for those that do not have an answer.
        self.turn = self.turn % 15 + 1;
        self.turn
    }

    fn tell(&mut self, number: u8, words: &[u32]) -> Result<(), B::Error> {
        self.give(number, 0, words)
    }

    fn give(&mut self, number: u8, turn: u8, words: &[u32]) -> Result<(), B::Error> {
        let data: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.link.order(&Order {
            number,
            turn,
            data: &data,
        })
    }

    /// The answers come through a way of their own.
    pub(crate) fn choose_answers(&mut self) -> Result<(), B::Error> {
        self.tell(number::SET, &[1, 1])
    }

    pub(crate) fn set_light(&mut self, light: Light) -> Result<(), B::Error> {
        self.tell(number::LIGHTS, &[1, light as u32])
    }

    pub(crate) fn set_radio(&mut self, is_on: bool) -> Result<(), B::Error> {
        let how = if is_on { [0x31, 0] } else { [0x30, 1] };
        self.tell(number::SAVE_POWER, &[how[0], how[1], 0, 0])
    }

    /// Has it measure one of the parts of the radio, and waits until it has done it.
    pub(crate) fn measure(&mut self, part: u32, about: u32) -> Result<(), B::Error> {
        const TURN: u32 = 0xF << 16;
        const KIND: u32 = 0xF << 20;
        const PATIENCE: u64 = 1500;
        let turn = self.next_turn();
        self.give(number::MEASURE, turn, &[part, about])?;
        let start = self.link.now();
        loop {
            let waited = self.link.now().saturating_sub(start);
            while let Some(answer) = self.link.answer()? {
                // The others are of something that is no longer waited for.
                if answer & (TURN | KIND) == u32::from(turn) << 16 {
                    return Ok(());
                }
            }
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            self.link.rest(waited);
        }
    }
}
