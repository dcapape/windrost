//! Qué necesita un programa y no está: lee las importaciones de un ejecutable.

use crate::system::{self, Symbol};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::libraries::STAND_INS;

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

/// Una DLL que pide el programa, y lo que este sistema no tiene de ella.
pub struct Missing {
    pub library: String,
    /// Falta entera.
    pub absent: bool,
    /// No la pide al arrancar, sino cuando va a usarla. Si entonces falta, suele cerrarse.
    pub late: bool,
    pub symbols: Vec<String>,
}

/// Cómo es una de las tablas de DLL de un programa.
struct Imports {
    /// Dónde dice la cabecera dónde está.
    entry: usize,
    /// Lo que ocupa cada DLL, y dónde lleva su nombre y sus dos listas de funciones.
    size: usize,
    library: usize,
    names: usize,
    addresses: usize,
}

const DIRECTORIES: usize = 24 + 112;

const AT_START: Imports = Imports {
    entry: DIRECTORIES + 8,
    size: 20,
    library: 12,
    names: 0,
    addresses: 16,
};

const LATE: Imports = Imports {
    entry: DIRECTORIES + 13 * 8,
    size: 32,
    library: 4,
    names: 16,
    addresses: 12,
};

/// DLL y funciones que pide el programa y este sistema no tiene. `folder` es la
/// carpeta de la app, que puede traer DLL propias.
pub fn missing(data: &[u8], folder: &str) -> Option<Vec<Missing>> {
    let image = Image(data);
    let mut missing = Vec::new();
    check(&image, folder, &AT_START, &mut missing)?;
    check(&image, folder, &LATE, &mut missing)?;
    Some(missing)
}

fn check(image: &Image, folder: &str, imports: &Imports, missing: &mut Vec<Missing>) -> Option<()> {
    const BY_NUMBER: u64 = 1 << 63;
    let late = imports.entry == LATE.entry;
    let table = image.u32(image.header()? + imports.entry)?;
    if table == 0 {
        return Some(());
    }
    let mut at = image.offset(table)?;
    while image.u32(at + imports.library)? != 0 {
        let library = image.text(image.offset(image.u32(at + imports.library)?)?)?;
        let names = match image.u32(at + imports.names)? {
            0 => image.u32(at + imports.addresses)?,
            names => names,
        };
        at += imports.size;
        if system::exists(&alloc::format!("{folder}\\{library}")) {
            continue;
        }
        // Si la DLL no está, puede que otra tenga sus funciones, si la pide al arrancar.
        let module = system::library(library).or_else(|| {
            if late {
                return None;
            }
            let mut known = STAND_INS.into_iter();
            let (_, other) = known.find(|(asked, _)| asked.eq_ignore_ascii_case(library))?;
            system::library(other)
        });
        let mut symbols = Vec::new();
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
            if !module.is_some_and(|module| system::has_symbol(module, &symbol)) {
                symbols.push(match symbol {
                    Symbol::Name(name) => name.to_string(),
                    Symbol::Number(number) => alloc::format!("n.º {number}"),
                });
            }
        }
        if module.is_none() || !symbols.is_empty() {
            missing.push(Missing {
                library: library.to_string(),
                absent: module.is_none(),
                late,
                symbols,
            });
        }
    }
    Some(())
}
