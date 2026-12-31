//! List of memory holes sorted by address, which merges neighbors on free. It is the basis of the
//! kernel heap and of the process heap.

use core::ptr;

/// Minimum size and alignment: a `Hole` fits in any hole.
pub const UNIT: usize = 16;

#[repr(C, align(16))]
struct Hole {
    size: usize,
    next: *mut Hole,
}

pub struct HoleList {
    first: *mut Hole,
}

// SAFETY: the list owns its holes; `&mut` gives exclusive access.
unsafe impl Send for HoleList {}

impl HoleList {
    pub const fn new() -> Self {
        Self {
            first: ptr::null_mut(),
        }
    }

    /// Takes a block from the first hole where it fits, or returns a null pointer. `size` must be a
    /// multiple of `UNIT` and `align` a power of two no smaller than it. Whatever is left over
    /// before and after is a multiple of `UNIT`, so it can always become a hole again.
    pub fn take(&mut self, size: usize, align: usize) -> *mut u8 {
        let mut link = &raw mut self.first;
        // SAFETY: the holes are valid memory that nobody else uses (see `insert`).
        unsafe {
            while !(*link).is_null() {
                let hole = *link;
                let start = hole as usize;
                let end = start + (*hole).size;
                let block = start.next_multiple_of(align);
                if block + size > end {
                    link = &raw mut (*hole).next;
                    continue;
                }
                let mut next = (*hole).next;
                if block + size < end {
                    let tail = (block + size) as *mut Hole;
                    tail.write(Hole {
                        size: end - (block + size),
                        next,
                    });
                    next = tail;
                }
                if block > start {
                    hole.write(Hole {
                        size: block - start,
                        next,
                    });
                } else {
                    *link = next;
                }
                return block as *mut u8;
            }
        }
        ptr::null_mut()
    }

    /// Where each one starts and how much it takes.
    pub fn each(&self) -> impl Iterator<Item = (usize, usize)> {
        let mut next = self.first;
        core::iter::from_fn(move || {
            // SAFETY: the holes are valid memory that nobody else uses.
            let hole = unsafe { next.as_ref() }?;
            let start = next as usize;
            next = hole.next;
            Some((start, hole.size))
        })
    }

    /// Adds a hole and merges it with its neighbors.
    ///
    /// # Safety
    /// The range must be valid memory that nobody uses, with start and size multiples of `UNIT`.
    pub unsafe fn insert(&mut self, start: usize, mut size: usize) {
        let mut previous: *mut Hole = ptr::null_mut();
        let mut next = self.first;
        // SAFETY: the caller guarantees it.
        unsafe {
            while !next.is_null() && (next as usize) < start {
                previous = next;
                next = (*next).next;
            }
            assert!(
                next.is_null() || start + size <= next as usize,
                "bloque liberado dos veces"
            );
            if !next.is_null() && start + size == next as usize {
                size += (*next).size;
                next = (*next).next;
            }
            if previous.is_null() {
                self.first = start as *mut Hole;
            } else {
                let previous_end = previous as usize + (*previous).size;
                assert!(previous_end <= start, "bloque liberado dos veces");
                if previous_end == start {
                    (*previous).size += size;
                    (*previous).next = next;
                    return;
                }
                (*previous).next = start as *mut Hole;
            }
            (start as *mut Hole).write(Hole { size, next });
        }
    }
}

impl Default for HoleList {
    fn default() -> Self {
        Self::new()
    }
}
