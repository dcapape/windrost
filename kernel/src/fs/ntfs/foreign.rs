//! The volumes of other systems, such as the USB sticks that Windows formats. They have no gap where to
//! put our journal, so what is changed is saved in steps, each one whole on the disk before the next:
//!
//! 1. the volume says that it is in use, and the log of Windows is left blank;
//! 2. what is taken: the bitmap, still with what is going to be freed, and then what is written in
//!    places that nobody names yet;
//! 3. the folders and the records that there already were, and then the copy of the first ones;
//! 4. what is freed: the records and then the bitmaps.
//!
//! This is weaker than a journal. A cut in between never gives the clusters of a file to another one,
//! but may leave a folder half changed, or the record of a file that was being changed half written.
//! That is why the mark goes first: on finding it, Windows checks the volume, and we only read it until
//! then. After a while without changes the mark goes away.
//!
//! Nothing is written if Windows has not finished with it, or if something in it is not right.

use super::record::{self, BITMAP, DATA, Value, u16_at, u64_at};
use super::{
    Bounds, LOG, MFT, MIRROR, Result, Run, SECTOR, VOLUME, Volume, corrupt, index, number_of,
};
use crate::fs::volume::OnlyRead;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;

/// What only the volumes without a journal need.
#[derive(Clone, Default)]
pub struct Foreign {
    pub only_read: Option<OnlyRead>,
    /// The log of Windows has something that has to be erased before the first change.
    has_log: bool,
    /// Records that have begun to be used, and those no longer used, since the last time it was saved.
    pub born: BTreeSet<u64>,
    pub gone: BTreeSet<u64>,
    /// Clusters taken since then: beginning and end of each run.
    pub taken: BTreeMap<u32, u32>,
    /// Times that there has been nothing to save.
    pub idle: u32,
}

/// What `$LogFile` says of its volume.
#[derive(PartialEq)]
pub enum Log {
    Blank,
    /// Windows finished with it.
    Closed,
    /// It has changes that Windows would do again.
    Pending,
}

/// The two first pages of the log. Each one has its state, and the latest counts.
pub fn state_of(pages: &mut [u8], size: usize) -> Log {
    if pages.iter().all(|&byte| byte == 0xFF) {
        return Log::Blank;
    }
    let mut latest = None;
    for page in pages.chunks_mut(size) {
        if record::unprotect(page, b"RSTR").is_err() {
            continue;
        }
        let area = u16_at(page, 24) as usize;
        if let Some(area) = page.get(area..area + 16) {
            let is_closed = u16_at(area, 12) == 0xFFFF || u16_at(area, 14) & 2 != 0;
            latest = latest.max(Some((u64_at(area, 0), is_closed)));
        }
    }
    match latest {
        Some((_, true)) => Log::Closed,
        _ => Log::Pending,
    }
}

/// Where the sectors of a file are, and which one of the file is the first of each piece.
type Places = Vec<(Range<u32>, u64)>;

fn place_in(places: &Places, sector: u32) -> Option<u64> {
    let (range, first) = places.iter().find(|(range, _)| range.contains(&sector))?;
    Some(first + (sector - range.start) as u64)
}

impl Volume {
    /// Finds out whether it can be changed, and if so, lets it reach the disk.
    pub(super) fn allow_changes(&mut self, bounds: Bounds) -> Result {
        self.foreign.only_read = match self.reason() {
            Ok(reason) => reason,
            Err(Status::FILE_CORRUPT) => Some(OnlyRead::Damaged),
            Err(error) => return Err(error),
        };
        if self.foreign.only_read.is_none() {
            self.journal.limit(bounds);
        }
        Ok(())
    }

