//! The file with the programs of an older card. It is written like the others, but it brings two: the
//! one that measures the radio when it is turned on, and the one that is used. Each section says where
//! it goes inside the card.

use super::Age;
use crate::Result;
use crate::firmware::{BROUGHT, MARK, NEXT, SECTION, START, part, word};
use alloc::vec::Vec;
use wifi_card::Failure;

/// The versions of the orders that are used, by their number: those of the first two families, those of
/// the third one and those of the fourth one. Zero is that the file may say nothing of it, as the
/// oldest ones do, and none is that it is not used there.
const ORDERS: [(u8, [&[u8]; 3]); 25] = [
    (0x08, [&[1], &[1], &[2]]),
    (0x0C, [&[], &[2], &[2]]),
    (0x0D, [&[], &[7], &[8]]),
    (0x0E, [&[], &[1], &[1]]),
    (0x17, [&[0, 1], &[1], &[1]]),
    (0x18, [&[7], &[10], &[10]]),
    (0x19, [&[2], &[2], &[2]]),
    (0x1C, [&[0, 5], &[5], &[6]]),
    (0x1D, [&[0, 1], &[1], &[1]]),
    (0x1E, [&[1], &[1], &[1]]),
    (0x28, [&[1, 3], &[3], &[4]]),
    (0x29, [&[1, 2], &[2], &[2]]),
    (0x2B, [&[1], &[1], &[1]]),
    (0x2C, [&[1], &[2], &[]]),
    (0x4E, [&[1, 2], &[3], &[3]]),
    (0x4F, [&[], &[1], &[1]]),
    (0x51, [&[1], &[], &[]]),
    (0x6A, [&[0, 1], &[1], &[2]]),
    (0x77, [&[6], &[6], &[6]]),
    (0x88, [&[2], &[3], &[3]]),
    (0x98, [&[1], &[1], &[1]]),
    (0x9B, [&[6], &[6], &[6]]),
    (0xA9, [&[1], &[1], &[1]]),
    (0xD1, [&[3], &[3], &[3]]),
    (0xD2, [&[0, 3], &[3], &[3]]),
];

/// One part of a program, and where it goes.
#[derive(Clone, Copy)]
pub struct Section<'a> {
    pub at: u32,
    pub data: &'a [u8],
}

#[derive(Default)]
pub struct Program<'a> {
    /// What each processor has. The first two families only have one.
    pub first: Vec<Section<'a>>,
    pub second: Vec<Section<'a>>,
    /// What the second one brings from the computer when it needs it.
    pub more: Vec<Section<'a>>,
    /// When it has to adjust the radio.
    pub adjusts: [u32; 2],
}

pub struct Firmware<'a> {
    /// The one that measures, and the one that is used.
    pub measures: Program<'a>,
    pub usual: Program<'a>,
    /// What its radio is like: its type, and the antennas that it has.
    pub radio: u32,
    abilities: [u32; 4],
}

/// The abilities that change what it is told.
pub mod ability {
    /// It knows the laws of each country.
    pub const LAWS: u32 = 1;
    /// It wants to know how it is woken up.
    pub const CHIP: u32 = 37;
    /// It takes care of its own heat.
    pub const HEAT: u32 = 74;
}

/// Each program has, at most, this many pages of 4 KB that are brought.
pub const PAGE: usize = 4096;
/// How many of them go together.
pub const PAGES: usize = 8;
/// How many of those groups there can be.
pub const GROUPS: usize = 32;

impl<'a> Firmware<'a> {
    pub fn read(file: &'a [u8], age: Age) -> Result<Self> {
        Self::parse(file, age).ok_or(Failure::File)
    }

