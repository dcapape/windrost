//! What a fax sends: pages of one bit per point, as runs of white and black (T.4 and T.6). TIFF
//! files of scanned documents come like this.

use crate::{Failure, Result};
use alloc::vec::Vec;

/// The codes of the white runs from 0 to 63.
const WHITE: &str = "00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 \
    001000 000011 110100 110101 101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 \
    0101000 0101011 0010011 0100100 0011000 00000010 00000011 00011010 00011011 00010010 \
    00010011 00010100 00010101 00010110 00010111 00101000 00101001 00101010 00101011 00101100 \
    00101101 00000100 00000101 00001010 00001011 01010010 01010011 01010100 01010101 00100100 \
    00100101 01011000 01011001 01011010 01011011 01001010 01001011 00110010 00110011 00110100";
/// Those from 64 to 1728, in steps of 64.
const LONG_WHITE: &str = "11011 10010 010111 0110111 00110110 00110111 01100100 01100101 \
    01101000 01100111 011001100 011001101 011010010 011010011 011010100 011010101 011010110 \
    011010111 011011000 011011001 011011010 011011011 010011000 010011001 010011010 011000 \
    010011011";
const BLACK: &str = "0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 \
    0000111 00000100 00000111 000011000 0000010111 0000011000 0000001000 00001100111 00001101000 \
    00001101100 00000110111 00000101000 00000010111 00000011000 000011001010 000011001011 \
    000011001100 000011001101 000001101000 000001101001 000001101010 000001101011 000011010010 \
    000011010011 000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 \
    000011011010 000011011011 000001010100 000001010101 000001010110 000001010111 000001100100 \
    000001100101 000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 \
    000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 \
    000001100111";
const LONG_BLACK: &str = "0000001111 000011001000 000011001001 000001011011 000000110011 \
    000000110100 000000110101 0000001101100 0000001101101 0000001001010 0000001001011 \
    0000001001100 0000001001101 0000001110010 0000001110011 0000001110100 0000001110101 \
    0000001110110 0000001110111 0000001010010 0000001010011 0000001010100 0000001010101 \
    0000001011010 0000001011011 0000001100100 0000001100101";
/// Those from 1792 to 2560, the same for both.
const LONGEST: &str = "00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 \
    000000010101 000000010110 000000010111 000000011100 000000011101 000000011110 000000011111";
/// How a row is described based on the one above: skipping one of its runs, with two runs, or up to
/// three points to the left or to the right of where it changed.
const MODES: &str = "0001 001 0000010 000010 010 1 011 000011 0000011";
const PASS: usize = 0;
const HORIZONTAL: usize = 1;
/// That of the change in the same place; the others are around it.
const SAME: usize = 5;

/// The end of a row: at least eleven zeros and a one.
const END: (u16, u8) = (1, 12);

/// Each code, with its length in bits.
type Codes = Vec<(u16, u8)>;

fn codes(texts: &[&str]) -> Codes {
    let words = texts.iter().flat_map(|text| text.split_ascii_whitespace());
    let code = |word: &str| {
        let bits = word
            .bytes()
            .fold(0, |code, bit| code << 1 | (bit - b'0') as u16);
        (bits, word.len() as u8)
    };
    words.map(code).collect()
}

struct Tables {
    /// Of white and of black: first the 64 short ones and then the long ones.
    runs: [Codes; 2],
    modes: Codes,
}

impl Tables {
    fn new() -> Self {
        Self {
            runs: [
                codes(&[WHITE, LONG_WHITE, LONGEST]),
                codes(&[BLACK, LONG_BLACK, LONGEST]),
            ],
            modes: codes(&[MODES]),
        }
    }
}

const SHORT: usize = 64;

struct Reader<'a> {
    data: &'a [u8],
    /// In bits.
    at: usize,
}

