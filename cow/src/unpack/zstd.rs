//! Zstandard (RFC 8878), without dictionaries.

use super::Output;
use crate::bytes::u16_at;
use alloc::vec::Vec;

pub fn zstd(data: &[u8], most: usize) -> Option<Vec<u8>> {
    zstd_without_magic(data.strip_prefix(&0xFD2F_B528_u32.to_le_bytes())?, most)
}

/// ZFS leaves out the first number, which is always the same.
pub fn zstd_without_magic(data: &[u8], most: usize) -> Option<Vec<u8>> {
    const RAW: u32 = 0;
    const RUN: u32 = 1;
    const COMPRESSED: u32 = 2;
    const LARGEST: usize = 128 << 10;
    let &flags = data.first()?;
    let is_single = flags & 0x20 != 0;
    if flags & 0x0B != 0 {
        // It needs a dictionary, or something that did not exist.
        return None;
    }
    let size = match flags >> 6 {
        0 => usize::from(is_single),
        bits => 1 << bits,
    };
    let mut data = data.get(1 + usize::from(!is_single) + size..)?;
    let mut out = Output::new(most)?;
    let mut decoder = Decoder::default();
    loop {
        let (&[a, b, c], rest) = data.split_first_chunk()?;
        let header = u32::from_le_bytes([a, b, c, 0]);
        let (kind, size) = (header >> 1 & 3, (header >> 3) as usize);
        let taken = if kind == RUN { 1 } else { size };
        let (block, rest) = rest.split_at_checked(taken)?;
        data = rest;
        match kind {
            RAW => out.extend(block),
            RUN => out.fill(block[0], size),
            COMPRESSED if size <= LARGEST => decoder.block(block, &mut out)?,
            _ => return None,
        }
        if header & 1 != 0 || out.is_full() {
            return Some(out.data);
        }
    }
}

/// Bits that are read from the end to the beginning.
struct Back<'a> {
    data: &'a [u8],
    /// How many are left. Less than zero if more have been taken, which are zeros.
    left: isize,
}

impl<'a> Back<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        // The highest one that is set only marks the end.
        let last = data.last()?.checked_ilog2()?;
        Some(Self {
            data,
            left: (data.len() as isize - 1) * 8 + last as isize,
        })
    }

    /// Those from a place on, up to 32.
    fn at(&self, place: isize, count: u32) -> usize {
        if place < 0 {
            let missing = place.unsigned_abs();
            return match (count as usize).checked_sub(missing) {
                Some(rest @ 1..) => self.at(0, rest as u32) << missing,
                _ => 0,
            };
        }
        let at = place as usize / 8;
        let word = match self.data.get(at..).and_then(<[u8]>::first_chunk) {
            Some(word) => u64::from_le_bytes(*word),
            None => {
                let rest = self.data.get(at..).unwrap_or_default();
                let bytes = rest.iter().take(8).rev();
                bytes.fold(0, |word, &byte| word << 8 | u64::from(byte))
            }
        };
        (word >> (place % 8) & ((1 << count) - 1)) as usize
    }

    fn peek(&self, count: u32) -> usize {
        self.at(self.left - count as isize, count)
    }

    fn take(&mut self, count: u32) -> usize {
        self.left -= count as isize;
        self.at(self.left, count)
    }
}

/// Bits that are read from the beginning.
struct Forward<'a> {
    data: &'a [u8],
    at: usize,
}

impl Forward<'_> {
    fn take(&mut self, count: usize) -> usize {
        let word = u32_at_end(self.data, self.at / 8);
        let value = word >> (self.at % 8) & ((1 << count) - 1);
        self.at += count;
        value as usize
    }
}

/// The same as `u32_at`, also if only a part of it is left.
fn u32_at_end(data: &[u8], at: usize) -> u32 {
    let rest = data.get(at..).unwrap_or_default();
    let bytes = rest.iter().take(4).rev();
    bytes.fold(0, |word, &byte| word << 8 | u32::from(byte))
}

#[derive(Clone, Copy, Default)]
struct State {
    symbol: u8,
    bits: u8,
    base: u16,
}

/// A table of finite state entropy.
#[derive(Clone, Default)]
struct States {
    log: u32,
    table: Vec<State>,
}

