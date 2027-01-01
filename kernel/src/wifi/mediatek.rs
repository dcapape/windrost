//! The cards of MediaTek, whichever way they are reached.

use super::real::Driver;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi_card::Failure;
use wifi_mediatek::{Chip, Link};

impl<L: Link<Error: Debug + PartialEq>> Driver for Chip<L> {
    type Error = L::Error;
    const MAKER: &'static str = "MediaTek";
    const FOLDER: &'static str = "mediatek";

    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<L::Error>> {
        let model = self.identify()?;
        // Here all of them are together, without the folders that some have in linux-firmware.
        let own = |file: &'static str| file.rsplit('/').next().unwrap_or(file);
        let files = [model.patch, model.code].into_iter();
        let files = files.chain(model.more.iter().copied()).map(own);
        Ok((model.name, files.collect()))
    }

    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<L::Error>> {
        let [patch, code, more @ ..] = files else {
            return Err(Failure::File);
        };
        let more: Vec<&[u8]> = more.iter().map(Vec::as_slice).collect();
        self.start_with(patch, code, &more)
    }

    fn step(&self) -> impl Debug {
        self.step()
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
