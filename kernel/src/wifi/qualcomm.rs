//! The cards of Qualcomm Atheros of the QCA988X and QCA6174 families, inside the computer.

use super::real::Driver;
use ::wifi::security::Skills;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::{Failure, Gone, Slot};
use wifi_qualcomm::Chip;

impl<S: Slot> Driver for Chip<S> {
    type Error = Gone;
    const MAKER: &'static str = "Qualcomm Atheros";
    const FOLDER: &'static str = "ath10k";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<Gone>> {
        let (name, files) = self.identify()?;
        Ok((name, files.into()))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<Gone>> {
        self.start(files)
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

    fn skills(&self) -> Skills {
        self.skills()
    }

    fn receive(&mut self) -> Result<Vec<Report>, Failure<Gone>> {
        self.receive()
    }

    fn perform(&mut self, action: &Action) -> Result<(), Failure<Gone>> {
        self.perform(action)
    }
}
