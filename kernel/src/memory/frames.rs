//! Physical memory frames of 4 KiB: one bit per frame, set if it is in use.

use super::{OutOfMemory, PAGE_SIZE, phys_to_virt};
use crate::fs::cache;
use crate::limine;
use crate::sync::SpinLock;
use core::ops::Range;

struct Frames {
    bitmap: &'static mut [u64],
    free: usize,
    total: usize,
    /// Word of the map at which to start searching.
    hint: usize,
}

static FRAMES: SpinLock<Frames> = SpinLock::new(Frames {
    bitmap: &mut [],
    free: 0,
    total: 0,
    hint: 0,
});

/// # Safety
/// Only once; the memory that Limine marks as usable must be unused.
pub(super) unsafe fn init() {
    let usable = || limine::memory_map().filter(|r| r.kind == limine::MEMORY_USABLE);
    // Also the files of the ISO, which are freed later (see `reclaim`).
    let end = limine::memory_map()
        .filter(|r| matches!(r.kind, limine::MEMORY_USABLE | limine::MEMORY_MODULES))
        .map(|r| r.base + r.length)
        .max()
        .expect("no hay memoria utilizable");
    let words = (end / PAGE_SIZE).div_ceil(64) as usize;
    let bitmap_size = (words as u64 * 8).next_multiple_of(PAGE_SIZE);
    // Address 0 is avoided: its pointer would be indistinguishable from a null one.
    let place = usable()
        .find(|r| r.base != 0 && r.length >= bitmap_size)
        .expect("no hay sitio para el mapa de marcos")
        .base;

    // SAFETY: the region is usable, the map fits in it and it is marked as in use below.
    let bitmap = unsafe {
        let pointer = phys_to_virt::<u64>(place);
        pointer.write_bytes(0xFF, words);
        core::slice::from_raw_parts_mut(pointer, words)
    };

    let mut frames = FRAMES.lock();
    frames.bitmap = bitmap;
    for region in usable() {
        for phys in (region.base..region.base + region.length).step_by(PAGE_SIZE as usize) {
            if phys != 0 && !(place..place + bitmap_size).contains(&phys) {
                frames.release(phys);
            }
        }
    }
    frames.total = frames.free;
    frames.hint = 0;
}

impl Frames {
    fn take(&mut self) -> Option<u64> {
        let words = self.bitmap.len();
        let word = (0..words)
            .map(|i| (self.hint + i) % words)
            .find(|&w| self.bitmap[w] != u64::MAX)?;
        let bit = self.bitmap[word].trailing_ones() as usize;
        self.bitmap[word] |= 1 << bit;
        self.hint = word;
        self.free -= 1;
        Some((word * 64 + bit) as u64 * PAGE_SIZE)
    }

    /// Several in a row, between two addresses, without crossing any multiple of `boundary`.
    fn take_together(&mut self, count: usize, range: Range<u64>, boundary: u64) -> Option<u64> {
        let is_free = |frame: usize| self.bitmap[frame / 64] >> (frame % 64) & 1 == 0;
        let (mut first, mut length) = (0, 0);
        let start = range.start.div_ceil(PAGE_SIZE) as usize;
        let end = (range.end / PAGE_SIZE) as usize;
        for frame in start..end.min(self.bitmap.len() * 64) {
            if boundary != 0 && (frame as u64 * PAGE_SIZE).is_multiple_of(boundary) {
                length = 0;
            }
            if !is_free(frame) {
                length = 0;
                continue;
            }
            if length == 0 {
                first = frame;
            }
            length += 1;
            if length == count {
                for frame in first..first + count {
                    self.bitmap[frame / 64] |= 1 << (frame % 64);
                }
                self.free -= count;
                return Some(first as u64 * PAGE_SIZE);
            }
        }
        None
    }

    fn release(&mut self, phys: u64) {
        assert!(
            phys.is_multiple_of(PAGE_SIZE),
            "marco sin alinear: {phys:#x}"
        );
        let frame = (phys / PAGE_SIZE) as usize;
        let (word, mask) = (frame / 64, 1 << (frame % 64));
        assert!(
            self.bitmap[word] & mask != 0,
            "marco {phys:#x} liberado dos veces"
        );
        self.bitmap[word] &= !mask;
        self.hint = self.hint.min(word);
        self.free += 1;
    }
}

