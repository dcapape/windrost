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
use crate::process::Process;
use crate::stack::KernelStack;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

pub const TICKS_PER_SECOND: u64 = 100;
pub const NORMAL: u8 = 8;
const HIGHEST: u8 = 31;
const IDLE: u8 = 0;

const RFLAGS_INTERRUPTS: u64 = 1 << 9 | 1 << 1; // el bit 1 siempre vale uno

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ThreadId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitFor {
    /// Algo identificado por su dirección, como un `Mutex`.
    Key(usize),
    Exit(ThreadId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    Running,
    Sleeping {
        until: u64,
    },
    Blocked(WaitFor),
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
}

struct UserState {
    process: Arc<Process>,
    teb: u64,
    fpu: Box<FpuState>,
}

/// Con qué registros empieza un hilo de usuario.
pub struct UserEntry {
    pub rip: u64,
    pub rsp: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub teb: u64,
}

// SAFETY: el marco solo lo toca el planificador, con su cerrojo.
unsafe impl Send for Thread {}

/// Elegir hilo recorre la tabla entera: es lo más simple, y de sobra para los
/// hilos que hay por ahora.
struct Scheduler {
    threads: Vec<Option<Thread>>,
    current: usize,
    next_id: u64,
}

static SCHEDULER: SpinLock<Scheduler> = SpinLock::new(Scheduler {
    threads: Vec::new(),
    current: 0,
    next_id: 0,
});

static TICKS: AtomicU64 = AtomicU64::new(0);

type Entry = Box<dyn FnOnce() + Send>;

impl Scheduler {
    fn current(&mut self) -> &mut Thread {
        self.threads[self.current]
            .as_mut()
            .expect("el hilo actual siempre existe")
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
        });
        match self.threads.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => *slot = thread,
            None => self.threads.push(thread),
        }
        id
    }

    /// Pone listos los hilos que esperaban esto. Devuelve si alguno tiene más
    /// prioridad que el actual.
    fn wake(&mut self, event: WaitFor) -> bool {
        let mut highest = None;
        for thread in self.threads.iter_mut().flatten() {
            if thread.state == State::Blocked(event) {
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
    // La función espera la pila como la deja un `call`: alineada a 16 menos 8.
    let rsp = stack.top() - 8;
    let registers = TrapFrame {
        rip: thread_start as *const () as u64,
        cs: gdt::KERNEL_CODE as u64,
        rflags: RFLAGS_INTERRUPTS,
        rsp,
        ss: gdt::KERNEL_DATA as u64,
        rdi: argument as u64,
        ..TrapFrame::default()
    };
    Ok(start(name, priority, registers, stack, None))
}

/// Crea un hilo que empieza directamente en modo usuario.
pub fn spawn_user(process: Arc<Process>, entry: UserEntry) -> Result<ThreadId, OutOfMemory> {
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
    let user = UserState {
        process,
        teb: entry.teb,
        fpu: Box::new(FpuState::new()),
    };
    Ok(start("programa", NORMAL, registers, stack, Some(user)))
}

fn start(
    name: &'static str,
    priority: u8,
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
        let id = scheduler.add(name, priority, State::Ready, frame, Some(stack), user);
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
        if !threads.any(|t| t.id == id && t.state != State::Dead) {
            return;
        }
        scheduler.current().state = State::Blocked(WaitFor::Exit(id));
    }
    interrupts::raise_yield();
}

/// Cede la CPU a otro hilo listo de la misma prioridad, si lo hay.
pub fn yield_now() {
    interrupts::raise_yield();
}

/// Duerme al menos el tiempo pedido.
pub fn sleep_ms(ms: u64) {
    // El tic en curso ya está empezado: se suma uno para no quedarse corto.
    let duration = ms.saturating_mul(TICKS_PER_SECOND).div_ceil(1000);
    let until = ticks().saturating_add(duration + 1);
    SCHEDULER.lock().current().state = State::Sleeping { until };
    interrupts::raise_yield();
}

/// Bloquea el hilo hasta un `wake(key)`, salvo que la condición ya no se cumpla.
/// Puede volver antes de tiempo: el llamante debe comprobarla de nuevo.
pub fn block_while(key: usize, condition: impl Fn() -> bool) {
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
        scheduler.current().state = State::Blocked(WaitFor::Key(key));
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
    let current = scheduler.current();
    current.frame = frame;
    if current.state == State::Running {
        current.state = State::Ready;
    }
    if let Some(user) = &mut current.user {
        user.fpu.save();
    }

    // Se empieza por el siguiente al actual y solo gana una prioridad mayor: así
    // se turnan los hilos iguales.
    let count = scheduler.threads.len();
    let mut best: Option<(usize, u8)> = None;
    for index in (1..=count).map(|i| (scheduler.current + i) % count) {
        let Some(thread) = &mut scheduler.threads[index] else {
            continue;
        };
        if matches!(thread.state, State::Sleeping { until } if until <= now) {
            thread.state = State::Ready;
        }
        if thread.state == State::Ready && best.is_none_or(|(_, p)| thread.priority > p) {
            best = Some((index, thread.priority));
        }
    }

    let (next, _) = best.expect("el hilo inactivo siempre está listo");
    scheduler.current = next;
    let thread = scheduler.current();
    thread.state = State::Running;
    // Los hilos del núcleo usan siempre la raíz del núcleo: así se puede liberar
    // la de un proceso terminado desde cualquiera de ellos.
    let root = match &thread.user {
        Some(user) => {
            user.fpu.restore();
            cpu::set_gs_base(user.teb);
            user.process.root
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
            let is_dead = |t: &Thread| t.state == State::Dead;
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

/// Proceso del hilo actual, si es de usuario.
pub fn current_process() -> Option<Arc<Process>> {
    let mut scheduler = SCHEDULER.lock();
    let user = scheduler.current().user.as_ref()?;
    Some(user.process.clone())
}

/// Nombre del hilo actual, para los mensajes de error.
pub fn current_name() -> &'static str {
    match SCHEDULER.try_lock() {
        Some(mut scheduler) if !scheduler.threads.is_empty() => scheduler.current().name,
        _ => "desconocido",
    }
}
