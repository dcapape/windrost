//! The memory of the programs that does not fit: the pages that have gone longest without being used
//! go to the page file, and come back when they are touched.
//!
//! Only the pages that belong to a single process go. Whoever is left without memory sends away
//! pages of its own (`AddressSpace::settle`), and a thread gets ahead of it with those of everyone.
//!
//! Locks are taken in this order: that of the address space, `FILE` and that of the files of `C:`.

use super::{PAGE_SIZE, frames, phys_to_virt};
use crate::fs::PageFile;
use crate::sync::{Mutex, SpinLock};
use crate::{println, process, scheduler};
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;
use core::slice;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// The most that is moved at a time.
pub const TOGETHER: usize = 32;
/// The thread starts sending pages away with fewer free frames than this, and stops with `ENOUGH`.
const FEW: usize = 4 * frames::KERNEL_RESERVE;
const ENOUGH: usize = 6 * frames::KERNEL_RESERVE;
/// The file grows by this much, in pages, when less than half of that is left.
const STEP: u64 = (64 << 20) / PAGE_SIZE;

struct Store {
    file: PageFile,
    /// To write several pages at once. There is no memory to ask for when it is needed.
    buffer: Vec<u8>,
}

static FILE: Mutex<Option<Store>> = Mutex::new(None);

/// Which pages of the file are in use.
struct Slots {
    used: Vec<u64>,
    count: u64,
    free: u64,
    /// Where to start looking.
    next: u64,
}

static SLOTS: SpinLock<Slots> = SpinLock::new(Slots {
    used: Vec::new(),
    count: 0,
    free: 0,
    next: 0,
});

/// The most pages that the file will have.
static MOST: AtomicU64 = AtomicU64::new(0);
/// It cannot grow any more.
static IS_FULL: AtomicBool = AtomicBool::new(true);
/// Pages that have gone to the file since boot, and those that have come back.
static AWAY: AtomicUsize = AtomicUsize::new(0);
static BACK: AtomicUsize = AtomicUsize::new(0);

impl Slots {
    fn is_used(&self, slot: u64) -> bool {
        self.used[slot as usize / 64] >> (slot % 64) & 1 != 0
    }

    fn first_free(&self, range: Range<u64>) -> Option<u64> {
        let mut slot = range.start;
        while slot < range.end {
            // The full ones are skipped by the dozen: there may be a million.
            let taken = self.used[slot as usize / 64] >> (slot % 64);
            let skipped = u64::from(taken.trailing_ones());
            if skipped + slot % 64 < 64 {
                return Some(slot + skipped).filter(|&slot| slot < range.end);
            }
            slot = (slot / 64 + 1) * 64;
        }
        None
    }

    /// Up to `wanted` consecutive pages.
    fn take(&mut self, wanted: u64) -> Option<(u64, u64)> {
        if self.free == 0 {
            return None;
        }
        let first = self
            .first_free(self.next..self.count)
            .or_else(|| self.first_free(0..self.next))?;
        let run = (first..self.count).take(wanted as usize);
        let count = run.take_while(|&slot| !self.is_used(slot)).count() as u64;
        for slot in first..first + count {
            self.used[slot as usize / 64] |= 1 << (slot % 64);
        }
        self.free -= count;
        self.next = (first + count) % self.count;
        Some((first, count))
    }

    fn give_back(&mut self, slot: u64) {
        assert!(self.is_used(slot), "hueco {slot} sin usar");
        self.used[slot as usize / 64] &= !(1 << (slot % 64));
        self.free += 1;
    }
}

/// The pages that the file may come to have and those that are left, counting what it can grow.
pub fn room() -> (u64, u64) {
    let most = MOST.load(Ordering::Relaxed);
    let slots = SLOTS.lock();
    let used = slots.count - slots.free;
    // If the disk has filled up, what it has is all there is.
    let most = match IS_FULL.load(Ordering::Relaxed) {
        true => slots.count,
        false => most.max(slots.count),
    };
    (most, most - used)
}

/// Whether it makes sense to wait for memory.
pub fn has_room() -> bool {
    room().1 > 0
}

/// Saves the first of those pages, as many as fit one after another. Returns the place of the first
/// one and how many there are. Nobody may be changing them.
pub(super) fn store(pages: &[u64]) -> Result<(u64, usize), Status> {
    let mut guard = FILE.lock();
    let store = guard.as_mut().ok_or(Status::NO_MEMORY)?;
    let place = SLOTS.lock().take(pages.len() as u64);
    let (first, taken) = place.ok_or(Status::NO_MEMORY)?;
    let count = taken as usize;
    let data = &mut store.buffer[..count * PAGE_SIZE as usize];
    for (target, &frame) in data.chunks_exact_mut(PAGE_SIZE as usize).zip(pages) {
        target.copy_from_slice(page(frame));
    }
    store.file.write(first * PAGE_SIZE, data).inspect_err(|_| {
        let mut slots = SLOTS.lock();
        (first..first + taken).for_each(|slot| slots.give_back(slot));
    })?;
    AWAY.fetch_add(count, Ordering::Relaxed);
    Ok((first, count))
}

