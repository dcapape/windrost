//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::chip::Chip;
use crate::firmware::Program;
use crate::fuse::Fuse;
use crate::link::{CONFIG, Link, Way};
use crate::mac::register;
use crate::{Failure, Model, Result, firmware};
use wifi::{Band, Channel};
use wifi_card::wide::Place;

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Turning on each one of its parts.
    TurnOn,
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

/// The others have another radio, and with the numbers of this one it could be damaged.
fn model(chip: u16, way: Way) -> Option<Model> {
    match (chip, way) {
        (0x7602 | 0x7612 | 0x7632 | 0x7662, _) => Some(Model::Mt76x2),
        (0x7610, _) => Some(Model::Mt76x0),
        // By USB nobody says which program they need.
        (0x7630 | 0x7650, Way::Pci) => Some(Model::Mt76x0),
        _ => None,
    }
}

impl<L: Link> Chip<L> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which chip it is. Those that are not known are not touched.
    pub fn identify(&mut self) -> Result<(), L::Error> {
        self.step = Step::Identify;
        let mut value = self.link.read(0)?;
        if L::WAY == Way::Pci && [0, !0].contains(&value) {
            self.reset(false)?;
            value = self.link.read(0)?;
        }
        if [0, !0].contains(&value) {
            return Err(Failure::Silent);
        }
        let [chip, version] = [(value >> 16) as u16, value as u16];
        if model(chip, L::WAY).is_none() {
            return Err(Failure::Model(value));
        }
        (self.chip, self.version) = (chip, version);
        Ok(())
    }

    /// Which family it is of, once it has been identified.
    pub fn model(&self) -> Option<Model> {
        model(self.chip, L::WAY)
    }

    /// The files that it needs, by their names in `linux-firmware`, once it has been identified.
    pub fn names(&self) -> &'static [&'static str] {
        match (self.chip, L::WAY) {
            (0x7610, Way::Usb) => &firmware::USB_SINGLE,
            (0x7610, Way::Pci) => &firmware::PCI_SINGLE,
            _ if self.is_single() => &firmware::SHARED_SINGLE,
            _ => &firmware::NAMES,
        }
    }

    /// Leaves it as when the computer is turned on, and with its program working. The files are the
    /// ones of `names`, in that order. Those that only need one do not look at the first.
    pub fn start(&mut self, patch: &[u8], program: &[u8]) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once(patch, program) {
                Err(failure @ (Failure::File | Failure::Model(_) | Failure::SwitchedOff)) => {
                    return Err(failure);
                }
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, patch: &[u8], program: &[u8]) -> Result<(), L::Error> {
        self.link.restart()?;
        self.step = Step::Identify;
        self.identify()?;
        if self.is_single() {
            self.start_single(program)?;
            return self.begin();
        }
        if L::WAY == Way::Pci {
            self.reset(false)?;
        }
        let patch = firmware::patch(patch).ok_or(Failure::File)?;
        let mut program = firmware::program(program).ok_or(Failure::File)?;
        // What is measured the first time is lost each time that it is turned off.
        self.was_tuned = false;
        self.turn = 0;
        match L::WAY {
            Way::Usb => {
                self.step = Step::FindOut;
                self.find_out()?;
                self.step = Step::TurnOn;
                self.turn_on()?;
                self.wait_for_chip()?;
                self.step = Step::Code;
                self.load(patch, &program)?;
                self.wait_for_dma(100)?;
                self.wait_for_chip()?;
                self.link.open()?;
                self.choose_answers()?;
                self.set_radio(true)?;
                self.step = Step::Prepare;
                self.prepare()?;
                self.link.until(register::STATE, 0b11, 0, 100)?;
                self.link.put(0x2A4, 0xFF, 0x1E)?;
                self.link.write(register::TURNS, 0x583F)?;
                self.step = Step::Radio;
                self.load_usual()?;
                self.open_antennas()?;
                self.hold_all()?;
                self.let_go()?;
            }
            Way::Pci => {
                self.step = Step::TurnOn;
                self.stop_dma()?;
                self.turn_on()?;
                self.step = Step::FindOut;
                self.find_out()?;
                program.has_other_crystal = self.fuse.crystal() == 1;
                self.step = Step::Prepare;
                self.prepare()?;
                for _ in 0..16 {
                    self.link.read(register::SENT)?;
                }
                self.set_slot(9)?;
                self.link.open()?;
                self.let_go()?;
                self.step = Step::Code;
                self.load(patch, &program)?;
                self.choose_answers()?;
                self.hold()?;
                self.step = Step::Radio;
                self.let_go()?;
                self.set_radio(true)?;
                self.load_usual()?;
                self.save_bus()?;
            }
        }
        self.begin()
    }

    /// From here on it can already hear.
    fn begin(&mut self) -> Result<(), L::Error> {
        self.set_network(None)?;
        let first = [Band::Two, Band::Five]
            .into_iter()
            .find(|&band| self.has(band));
        let channel = match first {
            Some(Band::Five) => Channel {
                band: Band::Five,
                number: 36,
            },
            _ => Channel {
                band: Band::Two,
                number: 1,
            },
        };
        self.go(Place::narrow(channel), true)?;
        self.step = Step::Ready;
        Ok(())
    }

    fn prepare(&mut self) -> Result<(), L::Error> {
        self.prepare_mac()?;
        self.finish_mac()?;
        self.introduce()?;
        self.forget_others()?;
        self.prepare_beacons()
    }

    /// Who it is, and what it has.
    fn find_out(&mut self) -> Result<(), L::Error> {
        let mut inside = self.link.read_inside()?;
        if L::WAY == Way::Pci {
            const IS_MADE_UP: u8 = 1 << 1;
            const MAC: usize = 4;
            inside[MAC] &= !IS_MADE_UP;
        }
        let fuse = Fuse::read(inside);
        // Some have it written by who made the computer, somewhere else.
        self.mac = fuse.mac().ok_or(Failure::Nonsense)?;
        let card = fuse.card();
        if L::WAY == Way::Pci && model(card, L::WAY) != Some(Model::Mt76x2) {
            return Err(Failure::Model(card.into()));
        }
        self.fuse = fuse;
        Ok(())
    }

    pub(crate) fn stop_dma(&mut self) -> Result<(), L::Error> {
        const KEPT: u32 = 0b11 << 4 | 1 << 7 | 0xFF << 8;
        const WRITES_BACK: u32 = 1 << 6;
        self.link.change(register::DMA, !KEPT, WRITES_BACK)
    }

    /// Leaves it as if it had just been plugged in, turned on or not.
    fn reset(&mut self, is_on: bool) -> Result<(), L::Error> {
        const POWER: u32 = 0x80;
        const IS_ON: u32 = 1 << 0;
        const HAS_CLOCK: u32 = 1 << 1;
        const RESETS: u32 = 1 << 2;
        const RESETS_AIR: u32 = 1 << 5;
        let mut value = self.link.read(POWER)? & !RESETS_AIR;
        if value & IS_ON != 0 {
            self.link.write(POWER, value | RESETS)?;
            self.link.pause(20)?;
            value &= !RESETS;
        }
        self.link.write(POWER, value)?;
        self.link.pause(20)?;
        let both = IS_ON | HAS_CLOCK;
        let value = if is_on { value | both } else { value & !both };
        self.link.write(POWER, value)?;
        self.link.pause(20)
    }

    fn turn_on(&mut self) -> Result<(), L::Error> {
        const PARTS: u32 = CONFIG | 0x148;
        const ARE_ON: u32 = 1 << 28 | 0b11 << 12;
        const RADIO: u32 = CONFIG | 0x130;
        const REST: u32 = CONFIG | 0x14C;
        self.reset(true)?;
        self.link.change(PARTS, 0, 1)?;
        match self.link.until(PARTS, ARE_ON, ARE_ON, 2) {
            // It goes on all the same, as if it had said it.
            Ok(()) | Err(Failure::Silent) => {}
            Err(failure) => return Err(failure),
        }
        self.link.change(PARTS, 0x7F << 16, 0)?;
        self.link.pause(10)?;
        self.link.change(PARTS, 0xF << 24, 0)?;
        self.link.pause(10)?;
        self.link.change(PARTS, 0, 0xF << 24)?;
        self.link.change(PARTS, 0xFFF, 0)?;
        self.link.change(CONFIG | 0x1204, 1 << 3, 0)?;
        self.link.change(CONFIG | 0x80, 0, 1)?;
        self.link.change(CONFIG | 0x64, 1 << 18, 0)?;
        for which in [0, 8] {
            self.link.change(RADIO, 0, 1 << which)?;
            self.link.pause(10)?;
            self.link.change(RADIO, 0, 0b11_1010 << which)?;
            self.link.pause(10)?;
            self.link.change(RADIO, 1 << 2 << which, 0)?;
            self.link.pause(10)?;
            self.link.change(RADIO, 0, 1 << 0 | 1 << 16)?;
            self.link.pause(1)?;
            self.link.change(CONFIG | 0x1C, 0xFF, 0)?;
            self.link.change(CONFIG | 0x1C, 0, 0x30)?;
            self.link.write(CONFIG | 0x14, 0x484F)?;
            self.link.pause(1)?;
            self.link.change(RADIO, 0, 1 << 17)?;
            self.link.pause(150)?;
            self.link.change(RADIO, 1 << 16, 0)?;
            self.link.pause(50)?;
            self.link.change(REST, 0, 0b11 << 19)?;
            self.link.change(0x530, 0, 0xF)?;
        }
        Ok(())
    }

    fn load(&mut self, patch: &[u8], program: &Program) -> Result<(), L::Error> {
        self.correct(patch)?;
        let is_new = self.version >= crate::air::version::THIRD;
        self.link.put_program(program, is_new)
    }

    /// Puts what corrects the program that it has inside, unless it already has it.
    fn correct(&mut self, patch: &[u8]) -> Result<(), L::Error> {
        /// Most of them share that program with Bluetooth, and only one can touch it at once.
        const TURN: u32 = 0x7BC;
        const IS_FREE: u32 = 1;
        let is_shared = !self.is_7612();
        let (at, bit) = match self.version >= crate::air::version::THIRD {
            true => (0x708, 1 << 0),
            false => (0x730, 1 << 1),
        };
        if !is_shared {
            self.link.put_patch(patch)?;
            return self.link.until(at, bit, bit, 2000);
        }
        self.link.until(TURN, !0, IS_FREE, 600)?;
        let result = self.correct_shared(patch, at, bit);
        self.link.write(TURN, IS_FREE)?;
        result
    }

    fn correct_shared(&mut self, patch: &[u8], at: u32, bit: u32) -> Result<(), L::Error> {
        if self.link.read(at)? & bit != 0 {
            return Ok(());
        }
        self.link.put_patch(patch)?;
        self.link.until(at, bit, bit, 2000)
    }

    /// By PCI Express, how it sleeps when there is nothing to say.
    fn save_bus(&mut self) -> Result<(), L::Error> {
        self.link.put(CONFIG | 0x5A10, 0x1F << 16, 0x9)?;
        self.link.put(CONFIG | 0x5A0C, 0xF << 28, 0xF)?;
        self.link.put(CONFIG | 0x5C58, 0b11 << 6, 0b11)
    }

    /// It is not going to be used again. By USB it may already have been taken out.
    pub fn stop(&mut self) {
        let _ = self.turn_off();
        let _ = self.link.restart();
    }

    fn turn_off(&mut self) -> Result<(), L::Error> {
        const SIGNAL: u32 = 0x718;
        if self.is_single() {
            return self.turn_off_single();
        }
        // If it did not get to work, there is nobody to tell it to.
        if self.step == Step::Ready {
            self.set_radio(false)?;
            self.hold()?;
        }
        if L::WAY == Way::Pci {
            self.stop_dma()?;
            self.link.write(SIGNAL, 1)?;
            self.link.sleep(20);
        }
        self.reset(false)
    }
}
