//! Jobs: groups of processes with common limits. The kernel does everything; here only the numbers
//! of the priority classes change.

use crate::process::PRIORITY_CLASSES;
use crate::sync::{Security, inherits, named, open};
use crate::{Bool, FALSE, check, error, fail};
use comun::nt::job::{BASIC_LIMITS, BASIC_LIMITS_SIZE, EXTENDED_LIMITS, Limits, PRIORITY};
use comun::nt::{Status, object, priority};
use core::ptr;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtAssignProcessToJobObject(job: u64, process: u64) -> Status;
    fn NtCreateJobObject(
        job: *mut u64,
        access: u32,
        attributes: *const comun::nt::ObjectAttributes,
    ) -> Status;
    fn NtIsProcessInJob(process: u64, job: u64) -> Status;
    fn NtQueryInformationJobObject(
        job: u64,
        class: u32,
        target: *mut u8,
        size: u32,
        written: *mut u32,
    ) -> Status;
    fn NtSetInformationJobObject(job: u64, class: u32, source: *const u8, size: u32) -> Status;
    fn NtTerminateJobObject(job: u64, status: u32) -> Status;
}

/// Where the priority is in the two ways of giving the limits.
const PRIORITY_PLACE: usize = core::mem::offset_of!(Limits, priority);
const FLAGS_PLACE: usize = core::mem::offset_of!(Limits, flags);

fn has_limits(class: u32, size: u32) -> bool {
    match class {
        BASIC_LIMITS => size as usize == BASIC_LIMITS_SIZE,
        EXTENDED_LIMITS => size as usize == size_of::<Limits>(),
        _ => false,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateJobObjectW(security: *const Security, name: *const u16) -> u64 {
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            NtCreateJobObject(handle, 0, attributes)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenJobObjectW(access: u32, inherit: Bool, name: *const u16) -> u64 {
    unsafe { open(name, access, inherit, object::JOB) }
}

#[unsafe(no_mangle)]
pub extern "system" fn AssignProcessToJobObject(job: u64, process: u64) -> Bool {
    // SAFETY: it only receives handles.
    check(unsafe { NtAssignProcessToJobObject(job, process) })
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateJobObject(job: u64, code: u32) -> Bool {
    // SAFETY: igual.
    check(unsafe { NtTerminateJobObject(job, code) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetInformationJobObject(
    job: u64,
    class: u32,
    source: *const u8,
    size: u32,
) -> Bool {
    if source.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !has_limits(class, size) {
            return check(NtSetInformationJobObject(job, class, source, size));
        }
        let mut copy = [0_u8; size_of::<Limits>()];
        copy.as_mut_ptr().copy_from(source, size as usize);
        let place = copy.as_mut_ptr().add(PRIORITY_PLACE).cast::<u32>();
        let flags = copy.as_ptr().add(FLAGS_PLACE).cast::<u32>();
        if flags.read_unaligned() & PRIORITY != 0 {
            let wanted = place.read_unaligned();
            let found = PRIORITY_CLASSES.iter().find(|(own, _)| *own == wanted);
            // Windows also accepts those that do not exist.
            place.write_unaligned(found.map_or(priority::NORMAL, |one| one.1) as u32);
        }
        check(NtSetInformationJobObject(job, class, copy.as_ptr(), size))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryInformationJobObject(
    job: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    written: *mut u32,
) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let result = check(NtQueryInformationJobObject(
            job, class, target, size, written,
        ));
        if result != FALSE && has_limits(class, size) {
            let place = target.add(PRIORITY_PLACE).cast::<u32>();
            let native = place.read_unaligned();
            let found = PRIORITY_CLASSES.iter().find(|one| one.1 as u32 == native);
            place.write_unaligned(found.map_or(0, |one| one.0));
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsProcessInJob(process: u64, job: u64, result: *mut Bool) -> Bool {
    if result.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let status = NtIsProcessInJob(process, job);
        ptr::write(result, (status == Status::PROCESS_IN_JOB) as Bool);
        check(status)
    }
}
