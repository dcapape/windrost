//! The records of the MFT: each file is a list of attributes, and its contents are one more. What does
//! not fit in its record goes to others, and a list says where each part is.

use super::super::fat::{put32, u32_at};
use super::{Result, SECTOR};
use alloc::vec::Vec;
use comun::nt::Status;

pub const STANDARD: u32 = 0x10;
pub const LIST: u32 = 0x20;
pub const FILE_NAME: u32 = 0x30;
pub const OBJECT: u32 = 0x40;
pub const SECURITY: u32 = 0x50;
pub const VOLUME_NAME: u32 = 0x60;
pub const VOLUME_INFORMATION: u32 = 0x70;
pub const DATA: u32 = 0x80;
pub const INDEX_ROOT: u32 = 0x90;
pub const INDEX_ALLOCATION: u32 = 0xA0;
pub const BITMAP: u32 = 0xB0;
pub const REPARSE: u32 = 0xC0;
pub const EXTENDED_SUMMARY: u32 = 0xD0;
pub const EXTENDED: u32 = 0xE0;
const END: u32 = 0xFFFF_FFFF;

/// Of a record.
pub const IN_USE: u16 = 1;
pub const DIRECTORY: u16 = 2;

/// Of an attribute.
pub const COMPRESSED: u16 = 0x00FF;
pub const ENCRYPTED: u16 = 0x4000;
pub const SPARSE: u16 = 0x8000;

/// Where the attributes start.
const FIRST: usize = 0x38;
const RESIDENT: usize = 0x18;
const STORED: usize = 0x40;

pub fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub fn u64_at(data: &[u8], at: usize) -> u64 {
    (u32_at(data, at + 4) as u64) << 32 | u32_at(data, at) as u64
}

pub fn put16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub fn put64(data: &mut [u8], at: usize, value: u64) {
    data[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn align(size: usize) -> usize {
    size.next_multiple_of(8)
}

pub fn units(name: &str) -> Vec<u16> {
    name.encode_utf16().collect()
}

fn units_of(data: &[u8]) -> Vec<u16> {
    let pairs = data.as_chunks::<2>().0.iter();
    pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
}

/// Consecutive clusters. Without a place, they are zeros that take up nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub place: Option<u32>,
    pub count: u32,
}

pub fn total(runs: &[Run]) -> u64 {
    runs.iter().map(|run| run.count as u64).sum()
}

/// Adds a run, joined to the last one if it goes on from it.
pub fn push(runs: &mut Vec<Run>, run: Run) {
    if run.count == 0 {
        return;
    }
    if let Some(last) = runs.last_mut() {
        let follows = match (last.place, run.place) {
            (Some(last_place), Some(place)) => last_place + last.count == place,
            (None, None) => true,
            _ => false,
        };
        if follows && last.count.checked_add(run.count).is_some() {
            last.count += run.count;
            return;
        }
    }
    runs.push(run);
}

/// What an attribute has in the disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stored {
    pub runs: Vec<Run>,
    pub allocated: u64,
    pub size: u64,
    /// From there on it is zeros, whatever the disk has.
    pub valid: u64,
    /// Of compression, as a power of two.
    pub unit: u8,
    /// What a compressed or sparse one really takes up.
    pub used: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// In the record itself.
    Resident(Vec<u8>),
    Stored(Stored),
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub kind: u32,
    pub name: Vec<u16>,
    pub flags: u16,
    pub value: Value,
}

impl Attr {
    pub fn new(kind: u32, name: &str, data: Vec<u8>) -> Self {
        Self {
            kind,
            name: units(name),
            flags: 0,
            value: Value::Resident(data),
        }
    }

    pub fn size(&self) -> u64 {
        match &self.value {
            Value::Resident(data) => data.len() as u64,
            Value::Stored(stored) => stored.size,
        }
    }

    pub fn allocated(&self) -> u64 {
        match &self.value {
            Value::Resident(data) => align(data.len()) as u64,
            Value::Stored(stored) if self.flags & (COMPRESSED | SPARSE) != 0 => stored.used,
            Value::Stored(stored) => stored.allocated,
        }
    }

