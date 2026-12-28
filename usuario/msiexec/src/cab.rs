//! Los archivos `.cab`, como los describe Microsoft en [MS-CAB]. Se leen de principio a fin:
//! para sacar un archivo hay que descomprimir los de delante.

use lzxd::{Lzxd, WindowSize};
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};

/// Un archivo guardado, y en qué parte de lo descomprimido de su carpeta está.
pub struct Entry {
    pub name: String,
    pub size: u32,
    start: u32,
    folder: u16,
}

/// Archivos que se comprimen juntos.
struct Folder {
    offset: u32,
    blocks: u16,
    method: u16,
}

pub struct Cabinet<R> {
    source: R,
    folders: Vec<Folder>,
    pub entries: Vec<Entry>,
    /// Lo que lleva cada bloque sin que se sepa para qué.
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
        // La cabecera son muchas lecturas pequeñas.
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
                // El nombre del archivo y el del disco.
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
            // La fecha, la hora y los atributos.
            from.seek_relative(6)?;
            let name = until_null(from)?;
            entries.push(Entry {
                name: String::from_utf8_lossy(&name).into_owned(),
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

    /// Saca los archivos para los que `open` da dónde escribirlos.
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
            // Los archivos iguales pueden estar guardados una sola vez.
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

/// Varios sitios donde escribir lo mismo.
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
    /// Cada bloque es un `deflate` entero que puede usar lo del anterior.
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

/// Lo descomprimido de una carpeta, bloque a bloque.
struct Blocks<R> {
    source: R,
    left: u16,
    reserved: u8,
    method: Method,
    data: Vec<u8>,
    /// Lo que ya se ha dado de `data`, y de la carpeta entera.
    used: usize,
    at: u64,
}

impl<R: Read> Blocks<R> {
    /// Copia lo que hay hasta `end`.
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
        // Sin suma, no se comprueba.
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
                // Delante va lo del bloque anterior, de donde se copia.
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
    // Los que sobran van al revés.
    sum ^ rest
        .iter()
        .fold(0, |last, &byte| last << 8 | u32::from(byte))
}
