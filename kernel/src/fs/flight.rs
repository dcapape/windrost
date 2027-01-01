//! Reads of the contents of files that are done without anyone holding the disk: several at once,
//! and while something else is being written.
//!
//! Where the data is gets known with the files locked, and is read later. Meanwhile the file may be
//! cut or deleted, but its clusters are not given to another one until these reads have ended: see
//! `Volume::forget_released`.

use super::disk::{MAX_SECTORS, Result, SECTOR, count_read};
use crate::scheduler;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

/// The queue of a disk for these reads. Each one is of up to `MAX_SECTORS`, which exist.
pub trait Reads: Send + Sync {
    fn read(&self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result;
}

/// Contiguous piece of a file on the disk.
pub struct Segment {
    pub sector: u32,
    /// Bytes skipped at the beginning of the first sector.
    pub skip: usize,
    pub length: usize,
}

impl Segment {
    /// The sectors that it touches, even if only in part.
    pub fn sectors(&self) -> core::ops::Range<u32> {
        let count = (self.skip + self.length).div_ceil(SECTOR);
        self.sector..self.sector + count as u32
    }
}

/// Those that are under way.
pub struct Flights {
    reads: Arc<dyn Reads>,
    count: AtomicUsize,
}

impl Flights {
    pub fn new(reads: Arc<dyn Reads>) -> Self {
        Self {
            reads,
            count: AtomicUsize::new(0),
        }
    }

    fn key(&self) -> usize {
        self.count.as_ptr() as usize
    }

    /// Waits for those that there are. The files have to be locked, so that no others start. They
    /// end by themselves: they need neither the files nor the memory of any program.
    pub fn wait(&self) {
        while self.count.load(Ordering::Acquire) != 0 {
            scheduler::block_while(self.key(), || self.count.load(Ordering::Acquire) != 0);
        }
    }
}

/// A read that is known where to do. While it exists, its clusters are not given to anyone.
pub struct Flight {
    flights: Arc<Flights>,
    segments: Vec<Segment>,
    length: usize,
}

impl Flight {
    /// With the files locked. The segments are within the disk.
    pub fn new(flights: &Arc<Flights>, segments: Vec<Segment>) -> Self {
        flights.count.fetch_add(1, Ordering::Acquire);
        Self {
            flights: flights.clone(),
            length: segments.iter().map(|segment| segment.length).sum(),
            segments,
        }
    }

    /// With the files free. The memory has to be of the kernel: if it could go to the page file,
    /// bringing it would need them. Returns how much it has read.
    pub fn run(self, mut buffer: &mut [u8]) -> Result<usize> {
        for segment in &self.segments {
            let (mut sector, mut skip) = (segment.sector, segment.skip);
            let (mut part, rest) = buffer.split_at_mut(segment.length);
            buffer = rest;
            while !part.is_empty() {
                let room = MAX_SECTORS * SECTOR - skip;
                let (piece, rest) = part.split_at_mut(part.len().min(room));
                let end = skip + piece.len();
                if skip == 0 && end.is_multiple_of(SECTOR) {
                    self.read(sector, piece)?;
                } else {
                    let mut whole = alloc::vec![0; end.next_multiple_of(SECTOR)];
                    self.read(sector, &mut whole)?;
                    piece.copy_from_slice(&whole[skip..end]);
                }
                sector += end.div_ceil(SECTOR) as u32;
                (part, skip) = (rest, 0);
            }
        }
        Ok(self.length)
    }

    fn read(&self, sector: u32, buffer: &mut [u8]) -> Result {
        count_read(sector, buffer.len(), || {
            self.flights.reads.read(sector, buffer.as_chunks_mut().0)
        })
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        if self.flights.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            scheduler::wake(self.flights.key());
        }
    }
}
