//! The cards of Ralink, whichever way they are reached.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::Failure;
use wifi_ralink::{Chip, Link};

impl<L: Link<Error: Debug + PartialEq>> Driver for Chip<L> {
    type Error = L::Error;
    const MAKER: &'static str = "Ralink";
    const FOLDER: &'static str = "ralink";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<L::Error>> {
        let model = self.identify()?;
        // The oldest ones have no program.
        let file = model.needs_firmware().then(|| model.firmware());
        Ok((model.name(), file.into_iter().collect()))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<L::Error>> {
        self.start(files.first().map_or(&[], Vec::as_slice))
    }

    fn step(&self) -> impl Debug {
        self.step()
    }

    fn stop(&mut self) {
        self.stop();
    }

    fn mac(&self) -> Mac {
        self.mac()
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.abilities()
    }

    fn receive(&mut self) -> Result<Vec<Report>, Failure<L::Error>> {
        self.receive()
    }

    fn perform(&mut self, action: &Action) -> Result<(), Failure<L::Error>> {
        self.perform(action)
    }
}
