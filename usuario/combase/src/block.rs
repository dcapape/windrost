//! A block of memory seen as a file: one that is moved through (`IStream`) or one that is read at
//! any place (`ILockBytes`).
//!
//! In windrost the handle of a block is its address, which changes if on growing it does not fit where
//! it was. The right one is the one `GetHGlobalFromStream` gives.

use crate::object::{Object, Table, interface, method, query};
use crate::{E_INVALIDARG, S_OK};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

const SEQUENTIAL: u128 = 0x0C733A30_2A1C_11CE_ADE5_00AA0044773D;
const STREAM: u128 = interface(0xC);
const LOCK_BYTES: u128 = interface(0xA);

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const STG_E_INVALIDFUNCTION: i32 = 0x8003_0001_u32 as i32;
const STG_E_INVALIDPOINTER: i32 = 0x8003_0009_u32 as i32;
const STG_E_SEEKERROR: i32 = 0x8003_0019_u32 as i32;
const STG_E_MEDIUMFULL: i32 = 0x8003_0070_u32 as i32;

const MOVABLE: u32 = 2;
const ZEROED: u32 = 0x40;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalFree(block: u64) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalReAlloc(block: u64, size: usize, flags: u32) -> u64;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

struct Block {
    handle: u64,
    /// What has been written. The block may be larger, so as not to have to enlarge it every time,
    /// and it is adjusted when someone asks for it.
    size: usize,
    /// Whether it has to be freed at the end.
    owned: bool,
}

impl Block {
    /// With zero, makes a new one.
    unsafe fn new(handle: u64, owned: bool) -> Result<Self, i32> {
        unsafe {
            let new = match handle {
                0 => GlobalAlloc(MOVABLE, 0),
                handle => handle,
            };
            if new == 0 {
                return Err(E_OUTOFMEMORY);
            }
            let size = if handle == 0 { 0 } else { GlobalSize(new) };
            Ok(Self {
                handle: new,
                size,
                owned,
            })
        }
    }

    fn reserve(&mut self, size: usize) -> Result<(), i32> {
        // SAFETY: the block is valid while the object lives.
        let new = unsafe { GlobalReAlloc(self.handle, size, MOVABLE | ZEROED) };
        if new == 0 {
            return Err(STG_E_MEDIUMFULL);
        }
        self.handle = new;
        Ok(())
    }

    fn resize(&mut self, size: u64) -> Result<(), i32> {
        if size > u32::MAX as u64 {
            return Err(STG_E_MEDIUMFULL);
        }
        self.reserve(size as usize)?;
        self.size = size as usize;
        Ok(())
    }

    /// Leaves it with the exact size.
    fn trim(&mut self) {
        // SAFETY: as in `reserve`.
        if unsafe { GlobalSize(self.handle) } > self.size {
            // If it is not possible, there is some spare memory and that is all.
            let _ = self.reserve(self.size);
        }
    }

    unsafe fn read(&self, at: u64, target: *mut u8, size: u32) -> u32 {
        let start = at.min(self.size as u64) as usize;
        let count = (size as usize).min(self.size - start);
        unsafe {
            let data = GlobalLock(self.handle);
            if data.is_null() {
                return 0;
            }
            target.copy_from(data.add(start), count);
            GlobalUnlock(self.handle);
        }
        count as u32
    }

    unsafe fn write(&mut self, at: u64, source: *const u8, size: u32) -> Result<(), i32> {
        let end = at.checked_add(size as u64).ok_or(STG_E_MEDIUMFULL)?;
        if end > u32::MAX as u64 {
            return Err(STG_E_MEDIUMFULL);
        }
        let end = end as usize;
        if size == 0 {
            return Ok(());
        }
        unsafe {
            if end > GlobalSize(self.handle) {
                self.reserve(end.max(self.size * 2))?;
            }
            let data = GlobalLock(self.handle);
            if data.is_null() {
                return Err(E_OUTOFMEMORY);
            }
            // Whatever was skipped is left at zero.
            if at as usize > self.size {
                data.add(self.size).write_bytes(0, at as usize - self.size);
            }
            data.add(at as usize).copy_from(source, size as usize);
            GlobalUnlock(self.handle);
        }
        self.size = self.size.max(end);
        Ok(())
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        match self.owned {
            // SAFETY: nobody uses it any more.
            true => unsafe {
                GlobalFree(self.handle);
            },
            false => self.trim(),
        }
    }
}

unsafe fn tell<T>(target: *mut T, value: T) {
    if !target.is_null() {
        unsafe { target.write(value) };
    }
}

