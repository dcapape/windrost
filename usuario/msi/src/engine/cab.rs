//! `.cab` files, as Microsoft describes them in [MS-CAB]. They are read from start to end: to
//! extract a file, the ones before it have to be decompressed.

use lzxd::{Lzxd, WindowSize};
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};

/// A stored file, and which part of the decompressed data of its folder it is in.
#[allow(dead_code)] // `cabinet.dll` also uses this file, and each one looks at different things.
pub struct Entry {
    pub name: String,
    /// As it is in the file, in whichever encoding.
    pub stored_name: Vec<u8>,
    pub size: u32,
    /// As in FAT.
    pub date: u16,
    pub time: u16,
    pub attributes: u16,
    start: u32,
    folder: u16,
}

/// Files that are compressed together.
struct Folder {
    offset: u32,
    blocks: u16,
    method: u16,
}

pub struct Cabinet<R> {
    source: R,
    folders: Vec<Folder>,
    pub entries: Vec<Entry>,
    /// What each block carries without its purpose being known.
    reserved: u8,
}

fn wrong(text: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, text)
}

fn short(source: &mut impl Read) -> io::Result<u16> {
    let mut data = [0; 2];
    source.read_exact(&mut data)?;
    Ok(u16::from_le_bytes(data))
}

fn long(source: &mut impl Read) -> io::Result<u32> {
    let mut data = [0; 4];
    source.read_exact(&mut data)?;
    Ok(u32::from_le_bytes(data))
}

fn until_null(source: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    loop {
        let mut byte = [0];
        source.read_exact(&mut byte)?;
        match byte[0] {
            0 => return Ok(text),
            byte if text.len() < 256 => text.push(byte),
            _ => return Err(wrong("un nombre del .cab no acaba")),
        }
    }
}

impl<R: Read + Seek> Cabinet<R> {
    pub fn open(source: R) -> io::Result<Self> {
        const HAS_PREVIOUS: u16 = 1;
        const HAS_NEXT: u16 = 2;
        const HAS_RESERVED: u16 = 4;
        // The header is many small reads.
        let mut source = io::BufReader::new(source);
        let from = &mut source;
        let mut mark = [0; 4];
        from.read_exact(&mut mark)?;
        if mark != *b"MSCF" {
            return Err(wrong("no es un .cab"));
        }
        from.seek(SeekFrom::Start(16))?;
        let files_at = long(from)?;
        from.seek(SeekFrom::Start(26))?;
        let (folder_count, file_count, flags) = (short(from)?, short(from)?, short(from)?);
        from.seek(SeekFrom::Start(36))?;
        let (mut reserved_folder, mut reserved) = (0, 0);
        if flags & HAS_RESERVED != 0 {
            let header = short(from)?;
            let mut sizes = [0; 2];
            from.read_exact(&mut sizes)?;
            [reserved_folder, reserved] = sizes;
            from.seek_relative(header.into())?;
        }
        for flag in [HAS_PREVIOUS, HAS_NEXT] {
            if flags & flag != 0 {
                // The name of the file and that of the disk.
                until_null(from)?;
                until_null(from)?;
            }
        }
        let mut folders = Vec::new();
        for _ in 0..folder_count {
            folders.push(Folder {
                offset: long(from)?,
                blocks: short(from)?,
                method: short(from)?,
            });
            from.seek_relative(reserved_folder.into())?;
        }
        from.seek(SeekFrom::Start(files_at.into()))?;
        let mut entries = Vec::new();
        for _ in 0..file_count {
            let (size, start, folder) = (long(from)?, long(from)?, short(from)?);
            let (date, time, attributes) = (short(from)?, short(from)?, short(from)?);
            let name = until_null(from)?;
            entries.push(Entry {
                name: String::from_utf8_lossy(&name).into_owned(),
                stored_name: name,
                date,
                time,
                attributes,
                size,
                start,
                folder,
            });
        }
        Ok(Self {
            source: source.into_inner(),
            folders,
            entries,
            reserved,
        })
    }

    /// Extracts the files for which `open` gives somewhere to write them.
    pub fn extract<W: Write>(
        &mut self,
        mut open: impl FnMut(&Entry) -> io::Result<Option<W>>,
        mut progress: impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        if self
            .entries
            .iter()
            .any(|e| usize::from(e.folder) >= self.folders.len())
        {
            return Err(wrong("el .cab sigue en otro, y no se admite"));
        }
        for (index, folder) in self.folders.iter().enumerate() {
            let mut entries: Vec<_> = self.entries.iter().collect();
            entries.retain(|entry| usize::from(entry.folder) == index);
            entries.sort_by_key(|entry| (entry.start, entry.size));
            self.source.seek(SeekFrom::Start(folder.offset.into()))?;
            let mut blocks = Blocks {
                source: io::BufReader::with_capacity(1 << 16, &mut self.source),
                left: folder.blocks,
                reserved: self.reserved,
                method: Method::new(folder.method)?,
                data: Vec::new(),
                used: 0,
                at: 0,
            };
            // Identical files may be stored only once.
            for same in entries.chunk_by(|a, b| (a.start, a.size) == (b.start, b.size)) {
                let mut targets = Targets(Vec::new());
                for entry in same {
                    targets.0.extend(open(entry)?);
                }
                if targets.0.is_empty() {
                    continue;
                }
                let start = u64::from(same[0].start);
                blocks.copy(start, &mut io::sink(), &mut |_| Ok(()))?;
                let end = start + u64::from(same[0].size);
                blocks.copy(end, &mut targets, &mut progress)?;
                targets.flush()?;
            }
        }
        Ok(())
    }
}

