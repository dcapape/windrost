//! Qué necesita un programa y no está: lee las importaciones de un ejecutable.

use crate::system::{self, Symbol};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

struct Image<'a>(&'a [u8]);

impl Image<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(*self.0.get(at..)?.first_chunk()?))
    }

    fn u32(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(*self.0.get(at..)?.first_chunk()?))
    }

    fn u64(&self, at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(*self.0.get(at..)?.first_chunk()?))
    }

    fn header(&self) -> Option<usize> {
        let header = self.u32(0x3C)? as usize;
        self.0
            .get(header..)?
            .starts_with(b"PE\0\0")
            .then_some(header)
    }

    /// Posición en el archivo de una dirección relativa a la imagen.
    fn offset(&self, address: u32) -> Option<usize> {
        let header = self.header()?;
        let sections = header + 24 + self.u16(header + 20)? as usize;
        (0..self.u16(header + 6)? as usize).find_map(|index| {
            let section = sections + 40 * index;
            let (start, size) = (self.u32(section + 12)?, self.u32(section + 16)?);
            let inside = address.checked_sub(start).filter(|inside| *inside < size)?;
            Some((self.u32(section + 20)? + inside) as usize)
        })
    }

    fn text(&self, at: usize) -> Option<&str> {
        let data = self.0.get(at..)?;
        core::str::from_utf8(&data[..data.iter().position(|&c| c == 0)?]).ok()
    }
}

/// Está comprimido con UPX, que esconde casi todo lo que pide.
pub fn is_packed(data: &[u8]) -> bool {
    let image = Image(data);
    let name = || {
        let header = image.header()?;
        let sections = header + 24 + image.u16(header + 20)? as usize;
        data.get(sections..)?.first_chunk::<4>()
    };
    name() == Some(b"UPX0")
}

/// Es un programa de Windows de 64 bits.
pub fn is_program(data: &[u8]) -> bool {
    const AMD64: u16 = 0x8664;
    let image = Image(data);
    let machine = image.header().and_then(|header| image.u16(header + 4));
    machine == Some(AMD64)
}

/// DLL y funciones que pide el programa y este sistema no tiene. `folder` es la
/// carpeta de la app, que puede traer DLL propias.
pub fn missing(data: &[u8], folder: &str) -> Option<Vec<String>> {
    const IMPORT_ENTRY: usize = 24 + 112 + 8;
    const BY_NUMBER: u64 = 1 << 63;
    let image = Image(data);
    let mut missing: Vec<String> = Vec::new();
    let table = image.u32(image.header()? + IMPORT_ENTRY)?;
    if table == 0 {
        return Some(missing);
    }
    let mut at = image.offset(table)?;
    while image.u32(at + 12)? != 0 {
        let library = image.text(image.offset(image.u32(at + 12)?)?)?;
        let names = match image.u32(at)? {
            0 => image.u32(at + 16)?,
            names => names,
        };
        at += 20;
        if system::exists(&alloc::format!("{folder}\\{library}")) {
            continue;
        }
        let Some(module) = system::library(library) else {
            if !missing
                .iter()
                .any(|known| known.eq_ignore_ascii_case(library))
            {
                missing.push(library.to_string());
            }
            continue;
        };
        let mut name = image.offset(names)?;
        loop {
            let value = image.u64(name)?;
            name += 8;
            let symbol = match value {
                0 => break,
                value if value & BY_NUMBER != 0 => Symbol::Number(value as u16),
                // Delante del nombre va una pista de dos bytes.
                value => Symbol::Name(image.text(image.offset(value as u32)? + 2)?),
            };
            if !system::has_symbol(module, &symbol) {
                missing.push(match symbol {
                    Symbol::Name(name) => name.to_string(),
                    Symbol::Number(number) => alloc::format!("{library} n.º {number}"),
                });
            }
        }
    }
    Some(missing)
}
