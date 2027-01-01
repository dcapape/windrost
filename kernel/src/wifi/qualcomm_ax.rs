//! The cards of Qualcomm from the QCA6390 on, such as the WCN6855, inside the computer.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::{Failure, Gone, Slot};
use wifi_qualcomm_ax::Chip;

impl<S: Slot> Driver for Chip<S> {
    type Error = Gone;
    const MAKER: &'static str = "Qualcomm";
    const FOLDER: &'static str = "ath11k";

    fn folder(&self) -> &'static str {
        self.folder()
    }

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

    fn receive(&mut self) -> Result<Vec<Report>, Failure<Gone>> {
        self.receive()
    }

    fn perform(&mut self, action: &Action) -> Result<(), Failure<Gone>> {
        self.perform(action)
    }
}
