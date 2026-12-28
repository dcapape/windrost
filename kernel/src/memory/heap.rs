//! Kernel heap. It grows on demand.

use super::paging::{self, NO_EXECUTE, WRITE};
use super::{HEAP_BASE, PAGE_SIZE};
use crate::sync::SpinLock;
use comun::holes::{HoleList, UNIT};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;

const MAX_SIZE: usize = 1 << 30;
const GROWTH: usize = 64 * 1024;

struct Heap {
    holes: HoleList,
    size: usize,
    used: usize,
}

struct KernelHeap(SpinLock<Heap>);

#[global_allocator]
static HEAP: KernelHeap = KernelHeap(SpinLock::new(Heap {
    holes: HoleList::new(),
    size: 0,
    used: 0,
}));

/// Bytes in use and bytes mapped.
pub fn stats() -> (usize, usize) {
    let heap = HEAP.0.lock();
    (heap.used, heap.size)
}

fn rounded_size(layout: Layout) -> usize {
    layout.size().max(UNIT).next_multiple_of(UNIT)
}

// SAFETY: it returns disjoint blocks, aligned and of the requested size.
unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(UNIT);
        if layout.size() > MAX_SIZE || align > MAX_SIZE {
            return ptr::null_mut();
        }
        let size = rounded_size(layout);
        let mut heap = self.0.lock();
        let mut block = heap.holes.take(size, align);
        if block.is_null() {
            heap.grow(size + align);
            block = heap.holes.take(size, align);
        }
        if !block.is_null() {
            heap.used += size;
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let size = rounded_size(layout);
        let mut heap = self.0.lock();
        heap.used -= size;
        // SAFETY: the block came from `alloc` with this same size.
        unsafe { heap.holes.insert(block as usize, size) };
    }
}

impl Heap {
    /// Adds at least `wanted` bytes, if there is memory. If it runs out halfway, it keeps whatever
    /// it has been able to map.
    fn grow(&mut self, wanted: usize) {
        let size = wanted.max(GROWTH).next_multiple_of(PAGE_SIZE as usize);
        if self.size + size > MAX_SIZE {
            return;
        }
        let start = HEAP_BASE as usize + self.size;
        let mapped = (start..start + size)
            .step_by(PAGE_SIZE as usize)
            .take_while(|&page| {
                paging::map_new(paging::current_root(), page as u64, WRITE | NO_EXECUTE).is_ok()
            })
            .count()
            * PAGE_SIZE as usize;
        if mapped > 0 {
            self.size += mapped;
            // SAFETY: it is newly mapped memory.
            unsafe { self.holes.insert(start, mapped) };
        }
    }
}
