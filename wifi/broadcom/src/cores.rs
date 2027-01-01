//! The parts of the chip, which are joined by a bus of their own, and how they are stopped and started.
//! The computer sees that bus through a window of four kilobytes.

use crate::pci::Slot;
use crate::{Failure, Gone, Result};
use alloc::vec::Vec;

/// The kinds of parts that matter.
pub(crate) mod part {
    pub const COMMON: u16 = 0x800;
    pub const MEMORY: u16 = 0x80E;
    pub const RADIO: u16 = 0x812;
    pub const POWER: u16 = 0x827;
    pub const PCI: u16 = 0x83C;
    pub const OLD_PROCESSOR: u16 = 0x83E;
    pub const OTHERS: u16 = 0x840;
    pub const NEW_PROCESSOR: u16 = 0x847;
    pub const NEW_MEMORY: u16 = 0x849;
}

/// Where the bus of the chip begins, which is with its common part.
const START: u32 = 0x1800_0000;
const PAGE: u32 = 0x1000;
/// The register of the configuration that says what is seen through the window.
const WINDOW: u32 = 0x80;

/// How each part is held. Every one has these two registers in its wrapper.
mod hold {
    pub const HOW: u32 = 0x408;
    pub const RESET: u32 = 0x800;

    pub const CLOCK: u32 = 1 << 0;
    pub const FORCE_CLOCK: u32 = 1 << 1;
    pub const IS_RESET: u32 = 1 << 0;

    /// Of the processors: they do not go on.
    pub const HALT: u32 = 1 << 5;
    /// Of the radio.
    pub const RADIO_CLOCK: u32 = 1 << 2;
    pub const RADIO_RESET: u32 = 1 << 3;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Part {
    pub kind: u16,
    pub revision: u8,
    base: u32,
    /// Zero if it cannot be held.
    wrapper: u32,
}

/// The card, as the bus of the computer gives it.
pub(crate) struct Card<S> {
    pub slot: S,
    pub chip: u32,
    pub revision: u32,
    parts: Vec<Part>,
}

impl<S: Slot> Card<S> {
    pub fn new(slot: S) -> Self {
        Self {
            slot,
            chip: 0,
            revision: 0,
            parts: Vec::new(),
        }
    }

    /// Whether what has been read is because there is nothing there.
    pub fn check(&mut self, value: u32) -> Result<u32> {
        match value == !0 && self.slot.configuration(0) == !0 {
            true => Err(Failure::Bus(Gone)),
            false => Ok(value),
        }
    }

    fn look_at(&mut self, page: u32) {
        self.slot.set_configuration(WINDOW, page);
        if self.slot.configuration(WINDOW) != page {
            self.slot.set_configuration(WINDOW, page);
        }
    }

    fn read(&mut self, address: u32) -> Result<u32> {
        self.look_at(address & !(PAGE - 1));
        let value = self.slot.read(address & (PAGE - 1));
        self.check(value)
    }

    fn write(&mut self, address: u32, value: u32) {
        self.look_at(address & !(PAGE - 1));
        self.slot.write(address & (PAGE - 1), value);
    }

    pub fn find(&self, kind: u16) -> Option<Part> {
        self.parts.iter().copied().find(|one| one.kind == kind)
    }

    /// One that a chip like these always has.
    pub fn part(&self, kind: u16) -> Result<Part> {
        self.find(kind).ok_or(Failure::Nonsense)
    }

    pub fn register(&mut self, kind: u16, at: u32) -> Result<u32> {
        let part = self.part(kind)?;
        self.read(part.base + at)
    }

    pub fn set_register(&mut self, kind: u16, at: u32, value: u32) -> Result<()> {
        let part = self.part(kind)?;
        self.write(part.base + at, value);
        Ok(())
    }

    /// Leaves the window on the part that talks with the computer.
    pub fn look_at_pci(&mut self) -> Result<()> {
        let part = self.part(part::PCI)?;
        self.look_at(part.base);
        Ok(())
    }

    /// Finds out which chip it is and what parts it has.
    pub fn identify(&mut self) -> Result<()> {
        /// The only bus that these chips have.
        const KIND: u32 = 1;
        const LIST: u32 = 0xFC;
        let said = self.read(START)?;
        if said == !0 || said >> 28 != KIND {
            return Err(Failure::Nonsense);
        }
        (self.chip, self.revision) = (said & 0xFFFF, said >> 16 & 0xF);
        let list = self.read(START + LIST)?;
        self.parts = self.read_parts(list)?;
        let has = |kind| self.find(kind).is_some();
        let has_memory = has(part::OLD_PROCESSOR) || has(part::NEW_MEMORY);
        let has_processor = has(part::OLD_PROCESSOR) || has(part::NEW_PROCESSOR);
        let is_whole = has(part::COMMON) && has(part::PCI) && has(part::RADIO);
        match is_whole && has_memory && has_processor {
            true => Ok(()),
            false => Err(Failure::Nonsense),
        }
    }

