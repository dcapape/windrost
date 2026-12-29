//! The files of `<experimental/filesystem>`, the one before C++17. The one of now goes inside each
//! program.
//!
//! Adapted from `filesys.cpp` of Microsoft's standard library.

use crate::crt::*;
use alloc::vec::Vec;
use core::ptr;

/// Characters of the names it handles, with the zero.
const NAME: usize = 260;

/// `file_type`.
mod kind {
    pub const NOT_FOUND: i32 = -1;
    pub const REGULAR: i32 = 1;
    pub const DIRECTORY: i32 = 2;
    pub const UNKNOWN: i32 = 8;
}

mod attribute {
    pub const READ_ONLY: u32 = 1;
    pub const DIRECTORY: u32 = 0x10;
    /// Those that say nothing about what the file is.
    pub const REGULAR: u32 = 0x7BA7;
}

/// Positions in `WIN32_FIND_DATAW` and `WIN32_FILE_ATTRIBUTE_DATA`, which start the same.
mod data {
    pub const ATTRIBUTES: usize = 0;
    pub const WRITTEN: usize = 5;
    pub const SIZE_HIGH: usize = 7;
    pub const SIZE_LOW: usize = 8;
    pub const NAME: usize = 11;
}

type Found = [u32; 148];

const READ_ATTRIBUTES: u32 = 0x80;
const WRITE_ATTRIBUTES: u32 = 0x100;
const GENERIC_WRITE: u32 = 0x12_0116;
/// Needed to open folders.
const BACKUP: u32 = 0x0200_0000;

fn kind_of(attributes: u32) -> i32 {
    if attributes & attribute::DIRECTORY != 0 {
        kind::DIRECTORY
    } else if attributes & attribute::REGULAR != 0 {
        kind::REGULAR
    } else {
        kind::UNKNOWN
    }
}

fn last_error() -> i32 {
    // SAFETY: it receives nothing.
    unsafe { GetLastError() as i32 }
}

/// An open file, which is closed when it is no longer needed.
struct Open(Handle);

impl Open {
    unsafe fn new(name: *const u16, access: u32, flags: u32) -> Option<Self> {
        const SHARE_ALL: u32 = 7;
        const EXISTING: u32 = 3;
        /// `CREATEFILE2_EXTENDED_PARAMETERS`.
        #[repr(C)]
        struct Parameters {
            size: u32,
            attributes: u32,
            flags: u32,
            quality: u32,
            security: u64,
            template: u64,
        }
        let parameters = Parameters {
            size: size_of::<Parameters>() as u32,
            attributes: 0,
            flags,
            quality: 0,
            security: 0,
            template: 0,
        };
        let parameters = (&raw const parameters).cast();
        let handle = unsafe { CreateFile2(name, access, SHARE_ALL, EXISTING, parameters) };
        (handle != INVALID_HANDLE).then_some(Self(handle))
    }

    fn information<T: Copy>(&self, class: u32, mut value: T) -> Option<T> {
        let to = (&raw mut value).cast();
        // SAFETY: that is its size.
        let done =
            unsafe { GetFileInformationByHandleEx(self.0, class, to, size_of::<T>() as u32) };
        (done != 0).then_some(value)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { CloseHandle(self.0) };
    }
}

/// `WIN32_FILE_ATTRIBUTE_DATA` of a file.
unsafe fn attributes(name: *const u16) -> Option<[u32; 9]> {
    let mut found = [0u32; 9];
    let done = unsafe { GetFileAttributesExW(name, 0, found.as_mut_ptr().cast()) };
    (done != 0).then_some(found)
}

/// Leaves a name in the place the program gives.
unsafe fn give(to: *mut u16, name: &[u16]) -> *mut u16 {
    let count = name.len().min(NAME - 1);
    unsafe {
        ptr::copy_nonoverlapping(name.as_ptr(), to, count);
        to.add(count).write(0);
    }
    to
}

/// Name of what was found, if it is not the folder itself or the one above.
fn name_in(found: &Found) -> Option<&[u16]> {
    // SAFETY: the name is inside, with its zero.
    let name = unsafe { text(found[data::NAME..].as_ptr().cast::<u16>()) };
    const DOT: u16 = b'.' as u16;
    (name != [DOT] && name != [DOT, DOT]).then_some(name)
}

//= _Open_dir
pub unsafe extern "C" fn _Open_dir(
    to: *mut u16,
    folder: *const u16,
    error: *mut i32,
    kind: *mut i32,
) -> Handle {
    const BAD_PATH: i32 = 161;
    unsafe {
        let mut pattern = text(folder).to_vec();
        if !pattern.is_empty() {
            pattern.extend([b'\\' as u16, b'*' as u16]);
        }
        pattern.push(0);
        let mut found: Found = [0; 148];
        let found_at = found.as_mut_ptr().cast();
        let search = FindFirstFileExW(pattern.as_ptr(), 0, found_at, 0, 0, 0);
        if search == INVALID_HANDLE {
            *error = BAD_PATH;
            *to = 0;
            return 0;
        }
        *error = 0;
        if let Some(name) = name_in(&found) {
            give(to, name);
            *kind = kind_of(found[data::ATTRIBUTES]);
            return search;
        }
        _Read_dir(to, search, kind);
        if *to == 0 {
            _Close_dir(search);
            return 0;
        }
        search
    }
}

