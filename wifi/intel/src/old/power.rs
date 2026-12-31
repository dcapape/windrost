//! Waking up an older card and writing its program inside it, piece by piece.

use super::Age;
use super::firmware::{PAGE, PAGES, Program, Section};
use crate::card::{Card, happened, place, register};
use crate::{Result, Slot};
use alloc::vec::Vec;

/// The registers from further inside that are used here. Those of the power are only in the first two
/// families.
mod inside {
    pub const CLOCKS: u32 = 0xA0_3004;
    pub const STOPPED_CLOCKS: u32 = 0xA0_3008;
    pub const POWER: u32 = 0xA0_300C;
    pub const LINK: u32 = 0xA0_3010;
    pub const SWITCH: u32 = 0xA0_301C;
    pub const OSCILLATOR: u32 = 0xA0_4068;
    /// And these, only in the other ones.
    pub const PROCESSORS: u32 = 0xA0_300C;
    pub const CHIP: u32 = 0xA0_3030;
    pub const CHIP_STEP: u32 = 0xA2_00B0;
    pub const MORE_MEMORY: u32 = 0xA0_1FF8;
}

/// Without this, the link would not be awake on time.
const LINK_STAYS_AWAKE: u32 = 1 << 11;
const MOVES_MEMORY: u32 = 1 << 9;

/// How much of a program is written at a time.
const PIECE: usize = 0x2_0000;

impl<S: Slot> Card<S> {
    /// The first two families have their power apart.
    pub(crate) fn is_early(&self) -> bool {
        self.kind.old.is_some_and(|old| old.is_early())
    }

    pub(super) fn is_age(&self, age: Age) -> bool {
        self.kind.old.is_some_and(|old| old.age == age)
    }

    /// Before its clock starts.
    pub fn prepare_old_clock(&mut self) {
        const WITHOUT_COUNTING_SLEEPS: u32 = 1 << 29;
        if self.is_early() {
            self.change(register::LINK_MORE, 0, WITHOUT_COUNTING_SLEEPS);
        }
    }

