//! What a program needs and is missing: reads the imports of an executable.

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

    /// Position in the file of an address relative to the image.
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

/// It is compressed with UPX, which hides almost everything it asks for.
pub fn is_packed(data: &[u8]) -> bool {
    let image = Image(data);
    let name = || {
        let header = image.header()?;
        let sections = header + 24 + image.u16(header + 20)? as usize;
        data.get(sections..)?.first_chunk::<4>()
    };
    name() == Some(b"UPX0")
}

/// It is a 64-bit Windows program.
pub fn is_program(data: &[u8]) -> bool {
    const AMD64: u16 = 0x8664;
    let image = Image(data);
    let machine = image.header().and_then(|header| image.u16(header + 4));
    machine == Some(AMD64)
}

/// It opens windows, instead of using a console.
pub fn has_windows(data: &[u8]) -> bool {
    const SUBSYSTEM: usize = 24 + 68;
    const WINDOWS: u16 = 2;
    let image = Image(data);
    let header = image.header();
    header.and_then(|header| image.u16(header + SUBSYSTEM)) == Some(WINDOWS)
}

/// A DLL the program asks for, and what this system lacks of it.
pub struct Missing {
    pub library: String,
    /// Falta entera.
    pub absent: bool,
    /// It does not ask for it on startup, but when it is about to use it. If it is missing then, it
    /// usually closes.
    pub late: bool,
    pub symbols: Vec<String>,
}

/// What one of the DLL tables of a program is like.
struct Imports {
    /// Where the header says where it is.
    entry: usize,
    /// The size of each DLL entry, and where it has its name and its two lists of functions.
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

/// DLLs and functions that the program asks for and this system does not have. `folder` is the
/// folder of the app, which may bring its own DLLs.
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
        // If the DLL is missing, another one may have its functions.
        let module = system::library(library).or_else(|| {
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
                // The name is preceded by a two-byte hint.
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
