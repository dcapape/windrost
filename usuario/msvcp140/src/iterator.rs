//! `std::istreambuf_iterator` and `std::ostreambuf_iterator`: a stream buffer as if it were a
//! list. The facets of numbers and dates read and write through them.

use crate::kind::{Int, Kind};
use crate::streambuf::{Buffer, sbumpc, sgetc, sputc};
use core::ptr;

/// `istreambuf_iterator`. Without a buffer, it is the end.
#[repr(C)]
pub struct In<K: Kind> {
    buffer: *mut Buffer<K>,
    /// Whether `value` is already the current character.
    got: bool,
    value: K::E,
}

impl<K: Kind> Clone for In<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K: Kind> Copy for In<K> {}

impl<K: Kind> In<K> {
    pub fn new(buffer: *mut Buffer<K>) -> Self {
        Self {
            buffer,
            got: buffer.is_null(),
            value: K::E::default(),
        }
    }

    unsafe fn is_end(&mut self) -> bool {
        if !self.got {
            let next = if self.buffer.is_null() {
                K::I::EOF
            } else {
                sgetc(self.buffer)
            };
            if next == K::I::EOF {
                self.buffer = ptr::null_mut();
            } else {
                self.value = K::of(next);
            }
            self.got = true;
        }
        self.buffer.is_null()
    }

    unsafe fn advance(&mut self) {
        let is_end = self.buffer.is_null() || sbumpc(self.buffer) == K::I::EOF;
        if is_end {
            self.buffer = ptr::null_mut();
        }
        self.got = is_end;
    }
}

/// What there is from one iterator to the other.
pub struct Source<K: Kind> {
    first: *mut In<K>,
    last: *mut In<K>,
}

impl<K: Kind> Source<K> {
    pub fn new(first: *mut In<K>, last: *mut In<K>) -> Self {
        Self { first, last }
    }

    /// The current character, or nothing at the end.
    pub unsafe fn peek(&mut self) -> Option<K::E> {
        let first = (*self.first).is_end();
        let last = (*self.last).is_end();
        (first != last).then(|| (*self.first).value)
    }

    pub unsafe fn is_end(&mut self) -> bool {
        self.peek().is_none()
    }

    pub unsafe fn advance(&mut self) {
        (*self.first).advance();
    }

    /// Goes past the current character if it is this one.
    pub unsafe fn accept(&mut self, elem: K::E) -> bool {
        let is_it = self.peek() == Some(elem);
        if is_it {
            self.advance();
        }
        is_it
    }

    /// Goes past all of these. Says whether there was any.
    pub unsafe fn accept_all(&mut self, elem: K::E) -> bool {
        let mut any = false;
        while self.accept(elem) {
            any = true;
        }
        any
    }

    pub unsafe fn position(&self) -> In<K> {
        *self.first
    }
}

/// `ostreambuf_iterator`.
#[repr(C)]
pub struct Out<K: Kind> {
    pub failed: bool,
    buffer: *mut Buffer<K>,
}

impl<K: Kind> Clone for Out<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K: Kind> Copy for Out<K> {}

impl<K: Kind> Out<K> {
    pub fn new(buffer: *mut Buffer<K>) -> Self {
        Self {
            failed: false,
            buffer,
        }
    }

    pub unsafe fn put(&mut self, elem: K::E) {
        if self.buffer.is_null() || sputc(self.buffer, elem) == K::I::EOF {
            self.failed = true;
        }
    }

    pub unsafe fn put_all(&mut self, text: &[K::E]) {
        for &elem in text {
            self.put(elem);
        }
    }

    pub unsafe fn fill(&mut self, elem: K::E, count: usize) {
        for _ in 0..count {
            self.put(elem);
        }
    }
}
