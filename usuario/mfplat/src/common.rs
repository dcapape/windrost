//! What all the parts need.

pub use std::ffi::c_void;
pub use std::sync::{Arc, Condvar, Mutex, MutexGuard};
pub use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, E_UNEXPECTED, RECT, S_FALSE, SIZE,
};
pub use windows::Win32::Media::MediaFoundation::*;
pub use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
pub use windows::core::{
    BOOL, Error, GUID, HRESULT, IUnknown, Interface, OutRef, PCWSTR, PWSTR, Ref, Result, implement,
};

use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Units of a hundred nanoseconds in a second.
pub const SECOND: i64 = 10_000_000;

pub fn fail<T>(code: HRESULT) -> Result<T> {
    Err(Error::from_hresult(code))
}

/// What an exported function answers.
pub fn answer(result: Result<()>) -> HRESULT {
    match result {
        Ok(()) => HRESULT(0),
        Err(error) => error.code(),
    }
}

/// Runs a function of ours without letting an error of the program's end it.
pub fn guard(work: impl FnOnce() -> Result<()>) -> HRESULT {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    answer(result.unwrap_or(fail(E_UNEXPECTED)))
}

/// A lock that does not care if another thread broke while it had it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// What goes from one thread to another. COM objects do not say whether they can; those of Media
/// Foundation have to be able to.
#[derive(Clone)]
pub struct Free<T>(pub T);

// SAFETY: see above.
unsafe impl<T> Send for Free<T> {}
// SAFETY: the same.
unsafe impl<T> Sync for Free<T> {}

/// Leaves an object where the caller wants it.
pub unsafe fn give<T: Interface>(target: *mut *mut c_void, object: T) -> Result<()> {
    if target.is_null() {
        return fail(E_POINTER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = object.into_raw() };
    Ok(())
}

/// The same with the interface asked for.
pub unsafe fn give_as(
    target: *mut *mut c_void,
    object: &impl Interface,
    id: *const GUID,
) -> Result<()> {
    if target.is_null() || id.is_null() {
        return fail(E_POINTER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = std::ptr::null_mut();
        object.query(id, target).ok()
    }
}

pub unsafe fn put<T>(target: *mut T, value: T) {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { target.write(value) };
    }
}

/// Memory that the program will release with `CoTaskMemFree`.
pub fn allocate<T: Copy>(data: &[T]) -> Result<*mut T> {
    // SAFETY: what is copied fits in what was asked for.
    unsafe {
        let memory = CoTaskMemAlloc(size_of_val(data).max(1)) as *mut T;
        if memory.is_null() {
            return fail(E_OUTOFMEMORY);
        }
        memory.copy_from_nonoverlapping(data.as_ptr(), data.len());
        Ok(memory)
    }
}

pub fn allocate_text(text: &str) -> Result<PWSTR> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    allocate(&text).map(PWSTR)
}

pub unsafe fn free(memory: *const c_void) {
    // SAFETY: the caller guarantees it.
    unsafe { CoTaskMemFree(Some(memory)) };
}

pub unsafe fn slice<'a, T>(data: *const T, count: usize) -> &'a [T] {
    if data.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the caller guarantees it.
    unsafe { std::slice::from_raw_parts(data, count) }
}

/// The time since the computer was turned on.
pub fn system_time() -> i64 {
    let (mut count, mut frequency) = (0, 1);
    // SAFETY: they write two numbers.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    (count as i128 * SECOND as i128 / frequency.max(1) as i128) as i64
}

/// A `PROPVARIANT` as it is in memory.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Variant {
    pub kind: u16,
    pub reserved: [u16; 3],
    pub data: [u64; 2],
}

impl Variant {
    pub const EMPTY: u16 = 0;
    pub const I4: u16 = 3;
    pub const R4: u16 = 4;
    pub const R8: u16 = 5;
    pub const UNKNOWN: u16 = 13;
    pub const UI4: u16 = 19;
    pub const I8: u16 = 20;
    pub const UI8: u16 = 21;
    pub const LPWSTR: u16 = 31;
    pub const CLSID: u16 = 72;
    pub const VECTOR_UI1: u16 = 0x1011;

    pub fn new(kind: u16, data: u64) -> Self {
        Self {
            kind,
            reserved: [0; 3],
            data: [data, 0],
        }
    }

    pub fn empty() -> Self {
        Self::new(Self::EMPTY, 0)
    }

    pub fn time(time: i64) -> Self {
        Self::new(Self::I8, time as u64)
    }

    pub unsafe fn read(from: *const PROPVARIANT) -> Self {
        if from.is_null() {
            return Self::empty();
        }
        // SAFETY: the caller guarantees it, and they measure the same.
        unsafe { *from.cast() }
    }

    /// The program is the one that will clear it.
    pub fn into_windows(self) -> PROPVARIANT {
        // SAFETY: they measure the same.
        unsafe { std::mem::transmute(self) }
    }

    pub unsafe fn write(self, target: *mut PROPVARIANT) {
        if !target.is_null() {
            // SAFETY: the caller guarantees it. What was there is not cleared.
            unsafe { target.cast::<Self>().write(self) };
        }
    }

    /// The position in one of those that say where to start.
    pub fn as_time(self) -> Option<i64> {
        match self.kind {
            Self::I8 | Self::UI8 => Some(self.data[0] as i64),
            Self::I4 => Some(self.data[0] as i32 as i64),
            Self::UI4 => Some(self.data[0] as u32 as i64),
            _ => None,
        }
    }
}

const _: () = assert!(size_of::<Variant>() == size_of::<PROPVARIANT>());

/// The GUID of the formats whose name is a number.
pub const fn format_guid(number: u32) -> GUID {
    GUID::from_values(number, 0, 0x10, [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71])
}

/// And the other way around.
pub fn format_number(guid: &GUID) -> Option<u32> {
    (format_guid(guid.data1) == *guid).then_some(guid.data1)
}
