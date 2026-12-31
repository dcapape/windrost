//! `version.dll` of windrost: what a program or a DLL says about itself in its version resource
//! (number, name, company...). `file` extracts it from the file, without loading it, and `block`
//! searches inside.
//!
//! What the program receives is the resource as is and, after it, space to convert to UTF-8 the
//! texts it requests with `VerQueryValueA`.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod block;
mod file;
mod install;

use alloc::vec::Vec;
use block::{Found, find};
use core::{ptr, slice};

comun::runtime!();

type Bool = i32;

mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    /// It is not a program.
    pub const RESOURCE_DATA_NOT_FOUND: u32 = 1812;
    /// It carries no version resource.
    pub const RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
}

const UTF8: u32 = 65001;
/// The code page of the functions ending in `A`.
const ANSI: u32 = 0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn SetLastError(error: u32);
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        length: i32,
        target: *mut u8,
        size: i32,
        default: u64,
        used: u64,
    ) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_version(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Converts to UTF-16, with its null, the text of a function ending in `A`.
unsafe fn to_wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return [0].into();
    }
    unsafe {
        let size = MultiByteToWideChar(ANSI, 0, text, -1, ptr::null_mut(), 0);
        let mut wide = alloc::vec![0; size.max(1) as usize];
        MultiByteToWideChar(ANSI, 0, text, -1, wide.as_mut_ptr(), size);
        wide
    }
}

unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(text, comun::crt::wcslen(text)) }
}

// --- The copy the program receives ---

/// It goes after the resource and says that after it there is space for the texts in UTF-8.
const MARK: [u8; 4] = *b"MIOS";

/// What the copy of a resource takes up. Each UTF-16 unit gives at most three bytes.
const fn room(resource: usize) -> usize {
    resource + MARK.len() + resource.div_ceil(2) * 3
}

unsafe fn size(name: *const u16, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        unsafe { *handle = 0 };
    }
    match file::version(unsafe { units(name) }) {
        Ok(resource) => room(resource.len()) as u32,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

/// If there is no space for everything, it copies what fits and records it in the resource itself.
unsafe fn copy(name: *const u16, size: u32, target: *mut u8) -> Bool {
    let fail = |error| {
        unsafe { SetLastError(error) };
        0
    };
    let mut resource = match file::version(unsafe { units(name) }) {
        Ok(resource) => resource,
        Err(error) => return fail(error),
    };
    let size = size as usize;
    if size < room(resource.len()) {
        let fits = (size.saturating_sub(MARK.len()) * 2 / 5) & !3;
        if fits < block::MINIMUM {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        resource.truncate(fits);
        // So that the truncated text also ends in a null.
        resource[fits - 2..].fill(0);
        resource[..2].copy_from_slice(&(fits as u16).to_le_bytes());
    }
    // SAFETY: the caller guarantees `size` bytes, and it has been checked that it fits.
    unsafe {
        target.copy_from_nonoverlapping(resource.as_ptr(), resource.len());
        let mark = target.add(resource.len());
        mark.copy_from_nonoverlapping(MARK.as_ptr(), MARK.len());
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32 {
    unsafe { size(name, handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeA(name: *const u8, handle: *mut u32) -> u32 {
    unsafe { size(to_wide(name).as_ptr(), handle) }
}

/// The options choose between the language of the file and that of the user, which Windows keeps
/// separately. Here there is only that of the file.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeExW(
    _flags: u32,
    name: *const u16,
    handle: *mut u32,
) -> u32 {
    unsafe { size(name, handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoW(
    name: *const u16,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(name, size, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoA(
    name: *const u8,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(to_wide(name).as_ptr(), size, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoExW(
    _flags: u32,
    name: *const u16,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(name, size, target) }
}

// --- Consultas ---

/// Searches a resource, which starts by saying how much it takes up.
unsafe fn query(resource: *const u8, path: &[u16], length: *mut u32) -> Option<Found> {
    // SAFETY: the caller guarantees it.
    let found = unsafe {
        let size = resource.cast::<u16>().read_unaligned() as usize;
        find(slice::from_raw_parts(resource, size), path)
    };
    if !length.is_null() {
        let length_found = found.as_ref().map_or(0, |found| found.length);
        unsafe { *length = length_found as u32 };
    }
    if found.is_none() {
        unsafe { SetLastError(error::RESOURCE_TYPE_NOT_FOUND) };
    }
    found
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerQueryValueW(
    resource: *const u8,
    path: *const u16,
    value: *mut *const u8,
    length: *mut u32,
) -> Bool {
    unsafe {
        let Some(found) = query(resource, units(path), length) else {
            return 0;
        };
        *value = resource.add(found.at);
    }
    1
}

/// It leaves the texts in UTF-8 after the resource, each in its place.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerQueryValueA(
    resource: *mut u8,
    path: *const u8,
    value: *mut *const u8,
    length: *mut u32,
) -> Bool {
    unsafe {
        let path = to_wide(path);
        let Some(found) = query(resource, &path[..path.len() - 1], length) else {
            return 0;
        };
        let source = resource.add(found.at);
        if !found.is_text || found.length == 0 {
            *value = source;
            return 1;
        }
        let end = resource.cast::<u16>().read_unaligned() as usize;
        let end = end.next_multiple_of(4);
        if resource.add(end).cast::<[u8; 4]>().read_unaligned() != MARK {
            // It is not a copy made here: there is nowhere to write.
            SetLastError(error::INSUFFICIENT_BUFFER);
            return 0;
        }
        let target = resource.add(end + MARK.len() + found.at / 2 * 3);
        let (count, size) = (found.length as i32, found.length as i32 * 3);
        let written = WideCharToMultiByte(UTF8, 0, source.cast(), count, target, size, 0, 0);
        *value = target;
        if !length.is_null() {
            *length = written as u32;
        }
    }
    1
}

/// Like `GetFileVersionInfoW`, with the file already open. `VirtualAlloc` provides the block, which
/// is how the caller frees it.
#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoByHandle(
    _flags: u32,
    _file: u64,
    _target: *mut *mut u8,
    _size: *mut u32,
) -> Bool {
    const NOT_SUPPORTED: u32 = 50;
    // SAFETY: it has no requirements.
    unsafe { SetLastError(NOT_SUPPORTED) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoSizeExA(
    _flags: u32,
    name: *const u8,
    handle: *mut u32,
) -> u32 {
    unsafe { size(to_wide(name).as_ptr(), handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileVersionInfoExA(
    _flags: u32,
    name: *const u8,
    _handle: u32,
    size: u32,
    target: *mut u8,
) -> Bool {
    unsafe { copy(to_wide(name).as_ptr(), size, target) }
}
