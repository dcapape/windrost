//! The file with the program of the card: a list of parts, each with its number and its size. The
//! program itself is that of its two processors, and what the second one brings from the computer when
//! it needs it.

use crate::{Kind, Result};
use alloc::vec::Vec;
use wifi_card::Failure;

/// The versions of the orders that are used, by their group and number. Those of another file could be
/// written in another way.
const ORDERS: [(u8, u8, u8); 13] = [
    (0x1, 0x0C, 5),
    (0x1, 0x1E, 2),
    (0x1, 0x6A, 3),
    (0x1, 0x98, 1),
    (0x1, 0x9B, 6),
    (0x1, 0xA9, 1),
    (0x1, 0xC8, 1),
    (0x1, 0xD0, 1),
    (0x1, 0xD1, 3),
    (0x1, 0xD2, 4),
    (0x2, 0x01, 2),
    (0x5, 0x08, 2),
    (0x5, 0x0F, 4),
];
/// Those that each family has in its own way.
const OWN_ORDERS: [&[(u8, u8, u8)]; 3] = [
    &[
        (0x1, 0x0D, 15),
        (0x1, 0x18, 12),
        (0x1, 0x28, 5),
        (0x1, 0x2B, 2),
        (0x3, 0x05, 1),
        (0x1, 0x08, 4),
        (0x1, 0x1C, 9),
        (0x5, 0x16, 2),
        (0x5, 0x17, 3),
        (0x5, 0x18, 1),
    ],
    &[
        (0x1, 0x0D, 15),
        (0x1, 0x18, 12),
        (0x1, 0x28, 5),
        (0x1, 0x2B, 2),
        (0x3, 0x05, 1),
        (0x1, 0x08, 3),
        (0x1, 0x17, 3),
        (0x1, 0x1C, 10),
        (0x1, 0x1D, 2),
        (0x5, 0x16, 1),
    ],
    // They do not say that of the access point, which is the first one.
    &[
        (0x1, 0x0D, 17),
        (0x1, 0x1C, 10),
        (0x3, 0x05, 2),
        (0x3, 0x08, 2),
        (0x3, 0x09, 2),
        (0x5, 0x16, 2),
        (0x5, 0x17, 3),
        (0x5, 0x18, 1),
    ],
];
/// That of the place, which is written in the same way in both.
const PLACES: [(u8, u8, u8); 2] = [(0x1, 0x08, 4), (0x1, 0x08, 5)];
/// And those of what it says.
const ANSWERS: [(u8, u8, u8); 3] = [(0x0, 0x01, 6), (0x1, 0x1C, 7), (0xC, 0x02, 4)];
const OWN_ANSWERS: [&[(u8, u8, u8)]; 3] = [
    &[(0x0, 0xC1, 4), (0x3, 0xFB, 2), (0x5, 0x17, 2)],
    &[
        (0x0, 0xC1, 5),
        (0x1, 0x1D, 2),
        (0x3, 0xFB, 2),
        (0xC, 0xFE, 1),
    ],
    &[
        (0x0, 0xC1, 5),
        (0x3, 0xFB, 3),
        (0x5, 0x17, 2),
        (0xC, 0xFE, 1),
    ],
];
/// What the laws of a country are said in, and where in it how many channels there are is.
const LAWS: [((u8, u8, u8), usize); 3] = [
    ((0x1, 0xC8, 5), 16),
    ((0x1, 0xC8, 6), 16),
    ((0x1, 0xC8, 8), 20),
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
    /// What the new family runs first, which is what brings all the rest.
    pub loader: &'a [u8],
    /// It has a half for each band.
    pub is_double: bool,
    /// It wants each part of what its radio is told apart.
    pub takes_parts: bool,
    pub laws_at: usize,
}

pub fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Takes the next part of a file, with its number, and leaves the rest.
pub fn part<'a>(rest: &mut &'a [u8]) -> Option<(u32, &'a [u8])> {
    let (kind, size) = (word(rest, 0)?, word(rest, 4)? as usize);
    let body = rest.get(8..)?.get(..size)?;
    // The last one may not be filled up.
    let whole = (8 + size.next_multiple_of(4)).min(rest.len());
    *rest = &rest[whole..];
    Some((kind, body))
}

/// How every file starts, and where its parts are.
pub const MARK: [u8; 8] = [0, 0, 0, 0, 0x49, 0x57, 0x4C, 0x0A];
pub const START: usize = 88;
pub const SECTION: u32 = 19;
/// What goes in the place of a section to say that those of the other one start, and that those that
/// are brought do.
pub const NEXT: u32 = 0xFFFF_CCCC;
pub const BROUGHT: u32 = 0xAAAA_BBBB;

