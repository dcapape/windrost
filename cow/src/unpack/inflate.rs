//! Deflate (RFC 1951), and the wrapping of zlib (RFC 1950). That of `firmware` takes each code bit by bit,
//! which is enough for a few files, but not for all those of a disk.

use super::Output;
use alloc::vec::Vec;

struct Bits<'a> {
    data: &'a [u8],
    held: u64,
    count: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 56
            && let Some((&byte, rest)) = self.data.split_first()
        {
            self.data = rest;
            self.held |= u64::from(byte) << self.count;
            self.count += 8;
        }
    }

    /// Up to 16 at once.
    fn take(&mut self, count: u32) -> Option<usize> {
        if self.count < count {
            self.fill();
        }
        let value = self.held & ((1 << count) - 1);
        self.skip(count)?;
        Some(value as usize)
    }

    fn skip(&mut self, count: u32) -> Option<()> {
        self.count = self.count.checked_sub(count)?;
        self.held >>= count;
        Some(())
    }
}

const LONGEST: usize = 15;

/// A Huffman code: for each group of bits, the symbol and how many of them are of it.
struct Code {
    bits: u32,
    table: Vec<(u16, u8)>,
}

impl Code {
    fn new(lengths: &[u8]) -> Option<Self> {
        let longest = lengths.iter().copied().max()?.max(1);
        let size = 1_usize << longest;
        let mut table = alloc::vec![(0, 0); size];
        let mut code = 0;
        for length in 1..=longest {
            let symbols = lengths.iter().enumerate();
            for (symbol, _) in symbols.filter(|&(_, &one)| one == length) {
                // More codes than those that fit.
                if code >= 1 << length {
                    return None;
                }
                let start = (code as u32).reverse_bits() >> (32 - u32::from(length));
                let places = (start as usize..size).step_by(1 << length);
                places.for_each(|at| table[at] = (symbol as u16, length));
                code += 1;
            }
            code <<= 1;
        }
        Some(Self {
            bits: longest.into(),
            table,
        })
    }

    fn next(&self, bits: &mut Bits) -> Option<usize> {
        if bits.count < LONGEST as u32 {
            bits.fill();
        }
        let (symbol, length) = self.table[bits.held as usize & ((1 << self.bits) - 1)];
        if length == 0 {
            return None;
        }
        bits.skip(length.into())?;
        Some(symbol.into())
    }
}

/// Without looking at the checksum: those of the volume have already been.
pub fn zlib(data: &[u8], most: usize) -> Option<Vec<u8>> {
    const DICTIONARY: u8 = 0x20;
    let (&[method, flags], rest) = data.split_first_chunk()?;
    let is_right = method & 15 == 8 && flags & DICTIONARY == 0;
    let is_right = is_right && u16::from_be_bytes([method, flags]).is_multiple_of(31);
    is_right.then(|| inflate(rest, most))?
}

pub fn inflate(data: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut bits = Bits {
        data,
        held: 0,
        count: 0,
    };
    let mut out = Output::new(most)?;
    let mut is_last = false;
    while !is_last && !out.is_full() {
        is_last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                bits.skip(bits.count % 8)?;
                let [count, check] = [bits.take(16)?, bits.take(16)?];
                if count != !check & 0xFFFF {
                    return None;
                }
                // What had already been taken goes first.
                let held = count.min(bits.count as usize / 8);
                for _ in 0..held {
                    out.push(bits.take(8)? as u8);
                }
                let (bytes, rest) = bits.data.split_at_checked(count - held)?;
                out.extend(bytes);
                bits.data = rest;
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                let codes = (Code::new(&lengths)?, Code::new(&[5; 30])?);
                block(&mut bits, &codes, &mut out)?;
            }
            2 => {
                let codes = read_codes(&mut bits)?;
                block(&mut bits, &codes, &mut out)?;
            }
            _ => return None,
        }
    }
    Some(out.data)
}

/// The two codes that a block brings: that of the bytes and lengths, and that of the distances.
fn read_codes(bits: &mut Bits) -> Option<(Code, Code)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let literals = bits.take(5)? + 257;
    let distances = bits.take(5)? + 1;
    let count = bits.take(4)? + 4;
    let mut lengths = [0; 19];
    for &at in &ORDER[..count] {
        lengths[at] = bits.take(3)? as u8;
    }
    let code = Code::new(&lengths)?;
    let mut lengths = [0; 288 + 32];
    let all = lengths.get_mut(..literals + distances)?;
    let mut at = 0;
    while at < all.len() {
        let (value, times) = match code.next(bits)? {
            16 => (*all.get(at.checked_sub(1)?)?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            length => (length as u8, 1),
        };
        all.get_mut(at..at + times)?.fill(value);
        at += times;
    }
    let (literals, distances) = all.split_at(literals);
    Some((Code::new(literals)?, Code::new(distances)?))
}

fn block(bits: &mut Bits, (literals, distances): &(Code, Code), out: &mut Output) -> Option<()> {
    const END: usize = 256;
    while !out.is_full() {
        let count = match literals.next(bits)? {
            END => break,
            byte @ 0..END => {
                out.push(byte as u8);
                continue;
            }
            // Eight of one, and from there on, four for each extra bit.
            symbol @ 257..=264 => symbol - 254,
            symbol @ 265..=284 => {
                let extra = (symbol - 261) / 4;
                3 + ((4 + (symbol - 261) % 4) << extra) + bits.take(extra as u32)?
            }
            285 => 258,
            _ => return None,
        };
        let distance = match distances.next(bits)? {
            symbol @ 0..=3 => 1 + symbol,
            symbol @ 4..=29 => {
                let extra = symbol / 2 - 1;
                1 + ((2 + symbol % 2) << extra) + bits.take(extra as u32)?
            }
            _ => return None,
        };
        out.repeat(distance, count)?;
    }
    Some(())
}
