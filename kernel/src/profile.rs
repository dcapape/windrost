//! Where programs spend their time: with each tick of the clock, or every few, it is written down
//! where they were.

use crate::arch::interrupts::TrapFrame;
use crate::names::Extra;
use crate::scheduler::{self, TICKS_PER_SECOND};
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, object as kind};
use comun::profile::Wanted;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

const PROFILING_NOT_STARTED: Status = Status(0xC000_00B7);
const PROFILING_NOT_STOPPED: Status = Status(0xC000_00B8);
/// How long a tick is, in units of 100 ns.
const TICK: u64 = 10_000_000 / TICKS_PER_SECOND;

struct Counts {
    /// The number of the process, or zero for all of them.
    process: u64,
    base: u64,
    size: u64,
    shift: u32,
    processors: u64,
    counts: Vec<AtomicU32>,
}

pub struct Profile {
    own: Arc<Counts>,
    /// Where the program wants them, and which one it is.
    pub target: u64,
    pub owner: u64,
}

/// Those that are being measured. The clock looks at them, so nothing is freed while it is held.
static ACTIVE: SpinLock<Vec<Arc<Counts>>> = SpinLock::new(Vec::new());
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// Every how many ticks.
static EVERY: AtomicU64 = AtomicU64::new(1);

impl Extra for Profile {
    fn type_name(&self) -> &'static str {
        "Profile"
    }

    fn kind(&self) -> u32 {
        kind::PROFILE
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        _ = self.stop();
    }
}

impl Profile {
    /// `process` and `owner` are numbers.
    pub fn new(wanted: &Wanted, process: u64, owner: u64) -> Result<Arc<Self>, Status> {
        /// Where the addresses of programs end.
        const LIMIT: u64 = 1 << 47;
        const LARGEST: usize = 1 << 24;
        const SHIFTS: core::ops::RangeInclusive<u32> = 2..=31;
        let end = wanted.base.checked_add(wanted.size);
        let fits = end.is_some_and(|end| end <= LIMIT);
        if wanted.size == 0 || !fits || !SHIFTS.contains(&wanted.shift) {
            return Err(Status::INVALID_PARAMETER);
        }
        let count = ((wanted.size - 1) >> wanted.shift) as usize + 1;
        if count > wanted.counts_size as usize / 4 {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        if count > LARGEST {
            return Err(Status::INSUFFICIENT_RESOURCES);
        }
        Ok(Arc::new(Self {
            own: Arc::new(Counts {
                process,
                base: wanted.base,
                size: wanted.size,
                shift: wanted.shift,
                processors: wanted.processors,
                counts: (0..count).map(|_| AtomicU32::new(0)).collect(),
            }),
            target: wanted.counts,
            owner,
        }))
    }

    pub fn start(&self) -> Result<(), Status> {
        let mut active = ACTIVE.lock();
        if active.iter().any(|one| Arc::ptr_eq(one, &self.own)) {
            return Err(PROFILING_NOT_STOPPED);
        }
        active.push(self.own.clone());
        COUNT.store(active.len(), Relaxed);
        Ok(())
    }

    /// What has been counted since it was started.
    pub fn stop(&self) -> Result<Vec<u32>, Status> {
        let mut active = ACTIVE.lock();
        let at = active.iter().position(|one| Arc::ptr_eq(one, &self.own));
        let one = active.swap_remove(at.ok_or(PROFILING_NOT_STARTED)?);
        COUNT.store(active.len(), Relaxed);
        drop(active);
        Ok(one.counts.iter().map(|one| one.swap(0, Relaxed)).collect())
    }
}

/// The nearest one that the clock can give.
pub fn set_interval(interval: u32) {
    const LONGEST: u64 = TICKS_PER_SECOND;
    let ticks = (u64::from(interval) + TICK / 2) / TICK;
    EVERY.store(ticks.clamp(1, LONGEST), Relaxed);
}

pub fn interval() -> u32 {
    (EVERY.load(Relaxed) * TICK) as u32
}

/// It is called by the interrupt of the clock, in each processor.
pub fn tick(frame: &TrapFrame) {
    let is_program = frame.cs & 3 == 3;
    if COUNT.load(Relaxed) == 0
        || !is_program
        || !scheduler::ticks().is_multiple_of(EVERY.load(Relaxed))
    {
        return;
    }
    let Some(thread) = scheduler::current_thread() else {
        return;
    };
    let processor = 1_u64 << (crate::arch::processor::index() as u32 % u64::BITS);
    for one in ACTIVE.lock().iter() {
        let is_it = one.process == 0 || one.process == thread.process.id;
        if let Some(at) = frame.rip.checked_sub(one.base)
            && at < one.size
            && is_it
            && one.processors & processor != 0
        {
            one.counts[(at >> one.shift) as usize].fetch_add(1, Relaxed);
        }
    }
}
