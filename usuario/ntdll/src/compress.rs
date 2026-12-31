//! `RtlCompressBuffer` and `RtlDecompressBuffer`, with the three formats of Windows: LZNT1, which is
//! that of the compressed files of NTFS, XPRESS and XPRESS with Huffman codes. They are described in
//! [MS-XCA].

use alloc::vec;
use alloc::vec::Vec;
use comun::nt::Status;

const BAD_BUFFER: Status = Status(0xC000_0242);
const UNSUPPORTED: Status = Status(0xC000_025F);
const ALL_ZEROS: Status = Status(0x0000_0117);

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Lznt1,
    Xpress,
    Huffman,
}

/// The low byte is the format, and the high one, how much effort to make.
fn format_of(asked: u16) -> Result<Format, Status> {
    match asked as u8 {
        0 | 1 => Err(Status::INVALID_PARAMETER),
        2 => Ok(Format::Lznt1),
        3 => Ok(Format::Xpress),
        4 => Ok(Format::Huffman),
        _ => Err(UNSUPPORTED),
    }
}

/// With the effort, that can be the standard or the maximum.
fn format_and_engine(asked: u16) -> Result<Format, Status> {
    const MAXIMUM: u16 = 1;
    let format = format_of(asked)?;
    match asked >> 8 {
        0 | MAXIMUM => Ok(format),
        _ => Err(Status::NOT_SUPPORTED),
    }
}

// --- Finding what is repeated ---

const SHORTEST: usize = 3;

/// The last places where each three bytes were.
struct Finder<'a> {
    data: &'a [u8],
    /// The last place, plus one, of each hash.
    last: Vec<u32>,
    /// For each place, the previous one with the same hash.
    before: Vec<u32>,
}

impl<'a> Finder<'a> {
    const BITS: u32 = 13;
    /// How many places are looked at.
    const TRIES: usize = 32;

    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            last: vec![0; 1 << Self::BITS],
            before: vec![0; data.len()],
        }
    }

    fn hash(&self, at: usize) -> Option<usize> {
        let &[a, b, c] = self.data.get(at..at + SHORTEST)?.first_chunk()?;
        let value = u32::from_le_bytes([a, b, c, 0]);
        Some((value.wrapping_mul(0x9E37_79B1) >> (32 - Self::BITS)) as usize)
    }

    fn add(&mut self, at: usize) {
        if let Some(hash) = self.hash(at) {
            self.before[at] = core::mem::replace(&mut self.last[hash], at as u32 + 1);
        }
    }

    /// How far back and how long the longest repetition is, within those limits.
    fn find(&self, at: usize, farthest: usize, longest: usize) -> Option<(usize, usize)> {
        let mut place = self.last[self.hash(at)?] as usize;
        let longest = longest.min(self.data.len() - at);
        let mut best = (0, SHORTEST - 1);
        for _ in 0..Self::TRIES {
            let Some(start) = place.checked_sub(1).filter(|start| at - start <= farthest) else {
                break;
            };
            let pairs = self.data[start..].iter().zip(&self.data[at..]);
            let length = pairs.take(longest).take_while(|(a, b)| a == b).count();
            if length > best.1 {
                best = (at - start, length);
            }
            place = self.before[start] as usize;
        }
        (best.1 >= SHORTEST).then_some(best)
    }
}

enum Token {
    Byte(u8),
    /// How far back and how long.
    Copy(usize, usize),
}

/// Goes through a piece of the data. `limits` says, for each place, how far and how long it can be.
fn tokens(
    finder: &mut Finder,
    piece: core::ops::Range<usize>,
    limits: impl Fn(usize) -> (usize, usize),
    mut take: impl FnMut(Token),
) {
    let mut at = piece.start;
    while at < piece.end {
        let (farthest, longest) = limits(at);
        let length = match finder.find(at, farthest, longest.min(piece.end - at)) {
            Some((distance, length)) => {
                take(Token::Copy(distance, length));
                length
            }
            None => {
                take(Token::Byte(finder.data[at]));
                1
            }
        };
        (at..at + length).for_each(|at| finder.add(at));
        at += length;
    }
}

