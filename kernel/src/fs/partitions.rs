//! The GPT tables of the disks, which the `gpt` library understands, and what there is in each partition
//! of a disk.

use super::bounds::Bounds;
use super::disk::{Disk, Result, SECTOR};
use super::fat::{Place, put32};
use super::{journal, unix};
use crate::println;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;
use cow::Format;
use gpt::{Blocks, Error, Guid, Health, Partition, Table, mbr};

/// A disk, as the library wants it. It only writes where the disk lets it.
struct Whole<'a>(&'a mut Disk);

impl Blocks for Whole<'_> {
    type Error = Status;

    fn sectors(&self) -> u64 {
        self.0.whole_size()
    }

    fn read(&mut self, sector: u64, data: &mut [u8]) -> Result {
        let sector = u32::try_from(sector).map_err(|_| Status::IO_DEVICE_ERROR)?;
        self.0.read(sector, data)
    }

    fn write(&mut self, sector: u64, data: &[u8]) -> Result {
        let sector = u32::try_from(sector).map_err(|_| Status::IO_DEVICE_ERROR)?;
        self.0.write(sector, data)
    }

    fn flush(&mut self) -> Result {
        self.0.flush()
    }
}

fn status(error: Error<Status>) -> Status {
    match error {
        Error::Disk(status) => status,
        Error::Missing | Error::Damaged => Status::UNRECOGNIZED_VOLUME,
        Error::TooSmall => Status::DISK_FULL,
        Error::Invalid => Status::INVALID_PARAMETER,
    }
}

/// The sectors of a partition for the volume of `C:`, and the rest of it for its journal.
pub fn place(partition: &Partition) -> Option<Place> {
    let start = u32::try_from(partition.first).ok()?;
    let end = u32::try_from(partition.last + 1).ok()?;
    let journal = end.checked_sub(journal::RESERVED)?;
    (journal > start).then(|| Place {
        start,
        length: journal - start,
        has_gap: true,
        journal,
    })
}

/// That partition, if it is in this disk. Nothing is written.
pub fn find(disk: &mut Disk, id: Guid) -> Result<Place> {
    let (table, health) = gpt::read(&mut Whole(disk)).map_err(status)?;
    let partition = table.find(id).ok_or(Status::UNRECOGNIZED_VOLUME)?;
    match health {
        Health::Whole => {}
        Health::NoPrimary => println!("Disco: la tabla GPT está dañada, y se usa la de reserva"),
        Health::NoBackup => println!("Disco: la tabla GPT de reserva está dañada"),
        Health::Different => println!("Disco: las dos tablas GPT no dicen lo mismo"),
    }
    place(partition).ok_or(Status::UNRECOGNIZED_VOLUME)
}

/// Writes the table, and checks that it is as it has to be.
pub fn write(disk: &mut Disk, table: &Table) -> Result {
    gpt::write(&mut Whole(disk), table).map_err(status)?;
    match gpt::read(&mut Whole(disk)).map_err(status)? {
        (found, Health::Whole) if found == *table => Ok(()),
        _ => Err(Status::IO_DEVICE_ERROR),
    }
}

/// Takes away any table, and leaves that in the first sector.
pub fn erase(disk: &mut Disk, first: &[u8; SECTOR]) -> Result {
    gpt::erase(&mut Whole(disk), first).map_err(status)
}

/// What a partition has, by what is written in it and, if that says nothing, by what its table says that
/// it is for.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Windrost,
    Ntfs,
    Fat,
    ExFat,
    BitLocker,
    Linux,
    Btrfs,
    Zfs,
    /// What the firmware starts.
    Start,
    /// What Windows sets aside.
    Reserved,
    Unknown,
}

pub struct Piece {
    pub kind: Kind,
    /// The name that the table gives it, which most systems leave in English.
    pub name: String,
    pub sectors: u64,
}

pub enum Contents {
    /// Nothing but zeros where there would be something.
    Blank,
    /// Something without a table that is understood.
    Unknown,
    /// A volume without partitions.
    Single(Piece),
    Pieces(Vec<Piece>),
    /// There is a GPT table, and it cannot be read.
    Damaged,
    /// An installation of windrost that did not end.
    Unfinished,
}

/// What starts at a sector, and takes so many at most.
fn kind_at(disk: &mut Disk, sector: u64, count: u64) -> Result<Kind> {
    // The mark of Linux is in the third one.
    const LINUX: usize = 1024 + 56;
    let mut data = [0; 4 * SECTOR];
    let sector = u32::try_from(sector).map_err(|_| Status::IO_DEVICE_ERROR)?;
    disk.read(sector, &mut data)?;
    let end = u64::from(sector) + count;
    let place = sector..end.min(disk.sectors.into()) as u32;
    Ok(match &data[3..11] {
        b"NTFS    " if data[84..92] == *b"MI-OS   " => Kind::Windrost,
        b"MI-OS   " => Kind::Windrost,
        b"NTFS    " => Kind::Ntfs,
        b"EXFAT   " => Kind::ExFat,
        b"-FVE-FS-" => Kind::BitLocker,
        _ if data[82..87] == *b"FAT32" || data[54..57] == *b"FAT" => Kind::Fat,
        _ if data[LINUX..LINUX + 2] == [0x53, 0xEF] => Kind::Linux,
        _ => match unix::look(disk, place)? {
            Some(Format::Btrfs) => Kind::Btrfs,
            Some(Format::Zfs) => Kind::Zfs,
            None => Kind::Unknown,
        },
    })
}

