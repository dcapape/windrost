//! Trabajos que hace un grupo de hilos compartido por todo el programa, en cuanto se piden o
//! a una hora.

use crate::file::CloseHandle;
use crate::module::FreeLibrary;
use crate::sync::{
    CreateEventW, CreateSemaphoreW, ReleaseSemaphore, SetEvent, WaitForSingleObject,
};
use crate::thread::CreateThread;
use crate::time::{now, uptime};
use crate::{Bool, FALSE, TRUE};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

/// Lo que recibe la función de un trabajo para pedir cosas al acabar.
pub struct Instance {
    /// DLL que hay que soltar cuando vuelva, o cero.
    library: u64,
}

/// Recibe lo que se le dio y el trabajo o el temporizador del que viene.
type Callback = extern "system" fn(*mut Instance, u64, u64);

pub struct Work {
    callback: Callback,
    context: u64,
    /// Cuándo toca, si es un temporizador.
    alarm: Lock<Alarm>,
}

#[derive(Clone, Copy)]
struct Alarm {
    /// En unidades de 100 ns desde el arranque.
    due: Option<i64>,
    /// Cada cuánto se repite, o cero.
    period: i64,
}

impl Work {
    fn create(callback: Callback, context: u64) -> Arc<Self> {
        let alarm = Lock::new(Alarm {
            due: None,
            period: 0,
        });
        Arc::new(Self {
            callback,
            context,
            alarm,
        })
    }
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
        (work.callback)(&mut instance, work.context, Arc::as_ptr(&work) as u64);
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
    Arc::into_raw(Work::create(callback, context))
}

/// Se puede pedir varias veces, y se hace otras tantas.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubmitThreadpoolWork(work: *const Work) {
    // SAFETY: quien llama tiene una referencia y aquí se toma otra.
    submit(unsafe { shared(work) });
}

/// Otra referencia a un trabajo del programa, que tiene la suya.
unsafe fn shared(work: *const Work) -> Arc<Work> {
    unsafe {
        Arc::increment_strong_count(work);
        Arc::from_raw(work)
    }
}

fn submit(work: Arc<Work>) {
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

/// Un trabajo de una sola vez, sin nada que cerrar después.
#[unsafe(no_mangle)]
pub extern "system" fn TrySubmitThreadpoolCallback(
    callback: Callback,
    context: u64,
    _environment: u64,
) -> Bool {
    submit(Work::create(callback, context));
    TRUE
}

// --- Temporizadores ---

struct Clock {
    /// Los que están puestos.
    timers: Vec<Arc<Work>>,
    /// Avisa al hilo de que hay cambios. Cero hasta que hay alguno.
    changed: u64,
}

static CLOCK: Lock<Clock> = Lock::new(Clock {
    timers: Vec::new(),
    changed: 0,
});

/// Pasa al grupo los que ya tocan y da lo que falta para el siguiente, en milisegundos.
fn ring() -> u32 {
    const FOREVER: u32 = u32::MAX;
    const UNITS_PER_MS: i64 = 10_000;
    let mut clock = CLOCK.lock();
    let time = uptime();
    let mut next = None;
    clock.timers.retain(|timer| {
        let mut alarm = timer.alarm.lock();
        if alarm.due.is_some_and(|due| due <= time) {
            submit(timer.clone());
            // Las veces que se hayan pasado no se recuperan.
            let again = |due: i64| (due + alarm.period).max(time);
            alarm.due = alarm.due.filter(|_| alarm.period > 0).map(again);
        }
        next = next.into_iter().chain(alarm.due).min();
        alarm.due.is_some()
    });
    match next {
        // Nunca antes de tiempo.
        Some(due) => {
            ((due - time + UNITS_PER_MS - 1) / UNITS_PER_MS).min(FOREVER as i64 - 1) as u32
        }
        None => FOREVER,
    }
}

extern "system" fn keep_time(changed: u64) -> u32 {
    loop {
        WaitForSingleObject(changed, ring());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolTimer(
    callback: Callback,
    context: u64,
    _environment: u64,
) -> *const Work {
    Arc::into_raw(Work::create(callback, context))
}

/// La hora es como la de `FILETIME` o, si es negativa, lo que falta. Nula, lo para.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimer(
    timer: *const Work,
    due: *const i64,
    period_ms: u32,
    _window: u32,
) {
    // SAFETY: el programa tiene una referencia, y `due` es nulo o válido, quizá sin alinear.
    let (timer, due) = unsafe {
        let due = (!due.is_null()).then(|| due.read_unaligned());
        (shared(timer), due)
    };
    let mut clock = CLOCK.lock();
    clock.timers.retain(|other| !Arc::ptr_eq(other, &timer));
    *timer.alarm.lock() = Alarm {
        due: due.map(|due| match due {
            ..=0 => uptime() - due,
            _ => uptime() + due - now(),
        }),
        period: period_ms as i64 * 10_000,
    };
    if due.is_none() {
        return;
    }
    clock.timers.push(timer);
    if clock.changed == 0 {
        // SAFETY: no se le pasa ningún puntero.
        clock.changed = unsafe { CreateEventW(ptr::null(), FALSE, FALSE, ptr::null()) };
        let entry = keep_time as *const () as u64;
        // SAFETY: el hilo solo recibe el aviso, que no se cierra nunca.
        let thread =
            unsafe { CreateThread(ptr::null(), 0, entry, clock.changed, 0, ptr::null_mut()) };
        CloseHandle(thread);
    }
    SetEvent(clock.changed);
}

/// Si estaba puesto, ya no llama. Puede cerrarse él mismo desde su función.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpoolTimer(timer: *const Work) {
    // SAFETY: el programa devuelve la referencia que se le dio.
    let timer = unsafe { Arc::from_raw(timer) };
    let mut clock = CLOCK.lock();
    clock.timers.retain(|other| !Arc::ptr_eq(other, &timer));
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeLibraryWhenCallbackReturns(instance: *mut Instance, module: u64) {
    // SAFETY: es el que se le ha dado a la función del trabajo, que está en marcha.
    unsafe { (*instance).library = module };
}