// --- What is common to those that decompress ---

struct Input<'a> {
    data: &'a [u8],
    at: usize,
}

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], Status> {
        let found = self.data.get(self.at..).and_then(|rest| rest.first_chunk());
        self.at += N;
        found.copied().ok_or(BAD_BUFFER)
    }

    fn byte(&mut self) -> Result<u8, Status> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn word(&mut self) -> Result<u16, Status> {
        self.take().map(u16::from_le_bytes)
    }

    fn double(&mut self) -> Result<u32, Status> {
        self.take().map(u32::from_le_bytes)
    }

    fn is_over(&self) -> bool {
        self.at >= self.data.len()
    }
}

struct Output<'a> {
    data: &'a mut [u8],
    at: usize,
}

impl Output<'_> {
    fn is_full(&self) -> bool {
        self.at == self.data.len()
    }

    /// If it is full, the rest is left out.
    fn push(&mut self, byte: u8) {
        if let Some(place) = self.data.get_mut(self.at) {
            *place = byte;
            self.at += 1;
        }
    }

    /// `start` is where what can be repeated begins.
    fn repeat(&mut self, distance: usize, length: usize, start: usize) -> Result<(), Status> {
        if distance > self.at - start {
            return Err(BAD_BUFFER);
        }
        for _ in 0..length.min(self.data.len() - self.at) {
            self.push(self.data[self.at - distance]);
        }
        Ok(())
    }
}

// --- LZNT1 ---

/// Each piece is compressed on its own.
const CHUNK: usize = 4096;
const SIGNATURE: u16 = 0x3000;
const IS_COMPRESSED: u16 = 0x8000;

/// How many bits the length takes, out of 16, at that place of the piece: the rest are for the
/// distance, which cannot go before the start.
fn length_bits(at: usize) -> u32 {
    let distance = usize::BITS - (at.max(1) - 1).leading_zeros();
    16 - distance.max(4)
}

fn compress_lznt1(data: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    for chunk in data.chunks(CHUNK) {
        let mut body = Vec::new();
        // Where the byte that says what the next eight are is.
        let (mut flags, mut count) = (0, 0);
        let limits = |at: usize| (at, (1 << length_bits(at)) + SHORTEST - 1);
        tokens(&mut Finder::new(chunk), 0..chunk.len(), limits, {
            let mut at = 0;
            let body = &mut body;
            move |token| {
                if count % 8 == 0 {
                    flags = body.len();
                    body.push(0);
                }
                match token {
                    Token::Byte(byte) => {
                        body.push(byte);
                        at += 1;
                    }
                    Token::Copy(distance, length) => {
                        body[flags] |= 1 << (count % 8);
                        let pair = (distance - 1) << length_bits(at) | (length - SHORTEST);
                        body.extend((pair as u16).to_le_bytes());
                        at += length;
                    }
                }
                count += 1;
            }
        });
        let (mark, body) = match body.len() < chunk.len() {
            true => (IS_COMPRESSED, &body[..]),
            false => (0, chunk),
        };
        let header = mark | SIGNATURE | (body.len() - 1) as u16;
        all.extend(header.to_le_bytes());
        all.extend(body);
    }
    all
}

fn decompress_lznt1(input: &mut Input, output: &mut Output) -> Result<(), Status> {
    // There may not be room for a header at the end, and a zero one also ends it.
    while input.at + 2 <= input.data.len() && !output.is_full() {
        let header = input.word()?;
        if header == 0 {
            break;
        }
        let (start, size) = (input.at, (header & 0xFFF) as usize + 1);
        let body = input.data.get(start..start + size).ok_or(BAD_BUFFER)?;
        input.at += size;
        let first = output.at;
        if header & IS_COMPRESSED == 0 {
            body.iter().for_each(|&byte| output.push(byte));
        } else {
            let mut body = Input { data: body, at: 0 };
            'chunk: while !body.is_over() {
                let flags = body.byte()?;
                for bit in 0..8 {
                    if body.is_over() || output.is_full() {
                        break 'chunk;
                    }
                    if flags >> bit & 1 == 0 {
                        output.push(body.byte()?);
                        continue;
                    }
                    let (pair, bits) = (body.word()? as usize, length_bits(output.at - first));
                    let length = (pair & ((1 << bits) - 1)) + SHORTEST;
                    output.repeat((pair >> bits) + 1, length, first)?;
                }
            }
        }
        // Every piece but the last one is whole: what is missing in one is zeros.
        let is_last = input.at + 2 > input.data.len()
            || matches!(input.data.get(input.at..input.at + 2), Some([0, 0]));
        while !is_last && !output.is_full() && output.at - first < CHUNK {
            output.push(0);
        }
    }
    Ok(())
}

