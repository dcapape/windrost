//! exFAT volume, according to Microsoft's specification ("exFAT file system specification"). It is the
//! format of the USB sticks and memory cards of more than 32 GB.
//!
//! It has no journal, neither its own nor ours: the sticks are of other systems too. What is changed is
//! gathered in memory and saved in steps, each one whole on the disk before the next (see `shape`):
//!
//! 1. the volume says that it is in use;
//! 2. what is taken: the bitmap, still with what is going to be freed, and the new chains;
//! 3. the folders, still with what is going to be deleted;
//! 4. what is deleted goes from the folders;
//! 5. what is freed goes from the bitmap, and the chains are cut.
//!
//! A cut in between leaves, at worst, clusters in use that are of nobody, or a file that was being moved
//! in both places. No file is ever left with clusters that are given to another one. After a while
//! without changes the volume stops saying that it is in use.
//!
//! Anything that is not right leaves the volume only for reading.

mod check;
mod format;
mod set;

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::fat::{self, DIRECTORY, Entry, Location, is_valid_name, put32, u32_at};
use super::flight::{Flight, Segment};
use super::journal::{Journal, Tables};
use super::volume::OnlyRead;
use crate::time;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;
pub use format::{LONGEST_LABEL, format};
use set::{ENTRY, Found, IN_USE, LABEL, Set, UNUSED, look, u64_at};

type Result<T = ()> = core::result::Result<T, Status>;

/// Those of the main region, which has a copy behind.
const BOOT_SECTORS: u32 = 12;
const FIRST_CLUSTER: u32 = 2;
const END_OF_CHAIN: u32 = u32::MAX;
/// Of a folder, as the specification says.
const MAX_FOLDER: u64 = 256 << 20;
/// Where the boot sector says how the volume is, and the bits of it.
const FLAGS: usize = 106;
const SECOND_TABLE: u8 = 1;
const DIRTY: u8 = 2;
const MEDIA_FAILURE: u8 = 4;
/// Where it says how full it is.
const PERCENT: usize = 112;
const SAVING_STEPS: usize = 4;

/// Clusters one after another, and which of the file is the first one.
#[derive(Clone, Copy, Debug)]
struct Run {
    at: u32,
    place: u32,
    count: u32,
}

/// A file or a folder, as its set says.
#[derive(Clone)]
struct File {
    place: Location,
    /// Empty in the root.
    set: Set,
    runs: Vec<Run>,
    size: u64,
    /// Up to where it has been written: the rest is zeros, whatever the disk has.
    valid: u64,
    /// The cluster table says nothing of it.
    is_contiguous: bool,
}

impl File {
    fn first(&self) -> u32 {
        self.runs.first().map_or(0, |run| run.place)
    }

    fn clusters(&self) -> u32 {
        self.runs.last().map_or(0, |run| run.at + run.count)
    }

    fn last(&self) -> Option<u32> {
        self.runs.last().map(|run| run.place + run.count - 1)
    }

    fn is_root(&self) -> bool {
        self.set.0.is_empty()
    }

    fn is_folder(&self) -> bool {
        self.is_root() || self.set.attributes() & DIRECTORY != 0
    }
}

pub struct Volume {
    journal: Journal,
    /// As it is in the disk.
    boot: [u8; SECTOR],
    start: u32,
    table: Range<u32>,
    /// Where the clusters start, and how many sectors each one has.
    heap: u32,
    unit_sectors: u32,
    clusters: u32,
    root: u32,
    /// Where the bitmap is, and all of it.
    bitmap: Vec<Run>,
    bits: Vec<u8>,
    free: u32,
    next_free: u32,
    upcase: Vec<u16>,
    /// Clusters that have been freed and not yet saved: beginning and end of each run. They cannot be
    /// reused, because a power cut would return them to their owner.
    released: BTreeMap<u32, u32>,
    released_count: u32,
    /// What goes last: the sector, the place in it and what was there.
    late: BTreeMap<u32, BTreeMap<usize, [u8; 4]>>,
    /// The names that go last, in capitals, with their folders.
    late_names: BTreeSet<(u32, Vec<u16>)>,
    files: BTreeMap<u64, Arc<File>>,
    /// Where the entry of each folder is, from its first cluster.
    folders: BTreeMap<u32, Location>,
    /// The last folder used, whole.
    folder: Option<(u32, Vec<u8>)>,
    marked: bool,
    /// The mark was there already, and it is not ours to remove.
    keeps_mark: bool,
    /// Times that there has been nothing to save.
    idle: u32,
    only_read: Option<OnlyRead>,
}

/// Whether the volume of a disk is exFAT.
pub fn is_there(disk: &mut Disk) -> Result<bool> {
    Ok(find_place(disk)?.is_some())
}

/// The first partition, or the whole disk if it has no table.
fn find_place(disk: &mut Disk) -> Result<Option<Range<u32>>> {
    let mut boot = [0; SECTOR];
    disk.read(0, &mut boot)?;
    if is_boot(&boot) {
        return Ok(Some(0..disk.sectors));
    }
    let Ok(place) = fat::find_partition(disk, &[0x07]) else {
        return Ok(None);
    };
    let end = place.start as u64 + place.length as u64;
    if end > disk.sectors as u64 {
        return Ok(None);
    }
    disk.read(place.start, &mut boot)?;
    Ok(is_boot(&boot).then_some(place.start..end as u32))
}

fn is_boot(sector: &[u8]) -> bool {
    sector[..11] == *b"\xEB\x76\x90EXFAT   " && sector[510..] == [0x55, 0xAA]
}

/// The checksum of the boot sectors, without what changes with the use.
fn sum_boot(sectors: &[u8]) -> u32 {
    let changes = |at: usize| matches!(at, 106 | 107 | PERCENT);
    let bytes = sectors.iter().enumerate().filter(|&(at, _)| !changes(at));
    bytes.fold(0, |sum: u32, (_, &byte)| {
        sum.rotate_right(1).wrapping_add(byte as u32)
    })
}

fn sum_table(table: &[u8]) -> u32 {
    table.iter().fold(0, |sum: u32, &byte| {
        sum.rotate_right(1).wrapping_add(byte as u32)
    })
}

/// The uppercase table, which may leave out the letters that are their own.
fn read_table(data: &[u8]) -> Option<Vec<u16>> {
    const UNITS: usize = 1 << 16;
    let mut units = data.as_chunks::<2>().0.iter();
    let mut next = || units.next().map(|&pair| u16::from_le_bytes(pair));
    let mut table = Vec::with_capacity(UNITS);
    while let Some(unit) = next() {
        match (unit, table.len()) {
            (0xFFFF, at) if at != UNITS - 1 => {
                let end = at + next()? as usize;
                table.extend((at..end.min(UNITS)).map(|unit| unit as u16));
            }
            _ => table.push(unit),
        }
    }
    // Those that are missing are their own.
    (table.len()..UNITS).for_each(|unit| table.push(unit as u16));
    let is_usual = |unit: usize| table[unit] == (unit as u8).to_ascii_uppercase() as u16;
    (table.len() == UNITS && (0..128).all(is_usual)).then_some(table)
}

