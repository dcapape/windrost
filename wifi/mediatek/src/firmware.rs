//! The program of the chip, which has to be given to it each time: first a patch for the one that it
//! has inside, and then the one that does the work.

use crate::chip::Chip;
use crate::link::Link;
use crate::message::Order;
use crate::newer::Family;
use crate::{Failure, Result};
use alloc::vec::Vec;

/// What fits in each transfer, and is a multiple of what is encrypted together.
const PIECE: usize = 4080;

mod mode {
    pub const IS_ENCRYPTED: u32 = 1 << 0;
    pub const FROM_THE_START: u32 = 1 << 3;
    /// It is for another part of the chip.
    pub const IS_FOR_OTHER: u32 = 1 << 4;
    pub const IS_SCRAMBLED: u32 = 1 << 6;
    pub const ANSWERS: u32 = 1 << 31;

    pub fn key(number: u32) -> u32 {
        (number & 3) << 1
    }
}

/// A part of a file, and where it goes.
#[derive(Debug, PartialEq)]
struct Section<'a> {
    address: u32,
    mode: u32,
    data: &'a [u8],
}

fn number(place: &[u8], at: usize) -> Option<[u8; 4]> {
    place.get(at..at.checked_add(4)?)?.try_into().ok()
}

/// The patch starts with a header and a list of sections, with the numbers the other way round.
fn read_patch(file: &[u8]) -> Option<Vec<Section<'_>>> {
    const HEADER: usize = 96;
    const ENTRY: usize = 64;
    const COUNT: usize = 44;
    const IS_CODE: u32 = 2;
    const WITHOUT_SECURITY: u32 = !0;
    let read = |place: &[u8], at: usize| Some(u32::from_be_bytes(number(place, at)?));
    let size = |place: &[u8], at: usize| usize::try_from(read(place, at)?).ok();
    let count = size(file, COUNT)?;
    let list = file.get(HEADER..)?.get(..count.checked_mul(ENTRY)?)?;
    let section = |entry| {
        if read(entry, 0)? & 0xFFFF != IS_CODE {
            return None;
        }
        let (start, length) = (size(entry, 4)?, size(entry, 16)?);
        let security = read(entry, 20)?;
        let encryption = match security >> 24 {
            _ if security == WITHOUT_SECURITY => 0,
            0 => 0,
            1 => mode::IS_ENCRYPTED | mode::FROM_THE_START | mode::key(security),
            2 => mode::IS_ENCRYPTED | mode::FROM_THE_START | mode::IS_SCRAMBLED,
            _ => return None,
        };
        Some(Section {
            address: read(entry, 12)?,
            mode: encryption | mode::ANSWERS,
            data: file.get(start..start.checked_add(length)?)?,
        })
    };
    let all: Option<Vec<_>> = list
        .as_chunks::<ENTRY>()
        .0
        .iter()
        .map(|entry| section(entry))
        .collect();
    all.filter(|all| !all.is_empty())
}

/// The other one ends with the list, and its sections are one after another from the start. It also
/// returns the address where it starts, if it is not the usual one.
fn read_code(file: &[u8]) -> Option<(Vec<Section<'_>>, Option<u32>)> {
    const TRAILER: usize = 36;
    const ENTRY: usize = 40;
    const IS_ENCRYPTED: u8 = 1 << 0;
    const IS_SCRAMBLED: u8 = 1 << 4;
    const IS_START: u8 = 1 << 5;
    /// It is for whoever loads it, and not for the chip.
    const IS_DATA: u8 = 1 << 6;
    let read = |place: &[u8], at: usize| Some(u32::from_le_bytes(number(place, at)?));
    let (rest, trailer) = file.split_at_checked(file.len().checked_sub(TRAILER)?)?;
    let count = usize::from(trailer[2]);
    let (mut data, list) = rest.split_at_checked(rest.len().checked_sub(count * ENTRY)?)?;
    let (mut all, mut start) = (Vec::new(), None);
    for entry in list.as_chunks::<ENTRY>().0 {
        let (address, size) = (read(entry, 16)?, read(entry, 20)?);
        let flags = entry[24];
        let (own, rest) = data.split_at_checked(usize::try_from(size).ok()?)?;
        data = rest;
        if flags & IS_DATA != 0 {
            continue;
        }
        if flags & IS_START != 0 {
            start = Some(address);
        }
        let mut mode = mode::ANSWERS | mode::key(u32::from(flags) >> 1);
        if flags & IS_ENCRYPTED != 0 {
            mode |= mode::IS_ENCRYPTED | mode::FROM_THE_START;
        }
        if flags & IS_SCRAMBLED != 0 {
            mode |= mode::IS_SCRAMBLED;
        }
        all.push(Section {
            address,
            mode,
            data: own,
        });
    }
    (!all.is_empty()).then_some((all, start))
}

