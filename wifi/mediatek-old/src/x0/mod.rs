//! What is particular to the MT76x0: how they are turned on, and how their registers have to be. They
//! have a single antenna, and a program of their own in a single file.

mod fuse;
mod measure;
mod radio;
mod tables;

use crate::chip::Chip;
use crate::fuse::Fuse;
use crate::link::{CONFIG, Link, Way};
use crate::mac::register;
use crate::start::Step;
use crate::{Failure, Result, firmware};
use fuse::Written;
pub(crate) use measure::Single;
use radio::{CALIBRATES, CORRECTS, HEARS, SPEAKS, in_part, in_width, kind, listening};
use tables::{BANDS, CENTER, FIRST, FIVE, GAINS, LISTENS, OFFSETS, TWO};
use wifi::Band;
use wifi_card::wide::Width;

const SIGNAL: u32 = 0x718;

impl<L: Link> Chip<L> {
    /// Everything until it can be tuned, with the file of its program.
    pub(crate) fn start_single(&mut self, file: &[u8]) -> Result<(), L::Error> {
        let program = firmware::single(file).ok_or(Failure::File)?;
        self.single = Single::default();
        self.turn = 0;
        self.step = Step::TurnOn;
        // Its program may be working since before, and it only comes into one that is not.
        self.switch(false, !self.is_shared())?;
        self.switch(true, false)?;
        self.wait_for_chip()?;
        if L::WAY == Way::Pci {
            self.stop_dma()?;
            self.stop_program()?;
        }
        self.step = Step::FindOut;
        self.find_out_single()?;
        self.step = Step::Code;
        self.link.put_single(&program, self.is_shared())?;
        self.wait_for_dma(100)?;
        self.wait_for_chip()?;
        self.link.open()?;
        self.open_single()?;
        self.choose_answers()?;
        self.step = Step::Prepare;
        self.prepare_single()?;
        self.step = Step::Radio;
        self.prepare_listening()?;
        self.introduce()?;
        self.forget_others()?;
        self.prepare_beacons()?;
        self.place_beacons()?;
        if L::WAY == Way::Usb {
            self.link.put(0x2A4, 0xFF, 0x1E)?;
        }
        self.link.write(register::TURNS, 0x583F)?;
        self.choose_antenna()?;
        self.prepare_radio()?;
        // It has a single antenna to hear and to speak.
        self.link.change(HEARS, 0b11 << 3, 0)?;
        self.link.change(SPEAKS, 0b11, 0)?;
        // Nothing has been added yet because of the heat, and those that are shared are not reset.
        self.link.change(CORRECTS, 0x3F, 0)?;
        if L::WAY == Way::Pci {
            self.prepare_bus()?;
        }
        self.let_go()
    }

    /// Those that are shared are not reset, and if this is not the first time, their program is still
    /// working.
    fn stop_program(&mut self) -> Result<(), L::Error> {
        const WORKS: u32 = 0x730;
        if self.link.read(WORKS)? & 1 != 0 {
            self.link.write(SIGNAL, 1)?;
            self.link.sleep(20);
            self.link.change(WORKS, 1, 0)?;
        }
        Ok(())
    }

    /// It shares the chip with Bluetooth.
    fn is_shared(&self) -> bool {
        self.chip != 0x7610
    }