/// Where a volume of another system may be: in the whole disk or, if it has a table, in its partitions.
/// Nowhere if there is something of Windows that can be opened.
pub fn candidates(disk: &mut Disk) -> Result<Vec<Range<u32>>> {
    const FAT: [u8; 2] = [0x0B, 0x0C];
    let mut first = [0; SECTOR];
    disk.read(0, &mut first)?;
    let whole = 0..disk.sectors;
    // Without a table, one that had been there before does not count, even if its copy is left.
    if !mbr::is_signed(&first) {
        return Ok(alloc::vec![whole]);
    }
    let kind = kind_at(disk, 0, disk.sectors.into())?;
    if matches!(kind, Kind::Windrost | Kind::Ntfs | Kind::ExFat | Kind::Fat) {
        return Ok(Vec::new());
    }
    let range = |first: u64, sectors: u64| {
        let end = u32::try_from(first.checked_add(sectors)?).ok()?;
        (first > 0).then_some(first as u32..end)
    };
    let places: Vec<Range<u32>> = match gpt::read(&mut Whole(disk)) {
        Ok((table, _)) => {
            let all = table.partitions().map(|(_, one)| one);
            all.filter_map(|one| range(one.first, one.sectors()))
                .collect()
        }
        Err(Error::Disk(error)) => return Err(error),
        Err(_) => {
            let old = mbr::partitions(&first);
            if old.iter().any(|one| FAT.contains(&one.kind)) {
                return Ok(Vec::new());
            }
            if old.is_empty() {
                return Ok(alloc::vec![whole]);
            }
            let all = old.iter();
            all.filter_map(|one| range(one.first.into(), one.sectors.into()))
                .collect()
        }
    };
    let mut free = Vec::new();
    let end = disk.sectors;
    for place in places.into_iter().filter(|place| place.end <= end) {
        let kind = kind_at(disk, place.start.into(), place.len() as u64)?;
        if matches!(kind, Kind::Btrfs | Kind::Zfs) {
            free.push(place);
        }
    }
    Ok(free)
}

fn is_blank(disk: &mut Disk) -> Result<bool> {
    const FIRST: u32 = 2048;
    const LAST: u32 = 64;
    let mut is_blank = true;
    let end = disk.sectors;
    for (start, count) in [(0, FIRST), (end.saturating_sub(LAST), LAST)] {
        let mut data = alloc::vec![0; count.min(end) as usize * SECTOR];
        disk.read(start, &mut data)?;
        is_blank &= data.iter().all(|&byte| byte == 0);
    }
    Ok(is_blank)
}

/// The first sector of a disk where windrost is being installed, in the place of any table.
pub fn unfinished(sectors: u32) -> [u8; SECTOR] {
    const MARK: &[u8; 16] = b"MI-OS: INSTALAR ";
    let mut sector = [0; SECTOR];
    sector[..MARK.len()].copy_from_slice(MARK);
    put32(&mut sector, MARK.len(), sectors);
    sector
}

/// Looks at what a disk has, without writing anything.
pub fn look(disk: &mut Disk) -> Result<Contents> {
    disk.limit(Bounds::default());
    let mut first = [0; SECTOR];
    disk.read(0, &mut first)?;
    if first == unfinished(disk.sectors) {
        return Ok(Contents::Unfinished);
    }
    let table = match gpt::read(&mut Whole(disk)) {
        Ok((table, _)) => Some(table),
        Err(Error::Missing) => None,
        Err(Error::Disk(error)) => return Err(error),
        Err(_) => return Ok(Contents::Damaged),
    };
    if let Some(table) = table {
        let pieces = table.partitions().map(|(_, one)| {
            let kind = match one.kind {
                Guid::EFI => Kind::Start,
                Guid::RESERVED => Kind::Reserved,
                _ => match kind_at(disk, one.first, one.sectors()) {
                    Ok(Kind::Unknown) | Err(_) if one.kind == Guid::LINUX => Kind::Linux,
                    kind => kind.unwrap_or(Kind::Unknown),
                },
            };
            Piece {
                kind,
                name: one.name.clone(),
                sectors: one.sectors(),
            }
        });
        return Ok(Contents::Pieces(pieces.collect()));
    }
    if is_blank(disk)? {
        return Ok(Contents::Blank);
    }
    // Before the partitions: the first sector of a volume ends as that of a table does.
    let kind = kind_at(disk, 0, disk.sectors.into())?;
    if kind != Kind::Unknown {
        return Ok(Contents::Single(Piece {
            kind,
            name: String::new(),
            sectors: disk.whole_size(),
        }));
    }
    let old = mbr::partitions(&first);
    if old.is_empty() {
        return Ok(Contents::Unknown);
    }
    let pieces = old.iter().map(|one| Piece {
        kind: kind_at(disk, one.first.into(), one.sectors.into()).unwrap_or(Kind::Unknown),
        name: String::new(),
        sectors: one.sectors.into(),
    });
    Ok(Contents::Pieces(pieces.collect()))
}
