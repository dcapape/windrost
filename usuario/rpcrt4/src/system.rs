//! What is used of the system, and what is missing from Rust without its standard library: threads,
//! events and a place for each thread.

use crate::error;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::*};

pub type Result<T = ()> = core::result::Result<T, i32>;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CloseHandle(handle: u64) -> i32;
    pub fn GetLastError() -> u32;
    pub fn Sleep(ms: u32);
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        parameter: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn CreateEventW(security: u64, is_manual: i32, is_set: i32, name: u64) -> u64;
    fn SetEvent(event: u64) -> i32;
    fn ResetEvent(event: u64) -> i32;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn TlsAlloc() -> u32;
    fn TlsGetValue(slot: u32) -> u64;
    fn TlsSetValue(slot: u32, value: u64) -> i32;
    fn LoadLibraryA(name: *const u8) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn ProcessPrng(target: *mut u8, size: usize) -> i32;
}

type Work = Box<dyn FnOnce() + Send>;

unsafe extern "system" fn run(work: u64) -> u32 {
    // SAFETY: it is what `spawn` has left, and nobody else takes it.
    let work = unsafe { Box::from_raw(work as *mut Work) };
    work();
    0
}

/// Does something in another thread.
pub fn spawn(work: impl FnOnce() + Send + 'static) -> Result {
    let work: Box<Work> = Box::new(Box::new(work));
    let work = Box::into_raw(work);
    // SAFETY: the thread takes what it is given.
    unsafe {
        let thread = CreateThread(0, 0, run, work as u64, 0, core::ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(work));
            return Err(error::OUT_OF_THREADS);
        }
        CloseHandle(thread);
    }
    Ok(())
}

/// It stays set until somebody resets it.
pub struct Event(u64);

impl Event {
    pub fn new() -> Self {
        // SAFETY: it has no name nor security.
        Self(unsafe { CreateEventW(0, 1, 0, 0) })
    }

    pub fn set(&self) {
        // SAFETY: it is an event, which lasts as long as this.
        unsafe { SetEvent(self.0) };
    }

    pub fn reset(&self) {
        // SAFETY: the same.
        unsafe { ResetEvent(self.0) };
    }

    pub fn wait(&self) {
        const FOREVER: u32 = u32::MAX;
        // SAFETY: the same.
        unsafe { WaitForSingleObject(self.0, FOREVER) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { CloseHandle(self.0) };
    }
}

/// A value of each thread.
pub struct Local(AtomicU32);

impl Local {
    const NONE: u32 = u32::MAX;

    pub const fn new() -> Self {
        Self(AtomicU32::new(Self::NONE))
    }

    fn slot(&self) -> u32 {
        let known = self.0.load(Acquire);
        if known != Self::NONE {
            return known;
        }
        // SAFETY: it has no requirements. If two threads get here at once, one slot is wasted.
        let new = unsafe { TlsAlloc() };
        match self.0.compare_exchange(Self::NONE, new, AcqRel, Acquire) {
            Ok(_) => new,
            Err(first) => first,
        }
    }

    pub fn get(&self) -> u64 {
        // SAFETY: the slot exists.
        unsafe { TlsGetValue(self.slot()) }
    }

    /// Gives what there was.
    pub fn replace(&self, value: u64) -> u64 {
        let before = self.get();
        // SAFETY: the slot exists.
        unsafe { TlsSetValue(self.slot(), value) };
        before
    }
}

/// A function of a library that is only loaded if it is needed. Both names end in a null.
pub fn function(library: &str, name: &str) -> Option<u64> {
    debug_assert!(library.ends_with('\0') && name.ends_with('\0'));
    // SAFETY: both names end in a null.
    unsafe {
        let library = LoadLibraryA(library.as_ptr());
        match GetProcAddress(library, name.as_ptr()) {
            0 => None,
            found => Some(found),
        }
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // SAFETY: that is its size.
    unsafe { ProcessPrng(bytes.as_mut_ptr(), N) };
    bytes
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
