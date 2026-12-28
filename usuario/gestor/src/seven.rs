//! Reader of 7z files, without encryption.
//!
//! The files go one after another in blocks, and to reach one the previous ones in its block have
//! to be decompressed. Each block goes through one or several stages: the output of one is the
//! input of another.

use crate::Result;
use crate::zip::{crc32, safe_path};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use compcol::bcj2::{Bcj2Decoder, Bcj2Status, Bcj2Stream};
use compcol::{Decoder, Status, bcj, lzma, lzma2};

const SIGNATURE: &[u8] = b"7z\xBC\xAF\x27\x1C";
/// The size of the start, which says where the index is.
const START: usize = 32;
/// What is decompressed at a time.
const WINDOW: usize = 1 << 18;
/// Limits that no reasonable file reaches.
const MAX_COUNT: usize = 1 << 20;
const MAX_INDEX: usize = 64 << 20;
const MAX_STAGES: usize = 32;

// The markers of the index.
const END: usize = 0;
const HEADER: usize = 1;
const STREAMS: usize = 4;
const FILES: usize = 5;
const PACKED: usize = 6;
const BLOCKS: usize = 7;
const CONTENTS: usize = 8;
const SIZES: usize = 9;
const CHECKSUMS: usize = 10;
const BLOCK: usize = 11;
const BLOCK_SIZES: usize = 12;
const COUNTS: usize = 13;
const EMPTY: usize = 14;
const EMPTY_FILES: usize = 15;
const NAMES: usize = 17;
const COMPRESSED_HEADER: usize = 23;

pub struct Entry {
    /// Relative path, already checked, with `\`.
    pub path: String,
    pub is_folder: bool,
    pub size: usize,
    checksum: Option<u32>,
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
    /// The entries that have content, in the order it is in.
    order: Vec<usize>,
}

fn damaged() -> crate::Error {
    "el 7z está dañado".into()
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
                return Err("compresión no admitida en el 7z".into());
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
                // The dates and attributes are not needed.
                _ => {}
            }
        }
        if names.len() != count {
            return Err(damaged());
        }
        let mut contents = streams.blocks.iter().flat_map(|block| &block.contents);
        let mut empty_files = empty_files.into_iter();
        let (mut entries, mut order) = (Vec::new(), Vec::new());
        for (index, (name, empty)) in names.into_iter().zip(empty).enumerate() {
            let path = safe_path(&name)
                .ok_or_else(|| alloc::format!("el 7z lleva una ruta no válida: {name}"))?;
            let (size, checksum) = match empty {
                true => (0, None),
                false => {
                    order.push(index);
                    *contents.next().ok_or_else(damaged)?
                }
            };
            entries.push(Entry {
                path,
                is_folder: empty && !empty_files.next().unwrap_or(false),
                size,
                checksum,
            });
        }
        Ok(Archive {
            entries,
            streams,
            order,
        })
    }
}

/// A piece of a file, which starts after its header.
fn part(data: &[u8], at: usize, size: usize) -> Result<&[u8]> {
    let start = START.checked_add(at);
    let end = start.and_then(|start| start.checked_add(size));
    let range = start.zip(end).and_then(|(start, end)| data.get(start..end));
    range.ok_or_else(|| "el 7z está cortado".into())
}