/// The bits of some clusters, in one of the sectors of the bitmap.
fn with_released(released: &BTreeMap<u32, u32>, index: u32, data: &[u8; SECTOR]) -> [u8; SECTOR] {
    const PER_SECTOR: u32 = SECTOR as u32 * 8;
    let mut data = *data;
    let start = FIRST_CLUSTER as u64 + index as u64 * PER_SECTOR as u64;
    let end = start + PER_SECTOR as u64;
    let before = released.range(..end.min(u32::MAX as u64) as u32).rev();
    for (&first, &last) in before.take_while(|&(_, &last)| last as u64 > start) {
        for cluster in (first as u64).max(start)..(last as u64).min(end) {
            let bit = (cluster - start) as usize;
            data[bit / 8] |= 1 << (bit % 8);
        }
    }
    data
}

impl Volume {
    /// Opens the volume of a disk of anyone's.
    pub fn open(mut disk: Disk) -> Result<Self> {
        let foreign = Status::UNRECOGNIZED_VOLUME;
        disk.limit(Bounds::default());
        let place = find_place(&mut disk)?.ok_or(foreign)?;
        let mut region = alloc::vec![0; BOOT_SECTORS as usize * SECTOR];
        if place.len() < region.len() / SECTOR * 2 {
            return Err(Status::FILE_CORRUPT);
        }
        disk.read(place.start, &mut region)?;
        let mut boot = [0; SECTOR];
        boot.copy_from_slice(&region[..SECTOR]);
        // Version 1, sectors of 512 bytes and a single table.
        if boot[105] != 1 || 1 << boot[108].min(31) != SECTOR as u32 || boot[110] != 1 {
            return Err(foreign);
        }
        let [fat, fat_sectors, heap, clusters, root] =
            [80, 84, 88, 92, 96].map(|at| u32_at(&boot, at));
        let length = u64_at(&boot, 72);
        let unit_sectors = 1_u32.checked_shl(boot[109] as u32).unwrap_or(0);
        let heap_end = heap as u64 + clusters as u64 * unit_sectors as u64;
        let is_right = length <= place.len() as u64
            && (1..=1 << 16).contains(&unit_sectors)
            && fat >= 2 * BOOT_SECTORS
            && fat as u64 + fat_sectors as u64 <= heap as u64
            && fat_sectors as u64 * (SECTOR as u64 / 4) >= clusters as u64 + 2
            && clusters > 0
            && heap_end <= length
            && (FIRST_CLUSTER..FIRST_CLUSTER + clusters).contains(&root)
            && boot[FLAGS] & SECOND_TABLE == 0;
        if !is_right {
            return Err(Status::FILE_CORRUPT);
        }
        let end = place.start + length as u32;
        disk.limit(Bounds::new(place.start..end, 0..0));
        let tables = Tables {
            start: place.start,
            sectors: 0,
            count: 1,
            end,
            // It has none.
            journal: 0,
        };
        let table = place.start + fat;
        let mut volume = Self {
            journal: Journal::open(disk, tables, false, false)?,
            boot,
            start: place.start,
            table: table..table + fat_sectors,
            heap: place.start + heap,
            unit_sectors,
            clusters,
            root,
            bitmap: Vec::new(),
            bits: Vec::new(),
            free: 0,
            next_free: FIRST_CLUSTER,
            upcase: Vec::new(),
            released: BTreeMap::new(),
            released_count: 0,
            late: BTreeMap::new(),
            late_names: BTreeSet::new(),
            files: BTreeMap::new(),
            folders: BTreeMap::new(),
            folder: None,
            marked: false,
            keeps_mark: false,
            idle: 0,
            only_read: None,
        };
        let sum = sum_boot(&region[..11 * SECTOR]).to_le_bytes();
        let sums = region[11 * SECTOR..].as_chunks().0;
        if boot[FLAGS] & MEDIA_FAILURE != 0 || sums.iter().any(|&other| other != sum) {
            volume.only_read = Some(OnlyRead::Damaged);
        }
        volume.load_tables()?;
        if boot[FLAGS] & DIRTY != 0 {
            (volume.marked, volume.keeps_mark) = (true, true);
            volume.look_over()?;
        }
        Ok(volume)
    }

    /// Finds the bitmap and the uppercase table, which are in the root.
    fn load_tables(&mut self) -> Result {
        // It is the one that says which clusters are in use: the root is read before.
        let root = self.load_root()?;
        let folder = self.contents_of(&root)?;
        let entries = folder.as_chunks::<ENTRY>().0.iter();
        let entries: Vec<&[u8; ENTRY]> = entries.take_while(|raw| raw[0] != 0).collect();
        let find = |kind| entries.iter().find(|raw| raw[0] == kind);
        let bitmap = find(set::BITMAP).ok_or(Status::FILE_CORRUPT)?;
        let (first, size) = (u32_at(*bitmap, 20), u64_at(*bitmap, 24));
        if size < (self.clusters as u64).div_ceil(8) {
            return Err(Status::FILE_CORRUPT);
        }
        /// Sixteen million clusters for each two megabytes.
        const LARGEST: u64 = 64 << 20;
        let size = (self.clusters as u64).div_ceil(8);
        if size > LARGEST {
            return Err(Status::UNRECOGNIZED_VOLUME);
        }
        self.bitmap = self.chain(first, Some(self.units_for(size)))?;
        let mut bits = alloc::vec![0; size as usize];
        self.read_runs(&self.bitmap.clone(), 0, &mut bits)?;
        // What is left over in the last byte is of nobody.
        if let (Some(last), rest @ 1..) = (bits.last_mut(), self.clusters % 8) {
            *last &= (1 << rest) - 1;
        }
        let used: u32 = bits.iter().map(|byte| byte.count_ones()).sum();
        (self.bits, self.free) = (bits, self.clusters - used);

        let table = find(set::UPCASE).ok_or(Status::FILE_CORRUPT)?;
        let (sum, first, size) = (u32_at(*table, 4), u32_at(*table, 20), u64_at(*table, 24));
        const LARGEST_TABLE: u64 = 2 << 16;
        if !(1..=LARGEST_TABLE).contains(&size) {
            return Err(Status::FILE_CORRUPT);
        }
        let runs = self.chain(first, Some(self.units_for(size)))?;
        let mut data = alloc::vec![0; size as usize];
        self.read_runs(&runs, 0, &mut data)?;
        let right = read_table(&data).filter(|_| sum_table(&data) == sum);
        self.upcase = match right {
            Some(table) => table,
            None => {
                self.only_read = Some(OnlyRead::Damaged);
                super::ntfs::upcase::table()
            }
        };
        let own = self.bitmap.iter().chain(&runs).chain(&root.runs);
        if !own
            .copied()
            .collect::<Vec<_>>()
            .iter()
            .all(|run| self.is_taken(run))
        {
            self.only_read = Some(OnlyRead::Damaged);
        }
        self.files.insert(0, Arc::new(root));
        self.folder(self.root)?;
        Ok(())
    }