    /// The chip has a list of its parts, made of words of several kinds.
    fn read_parts(&mut self, start: u32) -> Result<Vec<Part>> {
        /// More than what any of them has.
        const MOST: u32 = 1024;
        let mut words = Vec::new();
        for number in 0..MOST {
            let word = self.read(start.wrapping_add(4 * number))?;
            words.push(word);
            if word & 0xF == Word::END {
                return Ok(parts(&words));
            }
        }
        Err(Failure::Nonsense)
    }

    /// Stops a part.
    fn hold(&mut self, part: Part, before: u32, during: u32) -> Result<()> {
        const TRIES: u32 = 30;
        const ALWAYS: u32 = hold::FORCE_CLOCK | hold::CLOCK;
        if part.wrapper == 0 {
            return Err(Failure::Nonsense);
        }
        let (how, reset) = (part.wrapper + hold::HOW, part.wrapper + hold::RESET);
        if self.read(reset)? & hold::IS_RESET == 0 {
            self.write(how, before | ALWAYS);
            self.read(how)?;
            self.write(reset, hold::IS_RESET);
            for _ in 0..TRIES {
                if self.read(reset)? == hold::IS_RESET {
                    break;
                }
                self.slot.rest(0);
            }
        }
        self.write(how, during | ALWAYS);
        self.read(how)?;
        Ok(())
    }

    /// Stops a part and starts it again.
    pub fn restart(&mut self, part: Part, before: u32, during: u32, after: u32) -> Result<()> {
        const TRIES: u32 = 50;
        self.hold(part, before, during)?;
        let (how, reset) = (part.wrapper + hold::HOW, part.wrapper + hold::RESET);
        let mut tries = 0;
        while self.read(reset)? & hold::IS_RESET != 0 {
            if tries == TRIES {
                return Err(Failure::Silent);
            }
            self.write(reset, 0);
            tries += 1;
            self.slot.rest(0);
        }
        self.write(how, after | hold::CLOCK);
        self.read(how)?;
        Ok(())
    }

    fn is_up(&mut self, part: Part) -> Result<bool> {
        let how = self.read(part.wrapper + hold::HOW)?;
        let is_reset = self.read(part.wrapper + hold::RESET)? & hold::IS_RESET != 0;
        Ok(how & (hold::FORCE_CLOCK | hold::CLOCK) == hold::CLOCK && !is_reset)
    }

    fn processor(&self) -> Result<Part> {
        let old = self.find(part::OLD_PROCESSOR);
        old.or_else(|| self.find(part::NEW_PROCESSOR))
            .ok_or(Failure::Nonsense)
    }

    /// Its processor stops, and its radio too: this way its memory can be touched.
    pub fn halt(&mut self) -> Result<()> {
        let processor = self.processor()?;
        let before = self.read(processor.wrapper + hold::HOW)? & hold::HALT;
        self.restart(processor, before, hold::HALT, hold::HALT)?;
        let radios: Vec<Part> = self.parts.clone();
        for radio in radios.into_iter().filter(|one| one.kind == part::RADIO) {
            let both = hold::RADIO_RESET | hold::RADIO_CLOCK;
            self.hold(radio, both, hold::RADIO_CLOCK)?;
        }
        Ok(())
    }

    /// Its processor begins with what there is in its memory.
    pub fn go(&mut self) -> Result<()> {
        let processor = self.processor()?;
        self.restart(processor, hold::HALT, 0, 0)
    }

    /// How much memory it has for the program.
    pub fn memory(&mut self) -> Result<u32> {
        const MOST: u32 = 4 << 20;
        const UNIT: u32 = 8192;
        let size = |banks: u32| ((banks & 0x7F) + 1) * UNIT;
        let mut all = 0;
        if self.find(part::OLD_PROCESSOR).is_some() {
            const BANKS: u32 = 0x04;
            const WHICH: u32 = 0x40;
            const HOW: u32 = 0x44;
            /// Its size is counted in pieces eight times smaller.
            const IS_FINE: u32 = 1 << 9;
            let banks = self.register(part::OLD_PROCESSOR, BANKS)?;
            for bank in 0..(banks & 0xF) + (banks >> 4 & 0xF) {
                self.set_register(part::OLD_PROCESSOR, WHICH, bank)?;
                let how = self.register(part::OLD_PROCESSOR, HOW)?;
                all += if how & IS_FINE != 0 {
                    size(how) / 8
                } else {
                    size(how)
                };
            }
        } else {
            const BANKS: u32 = 0;
            const WHICH: u32 = 0x10;
            const HOW: u32 = 0x40;
            let memory = self.part(part::NEW_MEMORY)?;
            if !self.is_up(memory)? {
                self.restart(memory, 0, 0, 0)?;
            }
            let said = self.register(part::NEW_MEMORY, BANKS)?;
            // The first ones are not to be written.
            let (fixed, banks) = match memory.revision {
                12.. => (said >> 24, said >> 16 & 0xFF),
                _ => (said >> 5 & 0x1F, said & 0x1F),
            };
            for bank in 0..banks {
                self.set_register(part::NEW_MEMORY, WHICH, bank + fixed)?;
                all += size(self.register(part::NEW_MEMORY, HOW)?);
            }
        }
        match all {
            1..=MOST => Ok(all),
            _ => Err(Failure::Nonsense),
        }
    }
}

struct Word;

impl Word {
    const PART: u32 = 0x1;
    const MASTER: u32 = 0x3;
    const PLACE: u32 = 0x5;
    const END: u32 = 0xF;
    /// Its address, or its size, has another word with the upper half.
    const IS_LONG: u32 = 1 << 3;

