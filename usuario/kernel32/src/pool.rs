//! Trabajos que hace un grupo de hilos compartido por todo el programa, en cuanto se piden o
//! a una hora.

use crate::file::CloseHandle;
use crate::module::FreeLibrary;
use crate::native::{NtQueueApcThread, RtlWaitOnAddress, RtlWakeAddressAll};
use crate::sync::{
    CreateEventW, CreateSemaphoreW, INFINITE, LeaveCriticalSection, ReleaseMutex, ReleaseSemaphore,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use crate::thread::{CreateThread, GetCurrentThreadId, OpenThread};
use crate::time::{now, uptime};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Lo que recibe la función de un trabajo para pedir cosas al acabar. Lo que no se ha pedido
/// es cero.
#[derive(Default)]
pub struct Instance {
    /// DLL que hay que soltar cuando vuelva.
    library: u64,
    event: u64,
    mutex: u64,
    semaphore: u64,
    count: u32,
    section: u64,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: son del programa, que ha pedido que se haga esto cuando su función vuelva.
        unsafe {
            if self.section != 0 {
                LeaveCriticalSection(self.section);
            }
            if self.semaphore != 0 {
                ReleaseSemaphore(self.semaphore, self.count as i32, ptr::null_mut());
            }
        }
        if self.mutex != 0 {
            ReleaseMutex(self.mutex);
        }
        if self.event != 0 {
            SetEvent(self.event);
        }
        if self.library != 0 {
            FreeLibrary(self.library);
        }
    }
}

/// Recibe lo que se le dio y el trabajo del que viene. Lo último solo es para las esperas:
/// cómo ha acabado. Las demás funciones no miran ese registro.
type Callback = extern "system" fn(*mut Instance, u64, u64, u32);

/// Las funciones que puede tener un trabajo, según con qué se haya creado.
#[derive(Clone, Copy)]
enum Action {
    Modern(Callback),
    /// `QueueUserWorkItem`.
    Item(extern "system" fn(u64) -> u32),
    /// `CreateTimerQueueTimer`. Le dice que ha sido la hora.
    Clock(extern "system" fn(u64, u8)),
}

pub struct Work {
    action: Action,
    context: u64,
    /// Cuándo toca, si es un temporizador.
    alarm: Lock<Alarm>,
    /// Qué objeto mira, si es una espera.
    watch: Lock<Watch>,
    /// Las veces que está pedido o en marcha.
    active: AtomicU32,
    /// Suceso que hay que activar cuando no quede ninguna, o cero.
    notify: AtomicU64,
    group: Option<Arc<Group>>,
}

#[derive(Clone, Copy)]
struct Alarm {
    /// En unidades de 100 ns desde el arranque.
    due: Option<i64>,
    /// Cada cuánto se repite, o cero.
    period: i64,
}

/// `TP_CALLBACK_ENVIRON`, hasta lo que se usa. El grupo de hilos propio se admite, pero
/// todos los trabajos van al mismo.
#[repr(C)]
pub struct Environment {
    version: u32,
    pool: u64,
    group: *const Group,
    cancelled: Option<extern "system" fn(u64, u64)>,
}

/// Trabajos que se cierran todos a la vez.
pub struct Group {
    members: Lock<Vec<Member>>,
}

struct Member {
    work: *const Work,
    cancelled: Option<extern "system" fn(u64, u64)>,
}

// SAFETY: solo es la referencia del programa, que se puede soltar desde cualquier hilo.
unsafe impl Send for Member {}

impl Work {
    fn new(action: Action, context: u64, group: Option<Arc<Group>>) -> Arc<Self> {
        Arc::new(Self {
            action,
            context,
            alarm: Lock::new(Alarm {
                due: None,
                period: 0,
            }),
            watch: Lock::new(Watch::default()),
            active: AtomicU32::new(0),
            notify: AtomicU64::new(0),
            group,
        })
    }