impl States {
    /// From how many of the states each symbol has. -1 is for those that have less than one.
    fn new(log: u32, counts: &[i16]) -> Option<Self> {
        let size = 1_usize << log;
        let total: i32 = counts.iter().map(|&count| i32::from(count).abs()).sum();
        if total != size as i32 {
            return None;
        }
        let mut table = alloc::vec![State::default(); size];
        let mut next = [0_u16; 256];
        let mut high = size;
        for (symbol, _) in counts.iter().enumerate().filter(|&(_, &count)| count < 0) {
            high -= 1;
            table[high].symbol = symbol as u8;
            next[symbol] = 1;
        }
        let step = (size >> 1) + (size >> 3) + 3;
        let mut at = 0;
        for (symbol, &count) in counts.iter().enumerate().filter(|&(_, &count)| count > 0) {
            next[symbol] = count as u16;
            for _ in 0..count {
                table[at].symbol = symbol as u8;
                loop {
                    at = (at + step) & (size - 1);
                    if at < high || high == 0 {
                        break;
                    }
                }
            }
        }
        for state in &mut table {
            let next = &mut next[usize::from(state.symbol)];
            let bits = log - next.checked_ilog2()?;
            state.bits = bits as u8;
            state.base = ((u32::from(*next) << bits) - size as u32) as u16;
            *next += 1;
        }
        Some(Self { log, table })
    }

    /// Always the same symbol.
    fn single(symbol: u8) -> Self {
        Self {
            log: 0,
            table: alloc::vec![State {
                symbol,
                ..State::default()
            }],
        }
    }

    /// Returns how many bytes it takes too.
    fn read(data: &[u8], most_log: u32, most_symbols: usize) -> Option<(Self, usize)> {
        let mut bits = Forward { data, at: 0 };
        let log = bits.take(4) as u32 + 5;
        if log > most_log {
            return None;
        }
        let mut left = 1_i32 << log;
        let mut counts = Vec::new();
        while left > 0 {
            let width = (left + 1).ilog2() as usize + 1;
            let mut value = bits.take(width) as i32;
            let low = (1 << (width - 1)) - 1;
            let threshold = (1 << width) - 1 - (left + 1);
            if value & low < threshold {
                bits.at -= 1;
                value &= low;
            } else if value > low {
                value -= threshold;
            }
            let count = value - 1;
            left -= count.abs();
            counts.push(count as i16);
            if count == 0 {
                loop {
                    let more = bits.take(2);
                    counts.resize(counts.len() + more, 0);
                    if more != 3 || counts.len() > most_symbols {
                        break;
                    }
                }
            }
            if counts.len() > most_symbols {
                return None;
            }
        }
        let taken = bits.at.div_ceil(8);
        (left == 0 && taken <= data.len()).then(|| Some((Self::new(log, &counts)?, taken)))?
    }

    fn start(&self, bits: &mut Back) -> usize {
        bits.take(self.log)
    }

    fn symbol(&self, state: usize) -> u8 {
        self.table[state].symbol
    }

    fn next(&self, state: usize, bits: &mut Back) -> usize {
        let state = self.table[state];
        usize::from(state.base) + bits.take(state.bits.into())
    }
}

/// The Huffman code of the literals.
#[derive(Default)]
struct Code {
    bits: u32,
    table: Vec<(u8, u8)>,
}

impl Code {
    /// Returns how many bytes it takes too.
    fn read(data: &[u8]) -> Option<(Self, usize)> {
        const DIRECT: usize = 128;
        let (&first, rest) = data.split_first()?;
        let first = usize::from(first);
        let (mut weights, taken) = if first >= DIRECT {
            let count = first - DIRECT + 1;
            let bytes = rest.get(..count.div_ceil(2))?;
            let pairs = bytes.iter().flat_map(|byte| [byte >> 4, byte & 15]);
            (pairs.take(count).collect::<Vec<u8>>(), bytes.len())
        } else {
            (Self::weights(rest.get(..first)?)?, first)
        };
        // The last one is what is missing for a power of two.
        const LONGEST: u32 = 11;
        if weights.iter().any(|&weight| u32::from(weight) > LONGEST) {
            return None;
        }
        let parts = weights.iter().filter(|&&weight| weight > 0);
        let total: u32 = parts.map(|&weight| 1 << (weight - 1)).sum();
        let bits = total.checked_ilog2()? + 1;
        let missing = (1 << bits) - total;
        if bits > LONGEST || !missing.is_power_of_two() || weights.len() > 255 {
            return None;
        }
        weights.push(missing.ilog2() as u8 + 1);
        let mut table = Vec::with_capacity(1 << bits);
        for weight in 1..=bits {
            let symbols = weights.iter().enumerate();
            for (symbol, _) in symbols.filter(|&(_, &one)| u32::from(one) == weight) {
                let entry = (symbol as u8, (bits + 1 - weight) as u8);
                table.resize(table.len() + (1 << (weight - 1)), entry);
            }
        }
        (table.len() == 1 << bits).then_some((Self { bits, table }, 1 + taken))
    }

