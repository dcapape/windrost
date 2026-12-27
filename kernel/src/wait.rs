//! Objetos por los que un hilo puede esperar y la espera en sí, como en NT:
//! sucesos, exclusiones mutuas, semáforos, temporizadores y el final de hilos y procesos.

use crate::console::Shared;
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor};
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};

/// Protege el estado de todos los objetos: esperar por varios a la vez exige
/// verlos en un mismo instante.
static DISPATCHER: SpinLock<()> = SpinLock::new(());

pub struct Event {
    signaled: AtomicBool,
    /// Sigue activo hasta que alguien lo apague; si no, lo apaga quien lo espera.
    manual: bool,
}

pub struct Mutant {
    /// Identificador del hilo que lo tiene, o cero.
    owner: AtomicU64,
    recursion: AtomicU32,
    abandoned: AtomicBool,
}

pub struct Semaphore {
    count: AtomicI32,
    maximum: i32,
}

/// Queda activo al llegar su tic. Nadie lo vigila: quien espera por él se despierta solo a
/// esa hora.
pub struct Timer {
    /// Cuándo se activa o desde cuándo lo está. `NEVER` si no está puesto.
    due: AtomicU64,
    /// Cada cuántos tics se repite, o cero.
    period: AtomicU64,
    /// Sigue activo hasta que se vuelva a poner; si no, lo apaga quien lo espera.
    manual: bool,
}

const NEVER: u64 = u64::MAX;

/// Algo por lo que se puede esperar.
#[derive(Clone)]
pub enum Waitable {
    Event(Arc<Event>),
    Mutant(Arc<Mutant>),
    Semaphore(Arc<Semaphore>),
    Timer(Arc<Timer>),
    Thread(Arc<UserThread>),
    Process(Arc<crate::process::Process>),
    ConsoleInput(Shared),
    Messages(Arc<crate::window::Signal>),
    Port(Arc<crate::port::Port>),
    /// Los archivos: toda operación acaba antes de volver.
    Always,
}

fn key_of<T: ?Sized>(object: &T) -> usize {
    (&raw const *object).cast::<u8>() as usize
}

impl Event {
    pub fn new(manual: bool, signaled: bool) -> Self {
        Self {
            signaled: AtomicBool::new(signaled),
            manual,
        }
    }

    /// Cambia el estado y devuelve el anterior.
    pub fn set(&self, signaled: bool) -> bool {
        let before = {
            let _guard = DISPATCHER.lock();
            self.signaled.swap(signaled, Relaxed)
        };
        if signaled {
            scheduler::wake(key_of(self));
        }
        before
    }
}

impl Mutant {
    pub fn new(owner: Option<&Arc<UserThread>>) -> Arc<Self> {
        let mutant = Arc::new(Self {
            owner: AtomicU64::new(0),
            recursion: AtomicU32::new(0),
            abandoned: AtomicBool::new(false),
        });
        if let Some(thread) = owner {
            mutant.acquire(thread);
        }
        mutant
    }

    fn acquire(self: &Arc<Self>, thread: &Arc<UserThread>) {
        if self.owner.swap(thread.id, Relaxed) == 0 {
            thread.mutants.lock().push(self.clone());
        }
        self.recursion.fetch_add(1, Relaxed);
    }

    /// Lo suelta una vez y devuelve cuántas veces estaba tomado.
    pub fn release(self: &Arc<Self>, thread: &UserThread) -> Result<u32, Status> {
        let before = {
            let _guard = DISPATCHER.lock();
            if self.owner.load(Relaxed) != thread.id {
                return Err(Status::MUTANT_NOT_OWNED);
            }
            let before = self.recursion.fetch_sub(1, Relaxed);
            if before == 1 {
                self.owner.store(0, Relaxed);
                thread.mutants.lock().retain(|m| !Arc::ptr_eq(m, self));
            }
            before
        };
        if before == 1 {
            scheduler::wake(key_of(&**self));
        }
        Ok(before)
    }

    /// Su dueño ha terminado sin soltarlo.
    pub fn abandon(&self) {
        {
            let _guard = DISPATCHER.lock();
            self.owner.store(0, Relaxed);
            self.recursion.store(0, Relaxed);
            self.abandoned.store(true, Relaxed);
        }
        scheduler::wake(key_of(self));
    }
}

impl Semaphore {
    pub fn new(count: i32, maximum: i32) -> Result<Self, Status> {
        if maximum <= 0 || !(0..=maximum).contains(&count) {
            return Err(Status::INVALID_PARAMETER);
        }
        Ok(Self {
            count: AtomicI32::new(count),
            maximum,
        })
    }

    /// Suma al contador y devuelve el valor anterior.
    pub fn release(&self, count: i32) -> Result<i32, Status> {
        let before = {
            let _guard = DISPATCHER.lock();
            let before = self.count.load(Relaxed);
            if count <= 0 || count > self.maximum - before {
                return Err(Status::SEMAPHORE_LIMIT_EXCEEDED);
            }
            self.count.store(before + count, Relaxed);
            before
        };
        scheduler::wake(key_of(self));
        Ok(before)
    }
}

impl Timer {
    pub fn new(manual: bool) -> Self {
        Self {
            due: AtomicU64::new(NEVER),
            period: AtomicU64::new(0),
            manual,
        }
    }

    fn is_signaled(&self) -> bool {
        self.due.load(Relaxed) <= scheduler::ticks()
    }

