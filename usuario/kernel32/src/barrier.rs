//! Barreras (`SYNCHRONIZATION_BARRIER`): un punto en el que varios hilos se esperan.

use crate::sync::{WaitOnAddress, WakeByAddressAll};
use crate::{Bool, FALSE, TRUE, error, fail};
use core::sync::atomic::{AtomicU32, Ordering};

/// Cabe en los 32 bytes de la estructura, que el programa no mira.
#[repr(C)]
pub struct Barrier {
    /// Los que faltan por llegar en esta vuelta.
    left: AtomicU32,
    count: u32,
    /// Cambia cada vez que se abre.
    round: AtomicU32,
    /// Los que aún no han salido, para no borrarla antes.
    inside: AtomicU32,
}

const FOREVER: u32 = u32::MAX;

fn wait_while(value: &AtomicU32, is_same: u32) {
    while value.load(Ordering::Acquire) == is_same {
        let undesired = is_same;
        // SAFETY: las dos direcciones duran toda la espera.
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
    // SAFETY: solo se usa como dirección.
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
    // SAFETY: lo garantiza quien llama.
    unsafe { barrier.write(new) };
    TRUE
}

/// Contesta que sí solo al último en llegar, que es el que abre a los demás.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnterSynchronizationBarrier(
    barrier: *const Barrier,
    _flags: u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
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

/// Espera a que salgan todos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteSynchronizationBarrier(barrier: *const Barrier) -> Bool {
    if barrier.is_null() {
        return FALSE;
    }
    // SAFETY: lo garantiza quien llama.
    let barrier = unsafe { &*barrier };
    loop {
        match barrier.inside.load(Ordering::Acquire) {
            0 => return TRUE,
            inside => wait_while(&barrier.inside, inside),
        }
    }
}