// --- XPRESS ---

const XPRESS_FARTHEST: usize = 8192;
/// The length has 32 bits, but none is so long.
const NO_LIMIT: usize = 0xFFFF;

fn compress_xpress(data: &[u8]) -> Vec<u8> {
    let mut all = vec![0; 4];
    // The place of the 32 marks, those there are, and that of the byte that is half used.
    let (mut place, mut flags, mut count, mut half) = (0, 0_u32, 0, None);
    let limits = |_| (XPRESS_FARTHEST, NO_LIMIT);
    tokens(&mut Finder::new(data), 0..data.len(), limits, |token| {
        flags <<= 1;
        match token {
            Token::Byte(byte) => all.push(byte),
            Token::Copy(distance, length) => {
                flags |= 1;
                let length = length - SHORTEST;
                let pair = (distance - 1) << 3 | length.min(7);
                all.extend((pair as u16).to_le_bytes());
                if let Some(more) = length.checked_sub(7) {
                    let nibble = more.min(15) as u8;
                    match half.take() {
                        Some(at) => all[at] |= nibble << 4,
                        None => {
                            half = Some(all.len());
                            all.push(nibble);
                        }
                    }
                }
                if let Some(more) = length.checked_sub(7 + 15) {
                    all.push(more.min(255) as u8);
                    if more >= 255 {
                        all.extend((length as u16).to_le_bytes());
                    }
                }
            }
        }
        count += 1;
        if count == 32 {
            all[place..place + 4].copy_from_slice(&flags.to_le_bytes());
            place = all.len();
            all.extend([0; 4]);
            (flags, count) = (0, 0);
        }
    });
    // A mark of repetition with nothing after it is the end.
    let rest = 32 - count;
    let flags = ((flags as u64) << rest | ((1_u64 << rest) - 1)) as u32;
    all[place..place + 4].copy_from_slice(&flags.to_le_bytes());
    all
}

/// The length when it does not fit in a byte.
fn long_length(input: &mut Input) -> Result<usize, Status> {
    match input.word()? {
        0 => Ok(input.double()? as usize),
        length => Ok(length as usize),
    }
}

fn decompress_xpress(input: &mut Input, output: &mut Output) -> Result<(), Status> {
    let (mut flags, mut count, mut half) = (0, 0, None);
    while !output.is_full() {
        if count == 0 {
            (flags, count) = (input.double()?, 32);
        }
        count -= 1;
        if flags >> count & 1 == 0 {
            output.push(input.byte()?);
            continue;
        }
        if input.is_over() {
            break;
        }
        let pair = input.word()? as usize;
        let mut length = pair % 8;
        if length == 7 {
            let nibble = match half.take() {
                Some(high) => high,
                None => {
                    let byte = input.byte()?;
                    half = Some(byte >> 4);
                    byte & 15
                }
            };
            length += nibble as usize;
            if nibble == 15 {
                length = match input.byte()? {
                    255 => long_length(input)?,
                    more => length + more as usize,
                };
                if length < 7 + 15 {
                    return Err(BAD_BUFFER);
                }
            }
        }
        output.repeat(pair / 8 + 1, length + SHORTEST, 0)?;
    }
    Ok(())
}

// --- XPRESS with Huffman codes ---

/// Each piece has its own codes.
const BLOCK: usize = 65536;
const SYMBOLS: usize = 512;
/// The length of the code of each symbol, in half a byte.
const TABLE: usize = SYMBOLS / 2;
const LONGEST_CODE: usize = 15;
const END: usize = 256;
const HUFFMAN_FARTHEST: usize = 65535;