/// Brings a page to a frame. Its place is still taken.
pub(super) fn fetch(slot: u64, frame: u64) -> Result<(), Status> {
    let guard = FILE.lock();
    let store = guard.as_ref().ok_or(Status::IN_PAGE_ERROR)?;
    store
        .file
        .read(slot * PAGE_SIZE, page(frame))
        .map_err(|_| Status::IN_PAGE_ERROR)?;
    BACK.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

pub(super) fn forget(slot: u64) {
    SLOTS.lock().give_back(slot);
}

fn page(frame: u64) -> &'static mut [u8] {
    // SAFETY: the callers only give frames that nobody else is using at that moment.
    unsafe { slice::from_raw_parts_mut(phys_to_virt(frame), PAGE_SIZE as usize) }
}

fn key() -> usize {
    &raw const IS_FULL as usize
}

fn is_short() -> bool {
    frames::stats().0 < FEW && has_room()
}

fn wants_to_grow() -> bool {
    let most = MOST.load(Ordering::Relaxed);
    let slots = SLOTS.lock();
    !IS_FULL.load(Ordering::Relaxed) && slots.count < most && slots.free < STEP / 2
}

/// Notifies the thread if memory is running out.
pub(super) fn hurry() {
    if frames::stats().0 < FEW && MOST.load(Ordering::Relaxed) > 0 {
        scheduler::wake(key());
    }
}

/// Prepares the page file. Without it everything works the same, but with less memory.
pub fn init() {
    let start = || {
        if let Err(error) = prepare() {
            println!("Archivo de paginación: no hay ({:#x})", error.0);
            return;
        }
        keep_room();
    };
    if scheduler::spawn("paginación", scheduler::NORMAL + 1, start).is_err() {
        println!("Archivo de paginación: no hay memoria");
    }
}

fn prepare() -> Result<(), Status> {
    /// So as not to fill the disk of the user.
    const PART: u64 = 4;
    /// What fits in a file.
    const LARGEST: u64 = (4 << 30) / PAGE_SIZE - STEP;
    let file = PageFile::create()?;
    let most = (PageFile::room()? / PAGE_SIZE / PART)
        .min(frames::stats().1 as u64)
        .min(LARGEST);
    let most = most / STEP * STEP;
    if most == 0 {
        return Err(Status::DISK_FULL);
    }
    *FILE.lock() = Some(Store {
        file,
        buffer: alloc::vec![0; TOGETHER * PAGE_SIZE as usize],
    });
    // Asking for it later, when memory is short, might be too late.
    SLOTS.lock().used = alloc::vec![0; (most as usize).div_ceil(64)];
    IS_FULL.store(false, Ordering::Relaxed);
    MOST.store(most, Ordering::Relaxed);
    Ok(())
}

fn grow() {
    let count = SLOTS.lock().count + STEP;
    let result = match FILE.lock().as_mut() {
        Some(store) => store.file.grow(count * PAGE_SIZE),
        None => return,
    };
    match result {
        Ok(()) => {
            let mut slots = SLOTS.lock();
            slots.count = count;
            slots.free += STEP;
        }
        // The disk has filled up.
        Err(_) => IS_FULL.store(true, Ordering::Relaxed),
    }
}

/// Keeps some memory free, so that whoever asks for it does not have to wait for the disk.
fn keep_room() -> ! {
    /// Pages that are taken from each process before going on to the next one.
    const SHARE: usize = 2 * TOGETHER;
    const PAUSE_MS: u64 = 50;
    let mut turn = 0;
    loop {
        scheduler::block_while(key(), || !is_short() && !wants_to_grow());
        while wants_to_grow() {
            grow();
        }
        while frames::stats().0 < ENOUGH && has_room() {
            let all = process::all();
            let mut sent = 0;
            for at in 0..all.len() {
                if frames::stats().0 >= ENOUGH {
                    break;
                }
                // If someone is using it, it may be waiting for this thread.
                if let Some(space) = all[(turn + at) % all.len()].space.try_lock() {
                    sent += space.send_away(SHARE);
                }
            }
            turn = turn.wrapping_add(1);
            while wants_to_grow() {
                grow();
            }
            if sent == 0 {
                scheduler::sleep_ms(PAUSE_MS);
            }
        }
    }
}

/// Pages that have gone to the file since boot, and those that have come back.
pub fn traffic() -> (usize, usize) {
    (AWAY.load(Ordering::Relaxed), BACK.load(Ordering::Relaxed))
}
