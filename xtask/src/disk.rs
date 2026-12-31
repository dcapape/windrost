//! Moves what is on a windrost disk to a larger one, with the journal from `kernel/src/fs/journal.rs`.
//!
//! If it is NTFS, it only has to be copied and given a larger partition: the kernel makes the volume
//! take it up whole on mounting it (`kernel/src/fs/ntfs/extend.rs`).
//!
//! The FAT32 ones of earlier versions have the format from `kernel/src/fs/fat.rs`. The clusters keep
//! their number, so neither files nor folders change. Only the table at the front grows, and they all
//! move by the same amount.

use crate::Result;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const SECTOR: usize = 512;
/// A fixed VHD is the contents of the disk and, at the end, this.
const FOOTER: u64 = 512;
const MAKER: &[u8] = b"MI-OS   ";
/// Where it is in the NTFS ones.
const NTFS_MAKER: usize = 84;
const JOURNAL: &[u8] = b"MIOSDIAR";
const JOURNAL_SECTOR: u64 = 1;
const CHECKSUM: usize = 24;
/// The partition table and the first entry.
const PARTITION: usize = 446;
/// The sectors copied at once.
const CHUNK: usize = 2048;

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn put32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn sectors(disk: &File) -> Result<u32> {
    Ok(((disk.metadata()?.len() - FOOTER) / SECTOR as u64) as u32)
}

/// The disk as it was, with the change a journal entry would have pointed to already made.
struct Old {
    file: File,
    changed: BTreeMap<u64, Vec<u8>>,
}

impl Old {
    fn open(path: &Path) -> Result<Self> {
        let mut old = Self {
            file: File::open(path)?,
            changed: BTreeMap::new(),
        };
        let header = old.read(JOURNAL_SECTOR, 1)?;
        let count = u32_at(&header, 16) as usize;
        if !header.starts_with(JOURNAL) || !(1..=2000).contains(&count) {
            return Ok(old);
        }
        let table = count.div_ceil(SECTOR / 4);
        let mut data = old.read(JOURNAL_SECTOR, 1 + table + count)?;
        let expected = data[CHECKSUM..CHECKSUM + 8].to_vec();
        data[CHECKSUM..CHECKSUM + 8].fill(0);
        if checksum(&data).to_le_bytes() != *expected {
            return Ok(old);
        }
        let (numbers, contents) = data[SECTOR..].split_at(table * SECTOR);
        for (i, content) in contents.chunks(SECTOR).enumerate() {
            let number = u32_at(numbers, i * 4) as u64;
            old.changed.insert(number, content.to_vec());
        }
        Ok(old)
    }

    fn read(&mut self, sector: u64, count: usize) -> Result<Vec<u8>> {
        let mut data = vec![0; count * SECTOR];
        self.file.seek(SeekFrom::Start(sector * SECTOR as u64))?;
        self.file.read_exact(&mut data)?;
        for (number, changed) in self.changed.range(sector..sector + count as u64) {
            let at = (number - sector) as usize * SECTOR;
            data[at..at + SECTOR].copy_from_slice(changed);
        }
        Ok(data)
    }
}

/// The journal checksum, as the kernel computes it.
fn checksum(data: &[u8]) -> u64 {
    let (words, _) = data.as_chunks();
    words.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &word| {
        let word = u64::from_le_bytes(word);
        let mixed = (hash ^ word).wrapping_mul(0x0000_0100_0000_01B3);
        mixed ^ mixed >> 32
    })
}

fn write(disk: &mut File, sector: u64, data: &[u8]) -> Result {
    // The new disk is all zeroes: what has nothing in it need not be written.
    if data.iter().any(|&byte| byte != 0) {
        disk.seek(SeekFrom::Start(sector * SECTOR as u64))?;
        disk.write_all(data)?;
    }
    Ok(())
}

/// Leaves in a blank disk the permission to format it, as `permission` of `kernel/src/fs/volume.rs`
/// expects it: without it, windrost does not touch one that is not its own.
pub fn allow_format(path: &Path) -> Result {
    let mut disk = File::options().read(true).write(true).open(path)?;
    let mut sector = [0; SECTOR];
    disk.read_exact(&mut sector)?;
    if sector != [0; SECTOR] {
        return Err(format!("{} is not blank", path.display()).into());
    }
    let permission = permission(&disk)?;
    disk.seek(SeekFrom::Start(0))?;
    disk.write_all(&permission)?;
    Ok(disk.sync_all()?)
}

