//! NTFS volume, the format of Windows. There is no specification of Microsoft: it follows what the
//! documentation of the Linux drivers and the volumes themselves show.
//!
//! What it has is described by files: the first one, the MFT, is the table of all of them, with a
//! record for each. See `record.rs` for the records and `index.rs` for the folders.
//!
//! Its own log, `$LogFile`, is left empty, as other systems do that do not use it: ours is the one in
//! the gap before the partition (see `journal.rs`). An operation that fails halfway is taken back
//! whole. While there are changes, the volume says that it is in use, so that if Windows finds it like
//! that after a power cut, it checks it.
//!
//! The volumes of others are changed too, if they are right, but without our journal (see `foreign.rs`).

mod check;
mod extend;
mod foreign;
mod format;
mod index;
mod record;
mod secure;
mod space;
pub(super) mod upcase;

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::fat::{self, Entry, FOLDER_LINK, LINK, is_valid_name, put32, u32_at};
use super::flight::{Flight, Segment};
use super::journal::{self, Journal, Tables};
use super::volume::OnlyRead;
use crate::time;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, link};
use foreign::{Foreign, Log};
pub use format::{format, format_at};
use index::Node;
use record::{
    Attr, COMPRESSED, DATA, ENCRYPTED, FILE_NAME, File, Line, Piece, REPARSE, Record, Run, SPARSE,
    STANDARD, Stored, Value, align, cut, decode_list, encode_list, line_length, push, put16, put64,
    room, total, u16_at, u64_at,
};

type Result<T = ()> = core::result::Result<T, Status>;

/// How the records and the indexes are read: from here on, without joining runs.
const RECORD: usize = 1024;
/// What our boot sectors have where the code to start would go: Windows does not touch it.
const MAKER: &[u8; 8] = b"MI-OS   ";
const MAKER_AT: usize = 84;

/// The records with a fixed place.
const MFT: u64 = 0;
const MIRROR: u64 = 1;
const LOG: u64 = 2;
const VOLUME: u64 = 3;
const ROOT: u64 = 5;
const BITMAP_FILE: u64 = 6;
const BOOT: u64 = 7;
const BAD: u64 = 8;
const SECURE: u64 = 9;
const UPCASE: u64 = 10;
const EXTEND: u64 = 11;
/// From here on, those of the users.
const FIRST_USER: u64 = 24;
/// Those that the mirror has.
const MIRRORED: u64 = 4;
const NUMBER: u64 = (1 << 48) - 1;

/// Of a file, in its standard information.
const REPARSE_POINT: u32 = 0x400;
/// The same as `Entry` has: read-only, hidden, system and archive.
const SIMPLE: u32 = 0x27;
/// Only in the names: it is a folder.
const FOLDER: u32 = 0x1000_0000;

/// Where each thing is in the standard information.
const CREATED: usize = 0;
const MODIFIED: usize = 8;
const CHANGED: usize = 16;
const ACCESSED: usize = 24;
const ATTRIBUTES: usize = 32;
const SECURITY_ID: usize = 52;
const STANDARD_SIZE: usize = 72;

/// And in a name: its folder, a summary of the file and the name.
const NAME_SUMMARY: usize = 8;
const NAME_LENGTH: usize = 64;
const NAME_SPACE: usize = 65;
const NAME: usize = 66;
/// The name for MS-DOS, which goes with another one.
const DOS: u8 = 2;

const MAX_LINKS: usize = 1024;
/// Clusters that a file grows or shrinks at once, so that its changes fit in the journal.
const STEP: u64 = 1 << 21;

pub struct Volume {
    journal: Journal,
    /// The first sector, and how many each cluster has.
    start: u32,
    unit_sectors: u32,
    clusters: u32,
    record_size: usize,
    serial: u32,
    /// It is of windrost: it has a journal.
    own: bool,
    foreign: Foreign,
    /// Where the MFT is, how many records it has and where its copy starts.
    mft: Arc<Vec<Run>>,
    records: u64,
    mirror: u32,
    mirrored: u64,
    upcase: Vec<u16>,
    /// Which clusters are in use: where it is, and the pieces read.
    bitmap: Arc<Vec<Run>>,
    bits: BTreeMap<u32, Box<[u8; space::PIECE]>>,
    /// And which records, all of them.
    record_bits: Option<Vec<u8>>,
    files: BTreeMap<u64, Arc<File>>,
    nodes: BTreeMap<u32, Arc<Node>>,
    /// Files whose summary in the folders is no longer right. It is put right on saving.
    stale: BTreeSet<u64>,
    counts: Counts,
    /// What it had before what is being done now.
    before: Counts,
    foreign_before: Foreign,
    /// Clusters that have been freed and not yet saved: beginning and end of each run. They cannot be
    /// reused, because a power cut would return them to their owner.
    released: BTreeMap<u32, u32>,
    /// Those of what is being done now.
    releasing: Vec<Run>,
    /// The volume says that it is in use.
    marked: bool,
    /// The security descriptors, once they have been needed, and whether what is being done now has
    /// added any.
    catalog: Option<secure::Catalog>,
    is_catalog_new: bool,
    /// Another system had used it before it was mounted.
    was_out: bool,
}

#[derive(Clone, Copy, Default)]
struct Counts {
    free: Option<u32>,
    /// Where to start looking for free clusters.
    next_free: u32,
    next_record: u64,
}

/// Whether the volume of a disk is NTFS.
pub fn is_there(disk: &mut Disk) -> Result<bool> {
    Ok(find_place(disk)?.is_some())
}

/// The first partition, or the whole disk if it has no table.
fn find_place(disk: &mut Disk) -> Result<Option<fat::Place>> {
    let mut boot = [0; SECTOR];
    disk.read(0, &mut boot)?;
    if is_boot(&boot) {
        return Ok(Some(fat::Place {
            start: 0,
            length: disk.sectors,
            has_gap: false,
            journal: 0,
        }));
    }
    let Ok(place) = fat::find_partition(disk, &[0x07]) else {
        return Ok(None);
    };
    if place.start >= disk.sectors {
        return Ok(None);
    }
    // exFAT has the same kind.
    disk.read(place.start, &mut boot)?;
    Ok(is_boot(&boot).then_some(place))
}

fn is_boot(sector: &[u8]) -> bool {
    sector[3..11] == *b"NTFS    " && sector[510..] == [0x55, 0xAA]
}

/// The number of a record, in what names it together with how many times it has been used.
fn number_of(reference: u64) -> u64 {
    reference & NUMBER
}

fn corrupt<T>(value: Option<T>) -> Result<T> {
    value.ok_or(Status::FILE_CORRUPT)
}

impl Volume {
    /// The one of `C:`, which has to be ours.
    pub fn mount(disk: Disk) -> Result<Self> {
        Self::open_if(disk, true)
    }

    pub fn open(disk: Disk) -> Result<Self> {
        Self::open_if(disk, false)
    }

    pub fn is_own(&self) -> bool {
        self.own
    }

    /// Why it cannot be changed, if it cannot.
    pub fn only_read(&self) -> Option<OnlyRead> {
        self.foreign.only_read
    }

    /// Whether another system had used it before it was mounted.
    pub fn was_out(&self) -> bool {
        self.was_out
    }

    pub fn set_out(&mut self) {
        self.was_out = true;
    }

    fn open_if(mut disk: Disk, only_ours: bool) -> Result<Self> {
        let foreign = Status::UNRECOGNIZED_VOLUME;
        disk.limit(Bounds::default());
        let place = find_place(&mut disk)?.ok_or(foreign)?;
        Self::open_at(disk, &place, only_ours)
    }

