//! The partition table of the disks that start with UEFI (GPT), as its specification describes it
//! (UEFI 2.10, chapter 5). It is twice in the disk, at the beginning and at the end, and each copy has
//! its checksums.
//!
//! It does not depend on the kernel: whoever uses it brings a [`Blocks`]. Everything that is read is
//! checked before being believed, and a table that is damaged in both places is never written over by
//! mistake: [`read`] says so, and only [`write`] and [`erase`] change anything.

#![no_std]

extern crate alloc;

mod guid;
pub mod mbr;

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::RangeInclusive;
pub use guid::Guid;

pub const SECTOR: usize = 512;
/// What the partitions are aligned to, in sectors: one megabyte, like everyone else.
pub const ALIGNMENT: u64 = 2048;

const SIGNATURE: &[u8; 8] = b"EFI PART";
const REVISION: u32 = 0x0001_0000;
const HEADER: usize = 92;
const ENTRY: usize = 128;
/// Those that the specification asks for, at least.
const ENTRIES: usize = 128;
/// The largest list that is believed, in bytes: it is read whole.
const MOST: usize = 1 << 20;
const PRIMARY: u64 = 1;

/// A disk, by sectors. Each buffer is of whole ones.
pub trait Blocks {
    type Error;
    fn sectors(&self) -> u64;
    fn read(&mut self, sector: u64, data: &mut [u8]) -> Result<(), Self::Error>;
    fn write(&mut self, sector: u64, data: &[u8]) -> Result<(), Self::Error>;
    /// What was written before is in the disk before what is written later.
    fn flush(&mut self) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error<E> {
    /// What the disk says.
    Disk(E),
    /// There is no table of this kind.
    Missing,
    /// There is one, but neither of its two copies can be believed.
    Damaged,
    /// The disk is too small for a table.
    TooSmall,
    /// A partition is outside of the disk or on top of another one, or something else of the table does
    /// not make sense. Nothing has been written.
    Invalid,
}

impl<E> From<E> for Error<E> {
    fn from(error: E) -> Self {
        Self::Disk(error)
    }
}

/// How the two copies were.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Health {
    Whole,
    /// Only the one at the end is right.
    NoPrimary,
    /// Only the one at the beginning is right.
    NoBackup,
    /// Both are right and do not say the same: it was being changed. The first one counts.
    Different,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Partition {
    /// What it is for.
    pub kind: Guid,
    /// Which one it is: no other one in the world has the same.
    pub id: Guid,
    /// Both included.
    pub first: u64,
    pub last: u64,
    pub attributes: u64,
    /// Up to 36 characters.
    pub name: String,
}

impl Partition {
    pub fn sectors(&self) -> u64 {
        self.last - self.first + 1
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Table {
    /// That of the disk.
    pub id: Guid,
    /// The sectors that the partitions can have.
    usable: (u64, u64),
    /// Each place of the list, also the empty ones: the number of a partition is its place.
    places: Vec<Option<Partition>>,
}

/// The checksum that the whole world calls CRC-32.
fn checksum(data: &[u8]) -> u32 {
    let step = |crc: u32, _| (crc >> 1) ^ (0xEDB8_8320 & 0_u32.wrapping_sub(crc & 1));
    !data.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), step)
    })
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().expect("eight bytes"))
}

fn guid_at(data: &[u8], at: usize) -> Guid {
    Guid(data[at..at + 16].try_into().expect("sixteen bytes"))
}

fn put(data: &mut [u8], at: usize, value: &[u8]) {
    data[at..at + value.len()].copy_from_slice(value);
}

impl Table {
    /// An empty one, for a disk of so many sectors.
    pub fn new(id: Guid, sectors: u64) -> Option<Self> {
        let list = (ENTRIES * ENTRY / SECTOR) as u64;
        // The first sector, and both copies.
        let (first, last) = (2 + list, sectors.checked_sub(list + 2)?);
        (first <= last).then(|| Self {
            id,
            usable: (first, last),
            places: alloc::vec![None; ENTRIES],
        })
    }

