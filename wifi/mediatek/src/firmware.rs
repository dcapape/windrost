//! The program of the chip, which has to be given to it each time: first a patch for the one that it
//! has inside, and then the one that does the work.

use crate::chip::Chip;
use crate::message::{Order, output, wrap};
use crate::{Bus, Failure, Result};
use alloc::vec::Vec;

/// What fits in each transfer, and is a multiple of what is encrypted together.
const PIECE: usize = 4080;

mod mode {
    pub const IS_ENCRYPTED: u32 = 1 << 0;
    pub const FROM_THE_START: u32 = 1 << 3;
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
    let all: Option<Vec<_>> = list.chunks_exact(ENTRY).map(section).collect();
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
    for entry in list.chunks_exact(ENTRY) {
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

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|word| word.to_le_bytes()).collect()
}

impl<B: Bus> Chip<B> {
    fn load(&mut self, section: &Section) -> Result<(), B::Error> {
        /// Those of the patch are told in another way.
        const OF_PATCH: [u32; 2] = [0x20_0000, 0x90_0000];
        let order = match OF_PATCH.contains(&section.address) {
            true => Order::START_PATCH,
            false => Order::ADDRESS,
        };
        let size = section.data.len() as u32;
        self.ask_loader(order, &words(&[section.address, size, section.mode]))?;
        for piece in section.data.chunks(PIECE) {
            self.bus.send(output::DATA, &wrap(&[piece]))?;
        }
        Ok(())
    }

    /// The patch, unless the other half of the chip, that of Bluetooth, has already put it.
    pub fn load_patch(&mut self, file: &[u8]) -> Result<(), B::Error> {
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

    pub fn load_code(&mut self, file: &[u8]) -> Result<(), B::Error> {
        const HAS_START: u32 = 1;
        let (sections, start) = read_code(file).ok_or(Failure::File)?;
        sections.iter().try_for_each(|one| self.load(one))?;
        let flags = if start.is_some() { HAS_START } else { 0 };
        self.ask_loader(Order::START, &words(&[flags, start.unwrap_or(0)]))?;
        Ok(())
    }
}