impl Reader<'_> {
    /// The next bits, up to 16, without moving forward. After the end there are zeros.
    fn peek(&self, count: u8) -> u16 {
        let byte = |at: usize| self.data.get(at).copied().unwrap_or(0) as u32;
        let first = self.at / 8;
        let word = byte(first) << 16 | byte(first + 1) << 8 | byte(first + 2);
        (word >> (24 - self.at % 8 - count as usize)) as u16 & ((1u32 << count) - 1) as u16
    }

    fn code(&mut self, codes: &[(u16, u8)]) -> Option<usize> {
        let found = codes
            .iter()
            .position(|&(code, length)| self.peek(length) == code)?;
        self.at += codes[found].1 as usize;
        (self.at <= self.data.len() * 8).then_some(found)
    }

    fn run(&mut self, codes: &[(u16, u8)]) -> Option<usize> {
        let mut total = 0;
        loop {
            let part = self.code(codes)?;
            if part < SHORT {
                return Some(total + part);
            }
            total += (part - SHORT + 1) * SHORT;
        }
    }

    /// Goes to the next byte, if it is not at the beginning of one.
    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    /// Skips the ends of row, with the zeros before them. It says whether there was one.
    fn skip_end(&mut self) -> bool {
        let start = self.at;
        while self.at < self.data.len() * 8 && self.peek(1) == 0 {
            self.at += 1;
        }
        let is_end = self.at - start >= 11 && self.at < self.data.len() * 8;
        self.at = if is_end { self.at + 1 } else { start };
        is_end
    }
}

/// Where the color changes in a row, starting with white. A row with nothing has none.
type Changes = Vec<usize>;

/// The first change of the row above that is after `at` and goes from the color of `is_black` to
/// the other one, and the one after that.
fn above(changes: &[usize], at: Option<usize>, is_black: bool, width: usize) -> (usize, usize) {
    let is_after = |change: usize| at.is_none_or(|at| change > at);
    let mut index = is_black as usize;
    while changes.get(index).is_some_and(|&change| !is_after(change)) {
        index += 2;
    }
    let place = |index: usize| changes.get(index).copied().unwrap_or(width);
    (place(index), place(index + 1))
}

/// A row with its own runs.
fn read_runs(reader: &mut Reader, tables: &Tables, width: usize) -> Option<Changes> {
    let (mut changes, mut at, mut is_black) = (Vec::new(), 0, false);
    while at < width {
        at += reader.run(&tables.runs[is_black as usize])?;
        changes.push(at.min(width));
        is_black = !is_black;
    }
    Some(changes)
}

/// A row that says how it differs from the one above.
fn read_like(
    reader: &mut Reader,
    tables: &Tables,
    before: &[usize],
    width: usize,
) -> Option<Changes> {
    let (mut changes, mut at, mut is_black) = (Vec::new(), None, false);
    while at.unwrap_or(0) < width {
        let (first, second) = above(before, at, is_black, width);
        match reader.code(&tables.modes)? {
            PASS => at = Some(second),
            HORIZONTAL => {
                let one = reader.run(&tables.runs[is_black as usize])?;
                let other = reader.run(&tables.runs[!is_black as usize])?;
                let middle = (at.unwrap_or(0) + one).min(width);
                let end = (middle + other).min(width);
                changes.extend([middle, end]);
                at = Some(end);
            }
            mode => {
                let place = (first + mode).checked_sub(SAME)?.min(width);
                changes.push(place);
                at = Some(place);
                is_black = !is_black;
            }
        }
    }
    Some(changes)
}

/// `Compression` of TIFF.
pub const ROWS: u32 = 2;
pub const GROUP_3: u32 = 3;
pub const GROUP_4: u32 = 4;