    pub fn resident(&self) -> Result<&[u8]> {
        match &self.value {
            Value::Resident(data) => Ok(data),
            Value::Stored(_) => Err(Status::FILE_CORRUPT),
        }
    }

    /// What it takes up in a record.
    pub fn length(&self) -> usize {
        match &self.value {
            Value::Resident(data) => align(align(RESIDENT + self.name.len() * 2) + data.len()),
            Value::Stored(stored) => self.stored_header() + align(encode_runs(&stored.runs).len()),
        }
    }

    fn stored_header(&self) -> usize {
        let extra = if self.flags & (COMPRESSED | SPARSE) != 0 {
            8
        } else {
            0
        };
        align(STORED + extra + self.name.len() * 2)
    }
}

/// Each run, with only the bytes that its numbers need. The place is counted from the previous one.
fn encode_runs(runs: &[Run]) -> Vec<u8> {
    fn needed(value: i64) -> usize {
        let bits = 65 - if value < 0 { !value } else { value }.leading_zeros() as usize;
        bits.div_ceil(8)
    }
    let mut data = Vec::new();
    let mut previous = 0;
    for run in runs {
        let count = needed(run.count as i64);
        let delta = run.place.map(|place| place as i64 - previous);
        let place = delta.map_or(0, needed);
        data.push((place << 4 | count) as u8);
        data.extend(&(run.count as u64).to_le_bytes()[..count]);
        if let Some(delta) = delta {
            data.extend(&delta.to_le_bytes()[..place]);
            previous += delta;
        }
    }
    data.push(0);
    data
}

fn decode_runs(data: &[u8]) -> Result<Vec<Run>> {
    fn number(data: &[u8]) -> i64 {
        let mut bytes = [if data.last().is_some_and(|&b| b >= 0x80) {
            0xFF
        } else {
            0
        }; 8];
        bytes[..data.len()].copy_from_slice(data);
        i64::from_le_bytes(bytes)
    }
    let bad = Status::FILE_CORRUPT;
    let (mut runs, mut at, mut previous) = (Vec::new(), 0, 0_i64);
    while let Some(&head) = data.get(at)
        && head != 0
    {
        let (count, place) = ((head & 15) as usize, (head >> 4) as usize);
        if count == 0 || count > 8 || place > 8 {
            return Err(bad);
        }
        let numbers = data.get(at + 1..at + 1 + count + place).ok_or(bad)?;
        let (length, delta) = numbers.split_at(count);
        let length = u32::try_from(number(length)).map_err(|_| bad)?;
        let place = match place {
            0 => None,
            _ => {
                previous = previous.checked_add(number(delta)).ok_or(bad)?;
                Some(u32::try_from(previous).map_err(|_| bad)?)
            }
        };
        // They are not joined: whoever wrote it may have cut there.
        runs.push(Run {
            place,
            count: length,
        });
        at += 1 + numbers.len();
    }
    Ok(runs)
}

/// The last two bytes of each sector are kept apart, and there goes a number that is the same in all of
/// them: that is how a half-written one is noticed.
pub fn protect(data: &mut [u8]) {
    let table = u16_at(data, 4) as usize;
    let mark = [data[table], data[table + 1]];
    for i in 1..u16_at(data, 6) as usize {
        let end = i * SECTOR - 2;
        let kept = [data[end], data[end + 1]];
        data[table + i * 2..][..2].copy_from_slice(&kept);
        data[end..end + 2].copy_from_slice(&mark);
    }
}

pub fn unprotect(data: &mut [u8], magic: &[u8; 4]) -> Result {
    let bad = Status::FILE_CORRUPT;
    let (table, count) = (u16_at(data, 4) as usize, u16_at(data, 6) as usize);
    let is_right =
        data[..4] == *magic && count == data.len() / SECTOR + 1 && table + count * 2 <= SECTOR - 2;
    if !is_right {
        return Err(bad);
    }
    let mark = [data[table], data[table + 1]];
    for i in 1..count {
        let end = i * SECTOR - 2;
        if data[end..end + 2] != mark {
            return Err(bad);
        }
        let kept = [data[table + i * 2], data[table + i * 2 + 1]];
        data[end..end + 2].copy_from_slice(&kept);
    }
    Ok(())
}