    /// Whoever used it before did not finish: it is only changed if everything in it is right. The mark
    /// stays, so that the system that it is from goes over it.
    fn look_over(&mut self) -> Result {
        let found = self.inspect()?;
        if !found.problems.is_empty() {
            self.only_read.get_or_insert(OnlyRead::Damaged);
        }
        Ok(())
    }

    /// Why it cannot be changed, if it cannot.
    pub fn only_read(&self) -> Option<OnlyRead> {
        self.only_read
    }

    fn check_writable(&self) -> Result {
        match self.only_read {
            Some(_) => Err(Status::MEDIA_WRITE_PROTECTED),
            None => Ok(()),
        }
    }

    // --- Saving ---

    /// Saves all the changes. When it returns, they can no longer be lost.
    pub fn flush(&mut self) -> Result {
        if self.journal.is_empty() {
            return self.journal.commit();
        }
        self.idle = 0;
        if !self.marked {
            self.set_mark(true)?;
        }
        let (table, heap, unit) = (&self.table, self.heap, self.unit_sectors);
        let (late, released) = (&self.late, &self.released);
        let bitmap = self.bitmap.iter().map(|run| {
            let first = heap + (run.place - FIRST_CLUSTER) * unit;
            (first..first + run.count * unit, run.at * unit)
        });
        let bitmap: Vec<(Range<u32>, u32)> = bitmap.collect();
        self.journal
            .commit_in_steps(SAVING_STEPS, |step, sector, data| {
                let before = late.get(&sector).map(|old| {
                    let mut before = *data;
                    for (&at, old) in old {
                        before[at..at + 4].copy_from_slice(old);
                    }
                    before
                });
                let mut pieces = bitmap.iter();
                if let Some((run, index)) = pieces.find(|(run, _)| run.contains(&sector)) {
                    let before = with_released(released, index + sector - run.start, data);
                    return match step {
                        0 => Some(before),
                        3 => (before != *data).then_some(*data),
                        _ => None,
                    };
                }
                let (first, last) = match table.contains(&sector) {
                    true => (0, 3),
                    false => (1, 2),
                };
                match step {
                    _ if step == first => Some(before.unwrap_or(*data)),
                    _ if step == last => before.map(|_| *data),
                    _ => None,
                }
            })?;
        self.late.clear();
        self.late_names.clear();
        if !self.released.is_empty() {
            // Nobody is still reading them.
            self.journal.wait_for_flights();
            self.released.clear();
            self.released_count = 0;
        }
        Ok(())
    }

    /// Saves whatever has changed since the last time. It has to be called every so often.
    pub fn tick(&mut self) -> Result {
        const A_WHILE: u32 = 4;
        if !self.journal.is_empty() {
            return self.flush();
        }
        self.journal.commit()?;
        self.idle = self.idle.saturating_add(1);
        match self.idle >= A_WHILE {
            true => self.set_mark(false),
            false => Ok(()),
        }
    }

    /// Saves everything and leaves the disk as any other system expects it.
    pub fn finish(&mut self) -> Result {
        self.flush()?;
        self.set_mark(false)
    }

    /// Says in the volume whether it is in use. It is on the disk when it returns.
    fn set_mark(&mut self, is_used: bool) -> Result {
        if self.marked == is_used || !is_used && (self.keeps_mark || self.only_read.is_some()) {
            return Ok(());
        }
        let used = (self.clusters - self.free) as u64;
        self.boot[PERCENT] = (used * 100 / self.clusters as u64) as u8;
        match is_used {
            true => self.boot[FLAGS] |= DIRTY,
            false => self.boot[FLAGS] &= !DIRTY,
        }
        self.journal.write(self.start, &self.boot)?;
        self.journal.sync()?;
        self.marked = is_used;
        Ok(())
    }

    pub fn make_room(&mut self) -> Result {
        match self.journal.is_filling() {
            true => self.flush(),
            false => Ok(()),
        }
    }

    /// Does something that is already known to fit. If the disk fails halfway, nothing of it is saved,
    /// and nothing else is changed.
    fn change<T>(&mut self, action: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.journal.begin();
        let result = action(self);
        match &result {
            Ok(_) => self.journal.accept(),
            Err(_) => {
                self.journal.take_back();
                self.only_read = Some(OnlyRead::Failed);
                self.files.clear();
                self.folder = None;
            }
        }
        let result = result?;
        if self.journal.has_many() {
            self.flush()?;
        }
        Ok(result)
    }

    pub fn unmount(mut self) -> Result<Disk> {
        self.finish()?;
        self.journal.wait_for_flights();
        Ok(self.journal.into_disk())
    }

    // --- Clusters ---

    pub fn geometry(&self) -> (u32, u32) {
        (self.clusters, self.unit_sectors)
    }

    pub fn unit(&self) -> usize {
        self.unit_sectors as usize * SECTOR
    }

    pub fn capacity(&self) -> u64 {
        self.clusters as u64 * self.unit() as u64
    }

    pub fn free_clusters(&mut self) -> Result<u32> {
        Ok(self.free)
    }

    /// How many clusters that many bytes take.
    fn units_for(&self, size: u64) -> u32 {
        size.div_ceil(self.unit() as u64).min(u32::MAX as u64) as u32
    }

    fn sector_of(&self, cluster: u32) -> u32 {
        self.heap + (cluster - FIRST_CLUSTER) * self.unit_sectors
    }

    fn is_cluster(&self, cluster: u32) -> bool {
        cluster
            .checked_sub(FIRST_CLUSTER)
            .is_some_and(|at| at < self.clusters)
    }

    fn is_used(&self, cluster: u32) -> bool {
        let at = (cluster - FIRST_CLUSTER) as usize;
        self.bits[at / 8] >> (at % 8) & 1 != 0
    }

    fn is_taken(&self, run: &Run) -> bool {
        (run.place..run.place + run.count).all(|cluster| self.is_used(cluster))
    }

    fn is_released(&self, cluster: u32) -> bool {
        let before = self.released.range(..=cluster).next_back();
        before.is_some_and(|(_, &end)| cluster < end)
    }

    /// The clusters of a file whose chain is in the table, from the first one: that many, or until it
    /// ends.
    fn chain(&mut self, first: u32, count: Option<u32>) -> Result<Vec<Run>> {
        let mut runs: Vec<Run> = Vec::new();
        let (mut cluster, mut total) = (first, 0);
        let mut known = (0, [0; SECTOR]);
        while count != Some(total) {
            // If there are more than in the volume, the chain loops back on itself.
            if !self.is_cluster(cluster) || total >= self.clusters {
                return Err(Status::FILE_CORRUPT);
            }
            match runs.last_mut() {
                Some(last) if last.place + last.count == cluster => last.count += 1,
                _ => runs.push(Run {
                    at: total,
                    place: cluster,
                    count: 1,
                }),
            }
            total += 1;
            let (sector, at) = self.place_in_table(cluster);
            if known.0 != sector {
                self.journal.read(sector, &mut known.1)?;
                known.0 = sector;
            }
            cluster = u32_at(&known.1, at);
            if cluster == END_OF_CHAIN && count.is_none() {
                break;
            }
        }
        Ok(runs)
    }

