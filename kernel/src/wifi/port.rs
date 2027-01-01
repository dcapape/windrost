//! A made-up wifi card on the second serial port, for the tests: no real one is there. It says who it
//! is as soon as it is turned on, and that is how it is told from a Bluetooth radio.

use super::Card;
use crate::scheduler;
use crate::second::Second;
use ::wifi::station::Action;
use ::wifi::wire::{self, Joiner, Report};
use ::wifi::{Band, Mac};
use alloc::vec::Vec;

pub struct Port {
    port: Second,
    joiner: Joiner,
    mac: Mac,
}

impl Port {
    /// If there is something else on the port, or nothing, it gives it back.
    pub fn find(mut port: Second) -> Result<Self, Second> {
        /// It says it every 40 ms, and one that was cut by a restart spoils the next one too.
        const TRIES: u32 = 30;
        let mut joiner = Joiner::default();
        for _ in 0..TRIES {
            port.read(|byte| joiner.push(&[byte]));
            if let Some(Report::Hello(mac)) = joiner.take_report() {
                port.queue(&wire::start());
                return Ok(Self { port, joiner, mac });
            }
            scheduler::sleep_ms(10);
        }
        Err(port)
    }
}

impl Card for Port {
    fn name(&self) -> &'static str {
        "de pruebas"
    }

    fn mac(&self) -> Mac {
        self.mac
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        Vec::new()
    }

    fn receive(&mut self) -> Vec<Report> {
        self.port.write();
        self.port.read(|byte| self.joiner.push(&[byte]));
        core::iter::from_fn(|| self.joiner.take_report()).collect()
    }

    fn perform(&mut self, action: &Action) {
        self.port.queue(&wire::write_action(action));
        self.port.write();
    }
}
