//! The files that the card needs. Nothing in them is believed until it is checked.

use crate::{Failure, Result};
use alloc::format;
use alloc::vec::Vec;

/// The program of a card of PCI Express, that goes to its memory as it is.
pub(crate) struct Program<'a> {
    pub data: &'a [u8],
    /// Its first instruction, which also has to be put where the processor begins.
    pub start: u32,
    /// How much memory it says that the chip has, if it says so.
    pub size: Option<u32>,
}

impl<'a> Program<'a> {
    pub fn read<E>(data: &'a [u8]) -> Result<Self, E> {
        /// Where some say how much memory there is for them.
        const SIZE: usize = 0x6C;
        const SAYS_SIZE: &[u8; 4] = b"RAMS";
        /// They end with a text that says which one it is: without it, the file has been cut.
        const NAME: &[u8] = b"FWID";
        const END: usize = 64;
        let word = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
        let end = data.len().checked_sub(END).ok_or(Failure::File)?;
        if data.len() < 0x1000 || !data[end..].windows(NAME.len()).any(|one| one == NAME) {
            return Err(Failure::File);
        }
        let says = data[SIZE..].starts_with(SAYS_SIZE);
        Ok(Self {
            data,
            start: word(0).ok_or(Failure::File)?,
            size: says.then(|| word(SIZE + 4)).flatten(),
        })
    }
}

/// The limits of each country.
pub(crate) fn check_limits<E>(data: &[u8]) -> Result<(), E> {
    const MOST: usize = 1 << 20;
    match data.starts_with(b"BLOB") && data.len() <= MOST {
        true => Ok(()),
        false => Err(Failure::File),
    }
}

/// What the maker of the board has written of it, as the chip wants it: the texts one after another, and
/// at the end how long they are.
#[derive(Debug, PartialEq)]
pub(crate) struct Settings(pub Vec<u8>);

impl Settings {
    const MOST: usize = 64_000;

    /// Some files have the settings of several cards, and of those only the ones of the place where this
    /// one is are wanted.
    pub fn read(file: &[u8], segment: u32, bus: u32) -> Option<Self> {
        let mut all: Vec<&[u8]> = Vec::new();
        for line in file.split(|byte| matches!(byte, b'\n' | 0)) {
            all.extend(setting(line));
        }
        let is_of = |one: &&[u8], name: &[u8]| one.starts_with(name);
        if all.iter().any(|one| is_of(one, b"devpath")) {
            let paths = ["pci", "pcie"].map(|kind| format!("={kind}/{segment}/{bus}"));
            let own = all.iter().find_map(|one| {
                let (number, path) = one.strip_prefix(b"devpath")?.split_first()?;
                let is_own = paths.iter().any(|own| is_path(path, own.as_bytes()));
                is_own.then_some(*number)
            })?;
            let prefix = [own, b':'];
            all = all
                .iter()
                .filter_map(|one| one.strip_prefix(&prefix))
                .collect();
        } else if all.iter().any(|one| is_of(one, b"pcie/")) {
            let prefix = format!("pcie/{segment}/{bus}/");
            let own = |one: &&'_ [u8]| one.starts_with(prefix.as_bytes());
            all.retain(own);
            for one in &mut all {
                *one = &one[prefix.len()..];
            }
        }
        if all.is_empty() {
            return None;
        }
        // Without it the program does not start.
        if !all.iter().any(|one| is_of(one, b"boardrev")) {
            all.push(b"boardrev=0xff");
        }
        let mut data = Vec::new();
        for one in all {
            data.extend(one);
            data.push(0);
        }
        if data.len() >= Self::MOST {
            return None;
        }
        data.resize((data.len() + 1).next_multiple_of(4), 0);
        let words = (data.len() / 4) as u32;
        data.extend((!words << 16 | words).to_le_bytes());
        Some(Self(data))
    }
}

/// Whether it is that path and not one that begins the same.
fn is_path(path: &[u8], own: &[u8]) -> bool {
    let rest = path.strip_prefix(own);
    rest.is_some_and(|rest| !rest.first().is_some_and(u8::is_ascii_digit))
}

/// The setting that there is in a line, if there is one.
fn setting(line: &[u8]) -> Option<&[u8]> {
    let is_text = |byte: &u8| (0x20..0x7F).contains(byte) && *byte != b'#';
    let start = line
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t' | b'\r'))?;
    let line = &line[start..];
    let size = line.iter().position(|byte| !is_text(byte));
    let line = &line[..size.unwrap_or(line.len())];
    let name = &line[..line.iter().position(|byte| *byte == b'=')?];
    // This one is for the tools of the maker.
    let is_right = !name.is_empty() && !name.contains(&b' ') && !name.starts_with(b"RAW1");
    is_right.then_some(line)
}
