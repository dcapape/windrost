//! Writer of 7z files: all of them in a single LZMA2 block, as 7-Zip does.

use crate::*;
use alloc::string::String;
use compcol::lzma2::{Encoder, EncoderConfig};
use compcol::{Encoder as _, Status};

/// The one of 7-Zip when nothing is asked for uses four times more memory.
const CONFIG: EncoderConfig = EncoderConfig::new();

#[derive(Clone, Copy)]
pub struct About {
    /// In tenths of a microsecond since 1601.
    pub time: Option<u64>,
    /// Those of Windows and, in the upper half if the bit `0x8000` is set, those of Unix.
    pub attributes: u32,
}

struct File {
    name: String,
    is_folder: bool,
    about: About,
    size: u64,
    checksum: u32,
}

/// The first `START` bytes go before what is written, but they are only known at the end.
pub struct Writer {
    files: Vec<File>,
    packer: Packer,
}

/// Compresses, and counts what comes out.
struct Packer {
    encoder: Encoder,
    buffer: Vec<u8>,
    size: u64,
}

impl Packer {
    fn new() -> Self {
        Self {
            encoder: Encoder::with_config(CONFIG),
            buffer: alloc::vec![0; 1 << 16],
            size: 0,
        }
    }

    fn write<E: From<Error>>(
        &mut self,
        mut data: &[u8],
        target: &mut dyn FnMut(&[u8]) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        while !data.is_empty() {
            let result = self.encoder.encode(data, &mut self.buffer);
            let (progress, _) = result.map_err(Error::from)?;
            data = &data[progress.consumed..];
            self.size += progress.written as u64;
            target(&self.buffer[..progress.written])?;
        }
        Ok(())
    }

    fn finish<E: From<Error>>(
        &mut self,
        target: &mut dyn FnMut(&[u8]) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        loop {
            let result = self.encoder.finish(&mut self.buffer);
            let (progress, status) = result.map_err(Error::from)?;
            self.size += progress.written as u64;
            target(&self.buffer[..progress.written])?;
            if status == Status::StreamEnd {
                return Ok(());
            }
        }
    }
}

/// The index, which is numbers of one to nine bytes and pieces that say what they measure.
#[derive(Default)]
struct Index(Vec<u8>);

impl Index {
    fn number(&mut self, value: u64) {
        // As many ones at the start as bytes follow, and in what is left of the first one, the top.
        let bits = 64 - value.leading_zeros();
        let extra = (0..8).find(|extra| bits <= 7 * (extra + 1)).unwrap_or(8);
        let ones = !(0xFF_u32 >> extra) as u8;
        let top = if extra < 8 { value >> (8 * extra) } else { 0 };
        self.0.push(ones | top as u8);
        self.0
            .extend_from_slice(&value.to_le_bytes()[..extra as usize]);
    }

    fn mark(&mut self, mark: usize) {
        self.number(mark as u64);
    }

    fn piece(&mut self, mark: usize, data: &[u8]) {
        self.mark(mark);
        self.number(data.len() as u64);
        self.0.extend_from_slice(data);
    }

    /// Where a block is and how it is compressed. The marker that ends it all does not go here.
    fn block(&mut self, position: u64, packed: u64, size: u64, checksum: Option<u32>) {
        self.mark(PACKED);
        self.number(position);
        self.number(1);
        self.mark(SIZES);
        self.number(packed);
        self.mark(END);
        self.mark(BLOCKS);
        self.mark(BLOCK);
        self.number(1);
        // Not in another place; one stage, with properties, whose name measures one byte.
        self.0
            .extend([0, 1, 0x21, LZMA2, 1, CONFIG.dict_prop_byte()]);
        self.mark(BLOCK_SIZES);
        self.number(size);
        if let Some(checksum) = checksum {
            self.mark(CHECKSUMS);
            self.0.push(1);
            self.0.extend(checksum.to_le_bytes());
        }
        self.mark(END);
    }
}

