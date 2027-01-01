//! The registers of the card. There are more than what the bus shows of them: the second half of that is
//! a window, which is moved to wherever it has to look.

use crate::Result;
use crate::pci::{Family, Model, QCA2066, QCA6390, QCA6698, WCN6855, WCN7850};
use wifi_card::{Failure, Gone, Slot};

/// Where the window is told where to look.
const WINDOW: u32 = 0x310C;
/// What can be read without it.
const WITHOUT: u32 = 0x8_0000;
/// Which chip it is, and where the last family says it.
const VERSION: u32 = 0x224;
const LAST_VERSION: u32 = 0x1B0_0000;

pub struct Bus<S> {
    pub slot: S,
    /// Where the window is looking.
    window: u32,
    /// One that is always there, and never has all its bits.
    known: u32,
}

impl<S: Slot> Bus<S> {
    pub fn new(slot: S, family: Family) -> Self {
        let known = match family {
            Family::Qca6390 | Family::Wcn6855 => VERSION,
            Family::Wcn7850 => WINDOW,
        };
        Self {
            slot,
            window: 0,
            known,
        }
    }

    /// Where a register is seen now.
    fn see(&mut self, register: u32) -> u32 {
        const IS_ON: u32 = 1 << 30;
        const WHICH: u32 = 0x3F;
        if register < WITHOUT {
            return register;
        }
        let window = (register / WITHOUT) & WHICH;
        if window != self.window {
            self.slot.write(WINDOW, IS_ON | window);
            // It has to have moved before it is used.
            self.slot.read(WINDOW);
            self.window = window;
        }
        WITHOUT + register % WITHOUT
    }

    /// After it has been restarted, it looks at nowhere.
    pub fn forget_window(&mut self) {
        self.window = 0;
    }

    /// Without caring whether there is somebody, which cannot be known just after a restart.
    pub fn peek(&mut self, register: u32) -> u32 {
        let at = self.see(register);
        self.slot.read(at)
    }

    pub fn read(&mut self, register: u32) -> Result<u32> {
        let value = self.peek(register);
        // When there is nobody, everything is ones.
        if value == !0 {
            self.check()?;
        }
        Ok(value)
    }

    /// Whether it is still there.
    pub fn check(&mut self) -> Result<()> {
        match self.slot.read(self.known) {
            u32::MAX => Err(Failure::Bus(Gone)),
            _ => Ok(()),
        }
    }

    pub fn write(&mut self, register: u32, value: u32) {
        let at = self.see(register);
        self.slot.write(at, value);
    }

    /// Changes only some bits.
    pub fn change(&mut self, register: u32, mask: u32, value: u32) -> Result<()> {
        let old = self.read(register)?;
        self.write(register, old & !mask | value);
        Ok(())
    }

    /// Asks until it is so. False if it is never so.
    pub fn until(
        &mut self,
        patience: u64,
        mut is_so: impl FnMut(&mut Self) -> Result<bool>,
    ) -> Result<bool> {
        let begun = self.slot.now();
        loop {
            if is_so(self)? {
                return Ok(true);
            }
            let waited = self.slot.now().saturating_sub(begun);
            if waited >= patience {
                return Ok(false);
            }
            self.slot.rest(waited);
        }
    }

    /// Which one it is.
    pub fn model(&mut self, family: Family) -> Result<&'static Model> {
        /// Which of the ones that say that they are the same it is.
        const WHICH: u32 = 0x191_0010;
        let version = self.read(match family {
            Family::Qca6390 | Family::Wcn6855 => VERSION,
            Family::Wcn7850 => LAST_VERSION,
        })?;
        let (major, minor) = (version >> 8 & 0xF, version & 0xFF);
        let unknown = Err(Failure::Model(version));
        match (family, major, minor) {
            (Family::Qca6390, 2, _) => Ok(&QCA6390),
            (Family::Wcn6855, 2, 0x00 | 0x01) => Ok(&WCN6855),
            (Family::Wcn6855, 2, 0x10 | 0x11) => Ok(match self.read(WHICH)? {
                0x1019_A0E1 | 0x1019_B0E1 | 0x1019_C0E1 | 0x1019_D0E1 => &QCA2066,
                0x001E_60E1 => &QCA6698,
                _ => &WCN6855,
            }),
            (Family::Wcn7850, 2, _) => Ok(&WCN7850),
            _ => unknown,
        }
    }

    /// The address of something of the memory, as the card sees it.
    pub fn address(&self, at: usize) -> u32 {
        self.slot.address() + at as u32
    }

    pub fn clear(&mut self, at: usize, size: usize) {
        static EMPTY: [u8; 4096] = [0; 4096];
        for piece in (0..size).step_by(EMPTY.len()) {
            let size = EMPTY.len().min(size - piece);
            self.slot.store(at + piece, &EMPTY[..size]);
        }
    }

    /// A number of 64 bits. All the addresses fit in half of it.
    pub fn set_long(&mut self, at: usize, value: u32) {
        self.slot.set_word(at, value);
        self.slot.set_word(at + 4, 0);
    }
}