    /// Turns on or off the part of the wifi. Turned off, it can also be left as if it had just been
    /// plugged in.
    fn switch(&mut self, is_on: bool, resets: bool) -> Result<(), L::Error> {
        const POWER: u32 = 0x80;
        const BOTH: u32 = 0b11;
        const IS_ON: u32 = 1 << 0;
        const ASKS_CLOCK: u32 = 1 << 4;
        const RESETS: u32 = 1 << 2 | 1 << 3;
        const FORCES_ANTENNA: u32 = 1 << 5;
        const PINS: u32 = 0xFF << 24;
        const STATE: u32 = 0x20;
        const IS_READY: u32 = 1 << 23 | 1 << 22;
        const LOOKS: u32 = 200;
        const TRIES: u32 = 10;
        let mut value = self.link.read(POWER)?;
        if resets {
            value = value & !FORCES_ANTENNA | PINS;
            if value & IS_ON != 0 {
                self.link.write(POWER, value | RESETS)?;
                self.link.pause(20)?;
                value &= !RESETS;
                self.link.write(POWER, value)?;
                self.link.pause(20)?;
            }
        }
        let off = value & !(BOTH | ASKS_CLOCK);
        if !is_on {
            self.link.write(POWER, off)?;
            return self.link.pause(20);
        }
        self.link.write(POWER, value | BOTH)?;
        self.link.pause(20)?;
        for _ in 0..TRIES {
            for _ in 0..LOOKS {
                if self.link.read(STATE)? & IS_READY == IS_READY {
                    return Ok(());
                }
                self.link.pause(20)?;
            }
            self.link.write(POWER, off)?;
            self.link.pause(20)?;
            self.link.write(POWER, off | BOTH)?;
            self.link.pause(20)?;
        }
        Err(Failure::Silent)
    }

    fn find_out_single(&mut self) -> Result<(), L::Error> {
        /// It was written inside the chip, and not in another one next to it.
        const WHERE: u32 = 0x24;
        const IS_INSIDE: u32 = 1 << 31;
        let inside = match L::WAY {
            Way::Usb if self.link.read(WHERE)? & IS_INSIDE != 0 => self.link.read_through()?,
            _ => self.link.read_inside()?,
        };
        let fuse = Fuse::read(inside);
        self.mac = fuse.mac().ok_or(Failure::Nonsense)?;
        if !Written(&fuse).says_amplifiers() {
            return Err(Failure::Model(self.chip.into()));
        }
        self.fuse = fuse;
        Ok(())
    }

    /// Lets the orders go, before the frames.
    fn open_single(&mut self) -> Result<(), L::Error> {
        const PORT: u32 = CONFIG | 0x9018;
        const DROPS: u32 = 1 << 18;
        const DROPS_SENT: u32 = 1 << 16;
        const MOVES: u32 = 1 << 0 | 1 << 2 | 0b11 << 4;
        const WRITES_BACK: u32 = 1 << 6;
        if L::WAY == Way::Usb {
            self.link.change(0x400, 1 << 13, 0)?;
            self.link.sleep(200);
            return self.link.change(PORT, DROPS | DROPS_SENT, 0);
        }
        self.link.pause(50)?;
        self.link.change(register::DMA, WRITES_BACK, MOVES)
    }

    /// Its registers, except those of the radio.
    fn prepare_single(&mut self) -> Result<(), L::Error> {
        const RESETS: u32 = 0b11;
        const WRITES_SIZE: u32 = 1 << 4;
        self.link.write(0x260, 0)?;
        self.link.write(0x250, 0)?;
        if L::WAY == Way::Usb {
            self.link.write(register::DMA, 0b11 << 4)?;
        }
        for (at, value) in FIRST.iter() {
            self.link.write((*at).into(), *value)?;
        }
        if Written(&self.fuse).has_switch() {
            self.link.write(0x1334, 0x0004_0200)?;
        }
        self.link.change(register::WORKS, RESETS, 0)?;
        self.link.change(0x141C, 0, 0xF000)?;
        self.link.change(0x80C, WRITES_SIZE, 0)?;
        self.link.change(0x230, 0x3FF, 0x201)?;
        // It does not know how to choose the next speed from a table.
        self.link.change(0x1350, 1 << 18, 0)
    }

    fn place_beacons(&mut self) -> Result<(), L::Error> {
        const PLACES: u32 = 0x41C;
        const ALL: [u32; 4] = [0x1810_0800, 0x3830_2820, 0x5850_4840, 0x7870_6860];
        for (at, value) in (PLACES..).step_by(4).zip(ALL) {
            self.link.write(at, value)?;
        }
        Ok(())
    }