/// The lengths of the codes, with none longer than 15 bits.
fn code_lengths(counts: &[u32; SYMBOLS]) -> [u8; SYMBOLS] {
    let mut lengths = [0; SYMBOLS];
    let used: Vec<usize> = (0..SYMBOLS).filter(|&at| counts[at] > 0).collect();
    if let [only] = used[..] {
        // A code cannot be alone: it goes with any other.
        lengths[only] = 1;
        lengths[(only + 1) % SYMBOLS] = 1;
        return lengths;
    }
    // Package-merge: each round joins in pairs those of the previous one, with the symbols.
    let mut leaves: Vec<(u32, Vec<u16>)> = used
        .iter()
        .map(|&at| (counts[at], vec![at as u16]))
        .collect();
    leaves.sort_by_key(|leaf| leaf.0);
    let mut row = leaves.clone();
    for _ in 1..LONGEST_CODE {
        let pairs = row.as_chunks::<2>().0.iter();
        let joined =
            pairs.map(|pair| (pair[0].0 + pair[1].0, [&pair[0].1[..], &pair[1].1].concat()));
        row = joined.chain(leaves.iter().cloned()).collect();
        row.sort_by_key(|item| item.0);
    }
    for (_, symbols) in row.iter().take(2 * used.len() - 2) {
        symbols.iter().for_each(|&at| lengths[at as usize] += 1);
    }
    lengths
}

/// The code of each symbol: those of the same length go in a row, from the shortest.
fn codes(lengths: &[u8; SYMBOLS]) -> [u16; SYMBOLS] {
    let (mut codes, mut next) = ([0; SYMBOLS], 0_u32);
    for length in 1..=LONGEST_CODE as u8 {
        for (at, _) in lengths.iter().enumerate().filter(|one| *one.1 == length) {
            codes[at] = next as u16;
            next += 1;
        }
        next <<= 1;
    }
    codes
}

/// The bits go in words, mixed with whole bytes: the place of each word is that of when the reader
/// is going to ask for it, which is two words ahead.
struct BitWriter<'a> {
    all: &'a mut Vec<u8>,
    places: [usize; 2],
    word: u32,
    free: u32,
}

impl<'a> BitWriter<'a> {
    fn new(all: &'a mut Vec<u8>) -> Self {
        let start = all.len();
        all.extend([0; 4]);
        Self {
            all,
            places: [start, start + 2],
            word: 0,
            free: 16,
        }
    }

    fn put(&mut self, place: usize, word: u16) {
        self.all[place..place + 2].copy_from_slice(&word.to_le_bytes());
    }

    fn write(&mut self, count: u32, bits: u32) {
        if self.free >= count {
            self.free -= count;
            self.word = self.word << count | bits;
            return;
        }
        let left = count - self.free;
        self.put(
            self.places[0],
            (self.word << self.free | bits >> left) as u16,
        );
        self.places = [self.places[1], self.all.len()];
        self.all.extend([0; 2]);
        self.free = 16 - left;
        self.word = bits & ((1 << left) - 1);
    }

    fn finish(mut self) {
        self.put(self.places[0], (self.word << self.free) as u16);
    }
}

fn symbol_of(token: &Token) -> usize {
    match *token {
        Token::Byte(byte) => byte as usize,
        Token::Copy(distance, length) => {
            END + ((distance.ilog2() as usize) << 4 | (length - SHORTEST).min(15))
        }
    }
}

