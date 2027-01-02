//! `kernelbase.dll` of windrost: only the functions that on Windows are here and not in
//! `kernel32.dll`. Some programs look for them in the other one to find out which Windows it is, and
//! go wrong if they are there. The rest are those of `kernel32.dll`, where the loader looks for them
//! (`comun::libraries::ELSEWHERE`).

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

comun::runtime!();

use comun::nt::Status;
use core::ptr;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlNtStatusToDosError(status: Status) -> u32;
    fn RtlSetLastWin32Error(error: u32);
    fn RtlWaitOnAddress(
        address: *const u8,
        undesired: *const u8,
        size: usize,
        timeout: *const i64,
    ) -> Status;
    fn RtlWakeAddressAll(address: *const u8);
    fn RtlWakeAddressSingle(address: *const u8);
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_kernelbase(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitOnAddress(
    address: *const u8,
    undesired: *const u8,
    size: usize,
    ms: u32,
) -> i32 {
    const INFINITE: u32 = u32::MAX;
    const UNITS_PER_MS: i64 = 10_000;
    /// An expired timeout is a success for `ntdll`, but an error for Win32.
    const TIMED_OUT: u32 = 1460;
    let timeout = -(ms as i64) * UNITS_PER_MS;
    let timeout = match ms {
        INFINITE => ptr::null(),
        _ => &raw const timeout,
    };
    // SAFETY: the caller guarantees the addresses, and the timeout lives during the call.
    unsafe {
        let status = RtlWaitOnAddress(address, undesired, size, timeout);
        if status == Status::TIMEOUT {
            RtlSetLastWin32Error(TIMED_OUT);
            return 0;
        }
        if !status.is_success() {
            RtlSetLastWin32Error(RtlNtStatusToDosError(status));
            return 0;
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WakeByAddressSingle(address: *const u8) {
    // SAFETY: it only uses the address.
    unsafe { RtlWakeAddressSingle(address) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WakeByAddressAll(address: *const u8) {
    // SAFETY: it only uses the address.
    unsafe { RtlWakeAddressAll(address) };
}
