//! What is said to the program of the chip. The short things are left in one of its four boxes, which
//! are used in turn, and the long ones are sent to it as if they were frames.

use crate::air;
use crate::chip::Chip;
use crate::link::{Link, Queue};
use crate::{Failure, Model, Result};
use wifi_card::network::Body;

/// The boxes, and what has already been said.
#[derive(Default)]
pub(crate) struct Orders {
    turn: u8,
    number: u16,
}

const BUSY: u16 = 0x1CC;
const BOXES: u16 = 0x1D0;
const BOXES_MORE: u16 = 0x1F0;

/// The number that it knows this computer by, among those that it speaks to: it is the only one.
pub(crate) const OWN: u8 = 0;

impl<L: Link> Chip<L> {
    pub(crate) fn forget_orders(&mut self) {
        self.orders = Orders::default();
    }

    /// Something of up to seven bytes, after its number.
    pub(crate) fn order(&mut self, number: u8, about: &[u8]) -> Result<(), L::Error> {
        /// It usually takes less than one, but it may be busy with the radio.
        const SOON: u64 = 100;
        let turn = self.orders.turn;
        let is_busy = 1 << turn;
        match self.link.until_byte(BUSY, is_busy, 0, SOON) {
            Err(Failure::Silent) => return Err(Failure::Fallen),
            result => result?,
        }
        let mut all = [0; 8];
        all[0] = number;
        all[1..=about.len()].copy_from_slice(about);
        let [a, b, c, d, e, f, g, h] = all;
        let at = u16::from(turn) * 4;
        // It looks at them when the first half is written.
        self.link
            .write(BOXES_MORE + at, u32::from_le_bytes([e, f, g, h]))?;
        self.link
            .write(BOXES + at, u32::from_le_bytes([a, b, c, d]))?;
        self.orders.turn = (turn + 1) % 4;
        Ok(())
    }

    fn long_order(&mut self, number: u8, size: u16, about: &[u8]) -> Result<(), L::Error> {
        const SIZE: usize = 32;
        const IS_LONG: u8 = 0xFF;
        let body = Body::new(&[0x01, IS_LONG, number, 0]).half(size);
        let body = body.half(self.orders.number).bytes(about);
        let missing = SIZE - body.0.len();
        let body = body.zeros(missing).0;
        self.orders.number = self.orders.number.wrapping_add(1);
        let before = air::order(&body, L::WAY);
        self.link.send(Queue::Orders, &before, &body)
    }

    /// Where it can write in the memory of what is sent, and which radio it has.
    pub(crate) fn introduce(&mut self) -> Result<(), L::Error> {
        const GENERAL: u8 = 0x0D;
        const RADIO: u8 = 0x11;
        let memory = self.memory();
        let own = memory.program - memory.own;
        self.long_order(GENERAL, 12, &[0, 0, own as u8, 0])?;
        let (kind, antennas) = match self.fuse.antennas {
            1 => (4, 0b0001_0001),
            _ => (2, 0b0011_0011),
        };
        let about = [self.fuse.board, kind, self.cut, antennas];
        self.long_order(RADIO, 16, &about)
    }

    /// Asks its program to adjust the radio to the channel where it is.
    pub(crate) fn order_calibration(&mut self, how: u8) -> Result<(), L::Error> {
        const CALIBRATE: u8 = 0x0E;
        self.long_order(CALIBRATE, 9, &[how])
    }

    /// The radio is adjusted to the channel where it is. It takes a while.
    pub(crate) fn calibrate(&mut self) -> Result<(), L::Error> {
        const STATE: u8 = 0x08;
        const IS_DONE: u32 = 0xABCDE;
        const PATIENCE: u64 = 6000;
        const EACH: u64 = 20;
        const IN_PIECES: u8 = 1 << 1;
        if self.model == Model::Rtl8822c {
            return self.calibrate_8822c();
        }
        if self.model.has_four() {
            return self.calibrate_8814a();
        }
        if self.model.is_older() {
            return self.calibrate_older();
        }
        if self.model == Model::Rtl8723d {
            return self.calibrate_8723d();
        }
        let is_in_pieces = self.model == Model::Rtl8821c && self.is_in();
        let how = if is_in_pieces { IN_PIECES } else { 0 };
        self.order_calibration(how)?;
        let start = self.link.now();
        while self.read_radio(0, STATE)? != IS_DONE {
            if self.link.now().saturating_sub(start) > PATIENCE {
                // It hears worse, but it hears.
                break;
            }
            self.link.sleep(EACH);
        }
        self.write_radio(0, STATE, !0, 0)
    }

    pub(crate) fn say_connected(&mut self, is_in: bool) -> Result<(), L::Error> {
        if is_in {
            const PORT: u8 = 0;
            self.order(0x2C, &[PORT, OWN])?;
        }
        self.order(0x01, &[is_in.into(), OWN])
    }

    /// How well the network is heard, from 0 to 100.
    pub(crate) fn say_signal(&mut self, signal: u8) -> Result<(), L::Error> {
        self.order(0x42, &[OWN, 0, signal])
    }
}