/// Gives something protected the number that follows that of what there was in its place. Without a
/// journal, it is what tells that it is half written.
pub fn renumber(data: &mut [u8], old: &[u8]) {
    let mut magic = [0; 4];
    magic.copy_from_slice(&data[..4]);
    let table = u16_at(old, 4) as usize;
    let number = match old[..4] == magic && table + 2 <= SECTOR {
        true => u16_at(old, table),
        false => 0,
    };
    if unprotect(data, &magic).is_ok() {
        let table = u16_at(data, 4) as usize;
        put16(data, table, if number >= 0xFFFE { 1 } else { number + 1 });
        protect(data);
    }
}

/// A piece of a file, in one of its records.
#[derive(Clone)]
pub struct Piece {
    pub attr: Attr,
    /// The first cluster of the attribute that is in it.
    pub start: u64,
}

pub struct Record {
    pub sequence: u16,
    pub flags: u16,
    pub links: u16,
    /// The one that this one completes, or zero.
    pub base: u64,
    /// With the number that tells each one apart in the record.
    pub pieces: Vec<(Piece, u16)>,
}

impl Record {
    pub fn decode(raw: &[u8]) -> Result<Self> {
        let bad = Status::FILE_CORRUPT;
        let mut data = raw.to_vec();
        unprotect(&mut data, b"FILE")?;
        let end = (u32_at(&data, 24) as usize).min(data.len());
        let data = &data[..end];
        if end < FIRST {
            return Err(bad);
        }
        let mut at = u16_at(data, 20) as usize;
        let mut pieces = Vec::new();
        loop {
            let kind = data.get(at..at + 4).ok_or(bad)?;
            if u32_at(kind, 0) == END {
                break;
            }
            let length = u32_at(data.get(at..at + 8).ok_or(bad)?, 4) as usize;
            let raw = data.get(at..at + length).ok_or(bad)?;
            pieces.push(Self::decode_attr(raw)?);
            at += length;
        }
        Ok(Self {
            sequence: u16_at(data, 16),
            flags: u16_at(data, 22),
            links: u16_at(data, 18),
            base: u64_at(data, 32),
            pieces,
        })
    }

    fn decode_attr(raw: &[u8]) -> Result<(Piece, u16)> {
        let bad = Status::FILE_CORRUPT;
        if raw.len() < RESIDENT {
            return Err(bad);
        }
        let name = u16_at(raw, 10) as usize;
        let name = raw.get(name..name + raw[9] as usize * 2).ok_or(bad)?;
        let flags = u16_at(raw, 12);
        let (value, start) = if raw[8] == 0 {
            let (at, length) = (u16_at(raw, 20) as usize, u32_at(raw, 16) as usize);
            let value = raw.get(at..).and_then(|rest| rest.get(..length));
            (Value::Resident(value.ok_or(bad)?.to_vec()), 0)
        } else {
            if raw.len() < STORED {
                return Err(bad);
            }
            let runs = raw.get(u16_at(raw, 32) as usize..).ok_or(bad)?;
            let is_partial = flags & (COMPRESSED | SPARSE) != 0 && raw.len() >= STORED + 8;
            let stored = Stored {
                runs: decode_runs(runs)?,
                allocated: u64_at(raw, 40),
                size: u64_at(raw, 48),
                valid: u64_at(raw, 56),
                unit: raw[34],
                used: if is_partial { u64_at(raw, 64) } else { 0 },
            };
            (Value::Stored(stored), u64_at(raw, 16))
        };
        let attr = Attr {
            kind: u32_at(raw, 0),
            name: units_of(name),
            flags,
            value,
        };
        Ok((Piece { attr, start }, u16_at(raw, 14)))
    }

