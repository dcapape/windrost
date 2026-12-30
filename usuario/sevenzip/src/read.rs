//! Reader of 7z files.
//!
//! The files go one after another in blocks, and to reach one the previous ones in its block have
//! to be decompressed. Each block goes through one or several stages: the output of one is the
//! input of another.

use crate::secret::{self, Keys};
use crate::*;
use alloc::boxed::Box;
use alloc::string::String;
use compcol::bcj2::{Bcj2Decoder, Bcj2Status, Bcj2Stream};
use compcol::{Decoder, Status, bcj, bzip2, deflate, deflate64, delta, lzma, lzma2, ppmd};

/// Limits that no reasonable file reaches.
const MAX_COUNT: usize = 1 << 20;
const MAX_INDEX: usize = 64 << 20;
const MAX_STAGES: usize = 32;

/// AES-256 in a chain, with the key taken from a password.
const ENCRYPTED: [u8; 4] = [6, 0xF1, 7, 1];

pub struct Entry {
    /// As it is written, which can be any path: whoever creates it has to check it.
    pub name: String,
    pub is_folder: bool,
    pub size: usize,
    /// In tenths of a microsecond since 1601.
    pub time: Option<u64>,
    /// Those of Windows and, in the upper half if the bit `0x8000` is set, those of Unix.
    pub attributes: Option<u32>,
    checksum: Option<u32>,
    has_content: bool,
}

struct Stage {
    method: Vec<u8>,
    inputs: usize,
    properties: Vec<u8>,
}

struct Block {
    stages: Vec<Stage>,
    /// Which input receives which output, counting those of all the stages.
    bonds: Vec<(usize, usize)>,
    /// The inputs that are read from the file, in the order they are in it.
    packed: Vec<usize>,
    /// What each output measures.
    sizes: Vec<usize>,
    checksum: Option<u32>,
    /// What each file in the block measures, and its checksum.
    contents: Vec<(usize, Option<u32>)>,
}

#[derive(Default)]
struct Streams {
    position: usize,
    sizes: Vec<usize>,
    blocks: Vec<Block>,
}

pub struct Archive {
    pub entries: Vec<Entry>,
    streams: Streams,
    keys: Keys,
}