    fn place_in_table(&self, cluster: u32) -> (u32, usize) {
        const PER_SECTOR: u32 = SECTOR as u32 / 4;
        let sector = self.table.start + cluster / PER_SECTOR;
        (sector, (cluster % PER_SECTOR) as usize * 4)
    }

    /// Puts some clusters one after another in the table, and then `next`.
    fn join(&mut self, place: u32, count: u32, next: u32) -> Result {
        let (mut cluster, end) = (place, place + count);
        while cluster < end {
            let (sector, mut at) = self.place_in_table(cluster);
            let mut data = [0; SECTOR];
            self.journal.read(sector, &mut data)?;
            while at < SECTOR && cluster < end {
                let is_last = cluster + 1 == end;
                put32(&mut data, at, if is_last { next } else { cluster + 1 });
                (at, cluster) = (at + 4, cluster + 1);
            }
            self.journal.change(sector, &data);
        }
        Ok(())
    }

    /// Leaves for the end of saving what is going to change there.
    fn put_off(&mut self, sector: u32, at: usize) -> Result {
        let mut data = [0; SECTOR];
        self.journal.read(sector, &mut data)?;
        let at = at / 4 * 4;
        let old = [0, 1, 2, 3].map(|i| data[at + i]);
        self.late
            .entry(sector)
            .or_default()
            .entry(at)
            .or_insert(old);
        Ok(())
    }

    fn is_put_off(&self, sector: u32, at: usize) -> bool {
        let sector = self.late.get(&sector);
        sector.is_some_and(|late| late.contains_key(&(at / 4 * 4)))
    }

    fn set_bits(&mut self, run: Run, is_used: bool) {
        let first = (run.place - FIRST_CLUSTER) as usize;
        for at in first..first + run.count as usize {
            match is_used {
                true => self.bits[at / 8] |= 1 << (at % 8),
                false => self.bits[at / 8] &= !(1 << (at % 8)),
            }
        }
        let last = first + run.count as usize - 1;
        for index in first / 8 / SECTOR..=last / 8 / SECTOR {
            let mut data = [0; SECTOR];
            let bits = &self.bits[index * SECTOR..];
            let bits = &bits[..bits.len().min(SECTOR)];
            data[..bits.len()].copy_from_slice(bits);
            let unit = self.unit_sectors;
            let (at, inside) = (index as u32 / unit, index as u32 % unit);
            let piece = self.bitmap.partition_point(|run| run.at + run.count <= at);
            let piece = self.bitmap[piece];
            let sector = self.sector_of(piece.place + at - piece.at) + inside;
            self.journal.change(sector, &data);
        }
    }

    /// Makes sure that there are that many free clusters. Saving may free some.
    fn need(&mut self, count: u64) -> Result {
        if count > self.free as u64 {
            return Err(Status::DISK_FULL);
        }
        match count > (self.free - self.released_count) as u64 {
            true => self.flush(),
            false => Ok(()),
        }
    }

    /// Takes some clusters one after another, up to those wanted, after `near` if it can be.
    fn take(&mut self, near: Option<u32>, wanted: u32) -> Result<Run> {
        let can = |volume: &Self, cluster: u32| {
            volume.is_cluster(cluster) && !volume.is_used(cluster) && !volume.is_released(cluster)
        };
        let near = near.map(|near| near + 1).filter(|&near| can(self, near));
        let place = match near {
            Some(near) => near,
            None => {
                let first = self.next_free - FIRST_CLUSTER;
                let mut all = (0..self.clusters).map(|i| {
                    let at = (first as u64 + i as u64) % self.clusters as u64;
                    FIRST_CLUSTER + at as u32
                });
                let found = all.find(|&cluster| can(self, cluster));
                found.ok_or(Status::DISK_FULL)?
            }
        };
        let mut count = 1;
        while count < wanted && can(self, place + count) {
            count += 1;
        }
        let run = Run {
            at: 0,
            place,
            count,
        };
        self.set_bits(run, true);
        self.free -= count;
        self.next_free = match self.is_cluster(place + count) {
            true => place + count,
            false => FIRST_CLUSTER,
        };
        Ok(run)
    }

    fn release(&mut self, run: Run) {
        self.set_bits(run, false);
        self.free += run.count;
        self.released_count += run.count;
        self.released.insert(run.place, run.place + run.count);
    }

    /// Gives a file more clusters at the end, which have to be free already (see `need`).
    fn grow(&mut self, file: &mut File, mut count: u32) -> Result {
        while count > 0 {
            let run = self.take(file.last(), count)?;
            count -= run.count;
            let last = file.last();
            if last.is_none() {
                file.is_contiguous = !file.is_root();
            }
            if let Some(last) = last
                && last + 1 != run.place
                && file.is_contiguous
            {
                // Until now the table said nothing of it.
                let whole = file.runs[0];
                self.join(whole.place, whole.count, END_OF_CHAIN)?;
                file.is_contiguous = false;
            }
            if !file.is_contiguous {
                self.join(run.place, run.count, END_OF_CHAIN)?;
                if let Some(last) = last {
                    self.join(last, 1, run.place)?;
                }
            }
            let at = file.clusters();
            match file.runs.last_mut() {
                Some(last) if last.place + last.count == run.place => last.count += run.count,
                _ => file.runs.push(Run { at, ..run }),
            }
        }
        Ok(())
    }

    /// Whether the end of its chain is going to be written at the end of saving: until then, nothing
    /// else may be put there.
    fn is_cut(&self, file: &File) -> bool {
        let last = file.last().map(|last| self.place_in_table(last));
        last.is_some_and(|(sector, at)| self.is_put_off(sector, at))
    }

    fn shrink(&mut self, file: &mut File, keep: u32) -> Result {
        if keep >= file.clusters() {
            return Ok(());
        }
        while let Some(run) = file.runs.pop_if(|run| run.at + run.count > keep) {
            let kept = keep.saturating_sub(run.at);
            if kept > 0 {
                file.runs.push(Run { count: kept, ..run });
            }
            self.release(Run {
                at: 0,
                place: run.place + kept,
                count: run.count - kept,
            });
            if kept > 0 {
                break;
            }
        }
        if let Some(last) = file.last().filter(|_| !file.is_contiguous) {
            let (sector, at) = self.place_in_table(last);
            self.put_off(sector, at)?;
            self.join(last, 1, END_OF_CHAIN)?;
        }
        Ok(())
    }

    // --- Contents ---

    fn segments(&self, runs: &[Run], offset: u64, length: usize) -> Result<Vec<Segment>> {
        let unit = self.unit() as u64;
        let mut segments = Vec::new();
        let (mut at, end) = (offset, offset + length as u64);
        let mut index = runs.partition_point(|run| (run.at + run.count) as u64 * unit <= at);
        while at < end {
            let run = runs.get(index).ok_or(Status::FILE_CORRUPT)?;
            let inside = at - run.at as u64 * unit;
            let count = (run.count as u64 * unit - inside).min(end - at);
            segments.push(Segment {
                sector: self.sector_of(run.place) + (inside / SECTOR as u64) as u32,
                skip: (inside % SECTOR as u64) as usize,
                length: count as usize,
            });
            (at, index) = (at + count, index + 1);
        }
        Ok(segments)
    }