/// What its radio is told besides its program, from the second file, which has it for several cards:
/// for each one, what it is allowed to be, which it says when it starts, and which chips it goes with.
/// `None` if there is nothing for this one, which then works without it.
pub fn more(file: &[u8], allowed: [u32; 3], chip: u32, radio: u32) -> Result<Option<Vec<&[u8]>>> {
    find_more(file, allowed, chip, radio).ok_or(Failure::File)
}

fn find_more(file: &[u8], allowed: [u32; 3], chip: u32, radio: u32) -> Option<Option<Vec<&[u8]>>> {
    const ALLOWED: u32 = 64;
    const CHIPS: u32 = 58;
    /// It only separates.
    const NOTHING: u32 = 0xDDDD_EEEE;
    let mut rest = file;
    let (mut is_allowed, mut is_ours) = (false, false);
    let mut found = Vec::new();
    while !rest.is_empty() {
        let (kind, body) = part(&mut rest)?;
        match kind {
            ALLOWED => {
                if is_ours && !found.is_empty() {
                    break;
                }
                let own = [word(body, 0)?, word(body, 4)?, word(body, 8)?];
                (is_allowed, is_ours) = (own == allowed, false);
                found.clear();
            }
            CHIPS if is_allowed => {
                let own = word(body, 0)?;
                is_ours |= (own & 0xFFFF, own >> 16) == (chip, radio);
            }
            SECTION if is_allowed && word(body, 0)? != NOTHING => found.push(&body[4..]),
            _ => {}
        }
    }
    Some((is_ours && !found.is_empty()).then_some(found))
}

impl<'a> Firmware<'a> {
    pub(crate) fn read(file: &'a [u8], kind: Kind) -> Result<Self> {
        Self::parse(file, kind).ok_or(Failure::File)
    }

    fn parse(file: &'a [u8], card: Kind) -> Option<Self> {
        const ADJUSTS: u32 = 22;
        const RADIO: u32 = 23;
        const ABILITIES: u32 = 30;
        const VERSIONS: u32 = 48;
        const LOADER: u32 = 52;
        /// Which one of its abilities, which come 32 at a time.
        const IS_DOUBLE: u32 = 40;
        const TAKES_PARTS: u32 = 32;
        /// The table that the card reads has no room for more.
        const MOST: usize = 64;
        if !file.starts_with(&MARK) {
            return None;
        }
        let mut rest = file.get(START..)?;
        let mut parts = [Vec::new(), Vec::new(), Vec::new()];
        let mut which = 0;
        let (mut radio, mut adjusts) = (None, None);
        let (mut loader, mut is_double): (&[u8], bool) = (&[], false);
        let mut takes_parts = false;
        let mut versions: &[[u8; 4]] = &[];
        while !rest.is_empty() {
            let (kind, body) = part(&mut rest)?;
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
                ABILITIES if word(body, 0)? == IS_DOUBLE / 32 => {
                    let has =
                        |ability: u32| word(body, 4).map(|all| all >> (ability % 32) & 1 != 0);
                    (is_double, takes_parts) = (has(IS_DOUBLE)?, has(TAKES_PARTS)?);
                }
                LOADER => loader = body,
                VERSIONS => versions = body.as_chunks().0,
                _ => {}
            }
        }
        let has = |&(group, number, version): &(u8, u8, u8), at: usize| {
            let mut all = versions.iter();
            all.any(|one| (one[0], one[1], one[at]) == (number, group, version))
        };
        let own = usize::from(card.is_new) + usize::from(card.is_apart);
        let mut orders = ORDERS.iter().chain(OWN_ORDERS[own]);
        let mut answers = ANSWERS.iter().chain(OWN_ANSWERS[own]);
        let is_known = orders.all(|one| has(one, 2))
            && answers.all(|one| has(one, 3))
            && (!card.is_apart || PLACES.iter().any(|one| has(one, 2)));
        let laws = LAWS.iter().find(|(one, _)| has(one, 3));
        let is_whole = parts.iter().all(|one| (1..=MOST).contains(&one.len()))
            && loader.is_empty() != card.is_new;
        let [first, second, more] = parts;
        (is_known && is_whole).then_some(Self {
            first,
            second,
            more,
            radio: radio?,
            adjusts: adjusts?.into(),
            loader,
            is_double,
            takes_parts,
            laws_at: laws?.1,
        })
    }

    /// With which ones it can send, as bits, and with which ones it can receive.
    pub fn antennas(&self) -> [u32; 2] {
        [self.radio >> 16 & 0xF, self.radio >> 20 & 0xF]
    }
}
