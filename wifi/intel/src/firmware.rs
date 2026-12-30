//! The file with the program of the card: a list of parts, each with its number and its size. The
//! program itself is that of its two processors, and what the second one brings from the computer when
//! it needs it.

use crate::Result;
use alloc::vec::Vec;
use wifi_card::Failure;

/// The versions of the orders that are used, by their group and number. Those of another file could be
/// written in another way.
const ORDERS: [(u8, u8, u8); 22] = [
    (0x1, 0x08, 4),
    (0x1, 0x0C, 5),
    (0x1, 0x0D, 15),
    (0x1, 0x18, 12),
    (0x1, 0x1C, 9),
    (0x1, 0x1E, 2),
    (0x1, 0x28, 5),
    (0x1, 0x2B, 2),
    (0x1, 0x6A, 3),
    (0x1, 0x98, 1),
    (0x1, 0x9B, 6),
    (0x1, 0xA9, 1),
    (0x1, 0xC8, 1),
    (0x1, 0xD0, 1),
    (0x1, 0xD1, 3),
    (0x1, 0xD2, 4),
    (0x2, 0x01, 2),
    (0x3, 0x05, 1),
    (0x5, 0x08, 2),
    (0x5, 0x0F, 4),
    (0x5, 0x17, 3),
    (0x5, 0x18, 1),
];
/// And those of what it says.
const ANSWERS: [(u8, u8, u8); 7] = [
    (0x0, 0x01, 6),
    (0x0, 0xC1, 4),
    (0x1, 0x1C, 7),
    (0x1, 0xC8, 5),
    (0x3, 0xFB, 2),
    (0x5, 0x17, 2),
    (0xC, 0x02, 4),
];

pub struct Firmware<'a> {
    /// What each processor has, and what is brought.
    pub first: Vec<&'a [u8]>,
    pub second: Vec<&'a [u8]>,
    pub more: Vec<&'a [u8]>,
    /// What its radio is like: its type, and the antennas that it has.
    pub radio: u32,
    /// When it has to adjust it.
    pub adjusts: [u32; 2],
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

impl<'a> Firmware<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self> {
        Self::parse(file).ok_or(Failure::File)
    }

    fn parse(file: &'a [u8]) -> Option<Self> {
        const MARK: [u8; 8] = [0, 0, 0, 0, 0x49, 0x57, 0x4C, 0x0A];
        const HEADER: usize = 88;
        const SECTION: u32 = 19;
        const ADJUSTS: u32 = 22;
        const RADIO: u32 = 23;
        const VERSIONS: u32 = 48;
        /// What goes in the place of a section to say that those of the other one start.
        const NEXT: u32 = 0xFFFF_CCCC;
        const BROUGHT: u32 = 0xAAAA_BBBB;
        /// The table that the card reads has no room for more.
        const MOST: usize = 64;
        if !file.starts_with(&MARK) {
            return None;
        }
        let mut rest = file.get(HEADER..)?;
        let mut parts = [Vec::new(), Vec::new(), Vec::new()];
        let mut which = 0;
        let (mut radio, mut adjusts) = (None, None);
        let mut versions: &[[u8; 4]] = &[];
        while !rest.is_empty() {
            let (kind, size) = (word(rest, 0)?, word(rest, 4)? as usize);
            let body = rest.get(8..)?.get(..size)?;
            // The last one may not be filled up.
            let whole = (8 + size.next_multiple_of(4)).min(rest.len());
            rest = &rest[whole..];
            match kind {
                SECTION => match (word(body, 0)?, which) {
                    (NEXT, 0) => which = 1,
                    (BROUGHT, 1) => which = 2,
                    (NEXT | BROUGHT, _) => return None,
                    _ => parts[which].push(&body[4..]),
                },
                // First goes for which program, and there is only one.
                ADJUSTS => adjusts = word(body, 4).zip(word(body, 8)),
                RADIO => radio = word(body, 0),
                VERSIONS => versions = body.as_chunks().0,
                _ => {}
            }
        }
        let has = |&(group, number, version): &(u8, u8, u8), at: usize| {
            let mut all = versions.iter();
            all.any(|one| (one[0], one[1], one[at]) == (number, group, version))
        };
        let is_known =
            ORDERS.iter().all(|one| has(one, 2)) && ANSWERS.iter().all(|one| has(one, 3));
        let is_whole = parts.iter().all(|one| (1..=MOST).contains(&one.len()));
        let [first, second, more] = parts;
        (is_known && is_whole).then_some(Self {
            first,
            second,
            more,
            radio: radio?,
            adjusts: adjusts?.into(),
        })
    }

    /// With which ones it can send, as bits, and with which ones it can receive.
    pub fn antennas(&self) -> [u32; 2] {
        [self.radio >> 16 & 0xF, self.radio >> 20 & 0xF]
    }
}
