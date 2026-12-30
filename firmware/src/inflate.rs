//! Decompresses deflate (RFC 1951).

use alloc::vec::Vec;

struct Bits<'a> {
    data: &'a [u8],
    held: u32,
    count: u32,
}

impl Bits<'_> {
    /// Up to 16 at once.
    fn take(&mut self, count: u32) -> Option<u32> {
        while self.count < count {
            let (&byte, rest) = self.data.split_first()?;
            self.data = rest;
            self.held |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let value = self.held & ((1 << count) - 1);
        self.held >>= count;
        self.count -= count;
        Some(value)
    }

    /// Without what is left of the current byte.
    fn align(&mut self) {
        self.held = 0;
        self.count = 0;
    }
}

const LONGEST: usize = 15;

/// A Huffman code: how many symbols there are of each length, and the symbols in order.
struct Code {
    counts: [u16; LONGEST + 1],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0; LONGEST + 1];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        counts[0] = 0;
        // More codes than those that fit.
        let mut left = 1i32;
        for &count in &counts[1..] {
            left = left * 2 - i32::from(count);
            if left < 0 {
                return None;
            }
        }
        let of = |length| {
            let symbols = lengths.iter().enumerate();
            symbols.filter_map(move |(symbol, &one)| (one == length).then_some(symbol as u16))
        };
        let symbols = (1..=LONGEST as u8).flat_map(of).collect();
        Some(Self { counts, symbols })
    }

    fn next(&self, bits: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut start) = (0, 0, 0);
        for &count in &self.counts[1..] {
            let count = u32::from(count);
            code |= bits.take(1)?;
            if code < first + count {
                let symbol = self.symbols.get((start + code - first) as usize);
                return symbol.map(|&symbol| symbol.into());
            }
            start += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// `size` is exactly what has to come out.
pub fn inflate(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut bits = Bits {
        data,
        held: 0,
        count: 0,
    };
    let mut out = Vec::new();
    out.try_reserve_exact(size).ok()?;
    loop {
        let is_last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                bits.align();
                let (&[a, b, c, d], rest) = bits.data.split_first_chunk()?;
                let count = u16::from_le_bytes([a, b]);
                if count != !u16::from_le_bytes([c, d]) {
                    return None;
                }
                let (stored, rest) = rest.split_at_checked(count.into())?;
                if out.len() + stored.len() > size {
                    return None;
                }
                out.extend(stored);
                bits.data = rest;
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                let codes = (Code::new(&lengths)?, Code::new(&[5; 30])?);
                block(&mut bits, &codes, &mut out, size)?;
            }
            2 => {
                let codes = read_codes(&mut bits)?;
                block(&mut bits, &codes, &mut out, size)?;
            }
            _ => return None,
        }
        if is_last {
            return (out.len() == size).then_some(out);
        }
    }
}

/// The two codes that a block brings: that of the bytes and lengths, and that of the distances.
fn read_codes(bits: &mut Bits) -> Option<(Code, Code)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let literals = bits.take(5)? as usize + 257;
    let distances = bits.take(5)? as usize + 1;
    let count = bits.take(4)? as usize + 4;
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
        let end = at + times as usize;
        all.get_mut(at..end)?.fill(value);
        at = end;
    }
    let (literals, distances) = all.split_at(literals);
    Some((Code::new(literals)?, Code::new(distances)?))
}

fn block(
    bits: &mut Bits,
    (literals, distances): &(Code, Code),
    out: &mut Vec<u8>,
    size: usize,
) -> Option<()> {
    const END: usize = 256;
    loop {
        let symbol = literals.next(bits)?;
        let count = match symbol {
            END => return Some(()),
            0..END => {
                if out.len() == size {
                    return None;
                }
                out.push(symbol as u8);
                continue;
            }
            // Eight of one, and from there on, four for each extra bit.
            257..=264 => symbol - 254,
            265..=284 => {
                let extra = (symbol - 261) / 4;
                let start = (4 + (symbol - 261) % 4) << extra;
                3 + start + bits.take(extra as u32)? as usize
            }
            285 => 258,
            _ => return None,
        };
        let distance = match distances.next(bits)? {
            symbol @ 0..=3 => 1 + symbol,
            symbol @ 4..=29 => {
                let extra = symbol / 2 - 1;
                let start = (2 + symbol % 2) << extra;
                1 + start + bits.take(extra as u32)? as usize
            }
            _ => return None,
        };
        let from = out.len().checked_sub(distance)?;
        if out.len() + count > size {
            return None;
        }
        // It may repeat what it is writing.
        for at in from..from + count {
            out.push(out[at]);
        }
    }
}
