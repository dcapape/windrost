//! Folders, searches and pieces of paths.

use crate::errno::{self, EINVAL, ENOENT, ERANGE};
use crate::strings::{Unit, duplicate, put, slice};
use crate::sys::*;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

fn check(result: i32) -> i32 {
    if result != 0 {
        0
    } else {
        errno::from_last();
        -1
    }
}

fn is_separator(c: u16) -> bool {
    c == b'\\' as u16 || c == b'/' as u16
}

/// Drive of a path, or the current one if it does not say; A is 1.
pub fn drive_of(path: &[u16]) -> u32 {
    let letter = if path.get(1) == Some(&(b':' as u16)) {
        path[0]
    } else {
        current_folder().first().copied().unwrap_or(b'C' as u16)
    };
    (letter as u8).to_ascii_uppercase().wrapping_sub(b'@') as u32
}

fn current_folder() -> Vec<u16> {
    // SAFETY: the buffer given by `read_text` has the size it says.
    read_text(|size, buffer| unsafe { GetCurrentDirectoryW(size, buffer) })
}

fn full_path(path: &[u16]) -> Vec<u16> {
    // SAFETY: the path ends in a null.
    read_text(|size, buffer| unsafe {
        GetFullPathNameW(path.as_ptr(), size, buffer, ptr::null_mut())
    })
}

/// Leaves a text in the place the program gives or, if it gives none, in new memory.
unsafe fn give<T: Unit>(text: &[T], target: *mut T, size: usize) -> *mut T {
    if target.is_null() {
        return duplicate(text);
    }
    if text.len() >= size {
        errno::set(ERANGE);
        return ptr::null_mut();
    }
    unsafe { put(target, text) };
    target
}

#[unsafe(no_mangle)]
pub extern "C" fn _getdrive() -> i32 {
    drive_of(&[]) as i32
}

/// A bit for each one that there is, starting with `A:`.
#[unsafe(no_mangle)]
pub extern "C" fn _getdrives() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetLogicalDrives() }
}

#[unsafe(no_mangle)]
pub extern "C" fn _chdrive(drive: i32) -> i32 {
    let letter = b'@' as u16 + drive.clamp(0, 26) as u16;
    // SAFETY: the path ends in a null.
    check(unsafe { SetCurrentDirectoryW([letter, b':' as u16, 0].as_ptr()) })
}

/// Pieces of a path: drive, folder, name and extension.
fn split<T: Unit>(path: &[T]) -> [&[T]; 4] {
    let is = |c: &T, wanted: u8| c.code() == wanted as u32;
    let drive = if path.get(1).is_some_and(|c| is(c, b':')) {
        2
    } else {
        0
    };
    let (drive, rest) = path.split_at(drive);
    let folder = rest.iter().rposition(|c| is(c, b'\\') || is(c, b'/'));
    let (folder, name) = rest.split_at(folder.map_or(0, |at| at + 1));
    let dot = name.iter().rposition(|c| is(c, b'.')).unwrap_or(name.len());
    let (name, extension) = name.split_at(dot);
    [drive, folder, name, extension]
}

fn join<T: Unit>(parts: [&[T]; 4]) -> Vec<T> {
    let [drive, folder, name, extension] = parts;
    let mut result = Vec::new();
    if let Some(&letter) = drive.first() {
        result.extend([letter, T::from_code(b':' as u32)]);
    }
    result.extend_from_slice(folder);
    let last = folder.last().map(|c| c.code());
    if last.is_some_and(|c| c != b'\\' as u32 && c != b'/' as u32) {
        result.push(T::from_code(b'\\' as u32));
    }
    result.extend_from_slice(name);
    if extension.first().is_some_and(|c| c.code() != b'.' as u32) {
        result.push(T::from_code(b'.' as u32));
    }
    result.extend_from_slice(extension);
    result
}

