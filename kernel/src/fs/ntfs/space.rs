//! Which clusters and which records are in use: one bit for each.

use super::record::{BITMAP, DATA, File, Record, Run, Value, push, total, u16_at};
use super::{FIRST_USER, MFT, Result, SECTOR, Volume, corrupt};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;

/// How much of the bitmap is read at once, and the clusters it speaks of.
pub const PIECE: usize = 4096;
const PER_PIECE: u32 = PIECE as u32 * 8;

/// Adds a range to others, which it does not touch, joined to those next to it.
pub fn insert(ranges: &mut BTreeMap<u32, u32>, mut start: u32, mut end: u32) {
    if let Some(next) = ranges.remove(&end) {
        end = next;
    }
    if let Some((&before, &before_end)) = ranges.range(..start).next_back()
        && before_end == start
    {
        start = before;
    }
    ranges.insert(start, end);
}

/// Leaves only the first `keep` clusters, and returns the others.
pub fn cut(runs: &mut Vec<Run>, keep: u64) -> Vec<Run> {
    let (mut kept, mut gone, mut at) = (Vec::new(), Vec::new(), 0);
    for run in runs.drain(..) {
        let stays = keep.saturating_sub(at).min(run.count as u64) as u32;
        at += run.count as u64;
        push(
            &mut kept,
            Run {
                count: stays,
                ..run
            },
        );
        let rest = Run {
            place: run.place.map(|place| place + stays),
            count: run.count - stays,
        };
        push(&mut gone, rest);
    }
    *runs = kept;
    gone
}

/// The first bit from `at` on that is, or is not, set. Eight bytes at a time.
fn next_bit(bits: &[u8], at: usize, wanted: bool) -> Option<usize> {
    let words = bits.as_chunks::<8>().0;
    let mut index = at / 64;
    let mut skip = at % 64;
    while let Some(&word) = words.get(index) {
        let word = u64::from_le_bytes(word);
        let word = if wanted { word } else { !word } >> skip << skip;
        if word != 0 {
            return Some(index * 64 + word.trailing_zeros() as usize);
        }
        (index, skip) = (index + 1, 0);
    }
    None
}

impl Volume {
    /// The piece of the bitmap that speaks of a cluster.
    fn piece(&mut self, cluster: u32) -> Result<&mut [u8; PIECE]> {
        let index = cluster / PER_PIECE;
        if !self.bits.contains_key(&index) {
            let mut piece = Box::new([0; PIECE]);
            let unit = self.unit() as u64;
            let runs = self.bitmap.clone();
            let at = index as u64 * PIECE as u64;
            let length = (total(&runs) * unit - at).min(PIECE as u64) as usize;
            self.read_runs(&runs, at, &mut piece[..length])?;
            // Beyond the last one there is nothing to give.
            let end = (self.clusters - index * PER_PIECE).min(PER_PIECE) as usize;
            for bit in end..PER_PIECE as usize {
                piece[bit / 8] |= 1 << (bit % 8);
            }
            self.bits.insert(index, piece);
        }
        corrupt(self.bits.get_mut(&index).map(|piece| &mut **piece))
    }

    pub(super) fn is_cluster_used(&mut self, cluster: u32) -> Result<bool> {
        let bit = (cluster % PER_PIECE) as usize;
        Ok(self.piece(cluster)?[bit / 8] & 1 << (bit % 8) != 0)
    }

