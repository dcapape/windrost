//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::chip::Chip;
use crate::fuse::Fuse;
use crate::link::{Link, Way};
use crate::mac::{order, register, works};
use crate::model::{Kind, Model, Radio, Which};
use crate::{Failure, Result, firmware};
use wifi::{Band, Channel};

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// What was written in it when it was made.
    FindOut,
    /// Giving it its program.
    Code,
    /// Its registers, and the way in which things go and come.
    Prepare,
    /// The part that is tuned to each channel.
    Radio,
    Ready,
}

const MAIL: u16 = 0x7010;
/// Which of the numbered orders it has done, and how.
const ANSWERED: u16 = 0x7014;
const ANSWERS: u16 = 0x701C;
const NEWS: u16 = 0x7024;
const MAIL_OF_BASE: u16 = 0x7028;

impl<L: Link> Chip<L> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which family it is of, and with that the file that it needs.
    pub fn identify(&mut self) -> Result<Model, L::Error> {
        self.step = Step::Identify;
        if self.model.is_73() {
            return self.identify_old();
        }
        if self.model.is_25() {
            self.identify_25()?;
            return Ok(self.model);
        }
        // This one says it where the part of Bluetooth also sees it.
        let at = match self.model {
            Model::Rt3290 => 0,
            _ => register::WHO,
        };
        let value = self.link.read(at)?;
        if [0, !0].contains(&value) {
            return Err(Failure::Silent);
        }
        self.which = Which::read(value).ok_or(Failure::Model(value))?;
        Ok(self.model)
    }

    /// The same adapter was made first with an RT2570 and then with an RT73.
    fn identify_old(&mut self) -> Result<Model, L::Error> {
        let result = self.identify_73();
        if result.is_err() && self.model == Model::Rt73 {
            self.choose_model(Model::Rt2570);
            if self.identify_25().is_err() {
                self.choose_model(Model::Rt73);
            }
        }
        match self.model {
            Model::Rt2570 => Ok(self.model),
            _ => result.map(|()| self.model),
        }
    }

    fn choose_model(&mut self, model: Model) {
        self.model = model;
        self.link.know(model);
    }

    /// Leaves it as when the computer is turned on, and with its program working. For those that do not
    /// need one, `file` does not matter and can be empty.
    pub fn start(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once(file) {
                Err(failure @ (Failure::File | Failure::Model(_) | Failure::SwitchedOff)) => {
                    return Err(failure);
                }
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, file: &[u8]) -> Result<(), L::Error> {
        self.link.restart()?;
        self.step = Step::Identify;
        self.identify()?;
        if self.model.is_73() {
            return self.start_73(file);
        }
        if self.model.is_25() {
            return self.start_25();
        }
        let program = firmware::program(file, self.model, Some(self.which.kind));
        let program = program.ok_or(Failure::File)?;
        self.step = Step::FindOut;
        self.find_out()?;
        self.step = Step::Code;
        self.load(program)?;
        self.step = Step::Prepare;
        self.open()?;
        self.step = Step::Radio;
        self.turn_on()?;
        self.introduce()?;
        self.set_network(None)?;
        self.go(Channel {
            band: Band::Two,
            number: 1,
        })?;
        self.step = Step::Ready;
        Ok(())
    }

    /// Who it is, and what it has.
    fn find_out(&mut self) -> Result<(), L::Error> {
        const CRYSTAL: u16 = 0x5E8;
        const IS_SWITCH: u32 = 1 << 10;
        let inside = self.link.read_inside(Some(self.which.kind))?;
        self.fuse = Fuse::read(&inside, self.which, self.spare);
        self.radio = self
            .fuse
            .radio
            .map_err(|radio| Failure::Model(radio.into()))?;
        let is_new = self.which.kind == Kind::Rt5592;
        if is_new != (self.radio == Radio::Rf5592) {
            return Err(Failure::Model(self.which.version.into()));
        }
        self.is_fast_crystal = is_new && self.link.read(CRYSTAL)? & 1 << 31 != 0;
        self.link.change(register::PINS, 0, IS_SWITCH)?;
        match self.is_allowed()? {
            true => Ok(()),
            false => Err(Failure::SwitchedOff),
        }
    }

    fn load(&mut self, program: &[u8]) -> Result<(), L::Error> {
        const WAKES_ALONE: u16 = 0x1208;
        const MEMORY: u16 = 0x400;
        const IS_READY: u32 = 1 << 7;
        const PATIENCE: u64 = 1000;
        self.link.wake(self.which.kind)?;
        self.link.write(WAKES_ALONE, 0)?;
        self.wait_for_chip()?;
        self.link.prepare(self.which.kind)?;
        self.stop_dma()?;
        self.link.load(program, false)?;
        self.link.until(MEMORY, IS_READY, IS_READY, PATIENCE)?;
        self.stop_dma()?;
        self.link.write(MAIL_OF_BASE, 0)?;
        self.link.write(MAIL, 0)?;
        if L::WAY == Way::Usb {
            self.link.write(NEWS, 0)?;
            self.tell(order::START, 0, [0, 0])?;
        }
        self.link.sleep(1);
        Ok(())
    }

    /// From now on things can go and come.
    fn open(&mut self) -> Result<(), L::Error> {
        if L::WAY == Way::Usb {
            self.tell(order::WAKE, 0xFF, [0, 2])?;
            self.link.sleep(1);
        }
        match self.wait_for_dma() {
            // By PCI the rings that it had do not matter.
            Err(Failure::Silent) if L::WAY == Way::Pci => {}
            result => result?,
        }
        self.link.open()?;
        self.wait_for_dma()?;
        self.prepare_mac()
    }

    fn turn_on(&mut self) -> Result<(), L::Error> {
        const STATE: u16 = 0x1200;
        const IS_BUSY: u32 = 0b11;
        const SENDS: u32 = 1 << 0;
        const RECEIVES: u32 = 1 << 2;
        const WRITES_BACK: u32 = 1 << 6;
        self.link.until(STATE, IS_BUSY, 0, 100)?;
        self.link.write(MAIL_OF_BASE, 0)?;
        self.link.write(MAIL, 0)?;
        if L::WAY == Way::Usb {
            self.link.write(NEWS, 0)?;
        }
        self.tell(order::START, 0, [0, 0])?;
        self.link.sleep(1);
        self.wait_for_base()?;
        self.prepare_baseband()?;
        self.prepare_radio()?;
        let needs_more = [Kind::Rt3070, Kind::Rt3071, Kind::Rt3572].contains(&self.which.kind);
        if L::WAY == Way::Usb && needs_more {
            self.link.pause(200)?;
            self.tell(order::CURRENT, 0, [0, 0])?;
            self.link.pause(10)?;
        }
        // First it can send, then things can move, and only then it hears.
        self.link
            .change(register::WORKS, works::HEARS, works::SENDS)?;
        self.link.pause(50)?;
        self.link
            .change(register::DMA, 0, SENDS | RECEIVES | WRITES_BACK)?;
        self.link
            .change(register::WORKS, 0, works::SENDS | works::HEARS)?;
        for (order, word) in order::LIGHTS.into_iter().zip(self.fuse.lights()) {
            self.tell(order, 0xFF, word.to_le_bytes())?;
        }
        match L::WAY {
            Way::Usb => Ok(()),
            Way::Pci => self.wake_program(),
        }
    }

    /// By PCI, its program does not work well until it has slept once.
    fn wake_program(&mut self) -> Result<(), L::Error> {
        const SLEEPS: u8 = 2;
        const WAKES: u8 = 3;
        self.forget_answers()?;
        self.tell(order::SLEEP, SLEEPS, [0xFF, 2])?;
        self.wait_for_answer(SLEEPS)?;
        self.tell(order::WAKE, WAKES, [0, 0])?;
        self.wait_for_answer(WAKES)
    }

    fn forget_answers(&mut self) -> Result<(), L::Error> {
        self.link.write(ANSWERS, !0)?;
        self.link.write(ANSWERED, !0)
    }

    /// Waits until it says that it has done what had that number. If it does not say it, nothing is
    /// lost.
    fn wait_for_answer(&mut self, number: u8) -> Result<(), L::Error> {
        const PATIENCE: u64 = 20;
        let start = self.link.now();
        loop {
            let waited = self.link.now().saturating_sub(start);
            let is_there = self.link.read(ANSWERED)?.to_le_bytes().contains(&number);
            if is_there || waited >= PATIENCE {
                return self.forget_answers();
            }
            self.link.rest(waited);
        }
    }

    /// Waits until the baseband answers.
    fn wait_for_base(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        self.link.write(MAIL_OF_BASE, 0)?;
        self.link.write(MAIL, 0)?;
        self.link.sleep(1);
        for _ in 0..TRIES {
            if ![0, 0xFF].contains(&self.read_base(0)?) {
                return Ok(());
            }
            self.link.sleep(1);
        }
        Err(Failure::Silent)
    }

    /// It is not going to be used again. By USB it may already have been taken out.
    pub fn stop(&mut self) {
        let _ = self.turn_off();
        let _ = self.link.restart();
    }

    fn turn_off(&mut self) -> Result<(), L::Error> {
        if self.model.is_73() {
            return self.turn_off_73();
        }
        if self.model.is_25() {
            return self.turn_off_25();
        }
        self.stop_dma()?;
        // Even if it is still moving something.
        match self.wait_for_dma() {
            Ok(()) | Err(Failure::Silent) => {}
            Err(failure) => return Err(failure),
        }
        self.link
            .change(register::WORKS, works::SENDS | works::HEARS, 0)?;
        match L::WAY {
            Way::Usb => self.tell(order::SLEEP, 0xFF, [0xFF, 2]),
            Way::Pci => {
                self.forget_answers()?;
                self.tell(order::SLEEP, 1, [0xFF, 1])
            }
        }
    }
}