fn permission(disk: &File) -> Result<[u8; SECTOR]> {
    let mut sector = [0; SECTOR];
    sector[..16].copy_from_slice(b"MI-OS: FORMATEAR");
    put32(&mut sector, 16, sectors(disk)?);
    Ok(sector)
}

/// Whether a disk is as `allow_format` left it.
pub fn is_unused(path: &Path) -> Result<bool> {
    let disk = File::open(path)?;
    let mut expected = permission(&disk)?.to_vec();
    let mut left = u64::from(sectors(&disk)?) * SECTOR as u64;
    let mut disk = disk;
    disk.seek(SeekFrom::Start(0))?;
    expected.resize(1 << 20, 0);
    let mut data = vec![0; expected.len()];
    while left > 0 {
        let size = left.min(data.len() as u64) as usize;
        disk.read_exact(&mut data[..size])?;
        if data[..size] != expected[..size] {
            return Ok(false);
        }
        expected[..SECTOR].fill(0);
        left -= size as u64;
    }
    Ok(true)
}

/// Copies the `from` disk to `to`, which is blank and larger. If `from` is not a windrost disk,
/// it does nothing and returns `false`.
pub fn grow(from: &Path, to: &Path) -> Result<bool> {
    let mut old = Old::open(from)?;
    let mut new = File::options().read(true).write(true).open(to)?;
    let mut table = old.read(0, 1)?;
    let start = u32_at(&table, PARTITION + 8);
    if table[510..] != [0x55, 0xAA] || start < 2048 {
        return Ok(false);
    }
    let mut boot = old.read(start as u64, 1)?;
    let total = sectors(&new)?
        .checked_sub(start)
        .ok_or("the new disk is too small")?;
    if boot[3..11] == *b"NTFS    " && boot[NTFS_MAKER..].starts_with(MAKER) {
        let length = u32_at(&table, PARTITION + 12);
        if total < length {
            return Ok(false);
        }
        copy(&mut old, &mut new, start, length)?;
        return finish(&mut new, &mut table, total);
    }
    if boot[3..11] != *MAKER || total < u32_at(&boot, 32) {
        return Ok(false);
    }

    let reserved = u16::from_le_bytes([boot[14], boot[15]]) as u32;
    let (per_cluster, copies) = (boot[13] as u32, boot[16] as u32);
    let old_table = u32_at(&boot, 36);
    let old_data = reserved + copies * old_table;
    let clusters = (u32_at(&boot, 32) - old_data) / per_cluster;
    // The same calculation the kernel makes when formatting.
    let new_table = (total - reserved).div_ceil((256 * per_cluster + copies) / 2);
    let new_data = reserved + copies * new_table;
    let place = |sector: u32| (start + sector) as u64;

    // The entries of the clusters that existed. Behind them, the new ones are free.
    let mut entries = old.read(place(reserved), old_table as usize)?;
    entries.truncate((clusters as usize + 2) * 4);
    for copy in 0..copies {
        write(&mut new, place(reserved + copy * new_table), &entries)?;
    }
    let mut done = 0;
    while done < clusters * per_cluster {
        let count = (clusters * per_cluster - done).min(CHUNK as u32);
        let data = old.read(place(old_data + done), count as usize)?;
        write(&mut new, place(new_data + done), &data)?;
        done += count;
    }

    put32(&mut boot, 32, total);
    put32(&mut boot, 36, new_table);
    let mut info = old.read(place(1), 1)?;
    // The free space, without calculating it.
    info[488..496].fill(0xFF);
    for copy in [0, 6] {
        write(&mut new, place(copy), &boot)?;
        write(&mut new, place(copy + 1), &info)?;
    }
    finish(&mut new, &mut table, total)
}

/// Some sectors, to the same place of the other disk.
fn copy(old: &mut Old, new: &mut File, start: u32, length: u32) -> Result {
    let mut done = 0;
    while done < length {
        let count = (length - done).min(CHUNK as u32);
        let at = (start + done) as u64;
        write(new, at, &old.read(at, count as usize)?)?;
        done += count;
    }
    Ok(())
}

/// Last of all: until here, the new disk still looks blank.
fn finish(new: &mut File, table: &mut [u8], total: u32) -> Result<bool> {
    new.sync_all()?;
    put32(table, PARTITION + 12, total);
    write(new, 0, table)?;
    new.sync_all()?;
    Ok(true)
}
