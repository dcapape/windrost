//! Disks of someone else for the tests: windrost must not change anything in them.

use crate::{Result, stick, vbox};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const SECTOR: usize = 512;
const MEGABYTES: u32 = 64;
/// Where the volume of those that have one starts.
const START: u32 = 2048;

/// Each one, with its name.
pub const KINDS: [(&str, Kind); 5] = [
    ("blank", Kind::Blank),
    ("blank-start", Kind::BlankStart),
    ("mbr", Kind::Mbr),
    ("gpt", Kind::Gpt),
    ("hybrid", Kind::Hybrid),
];

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Blank,
    /// The first sector is blank, but not the following ones, as when a volume takes up a whole disk.
    BlankStart,
    /// With a FAT32 partition that is not of windrost.
    Mbr,
    Gpt,
    /// GPT, and also in the old table: the volume even has the mark of windrost.
    Hybrid,
}

const SHAPE: stick::Shape = stick::Shape {
    name: "foreign",
    megabytes: MEGABYTES,
    start: START,
    per_cluster: 1,
    label: "DE OTRO",
};

fn write(disk: &mut File, sector: u32, data: &[u8]) -> Result {
    disk.seek(SeekFrom::Start(u64::from(sector) * SECTOR as u64))?;
    Ok(disk.write_all(data)?)
}

pub fn make(path: &Path, kind: Kind) -> Result {
    if matches!(kind, Kind::Blank | Kind::BlankStart) {
        vbox::create_test_disk(path, MEGABYTES)?;
    } else {
        let files = [("suyo.txt", b"esto no es de windrost".to_vec())];
        stick::make_at(&SHAPE, path, &files)?;
    }
    let mut disk = File::options().read(true).write(true).open(path)?;
    if kind == Kind::BlankStart {
        let data: Vec<u8> = (0..4 << 20_u32).map(|at| (at % 253) as u8 | 1).collect();
        write(&mut disk, 1, &data)?;
        write(&mut disk, 40 << 11, &data)?;
    }
    if matches!(kind, Kind::Gpt | Kind::Hybrid) {
        const PROTECTIVE: u8 = 0xEE;
        const TABLE: usize = 446;
        let total = MEGABYTES << 11;
        let mut first = [0; SECTOR];
        let mut entry = |at: usize, kind: u8, start: u32, length: u32| {
            let place = &mut first[TABLE + at * 16..][..16];
            place[4] = kind;
            place[8..12].copy_from_slice(&start.to_le_bytes());
            place[12..].copy_from_slice(&length.to_le_bytes());
        };
        if kind == Kind::Hybrid {
            entry(0, PROTECTIVE, 1, START - 1);
            entry(1, 0x0C, START, total - START);
        } else {
            entry(0, PROTECTIVE, 1, total - 1);
        }
        first[510..].copy_from_slice(&[0x55, 0xAA]);
        write(&mut disk, 0, &first)?;
        // The header and the partitions, both at the beginning and at the end. windrost does not read
        // them: what matters is that there is something there.
        let mut table = vec![0xC3; 33 * SECTOR];
        table[..8].copy_from_slice(b"EFI PART");
        write(&mut disk, 1, &table)?;
        write(&mut disk, total - 33, &table)?;
    }
    if kind == Kind::Hybrid {
        for copy in [0, 6] {
            let at = u64::from(START + copy) * SECTOR as u64 + 3;
            disk.seek(SeekFrom::Start(at))?;
            disk.write_all(b"MI-OS   ")?;
        }
    }
    Ok(())
}

/// Everything that the disk has, without what the file has at the end.
pub fn contents(path: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let disk = File::open(path)?;
    disk.take(u64::from(MEGABYTES) << 20)
        .read_to_end(&mut data)?;
    if data.len() != (MEGABYTES as usize) << 20 || fs::metadata(path)?.len() <= data.len() as u64 {
        return Err("the disk is not as large as it was".into());
    }
    Ok(data)
}

/// The sectors that are not the same.
pub fn changed(before: &[u8], after: &[u8]) -> Vec<usize> {
    let pairs = before.chunks(SECTOR).zip(after.chunks(SECTOR));
    let pairs = pairs.enumerate().filter(|(_, (one, other))| one != other);
    pairs.map(|(sector, _)| sector).collect()
}