    /// Each one with its number, which starts at 1.
    pub fn partitions(&self) -> impl Iterator<Item = (usize, &Partition)> {
        let places = self.places.iter().enumerate();
        places.filter_map(|(at, one)| Some((at + 1, one.as_ref()?)))
    }

    pub fn find(&self, id: Guid) -> Option<&Partition> {
        let mut all = self.partitions().map(|(_, one)| one);
        all.find(|one| one.id == id)
    }

    /// Puts one in the first empty place, and returns its number. `None` if it does not fit.
    pub fn add(&mut self, new: Partition) -> Option<usize> {
        let at = self.places.iter().position(Option::is_none)?;
        self.places[at] = Some(new);
        if !self.is_valid() {
            self.places[at] = None;
            return None;
        }
        Some(at + 1)
    }

    pub fn remove(&mut self, number: usize) -> Option<Partition> {
        self.places.get_mut(number.checked_sub(1)?)?.take()
    }

    /// The places without partitions, whole megabytes of them, in order.
    pub fn free(&self) -> Vec<RangeInclusive<u64>> {
        let mut used: Vec<_> = self
            .partitions()
            .map(|(_, one)| (one.first, one.last))
            .collect();
        used.sort_unstable();
        let (mut next, end) = self.usable;
        used.push((end + 1, end + 1));
        let mut free = Vec::new();
        for (first, last) in used {
            let start = next.next_multiple_of(ALIGNMENT);
            let end = first / ALIGNMENT * ALIGNMENT;
            if start < end {
                free.push(start..=end - 1);
            }
            next = last + 1;
        }
        free
    }

    /// Whether each partition is where it can be, without touching the others, and can be told apart.
    fn is_valid(&self) -> bool {
        let all: Vec<&Partition> = self.partitions().map(|(_, one)| one).collect();
        let (first, last) = self.usable;
        let is_right = |one: &&Partition| {
            one.kind != Guid::NONE
                && one.id != Guid::NONE
                && first <= one.first
                && one.first <= one.last
                && one.last <= last
                && one.name.encode_utf16().count() <= NAME
        };
        let mut order: Vec<(u64, u64)> = all.iter().map(|one| (one.first, one.last)).collect();
        order.sort_unstable();
        let mut ids: Vec<Guid> = all.iter().map(|one| one.id).collect();
        ids.sort_unstable();
        all.iter().all(is_right)
            && order.windows(2).all(|two| two[0].1 < two[1].0)
            && ids.windows(2).all(|two| two[0] != two[1])
    }

    fn encode_list(&self) -> Vec<u8> {
        let size = (self.places.len() * ENTRY).next_multiple_of(SECTOR);
        let mut list = alloc::vec![0; size];
        for (entry, place) in list.chunks_mut(ENTRY).zip(&self.places) {
            if let Some(one) = place {
                put(entry, 0, &one.kind.0);
                put(entry, 16, &one.id.0);
                put(entry, 32, &one.first.to_le_bytes());
                put(entry, 40, &one.last.to_le_bytes());
                put(entry, 48, &one.attributes.to_le_bytes());
                for (at, unit) in one.name.encode_utf16().take(NAME).enumerate() {
                    put(entry, 56 + at * 2, &unit.to_le_bytes());
                }
            }
        }
        list
    }

