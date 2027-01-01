//! How the computer and the chip talk through USB. There are neither registers nor calls: what is sent is
//! taken, and each thing goes in its own transfer.

use crate::files::Program;
use crate::orders::{Came, Carrier, word};
use crate::usb::{Bus, Way};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

/// What goes before the orders and their answers, and before the news.
const ORDER: u32 = 0xF00D_FACE;
const NEWS: u32 = 0xBEEF_FACE;

pub(crate) struct Cable<B> {
    bus: B,
}

impl<B: Bus> Cable<B> {
    pub fn new(bus: B) -> Self {
        Self { bus }
    }

    /// What it was saying is not of now. If it fails, what comes later does too.
    pub fn forget(&mut self) {
        const MOST: usize = 256;
        for _ in 0..MOST {
            if !matches!(self.bus.receive(), Ok(Some(_))) {
                break;
            }
        }
    }

    /// Brings it its program, one block after another. It answers each one.
    pub fn bring(&mut self, program: &Program) -> Result<(), B::Error> {
        const IS_ANOTHER: u32 = 1 << 31;
        // The first one is empty, to know whether its Bluetooth is already receiving the program of both.
        let answer = self.bring_block(&[0; 20], 0, |_| true)?;
        if answer & IS_ANOTHER != 0 {
            return Ok(());
        }
        for (number, block) in (1..).zip(&program.blocks) {
            let number: u32 = number;
            let message = [block.header, &number.to_le_bytes(), block.data].concat();
            self.bring_block(&message, number, |answer| answer == 0)?;
        }
        Ok(())
    }

    /// Returns what it answers, once it is right.
    fn bring_block(
        &mut self,
        message: &[u8],
        number: u32,
        is_right: impl Fn(u32) -> bool,
    ) -> Result<u32, B::Error> {
        const TRIES: u32 = 3;
        const PATIENCE: u64 = 100;
        let packet = self.bus.packet(Way::Orders).max(1);
        let mut message = message.to_vec();
        // One of only whole packets would seem to go on.
        if message.len().is_multiple_of(packet) {
            message.push(0);
        }
        let mut failure = Failure::Silent;
        for _ in 0..TRIES {
            self.bus.send(Way::Orders, &message).map_err(Failure::Bus)?;
            let begun = self.now();
            loop {
                let came = self.bus.receive().map_err(Failure::Bus)?;
                if let Some((Way::Orders, data)) = came
                    && let (Some(answer), Some(own)) = (word(&data, 0), word(&data, 4))
                    // It may still be saying something of the previous one.
                    && own == number
                {
                    if is_right(answer) {
                        return Ok(answer);
                    }
                    failure = Failure::Refused;
                    break;
                }
                let waited = self.now().saturating_sub(begun);
                if waited >= PATIENCE {
                    failure = Failure::Silent;
                    break;
                }
                self.rest(waited);
            }
        }
        Err(failure)
    }

    /// With its program, it goes from the bus to come back as another one. That is the only thing that says
    /// that it works.
    pub fn wait_to_go(&mut self) -> Failure<B::Error> {
        const PATIENCE: u64 = 15_000;
        let begun = self.now();
        while self.now().saturating_sub(begun) < PATIENCE {
            if let Err(error) = self.bus.receive() {
                return Failure::Bus(error);
            }
            self.sleep(10);
        }
        Failure::Silent
    }

    fn put(&mut self, way: Way, data: &[u8]) -> Result<(), B::Error> {
        self.bus.send(way, data).map_err(Failure::Bus)?;
        // Whole packets do not say that they are the last ones.
        if data.len().is_multiple_of(self.bus.packet(way).max(1)) {
            self.bus.send(way, &[]).map_err(Failure::Bus)?;
        }
        Ok(())
    }
}

impl<B: Bus> Clock for Cable<B> {
    fn now(&self) -> u64 {
        self.bus.now()
    }

    fn rest(&mut self, waited: u64) {
        self.bus.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.bus.sleep(milliseconds);
    }
}

impl<B: Bus> Carrier for Cable<B> {
    type Error = B::Error;

    fn order(&mut self, order: &[u8]) -> Result<(), B::Error> {
        let message = [&ORDER.to_le_bytes(), order].concat();
        self.put(Way::Orders, &message)
    }

    fn send(&mut self, frame: &[u8]) -> Result<bool, B::Error> {
        self.put(Way::Frames, frame)?;
        Ok(true)
    }

    fn look(&mut self, room: usize, came: &mut Vec<Came>) -> Result<bool, B::Error> {
        /// So that the others also have their turn.
        const MOST: usize = 256;
        let mut frames = 0;
        for count in 0..MOST {
            let Some((way, mut data)) = self.bus.receive().map_err(Failure::Bus)? else {
                return Ok(count > 0);
            };
            if way == Way::Frames {
                // Nobody is taking them, and memory has an end.
                if frames < room {
                    came.push(Came::Frame(data));
                }
                frames += 1;
                continue;
            }
            match word(&data, 0) {
                Some(ORDER) => came.push(Came::Answer(data.split_off(4))),
                Some(NEWS) => came.push(Came::News(data.split_off(4))),
                _ => {}
            }
        }
        Ok(true)
    }

    /// One that is no longer there says it on its own.
    fn check(&mut self) -> Result<(), B::Error> {
        Ok(())
    }
}
