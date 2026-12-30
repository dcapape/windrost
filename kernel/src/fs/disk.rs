//! The disk that has `C:`, whatever the controller it is plugged into.

use super::ahci::Ahci;
use super::ata::Ide;
use super::bounds::Bounds;
use super::memory::Memory;
use super::nvme::Nvme;
use super::virtio_scsi::VirtioScsi;
use crate::{println, time};
use alloc::boxed::Box;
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
}

static USAGE: Usage = Usage {
    size: AtomicU64::new(0),
    reads: AtomicU64::new(0),
    writes: AtomicU64::new(0),
    read_bytes: AtomicU64::new(0),
    write_bytes: AtomicU64::new(0),
    read_time: AtomicI64::new(0),
    write_time: AtomicI64::new(0),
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
        // It only serves one request at a time.
        idle_time: (elapsed - read_time - write_time).max(0),
        elapsed,
    }
}

/// A disk with its controller. Each request is of up to `MAX_SECTORS`, which exist.
pub trait Drive: Send {
    fn sectors(&self) -> u64;
    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result;
    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> Result;
    /// Waits until what was written is on the disk and not just in its cache.
    fn flush(&mut self) -> Result;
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

impl Disk {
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
        Ok(Self::new(Box::new(Memory::new(sectors)?), true))
    }

    fn new(drive: Box<dyn Drive>, is_main: bool) -> Self {
        Self {
            sectors: drive.sectors().try_into().unwrap_or(u32::MAX),
            drive: ManuallyDrop::new(drive),
            is_main,
            bounds: Bounds::default(),
        }
    }

    /// From now on it can only be written there.
    pub fn limit(&mut self, bounds: Bounds) {
        self.bounds = bounds;
        if self.is_main {
            let size = self.drive.sectors() * SECTOR as u64;
            USAGE.size.store(size, Relaxed);
        }
    }

    /// One that has been plugged in with the machine on.
    pub fn plugged(drive: Box<dyn Drive>) -> Self {
        Self::new(drive, false)
    }

    /// Counts a request that started then.
    fn count(
        &self,
        (count, bytes, spent): (&AtomicU64, &AtomicU64, &AtomicI64),
        size: usize,
        start: i64,
    ) {
        if self.is_main {
            count.fetch_add(1, Relaxed);
            bytes.fetch_add(size as u64, Relaxed);
            spent.fetch_add(time::uptime() - start, Relaxed);
        }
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
        for chunk in buffer.as_chunks_mut().0.chunks_mut(MAX_SECTORS) {
            let start = time::uptime();
            self.drive.read(sector, chunk)?;
            let usage = (&USAGE.reads, &USAGE.read_bytes, &USAGE.read_time);
            self.count(usage, chunk.len() * SECTOR, start);
            sector += chunk.len() as u32;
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
            let start = time::uptime();
            self.drive.write(sector, chunk)?;
            let usage = (&USAGE.writes, &USAGE.write_bytes, &USAGE.write_time);
            self.count(usage, chunk.len() * SECTOR, start);
            sector += chunk.len() as u32;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result {
        let start = time::uptime();
        self.drive.flush()?;
        // It writes nothing more, but keeps it busy.
        if self.is_main {
            USAGE.write_time.fetch_add(time::uptime() - start, Relaxed);
        }
        Ok(())
    }

    pub fn stop_dma(&mut self) {
        self.drive.stop_dma();
    }

    pub fn silence(&mut self) {
        self.drive.silence();
    }
}
