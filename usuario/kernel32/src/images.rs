//! `imagehlp`: the signatures and the checksum of a program file. The functions that it shares with
//! `dbghelp` are in `symbols.rs`.

use crate::file::{CloseHandle, CreateFileW, GetFileSizeEx, SetFilePointerEx};
use crate::overlapped::ReadFile;
use crate::text::{pointer, to_wide};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail};
use alloc::vec::Vec;
use core::{ptr, slice};

/// Where the header says that the PE header starts.
const HEADER_AT: usize = 0x3C;
/// From the PE header to the optional one, and from this one to the checksum.
const OPTIONAL: usize = 24;
const CHECKSUM: usize = OPTIONAL + 64;

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Place of the PE header.
fn header(data: &[u8]) -> Option<usize> {
    let at = u32_at(data, HEADER_AT)? as usize;
    (data.starts_with(b"MZ") && data.get(at..)?.starts_with(b"PE\0\0")).then_some(at)
}

// --- Signatures ---

/// Reads a piece of a file, without moving where the program was reading.
fn read(file: u64, at: u64, size: usize) -> Option<Vec<u8>> {
    const FROM_START: u32 = 0;
    const FROM_HERE: u32 = 1;
    let (mut before, mut length, mut done) = (0, 0, 0);
    let mut data = Vec::new();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        if GetFileSizeEx(file, &mut length) == FALSE
            || at.checked_add(size as u64)? > length as u64
            || SetFilePointerEx(file, 0, &mut before, FROM_HERE) == FALSE
            || SetFilePointerEx(file, at as i64, ptr::null_mut(), FROM_START) == FALSE
        {
            return None;
        }
        data.resize(size, 0);
        let is_read = ReadFile(
            file,
            data.as_mut_ptr(),
            size as u32,
            &mut done,
            ptr::null_mut(),
        ) != FALSE;
        SetFilePointerEx(file, before, ptr::null_mut(), FROM_START);
        (is_read && done as usize == size).then_some(data)
    }
}

/// The `WIN_CERTIFICATE` of a file, one after another. `None` if it is not a program.
fn certificates(file: u64) -> Option<Vec<u8>> {
    /// The table of signatures is the fifth.
    const SECURITY: usize = 4;
    const LONG_FORMAT: u16 = 0x20B;
    let start = u32_at(&read(file, HEADER_AT as u64, 4)?, 0)?;
    let magic = read(file, 0, 2)?;
    let header = read(file, start as u64, OPTIONAL + 2)?;
    if magic != b"MZ" || !header.starts_with(b"PE\0\0") {
        return None;
    }
    let tables = match u16_at(&header, OPTIONAL)? {
        LONG_FORMAT => OPTIONAL + 112,
        _ => OPTIONAL + 96,
    };
    let entry = read(file, start as u64 + (tables + SECURITY * 8) as u64, 8)?;
    // Unlike the other tables, this one says the place in the file and not in memory.
    let (at, size) = (u32_at(&entry, 0)?, u32_at(&entry, 4)?);
    match size {
        0 => Some(Vec::new()),
        _ => read(file, at as u64, size as usize),
    }
}

