use crate::arch::{cpu, processor};
use crate::{console, scheduler};
use core::cell::UnsafeCell;
use core::hint::spin_loop;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, Ordering};

/// Cerrojo para secciones muy cortas, también desde interrupciones: las
/// desactiva mientras está tomado.
///
/// Si lo tiene otro procesador, se le espera sin ceder el propio. Si lo tiene este mismo
/// es un interbloqueo seguro, y se avisa. Los guards anidados deben soltarse en orden
/// inverso.
pub struct SpinLock<T> {
    /// El número del procesador que lo tiene, más uno. Cero si está libre.
    owner: AtomicU32,
    value: UnsafeCell<T>,
}

// SAFETY: el cerrojo garantiza acceso exclusivo al valor.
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
                // Los demás están detenidos, y quizá alguno lo tenía: no lo va a soltar.
                self.owner.store(this(), Ordering::Relaxed);
                break;
            }
            assert!(owner != this(), "interbloqueo: el cerrojo ya estaba tomado");
            while self.owner.load(Ordering::Relaxed) != 0 {
                // Quien lo tiene puede estar esperando a que este atienda un aviso.
                processor::serve();
                spin_loop();
            }
        }
        SpinGuard {
            lock: self,
            interrupts,
        }
    }

    /// Lo toma si está libre; si no, dice quién lo tiene.
    fn take(&self) -> Result<(), u32> {
        self.owner
            .compare_exchange(0, this(), Ordering::Acquire, Ordering::Relaxed)
            .map(drop)
    }

    /// Lo suelta si lo tiene este procesador.
    ///
    /// # Safety
    /// Con las interrupciones desactivadas y sin ningún guard: se habrá olvidado antes.
    pub unsafe fn release_if_held(&self) {
        if self.owner.load(Ordering::Relaxed) == this() {
            self.owner.store(0, Ordering::Release);
        }
    }
}

/// Lo que se apunta en `owner`.
fn this() -> u32 {
    processor::index() as u32 + 1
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
        self.lock.owner.store(0, Ordering::Release);
        if self.interrupts {
            // SAFETY: estaban activadas antes de tomar este cerrojo.
            unsafe { cpu::enable_interrupts() };
        }
    }
}

/// Cerrojo entre hilos: quien espera se bloquea y deja la CPU a otros. No sirve
/// desde interrupciones ni con un `SpinLock` tomado.
pub struct Mutex<T> {
    state: AtomicU32,
    value: UnsafeCell<T>,
}

const FREE: u32 = 0;
const LOCKED: u32 = 1;
/// Tomado, y puede que alguien espere: al soltarlo hay que despertarlo.
const CONTENDED: u32 = 2;

// SAFETY: el cerrojo garantiza acceso exclusivo al valor.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            state: AtomicU32::new(FREE),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        let free = self
            .state
            .compare_exchange(FREE, LOCKED, Ordering::Acquire, Ordering::Relaxed);
        if free.is_err() {
            // Quien ha esperado no sabe si queda alguien más, así que supone que sí.
            while self.state.swap(CONTENDED, Ordering::Acquire) != FREE {
                let taken = || self.state.load(Ordering::Relaxed) == CONTENDED;
                scheduler::block_while(self.key(), taken);
            }
        }
        MutexGuard { lock: self }
    }

    fn key(&self) -> usize {
        &raw const self.state as usize
    }

    /// # Safety
    /// Quien tuviera el cerrojo no debe volver a usar el valor.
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
        if self.lock.state.swap(FREE, Ordering::Release) == CONTENDED {
            scheduler::wake_one(key);
        }
    }
}