    fn weights(data: &[u8]) -> Option<Vec<u8>> {
        let (states, taken) = States::read(data, 6, 256)?;
        let mut bits = Back::new(data.get(taken..)?)?;
        let mut both = [states.start(&mut bits), states.start(&mut bits)];
        let mut weights = Vec::new();
        if bits.left < 0 {
            return None;
        }
        // One and the other take turns, and the bits run out at the end.
        for turn in (0..2).cycle() {
            weights.push(states.symbol(both[turn]));
            both[turn] = states.next(both[turn], &mut bits);
            if bits.left < 0 {
                weights.push(states.symbol(both[1 - turn]));
                break;
            }
            if weights.len() > 255 {
                return None;
            }
        }
        Some(weights)
    }

    fn decode(&self, data: &[u8], count: usize, out: &mut Vec<u8>) -> Option<()> {
        let mut bits = Back::new(data)?;
        for _ in 0..count {
            let (symbol, length) = self.table[bits.peek(self.bits)];
            bits.left -= isize::from(length);
            out.push(symbol);
        }
        (bits.left == 0).then_some(())
    }
}

/// What goes on from one block to the next.
struct Decoder {
    code: Option<Code>,
    /// Those of the lengths without repetitions, of the distances and of the repetitions.
    states: [Option<States>; 3],
    distances: [usize; 3],
}

impl Default for Decoder {
    fn default() -> Self {
        Self {
            code: None,
            states: [None, None, None],
            distances: [1, 4, 8],
        }
    }
}

const LITERAL_COUNTS: [i16; 36] = [
    4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1,
    -1, -1, -1, -1,
];
const DISTANCE_COUNTS: [i16; 29] = [
    1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1,
];
const REPEAT_COUNTS: [i16; 53] = [
    1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1,
];
/// How many bits follow each code, from the first one that has any. Each code starts where the one before
/// ends.
const LITERAL_BITS: [u32; 20] = [
    1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
];
const REPEAT_BITS: [u32; 21] = [
    1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
];

/// Where each code starts, and how many bits follow it.
const fn lengths<const N: usize>(first: usize, bits: &[u32; N]) -> [(usize, u32); N] {
    let mut all = [(0, 0); N];
    let (mut at, mut start) = (0, first);
    while at < N {
        all[at] = (start, bits[at]);
        start += 1 << bits[at];
        at += 1;
    }
    all
}

const LITERALS: [(usize, u32); 20] = lengths(16, &LITERAL_BITS);
const REPEATS: [(usize, u32); 21] = lengths(35, &REPEAT_BITS);

fn length(code: u8, direct: usize, table: &[(usize, u32)], bits: &mut Back) -> Option<usize> {
    match usize::from(code).checked_sub(direct) {
        None => Some(code.into()),
        Some(at) => {
            let &(start, extra) = table.get(at)?;
            Some(start + bits.take(extra))
        }
    }
}

