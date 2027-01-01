//! The card of PCI Express, for whoever uses it: it is told what to do and it says what it hears.

use crate::cores::Card;
use crate::files::{self, Program};
use crate::pci::{self, Board, Model, Slot};
use crate::rings::Rings;
use crate::wireless::Wireless;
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
    /// Coming to an agreement with the program that has just started.
    Agree,
    Prepare,
    Ready,
}

pub struct Chip<S> {
    rings: Rings<S>,
    board: Board,
    model: Option<&'static Model>,
    step: Step,
    wireless: Wireless,
}

impl<S: Slot> Chip<S> {
    /// `None` if it is not one of these cards.
    pub fn new(slot: S, board: Board) -> Option<Self> {
        const BROADCOM: u16 = 0x14E4;
        pci::is_one(BROADCOM, board.product).then(|| Self {
            rings: Rings::new(Card::new(slot)),
            board,
            model: None,
            step: Step::Identify,
            wireless: Wireless::new(),
        })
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

    /// Which one it is, and the files that it needs, as they are called with their folder.
    pub fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>)> {
        let model = self.find_model()?;
        let files = [Some(model.program), model.limits, self.settings()];
        Ok((model.name, files.into_iter().flatten().collect()))
    }

    fn find_model(&mut self) -> Result<&'static Model> {
        self.step = Step::Identify;
        let card = &mut self.rings.card;
        card.identify()?;
        let model = pci::find(card.chip, card.revision).ok_or(Failure::Model(card.chip))?;
        self.model = Some(model);
        Ok(model)
    }

    fn settings(&self) -> Option<&'static str> {
        let card = &self.rings.card;
        pci::settings(card.chip, card.revision, &self.board.computer)
    }

    /// Leaves it as when the computer is turned on, and with its program working. The files go in the
    /// order in which they were asked for.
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
        self.rings.forget();
        self.wireless.forget();
        let model = self.find_model()?;
        let mut files = files.iter();
        let mut next = || files.next().ok_or(Failure::File);
        let program = Program::read(next()?)?;
        let limits = match model.limits {
            Some(_) => Some(&next()?[..]),
            None => None,
        };
        if let Some(limits) = limits {
            files::check_limits(limits)?;
        }
        let settings = match self.settings() {
            Some(_) => Some(self.board.read_settings(next()?).ok_or(Failure::File)?),
            None => None,
        };

        self.step = Step::Open;
        self.rings.reset()?;
        self.step = Step::Program;
        let apart = self.board.has_apart_amplifiers();
        let told = match self.rings.bring(&program, settings.as_ref(), apart) {
            // These may not know their board on their own, and then somebody has to have written it.
            Err(Failure::Silent) if self.rings.card.chip == 0x4356 && settings.is_none() => {
                return Err(Failure::Model(0x4356));
            }
            result => result?,
        };
        self.step = Step::Agree;
        self.rings.open(told)?;
        self.step = Step::Prepare;
        let spare = self.board.spare;
        self.wireless.prepare(&mut self.rings, limits, spare)?;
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
        // If it is no longer there, it is already stopped.
        let _ = self.rings.reset();
        self.rings.forget();
        self.wireless.forget();
        self.step = Step::Open;
    }
}
