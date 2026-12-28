//! `SHCreateStreamOnFile`: a file as an `IStream`.

use crate::object::{Object, Table, interface, method, query};
use crate::text::*;
use crate::{E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use alloc::vec::Vec;
use core::ptr;

const SEQUENTIAL: u128 = 0x0C733A30_2A1C_11CE_ADE5_00AA0044773D;
const STREAM: u128 = interface(0xC);
const STG_E_INVALIDPOINTER: i32 = 0x8003_0009_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn FlushFileBuffers(file: u64) -> i32;
    fn GetFileInformationByHandle(file: u64, target: *mut Details) -> i32;
    fn GetLastError() -> u32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn SetEndOfFile(file: u64) -> i32;
    fn SetFilePointerEx(file: u64, distance: i64, new: *mut i64, from: u32) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

/// `BY_HANDLE_FILE_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Details {
    attributes: u32,
    times: [[u32; 2]; 3],
    volume: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

struct File {
    file: u64,
    path: Vec<u16>,
    mode: u32,
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { CloseHandle(self.file) };
    }
}

type This = Object<File>;

static TABLE: Table<14> = Table([
    file_query as *const (),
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

fn last() -> i32 {
    // SAFETY: it has no requirements.
    (0x8007_0000 | unsafe { GetLastError() }) as i32
}

fn checked(done: i32) -> i32 {
    if done == 0 { last() } else { S_OK }
}

unsafe fn file<'a>(this: u64) -> &'a File {
    unsafe { &This::at(this).data }
}

unsafe extern "system" fn file_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SEQUENTIAL, STREAM]) }
}

unsafe extern "system" fn read(this: u64, target: *mut u8, size: u32, done: *mut u32) -> i32 {
    let mut count = 0;
    unsafe {
        let result = ReadFile(file(this).file, target, size, &mut count, 0);
        if !done.is_null() {
            *done = count;
        }
        match checked(result) {
            S_OK if count < size => S_FALSE,
            status => status,
        }
    }
}

unsafe extern "system" fn write(this: u64, data: *const u8, size: u32, done: *mut u32) -> i32 {
    let mut count = 0;
    unsafe {
        let result = WriteFile(file(this).file, data, size, &mut count, 0);
        if !done.is_null() {
            *done = count;
        }
        checked(result)
    }
}

unsafe extern "system" fn seek(this: u64, distance: i64, from: u32, new: *mut u64) -> i32 {
    unsafe {
        checked(SetFilePointerEx(
            file(this).file,
            distance,
            new.cast(),
            from,
        ))
    }
}

unsafe extern "system" fn set_size(this: u64, size: u64) -> i32 {
    const START: u32 = 0;
    const CURRENT: u32 = 1;
    let mut before = 0;
    unsafe {
        let file = file(this).file;
        if SetFilePointerEx(file, 0, &mut before, CURRENT) == 0
            || SetFilePointerEx(file, size as i64, ptr::null_mut(), START) == 0
        {
            return last();
        }
        let status = checked(SetEndOfFile(file));
        SetFilePointerEx(file, before, ptr::null_mut(), START);
        status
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
    const PIECE: usize = 0x10000;
    if target == 0 {
        return STG_E_INVALIDPOINTER;
    }
    let mut piece = alloc::vec![0u8; PIECE];
    let (mut read_bytes, mut written, mut status) = (0u64, 0u64, S_OK);
    while read_bytes < size && status == S_OK {
        let wanted = (size - read_bytes).min(PIECE as u64) as u32;
        let (mut count, mut done) = (0, 0);
        unsafe {
            let result = read(this, piece.as_mut_ptr(), wanted, &mut count);
            if result < 0 {
                status = result;
                break;
            }
            if count == 0 {
                break;
            }
            read_bytes += count as u64;
            status = method::<Write>(target, 4)(target, piece.as_ptr(), count, &mut done);
        }
        written += done as u64;
    }
    unsafe {
        if !taken.is_null() {
            *taken = read_bytes;
        }
        if !given.is_null() {
            *given = written;
        }
    }
    status
}

unsafe extern "system" fn commit(this: u64, _: u32) -> i32 {
    unsafe {
        // Those opened for reading only have nothing to save.
        FlushFileBuffers(file(this).file);
    }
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
    times: [[u32; 2]; 3],
    mode: u32,
    locks: u32,
    class: [u8; 16],
    state: u32,
    reserved: u32,
}

unsafe extern "system" fn describe(this: u64, target: *mut Statistics, flags: u32) -> i32 {
    const WITHOUT_NAME: u32 = 1;
    const STREAM_KIND: u32 = 2;
    if target.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    let mut details = Details::default();
    unsafe {
        let own = file(this);
        if GetFileInformationByHandle(own.file, &mut details) == 0 {
            return last();
        }
        let [created, accessed, changed] = details.times;
        *target = Statistics {
            name: match flags & WITHOUT_NAME {
                0 => allocated(&own.path),
                _ => ptr::null_mut(),
            },
            kind: STREAM_KIND,
            size: (details.size[0] as u64) << 32 | details.size[1] as u64,
            times: [changed, created, accessed],
            mode: own.mode,
            locks: 0,
            class: [0; 16],
            state: details.attributes,
            reserved: 0,
        };
    }
    S_OK
}

extern "system" fn duplicate(_: u64, _: u64) -> i32 {
    E_NOTIMPL
}

/// `mode` says what for and with whom it is shared (`STGM_*`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateStreamOnFileEx(
    path: *const u16,
    mode: u32,
    attributes: u32,
    create: i32,
    _template: u64,
    target: *mut u64,
) -> i32 {
    const READ: u32 = 0x8000_0000;
    const WRITE: u32 = 0x4000_0000;
    const NORMAL: u32 = 0x80;
    const CREATE_ALWAYS: u32 = 2;
    const CREATE_NEW: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    /// `STGM_CREATE`.
    const REPLACE: u32 = 0x1000;
    if path.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let access = match mode & 3 {
        0 => READ,
        1 => WRITE,
        _ => READ | WRITE,
    };
    // If nothing is said, the others can do everything.
    let share = match mode >> 4 & 7 {
        1 => 0,
        2 => 1,
        3 => 2,
        _ => 3,
    };
    let how = match () {
        _ if mode & REPLACE != 0 => CREATE_ALWAYS,
        _ if create != 0 => CREATE_NEW,
        _ => OPEN_EXISTING,
    };
    let flags = if attributes == 0 { NORMAL } else { attributes };
    unsafe {
        *target = 0;
        let file = CreateFileW(path, access, share, 0, how, flags, 0);
        if file == u64::MAX {
            return last();
        }
        *target = Object::create(
            &TABLE,
            File {
                file,
                path: units(path).to_vec(),
                mode,
            },
        );
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateStreamOnFileW(
    path: *const u16,
    mode: u32,
    target: *mut u64,
) -> i32 {
    unsafe { SHCreateStreamOnFileEx(path, mode, 0, 0, 0, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateStreamOnFileA(
    path: *const u8,
    mode: u32,
    target: *mut u64,
) -> i32 {
    if path.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let path = terminated(&crate::words::from_narrow(path));
        SHCreateStreamOnFileW(path.as_ptr(), mode, target)
    }
}