/// `STATSTG`.
#[repr(C)]
pub struct Statistics {
    pub name: *mut u16,
    pub kind: u32,
    pub size: u64,
    /// When it was changed, made and read.
    pub times: [u64; 3],
    pub mode: u32,
    pub locks: u32,
    pub class: [u8; 16],
    pub state: u32,
    pub reserved: u32,
}

impl Statistics {
    pub const EMPTY: Self = Self {
        name: ptr::null_mut(),
        kind: 0,
        size: 0,
        times: [0; 3],
        mode: 0,
        locks: 0,
        class: [0; 16],
        state: 0,
        reserved: 0,
    };
}

unsafe fn describe(block: &Lock<Block>, target: *mut Statistics, kind: u32, mode: u32) -> i32 {
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        *target = Statistics {
            kind,
            size: block.lock().size as u64,
            mode,
            ..Statistics::EMPTY
        };
    }
    S_OK
}

fn status(result: Result<(), i32>) -> i32 {
    result.err().unwrap_or(S_OK)
}

// --- `IStream` ---

struct Stream {
    /// The duplicates share it.
    block: Arc<Lock<Block>>,
    /// Of each one.
    at: Lock<u64>,
}

type This = Object<Stream>;

static STREAM_TABLE: Table<14> = Table([
    stream_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    read as *const (),
    write as *const (),
    seek as *const (),
    set_size as *const (),
    copy_to as *const (),
    commit as *const (),
    revert as *const (),
    lock_region as *const (),
    lock_region as *const (),
    stat as *const (),
    duplicate as *const (),
]);

unsafe fn new_stream(handle: u64, owned: bool) -> Result<u64, i32> {
    let stream = Stream {
        block: Arc::new(Lock::new(unsafe { Block::new(handle, owned) }?)),
        at: Lock::new(0),
    };
    Ok(Object::create(&STREAM_TABLE, stream))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStreamOnHGlobal(
    block: u64,
    delete: i32,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let (stream, status) = match unsafe { new_stream(block, delete != 0) } {
        Ok(stream) => (stream, S_OK),
        Err(status) => (0, status),
    };
    unsafe { *target = stream };
    status
}

/// Is it an object from here? It is known by its table.
unsafe fn is_own<const N: usize>(object: u64, table: &'static Table<N>) -> bool {
    object != 0 && unsafe { *(object as *const u64) } == &raw const *table as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHGlobalFromStream(stream: u64, target: *mut u64) -> i32 {
    unsafe {
        if target.is_null() || !is_own(stream, &STREAM_TABLE) {
            return E_INVALIDARG;
        }
        let mut block = This::at(stream).data.block.lock();
        block.trim();
        *target = block.handle;
    }
    S_OK
}

unsafe extern "system" fn stream_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SEQUENTIAL, STREAM]) }
}

unsafe extern "system" fn read(this: u64, target: *mut u8, size: u32, done: *mut u32) -> i32 {
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let stream = &This::at(this).data;
        let (block, mut at) = (stream.block.lock(), stream.at.lock());
        let count = block.read(*at, target, size);
        *at += count as u64;
        tell(done, count);
    }
    S_OK
}

unsafe extern "system" fn write(this: u64, source: *const u8, size: u32, done: *mut u32) -> i32 {
    if source.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let stream = &This::at(this).data;
        let (mut block, mut at) = (stream.block.lock(), stream.at.lock());
        let result = block.write(*at, source, size);
        let count = if result.is_ok() { size } else { 0 };
        *at += count as u64;
        tell(done, count);
        status(result)
    }
}

unsafe extern "system" fn seek(this: u64, distance: i64, from: u32, new: *mut u64) -> i32 {
    let stream = unsafe { &This::at(this).data };
    let length = stream.block.lock().size as u64;
    let mut at = stream.at.lock();
    let start = match from {
        0 => 0,
        1 => *at,
        2 => length,
        _ => u64::MAX,
    };
    // If it is not possible, it stays where it was, and that is also reported.
    let wanted = start.checked_add_signed(distance);
    let wanted = wanted.filter(|_| from <= 2);
    *at = wanted.unwrap_or(*at);
    unsafe { tell(new, *at) };
    match wanted {
        Some(_) => S_OK,
        None => STG_E_SEEKERROR,
    }
}

unsafe extern "system" fn set_size(this: u64, size: u64) -> i32 {
    status(unsafe { &This::at(this).data }.block.lock().resize(size))
}