fn damaged() -> Error {
    Error::Damaged
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(size).ok_or_else(damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// A number of one to nine bytes: the first bits say how many follow.
    fn number(&mut self) -> Result<usize> {
        let first = self.byte()?;
        let extra = first.leading_ones();
        let mut value = 0;
        for index in 0..extra {
            value |= (self.byte()? as u64) << (8 * index);
        }
        if extra < 7 {
            value |= (first as u64 & (0x7F >> extra)) << (8 * extra);
        }
        usize::try_from(value).map_err(|_| damaged())
    }

    fn count(&mut self) -> Result<usize> {
        match self.number()? {
            count if count <= MAX_COUNT => Ok(count),
            _ => Err(damaged()),
        }
    }

    fn numbers(&mut self, count: usize) -> Result<Vec<usize>> {
        (0..count).map(|_| self.number()).collect()
    }

    fn expect(&mut self, mark: usize) -> Result {
        match self.number()? {
            found if found == mark => Ok(()),
            _ => Err(damaged()),
        }
    }

    fn bits(&mut self, count: usize) -> Result<Vec<bool>> {
        let bytes = self.take(count.div_ceil(8))?;
        let bit = |index: usize| bytes[index / 8] & 0x80 >> (index % 8) != 0;
        Ok((0..count).map(bit).collect())
    }

    fn checksums(&mut self, count: usize) -> Result<Vec<Option<u32>>> {
        let present = match self.byte()? {
            0 => self.bits(count)?,
            _ => alloc::vec![true; count],
        };
        let read = |present: bool| {
            present
                .then(|| Ok(u32::from_le_bytes(*self.take(4)?.first_chunk().unwrap())))
                .transpose()
        };
        present.into_iter().map(read).collect()
    }

    /// One number for each file that has it, of eight bytes or fewer.
    fn values<const N: usize>(&mut self, count: usize) -> Result<Vec<Option<u64>>> {
        let present = match self.byte()? {
            0 => self.bits(count)?,
            _ => alloc::vec![true; count],
        };
        // They could be in another place, but no program does it.
        if self.byte()? != 0 {
            return Err(Error::Unsupported);
        }
        let mut read = |present: bool| {
            present
                .then(|| {
                    let mut bytes = [0; 8];
                    bytes[..N].copy_from_slice(self.take(N)?);
                    Ok(u64::from_le_bytes(bytes))
                })
                .transpose()
        };
        present.into_iter().map(&mut read).collect()
    }

    fn block(&mut self) -> Result<Block> {
        let mut stages = Vec::new();
        for _ in 0..self.count()?.min(MAX_STAGES + 1) {
            let flags = self.byte()?;
            let method = self.take((flags & 0xF) as usize)?.to_vec();
            let (inputs, outputs) = match flags & 0x10 {
                0 => (1, 1),
                _ => (self.count()?, self.count()?),
            };
            let properties = match flags & 0x20 {
                0 => Vec::new(),
                _ => {
                    let size = self.count()?;
                    self.take(size)?.to_vec()
                }
            };
            if outputs != 1 || inputs > 4 || flags & 0xC0 != 0 {
                return Err(Error::Unsupported);
            }
            stages.push(Stage {
                method,
                inputs,
                properties,
            });
        }
        if stages.is_empty() || stages.len() > MAX_STAGES {
            return Err(damaged());
        }
        let inputs: usize = stages.iter().map(|stage| stage.inputs).sum();
        let bonds = (1..stages.len()).map(|_| Ok((self.number()?, self.number()?)));
        let bonds: Vec<_> = bonds.collect::<Result<_>>()?;
        let packed = match inputs.checked_sub(bonds.len()).ok_or_else(damaged)? {
            // If there is only one, it is not said which one it is.
            1 => {
                let free = |input: &usize| bonds.iter().all(|bond| bond.0 != *input);
                alloc::vec![(0..inputs).find(free).ok_or_else(damaged)?]
            }
            count => self.numbers(count)?,
        };
        Ok(Block {
            stages,
            bonds,
            packed,
            sizes: Vec::new(),
            checksum: None,
            contents: Vec::new(),
        })
    }

    fn blocks(&mut self) -> Result<Vec<Block>> {
        self.expect(BLOCK)?;
        let count = self.count()?;
        if self.byte()? != 0 {
            return Err(damaged());
        }
        let blocks = (0..count).map(|_| self.block());
        let mut blocks: Vec<Block> = blocks.collect::<Result<_>>()?;
        self.expect(BLOCK_SIZES)?;
        for block in &mut blocks {
            block.sizes = self.numbers(block.stages.len())?;
        }
        loop {
            match self.number()? {
                END => break,
                CHECKSUMS => {
                    let sums = self.checksums(count)?;
                    for (block, checksum) in blocks.iter_mut().zip(sums) {
                        block.checksum = checksum;
                    }
                }
                _ => return Err(damaged()),
            }
        }
        for block in &mut blocks {
            // Unless stated otherwise, there is one file in each block.
            block.contents.push((block.size()?, block.checksum));
        }
        Ok(blocks)
    }

    /// The files in each block.
    fn contents(&mut self, blocks: &mut [Block]) -> Result {
        let mut mark = self.number()?;
        let mut counts = alloc::vec![1; blocks.len()];
        if mark == COUNTS {
            for count in &mut counts {
                *count = self.count()?;
            }
            mark = self.number()?;
        }
        let mut unknown = 0;
        for (block, &count) in blocks.iter_mut().zip(&counts) {
            if count == 1 && block.checksum.is_some() {
                continue;
            }
            unknown += count;
            let mut left = block.size()?;
            block.contents.clear();
            for index in 0..count {
                // The last one is what is left.
                let size = match index + 1 == count {
                    true => left,
                    false if mark == SIZES => self.number()?,
                    false => return Err(damaged()),
                };
                left = left.checked_sub(size).ok_or_else(damaged)?;
                block.contents.push((size, None));
            }
        }
        if mark == SIZES {
            mark = self.number()?;
        }
        if mark == CHECKSUMS {
            let mut sums = self.checksums(unknown)?.into_iter();
            for (block, &count) in blocks.iter_mut().zip(&counts) {
                if count != 1 || block.checksum.is_none() {
                    for (content, sum) in block.contents.iter_mut().zip(&mut sums) {
                        content.1 = sum;
                    }
                }
            }
            mark = self.number()?;
        }
        match mark {
            END => Ok(()),
            _ => Err(damaged()),
        }
    }

    fn streams(&mut self) -> Result<Streams> {
        let mut streams = Streams::default();
        loop {
            match self.number()? {
                END => return Ok(streams),
                PACKED => {
                    streams.position = self.number()?;
                    let count = self.count()?;
                    loop {
                        match self.number()? {
                            END => break,
                            SIZES => streams.sizes = self.numbers(count)?,
                            CHECKSUMS => drop(self.checksums(count)?),
                            _ => return Err(damaged()),
                        }
                    }
                }
                BLOCKS => streams.blocks = self.blocks()?,
                CONTENTS => self.contents(&mut streams.blocks)?,
                _ => return Err(damaged()),
            }
        }
    }

    fn files(&mut self, streams: Streams) -> Result<Archive> {
        let count = self.count()?;
        let mut empty = alloc::vec![false; count];
        let (mut empty_files, mut names) = (Vec::new(), Vec::new());
        let (mut times, mut attributes) = (Vec::new(), Vec::new());
        loop {
            let kind = self.number()?;
            if kind == END {
                break;
            }
            let size = self.number()?;
            let mut part = Reader(self.take(size)?);
            match kind {
                EMPTY => empty = part.bits(count)?,
                EMPTY_FILES => {
                    empty_files = part.bits(empty.iter().filter(|&&empty| empty).count())?;
                }
                NAMES => {
                    if part.byte()? != 0 {
                        return Err(damaged());
                    }
                    let (units, _) = part.0.as_chunks();
                    let units: Vec<u16> = units.iter().map(|&u| u16::from_le_bytes(u)).collect();
                    let texts = units.split(|&unit| unit == 0).take(count);
                    names = texts.map(String::from_utf16_lossy).collect();
                }
                TIMES => times = part.values::<8>(count)?,
                ATTRIBUTES => attributes = part.values::<4>(count)?,
                // The other dates are not needed.
                _ => {}
            }
        }
        if names.len() != count {
            return Err(damaged());
        }
        let mut contents = streams.blocks.iter().flat_map(|block| &block.contents);
        let mut empty_files = empty_files.into_iter();
        let mut entries = Vec::new();
        for (index, (name, empty)) in names.into_iter().zip(empty).enumerate() {
            let (size, checksum) = match empty {
                true => (0, None),
                false => *contents.next().ok_or_else(damaged)?,
            };
            let attributes = attributes.get(index).copied().flatten();
            entries.push(Entry {
                name,
                is_folder: empty && !empty_files.next().unwrap_or(false),
                size,
                time: times.get(index).copied().flatten(),
                attributes: attributes.map(|attributes| attributes as u32),
                checksum,
                has_content: !empty,
            });
        }
        Ok(Archive {
            entries,
            streams,
            keys: Keys::default(),
        })
    }
}

/// A piece of a file, which starts after its header.
fn part(data: &[u8], at: usize, size: usize) -> Result<&[u8]> {
    let start = START.checked_add(at);
    let end = start.and_then(|start| start.checked_add(size));
    let range = start.zip(end).and_then(|(start, end)| data.get(start..end));
    range.ok_or(Error::Cut)
}

/// The password is only needed here if the names are encrypted too: if not, it can be given later
/// (`Archive::set_password`).
pub fn open(data: &[u8], password: Option<&str>) -> Result<Archive> {
    let keys = Keys::new(password);
    let archive = open_index(data, &keys)?;
    Ok(Archive { keys, ..archive })
}

fn open_index(data: &[u8], keys: &Keys) -> Result<Archive> {
    if !data.starts_with(SIGNATURE) {
        return Err(Error::NotSevenZip);
    }
    let start = data.get(..START).ok_or_else(damaged)?;
    let number = |at: usize| u64::from_le_bytes(*start[at..].first_chunk().unwrap()) as usize;
    let index = part(data, number(12), number(20))?;
    // One with nothing inside does not even have an index.
    let has_index = !index.is_empty();
    // The checksums of the start and of the index.
    for (at, checked) in [(8, &start[12..]), (28, index)] {
        if !crc32(!0, checked) != u32::from_le_bytes(*start[at..].first_chunk().unwrap()) {
            return Err(damaged());
        }
    }
    let mut index = index.to_vec();
    if !has_index {
        return Ok(Archive {
            entries: Vec::new(),
            streams: Streams::default(),
            keys: Keys::default(),
        });
    }
    loop {
        let mut reader = Reader(&index);
        match reader.number()? {
            COMPRESSED_HEADER => {
                let streams = reader.streams()?;
                let block = streams.blocks.first().ok_or_else(damaged)?;
                let size = block.size()?;
                if size > MAX_INDEX {
                    return Err(damaged());
                }
                let mut next = reserve(size)?;
                next.resize(size, 0);
                let packed = streams.packed(data, 0, 0)?;
                let mut source = block.open(&packed, keys)?;
                let read = source.read_exact(&mut next);
                let is_right = |sum: u32| sum == !crc32(!0, &next);
                let read = read.and_then(|()| match block.checksum.is_none_or(is_right) {
                    true => Ok(()),
                    false => Err(damaged()),
                });
                read.map_err(|error| block.explain(error))?;
                index = next;
            }
            HEADER => {
                // If all are empty, there is nothing compressed.
                let mut mark = reader.number()?;
                let mut streams = Streams::default();
                if mark == STREAMS {
                    streams = reader.streams()?;
                    mark = reader.number()?;
                }
                return match mark {
                    FILES => reader.files(streams),
                    END => Ok(Archive {
                        entries: Vec::new(),
                        streams,
                        keys: Keys::default(),
                    }),
                    _ => Err(damaged()),
                };
            }
            _ => return Err(damaged()),
        }
    }
}

impl Streams {
    /// What is read from the file for a block. `first` is the number of its first piece.
    fn packed<'a>(&self, data: &'a [u8], block: usize, first: usize) -> Result<Vec<&'a [u8]>> {
        let count = self.blocks[block].packed.len();
        let sizes = self.sizes.get(first..first + count).ok_or_else(damaged)?;
        let before = self.sizes[..first].iter().sum::<usize>();
        let mut at = self.position.checked_add(before).ok_or_else(damaged)?;
        let mut parts = Vec::new();
        for &size in sizes {
            parts.push(part(data, at, size)?);
            at += size;
        }
        Ok(parts)
    }
}

