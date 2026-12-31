//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::chip::Chip;
use crate::firmware::Firmware;
use crate::link::{Link, Way};
use crate::mac::{FILTER, ITS_BEACONS, LETS_IN};
use crate::{Failure, Model, Result};
use wifi::{Band, Channel};

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Giving it power.
    Open,
    Code,
    /// What was written in it when it was made. It says it with its program already working.
    FindOut,
    /// Its memory and its queues.
    Prepare,
    Radio,
    Ready,
}

impl<L: Link> Chip<L> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is, and with that the file that it needs.
    pub fn identify(&mut self) -> Result<Model, L::Error> {
        self.step = Step::Identify;
        const VERSION: u16 = 0xF0;
        const HAS_TWO: u32 = 1 << 27;
        let version = self.link.read(VERSION)?;
        if [0, !0].contains(&version) {
            return Err(Failure::Silent);
        }
        self.cut = (version >> 12 & 0xF) as u8;
        self.radios = match self.model {
            Model::Rtl8822b if version & HAS_TWO != 0 => 2,
            _ => 1,
        };
        Ok(self.model)
    }

    /// Leaves it as when the computer is turned on, and with its program working.
    pub fn start(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once(file) {
                Err(failure @ (Failure::File | Failure::Model(_))) => return Err(failure),
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, file: &[u8]) -> Result<(), L::Error> {
        self.identify()?;
        let firmware = Firmware::read(file)?;
        if !self.is_known {
            const NEWS: u16 = 0x1A0;
            const ASKS_ABILITIES: u8 = 0xFD;
            self.open()?;
            self.link.write_byte(NEWS, ASKS_ABILITIES)?;
            self.step = Step::Code;
            self.load(&firmware)?;
            self.step = Step::FindOut;
            self.fuse = self.read_fuse()?;
            self.radios = self.radios.min(self.fuse.antennas);
            self.turn_off()?;
            self.link.adjust(self.model, self.cut)?;
            self.is_known = true;
        }
        self.radios = self.radios.min(self.fuse.antennas);
        self.open()?;
        self.step = Step::Code;
        self.load(&firmware)?;
        self.step = Step::Prepare;
        self.prepare_mac()?;
        self.step = Step::Radio;
        self.prepare_radio()?;
        self.introduce()?;
        self.prepare_antenna()?;
        self.open_door()?;
        self.go(Channel {
            band: Band::Two,
            number: 1,
        })?;
        self.step = Step::Ready;
        Ok(())
    }

    fn open(&mut self) -> Result<(), L::Error> {
        self.step = Step::Open;
        self.link.restart()?;
        self.turn_on()
    }

    /// What it encrypts, and who it is.
    fn open_door(&mut self) -> Result<(), L::Error> {
        const WORKS: u16 = 0x100;
        const ENCRYPTS: u16 = 1 << 9;
        const ENCRYPTION: u16 = 0x680;
        // Both ways, for each one and for everyone, with the keys that it is given.
        const EVERYTHING: u16 = 0b1100_1111;
        const OWN: u16 = 0x610;
        self.link.change_half(WORKS, 0, ENCRYPTS)?;
        self.link.change_half(ENCRYPTION, 0, EVERYTHING)?;
        self.link.write(FILTER, LETS_IN | ITS_BEACONS)?;
        for (at, byte) in (OWN..).zip(self.fuse.mac) {
            self.link.write_byte(at, byte)?;
        }
        Ok(())
    }

    /// It is not going to be used again. By USB it may already have been taken out.
    pub fn stop(&mut self) {
        let _ = self.return_antenna();
        let _ = self.turn_off();
        if L::WAY == Way::Pci {
            let _ = self.link.restart();
        }
    }
}