unsafe extern "system" fn copy_to(
    this: u64,
    target: u64,
    size: u64,
    taken: *mut u64,
    given: *mut u64,
) -> i32 {
    type Write = unsafe extern "system" fn(u64, *const u8, u32, *mut u32) -> i32;
    if target == 0 {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        // It is copied first, and the locks are released: the destination may be a duplicate of it.
        let part = {
            let stream = &This::at(this).data;
            let (block, mut at) = (stream.block.lock(), stream.at.lock());
            let left = (block.size as u64).saturating_sub(*at).min(size);
            let mut part = Vec::<u8>::with_capacity(left as usize);
            let count = block.read(*at, part.as_mut_ptr(), left as u32);
            part.set_len(count as usize);
            *at += count as u64;
            part
        };
        let mut done = 0;
        let write = method::<Write>(target, 4);
        let status = write(target, part.as_ptr(), part.len() as u32, &mut done);
        tell(taken, part.len() as u64);
        tell(given, done as u64);
        status
    }
}

/// There is nothing halfway.
extern "system" fn commit(_: u64, _: u32) -> i32 {
    S_OK
}

extern "system" fn revert(_: u64) -> i32 {
    S_OK
}

extern "system" fn lock_region(_: u64, _: u64, _: u64, _: u32) -> i32 {
    STG_E_INVALIDFUNCTION
}

unsafe extern "system" fn stat(this: u64, target: *mut Statistics, _: u32) -> i32 {
    const STREAM_KIND: u32 = 2;
    unsafe { describe(&This::at(this).data.block, target, STREAM_KIND, 0) }
}

/// Both see the same data, each at its own position.
unsafe extern "system" fn duplicate(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let stream = &This::at(this).data;
        let twin = Stream {
            block: stream.block.clone(),
            at: Lock::new(*stream.at.lock()),
        };
        *target = Object::create(&STREAM_TABLE, twin);
    }
    S_OK
}

// --- `ILockBytes` ---

type Bytes = Object<Lock<Block>>;

static BYTES_TABLE: Table<10> = Table([
    bytes_query as *const (),
    Bytes::add_reference as *const (),
    Bytes::release as *const (),
    bytes_read as *const (),
    bytes_write as *const (),
    revert as *const (),
    bytes_set_size as *const (),
    lock_region as *const (),
    lock_region as *const (),
    bytes_stat as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateILockBytesOnHGlobal(
    block: u64,
    delete: i32,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match Block::new(block, delete != 0) {
            Ok(block) => *target = Object::create(&BYTES_TABLE, Lock::new(block)),
            Err(status) => return status,
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHGlobalFromILockBytes(bytes: u64, target: *mut u64) -> i32 {
    unsafe {
        if target.is_null() || !is_own(bytes, &BYTES_TABLE) {
            return E_INVALIDARG;
        }
        let mut block = Bytes::at(bytes).data.lock();
        block.trim();
        *target = block.handle;
    }
    S_OK
}

unsafe extern "system" fn bytes_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[LOCK_BYTES]) }
}

unsafe extern "system" fn bytes_read(
    this: u64,
    at: u64,
    target: *mut u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let count = Bytes::at(this).data.lock().read(at, target, size);
        tell(done, count);
    }
    S_OK
}

unsafe extern "system" fn bytes_write(
    this: u64,
    at: u64,
    source: *const u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    if source.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let result = Bytes::at(this).data.lock().write(at, source, size);
        tell(done, if result.is_ok() { size } else { 0 });
        status(result)
    }
}

unsafe extern "system" fn bytes_set_size(this: u64, size: u64) -> i32 {
    status(unsafe { Bytes::at(this) }.data.lock().resize(size))
}

unsafe extern "system" fn bytes_stat(this: u64, target: *mut Statistics, _: u32) -> i32 {
    const LOCK_BYTES_KIND: u32 = 3;
    const READ_WRITE: u32 = 2;
    unsafe { describe(&Bytes::at(this).data, target, LOCK_BYTES_KIND, READ_WRITE) }
}

// --- Passing an object to another thread ---

/// An `IStream` with the object inside, ready to read it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalInterThreadInterfaceInStream(
    id: *const u8,
    object: u64,
    target: *mut u64,
) -> i32 {
    const IN_PROCESS: u32 = 3;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let status = CreateStreamOnHGlobal(0, 1, target);
        if status != S_OK {
            return status;
        }
        let stream = *target;
        let status = crate::marshal::CoMarshalInterface(stream, id, object, IN_PROCESS, 0, 0);
        if status == S_OK {
            seek(stream, 0, 0, ptr::null_mut());
        } else {
            This::release(stream);
            *target = 0;
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetInterfaceAndReleaseStream(
    stream: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe {
        let status = crate::marshal::CoUnmarshalInterface(stream, id, target);
        crate::object::release(stream);
        status
    }
}