pub fn open(data: &[u8]) -> Result<Archive> {
    if !data.starts_with(SIGNATURE) {
        return Err("no es un 7z".into());
    }
    let start = data.get(..START).ok_or_else(damaged)?;
    let number = |at: usize| u64::from_le_bytes(*start[at..].first_chunk().unwrap()) as usize;
    let index = part(data, number(12), number(20))?;
    // The checksums of the start and of the index.
    for (at, checked) in [(8, &start[12..]), (28, index)] {
        if !crc32(!0, checked) != u32::from_le_bytes(*start[at..].first_chunk().unwrap()) {
            return Err(damaged());
        }
    }
    let mut index = index.to_vec();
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
                let mut next = crate::reserve(size)?;
                next.resize(size, 0);
                let mut source = block.open(&streams.packed(data, 0, 0)?)?;
                source.read_exact(&mut next)?;
                index = next;
            }
            HEADER => {
                reader.expect(STREAMS)?;
                let streams = reader.streams()?;
                reader.expect(FILES)?;
                return reader.files(streams);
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
    /// Decompresses the files marked in `wanted` and hands them over in pieces. The first one of
    /// each file is empty.
    pub fn extract(
        &self,
        data: &[u8],
        wanted: &[bool],
        mut write: impl FnMut(&Entry, &[u8]) -> Result,
    ) -> Result {
        for (index, entry) in self.entries.iter().enumerate() {
            if !entry.is_folder && !self.order.contains(&index) && wanted[index] {
                write(entry, &[])?;
            }
        }
        let mut window = crate::reserve(WINDOW)?;
        window.resize(WINDOW, 0);
        let (mut first, mut order) = (0, &self.order[..]);
        for (index, block) in self.streams.blocks.iter().enumerate() {
            let packed = self.streams.packed(data, index, first)?;
            first += packed.len();
            let (inside, rest) = order
                .split_at_checked(block.contents.len())
                .ok_or_else(damaged)?;
            order = rest;
            // After the last one requested there is no need to continue.
            let last = inside.iter().rposition(|&at| wanted[at]);
            let Some(last) = last else { continue };
            let mut source = block.open(&packed)?;
            for &at in &inside[..=last] {
                let (entry, keep) = (&self.entries[at], wanted[at]);
                if keep {
                    write(entry, &[])?;
                }
                let (mut left, mut checksum) = (entry.size, !0);
                while left > 0 {
                    let size = left.min(WINDOW);
                    let content = &mut window[..size];
                    source.read_exact(content)?;
                    left -= size;
                    if keep {
                        checksum = crc32(checksum, content);
                        write(entry, content)?;
                    }
                }
                if keep && entry.checksum.is_some_and(|sum| sum != !checksum) {
                    return Err(alloc::format!("{} está dañado dentro del 7z", entry.path).into());
                }
            }
        }
        Ok(())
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

    fn open<'a>(&self, packed: &[&'a [u8]]) -> Result<Source<'a>> {
        self.output(self.last()?, packed, 0)
    }

    /// What comes out of a stage. Each one has a single output.
    fn output<'a>(&self, stage: usize, packed: &[&'a [u8]], depth: usize) -> Result<Source<'a>> {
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
                    self.output(output, packed, depth + 1)?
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
            ([0x21], 1) => {
                let &[code] = &stage.properties[..] else {
                    return Err(damaged());
                };
                let dictionary = (2 | code as usize & 1) << (code / 2 + 11).min(31);
                check_memory(dictionary, size)?;
                let config = lzma2::DecoderConfig::with_dict_prop(code);
                let decoder = lzma2::Decoder::new(config.with_max_dict_size(lzma::MAX_DICT_SIZE));
                coded(Box::new(decoder), input(0, Vec::new())?)
            }
            ([3, 3, 1, 3], 1) => {
                let decoder = bcj::X86Decoder::new(bcj::Config::default());
                coded(Box::new(decoder), input(0, Vec::new())?)
            }
            ([3, 3, 1, 0x1B], 4) => {
                let [a, b, c, d] = [0, 1, 2, 3].map(|index| input(index, Vec::new()));
                Source::Branches {
                    decoder: Box::new(Bcj2Decoder::new(size as u64)),
                    inputs: [a?, b?, c?, d?],
                }
            }
            _ => return Err("compresión no admitida en el 7z".into()),
        })
    }
}

/// What is decompressed is kept so that it can be repeated, up to the size of the dictionary.
/// Better to know before starting that it will not fit.
fn check_memory(dictionary: usize, size: usize) -> Result {
    crate::reserve(dictionary.min(size)).map(drop)
}

/// Where the decompressed data comes from.
enum Source<'a> {
    Stored(&'a [u8]),
    Coded {
        decoder: Box<dyn Decoder>,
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