//= _Read_dir
pub unsafe extern "C" fn _Read_dir(to: *mut u16, search: Handle, kind: *mut i32) -> *mut u16 {
    unsafe {
        let mut found: Found = [0; 148];
        while FindNextFileW(search, found.as_mut_ptr().cast()) != 0 {
            if let Some(name) = name_in(&found) {
                *kind = kind_of(found[data::ATTRIBUTES]);
                return give(to, name);
            }
        }
        *kind = kind::UNKNOWN;
        give(to, &[])
    }
}

//= _Close_dir
pub extern "C" fn _Close_dir(search: Handle) {
    // SAFETY: a handle that is not valid only gives an error.
    unsafe { FindClose(search) };
}

fn page() -> u32 {
    // SAFETY: it receives nothing.
    if unsafe { AreFileApisANSI() } != 0 {
        0
    } else {
        1
    }
}

//= _To_wide
pub unsafe extern "C" fn _To_wide(from: *const u8, to: *mut u16) -> i32 {
    unsafe { MultiByteToWideChar(page(), 0, from, -1, to, NAME as i32) }
}

//= _To_byte
pub unsafe extern "C" fn _To_byte(from: *const u16, to: *mut u8) -> i32 {
    let size = NAME as i32;
    unsafe { WideCharToMultiByte(page(), 0, from, -1, to, size, ptr::null(), ptr::null_mut()) }
}

//= _Current_get
pub unsafe extern "C" fn _Current_get(to: *mut u16) -> bool {
    unsafe {
        give(to, &[]);
        !_wgetcwd(to, NAME as i32).is_null()
    }
}

//= _Current_set
pub unsafe extern "C" fn _Current_set(folder: *const u16) -> bool {
    unsafe { _wchdir(folder) == 0 }
}

/// Links were never followed.
//= _Symlink_get
pub unsafe extern "C" fn _Symlink_get(to: *mut u16, _name: *const u16) -> *mut u16 {
    unsafe { give(to, &[]) }
}

//= _Temp_get
pub unsafe extern "C" fn _Temp_get(to: *mut u16) -> *mut u16 {
    let mut buffer = [0u16; NAME];
    unsafe {
        if GetTempPath2W(NAME as u32, buffer.as_mut_ptr()) == 0 {
            return give(to, &[b'.' as u16]);
        }
        give(to, text(buffer.as_ptr()))
    }
}

//= _Make_dir
pub unsafe extern "C" fn _Make_dir(folder: *const u16, _like: *const u16) -> i32 {
    const ALREADY_EXISTS: i32 = 183;
    if unsafe { CreateDirectoryW(folder, 0) } != 0 {
        1
    } else if last_error() == ALREADY_EXISTS {
        0
    } else {
        -1
    }
}

//= _Remove_dir
pub unsafe extern "C" fn _Remove_dir(folder: *const u16) -> bool {
    unsafe { _wrmdir(folder) != -1 }
}

/// Everybody's permissions to write, and all of them.
const CAN_WRITE: i32 = 0o222;
const ALL: i32 = 0o777;

//= _Stat | _Lstat
pub unsafe extern "C" fn _Stat(name: *const u16, permissions: *mut i32) -> i32 {
    unsafe {
        if let Some(found) = attributes(name) {
            let attributes = found[data::ATTRIBUTES];
            if let Some(permissions) = permissions.as_mut() {
                let is_read_only = attributes & attribute::READ_ONLY != 0;
                *permissions = if is_read_only { ALL & !CAN_WRITE } else { ALL };
            }
            return kind_of(attributes);
        }
    }
    match last_error() {
        // The file or the folder does not exist, or the name is not valid.
        2 | 3 | 15 | 53 | 87 | 123 | 161 => kind::NOT_FOUND,
        _ => kind::UNKNOWN,
    }
}

//= _Hard_links
pub unsafe extern "C" fn _Hard_links(name: *const u16) -> u64 {
    const STANDARD: u32 = 1;
    const LINKS: usize = 4;
    let file = unsafe { Open::new(name, READ_ATTRIBUTES, BACKUP) };
    let found = file.and_then(|file| file.information(STANDARD, [0u32; 6]));
    found.map_or(u64::MAX, |found| found[LINKS] as u64)
}

//= _File_size
pub unsafe extern "C" fn _File_size(name: *const u16) -> u64 {
    let found = unsafe { attributes(name) };
    found.map_or(u64::MAX, |found| {
        (found[data::SIZE_HIGH] as u64) << 32 | found[data::SIZE_LOW] as u64
    })
}

/// From 1601 to 1970.
const EPOCH: i64 = 0x19D_B1DE_D53E_8000;