macro_rules! family {
    ($unit:ty, $mkdir:ident $rmdir:ident $chdir:ident $getcwd:ident $getdcwd:ident $fullpath:ident
     $splitpath:ident $splitpath_s:ident $makepath:ident $makepath_s:ident
     $searchenv:ident $mktemp:ident $mktemp_s:ident $tempnam:ident $tmpnam:ident
     $tmpnam_s:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $mkdir(name: *const $unit) -> i32 {
            check(unsafe { CreateDirectoryW(path(name).as_ptr(), 0) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $rmdir(name: *const $unit) -> i32 {
            check(unsafe { RemoveDirectoryW(path(name).as_ptr()) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $chdir(name: *const $unit) -> i32 {
            check(unsafe { SetCurrentDirectoryW(path(name).as_ptr()) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $getcwd(target: *mut $unit, size: i32) -> *mut $unit {
            unsafe {
                give(
                    &<$unit>::from_wide(&current_folder()),
                    target,
                    size as usize,
                )
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $getdcwd(drive: i32, target: *mut $unit, size: i32) -> *mut $unit {
            let letter = b'@' as u16 + drive.clamp(0, 26) as u16;
            let folder = if drive == 0 {
                current_folder()
            } else {
                full_path(&[letter, b':' as u16, 0])
            };
            unsafe { give(&<$unit>::from_wide(&folder), target, size as usize) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fullpath(
            target: *mut $unit,
            name: *const $unit,
            size: usize,
        ) -> *mut $unit {
            let name = unsafe { path(name) };
            let result = if name.len() <= 1 {
                current_folder()
            } else {
                full_path(&name)
            };
            unsafe { give(&<$unit>::from_wide(&result), target, size) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $splitpath(
            path: *const $unit,
            drive: *mut $unit,
            folder: *mut $unit,
            name: *mut $unit,
            extension: *mut $unit,
        ) {
            let targets = [drive, folder, name, extension];
            for (part, target) in split(unsafe { slice(path) }).into_iter().zip(targets) {
                if !target.is_null() {
                    unsafe { put(target, part) };
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $splitpath_s(
            path: *const $unit,
            drive: *mut $unit,
            drive_size: usize,
            folder: *mut $unit,
            folder_size: usize,
            name: *mut $unit,
            name_size: usize,
            extension: *mut $unit,
            extension_size: usize,
        ) -> i32 {
            let targets = [
                (drive, drive_size),
                (folder, folder_size),
                (name, name_size),
                (extension, extension_size),
            ];
            let parts = split(unsafe { slice(path) });
            let mut pairs = parts.iter().zip(&targets);
            if pairs.any(|(part, (target, size))| !target.is_null() && part.len() >= *size) {
                errno::set(ERANGE);
                return ERANGE;
            }
            unsafe { $splitpath(path, drive, folder, name, extension) };
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $makepath(
            target: *mut $unit,
            drive: *const $unit,
            folder: *const $unit,
            name: *const $unit,
            extension: *const $unit,
        ) {
            unsafe {
                let parts = [slice(drive), slice(folder), slice(name), slice(extension)];
                put(target, &join(parts));
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $makepath_s(
            target: *mut $unit,
            size: usize,
            drive: *const $unit,
            folder: *const $unit,
            name: *const $unit,
            extension: *const $unit,
        ) -> i32 {
            let text =
                unsafe { join([slice(drive), slice(folder), slice(name), slice(extension)]) };
            if text.len() >= size {
                errno::set(ERANGE);
                return ERANGE;
            }
            unsafe { put(target, &text) };
            0
        }

        /// Looks for a file in the current folder and in those of an environment variable.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $searchenv(
            name: *const $unit,
            variable: *const $unit,
            target: *mut $unit,
        ) {
            unsafe {
                *target = 0;
                let name = path(name);
                let variable = path(variable);
                let folders = crate::environment::variable(&variable[..variable.len() - 1]);
                let folders = folders.unwrap_or_default();
                let places = folders
                    .split(|&c| c == b';' as u16)
                    .filter(|p| !p.is_empty());
                let near = [&name[..]].into_iter().map(<[u16]>::to_vec);
                let separator = [b'\\' as u16];
                let far = places.map(|folder| [folder, &separator, &name].concat());
                let mut candidates = near.chain(far);
                let found = candidates.find(|file| GetFileAttributesW(file.as_ptr()) != u32::MAX);
                match found {
                    Some(file) => put(target, &<$unit>::from_wide(&full_path(&file))),
                    None => errno::set(ENOENT),
                }
            }
        }

        /// Changes the six X at the end to something that does not exist.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $mktemp(pattern: *mut $unit) -> *mut $unit {
            let size = unsafe { slice(pattern) }.len();
            let pattern_text = unsafe { core::slice::from_raw_parts_mut(pattern, size) };
            let start = size.saturating_sub(6);
            if size < 6 || pattern_text[start..].iter().any(|&c| c != b'X' as $unit) {
                errno::set(EINVAL);
                return ptr::null_mut();
            }
            // SAFETY: it has no requirements.
            let process = unsafe { GetCurrentProcessId() };
            let digits = alloc::format!("{:05}", process % 100_000);
            for (target, c) in pattern_text[start + 1..].iter_mut().zip(digits.bytes()) {
                *target = c as $unit;
            }
            for letter in b'a'..=b'z' {
                pattern_text[start] = letter as $unit;
                let name = unsafe { path(pattern) };
                if unsafe { GetFileAttributesW(name.as_ptr()) } == u32::MAX {
                    return pattern;
                }
            }
            errno::set(errno::EEXIST);
            ptr::null_mut()
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $mktemp_s(pattern: *mut $unit, _size: usize) -> i32 {
            if unsafe { $mktemp(pattern) }.is_null() {
                return errno::thread_data().errno;
            }
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $tempnam(
            folder: *const $unit,
            prefix: *const $unit,
        ) -> *mut $unit {
            let folder = unsafe { path(folder) };
            let mut folder = folder[..folder.len() - 1].to_vec();
            if folder.is_empty() {
                folder = temporary_folder();
            }
            let prefix = unsafe { path(prefix) };
            let name = unused_name(&folder, &prefix[..prefix.len() - 1]);
            duplicate(&<$unit>::from_wide(&name))
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $tmpnam(target: *mut $unit) -> *mut $unit {
            let name = unused_name(&temporary_folder(), &[b's' as u16]);
            unsafe { give(&<$unit>::from_wide(&name), target, usize::MAX) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $tmpnam_s(target: *mut $unit, size: usize) -> i32 {
            if target.is_null() {
                errno::set(EINVAL);
                return EINVAL;
            }
            let name = <$unit>::from_wide(&unused_name(&temporary_folder(), &[b's' as u16]));
            if name.len() >= size {
                if size > 0 {
                    unsafe { *target = 0 };
                }
                errno::set(ERANGE);
                return ERANGE;
            }
            unsafe { put(target, &name) };
            0
        }
    };
}

family!(u8, _mkdir _rmdir _chdir _getcwd _getdcwd _fullpath
    _splitpath _splitpath_s _makepath _makepath_s _searchenv _mktemp _mktemp_s _tempnam tmpnam
    tmpnam_s);
family!(u16, _wmkdir _wrmdir _wchdir _wgetcwd _wgetdcwd _wfullpath
    _wsplitpath _wsplitpath_s _wmakepath _wmakepath_s _wsearchenv _wmktemp _wmktemp_s _wtempnam
    _wtmpnam _wtmpnam_s);

fn temporary_folder() -> Vec<u16> {
    // SAFETY: the buffer given by `read_text` has the size it says.
    read_text(|size, buffer| unsafe { GetTempPathW(size, buffer) })
}

/// Path of a file that does not exist yet.
fn unused_name(folder: &[u16], prefix: &[u16]) -> Vec<u16> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        // SAFETY: it has no requirements.
        let process = unsafe { GetCurrentProcessId() };
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut name = folder.to_vec();
        if name.last().is_some_and(|&c| !is_separator(c)) {
            name.push(b'\\' as u16);
        }
        name.extend_from_slice(prefix);
        name.extend(alloc::format!("{process:x}.{count:x}").encode_utf16());
        name.push(0);
        // SAFETY: the path ends in a null.
        if unsafe { GetFileAttributesW(name.as_ptr()) } == u32::MAX {
            name.pop();
            return name;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tmpfile() -> *mut crate::streams::File {
    let mut name = unused_name(&temporary_folder(), &[b't' as u16]);
    name.push(0);
    let mode = [b'w' as u16, b'+' as u16, b'b' as u16, b'D' as u16, 0];
    // SAFETY: both texts end in a null.
    unsafe { crate::streams::_wfopen(name.as_ptr(), mode.as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tmpfile_s(file: *mut *mut crate::streams::File) -> i32 {
    unsafe {
        *file = tmpfile();
        if (*file).is_null() {
            errno::thread_data().errno
        } else {
            0
        }
    }
}

// --- Searches ---

/// The four forms of `_finddata_t`, depending on the text and the size.
#[repr(C)]
pub struct Found<Size, Text, const N: usize> {
    attributes: u32,
    times: [i64; 3],
    size: Size,
    name: [Text; N],
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Found<u32, u8, 260>, name) == 36);
    assert!(offset_of!(Found<i64, u8, 260>, name) == 40);
};

unsafe fn store<Size, T: Text, const N: usize>(
    data: &FindData,
    target: *mut Found<Size, T, N>,
    size: impl Fn(u64) -> Size,
) {
    const NORMAL: u32 = 0x80;
    let time = |[low, high]: [u32; 2]| match (high as i64) << 32 | low as i64 {
        0 => -1,
        time => crate::time::from_windows(time),
    };
    let length = data.name.iter().position(|&c| c == 0).unwrap_or(0);
    let mut name = [T::default(); N];
    let text = T::from_wide(&data.name[..length]);
    let count = text.len().min(N - 1);
    name[..count].copy_from_slice(&text[..count]);
    let result = Found {
        attributes: data.attributes & !NORMAL,
        times: [time(data.created), time(data.accessed), time(data.written)],
        size: size((data.size_high as u64) << 32 | data.size_low as u64),
        name,
    };
    unsafe { target.write(result) };
}

fn empty_data() -> FindData {
    // SAFETY: it is a structure of integers.
    unsafe { core::mem::zeroed() }
}

macro_rules! find_family {
    ($($unit:ty, $size:ty: [$($first:ident)*] [$($next:ident)*];)*) => { $(
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $first(
                pattern: *const $unit,
                target: *mut Found<$size, $unit, 260>,
            ) -> i64 {
                unsafe {
                    let mut data = empty_data();
                    let search = FindFirstFileW(path(pattern).as_ptr(), &mut data);
                    if search == INVALID_HANDLE {
                        return check(0) as i64;
                    }
                    store(&data, target, |size| size as $size);
                    search as i64
                }
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $next(
                search: i64,
                target: *mut Found<$size, $unit, 260>,
            ) -> i32 {
                unsafe {
                    let mut data = empty_data();
                    if FindNextFileW(search as u64, &mut data) == 0 {
                        return check(0);
                    }
                    store(&data, target, |size| size as $size);
                    0
                }
            }
        )*
    )* };
}

find_family! {
    u8, u32: [_findfirst _findfirst64i32] [_findnext _findnext64i32];
    u8, i64: [_findfirst64 _findfirsti64] [_findnext64 _findnexti64];
    u16, u32: [_wfindfirst _wfindfirst64i32] [_wfindnext _wfindnext64i32];
    u16, i64: [_wfindfirst64 _wfindfirsti64] [_wfindnext64 _wfindnexti64];
}

#[unsafe(no_mangle)]
pub extern "C" fn _findclose(search: i64) -> i32 {
    // SAFETY: admite cualquier valor.
    check(unsafe { FindClose(search as u64) })
}
