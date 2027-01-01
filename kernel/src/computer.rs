//! What the computer says of itself, in the table that its maker leaves in memory (SMBIOS).

use crate::device::Registers;
use crate::limine;
use crate::memory::OutOfMemory;
use alloc::string::String;
use alloc::vec::Vec;

/// One of the things that the table describes.
pub struct Structure {
    pub kind: u8,
    /// With its header, which has four bytes.
    data: Vec<u8>,
    texts: Vec<String>,
}

impl Structure {
    /// The text whose number is in that byte. Empty if it has none.
    pub fn text(&self, at: usize) -> &str {
        let number = usize::from(self.data.get(at).copied().unwrap_or_default());
        let text = number.checked_sub(1).and_then(|own| self.texts.get(own));
        text.map_or("", |text| text)
    }

    pub fn texts(&self) -> &[String] {
        &self.texts
    }
}

/// What is after the header of a table of version 3 or of the previous ones: where the structures are
/// and how much they can take up.
fn place(entry: &[u8]) -> Option<(u64, usize)> {
    let number = |at: usize, size: usize| {
        let bytes = entry.get(at..at + size)?;
        Some(
            bytes
                .iter()
                .rev()
                .fold(0, |all, &one| all << 8 | u64::from(one)),
        )
    };
    if entry.starts_with(b"_SM3_") {
        Some((number(16, 8)?, number(12, 4)? as usize))
    } else if entry.starts_with(b"_SM_") {
        Some((number(24, 4)?, number(22, 2)? as usize))
    } else {
        None
    }
}

fn read(table: &[u8]) -> Vec<Structure> {
    const HEADER: usize = 4;
    const END: u8 = 127;
    let mut all = Vec::new();
    let mut rest = table;
    while let &[kind, size, ..] = rest
        && kind != END
        && usize::from(size) >= HEADER
        && let Some((data, more)) = rest.split_at_checked(size.into())
    {
        // Its texts go behind, each one with a zero, and one more at the end. If there are none, there
        // are two anyway.
        let Some(end) = more.windows(2).position(|two| two == [0, 0]) else {
            break;
        };
        let texts = more[..end].split(|&byte| byte == 0);
        let texts = texts.map(|text| String::from_utf8_lossy(text).into_owned());
        all.push(Structure {
            kind,
            data: data.into(),
            texts: texts.filter(|text| !text.is_empty()).collect(),
        });
        rest = &more[end + 2..];
    }
    all
}

/// Copies what is in a place of the physical memory, which may not be at hand.
fn copy(address: u64, size: usize) -> Result<Vec<u8>, OutOfMemory> {
    let place = Registers::map_at(address, size as u64)?;
    Ok((0..size as u64).map(|at| place.read(at)).collect())
}

/// Everything that it says, or nothing if it has no table. It is for when something starts, not for
/// asking often: what is read stays mapped.
pub fn structures() -> Vec<Structure> {
    const ENTRY: usize = 32;
    /// More than any computer has.
    const MOST: usize = 256 << 10;
    let entry = limine::computer().and_then(|address| copy(address, ENTRY).ok());
    let Some((address, size)) = entry.as_deref().and_then(place) else {
        return Vec::new();
    };
    let table = copy(address, size.min(MOST)).unwrap_or_default();
    read(&table)
}

/// Who makes the computer and what it is called, and the same of its board with its number.
#[derive(Default)]
pub struct Names {
    pub maker: String,
    pub product: String,
    pub board_maker: String,
    pub board: String,
    pub board_serial: String,
}

pub fn names(all: &[Structure]) -> Names {
    const SYSTEM: u8 = 1;
    const BOARD: u8 = 2;
    let text = |kind, at| {
        let own = all.iter().find(|one| one.kind == kind);
        own.map_or(String::new(), |one| one.text(at).into())
    };
    Names {
        maker: text(SYSTEM, 4),
        product: text(SYSTEM, 5),
        board_maker: text(BOARD, 4),
        board: text(BOARD, 5),
        board_serial: text(BOARD, 7),
    }
}
