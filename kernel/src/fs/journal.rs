//! Disk journal. A change in a folder or in the cluster table touches several sectors, and a power
//! cut between two would leave them half done. Here they are gathered in memory and saved at once:
//! first recorded in the journal and then in their place. If the power is cut before the journal is
//! finished, nothing has changed; if after, it is repeated on mounting.
//!
//! The contents of files do not go through the journal, but always reach the disk before the
//! folders that name them. The journal goes in the gap between the partition table and the first
//! partition, which nobody uses on windrost disks. In those with a GPT table, which is in that gap, it
//! goes at the end of the partition, after the volume:
//!
//! | Sectors | Contents |
//! |---|---|
//! | first | mark, sequence number, how many sectors there are and checksum |
//! | following | where each one goes, with four bytes per number |
//! | following | their contents |

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::fat::{put32, u32_at};
use super::flight::{Flights, Segment};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

type Result<T = ()> = core::result::Result<T, Status>;
type Sector = [u8; SECTOR];

/// Where it starts in the gap.
pub const HEADER: u32 = 1;
pub const MAGIC: &[u8; 8] = b"MIOSDIAR";
const PER_TABLE_SECTOR: usize = SECTOR / 4;
/// Those that fit in the gap, of 2047 sectors.
const MAX_SECTORS: usize = 2000;
/// What the largest journal takes up.
pub const LENGTH: u32 = (1 + MAX_SECTORS.div_ceil(PER_TABLE_SECTOR) + MAX_SECTORS) as u32;
/// From here on it is worth saving. It leaves plenty of room to finish an operation.
const MANY_SECTORS: usize = 512;
/// First sector of the partitions windrost creates, and what it leaves for the journal at the end of
/// those of a GPT disk.
pub const RESERVED: u32 = 2048;

/// The cluster table and its copies.
#[derive(Clone, Copy)]
pub struct Tables {
    pub start: u32,
    pub sectors: u32,
    pub count: u32,
    /// Where the volume ends.
    pub end: u32,
    /// Where the journal starts, outside of the volume.
    pub journal: u32,
}

pub struct Journal {
    disk: Disk,
    tables: Tables,
    /// The disk has the gap and belongs to windrost. If not, it is saved without a journal.
    enabled: bool,
    /// Changed sectors that are not yet on the disk.
    pending: BTreeMap<u32, Box<Sector>>,
    /// What each sector had in `pending` before what is being done now, which can still fail.
    undo: Option<BTreeMap<u32, Option<Box<Sector>>>>,
    /// Something has been written that may still be in the disk's cache.
    unflushed: bool,
    /// The journal has a change that would be repeated on mounting.
    in_use: bool,
    sequence: u64,
}

/// FNV-1a, eight bytes at a time. It detects a half-written journal.
fn checksum(data: &[u8]) -> u64 {
    data.as_chunks()
        .0
        .iter()
        .fold(0xCBF2_9CE4_8422_2325, |hash, &word| {
            let mixed = (hash ^ u64::from_le_bytes(word)).wrapping_mul(0x0000_0100_0000_01B3);
            // Without this, the high bits of each word would hardly count.
            mixed ^ mixed >> 32
        })
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    (u32_at(data, at + 4) as u64) << 32 | u32_at(data, at) as u64
}