impl Archive {
    /// Whether what is inside some file needs a password. The names may not need it.
    pub fn is_encrypted(&self) -> bool {
        self.streams.blocks.iter().any(Block::is_encrypted)
    }

    pub fn set_password(&mut self, password: &str) {
        self.keys = Keys::new(Some(password));
    }

    /// Goes over all that is inside, in order. What `visit` does not read of a file is only
    /// decompressed if another one that comes after it in its block is read.
    pub fn visit<E: From<Error>>(
        &self,
        data: &[u8],
        mut visit: impl FnMut(&Entry, &mut Content) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        let mut blocks = self.streams.blocks.iter().enumerate();
        let mut first = 0;
        // How many files of the current block are left.
        let mut inside = 0;
        let mut content = Content::default();
        for entry in &self.entries {
            if !entry.has_content {
                visit(entry, &mut Content::default())?;
                continue;
            }
            while inside == 0 {
                let (index, block) = blocks.next().ok_or(Error::Damaged)?;
                let packed = self.streams.packed(data, index, first)?;
                first += packed.len();
                inside = block.contents.len();
                content = Content {
                    block: Some((block, packed, &self.keys)),
                    ..Content::default()
                };
            }
            inside -= 1;
            content.left = entry.size;
            content.sum = !0;
            content.checksum = entry.checksum;
            visit(entry, &mut content)?;
            content.skipped += content.left;
        }
        Ok(())
    }
}