    fn kind(word: u32) -> u32 {
        match word & 0xF {
            0xD => Self::PLACE,
            kind => kind,
        }
    }
}

/// Reads the list, which ends in the word that says so.
fn parts(words: &[u32]) -> Vec<Part> {
    let mut all = Vec::new();
    let mut at = 0;
    while at + 1 < words.len() {
        let [first, second] = [words[at], words[at + 1]];
        if Word::kind(first) != Word::PART || Word::kind(second) != Word::PART {
            at += 1;
            continue;
        }
        at += 2;
        let kind = (first >> 8 & 0xFFF) as u16;
        let wrappers = (second >> 14 & 0x1F) + (second >> 19 & 0x1F);
        if wrappers == 0 && !matches!(kind, part::POWER | part::OTHERS) {
            continue;
        }
        let (base, wrapper, next) = places(words, at);
        at = next;
        let Some(base) = base else {
            continue;
        };
        all.push(Part {
            kind,
            revision: (second >> 24) as u8,
            base,
            wrapper: wrapper.unwrap_or(0),
        });
    }
    all
}

/// Where a part and its wrapper are, from the words that come after its two, and where the next one
/// begins.
fn places(words: &[u32], mut at: usize) -> (Option<u32>, Option<u32>, usize) {
    const OWN: u32 = 0;
    const SLAVE_WRAPPER: u32 = 2;
    const MASTER_WRAPPER: u32 = 3;
    const HAS_SIZE: u32 = 3;
    let (mut base, mut wrapper) = (None, None);
    let wanted = match words.get(at).map(|word| Word::kind(*word)) {
        Some(Word::MASTER) => {
            at += 1;
            MASTER_WRAPPER
        }
        Some(Word::PLACE) => SLAVE_WRAPPER,
        _ => return (None, None, at),
    };
    while base.is_none() || wrapper.is_none() {
        let Some(&word) = words.get(at) else {
            break;
        };
        match Word::kind(word) {
            Word::PLACE => at += 1,
            Word::PART | Word::END => break,
            _ => {
                at += 1;
                continue;
            }
        }
        at += usize::from(word & Word::IS_LONG != 0);
        let size = word >> 4 & 3;
        if size == HAS_SIZE {
            let is_long = words.get(at).is_some_and(|word| word & Word::IS_LONG != 0);
            at += 1 + usize::from(is_long);
        }
        // Those of the registers have one page or two.
        if size > 1 {
            continue;
        }
        let place = Some(word & !(PAGE - 1));
        match word >> 6 & 3 {
            OWN if base.is_none() => base = place,
            kind if kind == wanted && wrapper.is_none() => wrapper = place,
            _ => {}
        }
    }
    (base, wrapper, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_parts() {
        let words = [
            // The common part, with an address that has another word and one of a size of its own.
            0x4BF8_0001,
            0x4100_8201 | 1 << 14,
            0x1800_0005,
            0x1800_800D | 3 << 4,
            0,
            0x1000_0008,
            0,
            0x1810_0085,
            // The processor, which commands.
            0x4BF8_3E01,
            0x0100_4201,
            0x103,
            0x1800_2005,
            0x1810_20C5,
            // One that cannot be stopped.
            0x4BF8_9901,
            0x0100_0001,
            0x1800_9005,
            0xF,
        ];
        let all = parts(&words);
        let seen: Vec<_> = all
            .iter()
            .map(|one| (one.kind, one.revision, one.base, one.wrapper))
            .collect();
        let common = (part::COMMON, 0x41, 0x1800_0000, 0x1810_0000);
        // Its number is in twelve bits, and the maker is above.
        assert_eq!(seen[1], (part::OLD_PROCESSOR, 1, 0x1800_2000, 0x1810_2000));
        assert_eq!(
            (seen.len(), seen[0].1, seen[0].2, seen[0].3),
            (2, common.1, common.2, common.3)
        );
        // Cut anywhere, it does not fail.
        for size in 0..words.len() {
            parts(&words[..size]);
        }
    }
}