fn put64(data: &mut [u8], at: usize, value: u64) {
    data[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// Where the checksum is in the header. While it is being calculated it is zero.
const CHECKSUM: usize = 24;

impl Journal {
    /// If a change was left half done, finishes it. Or forgets it, if another system has changed the
    /// disk since.
    pub fn open(disk: Disk, tables: Tables, enabled: bool, forget: bool) -> Result<Self> {
        let mut journal = Self {
            disk,
            tables,
            enabled,
            pending: BTreeMap::new(),
            undo: None,
            unflushed: false,
            in_use: false,
            sequence: 0,
        };
        if enabled && let Some(sectors) = journal.load()? {
            if !forget {
                journal.pending = sectors;
            }
            journal.apply()?;
            journal.in_use = true;
            journal.clear()?;
        }
        Ok(journal)
    }

    /// The change recorded in the journal, if it is whole.
    fn load(&mut self) -> Result<Option<BTreeMap<u32, Box<Sector>>>> {
        let mut header = [0; SECTOR];
        self.disk.read(self.tables.journal, &mut header)?;
        let count = u32_at(&header, 16) as usize;
        if header[..8] != *MAGIC || !(1..=MAX_SECTORS).contains(&count) {
            return Ok(None);
        }
        self.sequence = u64_at(&header, 8);
        let table_sectors = count.div_ceil(PER_TABLE_SECTOR);
        let mut data = alloc::vec![0; (1 + table_sectors + count) * SECTOR];
        self.disk.read(self.tables.journal, &mut data)?;
        let expected = u64_at(&data, CHECKSUM);
        put64(&mut data, CHECKSUM, 0);
        if checksum(&data) != expected {
            return Ok(None);
        }
        let (table, contents) = data[SECTOR..].split_at(table_sectors * SECTOR);
        let numbers = (0..count).map(|i| u32_at(table, i * 4));
        let sectors: BTreeMap<_, _> = numbers
            .zip(contents.as_chunks().0.iter().map(|data| Box::new(*data)))
            .collect();
        // Nothing may fall outside the volume.
        let valid = sectors
            .keys()
            .all(|n| (self.tables.start..self.tables.end).contains(n));
        Ok(valid.then_some(sectors))
    }

    /// Reads whole sectors, with any pending changes.
    pub fn read(&mut self, sector: u32, buffer: &mut [u8]) -> Result {
        let count = buffer.len() / SECTOR;
        // The most common thing when working with folders is requesting one that has just changed.
        if count == 1
            && let Some(changed) = self.pending.get(&sector)
        {
            buffer.copy_from_slice(&changed[..]);
            return Ok(());
        }
        self.disk.read(sector, buffer)?;
        for (number, changed) in self.pending.range(sector..sector + count as u32) {
            let at = (number - sector) as usize * SECTOR;
            buffer[at..at + SECTOR].copy_from_slice(&changed[..]);
        }
        Ok(())
    }

    /// Writes file contents directly, or clusters that do not belong to anyone yet.
    pub fn write(&mut self, sector: u32, data: &[u8]) -> Result {
        self.unflushed = true;
        self.disk.write(sector, data)
    }

    /// Reads a piece that may start and end in the middle of a sector.
    pub fn read_segment(&mut self, segment: &Segment, part: &mut [u8]) -> Result {
        /// How much extra can be read so as not to request the edges separately: each command to
        /// the disk costs almost the same, whether it moves one sector or a hundred.
        const TOGETHER: usize = 256 << 10;
        let end = segment.skip + part.len();
        let aligned = segment.skip == 0 && end.is_multiple_of(SECTOR);
        if !aligned && (SECTOR + 1..=TOGETHER).contains(&end) {
            let mut whole = alloc::vec![0; end.next_multiple_of(SECTOR)];
            self.read(segment.sector, &mut whole)?;
            part.copy_from_slice(&whole[segment.skip..end]);
            return Ok(());
        }
        let mut sector = [0; SECTOR];
        let (mut number, mut part) = (segment.sector, part);
        if segment.skip != 0 {
            let (head, rest) = part.split_at_mut(part.len().min(SECTOR - segment.skip));
            self.read(number, &mut sector)?;
            head.copy_from_slice(&sector[segment.skip..segment.skip + head.len()]);
            (number, part) = (number + 1, rest);
        }
        let whole = part.len() / SECTOR * SECTOR;
        let (middle, tail) = part.split_at_mut(whole);
        self.read(number, middle)?;
        if !tail.is_empty() {
            self.read(number + (whole / SECTOR) as u32, &mut sector)?;
            tail.copy_from_slice(&sector[..tail.len()]);
        }
        Ok(())
    }

    pub fn write_segment(&mut self, segment: &Segment, part: &[u8]) -> Result {
        let mut sector = [0; SECTOR];
        let (mut number, mut part) = (segment.sector, part);
        if segment.skip != 0 {
            let (head, rest) = part.split_at(part.len().min(SECTOR - segment.skip));
            self.read(number, &mut sector)?;
            sector[segment.skip..segment.skip + head.len()].copy_from_slice(head);
            self.write(number, &sector)?;
            (number, part) = (number + 1, rest);
        }
        let whole = part.len() / SECTOR * SECTOR;
        let (middle, tail) = part.split_at(whole);
        self.write(number, middle)?;
        if !tail.is_empty() {
            let last = number + (whole / SECTOR) as u32;
            self.read(last, &mut sector)?;
            sector[..tail.len()].copy_from_slice(tail);
            self.write(last, &sector)?;
        }
        Ok(())
    }

    /// Like `write_segment`, for what is saved with everything else.
    pub fn change_segment(&mut self, segment: &Segment, mut part: &[u8]) -> Result {
        let (mut number, mut skip) = (segment.sector, segment.skip);
        while !part.is_empty() {
            let (piece, rest) = part.split_at(part.len().min(SECTOR - skip));
            let mut sector = [0; SECTOR];
            if piece.len() < SECTOR {
                self.read(number, &mut sector)?;
            }
            sector[skip..skip + piece.len()].copy_from_slice(piece);
            self.change(number, &sector);
            (number, skip, part) = (number + 1, 0, rest);
        }
        Ok(())
    }

    /// Changes a sector of a folder or of the cluster table.
    pub fn change(&mut self, sector: u32, data: &Sector) {
        let old = self.pending.insert(sector, Box::new(*data));
        if let Some(undo) = &mut self.undo {
            undo.entry(sector).or_insert(old);
        }
    }

    /// From here on, the changes can be taken back until they are accepted.
    pub fn begin(&mut self) {
        self.undo = Some(BTreeMap::new());
    }

    pub fn accept(&mut self) {
        self.undo = None;
    }

    /// Leaves everything as it was when beginning. What has been written directly stays, but only on
    /// clusters that are again of nobody.
    pub fn take_back(&mut self) {
        for (sector, old) in self.undo.take().into_iter().flatten() {
            match old {
                Some(old) => self.pending.insert(sector, old),
                None => self.pending.remove(&sector),
            };
        }
    }

    pub fn has_many(&self) -> bool {
        self.pending.len() >= MANY_SECTORS
    }

    /// A few more small operations and there will be many.
    pub fn is_filling(&self) -> bool {
        self.pending.len() >= MANY_SECTORS / 2
    }

    /// Saves all the changes at once. When it returns, they can no longer be lost.
    pub fn commit(&mut self) -> Result {
        debug_assert!(self.undo.is_none(), "se guarda algo a medias");
        if self.pending.is_empty() {
            return self.sync();
        }
        if !self.enabled || self.pending.len() > MAX_SECTORS {
            // The last change in the journal cannot be applied again after this one.
            self.clear()?;
            self.sync()?;
            self.apply()?;
            return self.sync();
        }
        // Before the journal, the data it names has to be there, and in its place the previous
        // change, which is going to be erased from it.
        self.sync()?;
        let log = self.encode();
        self.in_use = true;
        self.write(self.tables.journal, &log)?;
        self.sync()?;
        self.apply()
    }

    /// The pending change, as it is saved in the journal.
    fn encode(&mut self) -> Vec<u8> {
        self.sequence += 1;
        let count = self.pending.len();
        let table_sectors = count.div_ceil(PER_TABLE_SECTOR);
        let mut log = alloc::vec![0; (1 + table_sectors + count) * SECTOR];
        log[..8].copy_from_slice(MAGIC);
        put64(&mut log, 8, self.sequence);
        put32(&mut log, 16, count as u32);
        let (table, contents) = log[SECTOR..].split_at_mut(table_sectors * SECTOR);
        let places = contents.as_chunks_mut().0;
        for (i, ((&number, data), place)) in self.pending.iter().zip(places).enumerate() {
            put32(table, i * 4, number);
            *place = **data;
        }
        let sum = checksum(&log);
        put64(&mut log, CHECKSUM, sum);
        log
    }

    /// Takes each change to its place, and those of the cluster table also to its copies.
    fn apply(&mut self) -> Result {
        let Tables {
            start,
            sectors,
            count,
            ..
        } = self.tables;
        let mut run: (u32, Vec<u8>) = (0, Vec::new());
        let mut runs = Vec::new();
        for (&number, data) in &self.pending {
            // Consecutive ones go in a single command, which is what costs.
            let follows = run.0 + (run.1.len() / SECTOR) as u32 == number;
            if !follows || number == start + sectors {
                runs.push(core::mem::replace(&mut run, (number, Vec::new())));
            }
            run.1.extend_from_slice(&data[..]);
        }
        runs.push(run);
        for (number, data) in runs.iter().filter(|(_, data)| !data.is_empty()) {
            let copies = if (start..start + sectors).contains(number) {
                count
            } else {
                1
            };
            for copy in 0..copies {
                self.write(number + copy * sectors, data)?;
            }
        }
        self.pending.clear();
        Ok(())
    }

    /// Saves all the changes without the journal, in several steps. Each one is whole on the disk before
    /// the next starts. `shape` says what a sector has in a step, if it has to be written in it.
    pub fn commit_in_steps(
        &mut self,
        steps: usize,
        shape: impl Fn(usize, u32, &Sector) -> Option<Sector>,
    ) -> Result {
        debug_assert!(self.undo.is_none(), "se guarda algo a medias");
        for step in 0..steps {
            self.sync()?;
            let mut runs: Vec<(u32, Vec<u8>)> = Vec::new();
            for (&number, data) in &self.pending {
                let Some(data) = shape(step, number, data) else {
                    continue;
                };
                match runs.last_mut() {
                    Some((first, run)) if *first + (run.len() / SECTOR) as u32 == number => {
                        run.extend_from_slice(&data);
                    }
                    _ => runs.push((number, data.to_vec())),
                }
            }
            for (number, data) in runs {
                self.write(number, &data)?;
            }
        }
        self.sync()?;
        self.pending.clear();
        Ok(())
    }

    /// Writes some of the changes, which are still to be saved with the others.
    pub fn write_some(&mut self, shape: impl Fn(u32, &Sector) -> Option<Sector>) -> Result {
        let some = self.pending.iter();
        let some = some.filter_map(|(&number, data)| Some((number, shape(number, data)?)));
        for (number, data) in some.collect::<Vec<_>>() {
            self.write(number, &data)?;
        }
        Ok(())
    }

    /// Where it may be written from now on.
    pub fn limit(&mut self, bounds: Bounds) {
        self.disk.limit(bounds);
    }

    /// Whether there is nothing to save.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Waits until what was written is really on the disk.
    pub fn sync(&mut self) -> Result {
        if self.unflushed {
            self.disk.flush()?;
            self.unflushed = false;
        }
        Ok(())
    }

    /// Empties the journal when its change is already in place. This way, if another system touches
    /// the disk, nothing of its is overwritten on returning.
    fn clear(&mut self) -> Result {
        if self.in_use {
            self.sync()?;
            self.write(self.tables.journal, &[0; SECTOR])?;
            self.in_use = false;
        }
        Ok(())
    }

    /// Saves what is pending and leaves the journal empty.
    pub fn finish(&mut self) -> Result {
        self.commit()?;
        self.clear()?;
        self.sync()
    }

    /// What is done every so often: saving or, if there is nothing, emptying the journal.
    pub fn tick(&mut self) -> Result {
        if self.pending.is_empty() {
            self.finish()
        } else {
            self.commit()
        }
    }

    /// Where to read contents without holding the disk, if it can and none of that is yet to be
    /// saved.
    pub fn flights(&self, segments: &[Segment]) -> Option<&Arc<Flights>> {
        let is_saved = |segment: &Segment| self.pending.range(segment.sectors()).next().is_none();
        let is_inside = |segment: &Segment| segment.sectors().end <= self.disk.sectors;
        let flights = self.disk.flights.as_ref()?;
        let can = |segment| is_saved(segment) && is_inside(segment);
        segments.iter().all(can).then_some(flights)
    }

    /// Waits for the reads that there are without holding it.
    pub fn wait_for_flights(&self) {
        if let Some(flights) = &self.disk.flights {
            flights.wait();
        }
    }

    pub fn into_disk(self) -> Disk {
        self.disk
    }
}