/// What a file has inside, which is read in pieces.
#[derive(Default)]
pub struct Content<'a> {
    block: Option<(&'a Block, Vec<&'a [u8]>, &'a Keys)>,
    /// Nothing until something is read.
    source: Option<Source<'a>>,
    /// What is of the files before that nobody has read.
    skipped: usize,
    left: usize,
    sum: u32,
    checksum: Option<u32>,
}

impl Content<'_> {
    /// Zero is that there is no more. Then what has been read is known to be right.
    pub fn read(&mut self, target: &mut [u8]) -> Result<usize> {
        let result = self.read_part(target);
        match &self.block {
            Some((block, ..)) => result.map_err(|error| block.explain(error)),
            None => result,
        }
    }

    fn read_part(&mut self, target: &mut [u8]) -> Result<usize> {
        let size = target.len().min(self.left);
        if size == 0 {
            return Ok(0);
        }
        if self.source.is_none() {
            let (block, packed, keys) = self.block.as_ref().ok_or_else(damaged)?;
            self.source = Some(block.open(packed, keys)?);
        }
        let source = self.source.as_mut().ok_or_else(damaged)?;
        if self.skipped > 0 {
            let mut window = reserve(self.skipped.min(1 << 18))?;
            window.resize(window.capacity().min(self.skipped), 0);
            while self.skipped > 0 {
                let size = window.len().min(self.skipped);
                source.read_exact(&mut window[..size])?;
                self.skipped -= size;
            }
        }
        let target = &mut target[..size];
        source.read_exact(target)?;
        self.sum = crc32(self.sum, target);
        self.left -= size;
        if self.left == 0 && self.checksum.is_some_and(|sum| sum != !self.sum) {
            return Err(Error::Checksum);
        }
        Ok(size)
    }
}

