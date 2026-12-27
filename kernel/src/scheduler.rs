//! Planificador con expropiación. Como en NT, hay prioridades de 0 a 31: corre
//! siempre el hilo listo de mayor prioridad, y los iguales se turnan.
//!
//! No hay herencia de prioridad: un hilo de prioridad intermedia puede retrasar
//! a otro mayor que espere un `Mutex` de un hilo menor.

use crate::arch::cpu::FpuState;
use crate::arch::interrupts::{self, TrapFrame};
use crate::arch::{self, cpu, gdt};
use crate::console;
use crate::memory::{OutOfMemory, paging};
use crate::process::{self, Process, UserThread};
use crate::stack::KernelStack;
use crate::sync::SpinLock;
use crate::time;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{
    ClientId, IDLE_PROCESS, ProcessorPerformanceInformation, SYSTEM_PROCESS,
    SystemThreadInformation,
};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

pub const TICKS_PER_SECOND: u64 = 100;
pub const NORMAL: u8 = 8;
const HIGHEST: u8 = 31;
const IDLE: u8 = 0;

const RFLAGS_INTERRUPTS: u64 = 1 << 9 | 1 << 1; // el bit 1 siempre vale uno

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ThreadId(u64);

#[derive(Clone, Copy)]
pub enum WaitFor {
    /// Algo identificado por su dirección, como un `Mutex`.
    Key(usize),
    /// Cualquiera de estas claves. La lista está en la pila del hilo que espera.
    Any(*const [usize]),
    Exit(ThreadId),
}

