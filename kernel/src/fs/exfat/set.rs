//! What a folder of exFAT has: each file is a set of entries of 32 bytes, with a checksum of them all.

use crate::fs::fat::{put32, u32_at};
use crate::time::{Date, UNITS_PER_SECOND};
use alloc::vec::Vec;

pub const ENTRY: usize = 32;
/// The bit of the kind of an entry that says that it is in use.
pub const IN_USE: u8 = 0x80;
/// What is not in use, but is not the end of the folder either.
pub const UNUSED: u8 = 0x05;
pub const BITMAP: u8 = 0x81;
pub const UPCASE: u8 = 0x82;
pub const LABEL: u8 = 0x83;
const FILE: u8 = 0x85;
const STREAM: u8 = 0xC0;
const NAME: u8 = 0xC1;
/// It is of whoever made it, and may have clusters.
const VENDOR: u8 = 0xE1;
/// Secondary, and whoever does not know it may ignore it.
const SECONDARY: u8 = 0x40;
const BENIGN: u8 = 0x20;

/// Units of a name in each entry.
const PER_NAME: usize = 15;
pub const MAX_NAME: usize = 255;

const CAN_HAVE_CLUSTERS: u8 = 1;
/// The clusters are one after another, and the table says nothing of them.
const CONTIGUOUS: u8 = 2;

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn put16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub fn u64_at(data: &[u8], at: usize) -> u64 {
    (u32_at(data, at + 4) as u64) << 32 | u32_at(data, at) as u64
}

