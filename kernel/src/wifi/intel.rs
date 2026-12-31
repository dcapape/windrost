//! The cards of Intel, which are always inside the computer.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::{Failure, Gone, Slot};
use wifi_intel::Chip;

impl<S: Slot> Driver for Chip<S> {
    type Error = Gone;
    const MAKER: &'static str = "Intel";
    const FOLDER: &'static str = "intel";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<Gone>> {
        let model = self.identify()?;
        Ok((
            model.name,
            [model.file].into_iter().chain(model.more).collect(),
        ))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<Gone>> {
        match files {
            [file] => self.start(file, None),
            [file, more] => self.start(file, Some(more)),
            _ => Err(Failure::File),
        }
    }

    fn step(&self) -> impl Debug {
        self.step()
    }

    fn faults(&self) -> Option<[u32; 2]> {
        self.faults()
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

    fn receive(&mut self) -> Result<Vec<Report>, Failure<Gone>> {
        self.receive()
    }

    fn perform(&mut self, action: &Action) -> Result<(), Failure<Gone>> {
        self.perform(action)
    }
}
