//! Where a program spends its time. The clock of windrost ticks a hundred times a second, and it is
//! the only thing that is counted: neither cache misses nor anything else of the processor.

use crate::syscalls::NtProfile;
use comun::nt::Status;
use comun::profile::{Wanted, operation};

/// `ProfileTime`.
const TIME: u32 = 0;
/// `ProfileMaximum`.
const SOURCES: u32 = 24;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateProfile(
    target: *mut u64,
    process: u64,
    base: u64,
    size: u64,
    shift: u32,
    counts: *mut u32,
    counts_size: u32,
    source: u32,
    processors: u64,
) -> Status {
    if source != TIME {
        return match source < SOURCES {
            true => Status::NOT_SUPPORTED,
            false => Status::INVALID_PARAMETER,
        };
    }
    let wanted = Wanted {
        process,
        base,
        size,
        counts: counts as u64,
        counts_size,
        shift,
        processors,
    };
    unsafe { NtProfile(operation::CREATE, &raw const wanted as u64, target as u64) }
}

/// The processors come as `GROUP_AFFINITY`. There is only one group.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateProfileEx(
    target: *mut u64,
    process: u64,
    base: u64,
    size: u64,
    shift: u32,
    counts: *mut u32,
    counts_size: u32,
    source: u32,
    group_count: u16,
    groups: *const [u64; 2],
) -> Status {
    let mut processors = u64::MAX;
    if group_count != 0 {
        // SAFETY: the caller guarantees how many there are.
        let groups = unsafe { core::slice::from_raw_parts(groups, group_count.into()) };
        let own = groups.iter().filter(|group| group[1] as u16 == 0);
        processors = own.fold(0, |all, group| all | group[0]);
        if processors == 0 {
            return Status::INVALID_PARAMETER;
        }
    }
    unsafe {
        NtCreateProfile(
            target,
            process,
            base,
            size,
            shift,
            counts,
            counts_size,
            source,
            processors,
        )
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtStartProfile(profile: u64) -> Status {
    // SAFETY: it is only a handle, here and in the next one.
    unsafe { NtProfile(operation::START, profile, 0) }
}

/// What has been counted reaches the memory of the program now.
#[unsafe(no_mangle)]
pub extern "system" fn NtStopProfile(profile: u64) -> Status {
    unsafe { NtProfile(operation::STOP, profile, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtSetIntervalProfile(interval: u32, source: u32) -> Status {
    match source {
        // SAFETY: it is a number.
        TIME => unsafe { NtProfile(operation::SET_INTERVAL, interval.into(), 0) },
        1..SOURCES => Status::NOT_SUPPORTED,
        _ => Status::INVALID_PARAMETER,
    }
}

/// A source that does not exist is answered with a zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryIntervalProfile(source: u32, target: *mut u32) -> Status {
    match source {
        TIME => unsafe { NtProfile(operation::INTERVAL, target as u64, 0) },
        _ => {
            unsafe { *target = 0 };
            Status::SUCCESS
        }
    }
}
