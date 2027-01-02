//! How all the cards are used, whoever makes them: the library of each maker joins its own to this.

use crate::Failure;
use alloc::vec::Vec;
use core::fmt::Debug;
use wifi::security::Skills;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};

/// What the library of each maker knows how to do.
pub trait Driver {
    type Error: Debug + PartialEq;
    /// As it is called, and as the folder of its firmware is called.
    const MAKER: &'static str;
    const FOLDER: &'static str;
    /// For those that do not have them all in the same one.
    fn folder(&self) -> &'static str {
        Self::FOLDER
    }

    /// What it is called, and the files that it needs.
    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<Self::Error>>;
    /// With those files, in the same order.
    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<Self::Error>>;
    /// The last thing that was begun with it.
    fn step(&self) -> impl Debug;
    /// Why its program says that it has failed.
    fn faults(&self) -> Option<[u32; 2]> {
        None
    }
    /// It is not going to be used again.
    fn stop(&mut self) {}

    fn mac(&self) -> Mac;
    fn abilities(&self) -> Vec<(Band, Vec<u8>)>;
    /// What it can do about how a network is protected.
    fn skills(&self) -> Skills {
        Skills::ALL
    }
    /// It comes in by itself, and that takes it a while.
    const IS_SLOW: bool = false;
    fn receive(&mut self) -> Result<Vec<Report>, Failure<Self::Error>>;
    fn perform(&mut self, action: &Action) -> Result<(), Failure<Self::Error>>;
}
