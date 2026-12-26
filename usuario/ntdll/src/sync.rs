//! Sincronización dentro de un proceso. Todo se apoya en esperar a que cambie una
//! dirección de memoria: sin competencia no se llama al núcleo.

use crate::syscalls::{NtWaitOnAddress, NtWakeByAddress};
use crate::teb;
use comun::nt::Status;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::*};

/// El proceso está terminando y ya solo queda este hilo: los demás pueden haberse
/// ido con un cerrojo tomado, así que no se espera por ninguno.
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

pub fn shut_down() {
    SHUTTING_DOWN.store(true, Relaxed);
}

/// Se bloquea mientras `value` valga `undesired`. Puede volver antes de tiempo.
fn wait(value: &AtomicU32, undesired: u32, timeout: *const i64) -> Status {
    // SAFETY: las dos direcciones son válidas durante la llamada.
    unsafe {
        NtWaitOnAddress(
            value.as_ptr().cast(),
            (&raw const undesired).cast(),
            4,
            timeout,
        )
    }
}

fn wake(value: &AtomicU32, all: bool) {
    // SAFETY: el núcleo solo usa la dirección como clave.
    unsafe { NtWakeByAddress(value.as_ptr().cast(), all as u64) };
}

/// Cerrojo de una palabra: libre, tomado o tomado con alguien esperando.
struct RawLock(AtomicU32);

impl RawLock {
    fn try_lock(&self) -> bool {
        self.0.compare_exchange(0, 1, Acquire, Relaxed).is_ok()
    }

    fn lock(&self) {
        if self.try_lock() {
            return;
        }
        while self.0.swap(2, Acquire) != 0 {
            if SHUTTING_DOWN.load(Relaxed) {
                return;
            }
            wait(&self.0, 2, core::ptr::null());
        }
    }

    fn unlock(&self) {
        if self.0.swap(0, Release) == 2 {
            wake(&self.0, false);
        }
    }
}

/// Cerrojo para los datos de `ntdll`.
pub struct Lock<T> {
    raw: RawLock,
    value: UnsafeCell<T>,
}

// SAFETY: el cerrojo garantiza acceso exclusivo, y los punteros que se guardan
// dentro son de todo el proceso.
unsafe impl<T> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            raw: RawLock(AtomicU32::new(0)),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        self.raw.lock();
        Guard(self)
    }
}

pub struct Guard<'a, T>(&'a Lock<T>);

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        self.0.raw.unlock();
    }
}

/// `CRITICAL_SECTION`: un cerrojo que su dueño puede tomar varias veces.
#[repr(C)]
pub struct CriticalSection {
    debug: AtomicU64,
    lock_count: AtomicI32,
    recursion: AtomicI32,
    owner: AtomicU64,
    lock: RawLock,
    reserved: u32,
    spin_count: AtomicU64,
}

const _: () = assert!(size_of::<CriticalSection>() == 40);

fn thread_id() -> u64 {
    // SAFETY: el bloque de entorno siempre es válido.
    unsafe { (*teb()).thread_id }
}

impl CriticalSection {
    pub const fn new() -> Self {
        Self {
            debug: AtomicU64::new(u64::MAX),
            lock_count: AtomicI32::new(-1),
            recursion: AtomicI32::new(0),
            owner: AtomicU64::new(0),
            lock: RawLock(AtomicU32::new(0)),
            reserved: 0,
            spin_count: AtomicU64::new(0),
        }
    }

    pub fn enter(&self) {
        if self.owner.load(Relaxed) != thread_id() {
            self.lock.lock();
            self.owner.store(thread_id(), Relaxed);
            self.recursion.store(0, Relaxed);
        }
        self.recursion.fetch_add(1, Relaxed);
        self.lock_count.fetch_add(1, Relaxed);
    }

    fn try_enter(&self) -> bool {
        if self.owner.load(Relaxed) != thread_id() {
            if !self.lock.try_lock() {
                return false;
            }
            self.owner.store(thread_id(), Relaxed);
            self.recursion.store(0, Relaxed);
        }
        self.recursion.fetch_add(1, Relaxed);
        self.lock_count.fetch_add(1, Relaxed);
        true
    }

