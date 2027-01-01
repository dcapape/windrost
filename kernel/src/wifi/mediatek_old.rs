//! The older cards of MediaTek, those of the MT7612, whichever way they are reached.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::Failure;
use wifi_mediatek_old::{Chip, Link, NAMES};

impl<L: Link<Error: Debug + PartialEq>> Driver for Chip<L> {
    type Error = L::Error;
    const MAKER: &'static str = "MediaTek";
    const FOLDER: &'static str = "mediatek-old";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<L::Error>> {
        self.identify()?;
        Ok(("MediaTek MT76x2", NAMES.into()))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<L::Error>> {
        let [patch, code] = files else {
            return Err(Failure::File);
        };
        self.start(patch, code)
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
