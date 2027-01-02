//! The disk that has `C:`, whatever the controller it is plugged into.

use super::ahci::Ahci;
use super::ata::Ide;
use super::bounds::Bounds;
use super::cache;
use super::flight::{Flights, Reads};
use super::memory::Memory;
use super::nvme::Nvme;
use super::virtio_scsi::VirtioScsi;
use crate::sync::SpinLock;
use crate::trace::system;
use crate::{println, time};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{DiskInformation, Status};
use core::mem::ManuallyDrop;
use core::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

pub const SECTOR: usize = 512;
/// The most that is moved in a request.
pub const MAX_SECTORS: usize = 256;

pub type Result<T = ()> = core::result::Result<T, Status>;

/// How much the disk has worked since boot.
struct Usage {
    size: AtomicU64,
    reads: AtomicU64,
    writes: AtomicU64,
    read_bytes: AtomicU64,
    write_bytes: AtomicU64,
    read_time: AtomicI64,
    write_time: AtomicI64,
    busy: SpinLock<Busy>,
}

/// How long it has had something to do. The times of the requests cannot be added up: there may be
/// several at once.
struct Busy {
    requests: usize,
    since: i64,
    total: i64,
}

impl Busy {
    fn total(&self, now: i64) -> i64 {
        match self.requests {
            0 => self.total,
            _ => self.total + now - self.since,
        }
    }

    /// One more starts, or one ends.
    fn change(change: isize) {
        let mut busy = USAGE.busy.lock();
        let now = time::uptime();
        busy.total = busy.total(now);
        busy.since = now;
        busy.requests = busy.requests.wrapping_add_signed(change);
    }
}

static USAGE: Usage = Usage {
    size: AtomicU64::new(0),
    reads: AtomicU64::new(0),
    writes: AtomicU64::new(0),
    read_bytes: AtomicU64::new(0),
    write_bytes: AtomicU64::new(0),
    read_time: AtomicI64::new(0),
    write_time: AtomicI64::new(0),
    busy: SpinLock::new(Busy {
        requests: 0,
        since: 0,
        total: 0,
    }),
};

pub fn usage() -> DiskInformation {
    let elapsed = time::uptime();
    let read_time = USAGE.read_time.load(Relaxed);
    let write_time = USAGE.write_time.load(Relaxed);
    DiskInformation {
        size: USAGE.size.load(Relaxed),
        reads: USAGE.reads.load(Relaxed),
        writes: USAGE.writes.load(Relaxed),
        read_bytes: USAGE.read_bytes.load(Relaxed),
        write_bytes: USAGE.write_bytes.load(Relaxed),
        read_time,
        write_time,
        idle_time: (elapsed - USAGE.busy.lock().total(elapsed)).max(0),
        elapsed,
    }
}