    /// Con la referencia que se queda el programa.
    unsafe fn create(action: Action, context: u64, environment: *const Environment) -> *const Self {
        let environment = unsafe { environment.as_ref() };
        let group = environment.filter(|environment| !environment.group.is_null());
        let shared = group.map(|environment| unsafe {
            Arc::increment_strong_count(environment.group);
            Arc::from_raw(environment.group)
        });
        let work = Arc::into_raw(Self::new(action, context, shared.clone()));
        if let (Some(shared), Some(environment)) = (shared, environment) {
            shared.members.lock().push(Member {
                work,
                cancelled: environment.cancelled,
            });
        }
        work
    }

    fn call(&self, instance: &mut Instance, result: u32) {
        match self.action {
            Action::Modern(callback) => {
                callback(instance, self.context, ptr::from_ref(self) as u64, result);
            }
            Action::Item(callback) => {
                callback(self.context);
            }
            Action::Clock(callback) => callback(self.context, TRUE as u8),
        }
    }

    /// Ha acabado una de las veces que estaba pedido.
    fn finished(&self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            let event = self.notify.swap(0, Ordering::AcqRel);
            if event != 0 {
                SetEvent(event);
            }
        }
        // SAFETY: la dirección es de este trabajo, que sigue vivo.
        unsafe { RtlWakeAddressAll(self.active.as_ptr() as u64) };
    }

    /// Olvida las veces que está pedido y aún no ha empezado. Dice si había alguna.
    fn forget(&self) -> bool {
        let mut pool = POOL.lock();
        let before = pool.pending.len();
        pool.pending.retain(|(work, _)| !ptr::eq(&**work, self));
        let forgotten = before - pool.pending.len();
        drop(pool);
        for _ in 0..forgotten {
            self.finished();
        }
        forgotten > 0
    }

    /// Espera a que no quede ninguna.
    fn settle(&self) {
        loop {
            let active = self.active.load(Ordering::Acquire);
            if active == 0 {
                return;
            }
            // SAFETY: las dos direcciones son válidas durante la espera.
            unsafe {
                let undesired = &raw const active as u64;
                RtlWaitOnAddress(self.active.as_ptr() as u64, undesired, 4, ptr::null());
            }
        }
    }

    /// Ni la hora ni el objeto que esperaba lo ponen ya en marcha.
    fn disarm(&self) {
        CLOCK.lock().timers.retain(|other| !ptr::eq(&**other, self));
        let mut watch = self.watch.lock();
        watch.closed = true;
        watch.object = 0;
        if watch.changed != 0 {
            SetEvent(watch.changed);
        }
    }

    fn leave_group(&self) {
        if let Some(group) = &self.group {
            let mut members = group.members.lock();
            members.retain(|member| !ptr::eq(member.work, self));
        }
    }
}

struct Pool {
    /// Cada uno con lo que haya que decirle.
    pending: VecDeque<(Arc<Work>, u32)>,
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
        // Puede que lo hayan olvidado entretanto.
        let Some((work, result)) = work else {
            continue;
        };
        let mut instance = Instance::default();
        work.call(&mut instance, result);
        drop(instance);
        work.finished();
    }
}

/// Las opciones de `environment` (prioridad, grupo de hilos propio) no se tienen en cuenta,
/// salvo el grupo con el que se cierra.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThreadpoolWork(
    callback: Callback,
    context: u64,
    environment: *const Environment,
) -> *const Work {
    unsafe { Work::create(Action::Modern(callback), context, environment) }
}

/// Se puede pedir varias veces, y se hace otras tantas.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubmitThreadpoolWork(work: *const Work) {
    // SAFETY: quien llama tiene una referencia y aquí se toma otra.
    submit(unsafe { shared(work) }, 0);
}

/// Otra referencia a un trabajo del programa, que tiene la suya.
unsafe fn shared(work: *const Work) -> Arc<Work> {
    unsafe {
        Arc::increment_strong_count(work);
        Arc::from_raw(work)
    }
}