fn compress_huffman(data: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    let mut finder = Finder::new(data);
    let mut start = 0;
    loop {
        let end = data.len().min(start + BLOCK);
        let is_last = end == data.len();
        let mut list = Vec::new();
        let limits = |_| (HUFFMAN_FARTHEST, NO_LIMIT);
        tokens(&mut finder, start..end, limits, |token| list.push(token));
        let mut counts = [0; SYMBOLS];
        list.iter().for_each(|token| counts[symbol_of(token)] += 1);
        counts[END] += is_last as u32;
        let lengths = code_lengths(&counts);
        let codes = codes(&lengths);
        all.extend(lengths.chunks(2).map(|pair| pair[0] | pair[1] << 4));
        let mut writer = BitWriter::new(&mut all);
        for token in &list {
            let symbol = symbol_of(token);
            writer.write(lengths[symbol].into(), codes[symbol].into());
            if let Token::Copy(distance, length) = *token {
                let length = length - SHORTEST;
                if let Some(more) = length.checked_sub(15) {
                    writer.all.push(more.min(255) as u8);
                    if more >= 255 {
                        writer.all.extend((length as u16).to_le_bytes());
                    }
                }
                let bits = distance.ilog2();
                writer.write(bits, (distance - (1 << bits)) as u32);
            }
        }
        if is_last {
            writer.write(lengths[END].into(), codes[END].into());
        }
        writer.finish();
        start = end;
        if is_last {
            return all;
        }
    }
}

struct BitReader {
    bits: u32,
    /// How many there are beyond the first 16.
    extra: i32,
}

impl BitReader {
    fn new(input: &mut Input) -> Result<Self, Status> {
        let high = input.word()? as u32;
        Ok(Self {
            bits: high << 16 | input.word()? as u32,
            extra: 16,
        })
    }

    fn peek(&self, count: u32) -> u32 {
        self.bits.checked_shr(32 - count).unwrap_or(0)
    }

    /// At the end there may be nothing left to read: they are zeros that nobody looks at.
    fn skip(&mut self, count: u32, input: &mut Input) {
        self.bits <<= count;
        self.extra -= count as i32;
        if self.extra < 0 {
            self.bits |= (input.word().unwrap_or(0) as u32) << -self.extra;
            self.extra += 16;
        }
    }
}

/// For each 15 bits, the symbol they start with and the length of its code.
fn decoding_table(input: &mut Input) -> Result<Vec<(u16, u8)>, Status> {
    let table: [u8; TABLE] = input.take()?;
    let mut lengths = [0; SYMBOLS];
    for (pair, both) in lengths.chunks_mut(2).zip(table) {
        pair.copy_from_slice(&[both & 15, both >> 4]);
    }
    let mut found = Vec::with_capacity(1 << LONGEST_CODE);
    for length in 1..=LONGEST_CODE as u8 {
        for (at, _) in lengths.iter().enumerate().filter(|one| *one.1 == length) {
            let end = found.len() + (1 << (LONGEST_CODE as u8 - length));
            if end > 1 << LONGEST_CODE {
                return Err(BAD_BUFFER);
            }
            found.resize(end, (at as u16, length));
        }
    }
    match found.len() == 1 << LONGEST_CODE {
        true => Ok(found),
        false => Err(BAD_BUFFER),
    }
}

fn decompress_huffman(input: &mut Input, output: &mut Output) -> Result<(), Status> {
    while !output.is_full() && !input.is_over() {
        let table = decoding_table(input)?;
        let mut bits = BitReader::new(input)?;
        let end = output.at + BLOCK;
        while output.at < end && !output.is_full() {
            let (symbol, length) = table[bits.peek(LONGEST_CODE as u32) as usize];
            bits.skip(length.into(), input);
            let symbol = symbol as usize;
            if symbol < END {
                output.push(symbol as u8);
                continue;
            }
            if symbol == END && input.is_over() {
                return Ok(());
            }
            let mut length = symbol & 15;
            if length == 15 {
                length = match input.byte()? {
                    255 => long_length(input)?,
                    more => length + more as usize,
                };
                if length < 15 {
                    return Err(BAD_BUFFER);
                }
            }
            let count = ((symbol - END) >> 4) as u32;
            let distance = (1 << count) + bits.peek(count) as usize;
            bits.skip(count, input);
            output.repeat(distance, length + SHORTEST, 0)?;
        }
    }
    Ok(())
}

// --- The functions ---

