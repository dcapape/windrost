//! The locks and the events of the drivers.

use crate::kernel::*;
use crate::nt::*;
use core::ffi::c_void;
use core::sync::atomic::{AtomicI32, Ordering::SeqCst};

const DISPATCH: u8 = 2;

/// `NDIS_SPIN_LOCK`.
#[repr(C)]
pub struct SpinLock {
    lock: u64,
    irql: u8,
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateSpinLock(lock: *mut SpinLock) {
    (*lock).lock = 0;
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisFreeSpinLock(_: *mut SpinLock) {}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAcquireSpinLock(lock: *mut SpinLock) {
    let irql = KeAcquireSpinLockRaiseToDpc(&raw mut (*lock).lock);
    (*lock).irql = irql;
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisReleaseSpinLock(lock: *mut SpinLock) {
    let irql = (*lock).irql;
    KeReleaseSpinLock(&raw mut (*lock).lock, irql);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisDprAcquireSpinLock(lock: *mut SpinLock) {
    KeAcquireSpinLockAtDpcLevel(&raw mut (*lock).lock);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisDprReleaseSpinLock(lock: *mut SpinLock) {
    KeReleaseSpinLockFromDpcLevel(&raw mut (*lock).lock);
}

// Several can read, or one write. How many are reading, or -1.

const WRITING: i32 = -1;

unsafe fn acquire(lock: *mut i32, is_write: bool) {
    let lock = AtomicI32::from_ptr(lock);
    loop {
        let now = lock.load(SeqCst);
        let next = match (is_write, now) {
            (true, 0) => Some(WRITING),
            (false, 0..) => Some(now + 1),
            _ => None,
        };
        if let Some(next) = next
            && lock.compare_exchange(now, next, SeqCst, SeqCst).is_ok()
        {
            return;
        }
        core::hint::spin_loop();
    }
}

unsafe fn release(lock: *mut i32, is_write: bool) {
    let lock = AtomicI32::from_ptr(lock);
    lock.fetch_add(if is_write { 1 } else { -1 }, SeqCst);
}

/// `LOCK_STATE_EX`.
#[repr(C)]
pub struct State {
    irql: u8,
    is_write: u8,
    flags: u16,
}

/// Whoever takes it is already in a DPC.
const AT_DISPATCH: u8 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateRWLock(_: *mut c_void) -> *mut i32 {
    alloc::boxed::Box::into_raw(alloc::boxed::Box::new(0))
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeRWLock(lock: *mut i32) {
    drop(alloc::boxed::Box::from_raw(lock));
}

unsafe fn acquire_new(lock: *mut i32, state: *mut State, flags: u8, is_write: bool) {
    let irql = match flags & AT_DISPATCH {
        0 => KfRaiseIrql(DISPATCH),
        _ => DISPATCH,
    };
    acquire(lock, is_write);
    state.write(State {
        irql,
        is_write: is_write.into(),
        flags: 0,
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAcquireRWLockRead(lock: *mut i32, state: *mut State, flags: u8) {
    acquire_new(lock, state, flags, false);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAcquireRWLockWrite(lock: *mut i32, state: *mut State, flags: u8) {
    acquire_new(lock, state, flags, true);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisReleaseRWLock(lock: *mut i32, state: *const State) {
    release(lock, (*state).is_write != 0);
    if (*state).irql != DISPATCH {
        KeLowerIrql((*state).irql);
    }
}

/// `LOCK_STATE`, of those that the drivers keep.
#[repr(C)]
pub struct OldState {
    is_write: u16,
    irql: u8,
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisInitializeReadWriteLock(lock: *mut i32) {
    *lock = 0;
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAcquireReadWriteLock(
    lock: *mut i32,
    is_write: u8,
    state: *mut OldState,
) {
    let irql = KfRaiseIrql(DISPATCH);
    acquire(lock, is_write != 0);
    state.write(OldState {
        is_write: is_write.into(),
        irql,
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisReleaseReadWriteLock(lock: *mut i32, state: *const OldState) {
    release(lock, (*state).is_write != 0);
    KeLowerIrql((*state).irql);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisDprAcquireReadWriteLock(
    lock: *mut i32,
    is_write: u8,
    state: *mut OldState,
) {
    acquire(lock, is_write != 0);
    (*state).is_write = is_write.into();
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisDprReleaseReadWriteLock(lock: *mut i32, state: *const OldState) {
    release(lock, (*state).is_write != 0);
}

// Events, which stay on once they are set.

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisInitializeEvent(event: *mut Event) {
    Event::prepare(event);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSetEvent(event: *mut Event) {
    Event::set(event);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisResetEvent(event: *mut Event) {
    KeResetEvent(event);
}

/// Zero is for as long as it takes.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisWaitEvent(event: *mut Event, milliseconds: u32) -> u8 {
    let time = (milliseconds != 0).then(|| -10_000 * i64::from(milliseconds));
    (Event::wait(event, time) == SUCCESS).into()
}