pub fn put64(data: &mut [u8], at: usize, value: u64) {
    data[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// What there is at a place of a folder.
pub enum Found {
    /// A file, with that many entries.
    File(usize),
    Other,
    /// It should not be there, or its checksum is not right.
    Wrong,
    End,
}

pub fn look(data: &[u8], index: usize) -> Found {
    let Some(raw) = data.get(index * ENTRY..).filter(|raw| !raw.is_empty()) else {
        return Found::End;
    };
    match raw[0] {
        0 => Found::End,
        kind if kind & IN_USE == 0 => Found::Other,
        BITMAP | UPCASE | LABEL => Found::Other,
        FILE => {
            let count = 1 + raw[1] as usize;
            let set = raw.get(..count * ENTRY).filter(|set| is_right(set));
            set.map_or(Found::Wrong, |_| Found::File(count))
        }
        kind if kind & BENIGN != 0 => Found::Other,
        _ => Found::Wrong,
    }
}

fn is_right(set: &[u8]) -> bool {
    let entries = set.as_chunks::<ENTRY>().0;
    if entries.len() < 3 || entries[1][0] != STREAM {
        return false;
    }
    let units = entries[1][3] as usize;
    let names = units.div_ceil(PER_NAME);
    let Some((named, rest)) = entries[2..].split_at_checked(names) else {
        return false;
    };
    units > 0
        && named.iter().all(|raw| raw[0] == NAME)
        && rest
            .iter()
            .all(|raw| raw[0] & (IN_USE | SECONDARY | BENIGN) == 0xE0)
        && u16_at(set, 2) == checksum(set)
}

fn checksum(set: &[u8]) -> u16 {
    let bytes = set
        .iter()
        .enumerate()
        .filter(|(at, _)| !matches!(at, 2 | 3));
    bytes.fold(0, |sum: u16, (_, &byte)| {
        sum.rotate_right(1).wrapping_add(byte as u16)
    })
}

/// How many entries a file with that name takes.
pub fn entries_for(units: usize) -> usize {
    2 + units.div_ceil(PER_NAME)
}

/// A set, whole.
#[derive(Clone, Default)]
pub struct Set(pub Vec<u8>);

impl Set {
    pub fn new(name: &[u16], hash: u16, attributes: u8) -> Self {
        let mut set = Self(alloc::vec![0; entries_for(name.len()) * ENTRY]);
        set.0[0] = FILE;
        set.0[ENTRY] = STREAM;
        set.0[ENTRY + 1] = CAN_HAVE_CLUSTERS;
        set.0[4] = attributes;
        set.set_name(name, hash);
        set
    }

    pub fn count(&self) -> usize {
        self.0.len() / ENTRY
    }

    pub fn attributes(&self) -> u8 {
        self.0[4] & 0x37
    }

    /// The other bits stay as they are.
    pub fn set_attributes(&mut self, attributes: u8) {
        self.0[4] = self.0[4] & !0x27 | attributes & 0x27;
    }

    pub fn name(&self) -> Vec<u16> {
        let names = self.0[2 * ENTRY..].as_chunks::<ENTRY>().0.iter();
        let units = names.flat_map(|raw| raw[2..].as_chunks::<2>().0);
        let units = units.map(|&pair| u16::from_le_bytes(pair));
        units.take(self.0[ENTRY + 3] as usize).collect()
    }

    /// It has to take the same entries as the one it had. What follows the name stays.
    pub fn set_name(&mut self, name: &[u16], hash: u16) {
        let rest = self.0[(2 + name.len().div_ceil(PER_NAME)) * ENTRY..].to_vec();
        self.0.truncate(2 * ENTRY);
        self.0[ENTRY + 3] = name.len() as u8;
        put16(&mut self.0, ENTRY + 4, hash);
        for part in name.chunks(PER_NAME) {
            let mut raw = [0; ENTRY];
            raw[0] = NAME;
            for (i, &unit) in part.iter().enumerate() {
                put16(&mut raw, 2 + i * 2, unit);
            }
            self.0.extend(raw);
        }
        self.0.extend(rest);
        self.0[1] = (self.count() - 1) as u8;
    }

    /// What follows the name, which is of others.
    pub fn take_rest(&mut self, from: &Self) {
        let end = |set: &Self| entries_for(set.0[ENTRY + 3] as usize) * ENTRY;
        self.0.truncate(end(self));
        self.0.extend(&from.0[end(from)..]);
        self.0[1] = (self.count() - 1) as u8;
    }

    pub fn hash(&self) -> u16 {
        u16_at(&self.0, ENTRY + 4)
    }

    /// The first cluster, the size, up to where it has been written, and whether the clusters go one
    /// after another.
    pub fn stream(&self) -> (u32, u64, u64, bool) {
        let raw = &self.0[ENTRY..];
        let flags = raw[1];
        let first = match flags & CAN_HAVE_CLUSTERS {
            0 => 0,
            _ => u32_at(raw, 20),
        };
        (
            first,
            u64_at(raw, 24),
            u64_at(raw, 8),
            flags & CONTIGUOUS != 0,
        )
    }

    pub fn set_stream(&mut self, first: u32, size: u64, valid: u64, is_contiguous: bool) {
        let raw = &mut self.0[ENTRY..];
        raw[1] = CAN_HAVE_CLUSTERS | (is_contiguous && first != 0) as u8 * CONTIGUOUS;
        put64(raw, 8, valid);
        put32(raw, 20, first);
        put64(raw, 24, size);
    }

    /// The clusters that what follows the name has: first, bytes and whether they go one after another.
    pub fn others(&self) -> Vec<(u32, u64, bool)> {
        let entries = self.0.as_chunks::<ENTRY>().0.iter();
        let vendor = entries.filter(|raw| raw[0] == VENDOR && raw[1] & CAN_HAVE_CLUSTERS != 0);
        let places = vendor.map(|raw| (u32_at(raw, 20), u64_at(raw, 24), raw[1] & CONTIGUOUS != 0));
        places.filter(|&(first, ..)| first != 0).collect()
    }

    pub fn times(&self) -> [i64; 2] {
        [(8, 20, 22), (12, 21, 23)].map(|(at, hundredths, zone)| {
            decode_time(&self.0, at, self.0[hundredths], self.0[zone])
        })
    }

    pub fn set_times(&mut self, [created, modified]: [i64; 2]) {
        for (at, hundredths, zone, units) in [
            (8, Some(20), 22, created),
            (12, Some(21), 23, modified),
            (16, None, 24, modified),
        ] {
            let (time, rest) = encode_time(units);
            put32(&mut self.0, at, time);
            if let Some(hundredths) = hundredths {
                self.0[hundredths] = rest;
            }
            self.0[zone] = UTC;
        }
    }

    /// Ready to be written.
    pub fn sealed(&mut self) -> &[u8] {
        let sum = checksum(&self.0);
        put16(&mut self.0, 2, sum);
        &self.0
    }
}

/// The time has its zone, and it is this one.
const UTC: u8 = 0x80;
const UNITS_PER_HUNDREDTH: i64 = UNITS_PER_SECOND / 100;

/// In steps of two seconds, and the hundredths that are left.
fn encode_time(units: i64) -> (u32, u8) {
    let d = Date::from_units(units);
    if !(1980..=2107).contains(&d.year) {
        const FIRST_DAY: u32 = 1 << 21 | 1 << 16;
        return (FIRST_DAY, 0);
    }
    let date = (d.year - 1980) << 9 | d.month << 5 | d.day;
    let time = d.hour << 11 | d.minute << 5 | (d.second / 2);
    let rest = units.rem_euclid(2 * UNITS_PER_SECOND) / UNITS_PER_HUNDREDTH;
    ((date << 16 | time) as u32, rest as u8)
}

fn decode_time(set: &[u8], at: usize, hundredths: u8, zone: u8) -> i64 {
    let time = u32_at(set, at) as i64;
    let date = time >> 16;
    let units = Date {
        year: 1980 + (date >> 9),
        month: (date >> 5 & 0xF).clamp(1, 12),
        day: (date & 0x1F).max(1),
        hour: time >> 11 & 0x1F,
        minute: time >> 5 & 0x3F,
        second: (time & 0x1F) * 2,
    }
    .to_units();
    // Quarters of an hour, with a sign of seven bits.
    let quarters = match zone & UTC {
        0 => 0,
        _ => ((zone << 1) as i8 >> 1) as i64,
    };
    units + hundredths.min(199) as i64 * UNITS_PER_HUNDREDTH - quarters * 900 * UNITS_PER_SECOND
}