/// That of the part that is shared starts with a header and a list. The first section, which is what
/// it is signed with, goes with part of them; the others follow.
fn read_shared(file: &[u8]) -> Option<Vec<&[u8]>> {
    const START: usize = 32;
    const COUNT: usize = 44;
    const HEADER: usize = 96;
    const ENTRY: usize = 64;
    const KIND: u32 = 0xFF_FFFF;
    const IS_SIGNATURE: u32 = 1 << 16 | 5;
    let read = |at: usize| Some(u32::from_le_bytes(number(file, at)?));
    let size = |at: usize| usize::try_from(read(at)?).ok();
    let count = size(COUNT)?;
    let list = file.get(HEADER..)?.get(..count.checked_mul(ENTRY)?)?;
    if count < 2 || read(HEADER)? & KIND != IS_SIGNATURE {
        return None;
    }
    let end = HEADER + list.len();
    let first = file.get(START..end.checked_add(size(HEADER + 8)?)?)?;
    let others = (1..count).map(|which| {
        let entry = HEADER + which * ENTRY;
        file.get(size(entry + 4)?..)?.get(..size(entry + 8)?)
    });
    core::iter::once(Some(first)).chain(others).collect()
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|word| word.to_le_bytes()).collect()
}

impl<L: Link> Chip<L> {
    fn load(&mut self, section: &Section) -> Result<(), L::Error> {
        /// Those of the patch are told in another way.
        const OF_PATCH: [u32; 2] = [0x20_0000, 0x90_0000];
        let of_newer_patch = match self.family {
            Family::First | Family::Double => 0xE000_2800,
            Family::Last => 0xE000_2000,
        };
        let is_of_patch = OF_PATCH.contains(&section.address)
            || self.is_newer && section.address == of_newer_patch;
        let order = match is_of_patch {
            true => Order::START_PATCH,
            false => Order::ADDRESS,
        };
        let size = section.data.len() as u32;
        self.ask_loader(order, &words(&[section.address, size, section.mode]))?;
        self.give(section.data)
    }

    fn give(&mut self, data: &[u8]) -> Result<(), L::Error> {
        data.chunks(PIECE)
            .try_for_each(|piece| self.link.load(piece))
    }

    /// The patch of the part that is shared, unless the other half of the chip has already put it.
    pub fn load_shared(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const RELEASE: u32 = 0;
        const TAKE: u32 = 1;
        /// They are not the same numbers as with the other patch.
        const IS_TAKEN: u8 = 0;
        const IS_LOADED: u8 = 1;
        const IS_RELEASED: u8 = 3;
        let sections = read_shared(file).ok_or(Failure::File)?;
        match self.ask_loader(Order::SHARED_TURN, &words(&[TAKE]))? {
            IS_LOADED => return Ok(()),
            IS_TAKEN => {}
            _ => return Err(Failure::Refused),
        }
        let last = sections.len() - 1;
        let load = |chip: &mut Self| {
            for (at, section) in sections.iter().enumerate() {
                // It decides on its own where it goes.
                let place = words(&[0, section.len() as u32]);
                chip.ask_loader(Order::START_SHARED, &place)?;
                chip.give(section)?;
                // It checks who has signed it before it takes the rest, and that rest at the end.
                if (at == 0 || at == last) && chip.ask_loader(Order::FINISH_SHARED, &[0; 4])? != 0 {
                    return Err(Failure::Refused);
                }
            }
            Ok(())
        };
        let loaded = load(self);
        let released = self.ask_loader(Order::SHARED_TURN, &words(&[RELEASE]));
        loaded?;
        match released? {
            IS_RELEASED => Ok(()),
            _ => Err(Failure::Refused),
        }
    }

    /// The patch, unless the other half of the chip, that of Bluetooth, has already put it.
    pub fn load_patch(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const RELEASE: u32 = 0;
        const TAKE: u32 = 1;
        const IS_LOADED: u8 = 1;
        const IS_TAKEN: u8 = 2;
        const IS_RELEASED: u8 = 3;
        let sections = read_patch(file).ok_or(Failure::File)?;
        match self.ask_loader(Order::PATCH_TURN, &words(&[TAKE]))? {
            IS_LOADED => return Ok(()),
            IS_TAKEN => {}
            _ => return Err(Failure::Refused),
        }
        let load = |chip: &mut Self| {
            sections.iter().try_for_each(|one| chip.load(one))?;
            match chip.ask_loader(Order::FINISH_PATCH, &[0; 4])? {
                0 => Ok(()),
                _ => Err(Failure::Refused),
            }
        };
        let loaded = load(self);
        // Whatever has happened, the turn is given back.
        let released = self.ask_loader(Order::PATCH_TURN, &words(&[RELEASE]));
        loaded?;
        match released? {
            IS_RELEASED => Ok(()),
            _ => Err(Failure::Refused),
        }
    }

    pub fn load_code(&mut self, file: &[u8]) -> Result<(), L::Error> {
        self.load_program(file, 0, 0)
    }

    /// The program of the radio, which is written like the other one.
    pub fn load_radio(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const IS_OF_RADIO: u32 = 1 << 3;
        self.load_program(file, mode::IS_FOR_OTHER, IS_OF_RADIO)
    }

    fn load_program(&mut self, file: &[u8], mode: u32, flags: u32) -> Result<(), L::Error> {
        const HAS_START: u32 = 1;
        let (mut sections, start) = read_code(file).ok_or(Failure::File)?;
        sections.iter_mut().for_each(|one| one.mode |= mode);
        sections.iter().try_for_each(|one| self.load(one))?;
        let flags = flags | if start.is_some() { HAS_START } else { 0 };
        self.ask_loader(Order::START, &words(&[flags, start.unwrap_or(0)]))?;
        Ok(())
    }
}