/// The work space is not used, but the program has to be able to reserve it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetCompressionWorkSpaceSize(
    format: u16,
    buffer: *mut u32,
    fragment: *mut u32,
) -> Status {
    const SOME: u32 = 4096;
    if let Err(status) = format_and_engine(format) {
        return status;
    }
    unsafe { (*buffer, *fragment) = (SOME, SOME) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompressBuffer(
    format: u16,
    source: *const u8,
    size: u32,
    target: *mut u8,
    room: u32,
    _chunk: u32,
    written: *mut u32,
    _space: u64,
) -> Status {
    let format = match format_and_engine(format) {
        Ok(format) => format,
        Err(status) => return status,
    };
    let data = match size {
        0 => &[],
        size => unsafe { core::slice::from_raw_parts(source, size as usize) },
    };
    let result = match format {
        Format::Lznt1 => compress_lznt1(data),
        Format::Xpress => compress_xpress(data),
        Format::Huffman => compress_huffman(data),
    };
    if result.len() > room as usize {
        return crate::strings::BUFFER_TOO_SMALL;
    }
    unsafe {
        target.copy_from_nonoverlapping(result.as_ptr(), result.len());
        *written = result.len() as u32;
    }
    match !data.is_empty() && data.iter().all(|&byte| byte == 0) {
        true => ALL_ZEROS,
        false => Status::SUCCESS,
    }
}

fn decompress(format: Format, source: &[u8], target: &mut [u8]) -> Result<usize, Status> {
    let mut input = Input {
        data: source,
        at: 0,
    };
    let mut output = Output {
        data: target,
        at: 0,
    };
    match format {
        Format::Lznt1 => decompress_lznt1(&mut input, &mut output)?,
        Format::Xpress => decompress_xpress(&mut input, &mut output)?,
        Format::Huffman => decompress_huffman(&mut input, &mut output)?,
    }
    Ok(output.at)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDecompressBufferEx(
    format: u16,
    target: *mut u8,
    room: u32,
    source: *const u8,
    size: u32,
    written: *mut u32,
    _space: u64,
) -> Status {
    let format = match format_of(format) {
        Ok(format) => format,
        Err(status) => return status,
    };
    if size == 0 || room == 0 {
        return BAD_BUFFER;
    }
    unsafe {
        let source = core::slice::from_raw_parts(source, size as usize);
        let target = core::slice::from_raw_parts_mut(target, room as usize);
        match decompress(format, source, target) {
            Ok(count) => *written = count as u32,
            Err(status) => return status,
        }
    }
    Status::SUCCESS
}

/// Without the work space, that Huffman needs: that format is only for the other one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDecompressBuffer(
    format: u16,
    target: *mut u8,
    room: u32,
    source: *const u8,
    size: u32,
    written: *mut u32,
) -> Status {
    if format_of(format) == Ok(Format::Huffman) {
        return UNSUPPORTED;
    }
    unsafe { RtlDecompressBufferEx(format, target, room, source, size, written, 0) }
}

/// A piece of what is compressed, which starts at that place of the original. Only LZNT1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDecompressFragment(
    format: u16,
    target: *mut u8,
    room: u32,
    source: *const u8,
    size: u32,
    start: u32,
    written: *mut u32,
    _space: u64,
) -> Status {
    match format_of(format) {
        Ok(Format::Lznt1) => {}
        Ok(_) => return UNSUPPORTED,
        Err(status) => return status,
    }
    if size == 0 || room == 0 {
        return BAD_BUFFER;
    }
    let start = start as usize;
    unsafe {
        let mut source = core::slice::from_raw_parts(source, size as usize);
        // The pieces before it do not have to be decompressed.
        for _ in 0..start / CHUNK {
            let header = source
                .first_chunk()
                .map_or(0, |&header| u16::from_le_bytes(header));
            if header == 0 {
                break;
            }
            source = source
                .get((header & 0xFFF) as usize + 3..)
                .unwrap_or_default();
        }
        let start = start % CHUNK;
        let mut all = vec![0; start + room as usize];
        let count = match decompress(Format::Lznt1, source, &mut all) {
            Ok(count) => count.saturating_sub(start),
            Err(status) => return status,
        };
        target.copy_from_nonoverlapping(all[start..].as_ptr(), count);
        *written = count as u32;
    }
    Status::SUCCESS
}