    /// The numbers of the attributes are their positions.
    pub fn encode(&self, number: u64, size: usize) -> Vec<u8> {
        let mut data = alloc::vec![0; size];
        data[..4].copy_from_slice(b"FILE");
        put16(&mut data, 4, 0x30);
        put16(&mut data, 6, (size / SECTOR + 1) as u16);
        put16(&mut data, 16, self.sequence);
        put16(&mut data, 18, self.links);
        put16(&mut data, 20, FIRST as u16);
        put16(&mut data, 22, self.flags);
        put32(&mut data, 28, size as u32);
        put64(&mut data, 32, self.base);
        put16(&mut data, 40, self.pieces.len() as u16);
        put32(&mut data, 44, number as u32);
        put16(&mut data, 0x30, 1);
        let mut at = FIRST;
        for (piece, id) in &self.pieces {
            let length = piece.attr.length();
            Self::encode_attr(piece, *id, &mut data[at..at + length]);
            at += length;
        }
        put32(&mut data, at, END);
        put32(&mut data, 24, at as u32 + 8);
        protect(&mut data);
        data
    }

    fn encode_attr(Piece { attr, start }: &Piece, id: u16, raw: &mut [u8]) {
        let length = raw.len() as u32;
        put32(raw, 0, attr.kind);
        put32(raw, 4, length);
        raw[9] = attr.name.len() as u8;
        put16(raw, 12, attr.flags);
        put16(raw, 14, id);
        let name_at = match &attr.value {
            Value::Resident(data) => {
                let at = align(RESIDENT + attr.name.len() * 2);
                put32(raw, 16, data.len() as u32);
                put16(raw, 20, at as u16);
                raw[22] = (attr.kind == FILE_NAME) as u8;
                raw[at..at + data.len()].copy_from_slice(data);
                RESIDENT
            }
            Value::Stored(stored) => {
                let at = attr.stored_header();
                raw[8] = 1;
                put64(raw, 16, *start);
                put64(raw, 24, (start + total(&stored.runs)).wrapping_sub(1));
                put16(raw, 32, at as u16);
                // Only the first piece says how large the whole is.
                let is_partial = attr.flags & (COMPRESSED | SPARSE) != 0;
                if *start == 0 {
                    raw[34] = stored.unit;
                    put64(raw, 40, stored.allocated);
                    put64(raw, 48, stored.size);
                    put64(raw, 56, stored.valid);
                    if is_partial {
                        put64(raw, 64, stored.used);
                    }
                }
                let runs = encode_runs(&stored.runs);
                raw[at..at + runs.len()].copy_from_slice(&runs);
                if is_partial { STORED + 8 } else { STORED }
            }
        };
        put16(raw, 10, name_at as u16);
        for (i, unit) in attr.name.iter().enumerate() {
            put16(raw, name_at + i * 2, *unit);
        }
    }
}

/// A line of the list of attributes: which one, from which cluster, and the record it is in.
pub struct Line {
    pub kind: u32,
    pub name: Vec<u16>,
    pub start: u64,
    pub record: u64,
    pub id: u16,
}

const LINE: usize = 26;

pub fn decode_list(mut data: &[u8]) -> Result<Vec<Line>> {
    let bad = Status::FILE_CORRUPT;
    let mut lines = Vec::new();
    while data.len() >= LINE {
        let length = u16_at(data, 4) as usize;
        let (raw, rest) = data.split_at_checked(length).ok_or(bad)?;
        if raw.len() < LINE {
            return Err(bad);
        }
        let name = raw[7] as usize;
        let name = raw.get(name..name + raw[6] as usize * 2).ok_or(bad)?;
        lines.push(Line {
            kind: u32_at(raw, 0),
            name: units_of(name),
            start: u64_at(raw, 8),
            record: u64_at(raw, 16),
            id: u16_at(raw, 24),
        });
        data = rest;
    }
    Ok(lines)
}