    /// And afterwards.
    pub fn finish_old_clock(&mut self) -> Result<()> {
        const IS_FORCED: u32 = 1 << 3;
        const WAS_SWITCHED: u32 = 1 << 28;
        if self.is_age(Age::First) {
            // It has to be read twice each time, or it does not take notice.
            let read_twice = |card: &mut Self| {
                card.read_inside(inside::OSCILLATOR);
                card.read_inside(inside::OSCILLATOR)
            };
            self.awake(|card| {
                let value = read_twice(card);
                card.write_inside(inside::OSCILLATOR, value | IS_FORCED);
                read_twice(card);
                Ok(())
            })?;
        }
        if self.is_early() {
            self.awake(|card| {
                card.write_inside(inside::CLOCKS, MOVES_MEMORY);
                Ok(())
            })?;
            self.slot.sleep(1);
            self.awake(|card| {
                card.change_inside(inside::LINK, 0, LINK_STAYS_AWAKE);
                card.write_inside(inside::SWITCH, WAS_SWITCHED);
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(super) fn change_inside(&mut self, register: u32, cleared: u32, set: u32) {
        let value = self.read_inside(register);
        self.write_inside(register, value & !cleared | set);
    }

    /// Which of its batches it is, as the first two families say it: its step, and what comes after.
    fn step(&mut self) -> Result<u32> {
        const IS_ON: u32 = 1 << 31;
        const THIRD_ONE: u32 = 2;
        let revision = self.slot.read(register::REVISION);
        if self.is_early() {
            return Ok(revision & 0b1111);
        }
        // The third one does not say it there.
        let chip = self.awake(|card| {
            card.change_inside(inside::CHIP, 0, IS_ON);
            Ok(card.read_inside(inside::CHIP_STEP))
        })?;
        let step = match chip >> 24 & 0xF {
            3 => THIRD_ONE,
            _ => revision & 0b11,
        };
        Ok(step << 2)
    }

    /// Tells it what its own radio is, which it does not know until it has a program.
    fn describe_old(&mut self, radio: u32) -> Result<()> {
        const KNOWN: u32 = 0xF | 0b11 << 8 | 0b11_1111 << 10;
        /// Nobody says why, but Intel leaves it like this in the first two families.
        const EARLY: u32 = 1 << 9;
        const SOURCE: u32 = 0b11 << 24;
        const WITHOUT_EARLY_RESET: u32 = 1 << 22;
        if self.is_early() {
            // From the usual power.
            self.awake(|card| {
                card.change_inside(inside::POWER, SOURCE, 0);
                Ok(())
            })?;
        }
        let step = self.step()?;
        let (kind, radio_step, dash) = (radio & 3, radio >> 2 & 3, radio >> 4 & 3);
        let early = if self.is_early() { EARLY } else { 0 };
        let own = step | kind << 10 | dash << 12 | radio_step << 14 | early;
        self.change(register::HOW, KNOWN, own);
        if self.is_early() {
            self.awake(|card| {
                card.change_inside(inside::POWER, 0, WITHOUT_EARLY_RESET);
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Gives it one of its programs. It works when it says so.
    pub fn launch_old(&mut self, program: &Program, radio: u32) -> Result<()> {
        const IS_SWITCHED_OFF: u32 = 1 << 1;
        const IS_BLOCKED: u32 = 1 << 2;
        const SHADOWS: u32 = 0x800F_FFFF;
        self.hush();
        self.power_up()?;
        self.describe_old(radio)?;
        self.clear_rings();
        self.prepare_old_rings()?;
        self.change(register::SHADOWS, 0, SHADOWS);
        for bit in [IS_SWITCHED_OFF, IS_BLOCKED, IS_SWITCHED_OFF] {
            self.slot.write(register::NOT_BLOCKED, bit);
        }
        self.hush();
        if self.is_early() {
            for section in &program.first {
                self.load(section)?;
            }
            self.slot.write(register::RESET, 0);
            return Ok(());
        }

        const LET_GO: u32 = 1 << 24;
        self.awake(|card| {
            card.write_inside(inside::PROCESSORS, LET_GO);
            Ok(())
        })?;
        // It is told which sections each processor has, and then that there are no more.
        self.load_all(&program.first, 0, 0xFFFF)?;
        self.load_all(&program.second, 16, 0xFFFF_FFFF)
    }

    fn load_all(&mut self, sections: &[Section], shift: u32, end: u32) -> Result<()> {
        const LOADED: u32 = 0x1AF0;
        for (which, section) in sections.iter().enumerate() {
            self.load(section)?;
            let known = (1 << (which + 1)) - 1;
            self.awake(|card| {
                card.change(LOADED, 0, known << shift);
                Ok(())
            })?;
        }
        self.awake(|card| {
            card.slot.write(LOADED, end);
            Ok(())
        })
    }

    fn load(&mut self, section: &Section) -> Result<()> {
        /// This part of its memory can only be reached if it is told so.
        const FURTHER: core::ops::Range<u32> = 0x4_0000..0x5_8000;
        const IS_REACHED: u32 = 1 << 0;
        for (which, piece) in section.data.chunks(PIECE).enumerate() {
            let at = section.at.wrapping_add((which * PIECE) as u32);
            let is_further = FURTHER.contains(&at);
            if is_further {
                self.awake(|card| {
                    card.change_inside(inside::MORE_MEMORY, 0, IS_REACHED);
                    Ok(())
                })?;
            }
            self.load_piece(at, piece)?;
            if is_further {
                self.awake(|card| {
                    card.change_inside(inside::MORE_MEMORY, IS_REACHED, 0);
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    /// Writes a piece inside the card, which takes it from the shared memory.
    fn load_piece(&mut self, at: u32, piece: &[u8]) -> Result<()> {
        const PATIENCE: u64 = 1000;
        const HOW: u32 = 0x1E20;
        const TARGET: u32 = 0x19C8;
        const SOURCE: u32 = 0x1948;
        const SIZE: u32 = 0x194C;
        const STATE: u32 = 0x1E28;
        const IS_READY: u32 = 1 << 20 | 1 << 12 | 0b11;
        const MOVE: u32 = 1 << 31 | 1 << 20;
        self.slot.store(place::PROGRAM, piece);
        self.slot.write(register::HAPPENED, happened::MOVED);
        self.slot.write(register::HAPPENED_IN_RINGS, !0);
        let source = self.address(place::PROGRAM);
        self.awake(|card| {
            let steps = [
                (HOW, 0),
                (TARGET, at),
                (SOURCE, source),
                (SIZE, piece.len() as u32),
                (STATE, IS_READY),
                (HOW, MOVE),
            ];
            for (register, value) in steps {
                card.slot.write(register, value);
            }
            Ok(())
        })?;
        self.wait(PATIENCE, |card| {
            let happened = card.check()?;
            Ok((happened & happened::MOVED != 0).then_some(()))
        })?;
        self.slot.write(register::HAPPENED_IN_RINGS, !0);
        Ok(())
    }

    /// Leaves in the shared memory what its second processor brings when it needs it: the signature, in a
    /// page of its own, and the pages, in groups. Returns where each one is, and how many pages there
    /// are in the last one.
    pub(super) fn store_pages(&mut self, signature: &[u8], pages: &[u8]) -> (Vec<u32>, u32) {
        const GROUP: usize = PAGES * PAGE;
        // Each group has to be at a multiple of its size.
        let start = place::PROGRAM + PIECE;
        let address = self.address(start);
        let start = start + (address.next_multiple_of(GROUP as u32) - address) as usize;
        let mut places = Vec::new();
        for (which, data) in [signature]
            .into_iter()
            .chain(pages.chunks(GROUP))
            .enumerate()
        {
            let own = start + which * GROUP;
            self.slot.store(own, data);
            places.push(self.address(own));
        }
        let last = pages.chunks(GROUP).last().unwrap_or(&[]);
        (places, last.len().div_ceil(PAGE) as u32)
    }

    /// Leaves it without touching the memory.
    pub fn stop_old_rings(&mut self) {
        // Whether each thing works or not, the reset that comes afterwards is what counts.
        let _ = self.awake(|card| {
            card.stop_sending();
            Ok(())
        });
        let _ = self.stop_receiving();
        if self.is_early() {
            let _ = self.awake(|card| {
                card.write_inside(inside::STOPPED_CLOCKS, MOVES_MEMORY);
                Ok(())
            });
        }
    }

    /// Its program already works, and the link can sleep again.
    pub(super) fn let_link_sleep(&mut self) -> Result<()> {
        if !self.is_early() {
            return Ok(());
        }
        self.awake(|card| {
            card.change_inside(inside::LINK, LINK_STAYS_AWAKE, 0);
            Ok(())
        })
    }

    /// The address that is written far inside it, in case it is nowhere else.
    pub(super) fn read_old_mac(&mut self) -> Result<[u8; 6]> {
        const PLACES: [u32; 2] = [0xA0_3080, 0xA0_3084];
        let words = self.awake(|card| Ok(PLACES.map(|one| card.read_inside(one))))?;
        let ([a, b, c, d], [_, _, e, f]) = (words[0].to_be_bytes(), words[1].to_be_bytes());
        Ok([a, b, c, d, e, f])
    }
}
