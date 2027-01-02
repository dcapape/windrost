//! The pointers to blocks: where each one is, up to three times, how it is kept and its checksum.

use crate::bytes::u64_at;
use alloc::vec::Vec;

pub const POINTER: usize = 128;

/// One of the places where a block is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Place {
    pub device: u64,
    /// In bytes, from where the labels end.
    pub at: u64,
    /// It is in pieces, and there is only where they are.
    pub is_gang: bool,
}

#[derive(Clone)]
pub struct Pointer {
    raw: [u8; POINTER],
}

impl Pointer {
    pub fn read(raw: &[u8; POINTER]) -> Self {
        Self { raw: *raw }
    }

    fn word(&self, at: usize) -> u64 {
        u64_at(&self.raw, at * 8)
    }

    fn bits(&self, at: u32, count: u32) -> u64 {
        self.word(6) >> at & ((1 << count) - 1)
    }

    /// What it points to is in the pointer itself.
    pub fn is_embedded(&self) -> bool {
        self.bits(39, 1) == 1
    }

    pub fn is_hole(&self) -> bool {
        !self.is_embedded() && self.word(0) & 0xFF_FFFF == 0 && self.word(1) == 0
    }

    pub fn is_encrypted(&self) -> bool {
        self.bits(61, 1) == 1
    }

    /// The machine that wrote it has the highest byte first.
    pub fn is_swapped(&self) -> bool {
        self.bits(63, 1) == 0
    }

    pub fn compression(&self) -> u8 {
        self.bits(32, 7) as u8
    }

    pub fn sum_kind(&self) -> u8 {
        self.bits(40, 8) as u8
    }

    pub fn sum(&self) -> [u64; 4] {
        [12, 13, 14, 15].map(|at| self.word(at))
    }

    pub fn level(&self) -> u64 {
        self.bits(56, 5)
    }

    /// The change in which it was written where it is.
    pub fn birth(&self) -> u64 {
        match self.word(9) {
            0 => self.word(10),
            birth => birth,
        }
    }

    /// Once decompressed, and in the disk.
    pub fn sizes(&self) -> (usize, usize) {
        let (size, packed) = match self.is_embedded() {
            true => return (self.bits(0, 25) as usize + 1, self.bits(25, 7) as usize + 1),
            false => (self.bits(0, 16), self.bits(16, 16)),
        };
        ((size as usize + 1) * 512, (packed as usize + 1) * 512)
    }

    pub fn places(&self) -> impl Iterator<Item = Place> {
        let pairs = [0, 2, 4].map(|at| (self.word(at), self.word(at + 1)));
        let used = pairs.into_iter().filter(|(size, _)| size & 0xFF_FFFF != 0);
        used.map(|(size, place)| Place {
            device: size >> 32 & 0xFF_FFFF,
            at: (place & !(1 << 63)) << 9,
            is_gang: place >> 63 == 1,
        })
    }

    /// What it has inside: everything but the sizes and the birth. `None` if it is something else.
    pub fn embedded(&self) -> Option<Vec<u8>> {
        const DATA: u8 = 0;
        let words = (0..POINTER / 8).filter(|at| ![6, 10].contains(at));
        let mut data: Vec<u8> = words.flat_map(|at| self.word(at).to_le_bytes()).collect();
        let (_, packed) = self.sizes();
        if self.sum_kind() != DATA || packed > data.len() {
            return None;
        }
        data.truncate(packed);
        Some(data)
    }
}
