//! `std::basic_string`, with the shape the programs know: 16 bytes for short texts or for the
//! address of the long ones, the length and the capacity.

use crate::crt::free;
use crate::kind::Elem;
use crate::throw::{allocate, length_error};
use core::{ptr, slice};

#[repr(C)]
pub struct Text<E: Elem> {
    store: Store<E>,
    length: usize,
    capacity: usize,
}

#[repr(C)]
union Store<E: Elem> {
    short: [u8; 16],
    long: *mut E,
}

/// From this size on, blocks are aligned to 32 bytes and keep the original address before them.
const BIG: usize = 4096;
const BIG_ALIGNMENT: usize = 32;

fn allocate_text(bytes: usize) -> *mut u8 {
    if bytes < BIG {
        return allocate(bytes);
    }
    let block = allocate(bytes + BIG_ALIGNMENT - 1 + 8);
    // SAFETY: there is room for the address and to align.
    unsafe {
        let start = block.add(8);
        let aligned = start.add(start.align_offset(BIG_ALIGNMENT));
        aligned.cast::<*mut u8>().sub(1).write(block);
        aligned
    }
}

unsafe fn free_text(block: *mut u8, bytes: usize) {
    unsafe {
        let block = if bytes < BIG {
            block
        } else {
            block.cast::<*mut u8>().sub(1).read()
        };
        free(block);
    }
}

impl<E: Elem> Text<E> {
    /// What fits without allocating, besides the final zero.
    const SHORT: usize = 16 / size_of::<E>() - 1;

    pub const fn new() -> Self {
        Self {
            store: Store { short: [0; 16] },
            length: 0,
            capacity: Self::SHORT,
        }
    }

    pub fn from(text: &[E]) -> Self {
        let mut new = Self::new();
        new.append(text);
        new
    }

    pub fn pointer(&self) -> *mut E {
        if self.capacity > Self::SHORT {
            // SAFETY: with that capacity, the address is what is stored.
            unsafe { self.store.long }
        } else {
            (&raw const self.store).cast_mut().cast()
        }
    }

    pub fn length(&self) -> usize {
        self.length
    }

    pub fn slice(&self) -> &[E] {
        // SAFETY: it always has that many characters.
        unsafe { slice::from_raw_parts(self.pointer(), self.length) }
    }

    pub fn slice_mut(&mut self) -> &mut [E] {
        // SAFETY: as above, and `self` is exclusive.
        unsafe { slice::from_raw_parts_mut(self.pointer(), self.length) }
    }

    /// Makes room for `length` characters.
    pub fn reserve(&mut self, length: usize) {
        if length <= self.capacity {
            return;
        }
        let max = isize::MAX as usize / size_of::<E>() - 1;
        if length > max {
            length_error(c"string too long");
        }
        let mask = 16 / size_of::<E>() - 1;
        let capacity = (length | mask)
            .max(self.capacity + self.capacity / 2)
            .min(max);
        let block = allocate_text((capacity + 1) * size_of::<E>()).cast::<E>();
        // SAFETY: the new block is larger than what there is.
        unsafe {
            ptr::copy_nonoverlapping(self.pointer(), block, self.length + 1);
            self.release();
        }
        self.store.long = block;
        self.capacity = capacity;
    }

    unsafe fn release(&mut self) {
        if self.capacity > Self::SHORT {
            unsafe { free_text(self.pointer().cast(), (self.capacity + 1) * size_of::<E>()) };
        }
    }

    pub fn append(&mut self, text: &[E]) {
        self.reserve(self.length + text.len());
        // SAFETY: there is room, and a text cannot be part of `self`, which is exclusive.
        unsafe {
            let end = self.pointer().add(self.length);
            ptr::copy_nonoverlapping(text.as_ptr(), end, text.len());
        }
        self.set_length(self.length + text.len());
    }

    pub fn push(&mut self, elem: E) {
        self.append(&[elem]);
    }

    pub fn repeat(&mut self, count: usize, elem: E) {
        self.insert(self.length, count, elem);
    }

    /// Puts `count` times a character at `position`.
    pub fn insert(&mut self, position: usize, count: usize, elem: E) {
        self.reserve(self.length.saturating_add(count));
        // SAFETY: there is room for everything.
        unsafe {
            let start = self.pointer().add(position);
            ptr::copy(start, start.add(count), self.length - position);
            slice::from_raw_parts_mut(start, count).fill(elem);
        }
        self.set_length(self.length + count);
    }

    /// Takes away the first characters.
    pub fn skip(&mut self, count: usize) {
        let length = self.length;
        self.slice_mut().copy_within(count.min(length).., 0);
        self.set_length(length - count.min(length));
    }

    /// Only less than the capacity.
    pub fn set_length(&mut self, length: usize) {
        self.length = length;
        // SAFETY: the final zero always fits.
        unsafe { self.pointer().add(length).write(E::default()) };
    }

    pub fn clear(&mut self) {
        self.set_length(0);
    }
}

impl<E: Elem> Drop for Text<E> {
    fn drop(&mut self) {
        // SAFETY: nobody uses it any more.
        unsafe { self.release() };
    }
}