fn submit(work: Arc<Work>, result: u32) {
    work.active.fetch_add(1, Ordering::AcqRel);
    let mut pool = POOL.lock();
    if pool.semaphore == 0 {
        // SAFETY: no se le pasa ningún puntero.
        pool.semaphore = unsafe { CreateSemaphoreW(ptr::null(), 0, i32::MAX, ptr::null()) };
    }
    pool.pending.push_back((work, result));
    // SAFETY: igual que arriba.
    unsafe { ReleaseSemaphore(pool.semaphore, 1, ptr::null_mut()) };
    if pool.pending.len() > pool.idle
        && pool.threads < MAXIMUM_THREADS
        && launch(run, pool.semaphore)
    {
        pool.threads += 1;
    }
}

/// Un hilo que se cuida solo. Dice si se ha podido crear.
fn launch(entry: extern "system" fn(u64) -> u32, argument: u64) -> bool {
    let entry = entry as *const () as u64;
    // SAFETY: el hilo solo recibe el argumento, y sabe qué hacer con él.
    let thread = unsafe { CreateThread(ptr::null(), 0, entry, argument, 0, ptr::null_mut()) };
    if thread != 0 {
        CloseHandle(thread);
    }
    thread != 0
}

/// Deja de ser del programa. Lo que ya se ha pedido se hace igual, y hasta entonces no
/// desaparece.
unsafe fn close(work: *const Work) -> Arc<Work> {
    // SAFETY: el programa devuelve la referencia que se le dio.
    let work = unsafe { Arc::from_raw(work) };
    work.leave_group();
    work.disarm();
    work
}

unsafe fn wait_for_callbacks(work: *const Work, cancel: Bool) {
    // SAFETY: el programa tiene una referencia.
    let work = unsafe { shared(work) };
    if cancel != FALSE {
        work.forget();
    }
    work.settle();
}

macro_rules! same_for_each_kind {
    ($($close:ident $wait:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $close(work: *const Work) {
            drop(unsafe { close(work) });
        }

        /// Espera a que vuelvan sus funciones. Con `cancel`, las que no hayan empezado ya no
        /// lo harán.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wait(work: *const Work, cancel: Bool) {
            unsafe { wait_for_callbacks(work, cancel) };
        }
    )* };
}

same_for_each_kind! {
    CloseThreadpoolWork WaitForThreadpoolWorkCallbacks
    CloseThreadpoolTimer WaitForThreadpoolTimerCallbacks
    CloseThreadpoolWait WaitForThreadpoolWaitCallbacks
}

/// Un trabajo de una sola vez, sin nada que cerrar después.
#[unsafe(no_mangle)]
pub extern "system" fn TrySubmitThreadpoolCallback(
    callback: extern "system" fn(*mut Instance, u64),
    context: u64,
    _environment: *const Environment,
) -> Bool {
    // SAFETY: solo cambian los argumentos que sobran, que van en registros que no mira.
    let callback = unsafe { core::mem::transmute::<*const (), Callback>(callback as *const ()) };
    submit(Work::new(Action::Modern(callback), context, None), 0);
    TRUE
}

/// Lo mismo desde antes de que hubiera grupos. Las opciones no cambian nada.
#[unsafe(no_mangle)]
pub extern "system" fn QueueUserWorkItem(
    callback: extern "system" fn(u64) -> u32,
    context: u64,
    _flags: u32,
) -> Bool {
    submit(Work::new(Action::Item(callback), context, None), 0);
    TRUE
}

// --- Grupos ---

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolCleanupGroup() -> *const Group {
    Arc::into_raw(Arc::new(Group {
        members: Lock::new(Vec::new()),
    }))
}

