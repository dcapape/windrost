//! How data are passed between objects: `FORMATETC` and `STGMEDIUM`.

use crate::object::release;
use crate::{CoTaskMemFree, lazy::lazy};

pub const MEMORY: u32 = 1;
const FILE: u32 = 2;
pub const STREAM: u32 = 4;
const STORAGE: u32 = 8;
const GDI: u32 = 16;
const METAFILE: u32 = 32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeleteFileW(path: *const u16) -> i32;
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalFree(block: u64) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

lazy! { c"gdi32.dll":
    fn DeleteObject(object: u64) -> i32;
}

/// `FORMATETC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Format {
    pub format: u16,
    pub device: u64,
    pub aspect: u32,
    pub index: i32,
    pub medium: u32,
}

impl Format {
    pub const CONTENT: u32 = 1;

    /// The whole content, in a block of memory.
    pub fn new(format: u16) -> Self {
        Self {
            format,
            device: 0,
            aspect: Self::CONTENT,
            index: -1,
            medium: MEMORY,
        }
    }
}

/// `STGMEDIUM`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Medium {
    pub kind: u32,
    pub value: u64,
    /// Object that owns the data, if whoever receives them does not have to delete them.
    pub owner: u64,
}

/// New block with a copy of `data`, or zero.
pub fn new_block(data: &[u8]) -> u64 {
    const MOVABLE: u32 = 2;
    // SAFETY: exactly what has been allocated is copied.
    unsafe {
        let block = GlobalAlloc(MOVABLE, data.len());
        let target = GlobalLock(block);
        if target.is_null() {
            return 0;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        GlobalUnlock(block);
        block
    }
}

/// Copy of what is in a block.
pub unsafe fn copy_block(block: u64) -> u64 {
    unsafe {
        let data = GlobalLock(block);
        if data.is_null() {
            return 0;
        }
        let copy = new_block(core::slice::from_raw_parts(data, GlobalSize(block)));
        GlobalUnlock(block);
        copy
    }
}

pub unsafe fn free_block(block: u64) {
    unsafe { GlobalFree(block) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseStgMedium(medium: *mut Medium) {
    if medium.is_null() {
        return;
    }
    unsafe {
        let Medium { kind, value, owner } = medium.replace(Medium::default());
        match kind {
            // Objects are always released; the rest, if it does not belong to someone else.
            STREAM | STORAGE => release(value),
            FILE => {
                if owner == 0 {
                    DeleteFileW(value as *const u16);
                }
                CoTaskMemFree(value as *mut u8);
            }
            _ if owner != 0 || value == 0 => {}
            // `gdi32` has no metafiles: only their block is freed.
            MEMORY | METAFILE => free_block(value),
            GDI => {
                DeleteObject(value);
            }
            _ => {}
        }
        release(owner);
    }
}
