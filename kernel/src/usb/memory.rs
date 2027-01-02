//! The memory that is shared with a controller: pages, and rings of messages.

use crate::memory::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use alloc::vec::Vec;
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

/// Several pages in a row, which do not cross any multiple of 64 KB: what a single message can move.
pub struct Area {
    phys: u64,
    pages: usize,
}

impl Area {
    pub const MAXIMUM: usize = 0x1_0000;

    pub fn new(size: usize, has_64_bits: bool) -> Result<Self, OutOfMemory> {
        let pages = size.div_ceil(PAGE_SIZE as usize);
        let end = if has_64_bits { u64::MAX } else { 1 << 32 };
        let phys = frames::allocate_within(pages, 0..end, Self::MAXIMUM as u64)?;
        Ok(Self { phys, pages })
    }

    pub fn phys(&self) -> u64 {
        self.phys
    }

    fn check(&self, offset: usize, size: usize) {
        assert!(offset + size <= self.pages * PAGE_SIZE as usize);
    }

    pub fn read<T: Copy>(&self, offset: usize) -> T {
        self.check(offset, size_of::<T>());
        // SAFETY: it is inside, it is ours, and any value is valid in those that are used.
        unsafe { phys_to_virt::<T>(self.phys + offset as u64).read_volatile() }
    }

    /// A piece that the controller does not have now.
    pub fn piece(&mut self, offset: usize, size: usize) -> &mut [u8] {
        self.check(offset, size);
        // SAFETY: it is inside, and it is ours.
        unsafe { core::slice::from_raw_parts_mut(phys_to_virt(self.phys + offset as u64), size) }
    }
}

impl Drop for Area {
    fn drop(&mut self) {
        // SAFETY: as in `Page`.
        unsafe { frames::free_together(self.phys, self.pages) };
    }
}

/// Messages of sixteen bytes one after another. The last bit of each one says whether it is new, and
/// changes its meaning with each turn.
pub struct Ring {
    pages: Vec<Page>,
    next: usize,
    cycle: u32,
}

/// Those of each page. The last one leads to the next page, or to the first one.
const IN_EACH: usize = PAGE_SIZE as usize / 16;

impl Ring {
    pub fn new(has_64_bits: bool) -> Result<Self, OutOfMemory> {
        Self::long(1, has_64_bits)
    }

    pub fn long(pages: usize, has_64_bits: bool) -> Result<Self, OutOfMemory> {
        let pages: Result<_, _> = (0..pages).map(|_| Page::new(has_64_bits)).collect();
        Ok(Self {
            pages: pages?,
            next: 0,
            cycle: 1,
        })
    }

    /// Where it starts, as the controller is told.
    pub fn start(&self) -> u64 {
        self.pages[0].phys() | 1
    }

    /// Where the next message will go, in the same way.
    pub fn next(&self) -> u64 {
        let page = &self.pages[self.next / IN_EACH];
        page.phys() + (self.next % IN_EACH) as u64 * 16 | u64::from(self.cycle)
    }

    pub fn push(&mut self, address: u64, status: u32, control: u32) {
        const LINK: u32 = 6 << 10;
        const NEXT_TURN: u32 = 1 << 1;
        self.put(address, status, control);
        if self.next % IN_EACH == IN_EACH - 1 {
            match self.pages.get(self.next / IN_EACH + 1) {
                Some(page) => self.put(page.phys(), 0, LINK),
                None => {
                    self.put(self.pages[0].phys(), 0, LINK | NEXT_TURN);
                    self.next = 0;
                    self.cycle ^= 1;
                }
            }
        }
    }

    fn put(&mut self, address: u64, status: u32, control: u32) {
        let page = &self.pages[self.next / IN_EACH];
        let at = self.next % IN_EACH * 16;
        page.write(at, address);
        page.write(at + 8, status);
        // The rest has to be there before it is seen to be new.
        fence(Ordering::SeqCst);
        page.write(at + 12, control | self.cycle);
        self.next += 1;
    }
}
