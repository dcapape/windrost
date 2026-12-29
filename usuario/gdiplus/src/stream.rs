//! Reading and writing files and streams (`IStream`).

use crate::{Failure, Result};
use alloc::vec::Vec;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, length: u32, done: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, length: u32, done: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

const NONE: u64 = u64::MAX;
/// What is read or written at a time.
const PIECE: usize = 1 << 20;

pub unsafe fn read_file(path: *const u16) -> Result<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    if path.is_null() {
        return Err(Failure::InvalidParameter);
    }
    unsafe {
        let file = CreateFileW(
            path,
            GENERIC_READ,
            SHARE_ALL,
            ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        );
        if file == NONE {
            return Err(Failure::FileNotFound);
        }
        let mut size = 0;
        GetFileSizeEx(file, &mut size);
        let read = |target: *mut u8, room: usize| {
            let mut done = 0;
            let is_right = ReadFile(file, target, room as u32, &mut done, 0) != 0;
            is_right.then_some(done as usize)
        };
        let data = read_all(size.max(0) as usize, read);
        CloseHandle(file);
        data
    }
}

/// Reads pieces until nothing is left. They are expected to be `size` bytes.
fn read_all(size: usize, mut read: impl FnMut(*mut u8, usize) -> Option<usize>) -> Result<Vec<u8>> {
    let mut data: Vec<u8> = Vec::new();
    // One more, so that the last read sees that it has ended.
    let reserved = data.try_reserve_exact(size + 1);
    reserved.map_err(|_| Failure::OutOfMemory)?;
    loop {
        if data.len() == data.capacity() {
            let more = data.try_reserve(PIECE);
            more.map_err(|_| Failure::OutOfMemory)?;
        }
        let room = (data.capacity() - data.len()).min(PIECE);
        // SAFETY: it is written into the reserved space, and only what is written is counted.
        unsafe {
            let done = read(data.as_mut_ptr().add(data.len()), room).ok_or(Failure::Win32)?;
            if done == 0 {
                return Ok(data);
            }
            data.set_len(data.len() + done.min(room));
        }
    }
}

pub unsafe fn write_file(path: *const u16, data: &[u8]) -> Result {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    if path.is_null() {
        return Err(Failure::InvalidParameter);
    }
    unsafe {
        let file = CreateFileW(path, GENERIC_WRITE, 0, ptr::null(), CREATE_ALWAYS, 0, 0);
        if file == NONE {
            return Err(Failure::Win32);
        }
        let is_right = data.chunks(PIECE).all(|piece| {
            let (length, mut done) = (piece.len() as u32, 0);
            WriteFile(file, piece.as_ptr(), length, &mut done, 0) != 0 && done == length
        });
        CloseHandle(file);
        if is_right {
            Ok(())
        } else {
            Err(Failure::Win32)
        }
    }
}

/// `IStream`, with the functions that are used.
#[repr(C)]
pub struct Stream {
    table: *const Table,
}

#[repr(C)]
struct Table {
    query: u64,
    /// `AddRef` and `Release`.
    hold: unsafe extern "system" fn(*mut Stream) -> u32,
    release: unsafe extern "system" fn(*mut Stream) -> u32,
    read: unsafe extern "system" fn(*mut Stream, *mut u8, u32, *mut u32) -> i32,
    write: unsafe extern "system" fn(*mut Stream, *const u8, u32, *mut u32) -> i32,
}

/// A stream that does not go away while it is held.
pub struct Held(pub *mut Stream);

impl Held {
    pub unsafe fn new(stream: *mut Stream) -> Result<Self> {
        unsafe {
            ((*crate::at(stream)?.table).hold)(stream);
        }
        Ok(Self(stream))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: it was held when creating this.
        unsafe { ((*(*self.0).table).release)(self.0) };
    }
}

pub unsafe fn read_stream(stream: *mut Stream) -> Result<Vec<u8>> {
    let table = unsafe { &*crate::at(stream)?.table };
    read_all(0, |target, room| {
        let mut done = 0;
        let answer = unsafe { (table.read)(stream, target, room as u32, &mut done) };
        (answer >= 0).then_some(done as usize)
    })
}

pub unsafe fn write_stream(stream: *mut Stream, data: &[u8]) -> Result {
    let table = unsafe { &*crate::at(stream)?.table };
    for piece in data.chunks(PIECE) {
        let (length, mut done) = (piece.len() as u32, 0);
        let answer = unsafe { (table.write)(stream, piece.as_ptr(), length, &mut done) };
        if answer < 0 || done != length {
            return Err(Failure::Win32);
        }
    }
    Ok(())
}
