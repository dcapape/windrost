//! The small USB adapters with a MediaTek MT7601.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::Failure;
use wifi_mediatek_7601::{Bus, Chip, NAME};

impl<B: Bus<Error: Debug + PartialEq>> Driver for Chip<B> {
    type Error = B::Error;
    const MAKER: &'static str = "MediaTek";
    const FOLDER: &'static str = "mediatek-old";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<B::Error>> {
        self.identify()?;
        Ok(("MediaTek MT7601", [NAME].into()))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<B::Error>> {
        let [program] = files else {
            return Err(Failure::File);
        };
        self.start(program)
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

    fn receive(&mut self) -> Result<Vec<Report>, Failure<B::Error>> {
        self.receive()
    }

    fn perform(&mut self, action: &Action) -> Result<(), Failure<B::Error>> {
        self.perform(action)
    }
}
