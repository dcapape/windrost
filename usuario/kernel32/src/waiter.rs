//! `RegisterWaitForSingleObject`: llama a una función cuando se activa un objeto. Cada
//! espera tiene su propio hilo.

use crate::file::CloseHandle;
use crate::sync::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjectsEx, WaitForSingleObject,
};
use crate::thread::CreateThread;
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail};
use alloc::sync::Arc;
use comun::user::Lock;
use core::ptr;

type Callback = extern "system" fn(u64, u8);

struct Waiter {
    object: u64,
    callback: Callback,
    context: u64,
    ms: u32,
    once: bool,
    /// Se activa para que el hilo deje de esperar.
    stop: u64,
    /// Lo activa el hilo al terminar.
    done: u64,
    ending: Lock<Ending>,
}

struct Ending {
    finished: bool,
    /// Suceso del programa que hay que activar al terminar, o cero.
    notify: u64,
}

impl Drop for Waiter {
    fn drop(&mut self) {
        CloseHandle(self.stop);
        CloseHandle(self.done);
    }
}

impl Waiter {
    fn run(&self) {
        const STOPPED: u32 = 0;
        const SIGNALED: u32 = 1;
        const TIMEOUT: u32 = 258;
        let objects = [self.stop, self.object];
        loop {
            // SAFETY: los dos identificadores están en `objects`.
            let result =
                unsafe { WaitForMultipleObjectsEx(2, objects.as_ptr(), FALSE, self.ms, TRUE) };
            match result {
                STOPPED => return,
                SIGNALED | TIMEOUT => (self.callback)(self.context, (result == TIMEOUT) as u8),
                // El objeto ya no existe.
                u32::MAX => return,
                _ => continue,
            }
            if self.once {
                return;
            }
        }
    }
}

extern "system" fn start(waiter: *const Waiter) -> u32 {
    // SAFETY: `RegisterWaitForSingleObject` cede una referencia a este hilo.
    let waiter = unsafe { Arc::from_raw(waiter) };
    waiter.run();
    let mut ending = waiter.ending.lock();
    ending.finished = true;
    SetEvent(waiter.done);
    if ending.notify != 0 {
        SetEvent(ending.notify);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterWaitForSingleObject(
    result: *mut u64,
    object: u64,
    callback: Callback,
    context: u64,
    ms: u32,
    flags: u32,
) -> Bool {
    const ONLY_ONCE: u32 = 8;
    let event = || unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
    let waiter = Arc::new(Waiter {
        object,
        callback,
        context,
        ms,
        once: flags & ONLY_ONCE != 0,
        stop: event(),
        done: event(),
        ending: Lock::new(Ending {
            finished: false,
            notify: 0,
        }),
    });
    // Una referencia es del hilo y otra, del identificador.
    let shared = Arc::into_raw(waiter.clone());
    let entry = start as *const () as u64;
    let thread = unsafe { CreateThread(ptr::null(), 0, entry, shared as u64, 0, ptr::null_mut()) };
    if thread == 0 {
        // SAFETY: el hilo no ha llegado a existir.
        drop(unsafe { Arc::from_raw(shared) });
        return FALSE;
    }
    CloseHandle(thread);
    unsafe { *result = Arc::into_raw(waiter) as u64 };
    TRUE
}

/// Con `INVALID_HANDLE` espera a que acabe la función, si está en marcha. Con un
/// suceso, lo activa entonces.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnregisterWaitEx(waiter: u64, event: u64) -> Bool {
    if waiter == 0 {
        return fail(error::INVALID_HANDLE);
    }
    // SAFETY: el programa lo da una sola vez, y nadie más tiene esa referencia.
    let waiter = unsafe { Arc::from_raw(waiter as *const Waiter) };
    SetEvent(waiter.stop);
    if event == INVALID_HANDLE {
        WaitForSingleObject(waiter.done, INFINITE);
        return TRUE;
    }
    let mut ending = waiter.ending.lock();
    if ending.finished {
        if event != 0 {
            SetEvent(event);
        }
        return TRUE;
    }
    ending.notify = event;
    fail(error::IO_PENDING)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnregisterWait(waiter: u64) -> Bool {
    unsafe { UnregisterWaitEx(waiter, 0) }
}
