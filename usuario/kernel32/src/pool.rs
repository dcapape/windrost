//! Trabajos que hace un grupo de hilos compartido por todo el programa.

use crate::file::CloseHandle;
use crate::module::FreeLibrary;
use crate::sync::{CreateSemaphoreW, ReleaseSemaphore, WaitForSingleObject};
use crate::thread::CreateThread;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use comun::user::Lock;
use core::ptr;

/// Lo que recibe la función de un trabajo para pedir cosas al acabar.
pub struct Instance {
    /// DLL que hay que soltar cuando vuelva, o cero.
    library: u64,
}

type Callback = extern "system" fn(*mut Instance, u64, *const Work);

pub struct Work {
    callback: Callback,
    context: u64,
}

struct Pool {
    pending: VecDeque<Arc<Work>>,
    threads: usize,
    /// Los que esperan un trabajo.
    idle: usize,
    /// Cuenta los trabajos pendientes. Cero hasta que hay alguno.
    semaphore: u64,
}

static POOL: Lock<Pool> = Lock::new(Pool {
    pending: VecDeque::new(),
    threads: 0,
    idle: 0,
    semaphore: 0,
});

/// Un trabajo puede quedarse esperando a otro, así que tienen que caber bastantes a la vez.
const MAXIMUM_THREADS: usize = 64;

extern "system" fn run(semaphore: u64) -> u32 {
    /// Lo que aguanta un hilo sin nada que hacer, en milisegundos.
    const PATIENCE: u32 = 5000;
    const SIGNALED: u32 = 0;
    loop {
        POOL.lock().idle += 1;
        let result = WaitForSingleObject(semaphore, PATIENCE);
        let work = {
            let mut pool = POOL.lock();
            pool.idle -= 1;
            // Si ha llegado un trabajo justo al cansarse de esperar, su aviso sigue ahí.
            if result != SIGNALED {
                if !pool.pending.is_empty() {
                    continue;
                }
                pool.threads -= 1;
                return 0;
            }
            pool.pending.pop_front()
        };
        let Some(work) = work else {
            continue;
        };
        let mut instance = Instance { library: 0 };
        (work.callback)(&mut instance, work.context, Arc::as_ptr(&work));
        if instance.library != 0 {
            FreeLibrary(instance.library);
        }
    }
}

/// Las opciones de `_environment` (prioridad, grupo propio) no se tienen en cuenta.
#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolWork(
    callback: Callback,
    context: u64,
    _environment: u64,
) -> *const Work {
    Arc::into_raw(Arc::new(Work { callback, context }))
}

/// Se puede pedir varias veces, y se hace otras tantas.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubmitThreadpoolWork(work: *const Work) {
    // SAFETY: quien llama tiene una referencia y aquí se toma otra.
    let work = unsafe {
        Arc::increment_strong_count(work);
        Arc::from_raw(work)
    };
    let mut pool = POOL.lock();
    if pool.semaphore == 0 {
        // SAFETY: no se le pasa ningún puntero.
        pool.semaphore = unsafe { CreateSemaphoreW(ptr::null(), 0, i32::MAX, ptr::null()) };
    }
    pool.pending.push_back(work);
    // SAFETY: igual que arriba.
    unsafe { ReleaseSemaphore(pool.semaphore, 1, ptr::null_mut()) };
    if pool.pending.len() > pool.idle && pool.threads < MAXIMUM_THREADS {
        let entry = run as *const () as u64;
        // SAFETY: el hilo solo recibe el identificador, que no se cierra nunca.
        let thread =
            unsafe { CreateThread(ptr::null(), 0, entry, pool.semaphore, 0, ptr::null_mut()) };
        if thread != 0 {
            pool.threads += 1;
            CloseHandle(thread);
        }
    }
}

/// Lo que ya se ha pedido se hace igual, y hasta entonces no desaparece.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpoolWork(work: *const Work) {
    // SAFETY: el programa devuelve la referencia que se le dio.
    drop(unsafe { Arc::from_raw(work) });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeLibraryWhenCallbackReturns(instance: *mut Instance, module: u64) {
    // SAFETY: es el que se le ha dado a la función del trabajo, que está en marcha.
    unsafe { (*instance).library = module };
}
