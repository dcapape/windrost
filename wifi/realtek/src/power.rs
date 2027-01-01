//! How the chip is turned on and off: a list of small steps, which are not the same for each chip nor
//! through the two ways.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::{Failure, Model, Result};

/// For which way a step is.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum For {
    Both,
    Usb,
    Pci,
}
use For::{Both, Pci as OnPci, Usb as OnUsb};

#[derive(Clone, Copy)]
pub(crate) enum Do {
    /// Changes some bits of a register of a byte.
    Set(u16, u8, u8),
    /// Waits until they have that value.
    Wait(u16, u8, u8),
    /// Waits for a millisecond.
    Rest,
}
use Do::{Rest, Set, Wait};

const RTL8821C_ON: &[(For, Do)] = &[
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4 | 1 << 7, 0)),
    (OnPci, Set(0x300, 0xFF, 0)),
    (OnPci, Set(0x301, 0xFF, 0)),
    (OnUsb, Set(0x20, 1 << 0, 1 << 0)),
    (OnUsb, Rest),
    (OnUsb, Set(0x00, 1 << 5, 0)),
    (Both, Set(0x05, 1 << 2 | 1 << 3 | 1 << 4, 0)),
    (OnPci, Set(0x75, 1 << 0, 1 << 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (OnPci, Set(0x75, 1 << 0, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 7, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (OnUsb, Set(0x10C3, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
    (Both, Set(0x20, 1 << 3, 1 << 3)),
    (OnPci, Set(0x74, 1 << 5, 1 << 5)),
    (OnPci, Set(0x22, 1 << 1, 0)),
    (OnPci, Set(0x62, 0b111 << 5, 0b111 << 5)),
    (OnPci, Set(0x61, 0b111 << 5, 0)),
    (Both, Set(0x7C, 1 << 1, 0)),
];

const RTL8821C_OFF: &[(For, Do)] = &[
    (Both, Set(0x93, 1 << 3, 0)),
    (Both, Set(0x1F, 0xFF, 0)),
    (Both, Set(0x49, 1 << 1, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x02, 1 << 1, 0)),
    (OnUsb, Set(0x10C3, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (Both, Set(0x20, 1 << 3, 0)),
    (OnUsb, Set(0x00, 1 << 5, 1 << 5)),
    (OnUsb, Set(0x07, 0xFF, 0x20)),
    (Both, Set(0x67, 1 << 5, 0)),
    (OnPci, Set(0x05, 1 << 2, 1 << 2)),
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x81, 1 << 6 | 1 << 7, 0)),
    (OnUsb, Set(0x05, 1 << 3 | 1 << 4, 1 << 3)),
    (Both, Set(0x90, 1 << 1, 0)),
];

const RTL8822B_ON: &[(For, Do)] = &[
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4 | 1 << 7, 0)),
    (OnPci, Set(0x300, 0xFF, 0)),
    (OnPci, Set(0x301, 0xFF, 0)),
    (Both, Set(0x12, 1 << 1, 0)),
    (Both, Set(0x12, 1 << 0, 1 << 0)),
    (OnUsb, Set(0x20, 1 << 0, 1 << 0)),
    (OnUsb, Rest),
    (OnUsb, Set(0x00, 1 << 5, 0)),
    (Both, Set(0x05, 1 << 2 | 1 << 3 | 1 << 4, 0)),
    (OnPci, Set(0x75, 1 << 0, 1 << 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (OnPci, Set(0x75, 1 << 0, 0)),
    (OnUsb, Set(0xFF1A, 0xFF, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 7, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (OnUsb, Set(0x10C3, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
    (Both, Set(0x20, 1 << 3, 1 << 3)),
];
/// Only for the third cut of the RTL8822B.
const RTL8822B_THIRD: &[(For, Do)] = &[
    (Both, Set(0x10A8, 0xFF, 0)),
    (Both, Set(0x10A9, 0xFF, 0xEF)),
    (Both, Set(0x10AA, 0xFF, 0x0C)),
];
const RTL8822B_ON_END: &[(For, Do)] = &[
    (Both, Set(0x29, 0xFF, 0xF9)),
    (Both, Set(0x24, 1 << 2, 0)),
    (OnPci, Set(0x74, 1 << 5, 1 << 5)),
    (Both, Set(0xAF, 1 << 5, 1 << 5)),
];

const RTL8822B_OFF: &[(For, Do)] = &[
    (Both, Set(0x93, 1 << 3, 0)),
    (Both, Set(0x1F, 0xFF, 0)),
    (Both, Set(0xEF, 0xFF, 0)),
    (OnUsb, Set(0xFF1A, 0xFF, 0x30)),
    (Both, Set(0x49, 1 << 1, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x02, 1 << 1, 0)),
    (OnUsb, Set(0x10C3, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (Both, Set(0x20, 1 << 3, 0)),
    (OnUsb, Set(0x00, 1 << 5, 1 << 5)),
    (OnUsb, Set(0x07, 0xFF, 0x20)),
    (Both, Set(0x67, 1 << 5, 0)),
    (OnPci, Set(0x05, 1 << 2, 1 << 2)),
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x81, 1 << 6 | 1 << 7, 0)),
    (OnUsb, Set(0x05, 1 << 3 | 1 << 4, 1 << 3)),
    (Both, Set(0x90, 1 << 1, 0)),
];

const RTL8822C_ON: &[(For, Do)] = &[
    (Both, Set(0x2E, 1 << 2, 1 << 2)),
    (Both, Set(0x2D, 1 << 0, 0)),
    (Both, Set(0x7F, 1 << 7, 0)),
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4 | 1 << 7, 0)),
    (OnUsb, Set(0x00, 1 << 5, 0)),
    (Both, Set(0x05, 1 << 2 | 1 << 3 | 1 << 4, 0)),
    (OnPci, Set(0x75, 1 << 0, 1 << 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (OnPci, Set(0x75, 1 << 0, 0)),
    (OnUsb, Set(0xFF1A, 0xFF, 0)),
    (Both, Set(0x2E, 1 << 3, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x05, 1 << 3 | 1 << 4, 0)),
    (Both, Set(0x1018, 1 << 2, 1 << 2)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
    (OnPci, Set(0x74, 1 << 5, 1 << 5)),
    (OnPci, Set(0x71, 1 << 4, 0)),
    (OnPci, Set(0x62, 0b111 << 5, 0b111 << 5)),
    (OnPci, Set(0x61, 0b111 << 5, 0)),
    (Both, Set(0x1F, 0b11 << 6, 1 << 7)),
    (Both, Set(0xEF, 0b11 << 6, 1 << 7)),
    (Both, Set(0x1045, 1 << 4, 1 << 4)),
    (Both, Set(0x10, 1 << 2, 1 << 2)),
    (Both, Set(0x1064, 1 << 1, 1 << 1)),
];

const RTL8822C_OFF: &[(For, Do)] = &[
    (Both, Set(0x93, 1 << 3, 0)),
    (Both, Set(0x1F, 0xFF, 0)),
    (Both, Set(0xEF, 0xFF, 0)),
    (Both, Set(0x1045, 1 << 4, 0)),
    (OnUsb, Set(0xFF1A, 0xFF, 0x30)),
    (Both, Set(0x49, 1 << 1, 0)),
    (Both, Set(0x06, 1 << 0, 1 << 0)),
    (Both, Set(0x02, 1 << 1, 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (OnUsb, Set(0x00, 1 << 5, 1 << 5)),
    (OnUsb, Set(0x07, 0xFF, 0)),
    (Both, Set(0x67, 1 << 5, 0)),
    (OnUsb, Set(0x4A, 1 << 0, 0)),
    (Both, Set(0x81, 1 << 6 | 1 << 7, 0)),
    (Both, Set(0x90, 1 << 1, 0)),
    (OnPci, Set(0x92, 0xFF, 0x20)),
    (OnPci, Set(0x93, 0xFF, 0x04)),
    (OnUsb, Set(0x05, 1 << 3 | 1 << 4, 1 << 3)),
    (OnPci, Set(0x05, 1 << 2, 1 << 2)),
];

const RTL8814A_ON: &[(For, Do)] = &[
    (OnUsb, Set(0x10C2, 1 << 1, 1 << 1)),
    (Both, Set(0x12, 1 << 6, 1 << 6)),
    (Both, Set(0x15, 1 << 5, 0)),
    (Both, Set(0x15, 1 << 6, 0)),
    (Both, Set(0x23, 1 << 4, 0)),
    (Both, Set(0x46, 0xFF, 0)),
    (Both, Set(0x62, 0xFF, 0)),
    (OnPci, Set(0x05, 1 << 2, 0)),
    (Both, Set(0x05, 1 << 3, 0)),
    (OnPci, Set(0x301, 0xFF, 0)),
    (OnPci, Set(0x71, 1 << 2, 0)),
    (Both, Set(0x05, 1 << 2, 0)),
    (Both, Wait(0x06, 1 << 1, 1 << 1)),
    (Both, Set(0x05, 1 << 3, 0)),
    (Both, Set(0xF0, 1 << 7, 0)),
    (Both, Set(0x81, 0b11 << 4, 1 << 5)),
    (Both, Set(0x05, 1 << 0, 1 << 0)),
    (Both, Wait(0x05, 1 << 0, 0)),
];

const RTL8814A_OFF: &[(For, Do)] = &[
    (Both, Set(0xC00, 0xFF, 4)),
    (Both, Set(0xE00, 0xFF, 4)),
    (Both, Set(0x1002, 1 << 0, 0)),
    (Both, Rest),
    (OnPci, Set(0x1002, 1 << 1, 0)),
    (Both, Set(0x1F, 0xFF, 0)),
    (Both, Set(0x07, 0xFF, 0x28)),
    (OnUsb, Set(0x08, 1 << 1, 0)),
    (OnUsb, Set(0x66, 1 << 7, 0)),
    (OnUsb, Set(0x41, 1 << 4, 0)),
    (OnUsb, Set(0x42, 1 << 1, 0)),
    (OnUsb, Set(0x4E, 1 << 5, 1 << 5)),
    (OnUsb, Set(0x41, 1 << 0, 0)),
    (Both, Set(0x05, 1 << 1, 1 << 1)),
    (Both, Wait(0x05, 1 << 1, 0)),
    (Both, Set(0x03, 1 << 2, 0)),
    (Both, Set(0x80, 0xFF, 1)),
    (Both, Set(0x81, 0xFF, 0x30)),
    (Both, Set(0x45, 0xFF, 0)),
    (Both, Set(0x46, 0xFF, 0xFF)),
    (Both, Set(0x47, 0xFF, 0)),
    (Both, Set(0x15, 1 << 6, 1 << 6)),
    (Both, Set(0x15, 1 << 5, 1 << 5)),
    (Both, Set(0x12, 1 << 6, 0)),
    (Both, Set(0x23, 1 << 4, 1 << 4)),
    (Both, Set(0x08, 1 << 1, 0)),
    (Both, Set(0x07, 0xFF, 0x20)),
    (Both, Set(0x1F, 1 << 1, 0)),
    (Both, Set(0x20, 1 << 1, 0)),
    (Both, Set(0x21, 1 << 1, 0)),
    (Both, Set(0x76, 1 << 1, 0)),
    (Both, Set(0x91, 0xA0, 0xA0)),
    (Both, Set(0x70, 1 << 3, 1 << 3)),
    (Both, Set(0x05, 1 << 3, 1 << 3)),
];

mod register {
    pub const FUNCTIONS: u16 = 0x02;
    pub const POWER: u16 = 0x04;
    pub const LOCK: u16 = 0x1C;
    pub const RADIO: u16 = 0x1F;
    pub const PINS: u16 = 0x40;
    pub const LIGHTS: u16 = 0x4C;
    pub const AMPLIFIERS: u16 = 0x64;
    pub const BUS: u16 = 0x74;
    pub const PROGRAM: u16 = 0x80;
    pub const RADIOS: u16 = 0xEC;
    pub const HAS_POWER: u16 = 0xF5;
    pub const WORKS: u16 = 0x100;
    pub const MEMORY: u16 = 0x1080;
    pub const MORE: u16 = 0x1100;
}

impl<L: Link> Chip<L> {
    pub(crate) fn follow(&mut self, steps: &[(For, Do)]) -> Result<(), L::Error> {
        let own = match L::WAY {
            Way::Usb => OnUsb,
            Way::Pci => OnPci,
        };
        for &(whose, what) in steps {
            if whose != Both && whose != own {
                continue;
            }
            match what {
                Set(register, mask, value) => self.link.change_byte(register, mask, value)?,
                Rest => self.link.sleep(1),
                Wait(register, mask, value) => {
                    const PATIENCE: u64 = 1000;
                    match self.link.until_byte(register, mask, value, PATIENCE) {
                        Err(Failure::Silent) if L::WAY == Way::Pci => {
                            // This wakes it up.
                            const WAKES: u8 = 1 << 3;
                            if self.model == Model::Rtl8723d {
                                self.link.change_byte(register::POWER, WAKES, 0)?;
                            }
                            self.link.change_byte(register::POWER, 0, WAKES)?;
                            self.link.change_byte(register::POWER, WAKES, 0)?;
                            if self.model == Model::Rtl8723d {
                                self.link.change_byte(register::POWER, 0, WAKES)?;
                            }
                            self.link.until_byte(register, mask, value, PATIENCE)?;
                        }
                        result => result?,
                    }
                }
            }
        }
        Ok(())
    }

    /// What has to be as it is said before it has power.
    fn before_power(&mut self) -> Result<(), L::Error> {
        const WITHOUT_USB: u32 = 1 << 8;
        const OF_WIFI: u32 = 1 << 28 | 1 << 29;
        const OF_LIGHTS: u32 = 1 << 25 | 1 << 26;
        const FOR_RADIO: u32 = 1 << 2;
        self.link.write_byte(register::LOCK, 0)?;
        if L::WAY == Way::Pci {
            self.link.change(register::BUS, 0, WITHOUT_USB)?;
        }
        self.link.change(register::AMPLIFIERS, 0, OF_WIFI)?;
        self.link.change(register::LIGHTS, OF_LIGHTS, 0)?;
        self.link.change(register::PINS, 0, FOR_RADIO)?;
        self.link.change_byte(register::FUNCTIONS, 0b11, 0)?;
        self.link.change_byte(register::RADIO, 0b111, 0)?;
        self.link.change(register::RADIOS, 0b111 << 24, 0)
    }

    /// Whether it has power. If its program is working, it is woken up first.
    fn has_power(&mut self) -> Result<bool, L::Error> {
        const PROGRAM_WORKS: u16 = 0xC078;
        const NOTHING: u8 = 0xEA;
        let call = match L::WAY {
            Way::Usb => 0xFE58,
            Way::Pci => 0x03D9,
        };
        let turn = self.link.read_byte(call)?;
        if self.link.read_half(register::PROGRAM)? == PROGRAM_WORKS {
            const CHANGES: u8 = 1 << 7;
            self.link.write_byte(call, (turn ^ CHANGES) & CHANGES)?;
        }
        if self.link.read_byte(register::WORKS)? == NOTHING {
            return Ok(false);
        }
        // The one with four radios does not say it there.
        let says_more = L::WAY == Way::Usb && !self.model.has_four();
        Ok(!says_more || self.link.read_byte(register::HAS_POWER)? & 1 == 0)
    }

    pub(crate) fn turn_on(&mut self) -> Result<(), L::Error> {
        self.before_power()?;
        if self.has_power()? {
            // Someone may have already used it. If it does not go off well, it is tried all the same.
            match self.follow(self.off()) {
                Ok(()) | Err(Failure::Silent) => {}
                Err(error) => return Err(error),
            }
            self.before_power()?;
        }
        match self.model {
            Model::Rtl8821c => self.follow(RTL8821C_ON)?,
            Model::Rtl8822b => {
                const THIRD: u8 = 2;
                self.follow(RTL8822B_ON)?;
                if self.cut == THIRD {
                    self.follow(RTL8822B_THIRD)?;
                }
                self.follow(RTL8822B_ON_END)?;
            }
            Model::Rtl8814a => self.follow(RTL8814A_ON)?,
            _ => self.follow(RTL8822C_ON)?,
        }
        if L::WAY == Way::Usb && !self.model.has_four() {
            self.link.change_byte(register::HAS_POWER, 1, 0)?;
        }

        const PLATFORM: u32 = 1 << 16 | 1 << 8;
        const FROM_ITS_FLASH: u32 = 1 << 20;
        const HAS_FLASH: u32 = 1 << 19;
        let functions = self.model.traits().functions;
        self.link.change(register::MEMORY, 0, PLATFORM)?;
        self.link
            .change_byte(register::FUNCTIONS + 1, 0, functions)?;
        self.link.change_byte(register::MORE + 3, 0x0F, 0x0C)?;
        let program = self.link.read(register::PROGRAM)?;
        if program & FROM_ITS_FLASH != 0 {
            self.link
                .write(register::PROGRAM, program & !FROM_ITS_FLASH)?;
            self.link.change(register::PINS, HAS_FLASH, 0)?;
        }
        Ok(())
    }

    fn off(&self) -> &'static [(For, Do)] {
        match self.model {
            Model::Rtl8821c => RTL8821C_OFF,
            Model::Rtl8822b => RTL8822B_OFF,
            Model::Rtl8814a => RTL8814A_OFF,
            _ => RTL8822C_OFF,
        }
    }

    pub(crate) fn turn_off(&mut self) -> Result<(), L::Error> {
        if self.model.is_older() {
            return self.turn_off_older();
        }
        if self.model == Model::Rtl8723d {
            return self.turn_off_after_asking();
        }
        match self.has_power()? {
            true => self.follow(self.off()),
            false => Ok(()),
        }
    }
}