    /// The part that turns into bits what the radio hears.
    fn prepare_listening(&mut self) -> Result<(), L::Error> {
        const WHO: u32 = 0x2000;
        const LOOKS: u32 = 20;
        self.link.until(register::STATE, 0b11, 0, 100)?;
        self.link.sleep(1);
        let mut is_there = false;
        for _ in 0..LOOKS {
            is_there = ![0, !0].contains(&self.link.read(WHO)?);
            if is_there {
                break;
            }
            self.link.pause(100)?;
        }
        if !is_there {
            return Err(Failure::Silent);
        }
        for (at, value) in LISTENS.iter() {
            self.link.write((*at).into(), *value)?;
        }
        for (at, value) in listening(Band::Two, Width::Twenty) {
            self.link.write(at, value)?;
        }
        for (at, value) in OFFSETS.iter() {
            self.link.write((*at).into(), *value)?;
        }
        self.link.change(0x1018, 0, 0x3FFF)
    }

    /// Through which antenna it speaks, which is also the one of Bluetooth in some.
    fn choose_antenna(&mut self) -> Result<(), L::Error> {
        const POWER: u32 = 0x80;
        const BOARD: u32 = 0x20;
        const SHARED: u32 = 0x40;
        const MORE: u32 = 0x4C;
        const IS_OF_FIVE: u32 = 1 << 3;
        const IS_ONE: u32 = 1 << 4;
        let own = Written(&self.fuse);
        let (mut power, mut board, mut more) = (0, 0, 0);
        if own.has_two_antennas() {
            match own.chooses_outside() {
                true => board = 1 << 12,
                false => more = IS_ONE,
            }
            more |= IS_OF_FIVE;
            if self.has(Band::Two) {
                power = 1 << 6;
            }
        } else if self.has(Band::Five) {
            more = IS_OF_FIVE | IS_ONE;
        } else {
            (power, more) = (1 << 6, 1 << 1);
        }
        self.link.change(POWER, 0b11 << 5, power)?;
        self.link.change(BOARD, 1 << 14 | 1 << 12, board)?;
        self.link.change(SHARED, 1 << 2, 0)?;
        self.link.change(MORE, 0b1_1111 << 1, more)
    }

    fn prepare_radio(&mut self) -> Result<(), L::Error> {
        const TRIM: (u8, u8) = (0, 22);
        const TAKES_TRIM: (u8, u8) = (0, 73);
        const BIT: u8 = 1 << 7;
        for all in [&CENTER[..], &TWO, &FIVE, &GAINS] {
            self.set_radio_all(all)?;
        }
        self.set_picked(in_width(Width::Twenty, kind::TWO))?;
        self.set_picked(in_part(&BANDS, kind::TWO))?;
        // The crystal. It is taken when that bit goes up.
        let trim = Written(&self.fuse).trim();
        self.set_spot(TRIM, trim)?;
        self.change_spot(TAKES_TRIM, 0, BIT)?;
        self.change_spot(TAKES_TRIM, BIT, 0)?;
        self.change_spot(TAKES_TRIM, 0, BIT)?;
        self.change_spot(CALIBRATES, 0, BIT)
    }

    /// By PCI Express, what the bus needs of the chip.
    fn prepare_bus(&mut self) -> Result<(), L::Error> {
        if !self.is_shared() {
            self.link.change(0x40, 1 << 0, 0)?;
            if !Written(&self.fuse).has_current() {
                self.link.change(0x11C, 0, 0xC03)?;
            }
        }
        self.link.change(0x110, 1 << 9, 0)?;
        self.link.change(0x1018, 0, 1 << 13)
    }

    pub(crate) fn turn_off_single(&mut self) -> Result<(), L::Error> {
        // If it did not get to work, there is nothing on its way.
        if self.step == Step::Ready {
            self.hold()?;
        }
        if L::WAY == Way::Pci {
            self.stop_dma()?;
            self.link.write(SIGNAL, 1)?;
            self.link.sleep(20);
        }
        self.switch(false, !self.is_shared())
    }
}