/// Espera a todos los trabajos del grupo y los cierra. De los que no hayan empezado, si se
/// cancelan, avisa a la función que diera el programa.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpoolCleanupGroupMembers(
    group: *const Group,
    cancel: Bool,
    context: u64,
) {
    // Al cerrar cada uno se vuelve a pedir el cerrojo.
    let members = core::mem::take(&mut *unsafe { &*group }.members.lock());
    for member in members {
        // SAFETY: la referencia del programa pasa a ser esta.
        let work = unsafe { close(member.work) };
        if cancel != FALSE
            && work.forget()
            && let Some(cancelled) = member.cancelled
        {
            cancelled(work.context, context);
        }
        work.settle();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpoolCleanupGroup(group: *const Group) {
    drop(unsafe { Arc::from_raw(group) });
}

/// Todos los trabajos van al mismo grupo de hilos: este solo sirve para no ser nulo.
#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpool(_reserved: u64) -> u64 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpool(_pool: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadpoolThreadMaximum(_pool: u64, _count: u32) {}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadpoolThreadMinimum(_pool: u64, _count: u32) -> Bool {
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
            submit(timer.clone(), 0);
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
pub unsafe extern "system" fn CreateThreadpoolTimer(
    callback: Callback,
    context: u64,
    environment: *const Environment,
) -> *const Work {
    unsafe { Work::create(Action::Modern(callback), context, environment) }
}

/// Lo pone para dentro de `due`, o lo para. Dice si ya estaba puesto.
fn set_timer(timer: &Arc<Work>, due: Option<i64>, period_ms: u32) -> bool {
    let mut clock = CLOCK.lock();
    let before = clock.timers.len();
    clock.timers.retain(|other| !Arc::ptr_eq(other, timer));
    let was_set = clock.timers.len() != before;
    *timer.alarm.lock() = Alarm {
        due: due.map(|due| uptime() + due),
        period: period_ms as i64 * 10_000,
    };
    if due.is_none() {
        return was_set;
    }
    clock.timers.push(timer.clone());
    if clock.changed == 0 {
        // SAFETY: no se le pasa ningún puntero.
        clock.changed = unsafe { CreateEventW(ptr::null(), FALSE, FALSE, ptr::null()) };
        launch(keep_time, clock.changed);
    }
    SetEvent(clock.changed);
    was_set
}

/// Lo que falta para una hora como la de `FILETIME`, que si es negativa ya es lo que falta.
/// Nula, no hay hora.
unsafe fn remaining(due: *const i64) -> Option<i64> {
    // SAFETY: es nula o válida, quizá sin alinear.
    let due = (!due.is_null()).then(|| unsafe { due.read_unaligned() })?;
    Some(match due {
        ..=0 => -due,
        _ => (due - now()).max(0),
    })
}

/// Con la hora nula, lo para.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimer(
    timer: *const Work,
    due: *const i64,
    period_ms: u32,
    window: u32,
) {
    unsafe { SetThreadpoolTimerEx(timer, due, period_ms, window) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimerEx(
    timer: *const Work,
    due: *const i64,
    period_ms: u32,
    _window: u32,
) -> Bool {
    // SAFETY: el programa tiene una referencia.
    unsafe { set_timer(&shared(timer), remaining(due), period_ms) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsThreadpoolTimerSet(timer: *const Work) -> Bool {
    unsafe { &*timer }.alarm.lock().due.is_some() as Bool
}

// --- Las funciones de `SetWaitableTimer` ---

/// Un temporizador del núcleo con una función, que llama el hilo que lo puso.
struct Routine {
    /// El temporizador del programa.
    handle: u64,
    /// El hilo, con permiso para dejarle cosas que hacer.
    thread: u64,
    function: extern "system" fn(u64, u32, u32),
    argument: u64,
    /// Ya no tiene que llamarse, aunque estuviera a punto.
    is_off: AtomicBool,
}

impl Drop for Routine {
    fn drop(&mut self) {
        CloseHandle(self.thread);
    }
}

type Pending = (Arc<Routine>, Arc<Work>);

static ROUTINES: Lock<Vec<Pending>> = Lock::new(Vec::new());
/// Cuántas hay, para no pedir el cerrojo cada vez que se cierra algo.
static HAS_ROUTINES: AtomicU32 = AtomicU32::new(0);

/// Se ha cerrado, parado o vuelto a poner un temporizador: su función ya no se llama.
pub fn closed(handle: u64) {
    if HAS_ROUTINES.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut gone = Vec::new();
    {
        let mut routines = ROUTINES.lock();
        while let Some(at) = routines.iter().position(|one| one.0.handle == handle) {
            gone.push(routines.swap_remove(at));
        }
        HAS_ROUTINES.store(routines.len() as u32, Ordering::Release);
    }
    // Fuera del cerrojo: al soltarlos se cierra el hilo, que vuelve a pasar por aquí.
    for (routine, work) in gone {
        routine.is_off.store(true, Ordering::Relaxed);
        set_timer(&work, None, 0);
    }
}

/// Es la hora: se le deja al hilo.
extern "system" fn hand_over(_: *mut Instance, routine: u64, _: u64, _: u32) {
    let routine = {
        let routines = ROUTINES.lock();
        let mut known = routines.iter().map(|one| &one.0);
        // Puede haberse quitado mientras llegaba.
        match known.find(|known| Arc::as_ptr(known) as u64 == routine) {
            Some(routine) => routine.clone(),
            None => return,
        }
    };
    let (thread, time) = (routine.thread, now() as u64);
    let given = Arc::into_raw(routine);
    // SAFETY: la referencia pasa al hilo, que la suelta en `run_routine`.
    unsafe {
        let start = run_routine as *const () as u64;
        if NtQueueApcThread(thread, start, given as u64, time, 0) != Status::SUCCESS {
            // El hilo ya no está.
            drop(Arc::from_raw(given));
        }
    }
}

/// Lo que hace el hilo.
extern "system" fn run_routine(routine: u64, time: u64, _: u64) {
    // SAFETY: viene de `hand_over`.
    let routine = unsafe { Arc::from_raw(routine as *const Routine) };
    if !routine.is_off.load(Ordering::Relaxed) {
        let (function, argument) = (routine.function, routine.argument);
        // El programa puede acabar el hilo desde su función.
        drop(routine);
        function(argument, time as u32, (time >> 32) as u32);
    }
}

/// Llama a una función a la hora de un temporizador. Sin función, quita la que tuviera.
pub unsafe fn call_at(
    handle: u64,
    due: *const i64,
    period: u32,
    routine: u64,
    argument: u64,
) -> Bool {
    const SET_CONTEXT: u32 = 0x10;
    closed(handle);
    if routine == 0 {
        return TRUE;
    }
    let thread = OpenThread(SET_CONTEXT, FALSE, GetCurrentThreadId());
    if thread == 0 {
        return FALSE;
    }
    let routine = Arc::new(Routine {
        handle,
        thread,
        // SAFETY: la da el programa.
        function: unsafe {
            core::mem::transmute::<u64, extern "system" fn(u64, u32, u32)>(routine)
        },
        argument,
        is_off: AtomicBool::new(false),
    });
    let context = Arc::as_ptr(&routine) as u64;
    let work = Work::new(Action::Modern(hand_over), context, None);
    {
        let mut routines = ROUTINES.lock();
        routines.push((routine, work.clone()));
        HAS_ROUTINES.store(routines.len() as u32, Ordering::Release);
    }
    // SAFETY: la hora la ha leído ya el núcleo.
    set_timer(&work, unsafe { remaining(due) }, period);
    TRUE
}

// --- Temporizadores de antes de los grupos ---

/// La cola solo sirve para borrarlos todos a la vez.
#[unsafe(no_mangle)]
pub extern "system" fn CreateTimerQueue() -> *const Group {
    CreateThreadpoolCleanupGroup()
}

/// En milisegundos. Sin cola, usa la de todos. Las opciones solo dicen en qué hilo se llama a
/// la función, salvo la de una sola vez.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateTimerQueueTimer(
    result: *mut *const Work,
    queue: *const Group,
    callback: extern "system" fn(u64, u8),
    context: u64,
    due_ms: u32,
    period_ms: u32,
    flags: u32,
) -> Bool {
    const ONLY_ONCE: u32 = 8;
    let environment = Environment {
        version: 1,
        pool: 0,
        group: queue,
        cancelled: None,
    };
    let period = if flags & ONLY_ONCE == 0 { period_ms } else { 0 };
    unsafe {
        let timer = Work::create(Action::Clock(callback), context, &environment);
        // Antes de ponerlo: su función puede usarlo.
        *result = timer;
        set_timer(&shared(timer), Some(due_ms as i64 * 10_000), period);
    }
    TRUE
}

/// Uno de una sola vez que ya haya llamado no vuelve a hacerlo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeTimerQueueTimer(
    _queue: *const Group,
    timer: *const Work,
    due_ms: u32,
    period_ms: u32,
) -> Bool {
    if timer.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    const FOREVER: u32 = u32::MAX;
    let due = (due_ms != FOREVER).then_some(due_ms as i64 * 10_000);
    unsafe { set_timer(&shared(timer), due, period_ms) };
    TRUE
}

/// Con `INVALID_HANDLE` espera a que vuelva la función, si está en marcha. Con un suceso, lo
/// activa entonces.
unsafe fn finish_deleting(work: &Work, event: u64) -> Bool {
    work.forget();
    if event == INVALID_HANDLE {
        work.settle();
        return TRUE;
    }
    work.notify.store(event, Ordering::Release);
    if work.active.load(Ordering::Acquire) != 0 {
        return fail(error::IO_PENDING);
    }
    // Si acaba de volver, puede que ya lo haya activado ella.
    let event = work.notify.swap(0, Ordering::AcqRel);
    if event != 0 {
        SetEvent(event);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteTimerQueueTimer(
    _queue: *const Group,
    timer: *const Work,
    event: u64,
) -> Bool {
    if timer.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { finish_deleting(&close(timer), event) }
}

/// Borra también sus temporizadores.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteTimerQueueEx(queue: *const Group, event: u64) -> Bool {
    if queue.is_null() {
        return fail(error::INVALID_HANDLE);
    }
    let queue = unsafe { Arc::from_raw(queue) };
    let members = core::mem::take(&mut *queue.members.lock());
    let mut busy = false;
    for member in members {
        let wait = if event == INVALID_HANDLE { event } else { 0 };
        busy |= unsafe { finish_deleting(&close(member.work), wait) } == FALSE;
    }
    if event != 0 && event != INVALID_HANDLE {
        SetEvent(event);
    }
    if busy { fail(error::IO_PENDING) } else { TRUE }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteTimerQueue(queue: *const Group) -> Bool {
    unsafe { DeleteTimerQueueEx(queue, 0) }
}

// --- Esperas ---

#[derive(Default)]
struct Watch {
    /// Lo que se espera, o cero.
    object: u64,
    /// Hasta cuándo, en unidades de 100 ns desde el arranque.
    until: Option<i64>,
    /// Avisa al hilo de que hay cambios. Cero hasta que lo hay.
    changed: u64,
    closed: bool,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThreadpoolWait(
    callback: Callback,
    context: u64,
    environment: *const Environment,
) -> *const Work {
    unsafe { Work::create(Action::Modern(callback), context, environment) }
}

/// Cada espera tiene su hilo, que se crea la primera vez que se pone.
extern "system" fn keep_watch(work: u64) -> u32 {
    const CHANGED: u32 = 0;
    const SIGNALED: u32 = 1;
    const TIMEOUT: u32 = 258;
    // SAFETY: `SetThreadpoolWaitEx` cede una referencia a este hilo.
    let work = unsafe { Arc::from_raw(work as *const Work) };
    loop {
        let (objects, until) = {
            let watch = work.watch.lock();
            if watch.closed {
                CloseHandle(watch.changed);
                return 0;
            }
            ([watch.changed, watch.object], watch.until)
        };
        let count = if objects[1] == 0 { 1 } else { 2 };
        let ms = match until {
            Some(until) if count == 2 => {
                let ms = ((until - uptime()).max(0) + 9999) / 10_000;
                ms.min(INFINITE as i64 - 1) as u32
            }
            _ => INFINITE,
        };
        // SAFETY: los identificadores están en `objects`.
        let result = unsafe { WaitForMultipleObjects(count, objects.as_ptr(), FALSE, ms) };
        if result == CHANGED {
            continue;
        }
        let mut watch = work.watch.lock();
        // Puede que justo ahora la hayan cambiado.
        if watch.closed || watch.object != objects[1] || watch.until != until {
            continue;
        }
        // Solo avisa una vez, hasta que la vuelvan a poner.
        watch.object = 0;
        drop(watch);
        match result {
            SIGNALED => submit(work.clone(), 0),
            TIMEOUT => submit(work.clone(), TIMEOUT),
            // El objeto ya no existe.
            _ => {}
        }
    }
}

/// Con el objeto cero, deja de esperar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolWait(work: *const Work, object: u64, due: *const i64) {
    unsafe { SetThreadpoolWaitEx(work, object, due, 0) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolWaitEx(
    work: *const Work,
    object: u64,
    due: *const i64,
    _reserved: u64,
) -> Bool {
    // SAFETY: el programa tiene una referencia.
    let (work, due) = unsafe { (shared(work), remaining(due)) };
    let mut watch = work.watch.lock();
    let was_set = watch.object != 0;
    watch.object = object;
    watch.until = due.map(|due| uptime() + due);
    if watch.changed != 0 {
        SetEvent(watch.changed);
    } else if object != 0 {
        // SAFETY: no se le pasa ningún puntero.
        watch.changed = unsafe { CreateEventW(ptr::null(), FALSE, FALSE, ptr::null()) };
        let given = Arc::into_raw(work.clone());
        if !launch(keep_watch, given as u64) {
            // SAFETY: el hilo no ha llegado a existir.
            drop(unsafe { Arc::from_raw(given) });
        }
    }
    was_set as Bool
}

// --- Lo que puede pedir la función de un trabajo ---

// SAFETY de todas: es el que se le ha dado a la función del trabajo, que está en marcha.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeLibraryWhenCallbackReturns(instance: *mut Instance, module: u64) {
    unsafe { (*instance).library = module };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEventWhenCallbackReturns(instance: *mut Instance, event: u64) {
    unsafe { (*instance).event = event };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseMutexWhenCallbackReturns(instance: *mut Instance, mutex: u64) {
    unsafe { (*instance).mutex = mutex };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseSemaphoreWhenCallbackReturns(
    instance: *mut Instance,
    semaphore: u64,
    count: u32,
) {
    unsafe {
        (*instance).semaphore = semaphore;
        (*instance).count = count;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LeaveCriticalSectionWhenCallbackReturns(
    instance: *mut Instance,
    section: u64,
) {
    unsafe { (*instance).section = section };
}

/// Siempre hay otro hilo para lo demás, o se crea.
#[unsafe(no_mangle)]
pub extern "system" fn CallbackMayRunLong(_instance: *mut Instance) -> Bool {
    TRUE
}

/// Solo cuenta para quien espere a que se vacíe, que espera también a este.
#[unsafe(no_mangle)]
pub extern "system" fn DisassociateCurrentThreadFromCallback(_instance: *mut Instance) {}