impl Block {
    /// The output that no stage receives, which is that of the block.
    fn last(&self) -> Result<usize> {
        let free = |output: &usize| self.bonds.iter().all(|bond| bond.1 != *output);
        (0..self.stages.len()).find(free).ok_or_else(damaged)
    }

    fn size(&self) -> Result<usize> {
        self.sizes.get(self.last()?).copied().ok_or_else(damaged)
    }

    fn is_encrypted(&self) -> bool {
        self.stages.iter().any(|stage| stage.method == ENCRYPTED)
    }

    /// Nothing says that a password is wrong: what comes out makes no sense.
    fn explain(&self, error: Error) -> Error {
        match error {
            Error::Damaged | Error::Checksum if self.is_encrypted() => Error::WrongPassword,
            _ => error,
        }
    }

    fn open<'a>(&self, packed: &[&'a [u8]], keys: &Keys) -> Result<Source<'a>> {
        self.output(self.last()?, packed, keys, 0)
    }

    /// What comes out of a stage. Each one has a single output.
    fn output<'a>(
        &self,
        stage: usize,
        packed: &[&'a [u8]],
        keys: &Keys,
        depth: usize,
    ) -> Result<Source<'a>> {
        // Stages that fed themselves would never end.
        if depth >= self.stages.len() {
            return Err(damaged());
        }
        let first: usize = self.stages[..stage].iter().map(|stage| stage.inputs).sum();
        let size = self.sizes[stage];
        let stage = &self.stages[stage];
        let input = |index: usize, start: Vec<u8>| {
            let index = first + index;
            let source = match self.bonds.iter().find(|bond| bond.0 == index) {
                Some(&(_, output)) if output < self.stages.len() => {
                    self.output(output, packed, keys, depth + 1)?
                }
                Some(_) => return Err(damaged()),
                None => {
                    let place = self.packed.iter().position(|&input| input == index);
                    Source::Stored(packed[place.ok_or_else(damaged)?])
                }
            };
            Ok(Input::new(source, start))
        };
        let coded = |decoder, input| Source::Coded { decoder, input };
        Ok(match (&stage.method[..], stage.inputs) {
            ([0], 1) => *input(0, Vec::new())?.source,
            ([3, 1, 1], 1) => {
                let properties: [u8; 5] = stage.properties[..].try_into().map_err(|_| damaged())?;
                let dictionary = u32::from_le_bytes(*properties[1..].first_chunk().unwrap());
                check_memory(dictionary as usize, size)?;
                // The decompressor expects the header of a `.lzma` file.
                let start = [&properties[..], &(size as u64).to_le_bytes()].concat();
                let config = lzma::DecoderConfig::with_max_dict_size(lzma::MAX_DICT_SIZE);
                let decoder = lzma::Decoder::with_config(config);
                coded(Box::new(decoder), input(0, start)?)
            }
            ([LZMA2], 1) => {
                let &[code] = &stage.properties[..] else {
                    return Err(damaged());
                };
                let dictionary = (2 | code as usize & 1) << (code / 2 + 11).min(31);
                check_memory(dictionary, size)?;
                let config = lzma2::DecoderConfig::with_dict_prop(code);
                let decoder = lzma2::Decoder::new(config.with_max_dict_size(lzma::MAX_DICT_SIZE));
                coded(Box::new(decoder), input(0, Vec::new())?)
            }
            ([4, 2, 2], 1) => coded(Box::new(bzip2::Decoder::new()), input(0, Vec::new())?),
            ([4, 1, 8], 1) => coded(Box::new(deflate::Decoder::new()), input(0, Vec::new())?),
            ([4, 1, 9], 1) => coded(Box::new(deflate64::Decoder::new()), input(0, Vec::new())?),
            ([3, 4, 1], 1) => {
                let decoder = ppmd::SevenZDecoder::new(&stage.properties, size as u64)?;
                coded(Box::new(decoder), input(0, Vec::new())?)
            }
            ([3], 1) => {
                let &[distance] = &stage.properties[..] else {
                    return Err(damaged());
                };
                let decoder = delta::Decoder::new(distance as usize + 1);
                coded(Box::new(decoder), input(0, Vec::new())?)
            }
            ([3, 3, 1, 3], 1) => {
                let decoder = bcj::X86Decoder::new(bcj::Config::default());
                coded(Box::new(decoder), input(0, Vec::new())?)
            }
            (method, 1) if *method == ENCRYPTED => Source::Encrypted {
                decoder: Box::new(keys.decoder(&stage.properties, size)?),
                input: input(0, Vec::new())?,
            },
            ([3, 3, 1, 0x1B], 4) => {
                let [a, b, c, d] = [0, 1, 2, 3].map(|index| input(index, Vec::new()));
                Source::Branches {
                    decoder: Box::new(Bcj2Decoder::new(size as u64)),
                    inputs: [a?, b?, c?, d?],
                }
            }
            _ => return Err(Error::Unsupported),
        })
    }
}