    /// The header that goes at `own`, whose list starts at `list`.
    fn encode_header(&self, own: u64, other: u64, list: u64, data: &[u8]) -> [u8; SECTOR] {
        let mut header = [0; SECTOR];
        put(&mut header, 0, SIGNATURE);
        put(&mut header, 8, &REVISION.to_le_bytes());
        put(&mut header, 12, &(HEADER as u32).to_le_bytes());
        put(&mut header, 24, &own.to_le_bytes());
        put(&mut header, 32, &other.to_le_bytes());
        put(&mut header, 40, &self.usable.0.to_le_bytes());
        put(&mut header, 48, &self.usable.1.to_le_bytes());
        put(&mut header, 56, &self.id.0);
        put(&mut header, 72, &list.to_le_bytes());
        put(&mut header, 80, &(self.places.len() as u32).to_le_bytes());
        put(&mut header, 84, &(ENTRY as u32).to_le_bytes());
        let sum = checksum(&data[..self.places.len() * ENTRY]);
        put(&mut header, 88, &sum.to_le_bytes());
        let sum = checksum(&header[..HEADER]);
        put(&mut header, 16, &sum.to_le_bytes());
        header
    }
}

/// How many characters fit in a name.
const NAME: usize = 36;

/// One of the two copies, already checked.
struct Copy {
    table: Table,
    /// Where the other one is.
    other: u64,
}

/// The copy whose header is there, if it can be believed.
fn read_copy<B: Blocks>(disk: &mut B, at: u64) -> Result<Option<Copy>, B::Error> {
    let sectors = disk.sectors();
    if at == 0 || at >= sectors {
        return Ok(None);
    }
    let mut header = [0; SECTOR];
    disk.read(at, &mut header)?;
    let size = u32_at(&header, 12) as usize;
    if header[..8] != *SIGNATURE
        || u32_at(&header, 8) != REVISION
        || !(HEADER..=SECTOR).contains(&size)
        || u64_at(&header, 24) != at
    {
        return Ok(None);
    }
    let mut blank = header;
    blank[16..20].fill(0);
    if checksum(&blank[..size]) != u32_at(&header, 16) {
        return Ok(None);
    }
    let other = u64_at(&header, 32);
    let usable = (u64_at(&header, 40), u64_at(&header, 48));
    let start = u64_at(&header, 72);
    let (count, each) = (u32_at(&header, 80) as usize, u32_at(&header, 84) as usize);
    // Others could be larger, but nobody makes them and here they could not be written again.
    let bytes = count.checked_mul(each).filter(|&size| size <= MOST);
    let Some(bytes) = bytes.filter(|&size| size != 0 && each == ENTRY) else {
        return Ok(None);
    };
    let length = bytes.div_ceil(SECTOR) as u64;
    let Some(end) = start.checked_add(length).filter(|&end| end <= sectors) else {
        return Ok(None);
    };
    // Neither the list nor the header can be where the partitions are, nor those of the other copy.
    let is_apart = |first: u64, end: u64| end <= usable.0 || first > usable.1;
    if start < 2
        || usable.0 > usable.1
        || usable.0 < 2 + length
        || (at == PRIMARY && other.saturating_sub(length) <= usable.1)
        || usable.1 >= sectors
        || !is_apart(start, end)
        || !is_apart(at, at + 1)
        || (start..end).contains(&at)
    {
        return Ok(None);
    }
    let mut list = alloc::vec![0; length as usize * SECTOR];
    disk.read(start, &mut list)?;
    let list = &list[..bytes];
    if checksum(list) != u32_at(&header, 88) {
        return Ok(None);
    }
    let partition = |entry: &[u8]| {
        let kind = guid_at(entry, 0);
        let units = entry[56..ENTRY]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .take_while(|&unit| unit != 0);
        (kind != Guid::NONE).then(|| Partition {
            kind,
            id: guid_at(entry, 16),
            first: u64_at(entry, 32),
            last: u64_at(entry, 40),
            attributes: u64_at(entry, 48),
            name: char::decode_utf16(units)
                .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect(),
        })
    };
    let table = Table {
        id: guid_at(&header, 56),
        usable,
        places: list.chunks(ENTRY).map(partition).collect(),
    };
    Ok(table.is_valid().then_some(Copy { table, other }))
}

