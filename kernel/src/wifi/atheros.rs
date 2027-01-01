//! The cards of Atheros with an AR9xxx, inside the computer and by USB.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_atheros::usb::{self, Bus, Usb};
use wifi_atheros::{Chip, Link, Model, pci};
use wifi_card::Failure;

/// How each one is given its program, if it has one.
pub trait Way: Link<Error: Debug + PartialEq> {
    fn files(_model: Model) -> Vec<&'static str> {
        Vec::new()
    }

    fn give(&mut self, _files: &[Vec<u8>]) {}
}

impl<S: pci::Slot> Way for pci::Pci<S> {}

impl<B: Bus<Error: Debug + PartialEq>> Way for Usb<B> {
    fn files(model: Model) -> Vec<&'static str> {
        [usb::program(model)].into()
    }

    fn give(&mut self, files: &[Vec<u8>]) {
        if let [file] = files {
            Usb::give(self, file.clone());
        }
    }
}

impl<L: Way> Driver for Chip<L> {
    type Error = L::Error;
    const MAKER: &'static str = "Atheros";
    // The only file already says it.
    const FOLDER: &'static str = "";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<L::Error>> {
        let model = self.model();
        Ok((model.name(), L::files(model)))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<L::Error>> {
        self.link().give(files);
        self.start()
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
