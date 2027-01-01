//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::chip::Chip;
use crate::firmware::{self, Program};
use crate::fuse::{Fuse, INSIDE};
use crate::mac::register;
use crate::order::Light;
use crate::usb::{Bus, port};
use crate::{Failure, Result};
use wifi::{Band, Channel};
use wifi_card::Clock;

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Turning on each one of its parts.
    TurnOn,
    /// Giving it its program.
    Code,
    /// What was written in it when it was made.
    FindOut,
    /// Its registers, and the way in which things go and come.
    Prepare,
    /// The part that is tuned to each channel.
    Radio,
    Ready,
}

/// The others have another radio, and with the numbers of this one it could be damaged.
const CHIP: u32 = 0x7601;

impl<B: Bus> Chip<B> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Whether it is this chip. If it is another one, it is not touched.
    pub fn identify(&mut self) -> Result<(), B::Error> {
        self.check(0)
    }

    /// Waits until the chip says which one it is.
    fn check(&mut self, register: u16) -> Result<(), B::Error> {
        const TRIES: u32 = 100;
        for _ in 0..TRIES {
            match self.link.read(register)? {
                0 | 0xFFFF_FFFF => self.link.sleep(1),
                value if value >> 16 == CHIP => return Ok(()),
                value => return Err(Failure::Model(value)),
            }
        }
        Err(Failure::Silent)
    }

    /// Leaves it as when it has just been plugged in, and with its program working. The file is
    /// [`NAME`](crate::NAME).
    pub fn start(&mut self, program: &[u8]) -> Result<(), B::Error> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once(program, tries > 1) {
                Err(failure @ (Failure::File | Failure::Model(_) | Failure::SwitchedOff)) => {
                    return Err(failure);
                }
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, program: &[u8], is_again: bool) -> Result<(), B::Error> {
        self.step = Step::Identify;
        self.link.restart()?;
        self.identify()?;
        let program = firmware::program(program).ok_or(Failure::File)?;
        self.turn = 0;
        if is_again {
            self.link.reset()?;
        }
        self.step = Step::TurnOn;
        self.turn_on()?;
        self.step = Step::Code;
        self.load(&program)?;
        self.step = Step::FindOut;
        self.fuse = Fuse::read(&self.read_inside()?);
        self.step = Step::Prepare;
        self.prepare()?;
        self.choose_answers()?;
        self.set_radio(true)?;
        self.step = Step::Radio;
        self.prepare_radio()?;
        self.measure_all()?;
        self.go(Channel {
            band: Band::Two,
            number: 1,
        })?;
        self.let_go()?;
        self.set_light(Light::On)?;
        self.step = Step::Ready;
        Ok(())
    }

    fn turn_on(&mut self) -> Result<(), B::Error> {
        const POWER: u16 = 0x80;
        const IS_ON: u32 = 1 << 0;
        const HAS_CLOCK: u32 = 1 << 1;
        const CRYSTAL: u16 = 0x38;
        const WORKS: u32 = 1 << 31;
        const IS_MEASURED: u32 = 1 << 30;
        self.link.change(POWER, HAS_CLOCK, IS_ON)?;
        self.link.sleep(2);
        self.link.change(POWER, 0, HAS_CLOCK)?;
        self.link.sleep(2);
        self.link.change(CRYSTAL, 0, WORKS)?;
        self.link.change(CRYSTAL, 0, IS_MEASURED)
    }

    fn load(&mut self, program: &Program) -> Result<(), B::Error> {
        // It goes on working while it is plugged in, even if the computer is turned off and on.
        if !self.link.is_working()? {
            self.link.load(program)?;
        }
        self.link
            .change(port::PORT, 0, port::SENDS | port::RECEIVES)?;
        self.check(register::WHO)
    }

    fn read_inside(&mut self) -> Result<[u8; INSIDE], B::Error> {
        const ASKS: u16 = 0x24;
        const SAYS: u16 = 0x28;
        const BEGINS: u32 = 1 << 30;
        const PLACE: u32 = 0x3FF << 16;
        const MODE: u32 = 0b11 << 6;
        const IS_EMPTY: u32 = 0x3F;
        let mut all = [0xFF; INSIDE];
        for (at, part) in (0..).step_by(16).zip(all.as_chunks_mut::<16>().0) {
            self.link.change(ASKS, PLACE | MODE, at << 16 | BEGINS)?;
            let said = self.link.until_clear(ASKS, BEGINS, 10)?;
            if said & IS_EMPTY == IS_EMPTY {
                continue;
            }
            for (register, four) in (SAYS..).step_by(4).zip(part.as_chunks_mut().0) {
                *four = self.link.read(register)?.to_le_bytes();
            }
        }
        Ok(all)
    }

    /// It is not going to be used again. It may already have been taken out.
    pub fn stop(&mut self) {
        let _ = self.turn_off();
        let _ = self.link.restart();
    }

    fn turn_off(&mut self) -> Result<(), B::Error> {
        // If it did not get to work, there is nobody to tell it to.
        if self.step == Step::Ready {
            self.stop_all()?;
            self.set_radio(false)?;
            self.link.sleep(10);
            self.link.write(port::PORT, 0)?;
        }
        // From now on it has to be started again.
        self.step = Step::Identify;
        Ok(())
    }
}