/// Undoes the compression: rows of bits, with a one where it is black. If it comes broken, up to
/// where it could be read. `options` are the `T4Options`.
pub fn unpack(data: &[u8], kind: u32, options: u32, width: usize, rows: usize) -> Vec<u8> {
    const TWO_WAYS: u32 = 1;
    let tables = Tables::new();
    let mut reader = Reader { data, at: 0 };
    let stride = width.div_ceil(8);
    let mut result = Vec::with_capacity(stride * rows);
    let mut before: Changes = Vec::new();
    for _ in 0..rows {
        let row = match kind {
            GROUP_4 => read_like(&mut reader, &tables, &before, width),
            GROUP_3 => {
                reader.skip_end();
                // With two ways, a bit says which one each row uses.
                let mut is_whole = true;
                if options & TWO_WAYS != 0 {
                    is_whole = reader.peek(1) == 1;
                    reader.at += 1;
                }
                match is_whole {
                    true => read_runs(&mut reader, &tables, width),
                    false => read_like(&mut reader, &tables, &before, width),
                }
            }
            _ => {
                reader.align();
                read_runs(&mut reader, &tables, width)
            }
        };
        let Some(row) = row else {
            break;
        };
        let start = result.len();
        result.resize(start + stride, 0);
        for pair in row.chunks(2) {
            let end = pair.get(1).copied().unwrap_or(width);
            for x in pair[0]..end {
                result[start + x / 8] |= 0x80 >> (x % 8);
            }
        }
        before = row;
    }
    result
}

#[derive(Default)]
struct Writer {
    data: Vec<u8>,
    /// The bits that do not fill a byte yet.
    rest: u32,
    count: u8,
}

impl Writer {
    fn code(&mut self, (code, length): (u16, u8)) {
        self.rest = self.rest << length | code as u32;
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            self.data.push((self.rest >> self.count) as u8);
        }
    }

    fn run(&mut self, codes: &[(u16, u8)], mut length: usize) {
        /// The longest one that has a code.
        const MOST: usize = 2560;
        while length >= SHORT {
            let part = length.min(MOST) / SHORT;
            self.code(codes[SHORT + part - 1]);
            length -= part * SHORT;
        }
        self.code(codes[length]);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.code((0, 8 - self.count));
        }
        self.data
    }
}

fn changes(row: &[u8], width: usize) -> Changes {
    let mut changes = Vec::new();
    for x in 0..width {
        let is_black = row[x / 8] & 0x80 >> (x % 8) != 0;
        if is_black != (changes.len() % 2 != 0) {
            changes.push(x);
        }
    }
    changes
}

/// Compresses rows of bits, with a one where it is black.
pub fn pack(rows: &[u8], kind: u32, width: usize) -> Result<Vec<u8>> {
    if width == 0 {
        return Err(Failure::InvalidParameter);
    }
    let tables = Tables::new();
    let mut writer = Writer::default();
    let mut before: Changes = Vec::new();
    for row in rows.chunks_exact(width.div_ceil(8)) {
        let own = changes(row, width);
        let place = |at: usize| own.get(at).copied().unwrap_or(width);
        if kind == GROUP_3 {
            writer.code(END);
            let mut at = 0;
            for index in 0..=own.len() {
                writer.run(&tables.runs[index % 2], place(index) - at);
                at = place(index);
            }
            continue;
        }
        let (mut at, mut is_black, mut index) = (None, false, 0);
        while at.unwrap_or(0) < width {
            let (first, second) = above(&before, at, is_black, width);
            // The next change of this row that is not behind.
            index = index / 2 * 2 + is_black as usize;
            while index < own.len() && at.is_some_and(|at| place(index) <= at) {
                index += 2;
            }
            let own = place(index);
            if second < own {
                writer.code(tables.modes[PASS]);
                at = Some(second);
            } else if own.abs_diff(first) <= 3 {
                writer.code(tables.modes[SAME + own - first]);
                at = Some(own);
                is_black = !is_black;
            } else {
                let end = place(index + 1);
                writer.code(tables.modes[HORIZONTAL]);
                writer.run(&tables.runs[is_black as usize], own - at.unwrap_or(0));
                writer.run(&tables.runs[!is_black as usize], end - own);
                at = Some(end);
            }
        }
        before = own;
    }
    if kind == GROUP_4 {
        writer.code(END);
        writer.code(END);
    }
    Ok(writer.finish())
}