type Counters = (&'static AtomicU64, &'static AtomicU64, &'static AtomicI64);
const READS: Counters = (&USAGE.reads, &USAGE.read_bytes, &USAGE.read_time);
const WRITES: Counters = (&USAGE.writes, &USAGE.write_bytes, &USAGE.write_time);

/// Does a request to the disk of `C:` and counts it.
fn count(is_write: bool, (sector, size): (u32, usize), request: impl FnOnce() -> Result) -> Result {
    let (count, bytes, spent) = if is_write { WRITES } else { READS };
    let number = system::new_request();
    system::disk_starts(number, is_write);
    let start = time::uptime();
    Busy::change(1);
    let result = request();
    Busy::change(-1);
    if result.is_ok() {
        let elapsed = time::uptime() - start;
        count.fetch_add(1, Relaxed);
        bytes.fetch_add(size as u64, Relaxed);
        spent.fetch_add(elapsed, Relaxed);
        let place = u64::from(sector) * SECTOR as u64;
        system::disk_ends(number, is_write, place, size, elapsed);
    }
    result
}

/// The reads that nobody holds the disk for, which also use the cache.
struct Cached {
    reads: Arc<dyn Reads>,
    owner: u32,
    end: u32,
}

impl Reads for Cached {
    fn read(&self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        let buffer = buffer.as_flattened_mut();
        cache::read(self.owner, self.end, sector, buffer, |sector, part| {
            count(false, (sector, part.len() * SECTOR), || {
                self.reads.read(sector, part)
            })
        })
    }
}

/// What a disk says of itself, to tell it apart from the others.
#[derive(Clone, Default)]
pub struct Label {
    /// Where it is plugged in.
    pub place: String,
    pub model: String,
    pub serial: String,
}

/// The letters that a disk gives, which it fills up with spaces.
pub fn text(bytes: &[u8]) -> String {
    let letters = bytes.iter().map(|&byte| match byte.is_ascii_graphic() {
        true => byte as char,
        false => ' ',
    });
    letters.collect::<String>().trim().into()
}

/// A disk with its controller. Each request is of up to `MAX_SECTORS`, which exist.
pub trait Drive: Send {
    fn sectors(&self) -> u64;
    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result;
    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> Result;
    /// Waits until what was written is on the disk and not just in its cache.
    fn flush(&mut self) -> Result;
    /// Its queue for the reads that are done at the same time as the rest, if it has one.
    fn reads(&self) -> Option<Arc<dyn Reads>> {
        None
    }
    fn label(&self) -> Label {
        Label::default()
    }
    /// From then on, the CPU moves the data. For the benchmarks: only the IDE one can.
    fn stop_dma(&mut self) {}
    /// Makes the disk stop notifying, as if it broke. For the tests of the IDE one.
    fn silence(&mut self) {}
}

pub struct Disk {
    /// What is beyond the 2 TB is not used: neither can the partition table count it.
    pub sectors: u32,
    drive: ManuallyDrop<Box<dyn Drive>>,
    /// The one of `C:`, whose work is counted.
    is_main: bool,
    /// Who it is for the cache. Zero if it does not use it.
    owner: u32,
    /// Its reads without holding it. The disks that can be unplugged do not have them.
    pub flights: Option<Arc<Flights>>,
    /// The only place where writes are let through to the controller.
    bounds: Bounds,
}

impl Drop for Disk {
    fn drop(&mut self) {
        // The controllers of the others go on knowing where their memory is.
        if !self.is_main {
            // SAFETY: nobody uses it afterwards.
            unsafe { ManuallyDrop::drop(&mut self.drive) };
        }
    }
}

fn boxed<T: Drive + 'static>(drive: Option<T>, name: &str) -> Option<Box<dyn Drive>> {
    let drive = drive?;
    println!("Disco: {name}");
    Some(Box::new(drive))
}

fn boxed_all<T: Drive + 'static>(drives: Vec<T>, name: &str) -> Vec<Box<dyn Drive>> {
    let drives = drives.into_iter();
    drives
        .filter_map(|drive| boxed(Some(drive), name))
        .collect()
}

impl Disk {
    /// All the hard disks, for who knows which one it wants. Each kind of controller is only looked at
    /// when asked for.
    pub fn all() -> impl Iterator<Item = Self> {
        let kinds: [fn() -> Vec<Box<dyn Drive>>; 4] = [
            || boxed_all(Ide::detect().into_iter().collect(), "IDE"),
            || boxed_all(Ahci::all(), "SATA"),
            || boxed_all(Nvme::all(), "NVMe"),
            || boxed_all(VirtioScsi::all(), "VirtIO"),
        ];
        let drives = kinds.into_iter().flat_map(|detect| detect());
        drives.map(|drive| Self::new(drive, true))
    }

    /// The first hard disk of each kind of controller. Each one is only looked for when asked for.
    pub fn detect() -> impl Iterator<Item = Self> {
        let kinds: [fn() -> Option<Box<dyn Drive>>; 4] = [
            || boxed(Ide::detect(), "IDE"),
            || boxed(Ahci::detect(), "SATA"),
            || boxed(Nvme::detect(), "NVMe"),
            || boxed(VirtioScsi::detect(), "VirtIO"),
        ];
        let drives = kinds.into_iter().filter_map(|detect| detect());
        drives.map(|drive| Self::new(drive, true))
    }

