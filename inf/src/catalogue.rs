//! The index of a catalogue of drivers that is published on the Internet: which package has the driver of
//! each device. It is a text, with a line for each device that each package knows:
//!
//! `PCI\VEN_1234&DEV_11E8 | 12/31/2026 | 1.2.3.4 | 10240 | (its SHA-256) | https://…/package.zip`
//!
//! Whoever looks for a driver downloads all of it and looks here, so nobody is told what the computer has.

use crate::{Inf, System};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The first line. With another number, it would have to be read in another way.
const HEADER: &str = "windrost-drivers 1";

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    /// Of hardware, or a compatible one.
    pub id: String,
    /// `mm/dd/yyyy`, as in the `.inf`.
    pub date: String,
    pub version: String,
    /// Of the package, which is a ZIP.
    pub size: u64,
    pub hash: [u8; 32],
    pub address: String,
}

impl Entry {
    fn read(line: &str) -> Option<Self> {
        let mut fields = line.split(" | ").map(str::trim);
        let mut next = || fields.next().filter(|field| !field.is_empty());
        let entry = Self {
            id: next()?.into(),
            date: next()?.into(),
            version: next()?.into(),
            size: next()?.parse().ok()?,
            hash: read_hash(next()?)?,
            address: next()?.into(),
        };
        Some(entry)
    }

    pub fn write(&self) -> String {
        let hash: String = self.hash.iter().map(|byte| format!("{byte:02x}")).collect();
        format!(
            "{} | {} | {} | {} | {hash} | {}",
            self.id, self.date, self.version, self.size, self.address
        )
    }

    /// The greater, the newer. As Windows does, the date comes before the version.
    fn age(&self) -> ([u32; 3], [u32; 4]) {
        let mut date = self.date.split(['/', '-']).map(number);
        let mut next = || date.next().unwrap_or(0);
        let (month, day, year) = (next(), next(), next());
        ([year, month, day], self.numbers())
    }

    /// The parts of the version.
    pub fn numbers(&self) -> [u32; 4] {
        numbers(&self.version)
    }
}

/// The parts of a version, with zeros for those that it does not have.
pub fn numbers(version: &str) -> [u32; 4] {
    let mut all = [0; 4];
    for (one, text) in all.iter_mut().zip(version.split('.')) {
        *one = number(text);
    }
    all
}

fn number(text: &str) -> u32 {
    text.trim().parse().unwrap_or(0)
}

pub fn read_hash(text: &str) -> Option<[u8; 32]> {
    let mut hash = [0; 32];
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if pairs.len() != hash.len() || !rest.is_empty() {
        return None;
    }
    for (byte, pair) in hash.iter_mut().zip(pairs) {
        let digit = |one: u8| char::from(one).to_digit(16);
        *byte = (digit(pair[0])? << 4 | digit(pair[1])?) as u8;
    }
    Some(hash)
}

/// `None` if it is not an index. The lines that are not understood are left out.
pub fn read(text: &str) -> Option<Vec<Entry>> {
    let mut lines = text.trim_start_matches('\u{FEFF}').lines().map(str::trim);
    if lines.next() != Some(HEADER) {
        return None;
    }
    Some(lines.filter_map(Entry::read).collect())
}

pub fn write(entries: &[Entry]) -> String {
    let lines = entries.iter().map(Entry::write);
    let all = core::iter::once(String::from(HEADER)).chain(lines);
    all.map(|line| line + "\n").collect()
}

/// The best one for a device, whose IDs go from the most exact one to the least. Among those of the same
/// ID, the newest.
pub fn best<'a>(entries: &'a [Entry], ids: &[String]) -> Option<&'a Entry> {
    ids.iter().find_map(|id| {
        let same = entries.iter().filter(|one| one.id.eq_ignore_ascii_case(id));
        same.max_by_key(|one| one.age())
    })
}

/// The lines of a package, by one of its `.inf` files.
pub fn entries_of(
    inf: &Inf,
    system: System,
    size: u64,
    hash: [u8; 32],
    address: &str,
) -> Vec<Entry> {
    let (date, version) = inf.version();
    let mut ids: Vec<String> = Vec::new();
    for id in inf.models(system).into_iter().flat_map(|model| model.ids) {
        if !ids.iter().any(|one| one.eq_ignore_ascii_case(&id)) {
            ids.push(id);
        }
    }
    let entry = |id| Entry {
        id,
        date: date.into(),
        version: version.into(),
        size,
        hash,
        address: address.into(),
    };
    ids.into_iter().map(entry).collect()
}