pub fn encode_list(lines: &[Line]) -> Vec<u8> {
    let mut data = Vec::new();
    for line in lines {
        let at = data.len();
        let length = line_length(&line.name);
        data.resize(at + length, 0);
        let raw = &mut data[at..];
        put32(raw, 0, line.kind);
        put16(raw, 4, length as u16);
        raw[6] = line.name.len() as u8;
        raw[7] = LINE as u8;
        put64(raw, 8, line.start);
        put64(raw, 16, line.record);
        put16(raw, 24, line.id);
        for (i, unit) in line.name.iter().enumerate() {
            put16(raw, LINE + i * 2, *unit);
        }
    }
    data
}

pub fn line_length(name: &[u16]) -> usize {
    align(LINE + name.len() * 2)
}

/// What fits in a record besides its header and the mark of the end.
pub fn room(size: usize) -> usize {
    size - FIRST - 8
}

/// Cuts an attribute into pieces that each fit in a record.
pub fn cut(attr: &Attr, room: usize) -> Vec<Piece> {
    let whole = |attr: &Attr| Piece {
        attr: attr.clone(),
        start: 0,
    };
    let Value::Stored(stored) = &attr.value else {
        return alloc::vec![whole(attr)];
    };
    if attr.length() <= room {
        return alloc::vec![whole(attr)];
    }
    /// At most: the header, a count and a place.
    const RUN: usize = 11;
    let each = (room - attr.stored_header() - 8) / RUN;
    let mut start = 0;
    let piece = |runs: &[Run]| {
        let piece = Piece {
            attr: Attr {
                value: Value::Stored(Stored {
                    runs: runs.to_vec(),
                    ..stored.clone()
                }),
                ..attr.clone()
            },
            start,
        };
        start += total(runs);
        piece
    };
    stored.runs.chunks(each).map(piece).collect()
}

/// A whole file, wherever its attributes are.
#[derive(Clone, Debug)]
pub struct File {
    pub number: u64,
    pub sequence: u16,
    pub flags: u16,
    pub attrs: Vec<Attr>,
    /// The other records it has, with the sequence number of each one.
    pub others: Vec<(u64, u16)>,
    /// Where the list of attributes is, if it does not fit in the record either.
    pub list: Vec<Run>,
}

impl File {
    /// The number of the record and how many times it has been used: it does not come back.
    pub fn reference(&self) -> u64 {
        self.number | (self.sequence as u64) << 48
    }

    pub fn is_directory(&self) -> bool {
        self.flags & DIRECTORY != 0
    }

    pub fn position(&self, kind: u32, name: &str) -> Option<usize> {
        let is_it =
            |attr: &Attr| attr.kind == kind && attr.name.iter().copied().eq(name.encode_utf16());
        self.attrs.iter().position(is_it)
    }

    pub fn find(&self, kind: u32, name: &str) -> Option<&Attr> {
        self.position(kind, name).map(|at| &self.attrs[at])
    }

    pub fn find_mut(&mut self, kind: u32, name: &str) -> Option<&mut Attr> {
        self.position(kind, name).map(|at| &mut self.attrs[at])
    }

    pub fn standard(&self) -> Result<&[u8]> {
        let attr = self.find(STANDARD, "").ok_or(Status::FILE_CORRUPT)?;
        attr.resident().and_then(|data| match data.len() {
            48.. => Ok(data),
            _ => Err(Status::FILE_CORRUPT),
        })
    }

    pub fn standard_mut(&mut self) -> Result<&mut Vec<u8>> {
        match self.find_mut(STANDARD, "").map(|attr| &mut attr.value) {
            Some(Value::Resident(data)) if data.len() >= 48 => Ok(data),
            _ => Err(Status::FILE_CORRUPT),
        }
    }

    /// Its names, one for each folder it is in.
    pub fn names(&self) -> impl Iterator<Item = &[u8]> {
        let names = self.attrs.iter().filter(|attr| attr.kind == FILE_NAME);
        names.filter_map(|attr| attr.resident().ok())
    }

    pub fn length(&self) -> usize {
        self.attrs.iter().map(Attr::length).sum()
    }

    /// In the order in which they go in the record.
    pub fn sort(&mut self) {
        self.attrs
            .sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    }
}
