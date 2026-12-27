//! Lector de archivos ZIP, sin cifrado ni ZIP64.

use crate::Result;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress};

const END: &[u8] = b"PK\x05\x06";
const END_SIZE: usize = 22;
const ENTRY: &[u8] = b"PK\x01\x02";
const LOCAL: &[u8] = b"PK\x03\x04";
/// Lo que se descomprime de cada vez. Debe ser una potencia de dos de 32 KiB o más.
const WINDOW: usize = 1 << 20;

pub struct Entry {
    /// Ruta relativa, ya comprobada, con `\`.
    pub path: String,
    pub is_folder: bool,
    pub size: usize,
    compressed: usize,
    method: u16,
    checksum: u32,
    offset: usize,
}

fn u16_at(data: &[u8], at: usize) -> Result<usize> {
    let bytes = data.get(at..).and_then(<[u8]>::first_chunk);
    Ok(u16::from_le_bytes(*bytes.ok_or("el ZIP está cortado")?) as usize)
}

fn u32_at(data: &[u8], at: usize) -> Result<usize> {
    let bytes = data.get(at..).and_then(<[u8]>::first_chunk);
    Ok(u32::from_le_bytes(*bytes.ok_or("el ZIP está cortado")?) as usize)
}

fn part(data: &[u8], at: usize, size: usize) -> Result<&[u8]> {
    let end = at.checked_add(size).ok_or("el ZIP está dañado")?;
    Ok(data.get(at..end).ok_or("el ZIP está cortado")?)
}

/// Una ruta que se saliera de la carpeta podría sustituir archivos del sistema.
pub fn safe_path(name: &str) -> Option<String> {
    let path = name.replace('/', "\\");
    let path = path.trim_end_matches('\\');
    let valid = |part: &str| {
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c < ' ' || ":*?\"<>|".contains(c))
    };
    path.split('\\').all(valid).then(|| path.to_string())
}

pub fn entries(data: &[u8]) -> Result<Vec<Entry>> {
    // El índice está al final, detrás de un comentario de longitud variable.
    let last = data.len().checked_sub(END_SIZE).ok_or("no es un ZIP")?;
    let first = last.saturating_sub(u16::MAX as usize);
    let end = (first..=last)
        .rev()
        .find(|&at| data[at..].starts_with(END))
        .ok_or("no es un ZIP")?;
    let count = u16_at(data, end + 10)?;
    let mut at = u32_at(data, end + 16)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let header = part(data, at, 46)?;
        if !header.starts_with(ENTRY) {
            return Err("el índice del ZIP está dañado".into());
        }
        if u16_at(header, 8)? & 1 != 0 {
            return Err("el ZIP está cifrado".into());
        }
        let name_size = u16_at(header, 28)?;
        let name = String::from_utf8_lossy(part(data, at + 46, name_size)?);
        let path = safe_path(&name)
            .ok_or_else(|| alloc::format!("el ZIP lleva una ruta no válida: {name}"))?;
        entries.push(Entry {
            path,
            is_folder: name.ends_with(['/', '\\']),
            method: u16_at(header, 10)? as u16,
            checksum: u32_at(header, 16)? as u32,
            compressed: u32_at(header, 20)?,
            size: u32_at(header, 24)?,
            offset: u32_at(header, 42)?,
        });
        at += 46 + name_size + u16_at(header, 30)? + u16_at(header, 32)?;
    }
    Ok(entries)
}

impl Entry {
    /// Descomprime el archivo y lo va entregando a trozos: entero podría no caber en
    /// la memoria.
    pub fn extract(&self, data: &[u8], mut write: impl FnMut(&[u8]) -> Result) -> Result {
        const STORED: u16 = 0;
        const DEFLATED: u16 = 8;
        let header = part(data, self.offset, 30)?;
        if !header.starts_with(LOCAL) {
            return Err("el ZIP está dañado".into());
        }
        let start = self.offset + 30 + u16_at(header, 26)? + u16_at(header, 28)?;
        let packed = part(data, start, self.compressed)?;
        let damaged = || alloc::format!("{} está dañado dentro del ZIP", self.path);
        let (mut size, mut checksum) = (0, !0);
        let mut deliver = |content: &[u8]| {
            size += content.len();
            if size > self.size {
                return Err(damaged().into());
            }
            checksum = crc32(checksum, content);
            write(content)
        };
        match self.method {
            STORED => packed.chunks(WINDOW).try_for_each(&mut deliver)?,
            DEFLATED => {
                inflate(packed, &mut deliver)?.ok_or_else(damaged)?;
            }
            other => return Err(alloc::format!("compresión {other} no admitida").into()),
        }
        if size != self.size || !checksum != self.checksum {
            return Err(damaged().into());
        }
        Ok(())
    }
}

/// Descomprime unos datos y los va entregando a trozos. Dice cuántos ha usado, o nada si están
/// dañados.
pub fn inflate(packed: &[u8], mut deliver: impl FnMut(&[u8]) -> Result) -> Result<Option<usize>> {
    let mut state = Box::new(DecompressorOxide::new());
    let mut window = crate::reserve(WINDOW)?;
    window.resize(WINDOW, 0);
    let (mut used, mut at) = (0, 0);
    loop {
        let (status, read, written) = decompress(&mut state, &packed[used..], &mut window, at, 0);
        used += read;
        deliver(&window[at..at + written])?;
        // La ventana es circular: lo siguiente puede repetir lo ya escrito.
        at = (at + written) % WINDOW;
        match status {
            TINFLStatus::Done => return Ok(Some(used)),
            TINFLStatus::HasMoreOutput => {}
            _ => return Ok(None),
        }
    }
}

/// Añade unos datos a la suma, que empieza en `!0` y al final se invierte.
pub fn crc32(sum: u32, data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = value >> 1 ^ if value & 1 != 0 { 0xEDB8_8320 } else { 0 };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    data.iter().fold(sum, |sum, &byte| {
        TABLE[(sum as u8 ^ byte) as usize] ^ sum >> 8
    })
}