/// Allocates a frame filled with zeros and returns its physical address.
pub fn allocate() -> Result<u64, OutOfMemory> {
    /// How many are asked of the cache of the disk when there are no others.
    const BATCH: usize = 64;
    let phys = loop {
        let found = FRAMES.lock().take();
        if let Some(phys) = found {
            break phys;
        }
        if cache::give_back(BATCH) == 0 {
            return Err(OutOfMemory);
        }
    };
    // SAFETY: the frame has just been allocated and is in the direct map.
    unsafe { phys_to_virt::<u8>(phys).write_bytes(0, PAGE_SIZE as usize) };
    Ok(phys)
}

/// A frame for what can be done without, if more than `spare` are left. It is not filled with zeros.
pub fn allocate_unneeded(spare: usize) -> Option<u64> {
    let mut frames = FRAMES.lock();
    match frames.free > spare {
        true => frames.take(),
        false => None,
    }
}

/// Whether `allocate_unneeded` would give one.
pub fn is_unneeded(spare: usize) -> bool {
    FRAMES.lock().free > spare
}

/// Like `allocate`, with several frames in a row, for the devices that only take one address.
pub fn allocate_together(count: usize) -> Result<u64, OutOfMemory> {
    if count == 1 {
        return allocate();
    }
    allocate_within(count, 0..u64::MAX, 0)
}

/// The same, between two addresses and without crossing any multiple of `boundary`, if it is not zero.
pub fn allocate_within(count: usize, range: Range<u64>, boundary: u64) -> Result<u64, OutOfMemory> {
    let take = || {
        let range = range.clone();
        FRAMES.lock().take_together(count, range, boundary)
    };
    let mut found = take();
    // Those of the cache of the disk are anywhere.
    if found.is_none() && cache::give_back(usize::MAX) > 0 {
        found = take();
    }
    let phys = found.ok_or(OutOfMemory)?;
    // SAFETY: the frames have just been allocated and are in the direct map.
    unsafe { phys_to_virt::<u8>(phys).write_bytes(0, count * PAGE_SIZE as usize) };
    Ok(phys)
}

/// # Safety
/// The same as in `free`, with those of `allocate_together`.
pub unsafe fn free_together(phys: u64, count: usize) {
    for at in 0..count as u64 {
        // SAFETY: the caller guarantees it.
        unsafe { free(phys + at * PAGE_SIZE) };
    }
}

/// Frames that are not given to programs, so that the kernel does not run out.
pub const KERNEL_RESERVE: usize = 1024;

/// Like `allocate`, but only if enough are left for the kernel.
pub fn allocate_spare() -> Result<u64, OutOfMemory> {
    if stats().0 <= KERNEL_RESERVE {
        return Err(OutOfMemory);
    }
    allocate()
}

/// Adds the memory of one of the files that Limine loads.
///
/// # Safety
/// Nobody may use it again.
pub unsafe fn reclaim(module: &'static [u8]) {
    let start = module.as_ptr() as u64 - phys_to_virt::<u8>(0) as u64;
    let end = (start + module.len() as u64).next_multiple_of(PAGE_SIZE);
    // Limine puts each one at the beginning of a page.
    for phys in (start.next_multiple_of(PAGE_SIZE)..end).step_by(PAGE_SIZE as usize) {
        let mut frames = FRAMES.lock();
        frames.release(phys);
        frames.total += 1;
    }
}

/// # Safety
/// The frame must come from `allocate` and nobody may still be using it.
pub unsafe fn free(phys: u64) {
    FRAMES.lock().release(phys);
}

/// Free frames below an address, for the devices that cannot go further.
pub fn free_below(address: u64) -> usize {
    let frames = FRAMES.lock();
    let words = (address / PAGE_SIZE / 64) as usize;
    let low = frames.bitmap.iter().take(words);
    low.map(|word| word.count_zeros() as usize).sum()
}

/// Free and total frames. Those that the cache of the disk has are free: it gives them to whoever asks.
pub fn stats() -> (usize, usize) {
    let frames = FRAMES.lock();
    (frames.free + cache::held(), frames.total)
}
