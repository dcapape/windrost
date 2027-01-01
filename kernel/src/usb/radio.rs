//! A Bluetooth adapter: the orders go through the control endpoint, what it tells through the
//! interrupt one and the data through the bulk ones.

use super::mediatek::{self, Outcome};
use super::xhci::{Controller, Failure, Pipe, Result};
use crate::bluetooth;
use ::bluetooth::hci::{Joiner, Kind, Packet};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

pub struct Radio {
    slot: u8,
    events: (Pipe, Joiner),
    input: (Pipe, Joiner),
    output: Pipe,
    /// What does not fit in the controller yet.
    waiting: VecDeque<Vec<u8>>,
    /// Only one is used at a time: the first one.
    is_used: bool,
    /// It has no firmware: what it is told would not reach anyone.
    is_deaf: bool,
}

impl Radio {
    pub fn new(slot: u8, events: Pipe, input: Pipe, output: Pipe) -> Self {
        Self {
            slot,
            events: (events, Joiner::new(Kind::Event)),
            input: (input, Joiner::new(Kind::Data)),
            output,
            waiting: VecDeque::new(),
            is_used: false,
            is_deaf: false,
        }
    }

    /// With `can_retry`, it may ask to be met again.
    pub fn start(&mut self, controller: &mut Controller, can_retry: bool) -> Result {
        let (vendor, product) = super::identify(controller, self.slot)?.id();
        if mediatek::is_one(vendor, product) {
            match mediatek::prepare(controller, self.slot, can_retry) {
                Outcome::Ready => {}
                Outcome::Useless => self.is_deaf = true,
                Outcome::Restarted => return Err(Failure::Restarted),
            }
        }
        self.is_used = bluetooth::attach();
        if self.is_used && !self.is_deaf {
            self.events.0.listen(controller);
            self.input.0.listen(controller);
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if core::mem::take(&mut self.is_used) {
            bluetooth::detach();
        }
    }

    pub fn serve(&mut self, controller: &mut Controller) -> Result {
        if !self.is_used {
            return Ok(());
        }
        if self.is_deaf {
            // As it does not answer, it ends up as a broken one.
            bluetooth::exchange(&[]);
            return Ok(());
        }
        let mut received = Vec::new();
        // The events first: they are the ones that say that there is a new connection.
        for (pipe, joiner) in [&mut self.events, &mut self.input] {
            while let Some(data) = pipe.receive(controller)? {
                joiner.push(&data);
                received.extend(core::iter::from_fn(|| joiner.take()));
            }
        }
        for Packet { kind, mut data } in bluetooth::exchange(&received) {
            match kind {
                Kind::Command => {
                    let [low, high] = (data.len() as u16).to_le_bytes();
                    controller.control(self.slot, [0x20, 0, 0, 0, 0, 0, low, high], &mut data)?;
                }
                _ => self.waiting.push_back(data),
            }
        }
        while let Some(data) = self.waiting.front()
            && self.output.send(controller, data)?
        {
            self.waiting.pop_front();
        }
        Ok(())
    }
}
