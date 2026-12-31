//! Makes a volume take up its whole partition, when the disk has been changed for a larger one.

use super::record::{DATA, File, Run, Stored, Value, put64, total};
use super::{BAD, BITMAP_FILE, Result, SECTOR, Volume, corrupt};
use comun::nt::Status;

impl Volume {
    /// `length` is that of the partition, in sectors.
    pub(super) fn extend(&mut self, length: u32) -> Result {
        // The last sector is for the copy of the first one.
        let clusters = (length - 1) / self.unit_sectors;
        if clusters <= self.clusters {
            return Ok(());
        }
        let unit = self.unit();
        let old = self.clusters;
        let size = (clusters as usize).div_ceil(8).next_multiple_of(8);
        let count = size.div_ceil(unit) as u32;
        if count >= clusters - old {
            // Not even what says that they are free would fit.
            return Ok(());
        }
        let file = self.load(BITMAP_FILE)?;
        let Value::Stored(stored) = &corrupt(file.find(DATA, ""))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        let runs = stored.runs.clone();
        let mut bits = alloc::vec![0; total(&runs) as usize * unit];
        self.read_runs(&runs, 0, &mut bits)?;
        bits.resize(count as usize * unit, 0);
        let mut mark = |start: u32, count: u32, used: bool| {
            for cluster in start as usize..(start + count) as usize {
                let mask = 1 << (cluster % 8);
                match used {
                    true => bits[cluster / 8] |= mask,
                    false => bits[cluster / 8] &= !mask,
                }
            }
        };
        // Those after the last one counted as used.
        let known = (old as usize).div_ceil(8).next_multiple_of(8) * 8;
        mark(old, (known as u32).min(clusters) - old, false);
        mark(clusters, (size * 8) as u32 - clusters, true);
        // The new one goes where there was nothing, and until it is all there, nobody looks at it.
        mark(old, count, true);
        for run in &runs {
            mark(corrupt(run.place)?, run.count, false);
        }
        let place = Some(old);
        let new = alloc::vec![Run { place, count }];
        self.clusters = clusters;
        let result = self
            .write_runs(&new, 0, &bits)
            .and_then(|()| self.whole(|volume| volume.change_size(&new, size as u64, length)));
        if result.is_err() {
            self.clusters = old;
            return result;
        }
        self.set_bitmap(new);
        self.counts.free = None;
        self.flush()
    }

    /// Everything that says how large the volume is, at once.
    fn change_size(&mut self, bitmap: &[Run], size: u64, length: u32) -> Result {
        let mut file = File::clone(&*self.load(BITMAP_FILE)?);
        corrupt(file.find_mut(DATA, ""))?.value = Value::Stored(Stored {
            runs: bitmap.to_vec(),
            allocated: total(bitmap) * self.unit() as u64,
            size,
            valid: size,
            ..Stored::default()
        });
        self.save(&mut file)?;
        self.stale.insert(BITMAP_FILE);

        let mut file = File::clone(&*self.load(BAD)?);
        let capacity = self.capacity();
        let clusters = self.clusters;
        if let Some(Value::Stored(bad)) = file.find_mut(DATA, "$Bad").map(|attr| &mut attr.value) {
            let count = clusters - total(&bad.runs) as u32;
            super::push(&mut bad.runs, Run { place: None, count });
            (bad.allocated, bad.size) = (capacity, capacity);
        }
        self.save(&mut file)?;

        let mut boot = [0; SECTOR];
        self.journal.read(self.start, &mut boot)?;
        put64(&mut boot, 40, length as u64 - 1);
        self.journal.change(self.start, &boot);
        self.journal.change(self.start + length - 1, &boot);
        Ok(())
    }
}