    /// The one that is there, which has already been found.
    pub fn open_at(mut disk: Disk, place: &fat::Place, only_ours: bool) -> Result<Self> {
        let foreign = Status::UNRECOGNIZED_VOLUME;
        let mut boot = [0; SECTOR];
        disk.read(place.start, &mut boot)?;
        if !is_boot(&boot) {
            return Err(foreign);
        }
        let own = boot[MAKER_AT..][..8] == *MAKER && place.has_gap;
        if only_ours && !own {
            return Err(foreign);
        }
        let bad = if only_ours {
            foreign
        } else {
            Status::FILE_CORRUPT
        };
        let unit = match boot[13] {
            count @ 0..=0x80 => count as u32,
            power => 1_u32.checked_shl(256 - power as u32).unwrap_or(0),
        };
        let sectors = u64_at(&boot, 40);
        let is_right = u16_at(&boot, 11) as usize == SECTOR
            && unit.is_power_of_two()
            && unit <= 128
            && sectors < place.length as u64
            && place.start as u64 + place.length as u64 <= disk.sectors as u64;
        if !is_right {
            return Err(bad);
        }
        let clusters = (sectors / unit as u64) as u32;
        let record_size = match boot[64] as i8 {
            power @ -16..=-9 => 1 << -power,
            count @ 1..=8 => count as usize * unit as usize * SECTOR,
            _ => return Err(bad),
        };
        let place_of = |at| {
            u32::try_from(u64_at(&boot, at))
                .ok()
                .filter(|&n| n < clusters)
        };
        let (Some(mft), Some(mirror)) = (place_of(48), place_of(56)) else {
            return Err(bad);
        };

        let end = place.start + place.length;
        let sector_of = |cluster: u32| place.start + cluster * unit;
        // Before repeating what is in the journal: another system may have changed the disk since.
        let forget = own && Self::has_been_out(&mut disk, sector_of(mft), record_size, &sector_of)?;
        let journal = match own {
            true => place.journal..place.journal + journal::LENGTH,
            false => 0..0,
        };
        // Those of others are not let through to the disk until they are seen to be right.
        let bounds = Bounds::new(place.start..end, journal);
        let (bounds, later) = match own {
            true => (bounds, None),
            false => (Bounds::default(), Some(bounds)),
        };
        disk.limit(bounds);
        let tables = Tables {
            start: place.start,
            sectors: 0,
            count: 1,
            end,
            journal: place.journal,
        };
        let journal = Journal::open(disk, tables, own, forget)?;
        let mut volume = Self::new(journal, place.start, unit, clusters, record_size);
        volume.serial = u32_at(&boot, 72);
        volume.own = own;
        volume.mirror = mirror;
        volume.load_tables(mft)?;
        if forget {
            volume.was_out = true;
            volume.empty_log()?;
        }
        match later {
            None => volume.extend(place.length)?,
            Some(bounds) => volume.allow_changes(bounds)?,
        }
        Ok(volume)
    }

    fn new(journal: Journal, start: u32, unit: u32, clusters: u32, record_size: usize) -> Self {
        Self {
            journal,
            start,
            unit_sectors: unit,
            clusters,
            record_size,
            serial: 0,
            own: true,
            foreign: Foreign::default(),
            mft: Arc::default(),
            records: 0,
            mirror: 0,
            mirrored: MIRRORED,
            upcase: Vec::new(),
            bitmap: Arc::default(),
            bits: BTreeMap::new(),
            record_bits: None,
            files: BTreeMap::new(),
            nodes: BTreeMap::new(),
            stale: BTreeSet::new(),
            counts: Counts::default(),
            before: Counts::default(),
            foreign_before: Foreign::default(),
            released: BTreeMap::new(),
            releasing: Vec::new(),
            marked: false,
            catalog: None,
            is_catalog_new: false,
            was_out: false,
        }
    }