/// What is decompressed is kept so that it can be repeated, up to the size of the dictionary.
/// Better to know before starting that it will not fit.
fn check_memory(dictionary: usize, size: usize) -> Result {
    reserve(dictionary.min(size)).map(drop)
}

/// Where the decompressed data comes from.
enum Source<'a> {
    Stored(&'a [u8]),
    Coded {
        decoder: Box<dyn Decoder>,
        input: Input<'a>,
    },
    Encrypted {
        decoder: Box<secret::Decoder>,
        input: Input<'a>,
    },
    /// The jumps of a program, which go separately because they compress better that way.
    Branches {
        decoder: Box<Bcj2Decoder>,
        inputs: [Input<'a>; 4],
    },
}

/// What a stage receives, read in pieces.
struct Input<'a> {
    source: Box<Source<'a>>,
    buffer: Vec<u8>,
    at: usize,
}

impl<'a> Input<'a> {
    fn new(source: Source<'a>, start: Vec<u8>) -> Self {
        Self {
            source: Box::new(source),
            buffer: start,
            at: 0,
        }
    }

    fn ready(&self) -> &[u8] {
        &self.buffer[self.at..]
    }

    /// Reads more. Answers whether there was anything left.
    fn fill(&mut self) -> Result<bool> {
        const SIZE: usize = 1 << 16;
        self.buffer.drain(..self.at);
        self.at = 0;
        let kept = self.buffer.len();
        self.buffer.resize(kept + SIZE, 0);
        let read = self.source.read(&mut self.buffer[kept..])?;
        self.buffer.truncate(kept + read);
        Ok(read > 0)
    }
}

impl Source<'_> {
    /// Gives at least one byte, or zero if there are no more.
    fn read(&mut self, target: &mut [u8]) -> Result<usize> {
        match self {
            Self::Stored(data) => {
                let size = data.len().min(target.len());
                let (now, rest) = data.split_at(size);
                target[..size].copy_from_slice(now);
                *data = rest;
                Ok(size)
            }
            Self::Coded { decoder, input } => loop {
                let (progress, status) = decoder.decode(input.ready(), target)?;
                input.at += progress.consumed;
                if progress.written > 0 || status == Status::StreamEnd {
                    return Ok(progress.written);
                }
                if !input.fill()? {
                    return Ok(decoder.finish(target)?.0.written);
                }
            },
            Self::Encrypted { decoder, input } => loop {
                let written = decoder.take(target);
                if written > 0 || decoder.left() == 0 {
                    return Ok(written);
                }
                input.at += decoder.put(input.ready());
                if !decoder.is_ready() && !input.fill()? {
                    return Err(damaged());
                }
            },
            Self::Branches { decoder, inputs } => loop {
                let [main, call, jump, control] = inputs;
                let (progress, status) = decoder.decode(
                    main.ready(),
                    call.ready(),
                    jump.ready(),
                    control.ready(),
                    target,
                )?;
                main.at += progress.main;
                call.at += progress.call;
                jump.at += progress.jump;
                control.at += progress.rc;
                if progress.written > 0 {
                    return Ok(progress.written);
                }
                let Bcj2Status::NeedInput(stream) = status else {
                    return Ok(0);
                };
                let input = match stream {
                    Bcj2Stream::Main => main,
                    Bcj2Stream::Call => call,
                    Bcj2Stream::Jump => jump,
                    Bcj2Stream::Rc => control,
                };
                if !input.fill()? {
                    decoder.mark_end(stream);
                }
            },
        }
    }

    fn read_exact(&mut self, mut target: &mut [u8]) -> Result {
        while !target.is_empty() {
            match self.read(target)? {
                0 => return Err(damaged()),
                size => target = &mut target[size..],
            }
        }
        Ok(())
    }
}
