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
use crate::{process, scheduler};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;
use core::slice;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// The most that is moved at a time.
pub const TOGETHER: usize = 32;
/// The thread starts sending pages away with fewer free frames than this, and stops with `ENOUGH`.
const FEW: usize = 4 * frames::KERNEL_RESERVE;
pub(super) const ENOUGH: usize = 6 * frames::KERNEL_RESERVE;
/// The file grows by this much, in pages, when less than half of that is left.
const STEP: u64 = 64 * PER_MIB;
const PER_MIB: u64 = (1 << 20) / PAGE_SIZE;

struct Store {
    file: PageFile,
    path: String,
    /// To write several pages at once. There is no memory to ask for when it is needed.
    buffer: Vec<u8>,
}

static FILE: Mutex<Option<Store>> = Mutex::new(None);

/// Which pages of the file are in use.
struct Slots {
    used: Vec<u64>,
    count: u64,
    free: u64,
    /// The most that have been in use at once.
    peak: u64,
    /// Where to start looking.
    next: u64,
}

static SLOTS: SpinLock<Slots> = SpinLock::new(Slots {
    used: Vec::new(),
    count: 0,
    free: 0,
    peak: 0,
    next: 0,
});

/// The pages that the file has from the beginning, and the most that it will have.
static SMALLEST: AtomicU64 = AtomicU64::new(0);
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
        self.peak = self.peak.max(self.count - self.free);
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
    let is_short = slots.count < SMALLEST.load(Ordering::Relaxed) || slots.free < STEP / 2;
    !IS_FULL.load(Ordering::Relaxed) && slots.count < most && is_short
}

/// Notifies the thread if memory is running out.
pub(super) fn hurry() {
    if frames::stats().0 < FEW && MOST.load(Ordering::Relaxed) > 0 {
        scheduler::wake(key());
    }
}

/// The size of the page file, in pages.
struct Size {
    smallest: u64,
    largest: u64,
}

impl Size {
    /// What fits in a file, whole megabytes.
    const LIMIT: u64 = (4 << 30) / PAGE_SIZE - PER_MIB;

    /// It starts small and grows if needed, without filling the disk of the user.
    fn chosen_by_the_system(room: u64) -> Self {
        const PART: u64 = 4;
        let largest = (room / PART).min(frames::stats().1 as u64).min(Self::LIMIT);
        Self {
            smallest: STEP.min(largest),
            largest: largest / PER_MIB * PER_MIB,
        }
    }
}

/// Uses that file from now on, with a size in bytes between those two. With two zeros, the system
/// chooses them. If there is already one it can only grow, as in Windows.
pub fn create(path: &str, smallest: u64, largest: u64) -> Result<(), Status> {
    static CREATING: Mutex<()> = Mutex::new(());
    /// That of Windows.
    const LEAST: u64 = 16 * PER_MIB;
    let _only_one = CREATING.lock();
    let is_automatic = (smallest, largest) == (0, 0);
    let mut wanted = Size {
        smallest: smallest / PAGE_SIZE / PER_MIB * PER_MIB,
        largest: largest / PAGE_SIZE / PER_MIB * PER_MIB,
    };
    if !is_automatic && !(LEAST..=wanted.largest).contains(&wanted.smallest) {
        return Err(Status::INVALID_PARAMETER);
    }
    wanted.largest = wanted.largest.min(Size::LIMIT);
    wanted.smallest = wanted.smallest.min(wanted.largest);
    let mut guard = FILE.lock();
    if let Some(store) = guard.as_ref() {
        let is_same = store.path.eq_ignore_ascii_case(path);
        if !is_same || is_automatic || wanted.largest < MOST.load(Ordering::Relaxed) {
            return Err(Status::INVALID_PARAMETER);
        }
    } else {
        let file = PageFile::create(path)?;
        let room = PageFile::room()? / PAGE_SIZE;
        if is_automatic {
            wanted = Size::chosen_by_the_system(room);
        }
        if wanted.smallest < LEAST || wanted.smallest > room {
            return Err(Status::DISK_FULL);
        }
        // Asking for it later, when memory is short, might be too late.
        let used = alloc::vec![0; (Size::LIMIT as usize).div_ceil(64)];
        SLOTS.lock().used = used;
        *guard = Some(Store {
            file,
            path: path.into(),
            buffer: alloc::vec![0; TOGETHER * PAGE_SIZE as usize],
        });
        scheduler::spawn("paginación", scheduler::NORMAL + 1, || keep_room())
            .map_err(|_| Status::NO_MEMORY)?;
    }
    drop(guard);
    SMALLEST.store(wanted.smallest, Ordering::Relaxed);
    MOST.store(wanted.largest, Ordering::Relaxed);
    IS_FULL.store(false, Ordering::Relaxed);
    scheduler::wake(key());
    Ok(())
}

/// How it is, with the sizes in pages.
pub struct State {
    pub path: String,
    pub total: u64,
    pub used: u64,
    pub peak: u64,
}

pub fn state() -> Option<State> {
    let path = FILE.lock().as_ref()?.path.clone();
    let slots = SLOTS.lock();
    Some(State {
        path,
        total: slots.count,
        used: slots.count - slots.free,
        peak: slots.peak,
    })
}

fn grow() {
    let before = SLOTS.lock().count;
    let next = match SMALLEST.load(Ordering::Relaxed) {
        smallest if before < smallest => smallest.min(before + STEP),
        _ => before + STEP,
    };
    let count = next.min(MOST.load(Ordering::Relaxed)).max(before);
    let result = match FILE.lock().as_mut() {
        Some(store) => store.file.grow(count * PAGE_SIZE),
        None => return,
    };
    match result {
        Ok(()) => {
            let mut slots = SLOTS.lock();
            slots.count = count;
            slots.free += count - before;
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
