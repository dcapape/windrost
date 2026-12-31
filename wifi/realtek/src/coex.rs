//! Bluetooth, which is in the same chip and may use the same antenna. Here it is only said who has it:
//! in 2.4 GHz the chip shares it out by itself, frame by frame, and in 5 GHz each one has its own part.
//! What the manufacturer adds, turns that depend on what Bluetooth is doing, is not done.

use crate::chip::Chip;
use crate::link::Link;
use crate::{Model, Result};
use wifi::Band;

/// Who the antenna is for.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    /// While it is not known yet.
    Bluetooth,
    Wifi,
    /// Whoever the chip decides each time.
    Both,
    Five,
}

/// Where the antenna is connected.
#[derive(Clone, Copy, PartialEq)]
enum To {
    Two,
    Five,
    Bluetooth,
    /// To both at once.
    Shared,
}

mod register {
    pub const FUNCTIONS: u16 = 0x02;
    pub const PINS: u16 = 0x40;
    pub const LIGHTS: u16 = 0x4C;
    pub const PADS: u16 = 0x64;
    pub const KIND: u16 = 0x67;
    pub const BUS: u16 = 0x70;
    pub const BOARD: u16 = 0xAA;
    pub const SWITCH: u16 = 0xCB4;
    pub const TURNED: u16 = 0xCBD;
    pub const SHARED: u16 = 0x1700;
}

/// The register of who has permission to send.
const PERMISSIONS: u16 = 0x38;

/// What is left written for the program of Bluetooth.
mod said {
    pub const IS_NEW: u16 = 1 << 15;
    pub const ALWAYS: u16 = 1 << 1;
    pub const WORKS: u16 = 1 << 0 | 1 << 1;
    pub const HAS_AMPLIFIER: u16 = 1 << 8;
}

impl<L: Link> Chip<L> {
    /// Reads one of the registers that both share.
    pub(crate) fn read_shared(&mut self, register: u16) -> Result<u32, L::Error> {
        const READS: u32 = 0x800F_0000;
        self.wait_for_shared()?;
        self.link
            .write(register::SHARED, READS | u32::from(register))?;
        self.link.read(register::SHARED + 8)
    }

    pub(crate) fn write_shared(&mut self, register: u16, value: u32) -> Result<(), L::Error> {
        const WRITES: u32 = 0xC00F_0000;
        self.wait_for_shared()?;
        self.link.write(register::SHARED + 4, value)?;
        self.link
            .write(register::SHARED, WRITES | u32::from(register))
    }

    fn wait_for_shared(&mut self) -> Result<(), L::Error> {
        const IS_FREE: u32 = 1 << 29;
        self.link.until(register::SHARED, IS_FREE, IS_FREE, 50)
    }

    fn change_shared(&mut self, register: u16, mask: u32, value: u32) -> Result<(), L::Error> {
        let before = self.read_shared(register)?;
        self.write_shared(register, before & !mask | value & mask)
    }

    pub(crate) fn prepare_antenna(&mut self) -> Result<(), L::Error> {
        self.link.change_byte(register::FUNCTIONS, 0, 0b11)?;
        self.know_board()?;
        self.give_antenna(Whose::Bluetooth)?;
        self.share_out(true)?;
        self.link.write_byte(0xFF1A, 0)?;
        // Some pins that are only for testing.
        self.link
            .change(register::PADS, 1 << 20 | 1 << 24 | 1 << 15, 0)?;
        self.link.change(register::PINS, 1 << 19, 0)?;
        let tests = match self.model {
            Model::Rtl8821c => 1 << 27 | 1 << 18,
            Model::Rtl8822b => 1 << 27,
        };
        self.link.change(register::BUS, tests, 0)?;

        self.know_board()?;
        const ASKS_BLUETOOTH: u32 = 1 << 5 | 1 << 9;
        self.link
            .change_byte(crate::mac::BEACONS, 0, crate::mac::WITH_BEACONS)?;
        self.link.change_byte(0x790, 0x3F, 5)?;
        self.link.write_byte(0x778, 1)?;
        self.link.change(register::PINS, 0, ASKS_BLUETOOTH)?;
        self.link.change_byte(0x4C6, 1 << 5, 1 << 4)?;
        self.link.change_half(0x762, 0, 1 << 12)?;
        // What answers and the beacons go first.
        const FIRST: u32 = 1 << 3 | 1 << 4 | 1 << 27;
        self.link.change(0x6CC, 0, FIRST)?;

        let whose = match self.fuse.has_bluetooth {
            true => Whose::Both,
            false => Whose::Wifi,
        };
        self.give_antenna(whose)?;
        self.tell_bluetooth(said::WORKS, true)?;
        self.share_out(true)?;
        self.without_turns()
    }

    /// Bluetooth has the antenna for itself again.
    pub(crate) fn return_antenna(&mut self) -> Result<(), L::Error> {
        self.link.write_half(register::BOARD, said::IS_NEW)
    }

