//! The tables of names and values (ZAP): the folders, and what the pool says of itself.

use super::Dnode;
use crate::bytes::{u16_at, u32_at, u64_at};
use crate::{Error, Result, Source};
use alloc::vec::Vec;

const LEAF: u64 = 1 << 63;
const HEADER: u64 = LEAF + 1;
const SMALL: u64 = LEAF + 3;

pub struct Entry {
    pub name: Vec<u8>,
    /// The bytes of each number, and the numbers, with the highest byte first.
    width: usize,
    value: Vec<u8>,
}

impl Entry {
    /// The only number that it has.
    pub fn number(&self) -> Option<u64> {
        let bytes = self.value.first_chunk();
        (self.width == 8).then(|| bytes.map(|&bytes| u64::from_be_bytes(bytes)))?
    }

    pub fn shorts(&self) -> Option<Vec<u16>> {
        let pairs = self.value.as_chunks().0.iter();
        (self.width == 2).then(|| pairs.map(|&pair| u16::from_be_bytes(pair)).collect())
    }
}

impl<S: Source> super::Volume<S> {
    pub(super) fn entries(&mut self, table: &Dnode) -> Result<Vec<Entry>, S::Error> {
        let first = self.block(table, 0)?;
        match u64_at(&first, 0) {
            SMALL => Ok(small(&first)),
            HEADER => self.large(table, &first),
            _ => Err(Error::Damaged),
        }
    }

    pub(super) fn value(&mut self, table: &Dnode, name: &str) -> Result<Option<u64>, S::Error> {
        let entries = self.entries(table)?;
        let found = entries.iter().find(|entry| entry.name == name.as_bytes());
        Ok(found.and_then(Entry::number))
    }

    /// A table of pointers says in which block is each name, by its hash. Several go to the same one.
    fn large(&mut self, table: &Dnode, first: &[u8]) -> Result<Vec<Entry>, S::Error> {
        const MAGIC: u64 = 0x2_F52A_B2AB;
        /// Enough for hundreds of millions of names.
        const MOST: u64 = 4096;
        let (start, blocks) = (u64_at(first, 16), u64_at(first, 24));
        if u64_at(first, 8) != MAGIC || !table.unit.is_power_of_two() {
            return Err(Error::Damaged);
        }
        let mut leaves: Vec<u64> = Vec::new();
        let mut add = |pointers: &[u8]| {
            for pointer in pointers.as_chunks().0 {
                let leaf = u64::from_le_bytes(*pointer);
                if leaf != 0 && leaves.last() != Some(&leaf) {
                    leaves.push(leaf);
                }
            }
        };
        if blocks == 0 {
            // They fit in the second half of the first block.
            add(&first[first.len() / 2..]);
        } else {
            let end = start.checked_add(blocks).filter(|&end| end <= table.blocks);
            let end = end.filter(|_| blocks <= MOST).ok_or(Error::Damaged)?;
            for number in start..end {
                add(&self.block(table, number)?);
            }
        }
        leaves.sort_unstable();
        leaves.dedup();
        let mut entries = Vec::new();
        for number in leaves {
            if number >= table.blocks {
                return Err(Error::Damaged);
            }
            let leaf = self.block(table, number)?;
            read_leaf(&leaf, &mut entries).ok_or(Error::Damaged)?;
        }
        Ok(entries)
    }
}

/// One that fits in a block, with a number for each name.
fn small(block: &[u8]) -> Vec<Entry> {
    const ENTRY: usize = 64;
    const NAME: usize = 14;
    let entries = block.as_chunks::<ENTRY>().0.iter().skip(1);
    let entries = entries.filter(|entry| entry[NAME] != 0);
    let all = entries.map(|entry| Entry {
        name: until_zero(&entry[NAME..]),
        width: 8,
        value: u64_at(entry, 0).to_be_bytes().into(),
    });
    all.collect()
}

fn until_zero(name: &[u8]) -> Vec<u8> {
    let name = name.split(|&byte| byte == 0).next();
    name.unwrap_or_default().into()
}

/// One of the blocks of a large one: its names are in pieces, which make chains.
fn read_leaf(block: &[u8], entries: &mut Vec<Entry>) -> Option<()> {
    const MAGIC: u32 = 0x2AB_1EAF;
    const HEAD: usize = 48;
    const PIECE: usize = 24;
    const ENTRY: u8 = 252;
    const MORE: u8 = 251;
    const IN_PIECE: usize = 21;
    if u64_at(block, 0) != LEAF || u32_at(block, 24) != MAGIC {
        return None;
    }
    // Before the pieces, the table that says where each hash starts.
    let pieces = block.get(HEAD + block.len() / 32 * 2..)?;
    let pieces = pieces.as_chunks::<PIECE>().0;
    let chain = |first: u16, size: usize| {
        let mut bytes = Vec::new();
        let mut next = first;
        // A chain that goes round does not get longer than what is asked for.
        while bytes.len() < size {
            let piece = pieces
                .get(usize::from(next))
                .filter(|piece| piece[0] == MORE)?;
            bytes.extend_from_slice(&piece[1..=IN_PIECE]);
            next = u16_at(piece, 22);
        }
        bytes.truncate(size);
        Some(bytes)
    };
    // All the names together cannot take more than the block.
    let mut left = block.len();
    for piece in pieces.iter().filter(|piece| piece[0] == ENTRY) {
        let width = usize::from(piece[1]);
        let count = usize::from(u16_at(piece, 10));
        if !matches!(width, 1 | 2 | 4 | 8) {
            return None;
        }
        let length = usize::from(u16_at(piece, 6));
        left = left.checked_sub(length + width * count)?;
        let name = chain(u16_at(piece, 4), length)?;
        entries.push(Entry {
            name: until_zero(&name),
            width,
            value: chain(u16_at(piece, 8), width * count)?,
        });
    }
    Some(())
}
