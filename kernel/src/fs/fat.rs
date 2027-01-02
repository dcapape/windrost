//! FAT32 volume with long names, according to Microsoft's specification ("FAT: General Overview of
//! On-Disk Format").

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::flight::{Flight, Segment};
use super::journal::{self, Journal, Tables};
use super::volume::FormatOptions;
use crate::time::{self, Date};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;

type Result<T = ()> = core::result::Result<T, Status>;

pub const READ_ONLY: u8 = 0x01;
const VOLUME_LABEL: u8 = 0x08;
pub const DIRECTORY: u8 = 0x10;
pub const ARCHIVE: u8 = 0x20;
/// A link: its content says where it leads. FAT does not have them; it is a bit it does not use,
/// and another system would see an ordinary file.
pub const LINK: u8 = 0x40;
/// The link is to a folder. It is the other bit FAT does not use, and it is also saved as a file:
/// this way, whoever does not understand it does not enter it.
pub const FOLDER_LINK: u8 = 0x80;
const LONG_NAME: u8 = 0x0F;

const ENTRY: usize = 32;
const DELETED: u8 = 0xE5;
const END_OF_CHAIN: u32 = 0x0FFF_FFFF;
const FIRST_CLUSTER: u32 = 2;
/// With fewer clusters, the format says the volume is FAT12 or FAT16.
const MIN_CLUSTERS: u32 = 65_525;
/// Characters of a long name that fit in each entry.
const LONG_CHARS: usize = 13;
/// Where those characters go inside the entry.
const LONG_OFFSETS: [usize; LONG_CHARS] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
const MAX_NAME: usize = 255;
/// Clusters from which free space is counted before allocating.
const COUNT_FIRST: usize = 2048;
const MAX_DIRECTORY: usize = 65_536 * ENTRY;
/// Clusters that are freed before checking whether it is worth saving.
const FREE_STEP: usize = 256;
/// Who formatted it: it goes in the boot sector.
const MAKER: &[u8; 8] = b"MI-OS   ";
/// And that of the volume for records, which `cargo xtask` puts in the image for real computers. It is
/// another one because that disk has no room for our journal.
const RECORDS: &[u8; 8] = b"MI-OSLOG";

/// Where a file's entry is: the first cluster of its folder and the position. It identifies it as
/// long as it exists. In NTFS it is its record, which does not change when it is moved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Location {
    pub(super) directory: u32,
    pub(super) index: u32,
}

impl Location {
    pub fn new(number: u64) -> Self {
        Self {
            directory: (number >> 32) as u32,
            index: number as u32,
        }
    }

    pub fn number(self) -> u64 {
        (self.directory as u64) << 32 | self.index as u64
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub attributes: u8,
    pub size: u64,
    pub created: i64,
    pub modified: i64,
    pub location: Location,
    /// First data cluster; zero if it is empty.
    pub(super) first: u32,
    /// Long name entries that precede it.
    long_entries: u32,
    /// In NTFS, the folder where that name is.
    pub(super) parent: u64,
}

impl Entry {
    pub fn is_directory(&self) -> bool {
        self.attributes & DIRECTORY != 0
    }

    pub fn is_link(&self) -> bool {
        self.attributes & LINK != 0
    }

    /// Do programs see it as a folder? Links to folders too.
    pub fn is_folder(&self) -> bool {
        self.attributes & (DIRECTORY | FOLDER_LINK) != 0
    }

    /// What a link to a folder would have inside, if looked at as one.
    pub fn dots(&self) -> Vec<Self> {
        let dot = |name: &str| Self {
            name: name.into(),
            attributes: DIRECTORY,
            ..self.clone()
        };
        [".", ".."].map(dot).into()
    }

    /// The size it is said to have: for a link, nothing.
    pub fn length(&self) -> u64 {
        if self.is_link() { 0 } else { self.size }
    }

    /// Something that is not in this volume, but in the computer.
    pub fn outside(name: String, number: u64, attributes: u8, size: u64, times: [i64; 2]) -> Self {
        let [created, modified] = times;
        Self {
            name,
            attributes,
            size,
            created,
            modified,
            location: Location::new(number),
            first: 0,
            long_entries: 0,
            parent: 0,
        }
    }
}

/// All the clusters of a file.
struct Chain {
    clusters: Arc<Vec<u32>>,
    /// The lowest and the highest.
    limits: (u32, u32),
}

impl Chain {
    fn new(clusters: Arc<Vec<u32>>) -> Self {
        let limits = clusters
            .iter()
            .fold((u32::MAX, 0), |(low, high), &cluster| {
                (low.min(cluster), high.max(cluster))
            });
        Self { clusters, limits }
    }

