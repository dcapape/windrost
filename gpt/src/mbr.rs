//! The first sector of a disk: the old partition table or, in a GPT disk, the one that protects it from
//! whoever only understands the old one.

use crate::SECTOR;
use alloc::vec::Vec;

const TABLE: usize = 446;
const ENTRY: usize = 16;
/// The whole disk is of another table.
const PROTECTIVE: u8 = 0xEE;

/// A partition of the old table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Old {
    pub kind: u8,
    pub first: u32,
    pub sectors: u32,
}

pub fn is_signed(sector: &[u8; SECTOR]) -> bool {
    sector[510..] == [0x55, 0xAA]
}

/// The partitions that it says, without checking them. None if it is not a table.
pub fn partitions(sector: &[u8; SECTOR]) -> Vec<Old> {
    if !is_signed(sector) {
        return Vec::new();
    }
    let number = |entry: &[u8], at: usize| {
        u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
    };
    sector[TABLE..510]
        .chunks(ENTRY)
        .map(|entry| Old {
            kind: entry[4],
            first: number(entry, 8),
            sectors: number(entry, 12),
        })
        .filter(|old| old.kind != 0)
        .collect()
}

pub fn is_protective(sector: &[u8; SECTOR]) -> bool {
    partitions(sector).iter().any(|old| old.kind == PROTECTIVE)
}

/// That of a GPT disk of so many sectors.
pub fn protective(sectors: u64) -> [u8; SECTOR] {
    let mut sector = [0; SECTOR];
    let entry = &mut sector[TABLE..][..ENTRY];
    // The old addresses, of cylinders: from the second sector to the last one that they can say.
    entry[1..4].copy_from_slice(&[0, 2, 0]);
    entry[4] = PROTECTIVE;
    entry[5..8].fill(0xFF);
    entry[8..12].copy_from_slice(&1_u32.to_le_bytes());
    let length = u32::try_from(sectors - 1).unwrap_or(u32::MAX);
    entry[12..].copy_from_slice(&length.to_le_bytes());
    sector[510..].copy_from_slice(&[0x55, 0xAA]);
    sector
}
