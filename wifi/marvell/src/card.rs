//! The registers of a card of PCI Express, and leaving it as when it is turned on.

use crate::pci::{Model, Slot};
use crate::{Failure, Gone, Result};

pub(crate) mod register {
    pub const ORDER: u32 = 0xC10;
    pub const ORDER_HIGH: u32 = 0xC14;
    /// What the computer calls the attention of the card for, and what of that it has not attended to.
    pub const BELL: u32 = 0xC18;
    pub const NOT_ATTENDED: u32 = 0xC1C;
    /// What has happened, what of it is told, and another mask of the same.
    pub const EVENTS: u32 = 0xC30;
    pub const MASK: u32 = 0xC34;
    pub const OTHER_MASK: u32 = 0xC3C;
    /// The size of an order. While the program is brought, how much the card wants.
    pub const SIZE: u32 = 0xC40;
    pub const STATE: u32 = 0xC44;
    pub const ANSWER: u32 = 0xCD0;
    pub const ANSWER_HIGH: u32 = 0xCD4;
    pub const NEWS_OWN: u32 = 0xCE8;
    pub const NEWS_CARD: u32 = 0xCEC;
    pub const COMPUTER_IS_THERE: u32 = 0xCF0;
    pub const HAS_BEEN_RESET: u32 = 0xCF4;
}

pub(crate) mod bell {
    pub const FRAMES: u32 = 1 << 0;
    pub const ORDER: u32 = 1 << 1;
    pub const NEWS_ARE_READ: u32 = 1 << 5;
}

/// All that it can say that has happened.
pub(crate) const ALL_EVENTS: u32 = 0xF;
/// What the program says when it works, and the computer when it is there.
pub(crate) const WORKS: u32 = 0xFEDC_BA00;

/// Registers of the configuration space, which are those of any card.
mod config {
    pub const COMMAND: u32 = 0x04;
    pub const WINDOWS: core::ops::Range<u32> = 0x10..0x28;
    pub const USES_MEMORY: u32 = 1 << 1;
    pub const IS_MASTER: u32 = 1 << 2;
    pub const DOES_NOT_INTERRUPT: u32 = 1 << 10;
}

pub(crate) struct Card<S> {
    pub slot: S,
    pub model: Model,
}

impl<S: Slot> Card<S> {
    /// With all its bits set, there is nobody there.
    pub fn read(&mut self, register: u32) -> Result<u32> {
        match self.slot.read(register) {
            u32::MAX => Err(Failure::Bus(Gone)),
            value => Ok(value),
        }
    }

    pub fn write(&mut self, register: u32, value: u32) {
        self.slot.write(register, value);
    }

    /// It lets the card use the memory of the computer, or not. It never interrupts.
    pub fn allow(&mut self, is_allowed: bool) {
        let command = self.slot.configuration(config::COMMAND);
        if command == !0 {
            return;
        }
        let usual = command | config::USES_MEMORY | config::DOES_NOT_INTERRUPT;
        let command = match is_allowed {
            true => usual | config::IS_MASTER,
            false => usual & !config::IS_MASTER,
        };
        // The upper half has what is cleared by writing it.
        self.slot
            .set_configuration(config::COMMAND, command & 0xFFFF);
    }

    /// Where it says what is of PCI Express.
    fn express(&mut self) -> Option<u32> {
        const HAS_LIST: u32 = 1 << 20;
        const LIST: u32 = 0x34;
        const EXPRESS: u32 = 0x10;
        /// More than there is room for: a list that bites its tail also ends.
        const MOST: usize = 48;
        if self.slot.configuration(config::COMMAND) & HAS_LIST == 0 {
            return None;
        }
        let mut at = self.slot.configuration(LIST) & 0xFC;
        for _ in 0..MOST {
            if !(0x40..0xC8).contains(&at) {
                return None;
            }
            let one = self.slot.configuration(at);
            if one & 0xFF == EXPRESS {
                return Some(at);
            }
            at = one >> 8 & 0xFC;
        }
        None
    }

    /// Leaves it as when it is turned on, without touching its Bluetooth. What is of the bus is forgotten
    /// too, and it is put again. If it cannot be done, it is left as it was.
    pub fn reset(&mut self) -> Result<()> {
        const CAN_RESET: u32 = 1 << 28;
        const RESET: u32 = 1 << 15;
        const PATIENCE: u32 = 10;
        self.allow(false);
        let Some(express) = self.express() else {
            return Ok(());
        };
        if self.slot.configuration(express + 4) & CAN_RESET == 0 {
            return Ok(());
        }
        // How it uses the bus and how its connection sleeps. The upper halves only say things.
        let (how, link) = (express + 8, express + 0x10);
        let kept = [how, link].map(|at| (at, self.slot.configuration(at) & 0xFFFF));
        let windows = config::WINDOWS.step_by(4);
        let windows: [(u32, u32); 6] = {
            let mut all = [(0, 0); 6];
            for (one, at) in all.iter_mut().zip(windows) {
                *one = (at, self.slot.configuration(at));
            }
            all
        };
        let line = (0x3C, self.slot.configuration(0x3C) & 0xFF);
        let cache = (0x0C, self.slot.configuration(0x0C) & 0xFFFF);
        // What it was doing with the memory has to have ended.
        self.slot.sleep(1);
        self.slot.set_configuration(how, kept[0].1 | RESET);
        for tries in 0.. {
            self.slot.sleep(100);
            if self.slot.configuration(0) != !0 {
                break;
            }
            if tries >= PATIENCE {
                return Err(Failure::Bus(Gone));
            }
        }
        for (at, value) in windows.into_iter().chain([line, cache]).chain(kept) {
            self.slot.set_configuration(at, value);
        }
        Ok(())
    }

    /// Which revision an 88W8897 is.
    pub fn revision(&mut self) -> Result<u32> {
        const DOOR: u32 = 0xC58;
        const WHICH: u32 = 0x80C0_0000;
        self.write(DOOR, WHICH);
        Ok(self.read(DOOR)? & 0xFF00)
    }

    /// Whether the Bluetooth of an 88W8997 goes through a serial port. It only says it before its program
    /// starts: afterwards those registers are for something else.
    pub fn is_by_serial(&mut self) -> Result<bool> {
        let revision = self.read(8)? & 0xFF;
        let strap = self.read(register::ANSWER)? & 7;
        let mark = self.read(register::ANSWER_HIGH)? & 0xFF;
        Ok((revision, mark, strap) == (0x11, 0x24, 3))
    }
}
