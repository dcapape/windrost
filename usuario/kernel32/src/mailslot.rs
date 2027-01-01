//! Mailslots (`\\.\mailslot\…`), only of this computer. Messages are left with `CreateFile` and
//! `WriteFile`.

use crate::native::*;
use crate::sync::{Security, inherits, timeout};
use crate::text::{pointer, to_wide};
use crate::{Bool, INVALID_HANDLE, check, error, fail};
use comun::nt::{IoStatus, ObjectAttributes, Status, UnicodeString, file, object};
use core::ptr;

const WAIT_FOREVER: u32 = u32::MAX;

/// Milliseconds, as an interval of NT.
fn interval(ms: u32) -> i64 {
    match ms {
        WAIT_FOREVER => i64::MIN,
        ms => timeout(ms).unwrap_or(0),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMailslotW(
    path: *const u16,
    largest: u32,
    ms: u32,
    security: *const Security,
) -> u64 {
    let mut name = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    if unsafe { RtlDosPathNameToNtPathName_U(path, &mut name, ptr::null_mut(), 0) } == 0 {
        fail(error::PATH_NOT_FOUND);
        return INVALID_HANDLE;
    }
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &name,
        attributes: match unsafe { inherits(security) } {
            true => object::INHERIT,
            false => 0,
        },
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let (mut handle, mut io) = (0, IoStatus::default());
    // As in Windows: with an `OVERLAPPED` it does not wait, and without one, it does.
    const OPTIONS: u32 = 0;
    // SAFETY: the pointers are valid during the call, and the name is from `ntdll`.
    let status = unsafe {
        let status = NtCreateMailslotFile(
            &mut handle,
            file::GENERIC_READ | file::SYNCHRONIZE,
            &attributes,
            &mut io,
            OPTIONS,
            0,
            largest,
            &interval(ms),
        );
        RtlFreeUnicodeString(&mut name);
        status
    };
    match status {
        Status::SUCCESS => handle,
        Status::OBJECT_NAME_INVALID => {
            fail(error::INVALID_NAME);
            INVALID_HANDLE
        }
        status => {
            check(status);
            INVALID_HANDLE
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMailslotA(
    path: *const u8,
    largest: u32,
    ms: u32,
    security: *const Security,
) -> u64 {
    unsafe { CreateMailslotW(pointer(&to_wide(path)), largest, ms, security) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMailslotInfo(
    slot: u64,
    largest: *mut u32,
    next: *mut u32,
    count: *mut u32,
    ms: *mut u32,
) -> Bool {
    const UNITS_PER_MS: u64 = 10_000;
    let (mut data, mut io) = ([0_u32; 6], IoStatus::default());
    let place = data.as_mut_ptr().cast();
    let size = size_of_val(&data) as u32;
    let class = file::MAILSLOT_INFORMATION;
    let status = unsafe { NtQueryInformationFile(slot, &mut io, place, size, class) };
    if !status.is_success() {
        return check(status);
    }
    let wait = (data[4] as u64 | (data[5] as u64) << 32) as i64;
    let wait = match wait {
        i64::MIN => WAIT_FOREVER,
        wait => (wait.unsigned_abs() / UNITS_PER_MS) as u32,
    };
    // The second one is how much fits in all.
    for (target, value) in [
        (largest, data[0]),
        (next, data[2]),
        (count, data[3]),
        (ms, wait),
    ] {
        if !target.is_null() {
            unsafe { *target = value };
        }
    }
    check(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMailslotInfo(slot: u64, ms: u32) -> Bool {
    let (wait, mut io) = (interval(ms), IoStatus::default());
    let data = &raw const wait as u64;
    let place = (&raw const data).cast();
    // SAFETY: the pointers are valid during the call.
    check(unsafe { NtSetInformationFile(slot, &mut io, place, 8, file::MAILSLOT_TIMEOUT) })
}
