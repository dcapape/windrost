//! The older cards of MediaTek, those of the MT7612 and the MT7610, whichever way they are reached.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::Failure;
use wifi_mediatek_old::{Chip, Link, Model};

impl<L: Link<Error: Debug + PartialEq>> Driver for Chip<L> {
    type Error = L::Error;
    const MAKER: &'static str = "MediaTek";
    const FOLDER: &'static str = "mediatek-old";

    /// Each one is with the license that it has.
    fn folder(&self) -> &'static str {
        match self.model() {
            Some(Model::Mt76x0) => "mediatek",
            _ => Self::FOLDER,
        }
    }

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<L::Error>> {
        self.identify()?;
        let name = match self.model() {
            Some(Model::Mt76x0) => "MediaTek MT76x0",
            _ => "MediaTek MT76x2",
        };
        Ok((name, self.names().into()))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<L::Error>> {
        match files {
            [patch, code] => self.start(patch, code),
            [code] => self.start(&[], code),
            _ => Err(Failure::File),
        }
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