    /// Lo pone para ese tic y, si no es cero, cada tantos. Devuelve si estaba activo.
    pub fn set(&self, due: u64, period: u64) -> bool {
        let before = {
            let _guard = DISPATCHER.lock();
            let before = self.is_signaled();
            self.due.store(due, Relaxed);
            self.period.store(period, Relaxed);
            before
        };
        // Quien ya lo esperaba tiene apuntada otra hora.
        scheduler::wake(key_of(self));
        before
    }

    /// Lo quita. Si ya estaba activo lo sigue estando. Devuelve si lo estaba.
    pub fn cancel(&self) -> bool {
        let _guard = DISPATCHER.lock();
        let signaled = self.is_signaled();
        if !signaled {
            self.due.store(NEVER, Relaxed);
        }
        self.period.store(0, Relaxed);
        signaled
    }

    /// Una espera ha terminado por él.
    fn consume(&self) {
        let next = match self.period.load(Relaxed) {
            0 => NEVER,
            period => {
                let late = scheduler::ticks() - self.due.load(Relaxed);
                self.due.load(Relaxed) + (late / period + 1) * period
            }
        };
        self.due.store(next, Relaxed);
    }
}

impl Waitable {
    /// A qué hora se activará solo, si es que falta.
    fn due(&self) -> Option<u64> {
        match self {
            Self::Timer(timer) => {
                Some(timer.due.load(Relaxed)).filter(|&due| due != NEVER && !timer.is_signaled())
            }
            _ => None,
        }
    }

    /// Clave con la que se despierta a quien espera por este objeto.
    fn key(&self) -> usize {
        match self {
            Self::Event(event) => key_of(&**event),
            Self::Mutant(mutant) => key_of(&**mutant),
            Self::Semaphore(semaphore) => key_of(&**semaphore),
            Self::Timer(timer) => key_of(&**timer),
            Self::Thread(thread) => thread.exit_key(),
            Self::Process(process) => process.exit_key(),
            Self::ConsoleInput(console) => console.input.wait_key(),
            Self::Messages(signal) => signal.key(),
            Self::Port(port) => port.key(),
            Self::Always => 0,
        }
    }

    fn is_signaled(&self, thread: &UserThread) -> bool {
        match self {
            Self::Event(event) => event.signaled.load(Relaxed),
            Self::Mutant(mutant) => {
                let owner = mutant.owner.load(Relaxed);
                owner == 0 || owner == thread.id
            }
            Self::Semaphore(semaphore) => semaphore.count.load(Relaxed) > 0,
            Self::Timer(timer) => timer.is_signaled(),
            Self::Thread(thread) => thread.has_exited(),
            Self::Process(process) => process.has_ended(),
            Self::ConsoleInput(console) => console.input.has_input(),
            Self::Messages(signal) => signal.is_ready(),
            Self::Port(port) => port.is_ready(),
            Self::Always => true,
        }
    }

    /// Efecto de que una espera termine por este objeto. Devuelve si estaba
    /// abandonado.
    fn consume(&self, thread: &Arc<UserThread>) -> bool {
        match self {
            Self::Event(event) if !event.manual => event.signaled.store(false, Relaxed),
            Self::Timer(timer) if !timer.manual => timer.consume(),
            Self::Mutant(mutant) => {
                mutant.acquire(thread);
                return mutant.abandoned.swap(false, Relaxed);
            }
            Self::Semaphore(semaphore) => {
                semaphore.count.fetch_sub(1, Relaxed);
            }
            _ => {}
        }
        false
    }
}

/// Espera a uno de los objetos o a todos. `until` es el tic en el que se rinde. Si
/// es avisable, también termina cuando el hilo tiene llamadas pendientes.
pub fn wait(
    thread: &Arc<UserThread>,
    objects: &[Waitable],
    all: bool,
    alertable: bool,
    until: Option<u64>,
) -> Status {
    const ABANDONED: u32 = 0x80;
    let mut keys: Vec<usize> = objects.iter().map(Waitable::key).collect();
    if alertable {
        keys.push(thread.apc_key());
    }
    let interrupted = || alertable && thread.has_apc();
    let ready = || {
        let mut signaled = objects.iter().map(|object| object.is_signaled(thread));
        if all {
            signaled.all(|s| s)
        } else {
            signaled.any(|s| s)
        }
    };
    loop {
        {
            let _guard = DISPATCHER.lock();
            // Se mira una sola vez: a lo que no protege este cerrojo, como las teclas, se le
            // puede adelantar otro procesador.
            let index = match all {
                true => ready().then_some(0),
                false => objects.iter().position(|o| o.is_signaled(thread)),
            };
            if let Some(index) = index {
                let taken = if all {
                    objects
                } else {
                    &objects[index..=index]
                };
                let abandoned = taken.iter().fold(false, |any, o| o.consume(thread) | any);
                for object in objects {
                    if let Waitable::Messages(signal) = object {
                        signal.touch();
                    }
                }
                return Status(index as u32 + if abandoned { ABANDONED } else { 0 });
            }
        }
        if thread.is_doomed() {
            return Status::THREAD_IS_TERMINATING;
        }
        if interrupted() {
            return Status::USER_APC;
        }
        if until.is_some_and(|until| scheduler::ticks() >= until) {
            return Status::TIMEOUT;
        }
        let next_timer = || objects.iter().filter_map(Waitable::due).min();
        let alarm = next_timer();
        let limit = match (until, alarm) {
            (Some(until), Some(alarm)) => Some(until.min(alarm)),
            _ => until.or(alarm),
        };
        scheduler::block(WaitFor::Any(&raw const *keys), limit, || {
            !ready() && !thread.is_doomed() && !interrupted() && next_timer() == alarm
        });
    }
}