    fn read_runs(&mut self, runs: &[Run], offset: u64, mut buffer: &mut [u8]) -> Result {
        for segment in self.segments(runs, offset, buffer.len())? {
            let (part, rest) = buffer.split_at_mut(segment.length);
            buffer = rest;
            self.journal.read_segment(&segment, part)?;
        }
        Ok(())
    }

    fn write_runs(&mut self, runs: &[Run], offset: u64, mut data: &[u8]) -> Result {
        for segment in self.segments(runs, offset, data.len())? {
            let (part, rest) = data.split_at(segment.length);
            data = rest;
            self.journal.write_segment(&segment, part)?;
        }
        Ok(())
    }

    fn write_zeros(&mut self, runs: &[Run], range: Range<u64>) -> Result {
        const PIECE: u64 = 64 << 10;
        let zeros = alloc::vec![0; (range.end.saturating_sub(range.start)).min(PIECE) as usize];
        let mut at = range.start;
        while at < range.end {
            let count = (range.end - at).min(PIECE);
            self.write_runs(runs, at, &zeros[..count as usize])?;
            at += count;
        }
        Ok(())
    }

    // --- Files ---

    fn load_root(&mut self) -> Result<File> {
        let runs = self.chain(self.root, None)?;
        let size = runs.iter().map(|run| run.count as u64).sum::<u64>() * self.unit() as u64;
        Ok(File {
            place: Location::new(0),
            set: Set::default(),
            runs,
            size,
            valid: size,
            is_contiguous: false,
        })
    }

    fn load(&mut self, place: Location) -> Result<Arc<File>> {
        const MANY: usize = 256;
        if let Some(file) = self.files.get(&place.number()) {
            return Ok(file.clone());
        }
        let result = match place.number() {
            0 => self.load_root(),
            _ => self.load_file(place),
        };
        if matches!(result, Err(Status::FILE_CORRUPT)) {
            self.only_read.get_or_insert(OnlyRead::Damaged);
        }
        let file = Arc::new(result?);
        if self.files.len() >= MANY {
            self.files.clear();
        }
        self.files.insert(place.number(), file.clone());
        Ok(file)
    }

    fn load_file(&mut self, place: Location) -> Result<File> {
        let index = place.index as usize;
        let folder = self.folder(place.directory)?;
        let Found::File(count) = look(folder, index) else {
            return Err(Status::FILE_CORRUPT);
        };
        let set = Set(folder[index * ENTRY..][..count * ENTRY].to_vec());
        let (first, size, valid, is_contiguous) = set.stream();
        let count = self.units_for(size);
        if valid > size || (first == 0) != (size == 0) || count > self.clusters {
            return Err(Status::FILE_CORRUPT);
        }
        let runs = match (count, is_contiguous) {
            (0, _) => Vec::new(),
            (_, true) => {
                let last = first.checked_add(count - 1);
                if !self.is_cluster(first) || !last.is_some_and(|last| self.is_cluster(last)) {
                    return Err(Status::FILE_CORRUPT);
                }
                let (at, place) = (0, first);
                alloc::vec![Run { at, place, count }]
            }
            (_, false) => self.chain(first, Some(count))?,
        };
        let file = File {
            place,
            set,
            runs,
            size,
            valid,
            is_contiguous,
        };
        let is_folder = file.is_folder();
        // What the bitmap says that is free could be given to another file.
        let is_right = file.runs.iter().all(|run| self.is_taken(run))
            && (!is_folder || size != 0 && size.is_multiple_of(self.unit() as u64));
        if !is_right {
            return Err(Status::FILE_CORRUPT);
        }
        if is_folder && *self.folders.entry(first).or_insert(place) != place {
            // It was being moved when the power was cut. Or it is inside itself.
            self.only_read.get_or_insert(OnlyRead::Damaged);
            if self.is_inside(place.directory, first) {
                return Err(Status::FILE_CORRUPT);
            }
        }
        Ok(file)
    }

    /// Whether a folder is another one, or is somewhere inside it.
    fn is_inside(&self, mut folder: u32, other: u32) -> bool {
        // None of them may be twice on the way up.
        for _ in 0..=self.folders.len() {
            if folder == other {
                return true;
            }
            match self.folders.get(&folder) {
                Some(place) if folder != self.root => folder = place.directory,
                _ => return folder != self.root,
            }
        }
        true
    }

    /// A file that has changed.
    fn keep(&mut self, file: File) {
        self.files.insert(file.place.number(), Arc::new(file));
    }

    /// The one of a folder, from its first cluster.
    fn load_folder(&mut self, first: u32) -> Result<Arc<File>> {
        let place = match first == self.root {
            true => Location::new(0),
            false => *self.folders.get(&first).ok_or(Status::FILE_CORRUPT)?,
        };
        self.load(place)
    }

    fn contents_of(&mut self, folder: &File) -> Result<Vec<u8>> {
        if folder.size > MAX_FOLDER {
            return Err(Status::FILE_CORRUPT);
        }
        let mut data = alloc::vec![0; folder.size as usize];
        self.read_runs(&folder.runs, 0, &mut data)?;
        Ok(data)
    }

    /// What there is in a folder, whole.
    fn folder(&mut self, first: u32) -> Result<&[u8]> {
        if self
            .folder
            .as_ref()
            .is_none_or(|(other, _)| *other != first)
        {
            let folder = self.load_folder(first)?;
            let data = self.contents_of(&folder)?;
            let mut at = 0;
            loop {
                match look(&data, at) {
                    Found::File(count) => at += count,
                    Found::Other => at += 1,
                    Found::Wrong => {
                        self.only_read.get_or_insert(OnlyRead::Damaged);
                        at += 1;
                    }
                    Found::End => break,
                }
            }
            self.folder = Some((first, data));
        }
        let (_, data) = self.folder.as_ref().ok_or(Status::FILE_CORRUPT)?;
        Ok(data)
    }

    fn change_folder(&mut self, folder: &File, index: usize, data: &[u8]) -> Result {
        let offset = index * ENTRY;
        let mut rest = data;
        for segment in self.segments(&folder.runs, offset as u64, data.len())? {
            let (part, next) = rest.split_at(segment.length);
            rest = next;
            self.journal.change_segment(&segment, part)?;
        }
        if let Some((first, known)) = &mut self.folder
            && *first == folder.first()
        {
            known.resize(folder.size as usize, 0);
            known[offset..offset + data.len()].copy_from_slice(data);
        }
        Ok(())
    }

    /// Writes the set of a file where it is.
    fn store(&mut self, file: &mut File) -> Result {
        if file.is_root() {
            return Ok(());
        }
        let first = file.first();
        file.set
            .set_stream(first, file.size, file.valid, file.is_contiguous);
        let folder = self.load_folder(file.place.directory)?;
        self.change_folder(&folder, file.place.index as usize, file.set.sealed())
    }

    /// Notes down that what a folder has is changing now.
    fn touch(&mut self, folder: &mut File) -> Result {
        if folder.is_root() {
            return Ok(());
        }
        let [created, _] = folder.set.times();
        folder.set.set_times([created, time::now()]);
        self.store(folder)
    }