    /// The radio is going to be in another band.
    pub(crate) fn share_band(&mut self, band: Band) -> Result<(), L::Error> {
        if !self.fuse.has_bluetooth {
            return Ok(());
        }
        let is_five = band != Band::Two;
        self.give_antenna(if is_five { Whose::Five } else { Whose::Both })?;
        self.share_out(!is_five)
    }

    fn know_board(&mut self) -> Result<(), L::Error> {
        if self.model == Model::Rtl8821c {
            return Ok(());
        }
        const ALONE: u32 = 1 << 7;
        self.tell_bluetooth(said::HAS_AMPLIFIER, self.fuse.board == 2)?;
        self.link.write_byte(0x974, 0xFF)?;
        self.link.change_byte(0x1991, 0b11, 0)?;
        self.link.change_byte(0xCBE, 1 << 3, 0)?;
        self.change_shared(PERMISSIONS, ALONE, 0)?;
        self.change_shared(0xA0, 0xFFFF, 0xFFFF)?;
        self.change_shared(0xA4, 0xFFFF, 0xFFFF)
    }

    fn tell_bluetooth(&mut self, what: u16, is_so: bool) -> Result<(), L::Error> {
        let before = self.said;
        let said = if is_so { before | what } else { before & !what } | said::ALWAYS;
        if said != before {
            self.said = said;
            self.link.write_half(register::BOARD, said | said::IS_NEW)?;
        }
        Ok(())
    }

    fn give_antenna(&mut self, whose: Whose) -> Result<(), L::Error> {
        const OF_BLUETOOTH: u32 = 0xCC00;
        const OF_WIFI: u32 = 0x3300;
        const NEVER: u32 = 0x5555;
        const ALWAYS: u32 = 0xFFFF;
        const DECIDES: u8 = 1 << 2;
        let permissions = match whose {
            Whose::Bluetooth => None,
            Whose::Wifi => Some((NEVER, ALWAYS)),
            Whose::Both => Some((0, 0)),
            Whose::Five => Some((0, ALWAYS)),
        };
        if let Some((bluetooth, wifi)) = permissions {
            self.change_shared(PERMISSIONS, OF_BLUETOOTH, bluetooth)?;
            self.change_shared(PERMISSIONS, OF_WIFI, wifi)?;
        }
        let set = if permissions.is_some() { DECIDES } else { 0 };
        self.link.change_byte(register::BUS + 3, DECIDES, set)?;
        let to = match whose {
            Whose::Bluetooth => Some(To::Bluetooth),
            Whose::Wifi => Some(To::Two),
            Whose::Five => Some(To::Five),
            Whose::Both => None,
        };
        self.connect_antenna(to)
    }

    /// Moves the switch of the antenna, or lets the chip do it.
    fn connect_antenna(&mut self, to: Option<To>) -> Result<(), L::Error> {
        const BY_CHIP: u8 = 0x66;
        const BY_HAND: u8 = 0x77;
        let board = self.fuse.board;
        let is_first = self.model == Model::Rtl8821c;
        if is_first && board == 6 {
            // It has no switch.
            return Ok(());
        }
        // One board has it the other way round.
        let is_reversed = is_first && board == 4;
        let to = match (is_first, board) {
            (true, 2) => Some(To::Shared),
            (true, 4) => Some(To::Five),
            _ => to,
        };
        let how = match to {
            None | Some(To::Two) => 2,
            Some(To::Shared) if !matches!(board, 2 | 4) => 3,
            Some(To::Shared) => 2,
            Some(To::Five | To::Bluetooth) => 1,
        };
        let how = if is_reversed { how ^ 0b11 } else { how };
        let by = if to.is_none() { BY_CHIP } else { BY_HAND };
        self.link.change(register::LIGHTS, 1 << 23, 1 << 24)?;
        self.link.write_byte(register::SWITCH, by)?;
        if is_first {
            self.link.put(register::SWITCH, 0xF << 28, how)?;
            self.link.change_byte(register::KIND, 0, 1 << 5 | 1 << 4)
        } else {
            self.link.change_byte(register::TURNED, 0b11, how as u8)
        }
    }

    /// Who goes first when both want to send.
    fn share_out(&mut self, is_two: bool) -> Result<(), L::Error> {
        const EQUAL: u32 = 0x5555_5555;
        const WIFI: u32 = 0xFFFF_FFFF;
        const BREAKS: u32 = 0xF0FF_FFFF;
        let is_shared = self.fuse.shares_antenna;
        let is_first = self.model == Model::Rtl8821c;
        let table = match (is_shared, is_two || is_first) {
            (true, true) => EQUAL,
            _ => WIFI,
        };
        self.link.write(0x6C0, table)?;
        self.link.write(0x6C4, table)?;
        self.link.write(0x6C8, BREAKS)
    }

    fn without_turns(&mut self) -> Result<(), L::Error> {
        let has_own = !self.fuse.shares_antenna && self.model == Model::Rtl8821c;
        let fourth = if has_own { 0x40 } else { 0 };
        self.order(0x60, &[0, 0, 0, fourth, 0])
    }
}
