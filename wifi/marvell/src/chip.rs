//! The card of PCI Express, for whoever uses it: it is told what to do and it says what it hears.

use crate::card::{Card, WORKS, register};
use crate::files::Program;
use crate::pci::{self, Model, Slot};
use crate::rings::Rings;
use crate::wireless::{Traits, Wireless};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi::security::Skills;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Leaving it as when it is turned on.
    Open,
    Program,
    Prepare,
    Ready,
}

pub struct Chip<S> {
    rings: Rings<S>,
    /// Whether the Bluetooth of an 88W8997 goes through a serial port, once it is known.
    is_by_serial: Option<bool>,
    /// It has been used, and it may be in the middle of anything.
    is_used: bool,
    step: Step,
    wireless: Wireless,
}

impl<S: Slot> Chip<S> {
    /// `model` is what [`pci::find`] says.
    pub fn new(slot: S, model: Model) -> Self {
        Self {
            rings: Rings::new(Card { slot, model }),
            is_by_serial: None,
            is_used: false,
            step: Step::Identify,
            wireless: Wireless::new(Traits {
                has_long_search: true,
                longest: 4096,
                may_prove: model == Model::W8997,
            }),
        }
    }

    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    pub fn mac(&self) -> Mac {
        self.wireless.mac
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.wireless.abilities()
    }

    /// What it can do about how a network is protected, once it has started.
    pub fn skills(&self) -> Skills {
        self.wireless.skills()
    }

    /// Which one it is, and the files that it needs, as they are called with their folder. If its program
    /// was already working it may not be possible to know which of two it needs, and it asks for both.
    pub fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>)> {
        /// The first ones, whose program nobody distributes.
        const FIRST: u32 = 0x1100;
        self.step = Step::Identify;
        self.rings.card.allow(true);
        let state = self.rings.state()?;
        let model = self.rings.card.model;
        let files = match model {
            Model::W8897 => {
                if self.rings.card.revision()? == FIRST {
                    return Err(Failure::Model(model.product() << 16 | FIRST));
                }
                Vec::from([pci::W8897])
            }
            Model::W8997 => {
                if state == 0 {
                    self.find_bluetooth()?;
                }
                match self.is_by_serial {
                    Some(true) => Vec::from([pci::BY_SERIAL]),
                    Some(false) => Vec::from([pci::BY_USB]),
                    None => Vec::from([pci::BY_SERIAL, pci::BY_USB]),
                }
            }
        };
        Ok((model.name(), files))
    }

    /// It only says it before its program starts.
    fn find_bluetooth(&mut self) -> Result<bool> {
        let is_by_serial = match self.is_by_serial {
            Some(known) => known,
            None => self.rings.card.is_by_serial()?,
        };
        self.is_by_serial = Some(is_by_serial);
        Ok(is_by_serial)
    }

    /// Leaves it with its program working. The files go in the order in which they were asked for.
    pub fn start(&mut self, files: &[Vec<u8>]) -> Result<()> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            match self.start_once(files) {
                Err(error @ (Failure::File | Failure::Model(_))) => return Err(error),
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, files: &[Vec<u8>]) -> Result<()> {
        self.wireless.forget();
        self.step = Step::Program;
        if !(1..=2).contains(&files.len()) {
            return Err(Failure::File);
        }
        let programs = files.iter().map(|file| Program::read(file));
        let programs: Vec<Program> = programs.collect::<Result<_>>()?;
        self.step = Step::Open;
        if self.is_used {
            self.rings.card.reset()?;
        }
        self.is_used = true;
        self.rings.card.allow(true);
        self.step = Step::Program;
        self.rings.greet();
        let state = self.rings.state()?;
        // Neither one nor the other is that its Bluetooth is bringing the program of both.
        if state == 0 {
            // With two files, the second one is that of those that do not go through a serial port.
            let is_second = programs.len() == 2 && !self.find_bluetooth()?;
            let which = if is_second { 1 } else { 0 };
            self.rings.bring(&programs[which])?;
        }
        if state != WORKS {
            self.rings.wait_for_program()?;
            self.rings.card.write(register::STATE, WORKS);
        }
        self.step = Step::Prepare;
        self.rings.prepare()?;
        if state == WORKS {
            self.rings.wake()?;
        }
        let about = self.rings.about();
        self.wireless
            .prepare(&mut self.rings, Some(about), state == WORKS)?;
        self.rings.open();
        self.step = Step::Ready;
        Ok(())
    }

    /// Everything that has happened. If its program has failed, it has to be started again, and then
    /// this says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>> {
        self.wireless.receive(&mut self.rings)
    }

    pub fn perform(&mut self, action: &Action) -> Result<()> {
        self.wireless.perform(&mut self.rings, action)
    }

    /// Leaves it stopped, and without touching the memory of the computer. It can be started again.
    pub fn stop(&mut self) {
        // Without having been prepared, there is nothing to say to it.
        if self.step == Step::Ready {
            self.wireless.stop(&mut self.rings);
        }
        self.rings.close();
        self.wireless.forget();
        self.step = Step::Open;
    }
}