    /// Finds out where the MFT, the bitmap and the uppercase table are.
    fn load_tables(&mut self, mft: u32) -> Result {
        // Its first record says where the rest is; and, if it is in pieces, the first of them has
        // what it takes to read the others.
        let count = (self.record_size.div_ceil(self.unit())) as u32;
        self.mft = Arc::new(alloc::vec![Run {
            place: Some(mft),
            count,
        }]);
        self.records = 1;
        let first = self.first_record(MFT)?;
        for (piece, _) in &first.pieces {
            if let (DATA, 0, Value::Stored(stored)) =
                (piece.attr.kind, piece.start, &piece.attr.value)
            {
                self.mft = Arc::new(stored.runs.clone());
                self.records = stored.valid / self.record_size as u64;
            }
        }
        let file = self.load(MFT)?;
        self.note_mft(&file)?;
        let bitmap = self.load(BITMAP_FILE)?;
        let Value::Stored(stored) = &corrupt(bitmap.find(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        if stored.size < (self.clusters as u64).div_ceil(8) {
            return Err(Status::FILE_CORRUPT);
        }
        self.bitmap = Arc::new(stored.runs.clone());
        let table = self.load(UPCASE)?;
        let table = self.value(corrupt(table.find(DATA, ""))?)?;
        let table = table.as_chunks::<2>().0.iter();
        self.upcase = table.map(|&pair| u16::from_le_bytes(pair)).collect();
        if self.upcase.len() != upcase::UNITS {
            return Err(Status::FILE_CORRUPT);
        }
        self.counts.next_free = self.first_free();
        self.counts.next_record = FIRST_USER;
        self.load(ROOT)?;
        Ok(())
    }

    fn note_mft(&mut self, file: &File) -> Result {
        let Value::Stored(stored) = &corrupt(file.find(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        self.mft = Arc::new(stored.runs.clone());
        self.records = stored.valid / self.record_size as u64;
        Ok(())
    }

    /// Clusters from here on are given first: the ones before are for the MFT to grow without being cut
    /// in pieces.
    fn first_free(&self) -> u32 {
        const PART: u32 = 16;
        let end = |run: &Run| run.place.map_or(0, |place| place + run.count);
        let end = self.mft.last().map_or(0, end);
        (end + self.clusters / PART).min(self.clusters - 1)
    }

    // --- Saving ---

    /// Saves all the changes at once. When it returns, they can no longer be lost.
    pub fn flush(&mut self) -> Result {
        if !self.own && self.journal.is_empty() && self.stale.is_empty() {
            return self.journal.sync();
        }
        self.foreign.idle = 0;
        self.refresh_names()?;
        match self.own {
            true => self.journal.commit()?,
            false => self.commit_in_order()?,
        }
        self.forget_released();
        Ok(())
    }

    /// Saves whatever has changed since the last time. It has to be called every so often.
    pub fn tick(&mut self) -> Result {
        if self.own {
            self.refresh_names()?;
            self.journal.tick()?;
            self.forget_released();
            return Ok(());
        }
        const A_WHILE: u32 = 4;
        self.foreign.idle = self.foreign.idle.saturating_add(1);
        match self.foreign.idle >= A_WHILE {
            true => self.finish(),
            false => self.flush(),
        }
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
        // If something is not right, the mark stays for Windows to look at it.
        if self.marked && self.foreign.only_read.is_none() {
            self.set_mark(false)?;
            self.flush()?;
        }
        match self.own {
            true => self.journal.finish(),
            false => Ok(()),
        }
    }

    pub fn unmount(mut self) -> Result<Disk> {
        self.finish()?;
        self.journal.wait_for_flights();
        Ok(self.journal.into_disk())
    }

    /// Does something that is either done whole or not at all. If there is no room but saving yields
    /// more, it does it again.
    fn whole<T>(&mut self, mut action: impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
        if self.foreign.only_read.is_some() {
            return Err(Status::MEDIA_WRITE_PROTECTED);
        }
        loop {
            self.begin();
            let result = self.mark().and_then(|()| action(self));
            match result {
                Ok(done) => {
                    self.accept()?;
                    return Ok(done);
                }
                Err(error) => {
                    self.take_back();
                    self.note_failure(error);
                    if error != Status::DISK_FULL || self.released.is_empty() {
                        return Err(error);
                    }
                    self.flush()?;
                }
            }
        }
    }

    fn begin(&mut self) {
        self.before = self.counts;
        self.foreign_before = self.foreign.clone();
        self.is_catalog_new = false;
        self.journal.begin();
    }

    /// What has been done so far stays. Only when a power cut would leave nothing half done.
    fn accept(&mut self) -> Result {
        self.journal.accept();
        for run in core::mem::take(&mut self.releasing) {
            let start = run.place.expect("solo se liberan los que tienen sitio");
            space::insert(&mut self.released, start, start + run.count);
        }
        match self.journal.has_many() {
            true => self.flush(),
            false => Ok(()),
        }
    }

    /// The same in the middle of something long.
    fn checkpoint(&mut self) -> Result {
        let result = self.accept();
        self.begin();
        result
    }

    fn take_back(&mut self) {
        self.journal.take_back();
        self.releasing.clear();
        self.counts = self.before;
        let only_read = self.foreign.only_read;
        self.foreign = core::mem::take(&mut self.foreign_before);
        self.foreign.only_read = only_read;
        self.bits.clear();
        self.record_bits = None;
        self.files.clear();
        self.nodes.clear();
        self.marked = false;
        if self.is_catalog_new {
            self.catalog = None;
        }
        // The MFT may have grown.
        let file = self.load(MFT);
        _ = file.and_then(|file| self.note_mft(&file));
    }

    /// Before the first change, the volume says that it is in use.
    fn mark(&mut self) -> Result {
        if !self.marked {
            self.set_mark(true)?;
        }
        Ok(())
    }

    fn set_mark(&mut self, in_use: bool) -> Result {
        const FLAGS: usize = 10;
        let mut file = File::clone(&*self.load(VOLUME)?);
        let attr = file.find_mut(record::VOLUME_INFORMATION, "");
        let Value::Resident(data) = &mut corrupt(attr)?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        if data.len() < FLAGS + 2 {
            return Err(Status::FILE_CORRUPT);
        }
        let flags = u16_at(data, FLAGS);
        put16(data, FLAGS, flags & !1 | in_use as u16);
        self.save(&mut file)?;
        self.marked = in_use;
        Ok(())
    }

    // --- The log of Windows ---

    /// Whether another system has used the volume since the last time: ours leaves the log blank. If it
    /// has not finished with it, as when Windows hibernates, it cannot be touched.
    fn has_been_out(
        disk: &mut Disk,
        mft: u32,
        record_size: usize,
        sector_of: &dyn Fn(u32) -> u32,
    ) -> Result<bool> {
        const PAGE: usize = 4096;
        let mut raw = alloc::vec![0; record_size];
        let at = mft + LOG as u32 * (record_size / SECTOR) as u32;
        disk.read(at, &mut raw)?;
        let Ok(record) = Record::decode(&raw) else {
            // Half written, by ourselves.
            return Ok(false);
        };
        let mut attrs = record.pieces.iter().map(|(piece, _)| &piece.attr);
        let Some(Value::Stored(log)) = attrs.find(|a| a.kind == DATA).map(|a| &a.value) else {
            return Err(Status::FILE_CORRUPT);
        };
        let first = log.runs.first().and_then(|run| run.place);
        let mut pages = alloc::vec![0; PAGE * 2];
        disk.read(sector_of(corrupt(first)?), &mut pages)?;
        match foreign::state_of(&mut pages, PAGE) {
            Log::Blank => Ok(false),
            Log::Closed => Ok(true),
            Log::Pending => Err(Status::MEDIA_WRITE_PROTECTED),
        }
    }

    /// Leaves it as if nobody had ever used it.
    fn empty_log(&mut self) -> Result {
        let file = self.load(LOG)?;
        let Value::Stored(log) = &corrupt(file.find(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        self.fill(&log.runs, 0, log.allocated, 0xFF)
    }

    // --- Places ---

    pub fn unit(&self) -> usize {
        self.unit_sectors as usize * SECTOR
    }

    pub fn geometry(&self) -> (u32, u32) {
        (self.clusters, self.unit_sectors)
    }

    pub fn capacity(&self) -> u64 {
        self.clusters as u64 * self.unit() as u64
    }

    fn sector_of(&self, cluster: u32) -> u32 {
        self.start + cluster * self.unit_sectors
    }

    /// Translates a range into pieces of the disk. Those without a place are zeros.
    fn pieces(
        &self,
        runs: &[Run],
        offset: u64,
        length: usize,
    ) -> Result<Vec<(Option<Segment>, usize)>> {
        let unit = self.unit() as u64;
        let mut pieces = Vec::new();
        let (mut at, end) = (offset, offset + length as u64);
        let mut run_start = 0;
        for run in runs {
            if at >= end {
                break;
            }
            let run_end = run_start + run.count as u64 * unit;
            if at < run_end {
                let inside = at - run_start;
                let count = (end.min(run_end) - at) as usize;
                let segment = match run.place {
                    Some(place) if place as u64 + run.count as u64 <= self.clusters as u64 => {
                        Some(Segment {
                            sector: self.sector_of(place) + (inside / SECTOR as u64) as u32,
                            skip: (inside % SECTOR as u64) as usize,
                            length: count,
                        })
                    }
                    Some(_) => return Err(Status::FILE_CORRUPT),
                    None => None,
                };
                pieces.push((segment, count));
                at += count as u64;
            }
            run_start = run_end;
        }
        match at == end {
            true => Ok(pieces),
            false => Err(Status::FILE_CORRUPT),
        }
    }

    fn read_runs(&mut self, runs: &[Run], offset: u64, mut buffer: &mut [u8]) -> Result {
        for (segment, length) in self.pieces(runs, offset, buffer.len())? {
            let (part, rest) = buffer.split_at_mut(length);
            buffer = rest;
            match segment {
                Some(segment) => self.journal.read_segment(&segment, part)?,
                None => part.fill(0),
            }
        }
        Ok(())
    }

    /// The contents of files, which go straight to their place.
    fn write_runs(&mut self, runs: &[Run], offset: u64, mut data: &[u8]) -> Result {
        for (segment, length) in self.pieces(runs, offset, data.len())? {
            let (part, rest) = data.split_at(length);
            data = rest;
            let segment = segment.ok_or(Status::NOT_SUPPORTED)?;
            self.journal.write_segment(&segment, part)?;
        }
        Ok(())
    }

    /// What describes the volume, which is saved all at once.
    fn change_runs(&mut self, runs: &[Run], offset: u64, mut data: &[u8]) -> Result {
        for (segment, length) in self.pieces(runs, offset, data.len())? {
            let (part, rest) = data.split_at(length);
            data = rest;
            self.journal.change_segment(&corrupt(segment)?, part)?;
        }
        Ok(())
    }

    fn fill(&mut self, runs: &[Run], start: u64, end: u64, byte: u8) -> Result {
        const TOGETHER: u64 = 64 << 10;
        let data = alloc::vec![byte; TOGETHER.min(end.saturating_sub(start)) as usize];
        let mut at = start;
        while at < end {
            let count = TOGETHER.min(end - at);
            self.write_runs(runs, at, &data[..count as usize])?;
            at += count;
        }
        Ok(())
    }

    // --- Records ---

    fn read_raw(&mut self, number: u64) -> Result<Vec<u8>> {
        if number >= self.records {
            return Err(Status::FILE_CORRUPT);
        }
        let mut raw = alloc::vec![0; self.record_size];
        let runs = self.mft.clone();
        self.read_runs(&runs, number * self.record_size as u64, &mut raw)?;
        Ok(raw)
    }

    fn write_raw(&mut self, number: u64, raw: &[u8]) -> Result {
        let (runs, at) = (self.mft.clone(), number * self.record_size as u64);
        let mut raw = raw.to_vec();
        if !self.own {
            let old = self.read_raw(number)?;
            record::renumber(&mut raw, &old);
        }
        let raw = &raw[..];
        self.change_runs(&runs, at, raw)?;
        if number < self.mirrored && self.mirror != 0 {
            let segment = Segment {
                sector: self.sector_of(self.mirror) + (at / SECTOR as u64) as u32,
                skip: 0,
                length: raw.len(),
            };
            self.journal.change_segment(&segment, raw)?;
        }
        Ok(())
    }

    /// A file, by the number of its record.
    fn load(&mut self, number: u64) -> Result<Arc<File>> {
        const MANY: usize = 512;
        if let Some(file) = self.files.get(&number) {
            return Ok(file.clone());
        }
        let file = self.gather(number);
        let file = Arc::new(file.inspect_err(|&error| self.note_failure(error))?);
        if self.files.len() >= MANY {
            self.files.clear();
        }
        self.files.insert(number, file.clone());
        Ok(file)
    }

    /// The record of a file. If one of the first ones is half written, its copy serves to read it.
    fn first_record(&mut self, number: u64) -> Result<Record> {
        let record = Record::decode(&self.read_raw(number)?);
        if record.is_ok() || self.own || number >= MIRRORED {
            return record;
        }
        self.note_failure(Status::FILE_CORRUPT);
        let size = self.record_size;
        let segment = Segment {
            sector: self.sector_of(self.mirror) + number as u32 * (size / SECTOR) as u32,
            skip: 0,
            length: size,
        };
        let mut raw = alloc::vec![0; size];
        self.journal.read_segment(&segment, &mut raw)?;
        Record::decode(&raw)
    }

    /// Puts together all the pieces of a file.
    fn gather(&mut self, number: u64) -> Result<File> {
        let first = self.first_record(number)?;
        if first.base != 0 {
            return Err(Status::FILE_CORRUPT);
        }
        let mut file = File {
            number,
            sequence: first.sequence,
            flags: first.flags,
            attrs: Vec::new(),
            others: Vec::new(),
            list: Vec::new(),
        };
        let list = first
            .pieces
            .iter()
            .find(|(p, _)| p.attr.kind == record::LIST);
        let Some((list, _)) = list else {
            file.attrs = first.pieces.into_iter().map(|(p, _)| p.attr).collect();
            return Ok(file);
        };
        if let Value::Stored(stored) = &list.attr.value {
            file.list = stored.runs.clone();
        }
        let lines = decode_list(&self.value(&list.attr)?)?;
        let mut records = BTreeMap::from([(number, first)]);
        for line in lines {
            let other = number_of(line.record);
            if !records.contains_key(&other) {
                let record = Record::decode(&self.read_raw(other)?)?;
                let sequence = (line.record >> 48) as u16;
                if number_of(record.base) != number || record.sequence != sequence {
                    return Err(Status::FILE_CORRUPT);
                }
                file.others.push((other, sequence));
                records.insert(other, record);
            }
            let mut pieces = records[&other].pieces.iter();
            let piece = pieces.find(|(piece, id)| *id == line.id && piece.attr.kind == line.kind);
            let (piece, _) = corrupt(piece)?;
            if line.start == 0 {
                file.attrs.push(piece.attr.clone());
                continue;
            }
            // It goes on from the previous one.
            let (Some(whole), Value::Stored(more)) = (file.attrs.last_mut(), &piece.attr.value)
            else {
                return Err(Status::FILE_CORRUPT);
            };
            let is_same = whole.kind == line.kind && whole.name == line.name;
            match &mut whole.value {
                Value::Stored(stored) if is_same && total(&stored.runs) == line.start => {
                    more.runs
                        .iter()
                        .for_each(|&run| push(&mut stored.runs, run));
                }
                _ => return Err(Status::FILE_CORRUPT),
            }
        }
        Ok(file)
    }

    /// Saves a file: in its record if it fits, and otherwise in as many as it takes.
    fn save(&mut self, file: &mut File) -> Result {
        file.sort();
        // What was in the page file or in the MFT itself does not go through here halfway.
        let size = self.record_size;
        let whole = |attr: &Attr| Piece {
            attr: attr.clone(),
            start: 0,
        };
        if file.length() <= room(size) {
            let pieces = file.attrs.iter().map(whole).collect();
            self.write_record(file, file.number, file.sequence, pieces)?;
            for (number, sequence) in core::mem::take(&mut file.others) {
                self.free_record(number, sequence)?;
            }
            let list = core::mem::take(&mut file.list);
            self.free(&list)?;
        } else if file.number == MFT {
            // The others could not be read without it.
            return Err(Status::DISK_FULL);
        } else {
            self.save_spread(file)?;
        }
        if file.number == MFT {
            self.note_mft(file)?;
        }
        self.files.insert(file.number, Arc::new(file.clone()));
        Ok(())
    }

    fn save_spread(&mut self, file: &mut File) -> Result {
        /// The header of a list that is somewhere else, with where it is.
        const LIST_ELSEWHERE: usize = 128;
        /// From here on it is somewhere else.
        const LONG_LIST: usize = 384;
        let room = room(self.record_size);
        let pieces: Vec<Piece> = file.attrs.iter().flat_map(|attr| cut(attr, room)).collect();
        let lines = pieces.iter().map(|piece| line_length(&piece.attr.name));
        let list_size: usize = lines.sum();
        let list_is_near = list_size <= LONG_LIST;
        let list_room = match list_is_near {
            true => align(record::Attr::new(record::LIST, "", Vec::new()).length() + list_size),
            false => LIST_ELSEWHERE,
        };

        // In which record each one goes. In the first, what everyone looks at; and then, whatever fits.
        let mut left = alloc::vec![room - list_room];
        let mut places = alloc::vec![0; pieces.len()];
        let is_first = |piece: &Piece| matches!(piece.attr.kind, STANDARD | record::INDEX_ROOT);
        for wanted in [true, false] {
            for (piece, place) in pieces.iter().zip(&mut places) {
                if is_first(piece) != wanted {
                    continue;
                }
                let length = piece.attr.length();
                *place = match left.iter().position(|&left| left >= length) {
                    Some(record) => record,
                    None if length <= room => {
                        left.push(room);
                        left.len() - 1
                    }
                    None => return Err(Status::DISK_FULL),
                };
                left[*place] -= length;
            }
        }

        // Without a journal, those that complete it go in new ones: the first record is what changes the
        // whole file from how it was to how it is.
        let keep = if self.own { left.len() - 1 } else { 0 };
        while file.others.len() > keep {
            let (number, sequence) = file.others.pop().expect("se acaba de contar");
            self.free_record(number, sequence)?;
        }
        while file.others.len() < left.len() - 1 {
            let other = self.new_record()?;
            file.others.push(other);
        }

        let mut records = alloc::vec![Vec::new(); left.len()];
        let mut lines = Vec::new();
        for (piece, place) in pieces.into_iter().zip(places) {
            let (number, sequence) = match place {
                0 => (file.number, file.sequence),
                place => file.others[place - 1],
            };
            lines.push(Line {
                kind: piece.attr.kind,
                name: piece.attr.name.clone(),
                start: piece.start,
                record: number | (sequence as u64) << 48,
                // The first record also has the list, after the first one.
                id: (records[place].len() + (place == 0 && !records[0].is_empty()) as usize) as u16,
            });
            records[place].push(piece);
        }
        let data = encode_list(&lines);
        let old = core::mem::take(&mut file.list);
        self.free(&old)?;
        let mut list = Attr::new(record::LIST, "", Vec::new());
        if list_is_near {
            list.value = Value::Resident(data);
        } else {
            let stored = self.store(&data)?;
            file.list = stored.runs.clone();
            list.value = Value::Stored(stored);
            if list.length() > LIST_ELSEWHERE {
                return Err(Status::DISK_FULL);
            }
        }
        records[0].insert(
            1,
            Piece {
                attr: list,
                start: 0,
            },
        );
        for (i, pieces) in records.into_iter().enumerate() {
            let (number, sequence) = match i {
                0 => (file.number, file.sequence),
                i => file.others[i - 1],
            };
            self.write_record(file, number, sequence, pieces)?;
        }
        Ok(())
    }

    fn write_record(
        &mut self,
        file: &File,
        number: u64,
        sequence: u16,
        pieces: Vec<Piece>,
    ) -> Result {
        let is_first = number == file.number;
        let record = Record {
            sequence,
            flags: if is_first { file.flags } else { record::IN_USE },
            links: if is_first {
                file.names().count() as u16
            } else {
                0
            },
            base: if is_first { 0 } else { file.reference() },
            pieces: pieces.into_iter().zip(0..).collect(),
        };
        let raw = record.encode(number, self.record_size);
        self.write_raw(number, &raw)
    }

    // --- Values ---

    /// All the contents of an attribute, which has to be small.
    fn value(&mut self, attr: &Attr) -> Result<Vec<u8>> {
        const MOST: u64 = 16 << 20;
        match &attr.value {
            Value::Resident(data) => Ok(data.clone()),
            Value::Stored(stored) if stored.size <= MOST => {
                let mut data = alloc::vec![0; stored.size as usize];
                let valid = stored.valid.min(stored.size) as usize;
                self.read_runs(&stored.runs, 0, &mut data[..valid])?;
                Ok(data)
            }
            Value::Stored(_) => Err(Status::FILE_CORRUPT),
        }
    }

    /// Finds room for something of the volume and saves it there.
    fn store(&mut self, data: &[u8]) -> Result<Stored> {
        let count = data.len().div_ceil(self.unit()) as u32;
        let mut runs = Vec::new();
        self.allocate(count, &mut runs)?;
        self.change_runs(&runs, 0, data)?;
        Ok(Stored {
            allocated: count as u64 * self.unit() as u64,
            size: data.len() as u64,
            valid: data.len() as u64,
            runs,
            ..Stored::default()
        })
    }

    /// Changes the whole contents of a small attribute, which goes in the record while it fits.
    fn set_value(&mut self, file: &mut File, kind: u32, name: &str, data: &[u8]) -> Result {
        let at = match file.position(kind, name) {
            Some(at) => at,
            None => {
                file.attrs.push(Attr::new(kind, name, Vec::new()));
                file.attrs.len() - 1
            }
        };
        if let Value::Stored(stored) = &file.attrs[at].value {
            if data.len() as u64 <= stored.allocated && !data.is_empty() {
                let runs = stored.runs.clone();
                self.change_runs(&runs, 0, data)?;
                let Value::Stored(stored) = &mut file.attrs[at].value else {
                    unreachable!("se acaba de mirar");
                };
                (stored.size, stored.valid) = (data.len() as u64, data.len() as u64);
                return Ok(());
            }
            let runs = stored.runs.clone();
            self.free(&runs)?;
        }
        file.attrs[at].value = Value::Resident(Vec::new());
        let fits =
            file.others.is_empty() && file.length() + data.len() + 8 <= room(self.record_size);
        file.attrs[at].value = match fits {
            true => Value::Resident(data.to_vec()),
            false => Value::Stored(self.store(data)?),
        };
        Ok(())
    }

    // --- Entries ---

    /// The root folder has no name in any other.
    pub fn root(&self) -> Entry {
        let mut root = Entry::outside(String::new(), 0, fat::DIRECTORY, 0, [0; 2]);
        root.parent = ROOT;
        root
    }

    fn record_of(entry: &Entry) -> u64 {
        match entry.location.number() {
            0 => ROOT,
            reference => number_of(reference),
        }
    }

    /// The file of an entry, if it is still the same.
    fn file_of(&mut self, entry: &Entry) -> Result<Arc<File>> {
        let file = self.load(Self::record_of(entry))?;
        let is_same = [0, file.reference()].contains(&entry.location.number());
        match is_same && file.flags & record::IN_USE != 0 {
            true => Ok(file),
            false => Err(Status::FILE_CORRUPT),
        }
    }

    /// What `Entry` says of a file, and whether it is a link that is known how to follow.
    fn attributes(flags: u32, is_folder: bool, tag: u32) -> u8 {
        let simple = (flags & SIMPLE) as u8;
        let is_link = flags & REPARSE_POINT != 0 && [link::TAG, link::MOUNT_TAG].contains(&tag);
        simple
            | match (is_link, is_folder) {
                (true, true) => LINK | FOLDER_LINK,
                (true, false) => LINK,
                (false, true) => fat::DIRECTORY,
                (false, false) => 0,
            }
    }

    /// The entry of one of the names of a file.
    fn entry(&mut self, file: &File, name: &[u8]) -> Result<Entry> {
        let standard = file.standard()?;
        let reparse = file.find(REPARSE, "").cloned();
        let tag = match &reparse {
            Some(attr) => self
                .value(attr)?
                .first_chunk()
                .map_or(0, |&t| u32::from_le_bytes(t)),
            None => 0,
        };
        let flags = u32_at(standard, ATTRIBUTES);
        let attributes = Self::attributes(flags, file.is_directory(), tag);
        let size = match attributes & LINK != 0 {
            true => reparse.map_or(0, |attr| attr.size()),
            false => file.find(DATA, "").map_or(0, Attr::size),
        };
        let times = [CREATED, MODIFIED].map(|at| u64_at(standard, at) as i64);
        let text = index::text(name);
        let mut entry = Entry::outside(text, file.reference(), attributes, size, times);
        entry.parent = number_of(u64_at(name, 0));
        Ok(entry)
    }

    /// The summary of a file that goes with each of its names.
    fn summary(&mut self, file: &File) -> Result<[u8; NAME_LENGTH - NAME_SUMMARY]> {
        let standard = file.standard()?;
        let mut summary = [0; NAME_LENGTH - NAME_SUMMARY];
        for (i, at) in [CREATED, MODIFIED, CHANGED, ACCESSED]
            .into_iter()
            .enumerate()
        {
            put64(&mut summary, i * 8, u64_at(standard, at));
        }
        if let Some(data) = file.find(DATA, "") {
            put64(&mut summary, 32, data.allocated());
            put64(&mut summary, 40, data.size());
        }
        let mut flags = u32_at(standard, ATTRIBUTES);
        if file.is_directory() {
            flags |= FOLDER;
        }
        put32(&mut summary, 48, flags);
        if let Some(attr) = file.find(REPARSE, "").cloned() {
            let tag = self.value(&attr)?;
            summary[52..].copy_from_slice(corrupt(tag.get(..4))?);
        } else if let Some(attr) = file.find(record::EXTENDED_SUMMARY, "").cloned() {
            let size = self.value(&attr)?;
            summary[52..54].copy_from_slice(corrupt(size.get(..2))?);
        }
        Ok(summary)
    }

    /// Puts right what the folders say of the files that have changed.
    fn refresh_names(&mut self) -> Result {
        while let Some(&number) = self.stale.first() {
            let file = self.load(number)?;
            if file.flags & record::IN_USE != 0 && number != ROOT {
                let summary = self.summary(&file)?;
                for name in file.names() {
                    let folder = number_of(u64_at(name, 0));
                    self.update_name(folder, name, &summary)?;
                }
            }
            self.stale.remove(&number);
        }
        Ok(())
    }

    /// Its serial number and its name.
    pub fn identity(&mut self) -> Result<(u32, String)> {
        let file = self.load(VOLUME)?;
        let label = file.find(record::VOLUME_NAME, "");
        let label = label.map(|attr| self.value(attr)).transpose()?;
        let label = label.unwrap_or_default();
        let label = label.as_chunks::<2>().0.iter();
        let label: Vec<u16> = label.map(|&pair| u16::from_le_bytes(pair)).collect();
        Ok((self.serial, String::from_utf16_lossy(&label)))
    }

    pub fn set_label(&mut self, label: &str) -> Result {
        const LONGEST: usize = 32;
        let units = record::units(label);
        if units.len() > LONGEST {
            return Err(Status::INVALID_VOLUME_LABEL);
        }
        let data: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        self.whole(|volume| {
            let mut file = File::clone(&*volume.load(VOLUME)?);
            volume.set_value(&mut file, record::VOLUME_NAME, "", &data)?;
            volume.save(&mut file)
        })
    }

    /// The extended attributes of a file: names with a value each.
    pub fn extended(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        let file = self.file_of(entry)?;
        let data = file.find(record::EXTENDED, "");
        let data = data.map(|attr| self.value(attr)).transpose()?;
        Ok(data.unwrap_or_default())
    }

    pub fn set_extended(&mut self, entry: &Entry, data: &[u8], summary: &[u8]) -> Result {
        let file = self.file_of(entry)?;
        if data.is_empty() && file.find(record::EXTENDED, "").is_none() {
            return Ok(());
        }
        self.whole(|volume| {
            let mut file = File::clone(&*volume.file_of(entry)?);
            for (kind, data) in [
                (record::EXTENDED_SUMMARY, summary),
                (record::EXTENDED, data),
            ] {
                // Without contents it frees what it took, also when it goes away.
                let value = if data.is_empty() { &[][..] } else { data };
                volume.set_value(&mut file, kind, "", value)?;
            }
            if data.is_empty() {
                let is_of_these =
                    |kind: u32| [record::EXTENDED_SUMMARY, record::EXTENDED].contains(&kind);
                file.attrs.retain(|attr| !is_of_these(attr.kind));
            }
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            Ok(())
        })
    }

    // --- Contents ---

    /// Fails if the contents are saved in a way that is not understood.
    fn plain<'a>(entry: &Entry, file: &'a File) -> Result<&'a Attr> {
        let is_unknown = !entry.is_link() && file.find(REPARSE, "").is_some();
        let kind = if entry.is_link() { REPARSE } else { DATA };
        let attr = file.find(kind, "").ok_or(Status::INVALID_PARAMETER)?;
        match is_unknown || attr.flags & (COMPRESSED | ENCRYPTED) != 0 {
            true => Err(Status::NOT_SUPPORTED),
            false => Ok(attr),
        }
    }

    pub fn read(&mut self, entry: &Entry, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let file = self.file_of(entry)?;
        let attr = Self::plain(entry, &file)?;
        let available = attr.size().saturating_sub(offset);
        let count = available.min(buffer.len() as u64) as usize;
        let buffer = &mut buffer[..count];
        if count == 0 {
            return Ok(0);
        }
        match &attr.value {
            Value::Resident(data) => buffer.copy_from_slice(&data[offset as usize..][..count]),
            Value::Stored(stored) => {
                let valid = stored.valid.saturating_sub(offset).min(count as u64) as usize;
                self.read_runs(&stored.runs, offset, &mut buffer[..valid])?;
                buffer[valid..].fill(0);
            }
        }
        Ok(count)
    }

    pub fn plan(&mut self, entry: &Entry, offset: u64, length: usize) -> Result<Option<Flight>> {
        let file = self.file_of(entry)?;
        let Value::Stored(stored) = &Self::plain(entry, &file)?.value else {
            return Ok(None);
        };
        let count = stored.size.saturating_sub(offset).min(length as u64);
        if count == 0 || offset + count > stored.valid {
            return Ok(None);
        }
        let pieces = self.pieces(&stored.runs, offset, count as usize)?;
        let segments: Option<Vec<Segment>> = pieces.into_iter().map(|(place, _)| place).collect();
        let Some(segments) = segments else {
            return Ok(None);
        };
        let flights = self.journal.flights(&segments).cloned();
        Ok(flights.map(|flights| Flight::new(&flights, segments)))
    }

    /// Copies to `file` what an entry says, with the current time as that of the last change.
    fn set_standard(file: &mut File, entry: &Entry) -> Result {
        let standard = file.standard_mut()?;
        put64(standard, CREATED, entry.created as u64);
        put64(standard, MODIFIED, entry.modified as u64);
        put64(standard, CHANGED, time::now() as u64);
        put64(standard, ACCESSED, entry.modified as u64);
        let flags = u32_at(standard, ATTRIBUTES) & !SIMPLE;
        put32(
            standard,
            ATTRIBUTES,
            flags | entry.attributes as u32 & SIMPLE,
        );
        Ok(())
    }

    pub fn write(&mut self, entry: &mut Entry, offset: u64, data: &[u8]) -> Result {
        let end = offset.checked_add(data.len() as u64);
        let end = end.filter(|&end| end <= i64::MAX as u64);
        let end = end.ok_or(Status::DISK_FULL)?;
        if data.is_empty() {
            return Ok(());
        }
        let changed = self.whole(|volume| {
            let mut entry = entry.clone();
            let mut file = File::clone(&*volume.file_of(&entry)?);
            Self::plain(&entry, &file)?;
            let size = file.find(DATA, "").map_or(0, Attr::size).max(end);
            volume.grow(&mut file, size)?;
            entry.modified = time::now();
            Self::set_standard(&mut file, &entry)?;
            let attr = corrupt(file.find_mut(DATA, ""))?;
            match &mut attr.value {
                Value::Resident(content) => {
                    content[offset as usize..end as usize].copy_from_slice(data);
                }
                Value::Stored(stored) => {
                    if stored.valid < offset {
                        volume.fill(&stored.runs, stored.valid, offset, 0)?;
                    }
                    volume.write_runs(&stored.runs, offset, data)?;
                    stored.valid = stored.valid.max(end);
                }
            }
            entry.size = size;
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            Ok(entry)
        })?;
        *entry = changed;
        Ok(())
    }

    /// Changes the size. Whatever grows is zeros, without having to write them.
    pub fn set_size(&mut self, entry: &mut Entry, size: u64) -> Result {
        if size > i64::MAX as u64 {
            return Err(Status::DISK_FULL);
        }
        let old = self.file_of(entry)?;
        let old = Self::plain(entry, &old)?.size();
        let result = self.whole(|volume| {
            let mut entry = entry.clone();
            let mut file = File::clone(&*volume.file_of(&entry)?);
            volume.grow(&mut file, size)?;
            volume.shrink(&mut file, size)?;
            entry.size = size;
            entry.modified = time::now();
            Self::set_standard(&mut file, &entry)?;
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            Ok(entry)
        });
        if result.is_err() && size > old {
            // What had already grown goes back.
            let file = self.file_of(entry)?;
            if file.find(DATA, "").is_some_and(|data| data.size() > old) {
                return self.set_size(entry, old).and(result.map(drop));
            }
        }
        *entry = result?;
        Ok(())
    }

    /// Makes room for that size, if it is larger.
    fn grow(&mut self, file: &mut File, size: u64) -> Result {
        let unit = self.unit() as u64;
        let others = file.length();
        let attr = corrupt(file.find_mut(DATA, ""))?;
        if size <= attr.size() {
            return Ok(());
        }
        if attr.flags & SPARSE != 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        if let Value::Resident(data) = &mut attr.value {
            let more = align(size as usize) - align(data.len());
            if size < self.record_size as u64 && others + more <= room(self.record_size) {
                data.resize(size as usize, 0);
                return Ok(());
            }
            let data = core::mem::take(data);
            let mut stored = Stored::default();
            if !data.is_empty() {
                self.allocate(data.len().div_ceil(unit as usize) as u32, &mut stored.runs)?;
                self.write_runs(&stored.runs, 0, &data)?;
                stored.allocated = total(&stored.runs) * unit;
                (stored.size, stored.valid) = (data.len() as u64, data.len() as u64);
            }
            attr.value = Value::Stored(stored);
        }
        let wanted = size.div_ceil(unit);
        // Whether it fits is seen first: allocating costs much more than counting.
        let have = match &attr.value {
            Value::Stored(stored) => stored.allocated / unit,
            Value::Resident(_) => unreachable!("se acaba de cambiar"),
        };
        if wanted.saturating_sub(have) > self.free_clusters()? as u64 {
            return Err(Status::DISK_FULL);
        }
        loop {
            let attr = corrupt(file.find_mut(DATA, ""))?;
            let Value::Stored(stored) = &mut attr.value else {
                return Err(Status::FILE_CORRUPT);
            };
            let missing = wanted - stored.allocated / unit;
            if missing > 0 {
                self.allocate(missing.min(STEP) as u32, &mut stored.runs)?;
                stored.allocated = total(&stored.runs) * unit;
            }
            stored.size = size.min(stored.allocated);
            if missing <= STEP {
                return Ok(());
            }
            self.save(file)?;
            self.stale.insert(file.number);
            self.checkpoint()?;
        }
    }

    fn shrink(&mut self, file: &mut File, size: u64) -> Result {
        let unit = self.unit() as u64;
        loop {
            let attr = corrupt(file.find_mut(DATA, ""))?;
            if size >= attr.size() {
                return Ok(());
            }
            if attr.flags & SPARSE != 0 {
                return Err(Status::NOT_SUPPORTED);
            }
            let stored = match &mut attr.value {
                Value::Resident(data) => {
                    data.truncate(size as usize);
                    return Ok(());
                }
                Value::Stored(stored) => stored,
            };
            let have = stored.allocated / unit;
            let wanted = size.div_ceil(unit).max(have.saturating_sub(STEP));
            let freed = space::cut(&mut stored.runs, wanted);
            stored.allocated = wanted * unit;
            stored.size = size.max(stored.size.min(stored.allocated));
            let is_last = wanted == size.div_ceil(unit);
            if is_last {
                stored.size = size;
            }
            stored.valid = stored.valid.min(stored.size);
            if size == 0 && is_last {
                attr.value = Value::Resident(Vec::new());
            }
            self.free(&freed)?;
            if is_last {
                return Ok(());
            }
            self.save(file)?;
            self.stale.insert(file.number);
            self.checkpoint()?;
        }
    }

    pub fn clusters(&mut self, entry: &Entry) -> Result<Vec<u32>> {
        let file = self.file_of(entry)?;
        let Value::Stored(stored) = &Self::plain(entry, &file)?.value else {
            return Ok(Vec::new());
        };
        let mut clusters = Vec::with_capacity(total(&stored.runs) as usize);
        for run in &stored.runs {
            let place = run.place.ok_or(Status::NOT_SUPPORTED)?;
            clusters.extend(place..place + run.count);
        }
        Ok(clusters)
    }

    /// The runs of a piece of a list of clusters, and where the piece starts in them.
    fn runs_of(&self, clusters: &[u32], offset: u64, length: usize) -> Result<(Vec<Run>, u64)> {
        let unit = self.unit() as u64;
        let first = (offset / unit) as usize;
        let last = (offset + length as u64).div_ceil(unit) as usize;
        let mut runs = Vec::new();
        for &cluster in corrupt(clusters.get(first..last))? {
            let place = Some(cluster);
            push(&mut runs, Run { place, count: 1 });
        }
        Ok((runs, offset % unit))
    }

    pub fn read_at(&mut self, clusters: &[u32], offset: u64, buffer: &mut [u8]) -> Result {
        let (runs, at) = self.runs_of(clusters, offset, buffer.len())?;
        self.read_runs(&runs, at, buffer)
    }

    pub fn write_at(&mut self, clusters: &[u32], offset: u64, data: &[u8]) -> Result {
        let (runs, at) = self.runs_of(clusters, offset, data.len())?;
        self.write_runs(&runs, at, data)
    }

    // --- Folders ---

    pub fn list(&mut self, directory: &Entry) -> Result<Vec<Entry>> {
        self.refresh_names()?;
        let folder = self.file_of(directory)?;
        let mut entries = match Self::is_root(directory) {
            true => Vec::new(),
            false => directory.dots(),
        };
        for item in self.items(&folder, index::NAMES)? {
            let (reference, name) = (item.reference(), item.key.as_slice());
            // Those of the volume itself are not seen, and those for MS-DOS are other names.
            if number_of(reference) < FIRST_USER || name[NAME_SPACE] == DOS {
                continue;
            }
            let flags = u32_at(name, NAME_SUMMARY + 48);
            let tag = u32_at(name, NAME_SUMMARY + 52);
            let attributes = Self::attributes(flags, flags & FOLDER != 0, tag);
            // The folder does not say how much it takes to say where a link leads.
            let size = match attributes & LINK != 0 {
                true => {
                    let file = self.load(number_of(reference))?;
                    file.find(REPARSE, "").map_or(0, Attr::size)
                }
                false => u64_at(name, NAME_SUMMARY + 40),
            };
            let times = [CREATED, MODIFIED].map(|at| u64_at(name, NAME_SUMMARY + at) as i64);
            let mut entry = Entry::outside(index::text(name), reference, attributes, size, times);
            entry.parent = folder.number;
            entries.push(entry);
        }
        Ok(entries)
    }

    fn is_root(entry: &Entry) -> bool {
        fat::Volume::is_root(entry)
    }

    pub fn find(&mut self, directory: &Entry, name: &str) -> Result<Option<Entry>> {
        let folder = self.file_of(directory)?;
        let Some(item) = self.search(&folder, index::NAMES, &index::name_key(name))? else {
            return Ok(None);
        };
        let number = number_of(item.reference());
        if number < FIRST_USER {
            return Err(Status::ACCESS_DENIED);
        }
        let file = self.load(number)?;
        if file.reference() != item.reference() {
            return Err(Status::FILE_CORRUPT);
        }
        self.entry(&file, &item.key).map(Some)
    }

    /// Whether an entry is one of those of a folder.
    pub fn is_in(entry: &Entry, folder: &Entry) -> bool {
        entry.parent == Self::record_of(folder)
    }

    /// When a folder was created and when it changed, as the disk says.
    pub fn times(&mut self, folder: &Entry) -> Result<[i64; 2]> {
        let file = self.file_of(folder)?;
        let standard = file.standard()?;
        Ok([CREATED, MODIFIED].map(|at| u64_at(standard, at) as i64))
    }

    /// A name of a file, for the folder and for the file itself.
    fn name_value(&mut self, folder: &File, file: &File, name: &str) -> Result<Vec<u8>> {
        if !is_valid_name(name) {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        let mut value = index::name_key(name);
        put64(&mut value, 0, folder.reference());
        value[NAME_SUMMARY..NAME_LENGTH].copy_from_slice(&self.summary(file)?);
        Ok(value)
    }

    /// Adds a name to a file. It is still to be saved.
    fn add_name(&mut self, folder: u64, file: &mut File, name: &str) -> Result<Vec<u8>> {
        let mut folder = File::clone(&*self.load(folder)?);
        if folder.flags & record::IN_USE == 0 || !folder.is_directory() {
            return Err(Status::NOT_A_DIRECTORY);
        }
        let value = self.name_value(&folder, file, name)?;
        let item = index::Item::named(file.reference(), value.clone());
        self.insert(&mut folder, index::NAMES, item)?;
        self.touch(&mut folder)?;
        file.attrs.push(Attr::new(FILE_NAME, "", value.clone()));
        Ok(value)
    }

    /// Takes away a name of a file, and the one for MS-DOS if it goes with it.
    fn drop_name(&mut self, file: &mut File, folder: u64, name: &str) -> Result {
        let key = index::name_key(name);
        let mut folder = File::clone(&*self.load(folder)?);
        let is_there = |value: &[u8]| number_of(u64_at(value, 0)) == folder.number;
        let mut names = file.names().filter(|value| is_there(value));
        let own = corrupt(names.find(|value| value[NAME..] == key[NAME..]))?;
        let mut gone = alloc::vec![own.to_vec()];
        if own[NAME_SPACE] == 1 {
            let dos = file.names().find(|v| is_there(v) && v[NAME_SPACE] == DOS);
            gone.extend(dos.map(<[u8]>::to_vec));
        }
        drop(names);
        for value in gone {
            self.delete(&mut folder, index::NAMES, &value)?;
            let is_it = |attr: &Attr| {
                attr.kind == FILE_NAME && attr.resident().is_ok_and(|data| data == value)
            };
            file.attrs.retain(|attr| !is_it(attr));
        }
        self.touch(&mut folder)
    }

    /// Saves a folder in which something has changed.
    fn touch(&mut self, folder: &mut File) -> Result {
        let now = time::now() as u64;
        let standard = folder.standard_mut()?;
        for at in [MODIFIED, CHANGED, ACCESSED] {
            put64(standard, at, now);
        }
        self.save(folder)?;
        self.stale.insert(folder.number);
        Ok(())
    }

    /// `descriptor` is its security. Without one, it has the one that the volume started with.
    pub fn create(
        &mut self,
        parent: &Entry,
        name: &str,
        attributes: u8,
        descriptor: Option<&[u8]>,
    ) -> Result<Entry> {
        let descriptor = descriptor.filter(|_| self.has_catalog());
        self.whole(|volume| {
            let folder = volume.file_of(parent)?;
            let is_directory = attributes & fat::DIRECTORY != 0;
            let now = time::now() as u64;
            let mut standard = alloc::vec![0; STANDARD_SIZE];
            for at in [CREATED, MODIFIED, CHANGED, ACCESSED] {
                put64(&mut standard, at, now);
            }
            put32(&mut standard, ATTRIBUTES, attributes as u32 & SIMPLE);
            let security = match descriptor {
                Some(descriptor) => volume.security_id(descriptor)?,
                None if volume.own => format::inherited(is_directory),
                // The volumes of others have their own numbers.
                None => match folder.standard()? {
                    standard if standard.len() >= STANDARD_SIZE => u32_at(standard, SECURITY_ID),
                    _ => 0,
                },
            };
            put32(&mut standard, SECURITY_ID, security);
            let (number, sequence) = volume.new_record()?;
            let mut flags = record::IN_USE;
            let content = match is_directory {
                true => {
                    flags |= record::DIRECTORY;
                    index::empty_for(index::NAMES, volume.unit())
                }
                false => Attr::new(DATA, "", Vec::new()),
            };
            let mut file = File {
                number,
                sequence,
                flags,
                attrs: alloc::vec![Attr::new(STANDARD, "", standard), content],
                others: Vec::new(),
                list: Vec::new(),
            };
            let name = volume.add_name(folder.number, &mut file, name)?;
            volume.save(&mut file)?;
            volume.entry(&file, &name)
        })
    }

    pub fn rename(
        &mut self,
        entry: &Entry,
        parent: &Entry,
        name: &str,
        replaced: Option<&Entry>,
    ) -> Result<Entry> {
        self.whole(|volume| {
            let folder = volume.file_of(parent)?.number;
            let mut file = File::clone(&*volume.file_of(entry)?);
            if let Some(replaced) = replaced {
                volume.remove_name(replaced)?;
                if Self::record_of(replaced) == file.number {
                    file = File::clone(&*volume.file_of(entry)?);
                }
            }
            volume.drop_name(&mut file, entry.parent, &entry.name)?;
            let name = volume.add_name(folder, &mut file, name)?;
            put64(file.standard_mut()?, CHANGED, time::now() as u64);
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            volume.entry(&file, &name)
        })
    }

    pub fn link(&mut self, entry: &Entry, parent: &Entry, name: &str) -> Result<Entry> {
        self.whole(|volume| {
            let folder = volume.file_of(parent)?.number;
            let mut file = File::clone(&*volume.file_of(entry)?);
            if file.is_directory() {
                return Err(Status::FILE_IS_A_DIRECTORY);
            }
            if file.names().count() >= MAX_LINKS {
                return Err(Status::TOO_MANY_LINKS);
            }
            let name = volume.add_name(folder, &mut file, name)?;
            put64(file.standard_mut()?, CHANGED, time::now() as u64);
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            volume.entry(&file, &name)
        })
    }

    pub fn links(&mut self, entry: &Entry) -> Result<u32> {
        let file = self.file_of(entry)?;
        let names = file.names().filter(|name| name[NAME_SPACE] != DOS);
        Ok(names.count().max(1) as u32)
    }

    /// The paths of a file that has several names, without the drive. Empty if it only has one.
    pub fn paths(&mut self, entry: &Entry) -> Result<Vec<String>> {
        let file = self.file_of(entry)?;
        let names = file.names().filter(|name| name[NAME_SPACE] != DOS);
        let names: Vec<Vec<u8>> = names.map(<[u8]>::to_vec).collect();
        if names.len() < 2 {
            return Ok(Vec::new());
        }
        names.iter().map(|name| self.path_of(name)).collect()
    }

    /// The path of a name, going up from its folder.
    fn path_of(&mut self, name: &[u8]) -> Result<String> {
        /// More than fit in the longest path.
        const MAX_DEPTH: usize = 1 << 14;
        let mut parts = alloc::vec![index::text(name)];
        let mut folder = number_of(u64_at(name, 0));
        while folder != ROOT {
            if parts.len() > MAX_DEPTH {
                return Err(Status::FILE_CORRUPT);
            }
            let file = self.load(folder)?;
            let own = corrupt(file.names().find(|name| name[NAME_SPACE] != DOS))?;
            parts.push(index::text(own));
            folder = number_of(u64_at(own, 0));
        }
        let mut path = String::new();
        for part in parts.iter().rev() {
            path.push('\\');
            path += part;
        }
        Ok(path)
    }

    pub fn make_room(&mut self) -> Result {
        if self.journal.is_filling() {
            self.flush()?;
        }
        Ok(())
    }

    pub fn update(&mut self, entry: &Entry) -> Result {
        if Self::is_root(entry) {
            return Ok(());
        }
        self.whole(|volume| {
            let mut file = File::clone(&*volume.file_of(entry)?);
            Self::set_standard(&mut file, entry)?;
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            Ok(())
        })
    }

    pub fn set_link(&mut self, entry: &mut Entry, data: &[u8]) -> Result {
        *entry = self.whole(|volume| {
            let mut file = File::clone(&*volume.file_of(entry)?);
            if file.find(REPARSE, "").is_some() {
                return Err(Status::NOT_SUPPORTED);
            }
            volume.set_value(&mut file, REPARSE, "", data)?;
            let standard = file.standard_mut()?;
            let flags = u32_at(standard, ATTRIBUTES);
            put32(standard, ATTRIBUTES, flags | REPARSE_POINT);
            volume.save(&mut file)?;
            volume.stale.insert(file.number);
            let tag = corrupt(data.first_chunk())?;
            volume.note_link(&file, u32::from_le_bytes(*tag), true)?;
            let mut value = index::name_key(&entry.name);
            put64(&mut value, 0, entry.parent);
            volume.entry(&file, &value)
        })?;
        Ok(())
    }

    /// The volume has a list of all its links, by kind.
    fn note_link(&mut self, file: &File, tag: u32, is_there: bool) -> Result {
        let extend = self.load(EXTEND)?;
        let list = self.search(&extend, index::NAMES, &index::name_key("$Reparse"))?;
        let Some(list) = list else {
            return Ok(());
        };
        let mut list = File::clone(&*self.load(number_of(list.reference()))?);
        let mut key = alloc::vec![0; 12];
        put32(&mut key, 0, tag);
        put64(&mut key, 4, file.reference());
        match is_there {
            true => self.insert(&mut list, index::LINKS, index::Item::view(key, Vec::new()))?,
            false => self.delete(&mut list, index::LINKS, &key)?,
        }
        self.save(&mut list)
    }

    pub fn remove(&mut self, entry: &Entry) -> Result {
        // A very large one gets shorter first: its changes would not fit in the journal at once.
        let file = self.file_of(entry)?;
        let is_large = |attr: &Attr| attr.size() / self.unit() as u64 > STEP;
        if file.names().count() == 1 && file.find(DATA, "").is_some_and(is_large) {
            self.set_size(&mut entry.clone(), 0)?;
        }
        self.whole(|volume| volume.remove_name(entry))
    }

    /// Takes away a name, and with the last one the file.
    fn remove_name(&mut self, entry: &Entry) -> Result {
        let mut file = File::clone(&*self.file_of(entry)?);
        self.drop_name(&mut file, entry.parent, &entry.name)?;
        if file.names().next().is_some() {
            put64(file.standard_mut()?, CHANGED, time::now() as u64);
            self.stale.insert(file.number);
            return self.save(&mut file);
        }
        if let Some(attr) = file.find(REPARSE, "").cloned() {
            let tag = self.value(&attr)?;
            let tag = corrupt(tag.first_chunk())?;
            self.note_link(&file, u32::from_le_bytes(*tag), false)?;
        }
        if let Some(attr) = file.find(record::OBJECT, "").cloned() {
            let id = self.value(&attr)?;
            self.forget_object(&id)?;
        }
        for attr in &file.attrs {
            if let Value::Stored(stored) = &attr.value {
                self.free(&stored.runs)?;
            }
        }
        self.free(&file.list)?;
        for &(number, sequence) in &file.others {
            self.free_record(number, sequence)?;
        }
        self.free_record(file.number, file.sequence)
    }
}
