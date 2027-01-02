//! Formatting a drive that is plugged in. Only the partition of the drive is erased, or the whole disk
//! if it has no table, and then it is given one.

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::fat::{put32, u32_at};
use super::journal::RESERVED;
use super::volume::{Format, FormatOptions};
use super::{exfat, fat, ntfs};
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;

type Result<T = ()> = core::result::Result<T, Status>;

const TABLE: usize = 446;
const LINE: usize = 16;
const SIGNATURE: [u8; 2] = [0x55, 0xAA];

/// What the partition table says of the volume.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// There is no table: the volume starts with the disk.
    None,
    /// It is that one of its four lines.
    Old(usize),
    /// The table has to be made, with a single partition.
    New,
}

/// What would be erased.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub place: Range<u32>,
    line: Line,
}

impl Target {
    pub fn bytes(&self) -> u64 {
        self.place.len() as u64 * SECTOR as u64
    }
}

fn is_volume(sector: &[u8]) -> bool {
    let is_fat = sector[54..57] == *b"FAT" || sector[82..85] == *b"FAT";
    let is_other = [*b"NTFS    ", *b"EXFAT   "]
        .iter()
        .any(|name| sector[3..11] == *name);
    sector[510..] == SIGNATURE && (is_fat || is_other)
}

/// What formatting a disk would erase. It fails if it is not clear: with a GPT table, or with several
/// partitions and none that is used.
pub fn target(disk: &mut Disk) -> Result<Target> {
    /// A GPT table goes after one like ours, with this kind.
    const PROTECTED: u8 = 0xEE;
    let mut sector = [0; SECTOR];
    disk.read(1, &mut sector)?;
    let has_gpt = sector.starts_with(b"EFI PART");
    disk.read(0, &mut sector)?;
    let whole = |line| Target {
        place: match line {
            Line::New => RESERVED.min(disk.sectors)..disk.sectors,
            _ => 0..disk.sectors,
        },
        line,
    };
    if has_gpt {
        return Err(Status::NOT_SUPPORTED);
    }
    if is_volume(&sector) {
        return Ok(whole(Line::None));
    }
    if sector[510..] != SIGNATURE {
        return Ok(whole(Line::New));
    }
    let lines = sector[TABLE..].as_chunks::<LINE>().0;
    let lines = lines.iter().enumerate().filter(|(_, line)| line[4] != 0);
    let all: Vec<(usize, u8, Range<u64>)> = lines
        .map(|(at, line)| {
            let start = u32_at(line, 8) as u64;
            (at, line[4], start..start + u32_at(line, 12) as u64)
        })
        .collect();
    if all.is_empty() {
        return Ok(whole(Line::New));
    }
    let is_right = all.iter().all(|(at, kind, place)| {
        let is_apart = |(other, _, rest): &(usize, u8, Range<u64>)| {
            other == at || rest.end <= place.start || place.end <= rest.start
        };
        *kind != PROTECTED
            && place.start > 0
            && place.start < place.end
            && place.end <= disk.sectors as u64
            && all.iter().all(is_apart)
    });
    if !is_right {
        return Err(Status::NOT_SUPPORTED);
    }
    let wanted = match &all[..] {
        [_] => all[0].2.start,
        _ => used(disk)?.ok_or(Status::NOT_SUPPORTED)? as u64,
    };
    let (at, _, place) = all
        .into_iter()
        .find(|(_, _, place)| place.start == wanted)
        .ok_or(Status::NOT_SUPPORTED)?;
    Ok(Target {
        place: place.start as u32..place.end as u32,
        line: Line::Old(at),
    })
}

/// Where the volume that is opened starts, looked for as `Volume::open` does.
fn used(disk: &mut Disk) -> Result<Option<u32>> {
    let kinds: &[u8] = match ntfs::is_there(disk)? || exfat::is_there(disk)? {
        true => &[0x07],
        false => &[0x0B, 0x0C],
    };
    let Ok(place) = fat::find_partition(disk, kinds) else {
        return Ok(None);
    };
    let mut sector = [0; SECTOR];
    disk.read(place.start, &mut sector)?;
    Ok(is_volume(&sector).then_some(place.start))
}

/// Erases it and leaves an empty volume there. Nothing else of the disk is written.
pub fn format(mut disk: Disk, format: Format, options: &FormatOptions) -> Result<Disk> {
    let target = target(&mut disk)?;
    let place = target.place.clone();
    let label: Vec<u16> = options.label.encode_utf16().collect();
    // What can be refused is refused before erasing anything.
    check(format, options, &place)?;
    disk.limit(Bounds::new(place.clone(), 0..0));
    // If it is cut short, what there was is not taken for a volume with something of each.
    disk.write(place.start, &[0; SECTOR])?;
    disk.flush()?;
    let mut disk = match format {
        Format::Fat32 => fat::format_at(disk, place.clone(), options)?,
        Format::ExFat => exfat::format(disk, place.clone(), &label, options.cluster)?,
        Format::Ntfs => ntfs::format_at(disk, place.clone(), options)?,
    };

    let mut table = [0; SECTOR];
    let at = match target.line {
        Line::None => return Ok(disk),
        Line::Old(at) => {
            disk.read(0, &mut table)?;
            at
        }
        Line::New => 0,
    };
    let line = &mut table[TABLE + at * LINE..][..LINE];
    line[1..4].fill(0xFF); // no CHS address: the LBA one is used
    line[4] = if format == Format::Fat32 { 0x0C } else { 0x07 };
    line[5..8].fill(0xFF);
    put32(line, 8, place.start);
    put32(line, 12, place.end - place.start);
    table[510..].copy_from_slice(&SIGNATURE);
    disk.limit(Bounds::new(0..1, 0..0));
    disk.write(0, &table)?;
    disk.flush()?;
    disk.limit(Bounds::default());
    Ok(disk)
}

/// Whether a volume like that fits there.
fn check(format: Format, options: &FormatOptions, place: &Range<u32>) -> Result {
    const MEGABYTE: usize = 2048;
    const FORBIDDEN: &str = "\"&*+,./:;<=>?[\\]^|";
    let sectors = place.len();
    let unit = options.cluster;
    let length = options.label.encode_utf16().count();
    let (least, longest) = match format {
        // It needs 65525 clusters to be one.
        Format::Fat32 => (34 * MEGABYTE.max(unit.unwrap_or(1) as usize * 1984), 11),
        Format::ExFat => (4 * MEGABYTE, exfat::LONGEST_LABEL),
        Format::Ntfs => (17 * MEGABYTE, 32),
    };
    if sectors < least {
        return Err(Status::DISK_FULL);
    }
    let is_letter = |c: char| match format {
        Format::Fat32 => (' '..='~').contains(&c) && !FORBIDDEN.contains(c),
        _ => c >= ' ',
    };
    if length > longest || !options.label.chars().all(is_letter) {
        return Err(Status::INVALID_VOLUME_LABEL);
    }
    let is_unit = match (format, unit) {
        (_, None) => true,
        (Format::Ntfs, Some(unit)) => unit == 8,
        (Format::Fat32, Some(unit)) => unit.is_power_of_two() && unit <= 128,
        (Format::ExFat, Some(unit)) => unit.is_power_of_two() && unit <= 1 << 16,
    };
    match is_unit {
        true => Ok(()),
        false => Err(Status::INVALID_PARAMETER),
    }
}
