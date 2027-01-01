//! Bringing its program to a chip of PCI Express: it is left as when it is turned on, its memory is
//! filled, and its processor is let go.

use crate::cores::{Card, part};
use crate::files::{Program, Settings};
use crate::pci::Slot;
use crate::rings::Rings;
use crate::{Failure, Result};
use wifi_card::Clock;

/// Registers of the configuration space.
mod config {
    pub const LINK: u32 = 0xBC;
    /// Those that the old ones lose, which have to be written again.
    pub const LOST: [u32; 11] = [
        0x4, 0x4C, 0x58, 0x5C, 0x60, 0x64, 0xDC, 0x228, 0x248, 0x4E0, 0x4F4,
    ];
    /// The size of the window of the memory.
    pub const SIZE: u32 = 0x4E0;
}

/// Where the memory of the program begins.
fn base(chip: u32, revision: u32) -> Result<u32> {
    Ok(match chip {
        0x4350 | 0x4356 | 43567 | 43569 | 43570 | 0x4358 | 43602 | 0x4371 => 0x18_0000,
        0x4366 | 43465 | 43664 | 43666 => 0x20_0000,
        0x4355 if revision < 9 => 0x18_0000,
        0x4355 => 0x16_0000,
        _ => return Err(Failure::Model(chip)),
    })
}

impl<S: Slot> Card<S> {
    /// Leaves it as when it is turned on. Its clock does it when its time runs out.
    fn renew(&mut self) -> Result<()> {
        const SLEEPS: u32 = 0b11;
        const CLOCK: u32 = 0x80;
        self.look_at_pci()?;
        // The bus does not sleep meanwhile.
        let link = self.slot.configuration(config::LINK);
        self.check(link)?;
        self.slot.set_configuration(config::LINK, link & !SLEEPS);
        if self.part(part::COMMON)?.revision >= 65 {
            const EVENTS: u32 = 0x20;
            const HOW: u32 = 0xF000_0000;
            const TIME: u32 = 0x0FFF_FFFF;
            const ONE: u32 = 0x1000_0000;
            const ALL: u32 = 0x8000_0000;
            let is_old = self.part(part::PCI)?.revision < 66;
            let which = if is_old { ONE | ALL } else { ONE };
            let clock = self.register(part::COMMON, CLOCK)? & !HOW | which;
            self.set_register(part::COMMON, CLOCK, clock)?;
            self.set_register(part::COMMON, CLOCK, clock & !TIME | 4)?;
            self.slot.sleep(10);
            let events = self.register(part::COMMON, EVENTS)?;
            self.set_register(part::COMMON, EVENTS, events | which)?;
        } else {
            self.set_register(part::COMMON, CLOCK, 4)?;
            self.slot.sleep(100);
        }
        self.look_at_pci()?;
        self.slot.set_configuration(config::LINK, link);
        Ok(())
    }
}

impl<S: Slot> Rings<S> {
    /// Leaves the chip as when it is turned on, and stopped.
    pub fn reset(&mut self) -> Result<()> {
        self.card.halt()?;
        self.card.renew()?;
        let revision = self.card.part(part::PCI)?.revision;
        self.set_revision(revision);
        if revision <= 13 {
            for at in config::LOST {
                self.renew(at)?;
            }
        }
        self.silence()?;
        self.card.halt()
    }

    /// Brings the program, with the settings of the board if there are, and lets it begin. Returns where
    /// it says things of itself.
    pub fn bring(
        &mut self,
        program: &Program,
        settings: Option<&Settings>,
        has_apart_amplifiers: bool,
    ) -> Result<u32> {
        const PATIENCE: u64 = 5000;
        let (chip, revision) = (self.card.chip, self.card.revision);
        self.renew(config::SIZE)?;
        let own = self.card.memory()?;
        let size = program.size.unwrap_or(own);
        let base = base(chip, revision)?;
        let end = base.checked_add(size).ok_or(Failure::File)?;
        if size & 3 != 0 || end > self.card.slot.size() {
            return Err(Failure::Nonsense);
        }
        let settings = settings.map_or(&[][..], |one| &one.0);
        if program.data.len() + settings.len() + 4 > size as usize {
            return Err(Failure::File);
        }
        if chip == 43602 {
            self.prepare_43602(has_apart_amplifiers)?;
        }
        self.prepare_doors()?;
        self.card.slot.bring(base, program.data);
        // The last word says when the program has begun.
        let place = end - 4;
        self.set_number(place, 0)?;
        if !settings.is_empty() {
            self.card.slot.bring(end - settings.len() as u32, settings);
        }
        let before = self.number(place)?;
        if chip == 43602 {
            let memory = self.card.part(part::MEMORY)?;
            self.card.restart(memory, 0, 0, 0)?;
        }
        self.set_number(0, program.start)?;
        self.card.go()?;

        let begun = self.now();
        loop {
            self.sleep(50);
            let said = self.number(place)?;
            if said != before {
                return match (base..end).contains(&said) {
                    true => Ok(said),
                    false => Err(Failure::Nonsense),
                };
            }
            if self.now().saturating_sub(begun) >= PATIENCE {
                return Err(Failure::Silent);
            }
        }
    }

    fn prepare_43602(&mut self, has_apart_amplifiers: bool) -> Result<()> {
        const WHICH: u32 = 0x40;
        const REST: u32 = 0x4C;
        if has_apart_amplifiers {
            const HOW: u32 = 0x28;
            const ARE_APART: u32 = 1 << 4;
            let how = self.card.register(part::COMMON, HOW)?;
            if how & ARE_APART == 0 {
                self.card.set_register(part::COMMON, HOW, how | ARE_APART)?;
            }
        }
        for bank in [5, 7] {
            self.card.set_register(part::OLD_PROCESSOR, WHICH, bank)?;
            self.card.set_register(part::OLD_PROCESSOR, REST, 0)?;
        }
        Ok(())
    }
}
