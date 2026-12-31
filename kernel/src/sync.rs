use crate::arch::{cpu, processor};
use crate::{console, scheduler};
use core::cell::UnsafeCell;
use core::hint::spin_loop;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Lock for very short sections, also from interrupts: it disables them while it is held.
///
/// If another processor holds it, it is waited for without yielding this one. If this very
/// processor holds it, that is a certain deadlock, and it is reported. Nested guards must be
/// released in reverse order.
pub struct SpinLock<T> {
    /// The number of the processor that holds it, plus one. Zero if it is free.
    owner: AtomicU32,
    value: UnsafeCell<T>,
}

// SAFETY: the lock guarantees exclusive access to the value.
unsafe impl<T: Send> Sync for SpinLock<T> {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            owner: AtomicU32::new(0),
            value: UnsafeCell::new(value),
        }
    }

    #[track_caller]
    pub fn lock(&self) -> SpinGuard<'_, T> {
        let interrupts = cpu::interrupts_enabled();
        cpu::disable_interrupts();
        while let Err(owner) = self.take() {
            if console::panicking_here() {
                // The others are stopped, and maybe one of them held it: it is not going to release
                // it.
                self.owner.store(this(), Ordering::Relaxed);
                break;
            }
            assert!(owner != this(), "interbloqueo: el cerrojo ya estaba tomado");
            while self.owner.load(Ordering::Relaxed) != 0 {
                // The holder may be waiting for this one to handle a notification.
                processor::serve();
                spin_loop();
            }
        }
        SpinGuard {
            lock: self,
            interrupts,
        }
    }

    /// Takes it if it is free; if not, says who holds it.
    fn take(&self) -> Result<(), u32> {
        self.owner
            .compare_exchange(0, this(), Ordering::Acquire, Ordering::Relaxed)
            .map(drop)
    }

    /// Releases it if this processor holds it.
    ///
    /// # Safety
    /// With interrupts disabled and without any guard: it must have been forgotten before.
    pub unsafe fn release_if_held(&self) {
        if self.owner.load(Ordering::Relaxed) == this() {
            self.owner.store(0, Ordering::Release);
        }
    }
}

/// What is recorded in `owner`.
fn this() -> u32 {
    processor::index() as u32 + 1
}

pub struct SpinGuard<'a, T> {
    lock: &'a SpinLock<T>,
    /// Whether interrupts must be enabled again on release.
    interrupts: bool,
}

impl<T> Deref for SpinGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: having the guard implies holding the lock.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for SpinGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: having the guard implies holding the lock.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for SpinGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.owner.store(0, Ordering::Release);
        if self.interrupts {
            // SAFETY: they were enabled before taking this lock.
            unsafe { cpu::enable_interrupts() };
        }
    }
}

/// Lock between threads: whoever waits blocks and leaves the CPU to others. It cannot be used from
/// interrupts or with a `SpinLock` held.
///
/// Whoever releases it may take it again before the one it has woken gets to run, which is the
/// fastest. But someone who does that all the time would leave the others without it, so it is handed
/// over to those who have waited for too long.
pub struct Mutex<T> {
    state: AtomicU32,
    /// Someone has waited for too long.
    is_overdue: AtomicBool,
    value: UnsafeCell<T>,
}

const FREE: u32 = 0;
const LOCKED: u32 = 1;
/// Held, and someone may be waiting: they must be woken on release.
const CONTENDED: u32 = 2;
/// Released, but only for one of those that were already waiting.
const HANDED: u32 = 3;
/// How long is too long, in ticks.
const PATIENCE: u64 = scheduler::TICKS_PER_SECOND / 20;

// SAFETY: the lock guarantees exclusive access to the value.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            state: AtomicU32::new(FREE),
            is_overdue: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        let free = self
            .state
            .compare_exchange(FREE, LOCKED, Ordering::Acquire, Ordering::Relaxed);
        if free.is_err() {
            self.wait();
        }
        MutexGuard { lock: self }
    }

    /// Takes it, waiting for as long as needed.
    fn wait(&self) {
        let start = scheduler::ticks();
        let mut has_waited = false;
        loop {
            let state = self.state.load(Ordering::Relaxed);
            // Whoever has waited does not know if anyone else is left, so it assumes so.
            let change = || {
                self.state
                    .compare_exchange(state, CONTENDED, Ordering::Acquire, Ordering::Relaxed)
                    .is_ok()
            };
            match state {
                FREE if change() => return,
                HANDED if has_waited => {
                    if change() {
                        self.is_overdue.store(false, Ordering::Relaxed);
                        return;
                    }
                    continue;
                }
                CONTENDED | HANDED => {}
                LOCKED if change() => {}
                _ => continue, // it has just changed
            }
            if has_waited && scheduler::ticks() - start >= PATIENCE {
                self.is_overdue.store(true, Ordering::Relaxed);
            }
            let is_taken = || match self.state.load(Ordering::Relaxed) {
                CONTENDED => true,
                HANDED => !has_waited,
                _ => false,
            };
            scheduler::block_while(self.key(), is_taken);
            has_waited = true;
        }
    }

    fn release(&self) {
        let is_overdue = self.is_overdue.load(Ordering::Relaxed);
        if is_overdue && self.state.load(Ordering::Relaxed) == CONTENDED {
            self.state.store(HANDED, Ordering::Release);
            if scheduler::wake_one(self.key()) {
                return;
            }
            // There was nobody left. If someone has taken it meanwhile, it is theirs.
            let freed =
                self.state
                    .compare_exchange(HANDED, FREE, Ordering::Release, Ordering::Relaxed);
            if freed.is_ok() {
                self.is_overdue.store(false, Ordering::Relaxed);
                scheduler::wake_one(self.key());
            }
            return;
        }
        if self.state.swap(FREE, Ordering::Release) == CONTENDED {
            scheduler::wake_one(self.key());
        }
    }

    /// Without waiting: `None` if someone holds it.
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        let free = self
            .state
            .compare_exchange(FREE, LOCKED, Ordering::Acquire, Ordering::Relaxed);
        free.ok().map(|_| MutexGuard { lock: self })
    }

    fn key(&self) -> usize {
        &raw const self.state as usize
    }

    /// # Safety
    /// Whoever held the lock must not use the value again.
    pub unsafe fn force_unlock(&self) {
        self.state.store(FREE, Ordering::Release);
    }
}

pub struct MutexGuard<'a, T> {
    lock: &'a Mutex<T>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: having the guard implies holding the lock.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: having the guard implies holding the lock.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.release();
    }
}