impl WaitFor {
    fn matches(self, event: Self) -> bool {
        match (self, event) {
            (Self::Key(a), Self::Key(b)) => a == b,
            // SAFETY: el hilo sigue bloqueado, así que su pila no ha cambiado.
            (Self::Any(keys), Self::Key(key)) => unsafe { (*keys).contains(&key) },
            (Self::Exit(a), Self::Exit(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
enum State {
    Ready,
    Running,
    /// Hasta que ocurra algo o llegue un tic.
    Blocked {
        on: Option<WaitFor>,
        until: Option<u64>,
    },
    /// Terminado; falta liberar su pila, cosa que no puede hacer él mismo.
    Dead,
}

struct Thread {
    id: ThreadId,
    name: &'static str,
    priority: u8,
    state: State,
    /// Registros guardados. Solo es válido si el hilo no está en marcha.
    frame: *mut TrapFrame,
    /// `None` en el hilo de arranque, que usa la pila de Limine.
    stack: Option<KernelStack>,
    /// `None` en los hilos del núcleo.
    user: Option<UserState>,
    /// Tiempo de CPU gastado, si es del núcleo. El de los demás está en `UserThread`.
    time: i64,
    /// Veces que ha empezado a correr.
    switches: u32,
    /// Puesto en la cola: entre los de igual prioridad corre el que tenga el menor.
    turn: u64,
}

struct UserState {
    thread: Arc<UserThread>,
    fpu: Box<FpuState>,
}

/// Con qué registros empieza un hilo de usuario.
pub struct UserEntry {
    pub rip: u64,
    pub rsp: u64,
    pub rcx: u64,
    pub rdx: u64,
}

// SAFETY: el marco y las claves solo los toca el planificador, con su cerrojo.
unsafe impl Send for Thread {}

/// Elegir hilo recorre la tabla entera: es lo más simple, y de sobra para los
/// hilos que hay por ahora.
struct Scheduler {
    threads: Vec<Option<Thread>>,
    current: usize,
    next_id: u64,
    /// El último puesto que se ha dado.
    last_turn: u64,
    /// Hasta cuándo se ha apuntado ya el tiempo a alguien.
    charged: i64,
    /// Lo gastado por todos desde el arranque.
    total: ProcessorPerformanceInformation,
}

static SCHEDULER: SpinLock<Scheduler> = SpinLock::new(Scheduler {
    threads: Vec::new(),
    current: 0,
    next_id: 0,
    last_turn: 0,
    charged: 0,
    total: ProcessorPerformanceInformation {
        idle_time: 0,
        kernel_time: 0,
        user_time: 0,
        reserved: [0; 2],
        interrupts: 0,
    },
});

static TICKS: AtomicU64 = AtomicU64::new(0);

type Entry = Box<dyn FnOnce() + Send>;

impl Scheduler {
    fn current(&mut self) -> &mut Thread {
        self.threads[self.current]
            .as_mut()
            .expect("el hilo actual siempre existe")
    }

    /// Un puesto detrás de todos.
    fn next_turn(&mut self) -> u64 {
        self.last_turn += 1;
        self.last_turn
    }

    fn add(
        &mut self,
        name: &'static str,
        priority: u8,
        state: State,
        frame: *mut TrapFrame,
        stack: Option<KernelStack>,
        user: Option<UserState>,
    ) -> ThreadId {
        let id = ThreadId(self.next_id);
        self.next_id += 1;
        let thread = Some(Thread {
            id,
            name,
            priority,
            state,
            frame,
            stack,
            user,
            time: 0,
            switches: 0,
            turn: self.next_turn(),
        });
        match self.threads.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => *slot = thread,
            None => self.threads.push(thread),
        }
        id
    }

    /// Apunta al hilo actual el tiempo pasado desde la última vez. Se reparte entre el
    /// núcleo y el programa según dónde estuviera al interrumpirlo.
    fn charge(&mut self, in_user_mode: bool) {
        let now = time::uptime();
        let elapsed = now - core::mem::replace(&mut self.charged, now);
        let thread = self.current();
        let is_idle = thread.priority == IDLE;
        match &thread.user {
            Some(user) => {
                user.thread.usage.add(elapsed, in_user_mode);
                user.thread.process.usage.add(elapsed, in_user_mode);
            }
            None => thread.time += elapsed,
        }
        if in_user_mode {
            self.total.user_time += elapsed;
        } else {
            self.total.kernel_time += elapsed;
        }
        if is_idle {
            self.total.idle_time += elapsed;
        }
        self.total.interrupts += 1;
    }

    /// Pone listos los hilos que esperaban esto. Devuelve si alguno tiene más
    /// prioridad que el actual.
    fn wake(&mut self, event: WaitFor) -> bool {
        let mut highest = None;
        for thread in self.threads.iter_mut().flatten() {
            if matches!(thread.state, State::Blocked { on: Some(on), .. } if on.matches(event)) {
                thread.state = State::Ready;
                highest = highest.max(Some(thread.priority));
            }
        }
        highest.is_some_and(|priority| priority > self.current().priority)
    }
}

/// Convierte el código que se está ejecutando en el primer hilo.
pub fn init() -> Result<(), OutOfMemory> {
    SCHEDULER.lock().add(
        "inicio",
        NORMAL,
        State::Running,
        ptr::null_mut(),
        None,
        None,
    );
    spawn_with(
        "inactivo",
        IDLE,
        Box::new(|| {
            loop {
                reap();
                // SAFETY: este hilo no tiene ningún cerrojo.
                unsafe { cpu::wait_for_interrupt() };
            }
        }),
    )?;
    Ok(())
}

/// Crea un hilo. Si tiene más prioridad que el actual, empieza de inmediato.
pub fn spawn(
    name: &'static str,
    priority: u8,
    entry: impl FnOnce() + Send + 'static,
) -> Result<ThreadId, OutOfMemory> {
    assert!(
        (IDLE + 1..=HIGHEST).contains(&priority),
        "prioridad no válida: {priority}"
    );
    spawn_with(name, priority, Box::new(entry))
}

fn spawn_with(name: &'static str, priority: u8, entry: Entry) -> Result<ThreadId, OutOfMemory> {
    let stack = KernelStack::new()?;
    let argument = Box::into_raw(Box::new(entry));
    let mut registers = kernel_frame(thread_start as *const () as u64, &stack);
    registers.rdi = argument as u64;
    Ok(start(name, priority, State::Ready, registers, stack, None))
}

/// Registros para empezar una función del núcleo en una pila vacía.
fn kernel_frame(function: u64, stack: &KernelStack) -> TrapFrame {
    TrapFrame {
        rip: function,
        cs: gdt::KERNEL_CODE as u64,
        rflags: RFLAGS_INTERRUPTS,
        // La función espera la pila como la deja un `call`: alineada a 16 menos 8.
        rsp: stack.top() - 8,
        ss: gdt::KERNEL_DATA as u64,
        ..TrapFrame::default()
    }
}

/// Crea un hilo que empieza directamente en modo usuario.
pub fn spawn_user(
    thread: Arc<UserThread>,
    entry: UserEntry,
    suspended: bool,
) -> Result<(), OutOfMemory> {
    let stack = KernelStack::new()?;
    let registers = TrapFrame {
        rip: entry.rip,
        cs: gdt::USER_CODE as u64,
        rflags: RFLAGS_INTERRUPTS,
        rsp: entry.rsp,
        ss: gdt::USER_DATA as u64,
        rcx: entry.rcx,
        rdx: entry.rdx,
        ..TrapFrame::default()
    };
    let state = match suspended {
        true => State::Blocked {
            on: Some(WaitFor::Key(thread.suspend_key())),
            until: None,
        },
        false => State::Ready,
    };
    let user = UserState {
        thread,
        fpu: Box::new(FpuState::new()),
    };
    start("programa", NORMAL, state, registers, stack, Some(user));
    Ok(())
}

fn start(
    name: &'static str,
    priority: u8,
    state: State,
    registers: TrapFrame,
    stack: KernelStack,
    user: Option<UserState>,
) -> ThreadId {
    reap();
    let frame = (stack.top() - 256) as *mut TrapFrame;
    // SAFETY: es la parte alta de una pila recién mapeada que nadie usa.
    unsafe { frame.write(registers) };
    let (id, preempt) = {
        let mut scheduler = SCHEDULER.lock();
        let id = scheduler.add(name, priority, state, frame, Some(stack), user);
        (id, priority > scheduler.current().priority)
    };
    preempt_if(preempt);
    id
}

extern "C" fn thread_start(argument: *mut Entry) -> ! {
    // SAFETY: `spawn_with` cede la propiedad de la función a este hilo.
    let entry = unsafe { Box::from_raw(argument) };
    entry();
    exit()
}

/// Termina el hilo actual.
pub fn exit() -> ! {
    {
        let mut scheduler = SCHEDULER.lock();
        let thread = scheduler.current();
        assert!(
            thread.priority != IDLE,
            "el hilo inactivo no puede terminar"
        );
        thread.state = State::Dead;
        let id = thread.id;
        scheduler.wake(WaitFor::Exit(id));
    }
    interrupts::raise_yield();
    unreachable!("se ha reanudado un hilo terminado");
}

/// Espera a que termine un hilo.
pub fn join(id: ThreadId) {
    {
        let mut scheduler = SCHEDULER.lock();
        let mut threads = scheduler.threads.iter().flatten();
        if !threads.any(|t| t.id == id && !matches!(t.state, State::Dead)) {
            return;
        }
        scheduler.current().state = State::Blocked {
            on: Some(WaitFor::Exit(id)),
            until: None,
        };
    }
    interrupts::raise_yield();
}

/// Cede la CPU a otro hilo listo de la misma prioridad, si lo hay.
pub fn yield_now() {
    interrupts::raise_yield();
}

/// Tic en el que habrán pasado al menos esos milisegundos.
pub fn deadline(ms: u64) -> u64 {
    // El tic en curso ya está empezado: se suma uno para no quedarse corto.
    let duration = ms.saturating_mul(TICKS_PER_SECOND).div_ceil(1000);
    ticks().saturating_add(duration + 1)
}

/// Duerme al menos el tiempo pedido.
pub fn sleep_ms(ms: u64) {
    SCHEDULER.lock().current().state = State::Blocked {
        on: None,
        until: Some(deadline(ms)),
    };
    interrupts::raise_yield();
}

/// Bloquea el hilo hasta un `wake(key)`, salvo que la condición ya no se cumpla.
/// Puede volver antes de tiempo: el llamante debe comprobarla de nuevo.
pub fn block_while(key: usize, condition: impl Fn() -> bool) {
    block(WaitFor::Key(key), None, condition);
}

/// Como `block_while`, con cualquier tipo de espera y un tic en el que rendirse.
pub fn block(on: WaitFor, until: Option<u64>, condition: impl Fn() -> bool) {
    {
        let mut scheduler = SCHEDULER.lock();
        assert!(
            !scheduler.threads.is_empty(),
            "interbloqueo antes de que haya hilos"
        );
        // Se mira con el cerrojo tomado: así no se pierde un `wake` intermedio.
        if !condition() {
            return;
        }
        scheduler.current().state = State::Blocked {
            on: Some(on),
            until,
        };
    }
    interrupts::raise_yield();
}

/// Despierta a los hilos bloqueados en `key`.
pub fn wake(key: usize) {
    if console::panicking() {
        return; // el cerrojo del planificador podría estar tomado
    }
    let preempt = SCHEDULER.lock().wake(WaitFor::Key(key));
    preempt_if(preempt);
}

/// Despierta solo a uno de los hilos bloqueados en `key`.
pub fn wake_one(key: usize) {
    let mut scheduler = SCHEDULER.lock();
    let mut threads = scheduler.threads.iter_mut().flatten();
    let waiting = |t: &&mut Thread| matches!(t.state, State::Blocked { on: Some(on), .. } if on.matches(WaitFor::Key(key)));
    if let Some(thread) = threads.find(waiting) {
        thread.state = State::Ready;
    }
}

/// Despierta a los hilos bloqueados de un proceso para que vean que deben
/// terminar. Dentro del núcleo se comprueba siempre de nuevo lo que se esperaba.
pub fn interrupt(process: &Process) {
    interrupt_if(process, |_| true);
}

/// Como `interrupt`, solo con los hilos que elija la función.
pub fn interrupt_if(process: &Process, choose: impl Fn(&UserThread) -> bool) {
    for thread in SCHEDULER.lock().threads.iter_mut().flatten() {
        let chosen = thread.user.as_ref().is_some_and(|user| {
            core::ptr::eq(&*user.thread.process, process) && choose(&user.thread)
        });
        if chosen && matches!(thread.state, State::Blocked { .. }) {
            thread.state = State::Ready;
        }
    }
}

fn preempt_if(needed: bool) {
    // Con las interrupciones desactivadas se está en una sección crítica: el
    // cambio llegará con el siguiente tic.
    if needed && cpu::interrupts_enabled() {
        interrupts::raise_yield();
    }
}

/// Tics desde el arranque.
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

/// Lo llama la interrupción del temporizador.
pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

/// Guarda el hilo interrumpido y devuelve el marco del que debe continuar.
/// Solo se llama desde una interrupción.
pub fn switch(frame: *mut TrapFrame) -> *mut TrapFrame {
    let now = ticks();
    let mut guard = SCHEDULER.lock();
    let scheduler = &mut *guard;
    // SAFETY: es el marco que acaba de guardar la interrupción.
    scheduler.charge(unsafe { (*frame).cs } & 3 == 3);
    let turn = scheduler.next_turn();
    let current = scheduler.current();
    current.frame = frame;
    current.turn = turn;
    if matches!(current.state, State::Running) {
        current.state = State::Ready;
    }
    if let Some(user) = &mut current.user {
        user.fpu.save();
    }

    // Entre los de igual prioridad, el que lleva más sin correr. No vale con seguir la
    // tabla desde el actual: uno de más prioridad que despertara en cada tic haría
    // que después corriera siempre el mismo.
    let mut best: Option<(usize, u8, u64)> = None;
    for (index, slot) in scheduler.threads.iter_mut().enumerate() {
        let Some(thread) = slot else {
            continue;
        };
        if matches!(thread.state, State::Blocked { until: Some(until), .. } if until <= now) {
            thread.state = State::Ready;
        }
        let (priority, turn) = (thread.priority, thread.turn);
        let wins = |(_, p, t)| priority > p || priority == p && turn < t;
        if matches!(thread.state, State::Ready) && best.is_none_or(wins) {
            best = Some((index, priority, turn));
        }
    }

    let (next, ..) = best.expect("el hilo inactivo siempre está listo");
    let changes = next != scheduler.current;
    scheduler.current = next;
    let thread = scheduler.current();
    thread.switches += changes as u32;
    thread.state = State::Running;
    // Los hilos del núcleo usan siempre la raíz del núcleo: así se puede liberar
    // la de un proceso terminado desde cualquiera de ellos.
    if let Some(user) = &thread.user
        && user.thread.is_doomed()
        && let Some(stack) = &thread.stack
    {
        // Un hilo que deba terminar no vuelve al modo usuario: se le lleva a la
        // salida. Si está dentro del núcleo se le deja acabar, porque puede tener
        // cerrojos.
        // SAFETY: es el marco guardado de un hilo parado, en su propia pila.
        let frame = unsafe { &mut *thread.frame };
        if frame.cs & 3 == 3 {
            *frame = kernel_frame(process::exit_thread as *const () as u64, stack);
        }
    }
    let root = match &thread.user {
        Some(user) => {
            user.fpu.restore();
            cpu::set_gs_base(user.thread.teb);
            user.thread.process.root
        }
        None => paging::kernel_root(),
    };
    // SAFETY: la raíz es válida, y la pila es la de un hilo que ahora está en modo
    // usuario o que nunca pasará por él.
    unsafe {
        if root != cpu::cr3() {
            cpu::set_cr3(root);
        }
        if let Some(stack) = &thread.stack {
            arch::syscall::set_kernel_stack(stack.top());
        }
    }
    thread.frame
}

/// Libera los hilos terminados.
fn reap() {
    loop {
        let dead = {
            let mut scheduler = SCHEDULER.lock();
            let is_dead = |t: &Thread| matches!(t.state, State::Dead);
            scheduler
                .threads
                .iter_mut()
                .find(|slot| slot.as_ref().is_some_and(is_dead))
                .and_then(Option::take)
        };
        // La pila se libera aquí, ya sin el cerrojo.
        if dead.is_none() {
            return;
        }
    }
}

/// En qué ha gastado la CPU su tiempo desde el arranque.
pub fn processor_usage() -> ProcessorPerformanceInformation {
    SCHEDULER.lock().total
}

/// Todos los hilos, con el proceso al que pertenecen. Los del núcleo se reparten entre
/// `IDLE_PROCESS` y `SYSTEM_PROCESS`.
pub fn threads() -> Vec<SystemThreadInformation> {
    const READY: u32 = 1;
    const RUNNING: u32 = 2;
    const WAITING: u32 = 5;
    const DELAY: u64 = 4;
    const SUSPENDED: u64 = 5;
    const REQUEST: u64 = 6;
    let scheduler = SCHEDULER.lock();
    let alive = scheduler.threads.iter().flatten();
    let alive = alive.filter(|thread| !matches!(thread.state, State::Dead));
    let describe = |thread: &Thread| {
        let (state, wait_reason) = match thread.state {
            State::Ready => (READY, 0),
            State::Blocked { on: None, .. } => (WAITING, DELAY),
            State::Blocked { .. } => match &thread.user {
                Some(user) if user.thread.is_suspended() => (WAITING, SUSPENDED),
                _ => (WAITING, REQUEST),
            },
            _ => (RUNNING, 0),
        };
        let common = SystemThreadInformation {
            priority: thread.priority as i32,
            base_priority: thread.priority as i32,
            switches: thread.switches,
            state,
            wait_reason,
            ..SystemThreadInformation::default()
        };
        let Some(user) = &thread.user else {
            let process = match thread.priority {
                IDLE => IDLE_PROCESS,
                _ => SYSTEM_PROCESS,
            };
            return SystemThreadInformation {
                kernel_time: thread.time,
                created: time::boot_time(),
                // Los de los programas son múltiplos de cuatro: así no coinciden.
                id: ClientId {
                    process,
                    thread: thread.id.0 * 4 + 1,
                },
                ..common
            };
        };
        let times = user.thread.usage.times();
        SystemThreadInformation {
            kernel_time: times.kernel,
            user_time: times.user,
            created: times.created,
            start: user.thread.start,
            id: ClientId {
                process: user.thread.process.id,
                thread: user.thread.id,
            },
            ..common
        }
    };
    alive.map(describe).collect()
}

/// El hilo actual, si es de usuario.
pub fn current_thread() -> Option<Arc<UserThread>> {
    let mut scheduler = SCHEDULER.lock();
    let user = scheduler.current().user.as_ref()?;
    Some(user.thread.clone())
}

/// Nombre del hilo actual, para los mensajes de error.
pub fn current_name() -> &'static str {
    match SCHEDULER.try_lock() {
        Some(mut scheduler) if !scheduler.threads.is_empty() => scheduler.current().name,
        _ => "desconocido",
    }
}