    /// One in memory, without looking for any of the others.
    pub fn in_memory(sectors: u32) -> Result<Self> {
        let mut disk = Self::new(Box::new(Memory::new(sectors)?), true);
        // It would be twice in the same memory.
        disk.owner = 0;
        Ok(disk)
    }

    fn new(drive: Box<dyn Drive>, is_main: bool) -> Self {
        let sectors = drive.sectors().try_into().unwrap_or(u32::MAX);
        let owner = if is_main { cache::new_owner() } else { 0 };
        let reads = drive.reads().filter(|_| is_main).map(|reads| Cached {
            reads,
            owner,
            end: sectors,
        });
        Self {
            sectors,
            flights: reads.map(|reads| Arc::new(Flights::new(Arc::new(reads)))),
            drive: ManuallyDrop::new(drive),
            is_main,
            owner,
            bounds: Bounds::default(),
        }
    }

    /// How many it really has, also those that are not used.
    pub fn whole_size(&self) -> u64 {
        self.drive.sectors()
    }

    pub fn label(&self) -> Label {
        self.drive.label()
    }

    /// From now on it can only be written there. What the cache had is forgotten.
    pub fn limit(&mut self, bounds: Bounds) {
        self.bounds = bounds;
        if self.owner != 0 {
            cache::start(self.owner);
        }
        if self.is_main {
            let size = self.drive.sectors() * SECTOR as u64;
            USAGE.size.store(size, Relaxed);
        }
    }

    /// One that has been plugged in with the machine on.
    pub fn plugged(drive: Box<dyn Drive>) -> Self {
        Self::new(drive, false)
    }

    fn check(&self, sector: u32, bytes: usize) -> Result {
        let end = sector as u64 + (bytes / SECTOR) as u64;
        match end <= self.sectors as u64 {
            true => Ok(()),
            false => Err(Status::IO_DEVICE_ERROR),
        }
    }

    /// Reads whole sectors.
    pub fn read(&mut self, mut sector: u32, buffer: &mut [u8]) -> Result {
        self.check(sector, buffer.len())?;
        if self.owner != 0 {
            let drive = &mut self.drive;
            return cache::read(self.owner, self.sectors, sector, buffer, |sector, part| {
                count(false, (sector, part.len() * SECTOR), || {
                    drive.read(sector, part)
                })
            });
        }
        for chunk in buffer.as_chunks_mut().0.chunks_mut(MAX_SECTORS) {
            let sectors = chunk.len();
            match self.is_main {
                true => count(false, (sector, sectors * SECTOR), || {
                    self.drive.read(sector, chunk)
                })?,
                false => self.drive.read(sector, chunk)?,
            }
            sector += sectors as u32;
        }
        Ok(())
    }

    /// Writes whole sectors.
    pub fn write(&mut self, mut sector: u32, data: &[u8]) -> Result {
        self.check(sector, data.len())?;
        if !self.bounds.allow(sector, data.len().div_ceil(SECTOR)) {
            println!("Disco: no se escribe en el sector {sector}, que no es suyo");
            return Err(Status::IO_DEVICE_ERROR);
        }
        for chunk in data.as_chunks().0.chunks(MAX_SECTORS) {
            let result = match self.is_main {
                true => count(true, (sector, chunk.len() * SECTOR), || {
                    self.drive.write(sector, chunk)
                }),
                false => self.drive.write(sector, chunk),
            };
            if self.owner != 0 {
                cache::wrote(self.owner, sector, chunk.as_flattened(), result.is_ok());
            }
            result?;
            sector += chunk.len() as u32;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result {
        if !self.is_main {
            return self.drive.flush();
        }
        let number = system::new_request();
        system::disk_flush_starts(number);
        let start = time::uptime();
        Busy::change(1);
        let result = self.drive.flush();
        Busy::change(-1);
        // It writes nothing more, but keeps it busy.
        if result.is_ok() {
            let elapsed = time::uptime() - start;
            USAGE.write_time.fetch_add(elapsed, Relaxed);
            system::disk_flushed(number, elapsed);
        }
        result
    }

    pub fn stop_dma(&mut self) {
        self.drive.stop_dma();
    }

    pub fn silence(&mut self) {
        self.drive.silence();
    }
}
