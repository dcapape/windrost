//! The memory that is shared with a controller: pages, and rings of messages.

use crate::memory::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use core::sync::atomic::{Ordering, fence};

/// A page, which is given back when it is no longer used.
pub struct Page(u64);

impl Page {
    /// Empty. Some controllers only reach the first four gigabytes.
    pub fn new(has_64_bits: bool) -> Result<Self, OutOfMemory> {
        let page = Self(frames::allocate()?);
        match has_64_bits || page.0 + PAGE_SIZE <= 1 << 32 {
            true => Ok(page),
            false => Err(OutOfMemory),
        }
    }

    pub fn phys(&self) -> u64 {
        self.0
    }

    fn at<T>(&self, offset: usize) -> *mut T {
        assert!(
            offset + size_of::<T>() <= PAGE_SIZE as usize && offset.is_multiple_of(align_of::<T>())
        );
        phys_to_virt(self.0 + offset as u64)
    }

    pub fn read<T: Copy>(&self, offset: usize) -> T {
        // SAFETY: it is inside the page, which is ours, and any value is valid in those that are used.
        unsafe { self.at::<T>(offset).read_volatile() }
    }

    pub fn write<T: Copy>(&self, offset: usize, value: T) {
        // SAFETY: same as `read`.
        unsafe { self.at::<T>(offset).write_volatile(value) };
    }

    pub fn copy_from(&self, offset: usize, data: &[u8]) {
        assert!(offset + data.len() <= PAGE_SIZE as usize);
        // SAFETY: it fits, and it is not the same memory.
        unsafe {
            phys_to_virt::<u8>(self.0 + offset as u64)
                .copy_from_nonoverlapping(data.as_ptr(), data.len())
        };
    }

    pub fn copy_to(&self, offset: usize, data: &mut [u8]) {
        assert!(offset + data.len() <= PAGE_SIZE as usize);
        // SAFETY: same as `copy_from`.
        unsafe {
            phys_to_virt::<u8>(self.0 + offset as u64)
                .copy_to_nonoverlapping(data.as_mut_ptr(), data.len())
        };
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: it was ours, and whoever drops it has made the controller let go of it.
        unsafe { frames::free(self.0) };
    }
}

/// Messages of sixteen bytes one after another. The last bit of each one says whether it is new, and
/// changes its meaning with each turn.
pub struct Ring {
    page: Page,
    next: usize,
    cycle: u32,
}

/// The last one leads to the first one.
const LAST: usize = PAGE_SIZE as usize / 16 - 1;

impl Ring {
    pub fn new(has_64_bits: bool) -> Result<Self, OutOfMemory> {
        Ok(Self {
            page: Page::new(has_64_bits)?,
            next: 0,
            cycle: 1,
        })
    }

    /// Where it starts, as the controller is told.
    pub fn start(&self) -> u64 {
        self.page.phys() | 1
    }

    /// Where the next message will go, in the same way.
    pub fn next(&self) -> u64 {
        self.page.phys() + self.next as u64 * 16 | u64::from(self.cycle)
    }

    pub fn push(&mut self, address: u64, status: u32, control: u32) {
        const LINK: u32 = 6 << 10;
        const NEXT_TURN: u32 = 1 << 1;
        self.put(address, status, control);
        if self.next == LAST {
            self.put(self.page.phys(), 0, LINK | NEXT_TURN);
            self.next = 0;
            self.cycle ^= 1;
        }
    }

    fn put(&mut self, address: u64, status: u32, control: u32) {
        let at = self.next * 16;
        self.page.write(at, address);
        self.page.write(at + 8, status);
        // The rest has to be there before it is seen to be new.
        fence(Ordering::SeqCst);
        self.page.write(at + 12, control | self.cycle);
        self.next += 1;
    }
}
