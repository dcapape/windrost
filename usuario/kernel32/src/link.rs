//! Symbolic links to files and folders. The kernel follows them; here they are created and read.

use crate::file::{Request, open};
use crate::native::*;
use crate::overlapped::{self, Overlapped, transfer};
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, SetLastError, error, fail, finish};
use alloc::vec::Vec;
use comun::nt::{IoStatus, Status, UnicodeString, file, link, volume};
use core::ptr;

/// The kind of reparse point that something with these attributes is.
pub fn tag(attributes: u32) -> u32 {
    match attributes & file::ATTRIBUTE_REPARSE_POINT {
        0 => 0,
        _ => link::TAG,
    }
}

/// `path` as the kernel understands it.
pub fn to_nt(path: &[u16]) -> Result<Vec<u16>, Status> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut name = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    // SAFETY: the path ends in a null, and the result is copied before freeing it.
    unsafe {
        if RtlDosPathNameToNtPathName_U(path.as_ptr(), &mut name, ptr::null_mut(), 0) == 0 {
            return Err(Status::OBJECT_PATH_NOT_FOUND);
        }
        let units = core::slice::from_raw_parts(name.buffer, name.length as usize / 2).to_vec();
        RtlFreeUnicodeString(&mut name);
        Ok(units)
    }
}

/// What a link to `shown` stores.
fn contents(shown: &[u16]) -> Result<Vec<u8>, Status> {
    let is = |at: usize, c: u8| shown.get(at) == Some(&(c as u16));
    // A path that starts with a single backslash depends on the drive it is on.
    let absolute = is(1, b':') || is(0, b'\\') && is(1, b'\\');
    let target = if absolute {
        to_nt(shown)?
    } else {
        shown.to_vec()
    };
    let (target_length, shown_length) = (target.len() * 2, shown.len() * 2);
    let size = link::HEADER + target_length + shown_length;
    if size > link::MAX_SIZE {
        return Err(Status::OBJECT_NAME_INVALID);
    }
    let header = [
        link::TAG as u16,
        (link::TAG >> 16) as u16,
        (size - link::START) as u16,
        0,
        0,
        target_length as u16,
        target_length as u16,
        shown_length as u16,
        if absolute { 0 } else { link::RELATIVE },
        0,
    ];
    let all = header.iter().chain(&target).chain(shown);
    Ok(all.flat_map(|c| c.to_le_bytes()).collect())
}

fn control(handle: u64, order: u32, input: &[u8]) -> Result<(), Status> {
    let (mut io, size) = (IoStatus::default(), input.len() as u32);
    // SAFETY: the pointers are valid during the call.
    unsafe {
        let data = input.as_ptr();
        NtFsControlFile(
            handle,
            0,
            0,
            0,
            &mut io,
            order,
            data,
            size,
            ptr::null_mut(),
            0,
        )
    }
    .ok()
    .map(drop)
}

unsafe fn create(path: *const u16, target: &[u16], to_folder: bool) -> Result<(), Status> {
    let contents = contents(target)?;
    let kind = match to_folder {
        true => file::DIRECTORY_FILE,
        false => file::NON_DIRECTORY_FILE,
    };
    let request = Request {
        access: file::WRITE_ATTRIBUTES | file::DELETE,
        attributes: file::ATTRIBUTE_NORMAL,
        share: 0,
        disposition: file::CREATE,
        options: kind | file::OPEN_REPARSE_POINT,
    };
    let (handle, _) = unsafe { open(path, &request) }?;
    control(handle.0, link::SET, &contents).inspect_err(|_| {
        // Nothing empty is left in its place.
        let _ = crate::file::set(handle.0, file::DISPOSITION_INFORMATION, 1_u8);
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSymbolicLinkW(
    path: *const u16,
    target: *const u16,
    flags: u32,
) -> u8 {
    const DIRECTORY: u32 = 1;
    if path.is_null() || target.is_null() || unsafe { *target } == 0 {
        return fail(error::INVALID_PARAMETER) as u8;
    }
    finish(unsafe { create(path, wide(target), flags & DIRECTORY != 0) }) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSymbolicLinkA(
    path: *const u8,
    target: *const u8,
    flags: u32,
) -> u8 {
    if path.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER) as u8;
    }
    unsafe {
        let (path, target) = (to_wide(path), to_wide(target));
        CreateSymbolicLinkW(pointer(&path), pointer(&target), flags)
    }
}

/// The commands for reading and setting links are of the file system; the rest go to the driver of
/// the device, if it has one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeviceIoControl(
    handle: u64,
    order: u32,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    returned: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let send = match order {
        link::GET
        | link::SET
        | volume::LOCK
        | volume::UNLOCK
        | volume::DISMOUNT
        | volume::IS_MOUNTED => NtFsControlFile,
        _ => NtDeviceIoControlFile,
    };
    SetLastError(0);
    // SAFETY: the pointers belong to the caller, and the kernel checks them.
    let status = unsafe {
        transfer(handle, returned, overlapped, |r| {
            send(
                handle,
                r.event,
                r.routine,
                r.context,
                r.io,
                order,
                input,
                input_size,
                output,
                output_size,
            )
        })
    };
    overlapped::finish(status)
}
