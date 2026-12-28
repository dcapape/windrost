//! Barriers (`SYNCHRONIZATION_BARRIER`): a point where several threads wait for each other.

use crate::sync::{WaitOnAddress, WakeByAddressAll};
use crate::{Bool, FALSE, TRUE, error, fail};
use core::sync::atomic::{AtomicU32, Ordering};

/// Fits in the 32 bytes of the structure, which the program does not look at.
#[repr(C)]
pub struct Barrier {
    /// Those still to arrive in this round.
    left: AtomicU32,
    count: u32,
    /// Changes each time it opens.
    round: AtomicU32,
    /// Those that have not left yet, so that it is not deleted before.
    inside: AtomicU32,
}

const FOREVER: u32 = u32::MAX;

fn wait_while(value: &AtomicU32, is_same: u32) {
    while value.load(Ordering::Acquire) == is_same {
        let undesired = is_same;
        // SAFETY: both addresses last for the whole wait.
        unsafe {
            WaitOnAddress(
                value.as_ptr() as u64,
                &raw const undesired as u64,
                4,
                FOREVER,
            )
        };
    }
}

fn wake(value: &AtomicU32) {
    // SAFETY: it is only used as an address.
    unsafe { WakeByAddressAll(value.as_ptr() as u64) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSynchronizationBarrier(
    barrier: *mut Barrier,
    count: i32,
    _spins: i32,
) -> Bool {
    if barrier.is_null() || count <= 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let new = Barrier {
        left: AtomicU32::new(count as u32),
        count: count as u32,
        round: AtomicU32::new(0),
        inside: AtomicU32::new(0),
    };
    // SAFETY: the caller guarantees it.
    unsafe { barrier.write(new) };
    TRUE
}

/// Answers yes only to the last one to arrive, which is the one that lets the others through.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnterSynchronizationBarrier(
    barrier: *const Barrier,
    _flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let barrier = unsafe { &*barrier };
    barrier.inside.fetch_add(1, Ordering::AcqRel);
    let round = barrier.round.load(Ordering::Acquire);
    let is_last = barrier.left.fetch_sub(1, Ordering::AcqRel) == 1;
    if is_last {
        barrier.left.store(barrier.count, Ordering::Release);
        barrier.round.fetch_add(1, Ordering::AcqRel);
        wake(&barrier.round);
    } else {
        wait_while(&barrier.round, round);
    }
    if barrier.inside.fetch_sub(1, Ordering::AcqRel) == 1 {
        wake(&barrier.inside);
    }
    is_last as Bool
}

/// Waits for all of them to leave.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteSynchronizationBarrier(barrier: *const Barrier) -> Bool {
    if barrier.is_null() {
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    let barrier = unsafe { &*barrier };
    loop {
        match barrier.inside.load(Ordering::Acquire) {
            0 => return TRUE,
            inside => wait_while(&barrier.inside, inside),
        }
    }
}
