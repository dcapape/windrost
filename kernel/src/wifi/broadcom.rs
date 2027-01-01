//! The cards of Broadcom and Cypress whose chip comes into the networks by itself.

use super::real::Driver;
use ::wifi::security::Skills;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_broadcom::usb::{Bus, Stick};
use wifi_broadcom::{Chip, Slot};
use wifi_card::{Failure, Gone};

macro_rules! driver {
    ($error:ty) => {
        type Error = $error;
        const MAKER: &'static str = "Broadcom";
        // Its files say it, because some are in that of Cypress.
        const FOLDER: &'static str = "";
        const IS_SLOW: bool = true;

        fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<$error>> {
            self.identify()
        }

        fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<$error>> {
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

        fn receive(&mut self) -> Result<Vec<Report>, Failure<$error>> {
            self.receive()
        }

        fn perform(&mut self, action: &Action) -> Result<(), Failure<$error>> {
            self.perform(action)
        }
    };
}

impl<S: Slot> Driver for Chip<S> {
    driver!(Gone);
}

impl<B: Bus<Error: Debug + PartialEq>> Driver for Stick<B> {
    driver!(B::Error);
}
