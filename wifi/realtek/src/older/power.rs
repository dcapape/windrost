//! How they are turned on and off. The first time, only to read what they have written inside, it is
//! done in a simpler way.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::power::Do::{self, Rest, Set, Wait};
use crate::power::For::{self, Both, Pci as OnPci, Usb as OnUsb};
use crate::{Failure, Model, Result};

type Steps = &'static [(For, Do)];

const RTL8812A_ON: Steps = &[
    (Both, Set(0x12, 1 << 0, 1 << 0)),
    (Both, Set(0x14, 1 << 7, 0)),
    (Both, Set(0x15, 1 << 0, 0)),
    (Both, Set(0x23, 1 << 4, 0)),
    (Both, Set(0x46, 0xFF, 0)),
    (Both, Set(0x43, 0xFF, 0)),
    (Both, Set(0x05, 1 << 3, 0)),
    (Both, Set(0x03, 1 << 2, 1 << 2)),
    (Both, Set(0x24, 1 << 1, 1 << 1)),
    (Both, Set(0x28, 1 << 3, 1 << 3)),
    (Both, Set(0x05, 1 << 2, 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (Both, Set(0x05, 1 << 3, 0)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
    (Both, Set(0x24, 1 << 1, 0)),
    (Both, Set(0x28, 1 << 3, 0)),
];

/// It stops sending and receiving.
const RTL8812A_REST: Steps = &[
    (Both, Set(0x522, 0xFF, 0x7F)),
    (Both, Wait(0x5F8, 0xFF, 0)),
    (Both, Wait(0x5F9, 0xFF, 0)),
    (Both, Wait(0x5FA, 0xFF, 0)),
    (Both, Wait(0x5FB, 0xFF, 0)),
    (Both, Set(0xC00, 0xFF, 0x04)),
    (Both, Set(0xE00, 0xFF, 0x04)),
    (Both, Set(0x02, 1 << 0, 0)),
    (Both, Rest),
    (Both, Set(0x02, 1 << 1, 0)),
    (Both, Set(0x100, 0xFF, 0x03)),
    (Both, Set(0x101, 1 << 1, 0)),
    (Both, Set(0x553, 1 << 5, 1 << 5)),
];

const RTL8812A_OFF: Steps = &[
    (Both, Set(0xC00, 0xFF, 0x04)),
    (Both, Set(0xE00, 0xFF, 0x04)),
    (Both, Set(0x02, 1 << 0, 0)),
    (Both, Rest),
    (Both, Set(0x07, 0xFF, 0x2A)),
    (Both, Set(0x08, 1 << 1, 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (Both, Set(0x03, 1 << 2, 0)),
    (Both, Set(0x80, 0xFF, 0x05)),
    (Both, Set(0x42, 0xF0, 0xC0)),
    (Both, Set(0x43, 0xFF, 0x07)),
    (Both, Set(0x45, 0xFF, 0)),
    (Both, Set(0x46, 0xFF, 0xFF)),
    (Both, Set(0x47, 0xFF, 0)),
    (Both, Set(0x14, 1 << 7, 1 << 7)),
    (Both, Set(0x15, 1 << 0, 1 << 0)),
    (Both, Set(0x12, 1 << 0, 0)),
    (Both, Set(0x23, 1 << 4, 1 << 4)),
    (Both, Set(0x08, 1 << 1, 0)),
    (Both, Set(0x07, 0xFF, 0x20)),
    (Both, Set(0x1F, 1 << 1, 0)),
    (Both, Set(0x76, 1 << 1, 0)),
    (Both, Set(0x05, 1 << 3, 1 << 3)),
];

const RTL8821A_ON: Steps = &[
    (Both, Set(0x05, 1 << 3 | 1 << 7, 0)),
    (Both, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (Both, Set(0x20, 1 << 0, 1 << 0)),
    (Both, Set(0x67, 1 << 4, 0)),
    (Both, Rest),
    (Both, Set(0x00, 1 << 5, 0)),
    (Both, Set(0x05, 1 << 2 | 1 << 3 | 1 << 4, 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 7, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
    (Both, Set(0x4F, 1 << 0, 1 << 0)),
    (Both, Set(0x67, 1 << 4 | 1 << 5, 1 << 4 | 1 << 5)),
    (Both, Set(0x25, 1 << 6, 0)),
    (Both, Set(0x49, 1 << 1, 1 << 1)),
    (Both, Set(0x63, 1 << 1, 1 << 1)),
    (Both, Set(0x62, 1 << 1, 0)),
    (Both, Set(0x58, 1 << 0, 1 << 0)),
    (Both, Set(0x5A, 1 << 1, 1 << 1)),
    (Both, Set(0x2E, 0xFF, 0x82)),
    (Both, Set(0x10, 1 << 6, 1 << 6)),
];

const RTL8821A_REST: Steps = &[
    (Both, Set(0x522, 0xFF, 0xFF)),
    (Both, Wait(0x5F8, 0xFF, 0)),
    (Both, Wait(0x5F9, 0xFF, 0)),
    (Both, Wait(0x5FA, 0xFF, 0)),
    (Both, Wait(0x5FB, 0xFF, 0)),
    (Both, Set(0x02, 1 << 0, 0)),
    (Both, Rest),
    (Both, Set(0x02, 1 << 1, 0)),
    (Both, Set(0x100, 0xFF, 0x03)),
    (Both, Set(0x101, 1 << 1, 0)),
    (Both, Set(0x553, 1 << 5, 1 << 5)),
];

const RTL8821A_OFF: Steps = &[
    (Both, Set(0x1F, 0xFF, 0)),
    (Both, Set(0x4F, 1 << 0, 0)),
    (Both, Set(0x49, 1 << 1, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (Both, Set(0x00, 1 << 5, 1 << 5)),
    (Both, Set(0x20, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 1 << 3)),
    (Both, Set(0x4A, 1 << 0, 1 << 0)),
];

const RTL8723D_ON: Steps = &[
    (Both, Set(0x05, 1 << 3 | 1 << 7, 0)),
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (OnPci, Set(0x301, 0xFF, 0)),
    (OnUsb, Set(0x20, 1 << 0, 1 << 0)),
    (OnUsb, Rest),
    (OnUsb, Set(0x00, 1 << 5, 0)),
    (Both, Set(0x05, 1 << 2 | 1 << 3 | 1 << 4, 0)),
    (OnPci, Set(0x75, 1 << 0, 1 << 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (OnPci, Set(0x75, 1 << 0, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 0b11, 0)),
    (Both, Set(0x05, 1 << 7, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
    (Both, Set(0x10, 1 << 6, 1 << 6)),
    (Both, Set(0x49, 1 << 1, 1 << 1)),
    (Both, Set(0x63, 1 << 1, 1 << 1)),
    (Both, Set(0x62, 1 << 1, 0)),
    (Both, Set(0x58, 1 << 0, 1 << 0)),
    (Both, Set(0x5A, 1 << 1, 1 << 1)),
    (Both, Set(0x69, 1 << 6, 1 << 6)),
    (Both, Set(0x1F, 0xFF, 0)),
    (Both, Set(0x77, 0xFF, 0)),
    (Both, Set(0x1F, 0xFF, 0b111)),
    (Both, Set(0x77, 0xFF, 0b111)),
];

/// It stops sending and receiving, and then it is turned off.
const RTL8723D_OFF: Steps = &[
    (OnPci, Set(0x301, 0xFF, 0xFF)),
    (Both, Set(0x522, 0xFF, 0xFF)),
    (Both, Wait(0x5F8, 0xFF, 0)),
    (Both, Wait(0x5F9, 0xFF, 0)),
    (Both, Wait(0x5FA, 0xFF, 0)),
    (Both, Wait(0x5FB, 0xFF, 0)),
    (Both, Set(0x02, 1 << 0, 0)),
    (Both, Rest),
    (Both, Set(0x02, 1 << 1, 0)),
    (Both, Set(0x100, 0xFF, 0x03)),
    (Both, Set(0x101, 1 << 1, 0)),
    (Both, Set(0x553, 1 << 5, 1 << 5)),
    (Both, Set(0x03, 1 << 2, 0)),
    (Both, Set(0x80, 0xFF, 0)),
    (Both, Set(0x02, 1 << 0, 0)),
    (Both, Set(0x49, 1 << 1, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (Both, Set(0x10, 1 << 6, 0)),
    (OnUsb, Set(0x00, 1 << 5, 1 << 5)),
    (OnUsb, Set(0x20, 1 << 0, 0)),
    (OnUsb, Set(0x05, 1 << 3 | 1 << 4, 1 << 3)),
    (OnPci, Set(0x05, 1 << 2, 1 << 2)),
    (OnPci, Set(0x05, 1 << 3 | 1 << 4, 1 << 3 | 1 << 4)),
    (OnUsb, Set(0x4A, 1 << 0, 1 << 0)),
    (Both, Set(0x1D, 1 << 0, 0)),
    (Both, Set(0x1D, 1 << 0, 1 << 0)),
    (Both, Set(0x1C, 0xFF, 0x0E)),
];

mod register {
    pub const FUNCTIONS: u16 = 0x02;
    pub const POWER: u16 = 0x04;
    pub const CLOCK: u16 = 0x08;
    pub const LOCK: u16 = 0x1C;
    pub const RADIOS: [u16; 2] = [0x1F, 0x76];
    pub const PINS: u16 = 0x40;
    pub const SUPPLY: u16 = 0x7C;
    pub const PROGRAM: u16 = 0x80;
    pub const BOARD: u16 = 0xAA;
    pub const VERSION: u16 = 0xF0;
    pub const WORKS: u16 = 0x100;
    pub const USB: u16 = 0xF008;
}

/// Its program was put in by this computer.
const IS_LOADED: u8 = 1 << 7;
/// It has never had power, or it has just lost it.
const NOTHING: u8 = 0xEA;

impl<L: Link> Chip<L> {
    /// How it is turned on, how it is stopped, and how it is turned off.
    fn steps(&self) -> [Steps; 3] {
        match self.model {
            Model::Rtl8812a => [RTL8812A_ON, RTL8812A_REST, RTL8812A_OFF],
            Model::Rtl8723d => [RTL8723D_ON, &[], RTL8723D_OFF],
            _ => [RTL8821A_ON, RTL8821A_REST, RTL8821A_OFF],
        }
    }

    fn has_older_power(&mut self) -> Result<bool, L::Error> {
        const IS_OFF: u8 = 1 << 0;
        // By PCI Express, only the first one says it.
        Ok(self.link.read_byte(register::WORKS)? != NOTHING
            && (L::WAY == Way::Pci || self.link.read_byte(register::VERSION + 5)? & IS_OFF == 0))
    }

    fn choose_supply(&mut self) -> Result<(), L::Error> {
        const IS_SIMPLE: u32 = 1 << 24;
        const SIMPLE: u8 = 0xC3;
        const SWITCHED: u8 = 0x83;
        self.link.write_byte(register::LOCK, 0)?;
        let is_simple = self.link.read(register::VERSION)? & IS_SIMPLE != 0;
        let supply = if is_simple { SIMPLE } else { SWITCHED };
        self.link.write_byte(register::SUPPLY, supply)
    }

    /// Only to ask it what it is. The RTL8723D is always turned on like this.
    pub(crate) fn turn_on_to_ask(&mut self) -> Result<(), L::Error> {
        let [on, _, off] = self.steps();
        self.choose_supply()?;
        if self.has_older_power()? {
            // Someone may have already used it. If it does not go off well, it is tried all the same.
            match self.follow(off) {
                Ok(()) | Err(Failure::Silent) => {}
                Err(error) => return Err(error),
            }
            self.choose_supply()?;
        }
        self.follow(on)?;
        const WAKES: u8 = 1 << 3;
        const FOR_TESTS: u16 = 1 << 12;
        self.link.write_byte(register::WORKS, 0xFF)?;
        self.link.sleep(2);
        self.link.write_byte(0x423, 0x7F)?;
        self.link.sleep(2);
        self.link.change_byte(register::CLOCK, 0, WAKES)?;
        self.link.change_half(register::PINS, FOR_TESTS, 0)?;
        self.link.write_half(register::WORKS, 0x2FF)
    }

    pub(crate) fn turn_off_after_asking(&mut self) -> Result<(), L::Error> {
        let [_, _, off] = self.steps();
        match self.has_older_power()? {
            true => self.follow(off),
            false => Ok(()),
        }
    }

    pub(super) fn turn_on_older(&mut self) -> Result<(), L::Error> {
        const EVERYTHING: u16 = 0b0110_0011_1111;
        if self.model == Model::Rtl8812a {
            for register in register::RADIOS {
                self.link.write_byte(register, 0b101)?;
                self.link.write_byte(register, 0b111)?;
            }
        }
        self.forget_program()?;
        let [on, ..] = self.steps();
        self.follow(on)?;
        self.link.write_half(register::WORKS, 0)?;
        self.link.change_half(register::WORKS, 0, EVERYTHING)?;
        const IS_SIMPLE: u8 = 1 << 0;
        if self.model == Model::Rtl8821a
            && self.link.read_byte(register::VERSION + 3)? & IS_SIMPLE != 0
        {
            self.link.change_byte(register::SUPPLY, 0, 1 << 6)?;
        }
        Ok(())
    }

    /// If it was still working from before, it begins from nothing.
    fn forget_program(&mut self) -> Result<(), L::Error> {
        const TURNS_OFF: u8 = 1 << 1;
        const TURNS_ON: u8 = 1 << 0;
        const PARTS: u8 = 1 << 4 | 1 << 7;
        if self.link.read_byte(register::PROGRAM)? & IS_LOADED == 0 {
            return Ok(());
        }
        self.wake_processor()?;
        self.link.write_byte(register::PROGRAM, 0)?;
        self.link.change(0x8B4, 0, 1 << 6)?;
        self.link.change_byte(register::FUNCTIONS, 0b11, 0)?;
        self.link.write_byte(register::RADIOS[0], 0)?;
        self.link.write_half(register::WORKS, 0)?;
        self.link.change_byte(register::POWER + 1, 0, TURNS_OFF)?;
        match self.link.until_byte(register::POWER + 1, TURNS_OFF, 0, 5) {
            Ok(()) | Err(Failure::Silent) => {}
            Err(error) => return Err(error),
        }
        self.link.change_byte(register::POWER + 1, 0, TURNS_ON)?;
        self.link.change_byte(register::FUNCTIONS + 1, PARTS, 0)?;
        self.link.change_byte(register::FUNCTIONS + 1, 0, PARTS)
    }

    /// Its processor begins again.
    fn wake_processor(&mut self) -> Result<(), L::Error> {
        const THINKS: u8 = 1 << 2;
        const IS_LOCKED: u8 = 1 << 1;
        let is_reached = match self.model {
            Model::Rtl8812a => 1 << 3,
            _ => 1 << 0,
        };
        let link = &mut self.link;
        link.change_byte(register::LOCK, IS_LOCKED, 0)?;
        link.change_byte(register::LOCK + 1, is_reached, 0)?;
        link.change_byte(register::FUNCTIONS + 1, THINKS, 0)?;
        link.change_byte(register::LOCK, IS_LOCKED, 0)?;
        link.change_byte(register::LOCK + 1, 0, is_reached)?;
        link.change_byte(register::FUNCTIONS + 1, 0, THINKS)
    }

    pub(crate) fn turn_off_older(&mut self) -> Result<(), L::Error> {
        const FOR_TESTS: u16 = 1 << 12;
        const BY_ITSELF: u16 = 1 << 15;
        const THINKS: u8 = 1 << 2;
        const IS_NEW: u16 = 1 << 15;
        if [0, NOTHING].contains(&self.link.read_byte(register::WORKS)?) {
            return Ok(());
        }
        let link = &mut self.link;
        if !self.fuse.has_bluetooth {
            link.change_half(register::PINS, FOR_TESTS, 0)?;
        }
        if link.is_super() {
            link.change_byte(register::USB, 0, 0b11 << 3)?;
        }
        for (at, value) in [(0xB4, !0), (0xBC, !0), (0xB0, 0), (0xB8, 0)] {
            link.write(at, value)?;
        }
        if self.fuse.has_bluetooth {
            // Bluetooth has the antenna for itself again.
            link.write_half(register::BOARD, IS_NEW)?;
        }
        let power = link.read_half(register::POWER)?;
        link.write_half(register::POWER, power & !BY_ITSELF)?;
        link.change_byte(0x4EC, 1 << 1, 0)?;
        link.write_byte(register::WORKS, 0)?;
        let [_, rest, off] = self.steps();
        match self.follow(rest) {
            // If it does not finish what it was sending, it is turned off all the same.
            Ok(()) | Err(Failure::Silent) => {}
            Err(error) => return Err(error),
        }
        if self.link.read_byte(register::PROGRAM)? & IS_LOADED != 0 {
            self.wake_processor()?;
        }
        self.link.change_byte(register::FUNCTIONS + 1, THINKS, 0)?;
        self.link.write_byte(register::PROGRAM, 0)?;
        self.follow(off)?;
        self.link.change_half(register::POWER, 0, power & BY_ITSELF)
    }
}