    /// The same as the file says, except the size and where it is.
    fn note(&self, file: &mut File, entry: &Entry) {
        file.set.set_attributes(entry.attributes);
        file.set.set_times([entry.created, entry.modified]);
    }

    fn entry(&self, file: &Set, place: Location) -> Entry {
        let (first, size, ..) = file.stream();
        let attributes = file.attributes();
        let size = if attributes & DIRECTORY != 0 { 0 } else { size };
        let name = String::from_utf16_lossy(&file.name());
        let mut entry = Entry::outside(name, place.number(), attributes, size, file.times());
        entry.first = first;
        entry
    }

    pub fn root(&self) -> Entry {
        let mut root = Entry::outside(String::new(), 0, DIRECTORY, 0, [0; 2]);
        root.first = self.root;
        root
    }

    pub fn list(&mut self, directory: &Entry) -> Result<Vec<Entry>> {
        let folder = self.load(directory.location)?;
        if !folder.is_folder() {
            return Err(Status::NOT_A_DIRECTORY);
        }
        let mut entries = match folder.is_root() {
            true => Vec::new(),
            false => directory.dots(),
        };
        let first = folder.first();
        for (index, set) in self.sets(first)? {
            let place = place_of(first, index);
            let entry = self.entry(&set, place);
            if entry.is_directory() {
                self.folders.entry(entry.first).or_insert(place);
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    fn sets(&mut self, folder: u32) -> Result<Vec<(usize, Set)>> {
        let data = self.folder(folder)?;
        let (mut sets, mut at) = (Vec::new(), 0);
        loop {
            match look(data, at) {
                Found::File(count) => {
                    sets.push((at, Set(data[at * ENTRY..][..count * ENTRY].to_vec())));
                    at += count;
                }
                Found::Other | Found::Wrong => at += 1,
                Found::End => return Ok(sets),
            }
        }
    }

    fn upper(&self, name: &[u16]) -> Vec<u16> {
        name.iter()
            .map(|&unit| self.upcase[unit as usize])
            .collect()
    }

    fn hash(&self, name: &[u16]) -> u16 {
        let bytes = self.upper(name).into_iter().flat_map(u16::to_le_bytes);
        bytes.fold(0, |sum: u16, byte| {
            sum.rotate_right(1).wrapping_add(byte as u16)
        })
    }

    pub fn find(&mut self, directory: &Entry, name: &str) -> Result<Option<Entry>> {
        let folder = self.load(directory.location)?;
        if !folder.is_folder() {
            return Err(Status::NOT_A_DIRECTORY);
        }
        let name: Vec<u16> = name.encode_utf16().collect();
        let (hash, upper) = (self.hash(&name), self.upper(&name));
        let first = folder.first();
        let is_it =
            |volume: &Self, set: &Set| set.hash() == hash && volume.upper(&set.name()) == upper;
        let sets = self.sets(first)?;
        let found = sets.into_iter().find(|(_, set)| is_it(self, set));
        Ok(found.map(|(index, set)| {
            let place = place_of(first, index);
            let entry = self.entry(&set, place);
            if entry.is_directory() {
                self.folders.entry(entry.first).or_insert(place);
            }
            entry
        }))
    }

    pub fn times(&mut self, folder: &Entry) -> Result<[i64; 2]> {
        let file = self.load(folder.location)?;
        Ok(match file.is_root() {
            true => [folder.created, folder.modified],
            false => file.set.times(),
        })
    }

    /// Its serial number and its name.
    pub fn identity(&mut self) -> Result<(u32, String)> {
        let serial = u32_at(&self.boot, 100);
        let entries = self.folder(self.root)?.as_chunks::<ENTRY>().0.iter();
        let mut entries = entries.take_while(|raw| raw[0] != 0);
        let label = entries.find(|raw| raw[0] == LABEL).map(|raw| {
            let units = raw[2..24].as_chunks::<2>().0.iter();
            let units = units.map(|&pair| u16::from_le_bytes(pair));
            let units: Vec<u16> = units.take(raw[1] as usize).collect();
            String::from_utf16_lossy(&units)
        });
        Ok((serial, label.unwrap_or_default()))
    }

    pub fn set_label(&mut self, label: &str) -> Result {
        let units: Vec<u16> = label.encode_utf16().collect();
        if units.len() > LONGEST_LABEL || label.chars().any(|c| c < ' ') {
            return Err(Status::INVALID_VOLUME_LABEL);
        }
        self.check_writable()?;
        let mut raw = [0; ENTRY];
        raw[0] = if units.is_empty() {
            LABEL & !IN_USE
        } else {
            LABEL
        };
        raw[1] = units.len() as u8;
        for (pair, unit) in raw[2..].as_chunks_mut::<2>().0.iter_mut().zip(&units) {
            *pair = unit.to_le_bytes();
        }
        let entries = self.folder(self.root)?.as_chunks::<ENTRY>().0.iter();
        let mut entries = entries.take_while(|raw| raw[0] != 0);
        let place = entries.position(|raw| raw[0] & !IN_USE == LABEL & !IN_USE);
        let root = self.load_folder(self.root)?;
        let (index, growth) = match place {
            Some(index) => (index, 0),
            None if units.is_empty() => return Ok(()),
            None => self.find_room(&root, 1)?,
        };
        self.need(growth as u64)?;
        self.change(|volume| {
            let mut root = (*root).clone();
            volume.grow_folder(&mut root, growth)?;
            volume.put_entries(&root, index, &raw)
        })
    }

    pub fn read(&mut self, entry: &Entry, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let file = self.load(entry.location)?;
        let count = file.size.saturating_sub(offset).min(buffer.len() as u64) as usize;
        let written = file.valid.saturating_sub(offset).min(count as u64) as usize;
        let (data, zeros) = buffer[..count].split_at_mut(written);
        zeros.fill(0);
        self.read_runs(&file.runs, offset, data)?;
        Ok(count)
    }

    /// The same read, to be done without holding the volume. `None` if it has to be done here.
    pub fn plan(&mut self, entry: &Entry, offset: u64, length: usize) -> Result<Option<Flight>> {
        let file = self.load(entry.location)?;
        let count = file.size.saturating_sub(offset).min(length as u64);
        if count == 0 || offset + count > file.valid {
            return Ok(None);
        }
        let segments = self.segments(&file.runs, offset, count as usize)?;
        let flights = self.journal.flights(&segments).cloned();
        Ok(flights.map(|flights| Flight::new(&flights, segments)))
    }

    /// Gets ready to change the size of a file, and returns how many clusters it has to grow.
    fn prepare(&mut self, entry: &Entry, size: u64) -> Result<(File, u32)> {
        self.check_writable()?;
        let file = self.load(entry.location)?;
        if file.is_folder() {
            return Err(Status::FILE_IS_A_DIRECTORY);
        }
        let wanted = size.div_ceil(self.unit() as u64);
        let growth = wanted.saturating_sub(file.clusters() as u64);
        self.need(growth)?;
        if growth > 0 && self.is_cut(&file) {
            self.flush()?;
        }
        Ok(((*file).clone(), growth as u32))
    }

    /// Writes at `offset`, extending the file if needed.
    pub fn write(&mut self, entry: &mut Entry, offset: u64, data: &[u8]) -> Result {
        let end = offset.checked_add(data.len() as u64);
        let end = end.ok_or(Status::DISK_FULL)?;
        if data.is_empty() {
            return Ok(());
        }
        let (mut file, growth) = self.prepare(entry, end.max(entry.size))?;
        entry.modified = time::now();
        entry.size = self.change(|volume| {
            volume.grow(&mut file, growth)?;
            volume.write_zeros(&file.runs, file.valid..offset)?;
            volume.write_runs(&file.runs, offset, data)?;
            file.size = file.size.max(end);
            file.valid = file.valid.max(end);
            volume.note(&mut file, entry);
            volume.store(&mut file)?;
            let size = file.size;
            entry.first = file.first();
            volume.keep(file);
            Ok(size)
        })?;
        Ok(())
    }

    /// Changes the size. What grows is zeros, which do not have to be written.
    pub fn set_size(&mut self, entry: &mut Entry, size: u64) -> Result {
        let (mut file, growth) = self.prepare(entry, size)?;
        entry.modified = time::now();
        self.change(|volume| {
            volume.grow(&mut file, growth)?;
            let keep = volume.units_for(size);
            volume.shrink(&mut file, keep)?;
            file.size = size;
            file.valid = file.valid.min(size);
            volume.note(&mut file, entry);
            volume.store(&mut file)?;
            (entry.size, entry.first) = (size, file.first());
            volume.keep(file);
            Ok(())
        })
    }

    /// Changes the data of an entry, except the name.
    pub fn update(&mut self, entry: &Entry) -> Result {
        self.check_writable()?;
        let file = self.load(entry.location)?;
        if file.is_root() {
            return Ok(());
        }
        self.change(|volume| {
            let mut file = (*file).clone();
            volume.note(&mut file, entry);
            volume.store(&mut file)?;
            volume.keep(file);
            Ok(())
        })
    }

    // --- Folders ---

    /// Where that many entries fit in a folder, and how many clusters it has to grow for it. Whenever
    /// it can be, they are all in one sector: this way they change at once.
    fn find_room(&mut self, folder: &File, needed: usize) -> Result<(usize, u32)> {
        const PER_SECTOR: usize = SECTOR / ENTRY;
        let per_unit = self.unit() / ENTRY;
        let mut count = folder.size as usize / ENTRY;
        let mut free: Vec<bool> = Vec::with_capacity(count);
        let data = self.folder(folder.first())?;
        let mut has_ended = false;
        for raw in data.as_chunks::<ENTRY>().0 {
            has_ended |= raw[0] == 0;
            free.push(has_ended || raw[0] & IN_USE == 0);
        }
        if !self.late.is_empty() {
            for (index, free) in free.iter_mut().enumerate().filter(|(_, free)| **free) {
                // What is not yet deleted in the disk has to stay as it is.
                let (sector, at) = self.place_in_folder(folder, index)?;
                *free = !self.is_put_off(sector, at);
            }
        }
        let whole = needed <= PER_SECTOR;
        let mut growth = 0;
        let mut at = 0;
        loop {
            while at + needed > count {
                growth += 1;
                count += per_unit;
                free.resize(count, true);
                if (count * ENTRY) as u64 > MAX_FOLDER {
                    return Err(Status::DISK_FULL);
                }
            }
            if whole && at % PER_SECTOR + needed > PER_SECTOR {
                at = at.next_multiple_of(PER_SECTOR);
                continue;
            }
            match free[at..at + needed].iter().rposition(|free| !free) {
                Some(taken) => at += taken + 1,
                None => return Ok((at, growth)),
            }
        }
    }

    fn place_in_folder(&self, folder: &File, index: usize) -> Result<(u32, usize)> {
        let segments = self.segments(&folder.runs, (index * ENTRY) as u64, ENTRY)?;
        let segment = segments.first().ok_or(Status::FILE_CORRUPT)?;
        Ok((segment.sector, segment.skip))
    }

    /// Gives a folder more clusters, already empty.
    fn grow_folder(&mut self, folder: &mut File, count: u32) -> Result {
        if count == 0 {
            return Ok(());
        }
        let old = folder.size;
        self.grow(folder, count)?;
        folder.size += count as u64 * self.unit() as u64;
        folder.valid = folder.size;
        self.write_zeros(&folder.runs, old..folder.size)?;
        self.store(folder)?;
        if let Some((first, known)) = &mut self.folder
            && *first == folder.first()
        {
            known.resize(folder.size as usize, 0);
        }
        self.keep(folder.clone());
        Ok(())
    }

    /// Puts some entries in a place that is free. If the folder ended before, it no longer does.
    fn put_entries(&mut self, folder: &File, index: usize, data: &[u8]) -> Result {
        let known = self.folder(folder.first())?.as_chunks::<ENTRY>().0;
        let end = known.iter().position(|raw| raw[0] == 0);
        let end = end.unwrap_or(known.len());
        let after = index + data.len() / ENTRY;
        let has_rest = known.get(after).is_some_and(|raw| raw[0] != 0);
        if after > end && has_rest {
            self.change_folder(folder, after, &[0; ENTRY])?;
        }
        for hole in end..index {
            let mut raw = [0; ENTRY];
            raw[0] = UNUSED;
            self.change_folder(folder, hole, &raw)?;
        }
        self.change_folder(folder, index, data)
    }

    /// Takes the set of a file away from its folder. If something has to be on the disk before, `late`.
    fn delete_set(&mut self, file: &File, late: bool) -> Result {
        let folder = self.load_folder(file.place.directory)?;
        if late {
            let name = self.upper(&file.set.name());
            self.late_names.insert((folder.first(), name));
        }
        for (i, raw) in file.set.0.as_chunks::<ENTRY>().0.iter().enumerate() {
            let index = file.place.index as usize + i;
            if late {
                let (sector, at) = self.place_in_folder(&folder, index)?;
                self.put_off(sector, at)?;
            }
            self.change_folder(&folder, index, &[raw[0] & !IN_USE])?;
        }
        self.files.remove(&file.place.number());
        Ok(())
    }

    /// A name that is still going to be deleted cannot be given to another file: a cut would leave both.
    fn free_name(&mut self, folder: &File, name: &[u16]) -> Result {
        let name = (folder.first(), self.upper(name));
        match self.late_names.contains(&name) {
            true => self.flush(),
            false => Ok(()),
        }
    }

    fn checked_name(&self, name: &str) -> Result<Vec<u16>> {
        let units: Vec<u16> = name.encode_utf16().collect();
        match is_valid_name(name) && units.len() <= set::MAX_NAME {
            true => Ok(units),
            false => Err(Status::OBJECT_NAME_INVALID),
        }
    }

    /// Creates a file or a folder. The name must not already exist.
    pub fn create(&mut self, parent: &Entry, name: &str, attributes: u8) -> Result<Entry> {
        let name = self.checked_name(name)?;
        self.check_writable()?;
        let folder = self.load(parent.location)?;
        self.free_name(&folder, &name)?;
        let (index, growth) = self.find_room(&folder, set::entries_for(name.len()))?;
        let is_folder = attributes & DIRECTORY != 0;
        self.need(growth as u64 + is_folder as u64)?;
        // Saving may have moved nothing, but it has left more places free.
        if self.is_cut(&folder) {
            self.flush()?;
        }
        self.change(|volume| {
            let mut folder = (*folder).clone();
            volume.grow_folder(&mut folder, growth)?;
            volume.touch(&mut folder)?;
            volume.keep(folder.clone());
            let now = time::now();
            let mut file = File {
                place: place_of(folder.first(), index),
                set: Set::new(&name, volume.hash(&name), attributes & 0x37),
                runs: Vec::new(),
                size: 0,
                valid: 0,
                is_contiguous: false,
            };
            file.set.set_times([now; 2]);
            if is_folder {
                volume.grow(&mut file, 1)?;
                file.size = volume.unit() as u64;
                file.valid = file.size;
                volume.write_zeros(&file.runs, 0..file.size)?;
                volume.folders.insert(file.first(), file.place);
            }
            volume.place_file(&folder, file)
        })
    }

    /// Puts in a folder a file whose place there is free.
    fn place_file(&mut self, folder: &File, mut file: File) -> Result<Entry> {
        let first = file.first();
        file.set
            .set_stream(first, file.size, file.valid, file.is_contiguous);
        let raw = file.set.sealed().to_vec();
        self.put_entries(folder, file.place.index as usize, &raw)?;
        let entry = self.entry(&file.set, file.place);
        self.keep(file);
        Ok(entry)
    }

    /// Renames a file or moves it to another folder. The new name must not exist, unless it is its own
    /// with different case or that of `replaced`, which is deleted.
    pub fn rename(
        &mut self,
        entry: &Entry,
        parent: &Entry,
        name: &str,
        replaced: Option<&Entry>,
    ) -> Result<Entry> {
        let name = self.checked_name(name)?;
        self.check_writable()?;
        let file = self.load(entry.location)?;
        let folder = self.load(parent.location)?;
        let hash = self.hash(&name);
        if let Some(replaced) = replaced {
            let old = self.load(replaced.location)?;
            return self.change(|volume| volume.replace(&file, &old, &name, hash));
        }
        self.free_name(&folder, &name)?;
        let needed = set::entries_for(name.len()) + file.set.count()
            - set::entries_for(file.set.name().len());
        let is_same_folder = file.place.directory == folder.first();
        if is_same_folder && needed == file.set.count() {
            return self.change(|volume| {
                let mut folder = (*folder).clone();
                volume.touch(&mut folder)?;
                volume.keep(folder);
                let mut file = (*file).clone();
                file.set.set_name(&name, hash);
                volume.store(&mut file)?;
                let entry = volume.entry(&file.set, file.place);
                volume.keep(file);
                Ok(entry)
            });
        }
        if file.is_folder() && !self.late.is_empty() {
            // A cut between two moves could leave each folder inside the other.
            self.flush()?;
        }
        let (index, growth) = self.find_room(&folder, needed)?;
        self.need(growth as u64)?;
        if self.is_cut(&folder) {
            self.flush()?;
        }
        self.change(|volume| {
            let mut folder = (*folder).clone();
            volume.grow_folder(&mut folder, growth)?;
            volume.touch(&mut folder)?;
            volume.keep(folder.clone());
            let mut moved = (*file).clone();
            moved.place = place_of(folder.first(), index);
            moved.set = Set::new(&name, hash, file.set.attributes());
            moved.set.take_rest(&file.set);
            moved.set.set_times(file.set.times());
            if moved.is_folder() {
                volume.folders.insert(moved.first(), moved.place);
            }
            let place = moved.place;
            let entry = volume.place_file(&folder, moved)?;
            // In the same sector, both things change at once.
            let old = volume.load_folder(file.place.directory)?;
            let mut sectors = Vec::new();
            for (folder, first) in [(&folder, place.index), (&old, file.place.index)] {
                let count = if first == place.index {
                    needed
                } else {
                    file.set.count()
                };
                for index in [first as usize, first as usize + count - 1] {
                    sectors.push(volume.place_in_folder(folder, index)?.0);
                }
            }
            let at_once = sectors.iter().all(|sector| *sector == sectors[0]);
            volume.leave(&file, !at_once)?;
            Ok(entry)
        })
    }

    /// Takes a file away from where it was, once it is somewhere else.
    fn leave(&mut self, file: &File, late: bool) -> Result {
        self.delete_set(file, late)?;
        let mut folder = (*self.load_folder(file.place.directory)?).clone();
        self.touch(&mut folder)?;
        self.keep(folder);
        Ok(())
    }

    /// The set of the replaced one becomes that of the new one: at no moment is there none.
    fn replace(&mut self, file: &File, old: &File, name: &[u16], hash: u16) -> Result<Entry> {
        let mut moved = file.clone();
        moved.place = old.place;
        moved.set = old.set.clone();
        moved.set.set_name(name, hash);
        moved.set.0[4] = file.set.0[4];
        moved.set.set_times(file.set.times());
        if moved.is_folder() {
            self.folders.insert(moved.first(), moved.place);
        }
        self.store(&mut moved)?;
        let entry = self.entry(&moved.set, moved.place);
        self.keep(moved);
        let mut folder = (*self.load_folder(old.place.directory)?).clone();
        self.touch(&mut folder)?;
        self.keep(folder);
        self.leave(file, true)?;
        self.forget_folder(old);
        old.runs.iter().for_each(|&run| self.release(run));
        Ok(entry)
    }

    fn forget_folder(&mut self, folder: &File) {
        if folder.is_folder() {
            self.folders.remove(&folder.first());
            self.folder.take_if(|(first, _)| *first == folder.first());
        }
    }

    /// Deletes a file, or a folder that is already empty.
    pub fn remove(&mut self, entry: &Entry) -> Result {
        self.check_writable()?;
        let file = self.load(entry.location)?;
        let mut runs = file.runs.clone();
        for (first, size, is_contiguous) in file.set.others() {
            let count = self.units_for(size);
            let others = match is_contiguous {
                true => alloc::vec![Run {
                    at: 0,
                    place: first,
                    count
                }],
                false => self.chain(first, Some(count))?,
            };
            let is_right = |run: &Run| {
                let ends = [run.place, run.place.saturating_add(run.count.max(1) - 1)];
                ends.into_iter().all(|end| self.is_cluster(end)) && self.is_taken(run)
            };
            // If it is not known where they are, they stay in use.
            if others.iter().all(is_right) {
                runs.extend(others.iter().filter(|run| run.count > 0));
            }
        }
        self.change(|volume| {
            volume.leave(&file, true)?;
            volume.forget_folder(&file);
            runs.into_iter().for_each(|run| volume.release(run));
            Ok(())
        })
    }
}

fn place_of(folder: u32, index: usize) -> Location {
    Location::new((folder as u64) << 32 | index as u64)
}
