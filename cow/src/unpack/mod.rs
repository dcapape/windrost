//! Decompressing what Btrfs and ZFS keep compressed. All of them take how much may come out at most, and
//! stop there: what is left over in the last block of a file means nothing. `None` if it is not right.

mod inflate;
mod lz4;
mod lzo;
mod zstd;

use alloc::vec::Vec;
pub use inflate::{inflate, zlib};
pub use lz4::lz4;
pub use lzo::lzo;
pub use zstd::{zstd, zstd_without_magic};

/// What comes out, which never grows over what was said.
struct Output {
    data: Vec<u8>,
    most: usize,
}

impl Output {
    fn new(most: usize) -> Option<Self> {
        let mut data = Vec::new();
        data.try_reserve_exact(most).ok()?;
        Some(Self { data, most })
    }

    fn is_full(&self) -> bool {
        self.data.len() == self.most
    }

    fn room(&self) -> usize {
        self.most - self.data.len()
    }

    fn push(&mut self, byte: u8) {
        if !self.is_full() {
            self.data.push(byte);
        }
    }

    fn extend(&mut self, bytes: &[u8]) {
        let count = bytes.len().min(self.room());
        self.data.extend_from_slice(&bytes[..count]);
    }

    fn fill(&mut self, byte: u8, count: usize) {
        let count = count.min(self.room());
        self.data.resize(self.data.len() + count, byte);
    }

    /// Repeats what came out `distance` bytes ago, which may be what it is writing.
    fn repeat(&mut self, distance: usize, count: usize) -> Option<()> {
        let count = count.min(self.room());
        let from = self.data.len().checked_sub(distance)?;
        match distance {
            0 => return None,
            1 => self.fill(self.data[from], count),
            _ if distance >= count => self.data.extend_from_within(from..from + count),
            _ => (from..from + count).for_each(|at| self.data.push(self.data[at])),
        }
        Some(())
    }
}

/// That of ZFS from the beginning: after each byte of marks, eight things, and those marked are
/// repetitions of up to 66 bytes.
pub fn lzjb(mut data: &[u8], most: usize) -> Option<Vec<u8>> {
    const LENGTH_BITS: u32 = 6;
    const SHORTEST: usize = 3;
    let mut out = Output::new(most)?;
    while !out.is_full() {
        let (&marks, rest) = data.split_first()?;
        data = rest;
        for bit in 0..8 {
            if out.is_full() {
                break;
            }
            if marks >> bit & 1 == 0 {
                let (&byte, rest) = data.split_first()?;
                out.push(byte);
                data = rest;
                continue;
            }
            let (&[high, low], rest) = data.split_first_chunk()?;
            data = rest;
            let count = usize::from(high >> (8 - LENGTH_BITS)) + SHORTEST;
            let distance = usize::from(u16::from_be_bytes([high, low]) & 0x3FF);
            out.repeat(distance, count)?;
        }
    }
    Some(out.data)
}

/// That of ZFS which only takes away the zeros.
pub fn zle(mut data: &[u8], most: usize) -> Option<Vec<u8>> {
    const LEVEL: usize = 64;
    let mut out = Output::new(most)?;
    while !out.is_full()
        && let Some((&byte, rest)) = data.split_first()
    {
        data = rest;
        let count = usize::from(byte) + 1;
        if count <= LEVEL {
            let (bytes, rest) = data.split_at_checked(count)?;
            out.extend(bytes);
            data = rest;
        } else {
            out.fill(0, count - LEVEL);
        }
    }
    Some(out.data)
}
