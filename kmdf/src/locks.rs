//! The locks: those that only are used here, and those that the drivers ask for.

use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::violation;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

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

/// The one that makes the functions of a driver go one at a time: those of a device, or those of a queue.
/// At the passive level it lets its owner wait meanwhile.
pub struct Lock {
    is_passive: bool,
    spin: UnsafeCell<u64>,
    irql: Cell<u8>,
    event: UnsafeCell<Event>,
    owner: AtomicU64,
}

impl Lock {
    pub fn new(is_passive: bool) -> Self {
        Self {
            is_passive,
            spin: UnsafeCell::new(0),
            irql: Cell::new(0),
            event: UnsafeCell::new(Event::NEW),
            owner: AtomicU64::new(0),
        }
    }

    /// Once it is in its place.
    pub unsafe fn prepare(&self) {
        // One at a time, and it is free.
        KeInitializeEvent(self.event.get(), 1, 1);
    }

    pub unsafe fn acquire(&self) {
        if self.is_passive {
            KeEnterCriticalRegion();
            Event::wait(self.event.get(), None);
        } else {
            self.irql.set(KeAcquireSpinLockRaiseToDpc(self.spin.get()));
        }
        self.owner.store(KeGetCurrentThread(), SeqCst);
    }

    pub unsafe fn release(&self) {
        self.owner.store(0, SeqCst);
        if self.is_passive {
            Event::set(self.event.get());
            KeLeaveCriticalRegion();
        } else {
            KeReleaseSpinLock(self.spin.get(), self.irql.get());
        }
    }

    /// Whoever asks has it already.
    pub unsafe fn is_own(&self) -> bool {
        self.owner.load(SeqCst) == KeGetCurrentThread()
    }
}

/// Calls a function of the driver, with that lock if there is one.
pub unsafe fn with<T>(lock: *const Lock, call: impl FnOnce() -> T) -> T {
    if lock.is_null() {
        return call();
    }
    (*lock).acquire();
    let result = call();
    (*lock).release();
    result
}

// `WDFSPINLOCK`.

struct Spin {
    lock: UnsafeCell<u64>,
    irql: Cell<u8>,
}

impl Body for Spin {
    const KIND: Kind = Kind::SpinLock;
}

pub unsafe extern "win64" fn create_spin(
    globals: Handle,
    attributes: *const Settings,
    result: *mut Handle,
) -> i32 {
    let lock = Spin {
        lock: UnsafeCell::new(0),
        irql: Cell::new(0),
    };
    object::create_into(globals, attributes, lock, result)
}

pub unsafe extern "win64" fn acquire_spin(_: Handle, lock: Handle) {
    let lock = body::<Spin>(lock);
    lock.irql.set(KeAcquireSpinLockRaiseToDpc(lock.lock.get()));
}

pub unsafe extern "win64" fn release_spin(_: Handle, lock: Handle) {
    let lock = body::<Spin>(lock);
    KeReleaseSpinLock(lock.lock.get(), lock.irql.get());
}

// `WDFWAITLOCK`.

struct Wait {
    event: UnsafeCell<Event>,
}

impl Body for Wait {
    const KIND: Kind = Kind::WaitLock;
}

pub unsafe extern "win64" fn create_wait(
    globals: Handle,
    attributes: *const Settings,
    result: *mut Handle,
) -> i32 {
    let lock = Wait {
        event: UnsafeCell::new(Event::NEW),
    };
    let status = object::create_into(globals, attributes, lock, result);
    if is_good(status) {
        KeInitializeEvent(body::<Wait>(*result).event.get(), 1, 1);
    }
    status
}

pub unsafe extern "win64" fn acquire_wait(_: Handle, lock: Handle, timeout: *const i64) -> i32 {
    let lock = body::<Wait>(lock);
    KeEnterCriticalRegion();
    let status = KeWaitForSingleObject(lock.event.get().cast::<c_void>(), 0, 0, 0, timeout);
    if status == TIMEOUT {
        KeLeaveCriticalRegion();
    }
    status
}

pub unsafe extern "win64" fn release_wait(_: Handle, lock: Handle) {
    Event::set(body::<Wait>(lock).event.get());
    KeLeaveCriticalRegion();
}

// Those of a device or a queue.

pub unsafe extern "win64" fn acquire_object(_: Handle, object: Handle) {
    match object::own_lock(object) {
        Some(lock) => (*lock).acquire(),
        None => violation(4, object as u64),
    }
}

pub unsafe extern "win64" fn release_object(_: Handle, object: Handle) {
    match object::own_lock(object) {
        Some(lock) => (*lock).release(),
        None => violation(4, object as u64),
    }
}