    /// Whether all those clusters are in use.
    pub(super) fn are_used(&mut self, start: u32, count: u32) -> Result<bool> {
        if start as u64 + count as u64 > self.clusters as u64 {
            return Ok(false);
        }
        for cluster in start..start + count {
            if !self.is_cluster_used(cluster)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The first run of free clusters from `from` on, of up to `most`.
    fn free_run(&mut self, mut from: u32, most: u32) -> Result<Option<(u32, u32)>> {
        while from < self.clusters {
            // Those that have been freed but not saved are still of someone.
            let before = self.released.range(..=from).next_back();
            if let Some((_, &end)) = before
                && end > from
            {
                from = end;
                continue;
            }
            // Without a journal, neither are those freed by what is being done now.
            if let Some(end) = self.being_released(from..from + 1) {
                from = end.end;
                continue;
            }
            let base = from / PER_PIECE * PER_PIECE;
            let piece = self.piece(from)?;
            let Some(at) = next_bit(piece, (from - base) as usize, false) else {
                from = base.saturating_add(PER_PIECE);
                continue;
            };
            let start = base + at as u32;
            if start != from {
                from = start;
                continue;
            }
            let end = next_bit(piece, at, true).map_or(PER_PIECE, |end| end as u32);
            let mut end = (base + end).min(self.clusters);
            // It may go on in the following pieces.
            while end % PER_PIECE == 0 && end < self.clusters && end - start < most {
                let more = next_bit(self.piece(end)?, 0, true).map_or(PER_PIECE, |n| n as u32);
                end = (end + more).min(self.clusters);
                if more < PER_PIECE {
                    break;
                }
            }
            if let Some((&first, _)) = self.released.range(start..end).next() {
                end = first;
            }
            while let Some(run) = self.being_released(start..end) {
                end = run.start;
            }
            return Ok(Some((start, (end - start).min(most))));
        }
        Ok(None)
    }

    fn being_released(&self, range: Range<u32>) -> Option<Range<u32>> {
        if self.own {
            return None;
        }
        let runs = self.releasing.iter();
        let mut runs = runs.filter_map(|run| run.place.map(|place| place..place + run.count));
        runs.find(|run| run.start < range.end && range.start < run.end)
    }

    /// Marks clusters as used or free.
    pub(super) fn mark_clusters(&mut self, start: u32, count: u32, used: bool) -> Result {
        if start as u64 + count as u64 > self.clusters as u64 {
            return Err(Status::FILE_CORRUPT);
        }
        let end = start + count;
        let mut at = start;
        while at < end {
            let base = at / PER_PIECE * PER_PIECE;
            let stop = end.min(base.saturating_add(PER_PIECE));
            let (first, last) = ((at - base) as usize, (stop - base) as usize);
            let piece = self.piece(at)?;
            for bit in first..last {
                let mask = 1 << (bit % 8);
                if (piece[bit / 8] & mask != 0) == used {
                    return Err(Status::FILE_CORRUPT);
                }
                piece[bit / 8] ^= mask;
            }
            let (first, last) = (
                first / 8 / SECTOR * SECTOR,
                last.div_ceil(8).next_multiple_of(SECTOR),
            );
            let data = piece[first..last].to_vec();
            let runs = self.bitmap.clone();
            self.change_runs(&runs, (base / 8) as u64 + first as u64, &data)?;
            at = stop;
        }
        if let Some(free) = &mut self.counts.free {
            *free = if used { *free - count } else { *free + count };
        }
        Ok(())
    }

    /// Adds clusters to `runs`: following the last one if possible, and otherwise all together.
    pub(super) fn allocate(&mut self, count: u32, runs: &mut Vec<Run>) -> Result {
        let mut left = count;
        let after = |run: &Run| run.place.map(|place| place + run.count);
        if let Some(goal) = runs.last().and_then(after)
            && let Some((start, found)) = self.free_run(goal, left)?
            && start == goal
        {
            left -= self.take(start, found, runs)?;
        }
        if left == 0 {
            return Ok(());
        }
        let from = self.counts.next_free;
        if let Some((start, found)) = self.whole_run(from, left)? {
            self.take(start, found, runs)?;
            self.counts.next_free = start + found;
            return Ok(());
        }
        // In pieces, first from here to the end and then from the beginning.
        for (mut at, end) in [(from, self.clusters), (0, from)] {
            while left > 0
                && let Some((start, found)) = self.free_run(at, left)?
                && start < end
            {
                left -= self.take(start, found, runs)?;
                at = start + found;
                self.counts.next_free = at.min(self.clusters - 1);
            }
        }
        match left {
            0 => Ok(()),
            _ => Err(Status::DISK_FULL),
        }
    }

    /// A free run with that many clusters, if there is any.
    fn whole_run(&mut self, from: u32, count: u32) -> Result<Option<(u32, u32)>> {
        for (mut at, end) in [(from, self.clusters), (0, from)] {
            while let Some((start, found)) = self.free_run(at, count)?
                && start < end
            {
                if found == count {
                    return Ok(Some((start, found)));
                }
                at = start + found;
            }
        }
        Ok(None)
    }

    fn take(&mut self, start: u32, count: u32, runs: &mut Vec<Run>) -> Result<u32> {
        self.mark_clusters(start, count, true)?;
        if !self.own {
            insert(&mut self.foreign.taken, start, start + count);
        }
        let place = Some(start);
        push(runs, Run { place, count });
        Ok(count)
    }

    pub(super) fn free(&mut self, runs: &[Run]) -> Result {
        let first = self.first_free();
        for run in runs {
            let Some(place) = run.place else { continue };
            self.mark_clusters(place, run.count, false)?;
            self.releasing.push(*run);
            if place >= first {
                self.counts.next_free = self.counts.next_free.min(place);
            }
        }
        Ok(())
    }

    /// The first time, it walks the whole bitmap.
    pub fn free_clusters(&mut self) -> Result<u32> {
        if let Some(free) = self.counts.free {
            return Ok(free);
        }
        let mut free = 0;
        for start in (0..self.clusters).step_by(PER_PIECE as usize) {
            let words = self.piece(start)?.as_chunks::<8>().0.iter();
            free += words
                .map(|&word| u64::from_le_bytes(word).count_zeros())
                .sum::<u32>();
        }
        self.counts.free = Some(free);
        Ok(free)
    }

    // --- Records ---

    /// Which records are in use.
    pub(super) fn record_bits(&mut self) -> Result<&mut Vec<u8>> {
        if self.record_bits.is_none() {
            let file = self.load(MFT)?;
            let bits = self.value(corrupt(file.find(BITMAP, ""))?)?;
            if (bits.len() as u64) * 8 < self.records {
                return Err(Status::FILE_CORRUPT);
            }
            self.record_bits = Some(bits);
        }
        corrupt(self.record_bits.as_mut())
    }

    fn mark_record(&mut self, number: u64, used: bool) -> Result {
        let bits = self.record_bits()?;
        let at = number as usize / 8;
        let mask = 1 << (number % 8);
        if (bits[at] & mask != 0) == used {
            return Err(Status::FILE_CORRUPT);
        }
        bits[at] ^= mask;
        let byte = [bits[at]];
        let file = self.load(MFT)?;
        match &corrupt(file.find(BITMAP, ""))?.value {
            Value::Stored(stored) => self.change_runs(&stored.runs.clone(), at as u64, &byte),
            Value::Resident(_) => {
                let mut file = File::clone(&file);
                if let Some(Value::Resident(data)) =
                    file.find_mut(BITMAP, "").map(|attr| &mut attr.value)
                {
                    data[at] = byte[0];
                }
                self.save(&mut file)
            }
        }
    }

    /// A record that nobody uses, with its new sequence number. It is still to be written.
    pub(super) fn new_record(&mut self) -> Result<(u64, u16)> {
        let from = self.counts.next_record.max(FIRST_USER);
        let records = self.records;
        let number = {
            // What another system still sees as used until it is saved.
            let gone = self.foreign.gone.clone();
            let bits = self.record_bits()?;
            let is_free = |number: &u64| {
                bits[*number as usize / 8] & 1 << (number % 8) == 0 && !gone.contains(number)
            };
            (from..records).find(is_free)
        };
        let number = match number {
            Some(number) => number,
            None => {
                self.extend_mft()?;
                records
            }
        };
        self.mark_record(number, true)?;
        if !self.own {
            self.foreign.born.insert(number);
        }
        self.counts.next_record = number + 1;
        self.files.remove(&number);
        let raw = self.read_raw(number)?;
        // Whatever it had, it was of another one.
        let sequence = match raw[..4] == *b"FILE" {
            true => u16_at(&raw, 16),
            false => 1,
        };
        Ok((number, sequence.max(1)))
    }

    pub(super) fn free_record(&mut self, number: u64, sequence: u16) -> Result {
        let empty = Self::empty_record(sequence.checked_add(1).unwrap_or(1));
        let raw = empty.encode(number, self.record_size);
        self.write_raw(number, &raw)?;
        self.mark_record(number, false)?;
        if !self.own {
            self.foreign.gone.insert(number);
        }
        self.files.remove(&number);
        self.stale.remove(&number);
        self.counts.next_record = self.counts.next_record.min(number);
        Ok(())
    }

    pub(super) fn empty_record(sequence: u16) -> Record {
        Record {
            sequence,
            flags: 0,
            links: 0,
            base: 0,
            pieces: Vec::new(),
        }
    }

    /// Makes the MFT larger, by a lot at once so that it is in few pieces.
    fn extend_mft(&mut self) -> Result {
        const LEAST: u64 = 256;
        const MOST: u64 = 8192;
        let unit = self.unit() as u64;
        let size = self.record_size as u64;
        let mut file = File::clone(&*self.load(MFT)?);
        let mut wanted = (self.records / 4).clamp(LEAST, MOST);
        let clusters = |records: u64| (records * size).div_ceil(unit) as u32;
        let free = self.free_clusters()?;
        while clusters(wanted) > free / 2 && wanted > 1 {
            wanted /= 2;
        }
        let Value::Stored(stored) = &mut corrupt(file.find_mut(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        let next_free = self.counts.next_free;
        let mut runs = stored.runs.clone();
        self.allocate(clusters(wanted), &mut runs)?;
        self.counts.next_free = next_free;
        stored.runs = runs.clone();
        stored.allocated = total(&runs) * unit;
        let records = stored.allocated / size;
        (stored.size, stored.valid) = (records * size, records * size);

        // They are of nobody yet, so they go straight to their place.
        for number in self.records..records {
            let raw = Self::empty_record(1).encode(number, self.record_size);
            self.write_runs(&runs, number * size, &raw)?;
        }
        let mut bits = self.record_bits()?.clone();
        let length = (records.div_ceil(8) as usize).next_multiple_of(8);
        if length > bits.len() {
            bits.resize(length, 0);
            self.set_value(&mut file, BITMAP, "", &bits)?;
            self.record_bits = Some(bits);
        }
        self.save(&mut file)
    }

    /// Whether a record is of a file, or completes one.
    pub(super) fn is_used(&mut self, number: u64) -> Result<bool> {
        let bits = self.record_bits()?;
        Ok(bits
            .get(number as usize / 8)
            .is_some_and(|byte| byte & 1 << (number % 8) != 0))
    }

    /// The MFT, for whoever has to give it its first record.
    pub(super) fn set_mft(&mut self, runs: Vec<Run>, records: u64) {
        self.mft = Arc::new(runs);
        self.records = records;
        self.record_bits = None;
    }

    pub(super) fn set_bitmap(&mut self, runs: Vec<Run>) {
        self.bitmap = Arc::new(runs);
        self.bits.clear();
    }
}
