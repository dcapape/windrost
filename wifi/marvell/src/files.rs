//! The file with the program of the chip: a chain of blocks, each one with its header and its sum. The chip
//! checks them too, but one that is cut or damaged is not even begun.

use crate::{Failure, Result};
use alloc::vec::Vec;

/// What goes before the data of each block.
pub(crate) const HEADER: usize = 16;

mod kind {
    pub const DATA: u32 = 1;
    pub const LAST: u32 = 4;
    pub const JOINED: u32 = 5;
    /// What is of Bluetooth ends here, and that of the wifi begins.
    pub const END_OF_BLUETOOTH: u32 = 6;
    pub const BLUETOOTH: u32 = 7;
}

/// One of the blocks, as it is in the file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Block<'a> {
    pub header: &'a [u8],
    pub data: &'a [u8],
}

pub(crate) struct Program<'a> {
    pub data: &'a [u8],
    pub blocks: Vec<Block<'a>>,
    /// Where the part of the wifi begins, for when that of Bluetooth is already working.
    pub wifi: usize,
}

impl<'a> Program<'a> {
    /// The whole file has to be made of blocks that are right, from its beginning to its end.
    pub fn read<E>(data: &'a [u8]) -> Result<Self, E> {
        Self::walk(data).ok_or(Failure::File)
    }

    fn walk(data: &'a [u8]) -> Option<Self> {
        /// More than any of them has. The loader takes 2312 bytes at once at most.
        const MOST: usize = 2048;
        const SUM: usize = 4;
        let sums = sums();
        let is_right = |all: &[u8]| {
            let (data, sum) = all.split_at(all.len() - SUM);
            sum_of(&sums, data).to_be_bytes() == *sum
        };
        let mut blocks = Vec::new();
        let (mut at, mut wifi) = (0usize, None);
        loop {
            let header = data.get(at..at.checked_add(HEADER)?)?;
            let word = |at: usize| Some(u32::from_le_bytes(*header.get(at..)?.first_chunk()?));
            let (kind, says) = (word(0)?, usize::try_from(word(8)?).ok()?);
            if !is_right(header) {
                return None;
            }
            let size = match kind {
                kind::DATA if says > SUM => says,
                kind::JOINED => says,
                kind::LAST | kind::END_OF_BLUETOOTH if says == 0 => 0,
                // It says that something follows, and it does not.
                kind::BLUETOOTH => 0,
                _ => return None,
            };
            if size > MOST || size % 4 != 0 {
                return None;
            }
            at += HEADER;
            let own = data.get(at..at + size)?;
            if size > 0 && !is_right(own) {
                return None;
            }
            at += size;
            blocks.push(Block { header, data: own });
            match kind {
                kind::END_OF_BLUETOOTH => wifi = wifi.or(Some(at)),
                kind::LAST => break,
                _ => {}
            }
        }
        if at != data.len() || blocks.len() < 2 {
            return None;
        }
        // One that begins with data goes always whole, even if it has that mark further on.
        let begins_with_data = data.starts_with(&kind::DATA.to_le_bytes());
        let wifi = match begins_with_data {
            true => 0,
            false => wifi?,
        };
        Some(Self { data, blocks, wifi })
    }
}

/// The sums of each byte alone, to add them up faster.
fn sums() -> Vec<u32> {
    const RULE: u32 = 0x04C1_1DB7;
    let one = |byte: u32| {
        (0..8).fold(byte << 24, |sum, _| {
            let rest = if sum >> 31 != 0 { RULE } else { 0 };
            sum << 1 ^ rest
        })
    };
    (0..256).map(one).collect()
}

fn sum_of(sums: &[u32], data: &[u8]) -> u32 {
    data.iter().fold(0, |sum, &byte| {
        sum << 8 ^ sums[usize::from((sum >> 24) as u8 ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_right() {
        // The usual text with which each kind of sum is told apart: begins at zero and is not turned over.
        assert_eq!(sum_of(&sums(), b"123456789"), 0x89A1_897F);
    }
}