    pub fn leave(&self) {
        self.lock_count.fetch_sub(1, Relaxed);
        if self.recursion.fetch_sub(1, Relaxed) == 1 {
            self.owner.store(0, Relaxed);
            self.lock.unlock();
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCriticalSection(
    section: *mut CriticalSection,
) -> Status {
    unsafe { section.write(CriticalSection::new()) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCriticalSectionAndSpinCount(
    section: *mut CriticalSection,
    _spin: u32,
) -> Status {
    unsafe { RtlInitializeCriticalSection(section) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEnterCriticalSection(section: *mut CriticalSection) -> Status {
    unsafe { (*section).enter() };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTryEnterCriticalSection(section: *mut CriticalSection) -> u32 {
    unsafe { (*section).try_enter() as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLeaveCriticalSection(section: *mut CriticalSection) -> Status {
    unsafe { (*section).leave() };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteCriticalSection(section: *mut CriticalSection) -> Status {
    unsafe { (*section).debug.store(0, Relaxed) };
    Status::SUCCESS
}

// `SRWLOCK`: cuántos lectores hay, si hay un escritor y si alguien espera. Solo se
// usa la mitad de sus ocho bytes.
const WRITER: u32 = 1 << 30;
const WAITERS: u32 = 1 << 31;

fn acquire(lock: &AtomicU32, blocked_by: u32, taken: impl Fn(u32) -> u32, block: bool) -> bool {
    loop {
        let state = lock.load(Relaxed);
        if state & blocked_by == 0 {
            if lock
                .compare_exchange_weak(state, taken(state), Acquire, Relaxed)
                .is_ok()
            {
                return true;
            }
            continue;
        }
        if !block {
            return false;
        }
        if SHUTTING_DOWN.load(Relaxed) {
            return true;
        }
        let marked = state | WAITERS;
        if state == marked
            || lock
                .compare_exchange(state, marked, Relaxed, Relaxed)
                .is_ok()
        {
            wait(lock, marked, core::ptr::null());
        }
    }
}

fn acquire_exclusive(lock: &AtomicU32, block: bool) -> bool {
    acquire(lock, !WAITERS, |state| state | WRITER, block)
}

fn acquire_shared(lock: &AtomicU32, block: bool) -> bool {
    acquire(lock, WRITER, |state| state + 1, block)
}

fn release_exclusive(lock: &AtomicU32) {
    if lock.swap(0, Release) & WAITERS != 0 {
        wake(lock, true);
    }
}

fn release_shared(lock: &AtomicU32) {
    // El último lector, si alguien espera, le deja el paso.
    if lock.fetch_sub(1, Release) == WAITERS | 1
        && lock.compare_exchange(WAITERS, 0, Relaxed, Relaxed).is_ok()
    {
        wake(lock, true);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeSRWLock(lock: *mut u64) {
    unsafe { *lock = 0 };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquireSRWLockExclusive(lock: *const AtomicU32) {
    acquire_exclusive(unsafe { &*lock }, true);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTryAcquireSRWLockExclusive(lock: *const AtomicU32) -> u8 {
    acquire_exclusive(unsafe { &*lock }, false) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleaseSRWLockExclusive(lock: *const AtomicU32) {
    release_exclusive(unsafe { &*lock });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquireSRWLockShared(lock: *const AtomicU32) {
    acquire_shared(unsafe { &*lock }, true);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTryAcquireSRWLockShared(lock: *const AtomicU32) -> u8 {
    acquire_shared(unsafe { &*lock }, false) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleaseSRWLockShared(lock: *const AtomicU32) {
    release_shared(unsafe { &*lock });
}

// `CONDITION_VARIABLE`: un contador de avisos.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeConditionVariable(variable: *mut u64) {
    unsafe { *variable = 0 };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWakeConditionVariable(variable: *const AtomicU32) {
    let variable = unsafe { &*variable };
    variable.fetch_add(1, Release);
    wake(variable, false);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWakeAllConditionVariable(variable: *const AtomicU32) {
    let variable = unsafe { &*variable };
    variable.fetch_add(1, Release);
    wake(variable, true);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSleepConditionVariableCS(
    variable: *const AtomicU32,
    section: *mut CriticalSection,
    timeout: *const i64,
) -> Status {
    let variable = unsafe { &*variable };
    let seen = variable.load(Acquire);
    unsafe { (*section).leave() };
    let status = wait(variable, seen, timeout);
    unsafe { (*section).enter() };
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSleepConditionVariableSRW(
    variable: *const AtomicU32,
    lock: *const AtomicU32,
    timeout: *const i64,
    flags: u32,
) -> Status {
    const SHARED: u32 = 1;
    let (variable, lock) = unsafe { (&*variable, &*lock) };
    let seen = variable.load(Acquire);
    let shared = flags & SHARED != 0;
    if shared {
        release_shared(lock);
    } else {
        release_exclusive(lock);
    }
    let status = wait(variable, seen, timeout);
    if shared {
        acquire_shared(lock, true);
    } else {
        acquire_exclusive(lock, true);
    }
    status
}

// `INIT_ONCE`: cero, en marcha (1) o acabada (el dato con el bit 1 puesto).
const ONCE_PENDING: u64 = 1;
const ONCE_DONE: u64 = 2;
const ONCE_BITS: u64 = 3;

/// Devuelve si hay que hacer la preparación (`true`) o ya está hecha.
fn once_begin(once: &AtomicU64) -> bool {
    loop {
        match once.compare_exchange(0, ONCE_PENDING, Acquire, Acquire) {
            Ok(_) => return true,
            Err(ONCE_PENDING) => {
                let undesired = ONCE_PENDING;
                // SAFETY: las dos direcciones son válidas.
                unsafe {
                    NtWaitOnAddress(
                        once.as_ptr().cast(),
                        (&raw const undesired).cast(),
                        8,
                        core::ptr::null(),
                    )
                };
            }
            Err(_) => return false,
        }
    }
}

fn once_end(once: &AtomicU64, value: u64) {
    once.store(value, Release);
    // SAFETY: el núcleo solo usa la dirección como clave.
    unsafe { NtWakeByAddress(once.as_ptr().cast(), 1) };
}

type OnceFunction = unsafe extern "system" fn(*const AtomicU64, u64, *mut u64) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceExecuteOnce(
    once: *const AtomicU64,
    function: OnceFunction,
    parameter: u64,
    context: *mut u64,
) -> Status {
    unsafe {
        if once_begin(&*once) {
            let mut value = 0;
            let done = function(once, parameter, &mut value) != 0;
            once_end(&*once, if done { value | ONCE_DONE } else { 0 });
            if !done {
                return Status::UNSUCCESSFUL;
            }
        }
        if !context.is_null() {
            *context = (*once).load(Acquire) & !ONCE_BITS;
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceBeginInitialize(
    once: *const AtomicU64,
    flags: u32,
    context: *mut u64,
) -> Status {
    const CHECK_ONLY: u32 = 1;
    const ASYNC: u32 = 2;
    unsafe {
        let state = (*once).load(Acquire);
        if state & ONCE_DONE == 0 {
            if flags & CHECK_ONLY != 0 {
                return Status::UNSUCCESSFUL;
            }
            // En modo asíncrono pueden intentarlo varios; gana el primero en acabar.
            if flags & ASYNC != 0 || once_begin(&*once) {
                return Status::PENDING;
            }
        }
        if !context.is_null() {
            *context = (*once).load(Acquire) & !ONCE_BITS;
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceComplete(
    once: *const AtomicU64,
    flags: u32,
    context: u64,
) -> Status {
    const ASYNC: u32 = 2;
    const FAILED: u32 = 4;
    let once = unsafe { &*once };
    if flags & ASYNC != 0 {
        let done = once.compare_exchange(0, context | ONCE_DONE, AcqRel, Relaxed);
        return match done {
            Ok(_) => Status::SUCCESS,
            Err(_) => Status::OBJECT_NAME_COLLISION,
        };
    }
    let failed = flags & FAILED != 0;
    once_end(once, if failed { 0 } else { context | ONCE_DONE });
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWaitOnAddress(
    address: *const u8,
    undesired: *const u8,
    size: usize,
    timeout: *const i64,
) -> Status {
    unsafe { NtWaitOnAddress(address, undesired, size as u64, timeout) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWakeAddressSingle(address: *const u8) {
    unsafe { NtWakeByAddress(address, 0) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWakeAddressAll(address: *const u8) {
    unsafe { NtWakeByAddress(address, 1) };
}