/// Each signature, with its header: size, revision and type.
fn split(table: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let size = u32_at(table, at)? as usize;
        let one = table.get(at..at.checked_add(size)?)?;
        if size < 8 {
            return None;
        }
        at += size.next_multiple_of(8);
        Some(one)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageEnumerateCertificates(
    file: u64,
    filter: u16,
    count: *mut u32,
    indices: *mut u32,
    index_count: u32,
) -> Bool {
    /// `CERT_SECTION_TYPE_ANY`.
    const ANY: u16 = 0xFF;
    if count.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let Some(table) = certificates(file) else {
        return fail(error::BAD_EXE_FORMAT);
    };
    let is_wanted = |one: &&[u8]| filter == ANY || u16_at(one, 6) == Some(filter);
    let mut found = 0;
    for (index, _) in split(&table).enumerate().filter(|(_, one)| is_wanted(one)) {
        if !indices.is_null() && found < index_count {
            // SAFETY: the caller guarantees `index_count` numbers.
            unsafe { *indices.add(found as usize) = index as u32 };
        }
        found += 1;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *count = found };
    TRUE
}

/// Delivers a signature, or only its header.
unsafe fn give(file: u64, index: u32, target: *mut u8, size: Option<*mut u32>) -> Bool {
    const HEADER: usize = 8;
    let Some(table) = certificates(file) else {
        return fail(error::BAD_EXE_FORMAT);
    };
    let Some(one) = split(&table).nth(index as usize) else {
        return fail(error::INVALID_PARAMETER);
    };
    let length = match size {
        None => HEADER,
        Some(size) => {
            // SAFETY: the caller guarantees it.
            let room = unsafe { size.replace(one.len() as u32) };
            if target.is_null() || (room as usize) < one.len() {
                return fail(error::INSUFFICIENT_BUFFER);
            }
            one.len()
        }
    };
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees that much room.
    unsafe { target.copy_from_nonoverlapping(one.as_ptr(), length) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageGetCertificateHeader(
    file: u64,
    index: u32,
    target: *mut u8,
) -> Bool {
    unsafe { give(file, index, target, None) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageGetCertificateData(
    file: u64,
    index: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    if size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { give(file, index, target, Some(size)) }
}

macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::NOT_SUPPORTED)
        }
    )* };
}

// Changing programs already made, and two functions that Microsoft does not document.
unsupported! {
    ImageAddCertificate ImageRemoveCertificate ImageGetDigestStream BindImage BindImageEx
    ReBaseImage ReBaseImage64 ImageGetCertificateDataEx IsBufferCleanOfInvalidMarkers
}

// --- Checksum ---

/// The sum of a program: that of its 16-bit words, with what overflows added below, without
/// counting the place where it is stored, plus the size.
fn checksum(data: &[u8], header: usize) -> u32 {
    let mut sum = 0u64;
    let (words, last) = data.as_chunks::<2>();
    let stored = header + CHECKSUM;
    for (at, word) in words.iter().enumerate() {
        if !(stored..stored + 4).contains(&(at * 2)) {
            sum += u16::from_le_bytes(*word) as u64;
        }
    }
    sum += last.first().map_or(0, |&byte| byte as u64);
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum as u32 + data.len() as u32
}

/// Gives the sum that the file says and the real one, and where the PE header is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckSumMappedFile(
    base: *const u8,
    size: u32,
    stored: *mut u32,
    real: *mut u32,
) -> *const u8 {
    if base.is_null() || stored.is_null() || real.is_null() {
        fail(error::INVALID_PARAMETER);
        return ptr::null();
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = slice::from_raw_parts(base, size as usize);
        (*stored, *real) = (0, 0);
        let found = header(data).and_then(|at| Some((at, u32_at(data, at + CHECKSUM)?)));
        let Some((at, sum)) = found else {
            fail(error::BAD_EXE_FORMAT);
            return ptr::null();
        };
        (*stored, *real) = (sum, checksum(data, at));
        base.add(at)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapFileAndCheckSumW(
    path: *const u16,
    stored: *mut u32,
    real: *mut u32,
) -> u32 {
    const OPEN_FAILURE: u32 = 1;
    const MAP_FAILURE: u32 = 2;
    const READ: u32 = 0x8000_0000;
    const OPEN_EXISTING: u32 = 3;
    const SHARE_READ: u32 = 1;
    // SAFETY: the pointers are valid during each call, and the caller guarantees theirs.
    unsafe {
        let file = CreateFileW(path, READ, SHARE_READ, ptr::null(), OPEN_EXISTING, 0, 0);
        if file == INVALID_HANDLE {
            return OPEN_FAILURE;
        }
        let mut size = 0;
        GetFileSizeEx(file, &mut size);
        let data = u32::try_from(size)
            .ok()
            .and_then(|size| read(file, 0, size as usize));
        CloseHandle(file);
        let Some(data) = data else {
            return MAP_FAILURE;
        };
        CheckSumMappedFile(data.as_ptr(), data.len() as u32, stored, real);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapFileAndCheckSumA(
    path: *const u8,
    stored: *mut u32,
    real: *mut u32,
) -> u32 {
    unsafe { MapFileAndCheckSumW(pointer(&to_wide(path)), stored, real) }
}