    /// Why it cannot be changed.
    fn reason(&mut self) -> Result<Option<OnlyRead>> {
        const PAGE: usize = 4096;
        const DIRTY: u16 = 1;
        /// Something that Windows or its checks have left half done.
        const UNFINISHED: u16 = 0xC036;
        let volume = self.load(VOLUME)?;
        let information = corrupt(volume.find(record::VOLUME_INFORMATION, ""))?.resident()?;
        let information = corrupt(information.get(..12))?;
        if information[8..10] != [3, 1] || self.record_size != super::RECORD {
            return Ok(Some(OnlyRead::Unknown));
        }
        // Hibernating leaves the other marks too, and it is what the person has to know.
        if self.is_hibernated()? {
            return Ok(Some(OnlyRead::Hibernated));
        }
        if u16_at(information, 10) & (DIRTY | UNFINISHED) != 0 {
            return Ok(Some(OnlyRead::InUse));
        }
        let log = self.load(LOG)?;
        let Value::Stored(log) = &corrupt(log.find(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        let mut pages = alloc::vec![0; PAGE * 2];
        self.read_runs(&log.runs, 0, &mut pages)?;
        match state_of(&mut pages, PAGE) {
            Log::Blank => {}
            Log::Closed => self.foreign.has_log = true,
            Log::Pending => return Ok(Some(OnlyRead::Log)),
        }
        // What describes the volume has to figure as used, or it would be given to a file.
        for number in [MFT, MIRROR, LOG, super::BITMAP_FILE, super::BOOT] {
            let file = self.load(number)?;
            for attr in &file.attrs {
                let Value::Stored(stored) = &attr.value else {
                    continue;
                };
                for run in &stored.runs {
                    if let Some(place) = run.place
                        && !self.are_used(place, run.count)?
                    {
                        return Ok(Some(OnlyRead::Damaged));
                    }
                }
            }
        }
        // The first records have a copy, and both have to be the same.
        let mirror = self.load(MIRROR)?;
        let Value::Stored(mirror) = &corrupt(mirror.find(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        self.mirrored = mirror.size / self.record_size as u64;
        let is_there = mirror.runs.first().is_some_and(|run| {
            run.place == Some(self.mirror) && run.count as u64 * self.unit() as u64 >= mirror.size
        });
        if self.mirrored < super::MIRRORED || !is_there {
            return Ok(Some(OnlyRead::Damaged));
        }
        for number in MFT..super::MIRRORED {
            let mut copy = alloc::vec![0; self.record_size];
            self.read_runs(&mirror.runs, number * self.record_size as u64, &mut copy)?;
            if copy != self.read_raw(number)? {
                return Ok(Some(OnlyRead::Damaged));
            }
        }
        Ok(None)
    }

    /// Whether Windows is asleep in it: it has its own idea of what the disk has.
    fn is_hibernated(&mut self) -> Result<bool> {
        let root = self.load(super::ROOT)?;
        let name = index::name_key("hiberfil.sys");
        let Some(item) = self.search(&root, index::NAMES, &name)? else {
            return Ok(false);
        };
        let file = self.load(number_of(item.reference()))?;
        let Some(data) = file.find(DATA, "") else {
            return Ok(false);
        };
        let mut start = [0; 4];
        match &data.value {
            Value::Stored(stored) if stored.valid >= start.len() as u64 => {
                self.read_runs(&stored.runs, 0, &mut start)?;
            }
            _ => return Ok(false),
        }
        // Once awake, it says so or it is erased.
        Ok(start != [0; 4] && !start.eq_ignore_ascii_case(b"wake"))
    }

    fn places_of(&self, runs: &[Run]) -> Places {
        let mut at = 0;
        let mut places = Vec::new();
        for run in runs {
            let sectors = run.count as u64 * self.unit_sectors as u64;
            if let Some(place) = run.place {
                let first = self.sector_of(place);
                places.push((first..first + sectors as u32, at));
            }
            at += sectors;
        }
        places
    }

    /// Saves what has changed, in the order that the beginning of this file says.
    pub(super) fn commit_in_order(&mut self) -> Result {
        const TAKEN: usize = 2;
        const NEW: usize = 3;
        const CHANGED: usize = 4;
        const COPY: usize = 5;
        const GONE: usize = 6;
        const FREED: usize = 7;
        const STEPS: usize = 8;
        const BITS: u64 = SECTOR as u64 * 8;
        if self.journal.is_empty() {
            return self.journal.sync();
        }
        let per_record = (self.record_size / SECTOR) as u64;
        let records = self.places_of(&self.mft.clone());
        let bitmap = self.places_of(&self.bitmap.clone());
        let table = self.load(MFT)?;
        let used = match &corrupt(table.find(BITMAP, ""))?.value {
            Value::Stored(stored) => self.places_of(&stored.runs),
            Value::Resident(_) => Vec::new(),
        };
        let mirror = self.sector_of(self.mirror);
        let mirror = mirror..mirror + (self.mirrored * per_record) as u32;
        let mark = VOLUME * per_record..(VOLUME + 1) * per_record;
        // One of the two copies is always whole: on starting the mark goes first in the one that is
        // read, and on finishing it goes away last from it.
        let order = if self.marked { [0, 1] } else { [1, 0] };
        let mark_step = |sector: u32| {
            let is_mark = |at: u64| mark.contains(&at);
            if place_in(&records, sector).is_some_and(is_mark) {
                return Some(order[0]);
            }
            let is_copy = mirror.contains(&sector) && is_mark((sector - mirror.start) as u64);
            is_copy.then_some(order[1])
        };
        if self.foreign.has_log {
            for step in 0..2 {
                let is_it = |sector: u32| mark_step(sector) == Some(step);
                self.journal
                    .write_some(|sector, data| is_it(sector).then_some(*data))?;
                self.journal.sync()?;
            }
            self.empty_log()?;
            self.foreign.has_log = false;
        }
        let (released, foreign) = (&self.released, &self.foreign);
        let (start, unit) = (self.start, self.unit_sectors);
        let is_taken = |sector: u32| {
            let cluster = (sector - start) / unit;
            let before = foreign.taken.range(..=cluster).next_back();
            before.is_some_and(|(_, &end)| cluster < end)
        };
        self.journal.commit_in_steps(STEPS, |step, sector, data| {
            if let Some(wanted) = mark_step(sector) {
                return (step == wanted).then_some(*data);
            }
            let (wanted, before) = if let Some(at) = place_in(&bitmap, sector) {
                let freed = released
                    .iter()
                    .map(|(&first, &end)| first as u64..end as u64);
                (TAKEN, with_bits(data, at * BITS, freed))
            } else if let Some(at) = place_in(&used, sector) {
                let freed = foreign.gone.iter().map(|&number| number..number + 1);
                (NEW, with_bits(data, at * BITS, freed))
            } else {
                let number = place_in(&records, sector).map(|at| at / per_record);
                let is_in = |some: &BTreeSet<u64>| number.is_some_and(|n| some.contains(&n));
                let wanted = match () {
                    () if is_in(&foreign.gone) => GONE,
                    () if is_in(&foreign.born) || is_taken(sector) => NEW,
                    () if mirror.contains(&sector) => COPY,
                    () => CHANGED,
                };
                return (step == wanted).then_some(*data);
            };
            if step == wanted {
                return Some(before);
            }
            (step == FREED && before != *data).then_some(*data)
        })?;
        self.foreign.born.clear();
        self.foreign.gone.clear();
        self.foreign.taken.clear();
        Ok(())
    }

    /// Nothing else is changed in a volume in which something is not right.
    pub(super) fn note_failure(&mut self, error: Status) {
        let reason = match error {
            Status::FILE_CORRUPT => OnlyRead::Damaged,
            Status::IO_DEVICE_ERROR | Status::NO_SUCH_DEVICE => OnlyRead::Failed,
            _ => return,
        };
        if !self.own {
            self.foreign.only_read.get_or_insert(reason);
        }
    }
}

/// A sector of a bitmap with some more bits. `first` is the one that it starts with.
fn with_bits(
    data: &[u8; SECTOR],
    first: u64,
    ranges: impl Iterator<Item = Range<u64>>,
) -> [u8; SECTOR] {
    let mut data = *data;
    let end = first + SECTOR as u64 * 8;
    for range in ranges {
        for bit in range.start.max(first)..range.end.min(end) {
            let bit = (bit - first) as usize;
            data[bit / 8] |= 1 << (bit % 8);
        }
    }
    data
}

impl Volume {
    /// Takes the object of a file away from the list that the volume has of them.
    pub(super) fn forget_object(&mut self, id: &[u8]) -> Result {
        let extend = self.load(super::EXTEND)?;
        let list = self.search(&extend, index::NAMES, &index::name_key("$ObjId"))?;
        let Some(list) = list else {
            return Ok(());
        };
        let mut list = super::File::clone(&*self.load(number_of(list.reference()))?);
        let id = corrupt(id.get(..16))?;
        if self.search(&list, index::OBJECTS, id)?.is_some() {
            self.delete(&mut list, index::OBJECTS, id)?;
            self.save(&mut list)?;
        }
        Ok(())
    }
}