/// Several places in which to write the same thing.
struct Targets<W>(Vec<W>);

impl<W: Write> Write for Targets<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        for target in &mut self.0 {
            target.write_all(data)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.iter_mut().try_for_each(W::flush)
    }
}

enum Method {
    Stored,
    /// Each block is a whole `deflate` that can use the data of the previous one.
    Deflate(Box<DecompressorOxide>),
    Lzx(Box<Lzxd>),
}

impl Method {
    fn new(method: u16) -> io::Result<Self> {
        Ok(match method & 0xF {
            0 => Self::Stored,
            1 => Self::Deflate(Box::default()),
            3 => Self::Lzx(Box::new(Lzxd::new(match method >> 8 {
                15 => WindowSize::KB32,
                16 => WindowSize::KB64,
                17 => WindowSize::KB128,
                18 => WindowSize::KB256,
                19 => WindowSize::KB512,
                20 => WindowSize::MB1,
                21 => WindowSize::MB2,
                _ => return Err(wrong("compresión LZX desconocida")),
            }))),
            _ => return Err(wrong("el .cab usa una compresión que no se admite")),
        })
    }
}

/// The decompressed data of a folder, block by block.
struct Blocks<R> {
    source: R,
    left: u16,
    reserved: u8,
    method: Method,
    data: Vec<u8>,
    /// What has already been given out of `data`, and of the whole folder.
    used: usize,
    at: u64,
}

impl<R: Read> Blocks<R> {
    /// Copies what there is up to `end`.
    fn copy(
        &mut self,
        end: u64,
        target: &mut impl Write,
        progress: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        if end < self.at {
            return Err(wrong("los archivos del .cab se pisan"));
        }
        while self.at < end {
            if self.used == self.data.len() {
                self.next()?;
            }
            let rest = &self.data[self.used..];
            let count = rest
                .len()
                .min((end - self.at).try_into().unwrap_or(usize::MAX));
            target.write_all(&rest[..count])?;
            self.used += count;
            self.at += count as u64;
            progress(count as u64)?;
        }
        Ok(())
    }

    fn next(&mut self) -> io::Result<()> {
        self.left = self
            .left
            .checked_sub(1)
            .ok_or_else(|| wrong("al .cab le falta el final"))?;
        let sum = long(&mut self.source)?;
        let (packed, whole) = (short(&mut self.source)?, short(&mut self.source)?);
        let mut data = vec![0; usize::from(self.reserved) + usize::from(packed)];
        self.source.read_exact(&mut data)?;
        let sizes = u32::from(packed) | u32::from(whole) << 16;
        // Without a checksum, it is not checked.
        if sum != 0 && checksum(&data) ^ sizes != sum {
            return Err(wrong("el .cab está dañado"));
        }
        let data = &mut data[usize::from(self.reserved)..];
        let whole = usize::from(whole);
        match &mut self.method {
            Method::Stored => self.data = data.to_vec(),
            Method::Deflate(state) => {
                let Some(data) = data.strip_prefix(b"CK") else {
                    return Err(wrong("un bloque del .cab está dañado"));
                };
                // In front goes the data of the previous block, from which it is copied.
                let before = std::mem::take(&mut self.data);
                let start = before.len();
                let mut both = before;
                both.resize(start + whole, 0);
                **state = DecompressorOxide::new();
                let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
                let (_, _, count) = decompress(state, data, &mut both, start, flags);
                if count != whole {
                    return Err(wrong("un bloque del .cab está dañado"));
                }
                both.drain(..start);
                self.data = both;
            }
            Method::Lzx(state) => {
                let done = state.decompress_next(data, whole);
                let done = done.map_err(|error| wrong(&error.to_string()))?;
                self.data.clear();
                self.data.extend(done);
            }
        }
        if self.data.len() != whole {
            return Err(wrong("un bloque del .cab está dañado"));
        }
        self.used = 0;
        Ok(())
    }
}

fn checksum(data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<4>();
    let sum = words
        .iter()
        .fold(0, |sum, word| sum ^ u32::from_le_bytes(*word));
    // The leftover ones go in reverse.
    sum ^ rest
        .iter()
        .fold(0, |last, &byte| last << 8 | u32::from(byte))
}
