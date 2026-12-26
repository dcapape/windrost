use crate::arch::cpu;
use crate::scheduler;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

/// Cerrojo para secciones muy cortas, también desde interrupciones: las
/// desactiva mientras está tomado.
///
/// Con una sola CPU nadie puede competir por él, así que encontrarlo tomado es un
/// interbloqueo seguro y se avisa. Habrá que esperar de verdad cuando haya más
/// CPU. Los guards anidados deben soltarse en orden inverso.
pub struct SpinLock<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: el cerrojo garantiza acceso exclusivo al valor.
unsafe impl<T: Send> Sync for SpinLock<T> {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    #[track_caller]
    pub fn lock(&self) -> SpinGuard<'_, T> {
        self.try_lock()
            .expect("interbloqueo: el cerrojo ya estaba tomado")
    }

    pub fn try_lock(&self) -> Option<SpinGuard<'_, T>> {
        let interrupts = cpu::interrupts_enabled();
        cpu::disable_interrupts();
        if self.locked.swap(true, Ordering::Acquire) {
            if interrupts {
                // SAFETY: estaban activadas y no se ha tomado nada.
                unsafe { cpu::enable_interrupts() };
            }
            return None;
        }
        Some(SpinGuard {
            lock: self,
            interrupts,
        })
    }
}

pub struct SpinGuard<'a, T> {
    lock: &'a SpinLock<T>,
    /// Si hay que reactivar las interrupciones al soltarlo.
    interrupts: bool,
}

impl<T> Deref for SpinGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for SpinGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for SpinGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
        if self.interrupts {
            // SAFETY: estaban activadas antes de tomar este cerrojo.
            unsafe { cpu::enable_interrupts() };
        }
    }
}

/// Cerrojo entre hilos: quien espera se bloquea y deja la CPU a otros. No sirve
/// desde interrupciones ni con un `SpinLock` tomado.
pub struct Mutex<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: el cerrojo garantiza acceso exclusivo al valor.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        while self.locked.swap(true, Ordering::Acquire) {
            scheduler::block_while(self.key(), || self.locked.load(Ordering::Relaxed));
        }
        MutexGuard { lock: self }
    }

    fn key(&self) -> usize {
        &raw const self.locked as usize
    }

    /// # Safety
    /// Quien tuviera el cerrojo no debe volver a usar el valor.
    pub unsafe fn force_unlock(&self) {
        self.locked.store(false, Ordering::Release);
    }
}

pub struct MutexGuard<'a, T> {
    lock: &'a Mutex<T>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        let key = self.lock.key();
        self.lock.locked.store(false, Ordering::Release);
        scheduler::wake(key);
    }
}
