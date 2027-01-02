//! An empty exFAT volume.

use super::set::{BITMAP, ENTRY, LABEL, UPCASE, put64};
use super::{BOOT_SECTORS, END_OF_CHAIN, FIRST_CLUSTER, sum_boot, sum_table};
use crate::fs::bounds::Bounds;
use crate::fs::disk::{Disk, SECTOR};
use crate::fs::fat::put32;
use crate::fs::ntfs::upcase;
use crate::time;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;

/// The label takes up to this.
pub const LONGEST_LABEL: usize = 11;

/// Sectors of each cluster, as Windows chooses them.
fn usual_unit(sectors: u32) -> u32 {
    match sectors {
        0..=0x8_0000 => 8,
        0x8_0001..=0x400_0000 => 64,
        _ => 256,
    }
}

/// The uppercase table, without the long runs of letters that are their own.
fn short_table() -> Vec<u8> {
    const SAME: u16 = 0xFFFF;
    const WORTH_IT: usize = 3;
    let table = upcase::table();
    let mut short: Vec<u16> = Vec::new();
    let mut at = 0;
    while at < table.len() {
        let rest = (at..).zip(&table[at..]);
        let same = rest.take_while(|&(unit, &upper)| unit == upper as usize);
        let count = same.count().min(SAME as usize - 1);
        match count {
            0 => {
                short.push(table[at]);
                at += 1;
            }
            1..WORTH_IT => {
                short.extend(&table[at..at + count]);
                at += count;
            }
            _ => {
                short.extend([SAME, count as u16]);
                at += count;
            }
        }
    }
    short.into_iter().flat_map(u16::to_le_bytes).collect()
}

/// Makes an empty volume in those sectors and writes nowhere else. What says that it is one goes last.
pub fn format(
    mut disk: Disk,
    place: Range<u32>,
    label: &[u16],
    unit: Option<u32>,
) -> Result<Disk, Status> {
    const MIN_SECTORS: u32 = 2048;
    const MAX_CLUSTERS: u32 = 0xFFFF_FFF5;
    let sectors = place.end.saturating_sub(place.start);
    let unit = unit.unwrap_or(usual_unit(sectors));
    if label.len() > LONGEST_LABEL {
        return Err(Status::INVALID_VOLUME_LABEL);
    }
    if sectors < MIN_SECTORS
        || place.end > disk.sectors
        || !unit.is_power_of_two()
        || unit > 1 << 16
    {
        return Err(Status::INVALID_PARAMETER);
    }
    // In the small ones, a megabyte of gap would be too much.
    let align = if sectors < 1 << 17 { 128 } else { 2048 };
    let fat = align;
    let most = (sectors - fat) / unit;
    let fat_sectors = (most as u64 * 4 + 8).div_ceil(SECTOR as u64) as u32;
    let heap = (fat + fat_sectors).next_multiple_of(align);
    let clusters = sectors.saturating_sub(heap) / unit;
    let bitmap = (clusters as usize).div_ceil(8);
    let table = short_table();
    let unit_size = unit as usize * SECTOR;
    let takes = |bytes: usize| bytes.div_ceil(unit_size) as u32;
    let used = takes(bitmap) + takes(table.len()) + 1;
    if clusters <= used || clusters > MAX_CLUSTERS {
        return Err(Status::DISK_FULL);
    }
    let first_table = FIRST_CLUSTER + takes(bitmap);
    let root = first_table + takes(table.len());

    disk.limit(Bounds::new(place.clone(), 0..0));
    // Nothing that was there may be taken for a volume if this is cut short.
    let zeros = alloc::vec![0; 128 * SECTOR];
    let mut clear = |from: u32, count: u32| -> Result<(), Status> {
        let mut at = from;
        while at < from + count {
            let some = (from + count - at).min(128);
            disk.write(place.start + at, &zeros[..some as usize * SECTOR])?;
            at += some;
        }
        Ok(())
    };
    clear(0, 2 * BOOT_SECTORS)?;
    clear(fat, fat_sectors)?;
    clear(heap, used * unit)?;
    disk.flush()?;

    let sector_of = |cluster: u32| place.start + heap + (cluster - FIRST_CLUSTER) * unit;
    let mut links = alloc::vec![0; (used as usize + 2).next_multiple_of(SECTOR / 4) * 4];
    put32(&mut links, 0, 0xFFFF_FFF8);
    put32(&mut links, 4, END_OF_CHAIN);
    for cluster in FIRST_CLUSTER..=root {
        let is_last = [first_table - 1, root - 1, root].contains(&cluster);
        let next = if is_last { END_OF_CHAIN } else { cluster + 1 };
        put32(&mut links, cluster as usize * 4, next);
    }
    disk.write(place.start + fat, &links)?;

    let mut bits = alloc::vec![0; bitmap.next_multiple_of(SECTOR)];
    (0..used as usize).for_each(|at| bits[at / 8] |= 1 << (at % 8));
    disk.write(sector_of(FIRST_CLUSTER), &bits)?;
    let mut padded = table.clone();
    padded.resize(table.len().next_multiple_of(SECTOR), 0);
    disk.write(sector_of(first_table), &padded)?;

    let mut folder = [0; SECTOR];
    let [name, map, letters] = [0, 1, 2].map(|at| at * ENTRY);
    folder[name] = LABEL & if label.is_empty() { 0x7F } else { 0xFF };
    folder[name + 1] = label.len() as u8;
    for (pair, unit) in folder[name + 2..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(label)
    {
        *pair = unit.to_le_bytes();
    }
    folder[map] = BITMAP;
    put32(&mut folder, map + 20, FIRST_CLUSTER);
    put64(&mut folder, map + 24, bitmap as u64);
    folder[letters] = UPCASE;
    put32(&mut folder, letters + 4, sum_table(&table));
    put32(&mut folder, letters + 20, first_table);
    put64(&mut folder, letters + 24, table.len() as u64);
    disk.write(sector_of(root), &folder)?;
    disk.flush()?;

    let mut region = alloc::vec![0; BOOT_SECTORS as usize * SECTOR];
    region[..11].copy_from_slice(b"\xEB\x76\x90EXFAT   ");
    put64(&mut region, 64, place.start as u64);
    put64(&mut region, 72, sectors as u64);
    put32(&mut region, 80, fat);
    put32(&mut region, 84, fat_sectors);
    put32(&mut region, 88, heap);
    put32(&mut region, 92, clusters);
    put32(&mut region, 96, root);
    put32(
        &mut region,
        100,
        time::now() as u32 ^ (time::now() >> 32) as u32,
    );
    region[105] = 1; // version 1.00
    region[108] = SECTOR.trailing_zeros() as u8;
    region[109] = unit.trailing_zeros() as u8;
    region[110] = 1;
    region[111] = 0x80;
    // It starts nothing: it only stops.
    region[120..510].fill(0xF4);
    for sector in region.as_chunks_mut::<SECTOR>().0.iter_mut().take(9) {
        sector[510..].copy_from_slice(&[0x55, 0xAA]);
    }
    let (rest, last) = region.split_at_mut(11 * SECTOR);
    let sum = sum_boot(rest).to_le_bytes();
    last.as_chunks_mut().0.fill(sum);
    disk.write(place.start + BOOT_SECTORS, &region)?;
    disk.flush()?;
    disk.write(place.start, &region)?;
    disk.flush()?;
    Ok(disk)
}
