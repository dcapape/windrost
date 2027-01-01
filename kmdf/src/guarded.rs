//! A lock for what is only used inside. `ndis` also uses this file.

use crate::nt::*;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// Something that is only touched with its lock, which can be taken from a DPC.
pub struct Guarded<T> {
    lock: UnsafeCell<u64>,
    value: UnsafeCell<T>,
}

// SAFETY: the lock makes sure that there is only one at a time.
unsafe impl<T> Sync for Guarded<T> {}

pub struct Guard<'a, T> {
    owner: &'a Guarded<T>,
    irql: u8,
}

impl<T> Guarded<T> {
    pub const fn new(value: T) -> Self {
        Self {
            lock: UnsafeCell::new(0),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: the lock lives as long as the reference.
        let irql = unsafe { KeAcquireSpinLockRaiseToDpc(self.lock.get()) };
        Guard { owner: self, irql }
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: it has the lock.
        unsafe { &*self.owner.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: it has the lock.
        unsafe { &mut *self.owner.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: it was taken in `lock`.
        unsafe { KeReleaseSpinLock(self.owner.lock.get(), self.irql) };
    }
}