    fn parse(file: &'a [u8], age: Age) -> Option<Self> {
        const FIRST_SECTION: u32 = 20;
        const ADJUSTS: u32 = 22;
        const RADIO: u32 = 23;
        const CHANGES: u32 = 29;
        const ABILITIES: u32 = 30;
        const VERSIONS: u32 = 48;
        /// Each frame goes through the queue that the computer chooses, and the header of the orders is
        /// the long one.
        const CHOOSES_QUEUES: u32 = 12;
        const HAS_LONG_HEADER: u32 = 14;
        /// It would have to be given the keys and asked to search in another way.
        const HAS_OTHER_KEYS: u32 = 29;
        const HAS_OTHER_SEARCH: u32 = 58;
        /// It would have a half for each band.
        const IS_DOUBLE: [u32; 2] = [39, 40];
        if !file.starts_with(&MARK) {
            return None;
        }
        let mut rest = file.get(START..)?;
        let [mut usual, mut measures] = [const { Vec::new() }; 2];
        let mut adjusts = [[0; 2]; 2];
        let (mut radio, mut versions): (_, &[[u8; 4]]) = (None, &[]);
        let (mut changes, mut abilities) = ([0; 4], [0; 4]);
        while !rest.is_empty() {
            let (kind, body) = part(&mut rest)?;
            let section = || {
                Some(Section {
                    at: word(body, 0)?,
                    data: &body[4..],
                })
            };
            let set = |all: &mut [u32; 4]| {
                let (which, bits) = (word(body, 0)? as usize, word(body, 4)?);
                if let Some(own) = all.get_mut(which) {
                    *own |= bits;
                }
                Some(())
            };
            match kind {
                SECTION => usual.push(section()?),
                FIRST_SECTION => measures.push(section()?),
                ADJUSTS => {
                    if let Some(own) = adjusts.get_mut(word(body, 0)? as usize) {
                        *own = [word(body, 4)?, word(body, 8)?];
                    }
                }
                RADIO => radio = word(body, 0),
                CHANGES => set(&mut changes)?,
                ABILITIES => set(&mut abilities)?,
                VERSIONS => versions = body.as_chunks().0,
                _ => {}
            }
        }
        let family = match age {
            Age::First | Age::Second => 0,
            Age::Third => 1,
            Age::Fourth => 2,
        };
        let is_known = ORDERS.iter().all(|&(number, wanted)| {
            // The first group has two numbers.
            let mut all = versions.iter();
            let found = all.find(|one| one[0] == number && one[1] < 2 && one[2] != 99);
            let found = found.map_or(0, |one| one[2]);
            wanted[family].is_empty() || wanted[family].contains(&found)
        });
        let has = |all: &[u32; 4], one: u32| all[one as usize / 32] >> (one % 32) & 1 != 0;
        let is_known = is_known
            && has(&abilities, CHOOSES_QUEUES)
            && has(&changes, HAS_LONG_HEADER)
            && !has(&changes, HAS_OTHER_KEYS)
            && !has(&changes, HAS_OTHER_SEARCH)
            && !IS_DOUBLE.iter().any(|&one| has(&abilities, one));

        let [mut usual, mut measures] = [split(usual)?, split(measures)?];
        [usual.adjusts, measures.adjusts] = adjusts;
        let is_whole = match family {
            0 => !usual.first.is_empty(),
            _ => usual.is_whole(),
        };
        (is_known && is_whole && !measures.first.is_empty()).then_some(Self {
            measures,
            usual,
            radio: radio?,
            abilities,
        })
    }

    pub fn can(&self, ability: u32) -> bool {
        self.abilities[ability as usize / 32] >> (ability % 32) & 1 != 0
    }

    /// With which ones it can send, as bits, and with which ones it can receive.
    pub fn antennas(&self) -> [u32; 2] {
        [self.radio >> 16 & 0xF, self.radio >> 20 & 0xF]
    }
}

/// Tells what is of each processor by what goes between.
fn split(sections: Vec<Section>) -> Option<Program> {
    let mut program = Program::default();
    let mut which = 0;
    for section in sections {
        match (section.at, which) {
            (NEXT, 0) => which = 1,
            (BROUGHT, 1) => which = 2,
            // The newest ones say it again at the end.
            (NEXT, 2) => {}
            (NEXT | BROUGHT, _) => return None,
            (_, 0) => program.first.push(section),
            (_, 1) => program.second.push(section),
            _ => program.more.push(section),
        }
    }
    Some(program)
}

impl Program<'_> {
    /// It has something for both processors, and what the second one brings: a signature, and pages.
    fn is_whole(&self) -> bool {
        let [signature, pages] = &self.more[..] else {
            return false;
        };
        let count = pages.data.len().div_ceil(PAGE);
        !self.first.is_empty()
            && !self.second.is_empty()
            && signature.data.len() <= PAGE
            && (1..=GROUPS * PAGES).contains(&count)
    }
}
