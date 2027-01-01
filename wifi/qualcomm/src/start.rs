//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::boot;
use crate::chip::Chip;
use crate::country;
use crate::engines::{engine, place};
use crate::frames::Frames;
use crate::pci::Model;
use crate::wmi::{Lent, POWER, card, own, service};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Slot;

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Leaving it as when it is turned on.
    Open,
    /// Finding out which board it is.
    Board,
    Program,
    /// Coming to an agreement with the program that has just started.
    Agree,
    FindOut,
    Prepare,
    /// The part that takes care of the frames.
    Frames,
    Ready,
}

impl<S: Slot> Chip<S> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is, and the files that it needs, as they are called inside of `ath10k`.
    pub fn identify(&mut self) -> Result<(&'static str, [&'static str; 2])> {
        let model = self.find_model()?;
        Ok((model.name, model.files))
    }

    fn find_model(&mut self) -> Result<&'static Model> {
        self.step = Step::Identify;
        self.restart()?;
        let version = self.link.engines.version()?;
        let model = boot::model(self.family, version)?;
        self.model = Some(model);
        Ok(model)
    }

    fn restart(&mut self) -> Result<()> {
        self.link.engines.restart(self.family)?;
        self.link.engines.listen(engine::START_IN);
        Ok(())
    }

    /// Leaves it as when the computer is turned on, and with its program working. The files go in the
    /// order in which they were asked for.
    pub fn start(&mut self, files: &[Vec<u8>]) -> Result<()> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            match self.start_once(files) {
                Err(error @ (Failure::File | Failure::Model(_) | Failure::SwitchedOff)) => {
                    return Err(error);
                }
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, files: &[Vec<u8>]) -> Result<()> {
        const PATIENCE: u64 = 5000;
        let model = match self.model {
            Some(model) => model,
            None => self.find_model()?,
        };
        self.forget(model.dialect);
        self.step = Step::Open;
        self.restart()?;
        if model.has_boards && self.name.is_none() {
            self.step = Step::Board;
            let file = files.first().ok_or(Failure::File)?;
            self.name = Some(self.link.engines.name(file, &self.board)?);
            self.restart()?;
        }
        self.step = Step::Program;
        let name = self.name.as_deref();
        let engines = &mut self.link.engines;
        self.features = engines.bring(model, files, &self.board, name)?;
        engines.listen(engine::ORDERS_IN);
        if engines.places.has_frames_in {
            engines.listen(engine::FRAMES_IN);
        }
        self.step = Step::Agree;
        self.link.open()?;

        self.step = Step::FindOut;
        self.wait(PATIENCE, |own| own.noted.services.is_some())?;
        self.services = self.noted.services.take().unwrap_or_default();
        let lent = self.lend()?;
        let dialect = self.dialect;
        let puts_in_order = self.services.has(dialect, service::PUTS_IN_ORDER);
        self.order(dialect.init(&lent, puts_in_order))?;
        self.wait(PATIENCE, |own| own.noted.ready.is_some())?;
        let mac = self.noted.ready.unwrap_or_default();
        // It has one, and it is not one of those of a group.
        if mac == [0; 6] || mac[0] & 1 != 0 {
            return Err(Failure::Nonsense);
        }
        self.mac = mac;
        self.order(dialect.own_address(mac))?;

        self.step = Step::Prepare;
        self.prepare()?;
        self.step = Step::Frames;
        self.open_frames()?;
        self.create()?;
        if self.noted.is_off {
            return Err(Failure::SwitchedOff);
        }
        self.step = Step::Ready;
        Ok(())
    }

    /// Gives its program the memory that it has asked for.
    fn lend(&mut self) -> Result<Vec<Lent>> {
        const EMPTY: [u8; 1024] = [0; 1024];
        let address = self.link.engines.slot.address();
        let (mut at, mut lent) = (0, Vec::new());
        for one in &self.services.wanted {
            // There is no more for it.
            if one.size > place::LENT_SIZE - at {
                return Err(Failure::Refused);
            }
            if one.size == 0 {
                continue;
            }
            lent.push(Lent {
                number: one.number,
                address: address + (place::LENT + at) as u32,
                size: one.size as u32,
            });
            at += one.size;
        }
        for piece in (0..at).step_by(EMPTY.len()) {
            let size = EMPTY.len().min(at - piece);
            let own = place::LENT + piece;
            self.link.engines.slot.store(own, &EMPTY[..size]);
        }
        Ok(lent)
    }

    /// How the whole card works.
    fn prepare(&mut self) -> Result<()> {
        /// Which pin it is, and that the radio is on when it is high.
        const SWITCH: u32 = 16 | 1 << 6;
        let dialect = self.dialect;
        let rules = country::rules(self.services.rules);
        let rules = rules.ok_or(Failure::Model(self.services.rules))?;
        if self.services.has_switch && !self.family.is_old() {
            self.order(dialect.set_card(card::SWITCH, SWITCH))?;
            self.order(dialect.set_card(card::SWITCH_WORKS, 1))?;
        }
        self.order(dialect.set_card(card::PROTECTS_PRIORITIES, 1))?;
        self.order(dialect.set_card(card::CHANGES_WIDTH, 1))?;
        if self.services.has(dialect, service::BURSTS) {
            self.order(dialect.set_card(card::BURSTS, 0))?;
        }
        self.order(dialect.set_card(card::SAVES_WHEN_IDLE, 1))?;
        let antennas = (1 << self.antennas()) - 1;
        self.order(dialect.set_card(card::SENDS_WITH, antennas))?;
        self.order(dialect.set_card(card::RECEIVES_WITH, antennas))?;
        self.order(dialect.set_card(card::ARP_PRIORITY, 0))?;
        self.order(dialect.set_card(card::AVOIDS_NOISE, 1))?;
        self.order(dialect.channels(self.channels()))?;
        self.order(dialect.rules(rules))
    }

    /// The way in and out of the frames.
    fn open_frames(&mut self) -> Result<()> {
        const PATIENCE: u64 = 3000;
        const KNOWN: core::ops::RangeInclusive<u8> = 2..=3;
        self.frames.give(&mut self.link.engines);
        Frames::ask_version(&mut self.link)?;
        self.wait(PATIENCE, |own| own.noted.version.is_some())?;
        let version = self.noted.version.unwrap_or_default();
        if !KNOWN.contains(&version.0) {
            return Err(Failure::Nonsense);
        }
        self.frames.version = version;
        self.frames.tell_ring(&mut self.link)
    }

    /// Waits until it has done everything that it has been told.
    fn echo(&mut self) -> Result<()> {
        const PATIENCE: u64 = 3000;
        self.noted.has_echoed = false;
        self.order(self.dialect.echo())?;
        self.wait(PATIENCE, |own| own.noted.has_echoed)
    }

    /// The network interface, which is always the same one.
    fn create(&mut self) -> Result<()> {
        const HALVES: u32 = POWER * 2;
        /// It never asks for room because of how long a frame is.
        const NEVER: u32 = u32::MAX;
        /// It listens all the time.
        const AWAKE: [(u32, u32); 3] = [(0, 0), (1, 1), (2, 0)];
        const NATIVE: u32 = 1;
        let dialect = self.dialect;
        // Some only let what comes from the air through after one has been deleted.
        self.order(dialect.create(self.mac))?;
        self.order(dialect.delete())?;
        self.echo()?;
        self.order(dialect.create(self.mac))?;
        if self.services.has(dialect, service::KEEPS_ALIVE) {
            self.order(dialect.keep_quiet())?;
        }
        self.order(dialect.set_own(own::FRAMES, NATIVE))?;
        self.order(dialect.set_own(own::ANTENNAS, self.antennas().into()))?;
        for (which, value) in AWAKE {
            self.order(dialect.save_power_how(which, value))?;
        }
        self.order(dialect.set_own(own::ASKS_FIRST_FROM, NEVER))?;
        self.order(dialect.set_card(card::POWER_TWO, HALVES))?;
        self.order(dialect.set_card(card::POWER_FIVE, HALVES))?;
        self.echo()
    }

    /// Leaves it without working.
    pub fn stop(&mut self) {
        self.link.engines.close();
        self.forget(self.dialect);
    }
}