fn bits(all: impl Iterator<Item = bool>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (index, bit) in all.enumerate() {
        if index % 8 == 0 {
            bytes.push(0);
        }
        *bytes.last_mut().unwrap() |= (bit as u8) << (7 - index % 8);
    }
    bytes
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl Writer {
    pub fn new() -> Self {
        Self {
            files: Vec::new(),
            packer: Packer::new(),
        }
    }

    /// Another file, or folder. What is written next belongs to it.
    pub fn start(&mut self, name: &str, is_folder: bool, about: About) {
        self.files.push(File {
            name: name.into(),
            is_folder,
            about,
            size: 0,
            checksum: !0,
        });
    }

    /// Hands what is ready to `target`, which has to put it after the previous one.
    pub fn write<E: From<Error>>(
        &mut self,
        data: &[u8],
        target: &mut dyn FnMut(&[u8]) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        if let Some(file) = self.files.last_mut() {
            file.size += data.len() as u64;
            file.checksum = crc32(file.checksum, data);
        }
        self.packer.write(data, target)
    }

    /// Writes what is missing and returns what goes at the start.
    pub fn finish<E: From<Error>>(
        mut self,
        target: &mut dyn FnMut(&[u8]) -> core::result::Result<(), E>,
    ) -> core::result::Result<[u8; START], E> {
        if self.files.iter().any(|file| file.size > 0) {
            self.packer.finish(target)?;
        }
        let mut position = self.packer.size;
        let mut index = self.index();
        // The names repeat a lot. If there are few, it would take up more.
        let mut packer = Packer::new();
        let mut packed = Vec::new();
        let mut keep = |bytes: &[u8]| -> Result {
            packed.extend_from_slice(bytes);
            Ok(())
        };
        packer.write(&index, &mut keep)?;
        packer.finish(&mut keep)?;
        if packed.len() + 32 < index.len() {
            target(&packed)?;
            let checksum = !crc32(!0, &index);
            let mut short = Index::default();
            short.mark(COMPRESSED_HEADER);
            short.block(position, packer.size, index.len() as u64, Some(checksum));
            short.mark(END);
            position += packer.size;
            index = short.0;
        }
        target(&index)?;

        let mut start = [0; START];
        start[..6].copy_from_slice(SIGNATURE);
        // The version of the format.
        start[6..8].copy_from_slice(&[0, 4]);
        start[12..20].copy_from_slice(&position.to_le_bytes());
        start[20..28].copy_from_slice(&(index.len() as u64).to_le_bytes());
        start[28..32].copy_from_slice(&(!crc32(!0, &index)).to_le_bytes());
        let checksum = !crc32(!0, &start[12..]);
        start[8..12].copy_from_slice(&checksum.to_le_bytes());
        Ok(start)
    }

    fn index(&self) -> Vec<u8> {
        let full = || self.files.iter().filter(|file| file.size > 0);
        let empty = || self.files.iter().filter(|file| file.size == 0);
        let mut index = Index::default();
        index.mark(HEADER);
        if full().next().is_some() {
            index.mark(STREAMS);
            let size = full().map(|file| file.size).sum();
            index.block(0, self.packer.size, size, None);
            index.mark(CONTENTS);
            index.mark(COUNTS);
            index.number(full().count() as u64);
            index.mark(SIZES);
            // That of the last one is known.
            for file in full().take(full().count() - 1) {
                index.number(file.size);
            }
            index.mark(CHECKSUMS);
            index.0.push(1);
            for file in full() {
                index.0.extend((!file.checksum).to_le_bytes());
            }
            index.mark(END);
            index.mark(END);
        }
        index.mark(FILES);
        index.number(self.files.len() as u64);
        if empty().next().is_some() {
            index.piece(EMPTY, &bits(self.files.iter().map(|file| file.size == 0)));
            index.piece(EMPTY_FILES, &bits(empty().map(|file| !file.is_folder)));
        }
        // Zero is that the data goes here and not in another place.
        let mut names = alloc::vec![0];
        for file in &self.files {
            let units = file.name.encode_utf16().chain([0]);
            names.extend(units.flat_map(u16::to_le_bytes));
        }
        index.piece(NAMES, &names);
        let known = || self.files.iter().filter_map(|file| file.about.time);
        if known().next().is_some() {
            let mut times = Vec::new();
            match known().count() == self.files.len() {
                true => times.push(1),
                false => {
                    times.push(0);
                    times.extend(bits(self.files.iter().map(|f| f.about.time.is_some())));
                }
            }
            times.push(0);
            times.extend(known().flat_map(u64::to_le_bytes));
            index.piece(TIMES, &times);
        }
        let mut attributes = alloc::vec![1, 0];
        let all = self.files.iter().map(|file| file.about.attributes);
        attributes.extend(all.flat_map(u32::to_le_bytes));
        index.piece(ATTRIBUTES, &attributes);
        index.mark(END);
        index.mark(END);
        index.0
    }
}