/// Whether something there says that it is the header of a table, right or not.
fn is_signed<B: Blocks>(disk: &mut B, at: u64) -> bool {
    let mut header = [0; SECTOR];
    at < disk.sectors() && disk.read(at, &mut header).is_ok() && header[..8] == *SIGNATURE
}

/// Reads the table of a disk. It never writes, not even to repair it: writing the same table again is
/// what does it.
pub fn read<B: Blocks>(disk: &mut B) -> Result<(Table, Health), Error<B::Error>> {
    let last = disk.sectors().checked_sub(1).ok_or(Error::Missing)?;
    let mut first = [0; SECTOR];
    disk.read(0, &mut first)?;
    if !mbr::is_protective(&first) {
        // With an old table, that is the one that counts, even if there is something left of this one.
        let is_any = !mbr::is_signed(&first) && (is_signed(disk, PRIMARY) || is_signed(disk, last));
        return Err(if is_any {
            Error::Damaged
        } else {
            Error::Missing
        });
    }
    let primary = read_copy(disk, PRIMARY);
    // If the disk has grown, the other copy is where it was the end.
    let at = match &primary {
        Ok(Some(copy)) => copy.other,
        _ => last,
    };
    match (primary, read_copy(disk, at)) {
        (Ok(Some(primary)), Ok(Some(backup))) => {
            let health = match primary.table == backup.table {
                true => Health::Whole,
                false => Health::Different,
            };
            Ok((primary.table, health))
        }
        (Ok(Some(primary)), _) => Ok((primary.table, Health::NoBackup)),
        (_, Ok(Some(backup))) => Ok((backup.table, Health::NoPrimary)),
        (Err(error), _) | (_, Err(error)) => Err(Error::Disk(error)),
        (Ok(None), Ok(None)) => Err(Error::Damaged),
    }
}

/// Writes both copies. Only one of them is being written at any time, and the other one is right if
/// there was one: after a power cut, either the old table or the new one is there. The sector that
/// protects them goes last, so that on a disk without a table there is none until it is whole.
pub fn write<B: Blocks>(disk: &mut B, table: &Table) -> Result<(), Error<B::Error>> {
    let sectors = disk.sectors();
    let list = table.encode_list();
    let length = (list.len() / SECTOR) as u64;
    let last = sectors
        .checked_sub(1)
        .filter(|&last| last > 2 * (length + 2))
        .ok_or(Error::TooSmall)?;
    let (first, end) = table.usable;
    if !table.is_valid() || first < 2 + length || end >= last - length {
        return Err(Error::Invalid);
    }
    let copies = [(last, PRIMARY, last - length), (PRIMARY, last, PRIMARY + 1)];
    let has_primary = read_copy(disk, PRIMARY).is_ok_and(|copy| copy.is_some());
    let order = if has_primary { [0, 1] } else { [1, 0] };
    for (own, other, place) in order.map(|at: usize| copies[at]) {
        disk.write(place, &list)?;
        let header = table.encode_header(own, other, place, &list);
        disk.write(own, &header)?;
        disk.flush()?;
    }
    let mut first = [0; SECTOR];
    disk.read(0, &mut first)?;
    if !mbr::is_protective(&first) {
        disk.write(0, &mbr::protective(sectors))?;
        disk.flush()?;
    }
    Ok(())
}

/// Takes both copies away, and leaves `first` in the first sector from before that.
pub fn erase<B: Blocks>(disk: &mut B, first: &[u8; SECTOR]) -> Result<(), Error<B::Error>> {
    const LENGTH: u64 = (ENTRIES * ENTRY / SECTOR) as u64 + 1;
    let sectors = disk.sectors();
    if sectors <= 2 * LENGTH {
        return Err(Error::TooSmall);
    }
    disk.write(0, first)?;
    disk.flush()?;
    let zeros = [0; LENGTH as usize * SECTOR];
    disk.write(PRIMARY, &zeros)?;
    disk.write(sectors - LENGTH, &zeros)?;
    disk.flush()?;
    Ok(())
}
