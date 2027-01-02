//! Shared memory and memory-mapped files. The kernel does everything: whoever has the same section,
//! or the same file, sees the same pages, whatever process it is from.

use crate::native::{NtFlushVirtualMemory, NtMapViewOfSection, RtlNtStatusToDosError};
use crate::sync::{Security, inherits, named, open};
use crate::text::{pointer, to_wide};
use crate::{Bool, INVALID_HANDLE, check, error, fail};
use comun::nt::{CURRENT_PROCESS, IoStatus, Status, memory, object};
use core::ptr;

const MAP_COPY: u32 = 1;
const MAP_WRITE: u32 = 2;
const MAP_READ: u32 = 4;
const MAP_EXECUTE: u32 = 0x20;

/// `SECTION_ALL_ACCESS`.
const ALL_ACCESS: u32 = 0xF001F;
/// The protections; the other bits are `SEC_*`.
const PROTECTIONS: u32 = 0xFF;
const SEC_COMMIT: u32 = 0x0800_0000;
/// The copies of the program also have it.
const VIEW_SHARE: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMappingW(
    file: u64,
    security: *const Security,
    protection: u32,
    size_high: u32,
    size_low: u32,
    name: *const u16,
) -> u64 {
    let size = (size_high as i64) << 32 | size_low as i64;
    let file = if file == INVALID_HANDLE { 0 } else { file };
    if file == 0 && size == 0 {
        return fail(error::INVALID_PARAMETER) as u64;
    }
    let kind = match protection & !PROTECTIONS {
        0 => SEC_COMMIT,
        kind => kind,
    };
    let protection = match protection & PROTECTIONS {
        0 => memory::READ_ONLY,
        protection => protection,
    };
    let size = if size == 0 {
        ptr::null()
    } else {
        &raw const size
    };
    // SAFETY: the pointers are valid during the call, and the caller guarantees the name.
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            crate::native::NtCreateSection(
                handle, ALL_ACCESS, attributes, size, protection, kind, file,
            )
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenFileMappingW(
    access: u32,
    inherit: Bool,
    name: *const u16,
) -> u64 {
    // Copying what is written, or running it, takes reading it.
    let access = match access & (MAP_COPY | MAP_EXECUTE) {
        0 => access,
        _ => access | MAP_READ,
    };
    unsafe { open(name, access, inherit, object::SECTION) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMappingA(
    file: u64,
    security: *const Security,
    protection: u32,
    size_high: u32,
    size_low: u32,
    name: *const u8,
) -> u64 {
    let name = unsafe { to_wide(name) };
    let name = pointer(&name);
    unsafe { CreateFileMappingW(file, security, protection, size_high, size_low, name) }
}

fn map(
    mapping: u64,
    process: u64,
    address: u64,
    offset: u64,
    size: usize,
    kind: u32,
    protection: u32,
) -> u64 {
    let (mut base, mut offset, mut size) = (address, offset as i64, size as u64);
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        NtMapViewOfSection(
            mapping,
            process,
            &mut base,
            0,
            0,
            &mut offset,
            &mut size,
            VIEW_SHARE,
            kind,
            protection,
        )
    };
    match status {
        // An executable that has not fit in its place is also valid.
        Status::SUCCESS | Status::IMAGE_NOT_AT_BASE => base,
        // The handle only gives the permissions with which it was created.
        Status::SECTION_PROTECTION | Status::ACCESS_DENIED => fail(error::ACCESS_DENIED) as u64,
        // SAFETY: it has no requirements.
        status => fail(unsafe { RtlNtStatusToDosError(status) }) as u64,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileEx(
    mapping: u64,
    access: u32,
    offset_high: u32,
    offset_low: u32,
    size: usize,
    address: u64,
) -> u64 {
    let can_run = access & MAP_EXECUTE != 0;
    // `FILE_MAP_ALL_ACCESS` also has the copy bit, which does not count there.
    let protection = if access & MAP_WRITE != 0 {
        [memory::READ_WRITE, memory::EXECUTE_READ_WRITE][can_run as usize]
    } else if access & MAP_COPY != 0 {
        [memory::WRITE_COPY, memory::EXECUTE_WRITE_COPY][can_run as usize]
    } else if access & MAP_READ != 0 {
        [memory::READ_ONLY, memory::EXECUTE_READ][can_run as usize]
    } else {
        [memory::NO_ACCESS, memory::EXECUTE][can_run as usize]
    };
    let offset = (offset_high as u64) << 32 | offset_low as u64;
    map(
        mapping,
        CURRENT_PROCESS,
        address,
        offset,
        size,
        0,
        protection,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFile(
    mapping: u64,
    access: u32,
    offset_high: u32,
    offset_low: u32,
    size: usize,
) -> u64 {
    MapViewOfFileEx(mapping, access, offset_high, offset_low, size, 0)
}

/// In another process, if needed. The node does not matter: there is only one.
#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileNuma2(
    mapping: u64,
    process: u64,
    offset: u64,
    address: u64,
    size: usize,
    kind: u32,
    protection: u32,
    _node: u32,
) -> u64 {
    map(mapping, process, address, offset, size, kind, protection)
}

/// The extra parameters only say where it is preferred, and without them any place will do.
#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFile3(
    mapping: u64,
    process: u64,
    address: u64,
    offset: u64,
    size: usize,
    kind: u32,
    protection: u32,
    parameters: u64,
    count: u32,
) -> u64 {
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtMapViewOfSectionEx(
            section: u64,
            process: u64,
            base: *mut u64,
            offset: *mut i64,
            size: *mut u64,
            kind: u32,
            protection: u32,
            parameters: u64,
            count: u32,
        ) -> Status;
    }
    if count == 0 {
        return map(mapping, process, address, offset, size, kind, protection);
    }
    let (mut base, mut offset, mut size) = (address, offset as i64, size as u64);
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        let (base, offset, size) = (&mut base, &mut offset, &mut size);
        NtMapViewOfSectionEx(
            mapping, process, base, offset, size, kind, protection, parameters, count,
        )
    };
    if check(status) == 0 { 0 } else { base }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlushViewOfFile(address: u64, size: usize) -> Bool {
    let (mut base, mut size) = (address, size as u64);
    let mut io = IoStatus::default();
    // SAFETY: the pointers are valid during the call.
    check(unsafe { NtFlushVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, &mut io) })
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFile(address: u64) -> Bool {
    UnmapViewOfFile2(CURRENT_PROCESS, address, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFile2(process: u64, address: u64, flags: u32) -> Bool {
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtUnmapViewOfSectionEx(process: u64, base: u64, flags: u32) -> Status;
    }
    // SAFETY: if there is nothing there, the kernel rejects it.
    check(unsafe { NtUnmapViewOfSectionEx(process, address, flags) })
}