impl Decoder {
    fn block(&mut self, data: &[u8], out: &mut Output) -> Option<()> {
        let (literals, data) = self.literals(data)?;
        let (&first, rest) = data.split_first()?;
        let (count, rest) = match first {
            0 => {
                out.extend(&literals);
                return Some(());
            }
            1..128 => (usize::from(first), rest),
            128..255 => {
                let (&second, rest) = rest.split_first()?;
                (usize::from(first - 128) << 8 | usize::from(second), rest)
            }
            255 => {
                let count = rest.first_chunk().map(|&pair| u16::from_le_bytes(pair))?;
                (usize::from(count) + 0x7F00, &rest[2..])
            }
        };
        let (&modes, mut rest) = rest.split_first()?;
        let kinds: [(&[i16], u32, u32); 3] = [
            (&LITERAL_COUNTS, 6, 9),
            (&DISTANCE_COUNTS, 5, 8),
            (&REPEAT_COUNTS, 6, 9),
        ];
        for (at, (counts, log, most)) in kinds.into_iter().enumerate() {
            let (states, taken) = match modes >> (6 - at * 2) & 3 {
                0 => (States::new(log, counts)?, 0),
                1 => (States::single(*rest.first()?), 1),
                2 => States::read(rest, most, counts.len().max(32))?,
                _ => continue,
            };
            self.states[at] = Some(states);
            rest = &rest[taken..];
        }
        let [Some(short), Some(far), Some(long)] = &self.states else {
            return None;
        };
        let mut bits = Back::new(rest)?;
        let mut state = [short, far, long].map(|states| states.start(&mut bits));
        let mut literals = literals.as_slice();
        for left in (0..count).rev() {
            let code = far.symbol(state[1]);
            if code > 31 {
                return None;
            }
            let value = (1_usize << code) + bits.take(code.into());
            let repeated = length(long.symbol(state[2]), 32, &REPEATS, &mut bits)?;
            let is_direct = long.symbol(state[2]) < 32;
            let repeated = repeated + if is_direct { 3 } else { 0 };
            let plain = length(short.symbol(state[0]), 16, &LITERALS, &mut bits)?;
            if left > 0 {
                state[0] = short.next(state[0], &mut bits);
                state[2] = long.next(state[2], &mut bits);
                state[1] = far.next(state[1], &mut bits);
            }
            if bits.left < 0 {
                return None;
            }
            let (bytes, rest) = literals.split_at_checked(plain)?;
            literals = rest;
            out.extend(bytes);
            let distance = next_distance(&mut self.distances, value, plain == 0)?;
            if out.is_full() {
                return Some(());
            }
            out.repeat(distance, repeated)?;
        }
        out.extend(literals);
        (bits.left == 0).then_some(())
    }

    /// What is not repeated, and the rest of the block.
    fn literals<'a>(&mut self, data: &'a [u8]) -> Option<(Vec<u8>, &'a [u8])> {
        const LARGEST: usize = 128 << 10;
        const RAW: u8 = 0;
        const RUN: u8 = 1;
        const SAME_CODE: u8 = 3;
        let &first = data.first()?;
        let (kind, form) = (first & 3, first >> 2 & 3);
        let word = u32_at_end(data, 0) as usize;
        if kind == RAW || kind == RUN {
            let (head, size) = match form {
                0 | 2 => (1, usize::from(first >> 3)),
                1 => (2, word >> 4 & 0xFFF),
                _ => (3, word >> 4 & 0xF_FFFF),
            };
            let rest = data.get(head..)?;
            if size > LARGEST {
                return None;
            }
            if kind == RUN {
                let (&byte, rest) = rest.split_first()?;
                return Some((alloc::vec![byte; size], rest));
            }
            let (bytes, rest) = rest.split_at_checked(size)?;
            return Some((bytes.to_vec(), rest));
        }
        let word = word as u64 | u64::from(*data.get(4).unwrap_or(&0)) << 32;
        let (head, width) = match form {
            0 | 1 => (3, 10),
            2 => (4, 14),
            _ => (5, 18),
        };
        let part = |at: u32| (word >> at) as usize & ((1 << width) - 1);
        let (size, packed) = (part(4), part(4 + width));
        let (mut packed, rest) = data.get(head..)?.split_at_checked(packed)?;
        if size > LARGEST {
            return None;
        }
        if kind != SAME_CODE {
            let (code, taken) = Code::read(packed)?;
            self.code = Some(code);
            packed = &packed[taken..];
        }
        let code = self.code.as_ref()?;
        let mut literals = Vec::with_capacity(size);
        if form == 0 {
            code.decode(packed, size, &mut literals)?;
            return Some((literals, rest));
        }
        let (sizes, mut streams) = packed.split_at_checked(6)?;
        let each = size.div_ceil(4);
        for at in 0..3 {
            let (stream, more) = streams.split_at_checked(u16_at(sizes, at * 2).into())?;
            code.decode(stream, each, &mut literals)?;
            streams = more;
        }
        code.decode(streams, size.checked_sub(each * 3)?, &mut literals)?;
        Some((literals, rest))
    }
}

/// The distance of a repetition: the first three values are those of the last ones.
fn next_distance(last: &mut [usize; 3], value: usize, is_moved: bool) -> Option<usize> {
    let [first, second, third] = *last;
    let distance = match value {
        4.. => value - 3,
        _ => match value - 1 + usize::from(is_moved) {
            0 => return Some(first),
            1 => {
                *last = [second, first, third];
                return Some(second);
            }
            2 => third,
            _ => first.checked_sub(1)?,
        },
    };
    *last = [distance, first, second];
    Some(distance)
}
