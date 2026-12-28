//! An `IStream` that keeps its data in memory: that of `SHCreateMemStream`, and in `combase` that
//! of `CreateStreamOnHGlobal`. Each DLL says in its `storage.rs` where it keeps it.

use crate::object::{Object, Table, interface, method, query};
use crate::storage::Storage;
use crate::{E_NOTIMPL, S_FALSE, S_OK};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::{ptr, slice};

const SEQUENTIAL: u128 = 0x0C733A30_2A1C_11CE_ADE5_00AA0044773D;
const STREAM: u128 = interface(0xC);

const STG_E_INVALIDFUNCTION: i32 = 0x8003_0001_u32 as i32;
const STG_E_INVALIDPOINTER: i32 = 0x8003_0009_u32 as i32;
const STG_E_INVALIDPARAMETER: i32 = 0x8003_0057_u32 as i32;
const STG_E_MEDIUMFULL: i32 = 0x8003_0070_u32 as i32;

struct Stream {
    /// The duplicates share it.
    data: Arc<Lock<Storage>>,
    /// Of each one.
    at: Lock<u64>,
}

type This = Object<Stream>;

static TABLE: Table<14> = Table([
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
    describe as *const (),
    duplicate as *const (),
]);

pub fn create(data: Storage) -> u64 {
    Object::create(
        &TABLE,
        Stream {
            data: Arc::new(Lock::new(data)),
            at: Lock::new(0),
        },
    )
}

/// What is behind a stream, if it is one of these.
#[allow(dead_code)] // only `combase` uses it
pub unsafe fn storage<'a>(this: u64) -> Option<&'a Lock<Storage>> {
    // SAFETY: it is a COM object, which starts with the address of its table.
    unsafe {
        let is_own = *(this as *const u64) == &raw const TABLE as u64;
        is_own.then(|| &*This::at(this).data.data)
    }
}

unsafe extern "system" fn stream_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SEQUENTIAL, STREAM]) }
}

/// Copy of what follows, up to `size` bytes.
fn take(stream: &Stream, size: u64) -> Vec<u8> {
    let (data, mut at) = (stream.data.lock(), stream.at.lock());
    let data = data.bytes();
    let start = (*at).min(data.len() as u64) as usize;
    let end = start + size.min((data.len() - start) as u64) as usize;
    *at += (end - start) as u64;
    data[start..end].to_vec()
}

unsafe extern "system" fn read(this: u64, target: *mut u8, size: u32, done: *mut u32) -> i32 {
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    let part = take(unsafe { &This::at(this).data }, size as u64);
    unsafe {
        target.copy_from_nonoverlapping(part.as_ptr(), part.len());
        if !done.is_null() {
            *done = part.len() as u32;
        }
    }
    // Windows only says so when there is nothing left.
    if part.is_empty() && size > 0 {
        S_FALSE
    } else {
        S_OK
    }
}

unsafe extern "system" fn write(this: u64, source: *const u8, size: u32, done: *mut u32) -> i32 {
    if source.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    let stream = unsafe { &This::at(this).data };
    let source = unsafe { slice::from_raw_parts(source, size as usize) };
    let (mut data, mut at) = (stream.data.lock(), stream.at.lock());
    let end = at.saturating_add(size as u64);
    if end > u32::MAX as u64 {
        return STG_E_MEDIUMFULL;
    }
    if end as usize > data.bytes().len() && !data.resize(end as usize) {
        return STG_E_MEDIUMFULL;
    }
    data.bytes_mut()[*at as usize..end as usize].copy_from_slice(source);
    *at = end;
    if !done.is_null() {
        unsafe { *done = size };
    }
    S_OK
}

unsafe extern "system" fn seek(this: u64, distance: i64, from: u32, new: *mut u64) -> i32 {
    let stream = unsafe { &This::at(this).data };
    let length = stream.data.lock().bytes().len() as u64;
    let mut at = stream.at.lock();
    let start = match from {
        0 => 0,
        1 => *at,
        2 => length,
        _ => return STG_E_INVALIDPARAMETER,
    };
    let Some(wanted) = start.checked_add_signed(distance) else {
        return STG_E_INVALIDFUNCTION;
    };
    *at = wanted;
    if !new.is_null() {
        unsafe { *new = wanted };
    }
    S_OK
}

unsafe extern "system" fn set_size(this: u64, size: u64) -> i32 {
    if size > u32::MAX as u64 {
        return STG_E_MEDIUMFULL;
    }
    let mut data = unsafe { &This::at(this).data }.data.lock();
    match data.resize(size as usize) {
        true => S_OK,
        false => STG_E_MEDIUMFULL,
    }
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
    // With the locks already released: the destination may be a duplicate of this one.
    let part = take(unsafe { &This::at(this).data }, size);
    let mut done = 0;
    unsafe {
        let status =
            method::<Write>(target, 4)(target, part.as_ptr(), part.len() as u32, &mut done);
        if !taken.is_null() {
            *taken = part.len() as u64;
        }
        if !given.is_null() {
            *given = done as u64;
        }
        status
    }
}

/// There is nothing halfway.
extern "system" fn commit(_: u64, _: u32) -> i32 {
    S_OK
}

extern "system" fn revert(_: u64) -> i32 {
    E_NOTIMPL
}

extern "system" fn lock_region(_: u64, _: u64, _: u64, _: u32) -> i32 {
    E_NOTIMPL
}

/// `STATSTG`.
#[repr(C)]
struct Statistics {
    name: *mut u16,
    kind: u32,
    size: u64,
    times: [u64; 3],
    mode: u32,
    locks: u32,
    class: [u8; 16],
    state: u32,
    reserved: u32,
}

unsafe extern "system" fn describe(this: u64, target: *mut Statistics, _: u32) -> i32 {
    const STREAM_KIND: u32 = 2;
    const READ_WRITE: u32 = 2;
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let size = This::at(this).data.data.lock().bytes().len() as u64;
        *target = Statistics {
            name: ptr::null_mut(),
            kind: STREAM_KIND,
            size,
            times: [0; 3],
            mode: READ_WRITE,
            locks: 0,
            class: [0; 16],
            state: 0,
            reserved: 0,
        };
    }
    S_OK
}

/// Both see the same data, each at its own position.
unsafe extern "system" fn duplicate(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    unsafe {
        let stream = &This::at(this).data;
        let twin = Stream {
            data: stream.data.clone(),
            at: Lock::new(*stream.at.lock()),
        };
        *target = Object::create(&TABLE, twin);
    }
    S_OK
}