//= _Last_write_time
pub unsafe extern "C" fn _Last_write_time(name: *const u16) -> i64 {
    let found = unsafe { attributes(name) };
    found.map_or(-1, |found| {
        let [low, high] = [0, 1].map(|half| found[data::WRITTEN + half] as i64);
        (high << 32 | low) - EPOCH
    })
}

//= _Set_last_write_time
pub unsafe extern "C" fn _Set_last_write_time(name: *const u16, time: i64) -> i32 {
    unsafe {
        let Some(file) = Open::new(name, WRITE_ATTRIBUTES, BACKUP) else {
            return 0;
        };
        SetFileTime(file.0, 0, 0, &(time.wrapping_add(EPOCH) as u64))
    }
}

/// `space_info`.
#[repr(C)]
pub struct Space {
    capacity: u64,
    free: u64,
    available: u64,
}

//= _Statvfs
pub unsafe extern "C" fn _Statvfs(folder: *const u16) -> Space {
    let mut space = Space {
        capacity: u64::MAX,
        free: u64::MAX,
        available: u64::MAX,
    };
    unsafe {
        let mut folder: Vec<u16> = text(folder).to_vec();
        if !matches!(folder.last(), Some(&end) if end == b'/' as u16 || end == b'\\' as u16) {
            folder.push(b'/' as u16);
        }
        folder.push(0);
        let Space {
            capacity,
            free,
            available,
        } = &mut space;
        GetDiskFreeSpaceExW(folder.as_ptr(), available, capacity, free);
    }
    space
}

//= _Equivalent
pub unsafe extern "C" fn _Equivalent(first: *const u16, second: *const u16) -> i32 {
    /// `FileIdInfo`: the number of the volume and that of the file.
    const ID: u32 = 18;
    // Positions in `BY_HANDLE_FILE_INFORMATION`.
    const VOLUME: usize = 7;
    const INDEX: usize = 11;
    let files = [first, second].map(|name| unsafe { Open::new(name, READ_ATTRIBUTES, BACKUP) });
    let ids = files.each_ref().map(|file| {
        let file = file.as_ref()?;
        file.information(ID, [0u64; 3])
    });
    let old_ids = files.each_ref().map(|file| {
        let mut found = [0u32; 13];
        let to = found.as_mut_ptr().cast();
        // SAFETY: it is the size of the structure.
        let done = unsafe { GetFileInformationByHandle(file.as_ref()?.0, to) };
        (done != 0).then_some([found[VOLUME], found[INDEX], found[INDEX + 1]])
    });
    match (ids, old_ids) {
        ([Some(one), Some(two)], _) => (one == two) as i32,
        ([None, None], [Some(one), Some(two)]) => (one == two) as i32,
        ([None, None], [None, None]) => -1,
        _ => 0,
    }
}

fn or_error(done: bool) -> i32 {
    if done { 0 } else { last_error() }
}

//= _Link
pub unsafe extern "C" fn _Link(existing: *const u16, name: *const u16) -> i32 {
    or_error(unsafe { CreateHardLinkW(name, existing, 0) } != 0)
}

//= _Symlink
pub unsafe extern "C" fn _Symlink(target: *const u16, name: *const u16) -> i32 {
    or_error(unsafe { CreateSymbolicLinkW(name, target, 0) } != 0)
}

//= _Rename
pub unsafe extern "C" fn _Rename(from: *const u16, to: *const u16) -> i32 {
    or_error(unsafe { _wrename(from, to) } == 0)
}

//= _Unlink
pub unsafe extern "C" fn _Unlink(name: *const u16) -> i32 {
    or_error(unsafe { _wremove(name) } == 0)
}

//= _Resize
pub unsafe extern "C" fn _Resize(name: *const u16, size: u64) -> i32 {
    const END_OF_FILE: u32 = 6;
    unsafe {
        let Some(file) = Open::new(name, GENERIC_WRITE, 0) else {
            return last_error();
        };
        let size = (&raw const size).cast();
        or_error(SetFileInformationByHandle(file.0, END_OF_FILE, size, 8) != 0)
    }
}

//= _Copy_file
pub unsafe extern "C" fn _Copy_file(from: *const u16, to: *const u16) -> i32 {
    // `COPYFILE2_EXTENDED_PARAMETERS`: only its size.
    let parameters = [32u64, 0, 0, 0];
    let result = unsafe { CopyFile2(from, to, parameters.as_ptr().cast()) };
    if result >= 0 { 0 } else { result & 0xFFFF }
}

//= _Chmod
pub unsafe extern "C" fn _Chmod(name: *const u16, permissions: i32) -> i32 {
    unsafe {
        let Some(found) = attributes(name) else {
            return -1;
        };
        let old = found[data::ATTRIBUTES];
        let new = if permissions & CAN_WRITE == 0 {
            old | attribute::READ_ONLY
        } else {
            old & !attribute::READ_ONLY
        };
        if old == new || SetFileAttributesW(name, new) != 0 {
            0
        } else {
            -1
        }
    }
}