    fn has(&self, cluster: u32) -> bool {
        // When extending or deleting a file, it is the last one.
        self.clusters.last() == Some(&cluster)
            || (self.limits.0..=self.limits.1).contains(&cluster)
                && self.clusters.contains(&cluster)
    }
}

pub struct Volume {
    journal: Journal,
    /// The sector that says how much is free, on someone else's disk where nothing has changed yet.
    info: Option<u32>,
    serial: u32,
    sectors_per_cluster: u32,
    fat_start: u32,
    data_start: u32,
    cluster_count: u32,
    root: u32,
    /// Last sector read from the table, and its number.
    fat_cache: (u32, [u8; SECTOR]),
    /// The cache has changes that are not yet on the disk.
    fat_dirty: bool,
    /// The clusters of the last files used; the latest, at the end. Without this, each small read
    /// would walk the table from the beginning. There are several because a program starting up
    /// reads from all its DLLs at once.
    chains: Vec<Chain>,
    /// Where to start looking for free clusters.
    next_free: u32,
    /// Clusters that have been freed and not yet saved: beginning and end of each run. They cannot
    /// be reused, because a power cut would return them to their owner.
    released: BTreeMap<u32, u32>,
    /// The first cluster of the last folder in which something changed, and where its entry is.
    /// Without this, each new file would search the folder above.
    last_folder: Option<(u32, Location)>,
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub(super) fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn put16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub(super) fn put32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn encode_time(units: i64) -> (u16, u16) {
    let d = Date::from_units(units);
    let date = (d.year - 1980).clamp(0, 127) << 9 | d.month << 5 | d.day;
    let time = d.hour << 11 | d.minute << 5 | (d.second / 2);
    (date as u16, time as u16)
}

fn decode_time(date: u16, time: u16) -> i64 {
    let (date, time) = (date as i64, time as i64);
    Date {
        year: 1980 + (date >> 9),
        month: (date >> 5 & 0xF).clamp(1, 12),
        day: (date & 0x1F).max(1),
        hour: time >> 11,
        minute: time >> 5 & 0x3F,
        second: (time & 0x1F) * 2,
    }
    .to_units()
}

pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.encode_utf16().count() <= MAX_NAME
        && !name.ends_with([' ', '.'])
        && !name.chars().any(|c| c < ' ' || r#"<>:"/\|?*"#.contains(c))
}

/// Compares ignoring case, like Windows.
pub fn same_name(a: &str, b: &str) -> bool {
    let upper = |s: &str| s.chars().flat_map(char::to_uppercase).collect::<String>();
    a.eq_ignore_ascii_case(b) || upper(a) == upper(b)
}

/// Checksum that ties a long name to its short entry.
fn short_checksum(short: &[u8]) -> u8 {
    short[..11]
        .iter()
        .fold(0u8, |sum, &c| sum.rotate_right(1).wrapping_add(c))
}

fn is_short_char(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || b"$%'-_@~`!(){}^#&".contains(&c)
}

/// Exact 8.3 name, if the name already has that form.
fn exact_short_name(name: &str) -> Option<[u8; 11]> {
    let (base, extension) = name.split_once('.').unwrap_or((name, ""));
    let fits = |part: &str, max| part.len() <= max && part.bytes().all(is_short_char);
    if base.is_empty() || !fits(base, 8) || !fits(extension, 3) {
        return None;
    }
    if extension.is_empty() && name.contains('.') {
        return None;
    }
    let mut short = [b' '; 11];
    short[..base.len()].copy_from_slice(base.as_bytes());
    short[8..8 + extension.len()].copy_from_slice(extension.as_bytes());
    Some(short)
}

/// Made-up 8.3 name (`NOMBRE~1.EXT`) that is not in use.
fn make_short_name(name: &str, used: &[[u8; 11]]) -> Result<[u8; 11]> {
    let clean = |part: &str, max| -> Vec<u8> {
        part.chars()
            .filter(|c| !matches!(c, ' ' | '.'))
            .map(|c| c.to_ascii_uppercase())
            .map(|c| {
                if c.is_ascii() && is_short_char(c as u8) {
                    c as u8
                } else {
                    b'_'
                }
            })
            .take(max)
            .collect()
    };
    let (base, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let (base, extension) = (clean(base, 8), clean(extension, 3));
    for number in 1..1_000_000 {
        let tail = alloc::format!("~{number}");
        let kept = base.len().min(8 - tail.len());
        let mut short = [b' '; 11];
        short[..kept].copy_from_slice(&base[..kept]);
        short[kept..kept + tail.len()].copy_from_slice(tail.as_bytes());
        short[8..8 + extension.len()].copy_from_slice(&extension);
        if !used.contains(&short) {
            return Ok(short);
        }
    }
    Err(Status::DISK_FULL)
}

fn decode_short_name(raw: &[u8]) -> String {
    let part = |bytes: &[u8]| -> String {
        let text = bytes.trim_ascii_end();
        text.iter()
            .map(|&c| if c.is_ascii() { c as char } else { '_' })
            .collect()
    };
    let (mut base, mut extension) = (part(&raw[..8]), part(&raw[8..11]));
    // Windows marks here the short names written in lowercase.
    if raw[12] & 0x08 != 0 {
        base.make_ascii_lowercase();
    }
    if raw[12] & 0x10 != 0 {
        extension.make_ascii_lowercase();
    }
    if !extension.is_empty() {
        base.push('.');
        base += &extension;
    }
    base
}

impl Volume {
    /// Opens the volume of `C:`, which has to be one of ours.
    pub fn mount(disk: Disk) -> Result<Self> {
        Self::open_if(disk, true)
    }

    /// Opens the volume of a disk of anyone's, without ever formatting it.
    pub fn open(disk: Disk) -> Result<Self> {
        Self::open_if(disk, false)
    }

    /// Opens it only if it is the one for records, with that serial number. Of any other, only what it
    /// takes to know it is read.
    pub fn open_records(mut disk: Disk, serial: u32) -> Result<Self> {
        disk.limit(Bounds::default());
        let place = find_place(&mut disk).map_err(|error| match error {
            Status::FILE_CORRUPT => Status::UNRECOGNIZED_VOLUME,
            other => other,
        })?;
        let mut boot = [0; SECTOR];
        disk.read(place.start, &mut boot)?;
        if boot[3..11] != *RECORDS || u32_at(&boot, 67) != serial {
            return Err(Status::UNRECOGNIZED_VOLUME);
        }
        Self::open(disk)
    }

    fn open_if(mut disk: Disk, only_ours: bool) -> Result<Self> {
        disk.limit(Bounds::default());
        let place = find_place(&mut disk);
        let place = if only_ours {
            // Whatever is wrong with it, it is not known to be ours.
            place.map_err(|error| match error {
                Status::FILE_CORRUPT => Status::UNRECOGNIZED_VOLUME,
                other => other,
            })?
        } else {
            place?
        };
        Self::open_at(disk, &place, only_ours)
    }

    /// The one that is there, which has already been found.
    pub fn open_at(mut disk: Disk, place: &Place, only_ours: bool) -> Result<Self> {
        let start = place.start;

        let mut boot = [0; SECTOR];
        disk.read(start, &mut boot)?;
        let sectors_per_cluster = boot[13] as u32;
        let reserved = u16_at(&boot, 14) as u32;
        let fat_count = boot[16] as u32;
        let own = boot[3..11] == *MAKER && place.has_gap;
        if only_ours && !own {
            return Err(Status::UNRECOGNIZED_VOLUME);
        }
        let total = u32_at(&boot, 32);
        let fat_sectors = u32_at(&boot, 36);
        let root = u32_at(&boot, 44);
        let overhead = fat_sectors
            .checked_mul(fat_count)
            .and_then(|sectors| sectors.checked_add(reserved));
        let data = overhead.and_then(|sectors| total.checked_sub(sectors));
        let valid = boot[510..] == [0x55, 0xAA]
            && u16_at(&boot, 11) as usize == SECTOR
            && sectors_per_cluster.is_power_of_two()
            && fat_count > 0
            && u16_at(&boot, 22) == 0
            && total <= place.length
            && start
                .checked_add(total)
                .is_some_and(|end| end <= disk.sectors);
        let (true, Some(overhead), Some(data)) = (valid, overhead, data) else {
            return Err(Status::FILE_CORRUPT);
        };
        let cluster_count = data / sectors_per_cluster;
        let described = fat_sectors as u64 * (SECTOR as u64 / 4);
        if cluster_count < MIN_CLUSTERS || described < cluster_count as u64 + 2 {
            return Err(Status::FILE_CORRUPT);
        }

        let tables = Tables {
            start: start + reserved,
            sectors: fat_sectors,
            count: fat_count,
            end: start + total,
            journal: place.journal,
        };
        let journal = match own {
            true => place.journal..place.journal + journal::LENGTH,
            false => 0..0,
        };
        disk.limit(Bounds::new(start..start + total, journal));
        // Ours always say that they do not know how much is free.
        let info = u16_at(&boot, 48) as u32;
        let has_info = !own && (1..reserved).contains(&info);
        let mut volume = Self {
            journal: Journal::open(disk, tables, own, false)?,
            info: has_info.then_some(start + info),
            serial: u32_at(&boot, 67),
            sectors_per_cluster,
            fat_start: tables.start,
            data_start: start + overhead,
            cluster_count,
            root,
            fat_cache: (0, [0; SECTOR]),
            fat_dirty: false,
            chains: Vec::new(),
            next_free: FIRST_CLUSTER,
            released: BTreeMap::new(),
            last_folder: None,
        };
        volume.check_cluster(root)?;
        volume.load_fat(root)?;
        Ok(volume)
    }

    /// Saves all the changes at once. When it returns, they can no longer be lost.
    pub fn flush(&mut self) -> Result {
        self.sync_fat();
        self.journal.commit()?;
        self.forget_released();
        Ok(())
    }

    /// Saves whatever has changed since the last time. It has to be called every so often.
    pub fn tick(&mut self) -> Result {
        self.sync_fat();
        self.journal.tick()?;
        self.forget_released();
        Ok(())
    }

    /// They can be given to another file: they are saved, and nobody is still reading them.
    fn forget_released(&mut self) {
        if !self.released.is_empty() {
            self.journal.wait_for_flights();
            self.released.clear();
        }
    }

    /// Saves everything and leaves the disk as any other system expects it.
    pub fn finish(&mut self) -> Result {
        self.flush()?;
        self.journal.finish()
    }

    /// Saves if many changes have accumulated. Only between one operation and another, or at a
    /// point where a power cut would leave nothing half done.
    fn flush_if_many(&mut self) -> Result {
        if self.journal.has_many() {
            self.flush()?;
        }
        Ok(())
    }

    /// Saves if what has changed is close to being many changes, so that the next small operations
    /// go together in the journal.
    pub fn make_room(&mut self) -> Result {
        if self.journal.is_filling() {
            self.flush()?;
        }
        Ok(())
    }

    /// Performs an operation and, if it finds no room but saving yields more, repeats it.
    fn with_room<T>(&mut self, mut action: impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
        let result = action(self);
        if matches!(result, Err(Status::DISK_FULL)) && !self.released.is_empty() {
            self.flush()?;
            return action(self);
        }
        result
    }

    /// Stops using the volume and returns the disk.
    pub fn unmount(mut self) -> Result<Disk> {
        self.finish()?;
        self.journal.wait_for_flights();
        Ok(self.journal.into_disk())
    }

    /// Clusters it has and sectors in each.
    pub fn geometry(&self) -> (u32, u32) {
        (self.cluster_count, self.sectors_per_cluster)
    }

    /// Its serial number and its name.
    pub fn identity(&mut self) -> Result<(u32, String)> {
        let (_, data) = self.read_directory(self.root)?;
        let entries = data.as_chunks::<ENTRY>().0.iter();
        let mut entries = entries.take_while(|raw| raw[0] != 0);
        let is_label = |raw: &&[u8; ENTRY]| {
            raw[0] != DELETED && raw[11] != LONG_NAME && raw[11] & VOLUME_LABEL != 0
        };
        let label = entries.find(is_label).map(|raw| {
            let text = raw[..11].trim_ascii_end().iter();
            text.map(|&c| if c.is_ascii() { c as char } else { '_' })
                .collect()
        });
        Ok((self.serial, label.unwrap_or_default()))
    }

    /// The name of a FAT32 volume is one more entry of its root folder.
    pub fn set_label(&mut self, label: &str) -> Result {
        let mut raw = label_entry(label)?;
        if label.is_empty() {
            raw[0] = DELETED;
        }
        let (mut chain, data) = self.read_directory(self.root)?;
        let (entries, _) = data.as_chunks::<ENTRY>();
        let used = entries.iter().take_while(|raw| raw[0] != 0);
        let is_label = |raw: &[u8; ENTRY]| {
            raw[0] != DELETED && raw[11] != LONG_NAME && raw[11] & VOLUME_LABEL != 0
        };
        let place = match used.clone().position(is_label) {
            Some(at) => at,
            None if label.is_empty() => return Ok(()),
            None => {
                let free = used.clone().position(|raw| raw[0] == DELETED);
                free.unwrap_or(used.count())
            }
        };
        if place == entries.len() {
            chain.push(self.allocate_zeroed(chain.last().copied())?);
        }
        self.forget_folder(self.root);
        self.change_range(&chain, place * ENTRY, &raw)?;
        self.flush_if_many()
    }

    pub fn capacity(&self) -> u64 {
        self.cluster_count as u64 * self.cluster_size() as u64
    }

    /// The root folder has no entry in any other.
    pub fn root(&self) -> Entry {
        Entry {
            name: String::new(),
            attributes: DIRECTORY,
            size: 0,
            created: 0,
            modified: 0,
            location: Location {
                directory: 0,
                index: 0,
            },
            first: self.root,
            long_entries: 0,
            parent: 0,
        }
    }

    pub fn is_root(entry: &Entry) -> bool {
        entry.location.directory == 0
    }

    fn cluster_size(&self) -> usize {
        self.sectors_per_cluster as usize * SECTOR
    }

    fn sector_of(&self, cluster: u32) -> u32 {
        self.data_start + (cluster - FIRST_CLUSTER) * self.sectors_per_cluster
    }

    // --- Cluster table ---

    fn check_cluster(&self, cluster: u32) -> Result<u32> {
        let valid = FIRST_CLUSTER..FIRST_CLUSTER + self.cluster_count;
        if valid.contains(&cluster) {
            Ok(cluster)
        } else {
            Err(Status::FILE_CORRUPT)
        }
    }

    /// Brings into the cache the sector of the table that describes a cluster and returns the
    /// position of its entry.
    fn load_fat(&mut self, cluster: u32) -> Result<usize> {
        let sector = self.fat_start + cluster / (SECTOR as u32 / 4);
        if self.fat_cache.0 != sector {
            self.sync_fat();
            // While it is being read, the cache is not valid for any sector.
            self.fat_cache.0 = 0;
            self.journal.read(sector, &mut self.fat_cache.1)?;
            self.fat_cache.0 = sector;
        }
        Ok(cluster as usize % (SECTOR / 4) * 4)
    }

    fn fat(&mut self, cluster: u32) -> Result<u32> {
        let at = self.load_fat(cluster)?;
        Ok(u32_at(&self.fat_cache.1, at) & 0x0FFF_FFFF)
    }

    fn set_fat(&mut self, cluster: u32, value: u32) -> Result {
        let at = self.load_fat(cluster)?;
        // The four high bits are reserved and must be preserved.
        let old = u32_at(&self.fat_cache.1, at);
        put32(&mut self.fat_cache.1, at, old & 0xF000_0000 | value);
        self.fat_dirty = true;
        // A free one does not belong to any file.
        if old & 0x0FFF_FFFF != 0 {
            self.chains.retain(|chain| !chain.has(cluster));
        }
        Ok(())
    }

    /// Passes the changes in the cache to those that have to be saved.
    fn sync_fat(&mut self) {
        if self.fat_dirty {
            self.forget_free_space();
            self.journal.change(self.fat_cache.0, &self.fat_cache.1);
            self.fat_dirty = false;
        }
    }

    /// What someone else's disk says that is free is no longer so: whoever wants to know will have
    /// to count it.
    fn forget_free_space(&mut self) {
        const MARK: u32 = 0x4161_5252;
        let mut data = [0; SECTOR];
        if let Some(sector) = self.info.take()
            && self.journal.read(sector, &mut data).is_ok()
            && u32_at(&data, 0) == MARK
        {
            data[488..496].fill(0xFF);
            self.journal.change(sector, &data);
        }
    }

    /// Next cluster of a file, or `None` if it is the last one.
    fn next(&mut self, cluster: u32) -> Result<Option<u32>> {
        match self.fat(cluster)? {
            0x0FFF_FFF8.. => Ok(None),
            next => self.check_cluster(next).map(Some),
        }
    }

    /// All the clusters of a file.
    fn chain(&mut self, first: u32) -> Result<Vec<u32>> {
        let mut clusters = Vec::new();
        let mut current = match first {
            0 => None,
            first => Some(self.check_cluster(first)?),
        };
        while let Some(cluster) = current {
            // If there are more than in the volume, the chain loops back on itself.
            if clusters.len() >= self.cluster_count as usize {
                return Err(Status::FILE_CORRUPT);
            }
            clusters.push(cluster);
            current = self.next(cluster)?;
        }
        Ok(clusters)
    }

    /// The same, without walking it again if it is one of the last ones used.
    fn known_chain(&mut self, first: u32) -> Result<Arc<Vec<u32>>> {
        let mut chains = self.chains.iter();
        if let Some(at) = chains.rposition(|chain| chain.clusters.first() == Some(&first)) {
            self.chains[at..].rotate_left(1);
            return Ok(self.chains[self.chains.len() - 1].clusters.clone());
        }
        let clusters = Arc::new(self.chain(first)?);
        self.remember(&clusters);
        Ok(clusters)
    }

    /// Remembers a file's clusters, and forgets those that have gone unused the longest.
    fn remember(&mut self, clusters: &Arc<Vec<u32>>) {
        const FILES: usize = 32;
        /// Among all of them, unless the last one already has more: it is 1 MB.
        const CLUSTERS: usize = 256 << 10;
        let Some(first) = clusters.first() else {
            return;
        };
        self.chains
            .retain(|chain| chain.clusters.first() != Some(first));
        self.chains.push(Chain::new(clusters.clone()));
        let mut total = 0;
        let kept = self.chains.iter().rev().take(FILES).take_while(|chain| {
            total += chain.clusters.len();
            total <= CLUSTERS
        });
        let kept = kept.count().max(1);
        self.chains.drain(..self.chains.len() - kept);
    }

    /// Allocates a cluster and links it after `previous`.
    fn allocate(&mut self, previous: Option<u32>) -> Result<u32> {
        for i in 0..self.cluster_count {
            let offset = (self.next_free - FIRST_CLUSTER + i) % self.cluster_count;
            let cluster = FIRST_CLUSTER + offset;
            if self.fat(cluster)? == 0 && !self.is_released(cluster) {
                self.set_fat(cluster, END_OF_CHAIN)?;
                if let Some(previous) = previous {
                    self.set_fat(previous, cluster)?;
                }
                self.next_free = cluster;
                return Ok(cluster);
            }
        }
        Err(Status::DISK_FULL)
    }

    fn allocate_zeroed(&mut self, previous: Option<u32>) -> Result<u32> {
        let cluster = self.allocate(previous)?;
        let zeros = alloc::vec![0; self.cluster_size()];
        self.journal.write(self.sector_of(cluster), &zeros)?;
        Ok(cluster)
    }

    fn is_released(&self, cluster: u32) -> bool {
        let before = self.released.range(..=cluster).next_back();
        before.is_some_and(|(_, &end)| cluster < end)
    }

    fn free(&mut self, cluster: u32) -> Result {
        self.set_fat(cluster, 0)?;
        self.next_free = self.next_free.min(cluster);
        match self.released.range_mut(..=cluster).next_back() {
            Some((_, end)) if *end == cluster => *end += 1,
            _ => {
                self.released.insert(cluster, cluster + 1);
            }
        }
        Ok(())
    }

    /// Frees the clusters of something that is no longer in any folder. If there are many, it saves
    /// along the way, and a power cut would only leave the remaining ones in use.
    fn free_chain(&mut self, first: u32) -> Result {
        self.forget_folder(first);
        let mut chain = self.chain(first)?;
        while !chain.is_empty() {
            self.free_last(&mut chain, 0)?;
            self.flush_if_many()?;
        }
        Ok(())
    }

    /// Frees a few of the last clusters, without going past `keep`.
    fn free_last(&mut self, chain: &mut Vec<u32>, keep: usize) -> Result {
        let end = keep.max(chain.len().saturating_sub(FREE_STEP));
        for cluster in chain.drain(end..) {
            self.free(cluster)?;
        }
        match chain.last() {
            Some(&last) => self.set_fat(last, END_OF_CHAIN),
            None => Ok(()),
        }
    }

    /// Free clusters; walks the whole table.
    pub fn free_clusters(&mut self) -> Result<u32> {
        let mut free = 0;
        for cluster in FIRST_CLUSTER..FIRST_CLUSTER + self.cluster_count {
            free += (self.fat(cluster)? == 0) as u32;
        }
        Ok(free)
    }

    // --- File contents ---

    /// Translates a range of a file into contiguous pieces of the disk.
    fn segments(&self, chain: &[u32], offset: usize, length: usize) -> Result<Vec<Segment>> {
        let cluster_size = self.cluster_size();
        let mut segments: Vec<Segment> = Vec::new();
        let (mut at, end) = (offset, offset + length);
        while at < end {
            let cluster = *chain.get(at / cluster_size).ok_or(Status::FILE_CORRUPT)?;
            let inside = at % cluster_size;
            let count = (cluster_size - inside).min(end - at);
            let sector = self.sector_of(cluster) + (inside / SECTOR) as u32;
            let skip = inside % SECTOR;
            match segments.last_mut() {
                Some(last)
                    if (last.skip + last.length).is_multiple_of(SECTOR)
                        && last.sector + ((last.skip + last.length) / SECTOR) as u32 == sector =>
                {
                    last.length += count;
                }
                _ => segments.push(Segment {
                    sector,
                    skip,
                    length: count,
                }),
            }
            at += count;
        }
        Ok(segments)
    }

    fn read_range(&mut self, chain: &[u32], offset: usize, mut buffer: &mut [u8]) -> Result {
        for segment in self.segments(chain, offset, buffer.len())? {
            let (part, rest) = buffer.split_at_mut(segment.length);
            buffer = rest;
            self.journal.read_segment(&segment, part)?;
        }
        Ok(())
    }

    fn write_range(&mut self, chain: &[u32], offset: usize, mut data: &[u8]) -> Result {
        for segment in self.segments(chain, offset, data.len())? {
            let (part, rest) = data.split_at(segment.length);
            data = rest;
            self.journal.write_segment(&segment, part)?;
        }
        Ok(())
    }

    /// Like `write_range`, for the contents of folders: it is saved with everything else.
    fn change_range(&mut self, chain: &[u32], offset: usize, mut data: &[u8]) -> Result {
        for segment in self.segments(chain, offset, data.len())? {
            let (part, rest) = data.split_at(segment.length);
            data = rest;
            self.journal.change_segment(&segment, part)?;
        }
        Ok(())
    }

    /// Reads from `offset` and returns how many bytes there were.
    pub fn read(&mut self, entry: &Entry, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let available = entry.size.saturating_sub(offset);
        let count = available.min(buffer.len() as u64) as usize;
        if count > 0 {
            let chain = self.known_chain(entry.first)?;
            self.read_range(&chain, offset as usize, &mut buffer[..count])?;
        }
        Ok(count)
    }

    /// The same read, to be done without holding the volume. `None` if it has to be done here.
    pub fn plan(&mut self, entry: &Entry, offset: u64, length: usize) -> Result<Option<Flight>> {
        let available = entry.size.saturating_sub(offset);
        let count = available.min(length as u64) as usize;
        if count == 0 {
            return Ok(None);
        }
        let chain = self.known_chain(entry.first)?;
        let segments = self.segments(&chain, offset as usize, count)?;
        let flights = self.journal.flights(&segments).cloned();
        Ok(flights.map(|flights| Flight::new(&flights, segments)))
    }

    /// Writes at `offset`, extending the file if needed.
    pub fn write(&mut self, entry: &mut Entry, offset: u64, data: &[u8]) -> Result {
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or(Status::DISK_FULL)?;
        if data.is_empty() {
            return Ok(());
        }
        if end > entry.size {
            self.with_room(|volume| volume.resize(entry, end, offset))?;
        }
        let chain = self.known_chain(entry.first)?;
        self.write_range(&chain, offset as usize, data)?;
        entry.modified = time::now();
        self.update(entry)
    }

    /// Bytes of each cluster.
    pub fn unit(&self) -> usize {
        self.cluster_size()
    }

    /// Changes the size, and what grows keeps whatever the disk had.
    pub fn reserve(&mut self, entry: &mut Entry, size: u64) -> Result {
        self.with_room(|volume| volume.resize(entry, size, 0))?;
        self.flush_if_many()
    }

    pub fn clusters(&mut self, entry: &Entry) -> Result<Vec<u32>> {
        Ok(Arc::unwrap_or_clone(self.known_chain(entry.first)?))
    }

    /// Reads some clusters already known, without going through the entry of the file.
    pub fn read_at(&mut self, clusters: &[u32], offset: u64, buffer: &mut [u8]) -> Result {
        self.read_range(clusters, offset as usize, buffer)
    }

    pub fn write_at(&mut self, clusters: &[u32], offset: u64, data: &[u8]) -> Result {
        self.write_range(clusters, offset as usize, data)
    }

    /// Changes the size. Whatever grows is set to zero.
    pub fn set_size(&mut self, entry: &mut Entry, size: u64) -> Result {
        self.with_room(|volume| volume.resize(entry, size, size))?;
        self.flush_if_many()
    }

    /// On growing, it fills with zeros only up to `zero_until`, which is where the caller is going
    /// to write from.
    fn resize(&mut self, entry: &mut Entry, size: u64, zero_until: u64) -> Result {
        let new_size = u32::try_from(size).map_err(|_| Status::DISK_FULL)?;
        let mut chain = Arc::unwrap_or_clone(self.known_chain(entry.first)?);
        let old_clusters = chain.len();
        let wanted = (new_size as usize).div_ceil(self.cluster_size());
        // For large sizes, whether it fits is checked first: allocating costs much more than
        // counting.
        let growth = wanted.saturating_sub(old_clusters);
        if growth > COUNT_FIRST && growth > self.free_clusters()? as usize {
            return Err(Status::DISK_FULL);
        }
        while chain.len() < wanted {
            match self.allocate(chain.last().copied()) {
                Ok(cluster) => chain.push(cluster),
                Err(error) => {
                    // If it does not fit, it stays as it was.
                    self.cut_chain(entry, &mut chain, old_clusters)?;
                    return Err(error);
                }
            }
            if self.journal.has_many() {
                // After a power cut it would have extra clusters, but they would not be lost.
                entry.first = chain[0];
                self.store(entry)?;
                self.flush()?;
            }
        }
        self.cut_chain(entry, &mut chain, wanted)?;
        entry.first = if wanted == 0 { 0 } else { chain[0] };
        let chain = Arc::new(chain);
        self.remember(&chain);

        let mut at = entry.size;
        let zero_end = zero_until.min(size);
        let zeros = [0; 4096];
        while at < zero_end {
            let count = (zero_end - at).min(zeros.len() as u64) as usize;
            self.write_range(&chain, at as usize, &zeros[..count])?;
            at += count as u64;
        }
        entry.size = size;
        entry.modified = time::now();
        self.store(entry)
    }

    /// Frees a file's clusters from `keep` on, from back to front: if it has to save along the way,
    /// the file is merely shorter.
    fn cut_chain(&mut self, entry: &mut Entry, chain: &mut Vec<u32>, keep: usize) -> Result {
        while chain.len() > keep {
            self.free_last(chain, keep)?;
            entry.first = chain.first().copied().unwrap_or(0);
            let room = chain.len() * self.cluster_size();
            entry.size = entry.size.min(room as u64);
            self.store(entry)?;
            self.flush_if_many()?;
        }
        Ok(())
    }

    // --- Carpetas ---

    fn read_directory(&mut self, first: u32) -> Result<(Vec<u32>, Vec<u8>)> {
        let chain = self.chain(first)?;
        let size = chain.len() * self.cluster_size();
        if size > MAX_DIRECTORY {
            return Err(Status::FILE_CORRUPT);
        }
        let mut data = alloc::vec![0; size];
        self.read_range(&chain, 0, &mut data)?;
        Ok((chain, data))
    }

    /// Contents of a folder, with `.` and `..` if it has them.
    pub fn list(&mut self, directory: &Entry) -> Result<Vec<Entry>> {
        let (_, data) = self.read_directory(directory.first)?;
        let mut entries = Vec::new();
        // Long name being gathered, from the last part to the first.
        let mut long: Vec<u16> = Vec::new();
        let (mut expected, mut checksum, mut count) = (0, 0, 0);
        for (index, raw) in data.as_chunks::<ENTRY>().0.iter().enumerate() {
            if raw[0] == 0 {
                break;
            }
            if raw[0] == DELETED {
                expected = 0;
                long.clear();
                continue;
            }
            if raw[11] == LONG_NAME {
                let order = raw[0] & 0x3F;
                if raw[0] & 0x40 != 0 {
                    long.clear();
                    (expected, checksum, count) = (order, raw[13], order as u32);
                }
                if order == 0 || order != expected || raw[13] != checksum {
                    expected = 0;
                    long.clear();
                    continue;
                }
                let part = LONG_OFFSETS.map(|at| u16_at(raw, at));
                long.splice(0..0, part);
                expected -= 1;
                // Zero indicates that only the short entry is missing.
                continue;
            }
            let complete = !long.is_empty() && expected == 0 && short_checksum(raw) == checksum;
            let name = if complete {
                let end = long.iter().position(|&c| c == 0).unwrap_or(long.len());
                String::from_utf16_lossy(&long[..end])
            } else {
                decode_short_name(raw)
            };
            let long_entries = if complete { count } else { 0 };
            long.clear();
            if raw[11] & VOLUME_LABEL != 0 {
                continue;
            }
            let [created, modified] = times_of(raw);
            entries.push(Entry {
                name,
                attributes: raw[11],
                size: u32_at(raw, 28) as u64,
                created,
                modified,
                location: Location {
                    directory: directory.first,
                    index: index as u32,
                },
                first: first_cluster(raw),
                long_entries,
                parent: 0,
            });
        }
        Ok(entries)
    }

    pub fn find(&mut self, directory: &Entry, name: &str) -> Result<Option<Entry>> {
        let entries = self.list(directory)?;
        Ok(entries
            .into_iter()
            .find(|entry| same_name(&entry.name, name)))
    }

    /// Whether an entry is one of those of a folder.
    pub fn is_in(entry: &Entry, folder: &Entry) -> bool {
        entry.location.directory == folder.first
    }

    /// When a folder was created and when it changed, as the disk says.
    pub fn times(&mut self, folder: &Entry) -> Result<[i64; 2]> {
        if Self::is_root(folder) {
            return Ok([folder.created, folder.modified]);
        }
        let (.., raw) = self.raw_entry(folder.location)?;
        Ok(times_of(&raw))
    }

    /// Where the entry of a folder is, from its first cluster. The root has none, and on someone
    /// else's disk `..` may lead nowhere.
    fn place_of(&mut self, folder: u32) -> Result<Option<Location>> {
        if folder == self.root {
            return Ok(None);
        }
        if let Some((last, place)) = self.last_folder
            && last == folder
        {
            return Ok(Some(place));
        }
        let mut dots = [0; ENTRY];
        self.read_range(&[folder], ENTRY, &mut dots)?;
        if dots[..11] != *b"..         " {
            return Ok(None);
        }
        let above = match first_cluster(&dots) {
            0 => self.root,
            above => above,
        };
        let data = match self.read_directory(above) {
            Ok((_, data)) => data,
            Err(Status::FILE_CORRUPT) => return Ok(None),
            Err(error) => return Err(error),
        };
        let entries = data.as_chunks::<ENTRY>().0.iter();
        let mut entries = entries.take_while(|raw| raw[0] != 0);
        let index = entries.position(|raw| {
            raw[0] != DELETED
                && raw[11] & (DIRECTORY | VOLUME_LABEL) == DIRECTORY
                && first_cluster(raw) == folder
        });
        let place = index.map(|index| Location {
            directory: above,
            index: index as u32,
        });
        self.last_folder = place.map(|place| (folder, place));
        Ok(place)
    }

    /// Notes down that what a folder has is changing now. It is saved together with that change.
    fn touch(&mut self, folder: u32) -> Result {
        let Some(place) = self.place_of(folder)? else {
            return Ok(());
        };
        let (date, time) = encode_time(time::now());
        let (chain, at, mut raw) = self.raw_entry(place)?;
        if (u16_at(&raw, 24), u16_at(&raw, 22)) == (date, time) {
            return Ok(());
        }
        put_modified(&mut raw, (date, time));
        self.change_range(&chain, at, &raw)
    }

    /// The entry of that folder is no longer where it was, or its cluster is of nobody.
    fn forget_folder(&mut self, first: u32) {
        self.last_folder.take_if(|(last, _)| *last == first);
    }

    /// Creates a file or a folder. The name must not already exist.
    pub fn create(&mut self, parent: &Entry, name: &str, attributes: u8) -> Result<Entry> {
        let entry = self.with_room(|volume| volume.add(parent, name, attributes))?;
        self.flush_if_many()?;
        Ok(entry)
    }

    fn add(&mut self, parent: &Entry, name: &str, attributes: u8) -> Result<Entry> {
        if !is_valid_name(name) {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        let now = time::now();
        let mut entry = Entry {
            name: name.into(),
            attributes,
            size: 0,
            created: now,
            modified: now,
            location: parent.location,
            first: 0,
            long_entries: 0,
            parent: 0,
        };
        if attributes & DIRECTORY != 0 {
            entry.first = self.allocate_zeroed(None)?;
            let dots = Self::dots(&entry, parent);
            self.change_range(&[entry.first], 0, &dots)?;
        }
        let first = entry.first;
        let result = self.link(parent, entry);
        if result.is_err() {
            self.free_chain(first)?;
        }
        result
    }

    /// The first two entries of a folder: itself and its parent.
    fn dots(entry: &Entry, parent: &Entry) -> [u8; ENTRY * 2] {
        // For "..", the root folder is indicated with a zero.
        let parent_cluster = if Self::is_root(parent) {
            0
        } else {
            parent.first
        };
        let mut dots = [0; ENTRY * 2];
        for (raw, (name, cluster)) in dots.as_chunks_mut::<ENTRY>().0.iter_mut().zip([
            (b".          ", entry.first),
            (b"..         ", parent_cluster),
        ]) {
            raw[..11].copy_from_slice(name);
            let entry = Entry {
                attributes: DIRECTORY,
                size: 0,
                first: cluster,
                ..entry.clone()
            };
            encode_entry(raw, &entry);
        }
        dots
    }

    /// Renames a file or moves it to another folder. The new name must not exist, unless it is its
    /// own with different case or that of `replaced`, which is deleted. After a power cut either
    /// the old or the new one is there, whole: never neither.
    pub fn rename(
        &mut self,
        entry: &Entry,
        parent: &Entry,
        name: &str,
        replaced: Option<&Entry>,
    ) -> Result<Entry> {
        let mut replaced = replaced.cloned();
        let renamed = self.with_room(|volume| {
            if let Some(replaced) = &replaced {
                volume.unlink(replaced)?;
            }
            let renamed = volume.relocate(entry, parent, name);
            if renamed.is_err()
                && let Some(replaced) = &mut replaced
            {
                // It stays as it was: it fits in the gap it has just left.
                *replaced = volume.link(parent, replaced.clone())?;
            }
            renamed
        })?;
        if let Some(replaced) = replaced {
            self.free_chain(replaced.first)?;
        }
        self.flush_if_many()?;
        Ok(renamed)
    }

    fn relocate(&mut self, entry: &Entry, parent: &Entry, name: &str) -> Result<Entry> {
        if !is_valid_name(name) {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        // The new entry is created first: if something fails, nothing is lost.
        let renamed = Entry {
            name: name.into(),
            ..entry.clone()
        };
        let renamed = self.link(parent, renamed)?;
        if entry.is_directory() && entry.location.directory != parent.first {
            let dots = Self::dots(&renamed, parent);
            self.change_range(&[entry.first], 0, &dots)?;
        }
        self.unlink(entry)?;
        Ok(renamed)
    }

    /// Records in a folder a file that already has its data.
    fn link(&mut self, parent: &Entry, mut entry: Entry) -> Result<Entry> {
        let name = entry.name.as_str();
        let (mut chain, mut data) = self.read_directory(parent.first)?;
        let used: Vec<[u8; 11]> = data
            .as_chunks::<ENTRY>()
            .0
            .iter()
            .take_while(|raw| raw[0] != 0)
            .filter(|raw| raw[0] != DELETED && raw[11] != LONG_NAME)
            .filter_map(|raw| raw[..11].try_into().ok())
            .collect();

        let exact = exact_short_name(name).filter(|short| !used.contains(short));
        let (short, long): (_, Vec<u16>) = match exact {
            Some(short) => (short, Vec::new()),
            None => (make_short_name(name, &used)?, name.encode_utf16().collect()),
        };
        let long_entries = long.len().div_ceil(LONG_CHARS);
        let needed = long_entries + 1;

        // First free run in which all the entries fit consecutively.
        let is_free = |raw: &[u8]| raw[0] == 0 || raw[0] == DELETED;
        let mut run = 0;
        let mut start = None;
        for (index, raw) in data.as_chunks::<ENTRY>().0.iter().enumerate() {
            run = if is_free(raw) { run + 1 } else { 0 };
            if run == needed {
                start = Some(index + 1 - needed);
                break;
            }
        }
        let start = start.unwrap_or(data.len() / ENTRY - run);
        while data.len() < (start + needed) * ENTRY {
            if data.len() + self.cluster_size() > MAX_DIRECTORY {
                return Err(Status::DISK_FULL);
            }
            let last = chain.last().copied();
            chain.push(self.allocate_zeroed(last)?);
            data.resize(data.len() + self.cluster_size(), 0);
        }

        entry.location = Location {
            directory: parent.first,
            index: (start + long_entries) as u32,
        };
        entry.long_entries = long_entries as u32;

        let mut raw = alloc::vec![0; needed * ENTRY];
        let checksum = short_checksum(&short);
        for (position, raw) in raw
            .as_chunks_mut::<ENTRY>()
            .0
            .iter_mut()
            .take(long_entries)
            .enumerate()
        {
            // They are saved in reverse, and the first one carries a mark.
            let order = long_entries - position;
            raw[0] = order as u8 | if position == 0 { 0x40 } else { 0 };
            raw[11] = LONG_NAME;
            raw[13] = checksum;
            let part = &long[(order - 1) * LONG_CHARS..];
            for (i, at) in LONG_OFFSETS.into_iter().enumerate() {
                // After the name goes a null, and the rest is filled with ones.
                let c = part.get(i).copied();
                put16(
                    raw,
                    at,
                    c.unwrap_or(if i == part.len() { 0 } else { 0xFFFF }),
                );
            }
        }
        let last = &mut raw[long_entries * ENTRY..];
        last[..11].copy_from_slice(&short);
        encode_entry(last, &entry);
        self.touch(parent.first)?;
        self.change_range(&chain, start * ENTRY, &raw)?;
        Ok(entry)
    }

    /// Changes the data of an entry, except the name.
    pub fn update(&mut self, entry: &Entry) -> Result {
        self.store(entry)?;
        self.flush_if_many()
    }

    /// Turns a file or a folder, which must be empty, into a link.
    pub fn set_link(&mut self, entry: &mut Entry, data: &[u8]) -> Result {
        let mut link = Entry {
            attributes: entry.attributes & !DIRECTORY | LINK,
            first: 0,
            size: 0,
            ..entry.clone()
        };
        if entry.is_directory() {
            link.attributes |= FOLDER_LINK;
        }
        if let Err(error) = self.write(&mut link, 0, data) {
            // It stays as it was, without whatever has been allocated.
            self.store(entry)?;
            self.free_chain(link.first)?;
            return Err(error);
        }
        // The folder's dot entries no longer belong to anyone.
        self.free_chain(entry.first)?;
        *entry = link;
        self.flush_if_many()
    }

    fn store(&mut self, entry: &Entry) -> Result {
        if Self::is_root(entry) {
            return Ok(());
        }
        let (chain, at, mut raw) = self.raw_entry(entry.location)?;
        encode_entry(&mut raw, entry);
        self.change_range(&chain, at, &raw)
    }

    /// What there is in a place, with the clusters of its folder and the position among them.
    fn raw_entry(&mut self, place: Location) -> Result<(Vec<u32>, usize, [u8; ENTRY])> {
        let chain = self.chain(place.directory)?;
        let at = place.index as usize * ENTRY;
        let mut raw = [0; ENTRY];
        self.read_range(&chain, at, &mut raw)?;
        Ok((chain, at, raw))
    }

    /// Deletes a file, or a folder that is already empty.
    pub fn remove(&mut self, entry: &Entry) -> Result {
        let mut entry = entry.clone();
        if !entry.is_directory() {
            let mut chain = self.chain(entry.first)?;
            self.cut_chain(&mut entry, &mut chain, 0)?;
        }
        self.unlink(&entry)?;
        self.free_chain(entry.first)?;
        self.flush_if_many()
    }

    /// Removes a file from its folder, without touching its data.
    fn unlink(&mut self, entry: &Entry) -> Result {
        self.touch(entry.location.directory)?;
        self.forget_folder(entry.first);
        let chain = self.chain(entry.location.directory)?;
        let last = entry.location.index;
        for index in last - entry.long_entries..=last {
            self.change_range(&chain, index as usize * ENTRY, &[DELETED])?;
        }
        Ok(())
    }

    // --- Check ---

    /// Walks the whole volume and says what is wrong with it. Empty list: nothing.
    pub fn check(&mut self) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let mut used = alloc::vec![false; (FIRST_CLUSTER + self.cluster_count) as usize];
        // Each folder, with the first cluster of the one that contains it.
        let mut folders = alloc::vec![(String::from("C:"), self.root(), 0)];
        while let Some((path, folder, parent)) = folders.pop() {
            let mut names: Vec<String> = Vec::new();
            self.check_chain(&path, folder.first, &mut used, &mut problems)?;
            let Ok(entries) = self.list(&folder) else {
                problems.push(alloc::format!("{path}: no se puede leer"));
                continue;
            };
            for entry in entries {
                let path = alloc::format!("{path}\\{}", entry.name);
                let own = match entry.name.as_str() {
                    "." => Some(folder.first),
                    ".." => Some(parent),
                    _ => None,
                };
                if let Some(expected) = own {
                    if entry.first != expected {
                        problems.push(alloc::format!("{path}: lleva a otro sitio"));
                    }
                    continue;
                }
                if names.iter().any(|name| same_name(name, &entry.name)) {
                    problems.push(alloc::format!("{path}: está dos veces"));
                }
                names.push(entry.name.clone());
                if entry.is_directory() {
                    let parent = if Self::is_root(&folder) {
                        0
                    } else {
                        folder.first
                    };
                    folders.push((path, entry, parent));
                    continue;
                }
                let clusters = self.check_chain(&path, entry.first, &mut used, &mut problems)?;
                if clusters * self.cluster_size() < entry.size as usize {
                    problems.push(alloc::format!("{path}: le faltan datos"));
                }
            }
        }
        let mut lost = 0;
        for cluster in FIRST_CLUSTER..FIRST_CLUSTER + self.cluster_count {
            lost += (self.fat(cluster)? != 0 && !used[cluster as usize]) as u32;
        }
        if lost > 0 {
            problems.push(alloc::format!("{lost} grupos ocupados que no son de nadie"));
        }
        Ok(problems)
    }

    /// Marks a file's clusters as used and returns how many there are.
    fn check_chain(
        &mut self,
        path: &str,
        first: u32,
        used: &mut [bool],
        problems: &mut Vec<String>,
    ) -> Result<usize> {
        let Ok(chain) = self.chain(first) else {
            problems.push(alloc::format!("{path}: no se sabe dónde están sus datos"));
            return Ok(0);
        };
        for &cluster in &chain {
            if core::mem::replace(&mut used[cluster as usize], true) {
                problems.push(alloc::format!("{path}: comparte datos con otro"));
                break;
            }
        }
        Ok(chain.len())
    }
}

/// The first cluster that an entry names.
fn first_cluster(raw: &[u8]) -> u32 {
    (u16_at(raw, 20) as u32) << 16 | u16_at(raw, 26) as u32
}

/// When it was created and when it changed.
fn times_of(raw: &[u8]) -> [i64; 2] {
    [(16, 14), (24, 22)].map(|(date, time)| decode_time(u16_at(raw, date), u16_at(raw, time)))
}

fn put_modified(raw: &mut [u8], (date, time): (u16, u16)) {
    put16(raw, 18, date); // last access
    put16(raw, 22, time);
    put16(raw, 24, date);
}

/// Fills in all the fields of an entry except the name.
fn encode_entry(raw: &mut [u8], entry: &Entry) {
    let created = encode_time(entry.created);
    raw[11] = entry.attributes;
    put16(raw, 14, created.1);
    put16(raw, 16, created.0);
    put_modified(raw, encode_time(entry.modified));
    put16(raw, 20, (entry.first >> 16) as u16);
    put16(raw, 26, entry.first as u16);
    put32(raw, 28, entry.size as u32);
}

/// Where the volume is in a disk.
pub struct Place {
    pub start: u32,
    pub length: u32,
    /// There is a place for our journal, which is of nobody or already has it.
    pub has_gap: bool,
    /// Where that place starts.
    pub journal: u32,
}

fn find_place(disk: &mut Disk) -> Result<Place> {
    let mut sector = [0; SECTOR];
    disk.read(0, &mut sector)?;
    if sector[510..] != [0x55, 0xAA] {
        return Err(Status::FILE_CORRUPT);
    }
    // Some USB sticks have no partition table: the volume starts at the beginning.
    if sector[82..87] == *b"FAT32" && u16_at(&sector, 11) as usize == SECTOR {
        return Ok(Place {
            start: 0,
            length: disk.sectors,
            has_gap: false,
            journal: 0,
        });
    }
    find_partition(disk, &[0x0B, 0x0C])
}

/// The first partition of one of those kinds.
pub fn find_partition(disk: &mut Disk, kinds: &[u8]) -> Result<Place> {
    /// The table is another one, GPT, which starts in the following sector.
    const PROTECTED: u8 = 0xEE;
    let mut sector = [0; SECTOR];
    disk.read(0, &mut sector)?;
    if sector[510..] != [0x55, 0xAA] {
        return Err(Status::FILE_CORRUPT);
    }
    let partitions: Vec<(u8, u32, u32)> = (0..4)
        .map(|i| &sector[446 + 16 * i..][..16])
        .map(|entry| (entry[4], u32_at(entry, 8), u32_at(entry, 12)))
        .filter(|&(kind, ..)| kind != 0)
        .collect();
    let mut all = partitions.iter();
    let at = all.position(|(kind, ..)| kinds.contains(kind));
    let at = at.ok_or(Status::FILE_CORRUPT)?;
    let (_, start, length) = partitions[at];
    let end = |start: u32, length: u32| start as u64 + length as u64;
    let is_apart = |&(other, &(_, first, count)): &(usize, &(u8, u32, u32))| {
        other == at || end(first, count) <= start as u64 || end(start, length) <= first as u64
    };
    if !partitions.iter().enumerate().all(|one| is_apart(&one)) {
        return Err(Status::FILE_CORRUPT);
    }
    let mut next = [0; SECTOR];
    disk.read(journal::HEADER, &mut next)?;
    let is_free = next.iter().all(|&byte| byte == 0) || next.starts_with(journal::MAGIC);
    let mut all = partitions.iter();
    let has_gap =
        is_free && all.all(|&(kind, first, _)| kind != PROTECTED && first >= journal::RESERVED);
    Ok(Place {
        start,
        length,
        has_gap,
        journal: journal::HEADER,
    })
}

/// The entry that has the name of the volume.
fn label_entry(label: &str) -> Result<[u8; ENTRY]> {
    const LONGEST: usize = 11;
    const FORBIDDEN: &str = "\"&*+,./:;<=>?[\\]^|";
    let is_valid = |c: char| (' '..='~').contains(&c) && !FORBIDDEN.contains(c);
    if label.len() > LONGEST || !label.chars().all(is_valid) {
        return Err(Status::INVALID_VOLUME_LABEL);
    }
    let mut raw = [0; ENTRY];
    raw[..LONGEST].fill(b' ');
    raw[..label.len()].copy_from_slice(label.to_ascii_uppercase().as_bytes());
    raw[11] = VOLUME_LABEL;
    Ok(raw)
}

/// Creates a FAT32 partition that takes up the whole disk.
pub fn format(mut disk: Disk) -> Result<Disk> {
    const START: u32 = journal::RESERVED;
    let total = disk.sectors.checked_sub(START).ok_or(Status::DISK_FULL)?;
    disk.limit(Bounds::new(0..disk.sectors, 0..0));
    disk.write(journal::HEADER, &[0; SECTOR])?;
    let options = FormatOptions {
        is_own: true,
        ..FormatOptions::default()
    };
    let mut disk = format_at(disk, START..START + total, &options)?;

    // The partition table goes last: if something fails before, the permission is still there and it
    // can be tried again.
    disk.limit(Bounds::new(0..disk.sectors, 0..0));
    let mut table = [0; SECTOR];
    let partition = &mut table[446..462];
    partition[1..4].fill(0xFF); // no CHS address: the LBA one is used
    partition[4] = 0x0C; // FAT32
    partition[5..8].fill(0xFF);
    put32(partition, 8, START);
    put32(partition, 12, total);
    table[510..].copy_from_slice(&[0x55, 0xAA]);
    disk.write(0, &table)?;
    disk.flush()?;
    Ok(disk)
}

/// Gives a place of the disk a FAT32 volume. It writes nothing outside of it, and from then on the disk
/// can only be written there.
pub fn format_at(mut disk: Disk, place: Range<u32>, options: &FormatOptions) -> Result<Disk> {
    const RESERVED: u32 = 32;
    const FATS: u32 = 2;
    const INFO_SECTOR: u32 = 1;
    const BACKUP_SECTOR: u32 = 6;
    /// Who formats them, in the disks that are not only ours: some systems want to see this one.
    const USUAL: &[u8; 8] = b"MSDOS5.0";

    let start = place.start;
    if place.end > disk.sectors {
        return Err(Status::INVALID_PARAMETER);
    }
    let total = place.end.checked_sub(start).ok_or(Status::DISK_FULL)?;
    let label = match options.label {
        "" => None,
        label => Some(label_entry(label)?),
    };
    // Cluster sizes recommended by Microsoft.
    let sectors_per_cluster = match (options.cluster, total) {
        (Some(sectors), _) if sectors.is_power_of_two() && sectors <= 128 => sectors,
        (Some(_), _) => return Err(Status::INVALID_PARAMETER),
        (None, 0..=532_480) => 1,
        (None, 532_481..=16_777_216) => 8,
        (None, 16_777_217..=33_554_432) => 16,
        (None, 33_554_433..=67_108_864) => 32,
        _ => 64,
    };
    let per_fat_sector = (256 * sectors_per_cluster + FATS) / 2;
    let fat_sectors = total.saturating_sub(RESERVED).div_ceil(per_fat_sector);
    let used = RESERVED + FATS * fat_sectors;
    let clusters = total.saturating_sub(used) / sectors_per_cluster;
    if clusters < MIN_CLUSTERS {
        return Err(Status::DISK_FULL);
    }

    disk.limit(Bounds::new(place, 0..0));
    let mut boot = [0; SECTOR];
    boot[..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    boot[3..11].copy_from_slice(if options.is_own { MAKER } else { USUAL });
    put16(&mut boot, 11, SECTOR as u16);
    boot[13] = sectors_per_cluster as u8;
    put16(&mut boot, 14, RESERVED as u16);
    boot[16] = FATS as u8;
    boot[21] = 0xF8; // disco fijo
    put16(&mut boot, 24, 63);
    put16(&mut boot, 26, 255);
    put32(&mut boot, 28, start);
    put32(&mut boot, 32, total);
    put32(&mut boot, 36, fat_sectors);
    put32(&mut boot, 44, FIRST_CLUSTER); // root folder
    put16(&mut boot, 48, INFO_SECTOR as u16);
    put16(&mut boot, 50, BACKUP_SECTOR as u16);
    boot[64] = 0x80;
    boot[66] = 0x29;
    put32(
        &mut boot,
        67,
        time::now() as u32 ^ (time::now() >> 32) as u32,
    );
    match &label {
        Some(label) => boot[71..82].copy_from_slice(&label[..11]),
        None => boot[71..82].copy_from_slice(b"NO NAME    "),
    }
    boot[82..90].copy_from_slice(b"FAT32   ");
    boot[510..].copy_from_slice(&[0x55, 0xAA]);

    let mut info = [0; SECTOR];
    put32(&mut info, 0, 0x4161_5252);
    put32(&mut info, 484, 0x6141_7272);
    put32(&mut info, 488, u32::MAX); // free space not calculated
    put32(&mut info, 492, u32::MAX);
    put32(&mut info, 508, 0xAA55_0000);

    let zeros = alloc::vec![0; 128 * SECTOR];
    let (mut at, end) = (start, start + used + sectors_per_cluster);
    while at < end {
        let count = (end - at).min(128);
        disk.write(at, &zeros[..count as usize * SECTOR])?;
        at += count;
    }
    if let Some(label) = label {
        let mut first = [0; SECTOR];
        first[..ENTRY].copy_from_slice(&label);
        disk.write(start + used, &first)?;
    }
    for copy in [0, BACKUP_SECTOR] {
        disk.write(start + copy, &boot)?;
        disk.write(start + copy + INFO_SECTOR, &info)?;
    }
    let mut fat = [0; SECTOR];
    put32(&mut fat, 0, 0x0FFF_FFF8);
    put32(&mut fat, 4, END_OF_CHAIN);
    put32(&mut fat, 8, END_OF_CHAIN); // root folder, of one cluster
    for copy in 0..FATS {
        disk.write(start + RESERVED + copy * fat_sectors, &fat)?;
    }
    disk.flush()?;
    Ok(disk)
}
