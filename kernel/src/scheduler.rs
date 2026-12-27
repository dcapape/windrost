//! Planificador con expropiación. Como en NT, hay prioridades de 0 a 31: corren
//! siempre los hilos listos de mayor prioridad, y los iguales se turnan.
//!
//! Hay una sola tabla de hilos para todos los procesadores, con un cerrojo. Cuando un
//! hilo pasa a estar listo se le busca sitio: un procesador sin nada que hacer o, si no,
//! el que corra el hilo de menor prioridad.
//!
//! Que un hilo se declare bloqueado o terminado no significa que ya haya dejado su pila:
//! mientras `running` sea cierto, ningún otro procesador puede tomarlo ni liberarlo. Y el
//! cerrojo no se suelta en `switch`, sino en `arrived`, cuando el procesador está ya en la
//! pila del hilo siguiente.
//!
//! No hay herencia de prioridad: un hilo de prioridad intermedia puede retrasar a otro
//! mayor que espere un `Mutex` de un hilo menor. Para que el retraso no pase de un momento,
//! los hilos de los programas no bajan de la normal mientras están dentro del núcleo, y al
//! que lleva demasiado sin que le toque se le deja correr un tic.

use crate::arch::cpu::FpuState;
use crate::arch::interrupts::{self, TrapFrame};
use crate::arch::{apic, cpu, gdt, processor};
use crate::console;
use crate::exception;
use crate::fs;
use crate::memory::{OutOfMemory, paging};
use crate::process::{self, Process, UserThread};
use crate::stack::KernelStack;
use crate::sync::SpinLock;
use crate::time;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{
    ClientId, Context, IDLE_PROCESS, ProcessorPerformanceInformation, SYSTEM_PROCESS, Status,
    SystemThreadInformation,
};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

pub const TICKS_PER_SECOND: u64 = 100;
pub const NORMAL: u8 = 8;
const HIGHEST: u8 = 31;
const IDLE: u8 = 0;
/// Lo que puede llevar listo y sin correr el hilo de un programa, y la prioridad que se le
/// da entonces: la mayor que puede tener otro.
const PATIENCE_TICKS: u64 = TICKS_PER_SECOND;
const RESCUE: u8 = 15;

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
    /// En qué procesadores puede correr: un bit por cada uno.
    affinity: u64,
    /// Si algún procesador está en su pila, aunque ya se haya bloqueado.
    running: bool,
    /// El último en el que ha corrido, que es donde es más fácil que siga lo suyo en caché.
    processor: usize,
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
    position: u64,
    /// Tic desde el que está listo, si lo está.
    ready_since: u64,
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
    next_id: u64,
    /// El último puesto que se ha dado.
    last_position: u64,
    /// Lo de cada procesador. Los que están en marcha son los primeros `count`.
    processors: [Turn; processor::MAX],
    count: usize,
}

/// Lo que hace un procesador.
#[derive(Clone, Copy)]
struct Turn {
    /// Su hilo en marcha.
    current: usize,
    /// Prioridad del hilo que se le ha pedido que atienda, si aún no lo ha hecho.
    expected: Option<u8>,
    /// Hasta cuándo se ha apuntado ya el tiempo a alguien.
    charged: i64,
    /// Lo gastado por todos desde el arranque.
    total: ProcessorPerformanceInformation,
}

static SCHEDULER: SpinLock<Scheduler> = SpinLock::new(Scheduler {
    threads: Vec::new(),
    next_id: 0,
    last_position: 0,
    processors: [Turn {
        current: 0,
        expected: None,
        charged: 0,
        total: ProcessorPerformanceInformation {
            idle_time: 0,
            kernel_time: 0,
            user_time: 0,
            reserved: [0; 2],
            interrupts: 0,
        },
    }; processor::MAX],
    count: 1,
});

static TICKS: AtomicU64 = AtomicU64::new(0);

type Entry = Box<dyn FnOnce() + Send>;

impl Scheduler {
    /// Lo de este procesador. Con el cerrojo tomado no se puede cambiar de procesador.
    fn turn(&mut self) -> &mut Turn {
        &mut self.processors[processor::index()]
    }

    fn current(&mut self) -> &mut Thread {
        let current = self.turn().current;
        self.threads[current]
            .as_mut()
            .expect("el hilo actual siempre existe")
    }

    /// Un puesto detrás de todos.
    fn next_position(&mut self) -> u64 {
        self.last_position += 1;
        self.last_position
    }

    /// Busca quién atienda a un hilo que acaba de quedar listo. Si debe ser este
    /// procesador, devuelve `true` y hay que volver a elegir hilo; si es otro, lo avisa.
    fn place(&mut self, index: usize) -> bool {
        let Some(thread) = &self.threads[index] else {
            return false;
        };
        if thread.running {
            return false; // aún no ha llegado a soltar el suyo
        }
        let (priority, affinity, last) = (thread.level(), thread.affinity, thread.processor);
        let this = processor::index();
        // Lo que corre, o va a correr, en cada uno. Entre iguales se prefiere el último en
        // el que estuvo, y después este, que no hace falta avisarlo.
        let busy = |index: usize| {
            let turn = &self.processors[index];
            let current = self.threads[turn.current].as_ref();
            let current = current.map_or(IDLE, |thread| thread.priority);
            let level = turn
                .expected
                .map_or(current, |expected| expected.max(current));
            (level, index != last, index != this)
        };
        let allowed = (0..self.count).filter(|index| affinity >> index & 1 != 0);
        let Some(chosen) = allowed.min_by_key(|&index| busy(index)) else {
            return false;
        };
        if busy(chosen).0 >= priority {
            return false; // ya le tocará
        }
        self.processors[chosen].expected = Some(priority);
        if chosen == this {
            return true;
        }
        processor::notify(chosen);
        false
    }

    /// Le da un número al hilo y lo pone en la tabla. Devuelve su posición.
    fn add(&mut self, mut thread: Thread) -> usize {
        thread.id = ThreadId(self.next_id);
        thread.processor = processor::index();
        thread.position = self.next_position();
        self.next_id += 1;
        match self.threads.iter().position(Option::is_none) {
            Some(index) => {
                self.threads[index] = Some(thread);
                index
            }
            None => {
                self.threads.push(Some(thread));
                self.threads.len() - 1
            }
        }
    }

    /// Añade el hilo que ya está en marcha en este procesador.
    fn adopt(&mut self, name: &'static str, priority: u8, affinity: u64) {
        let index = self.add(Thread {
            running: true,
            ..Thread::new(name, priority, State::Running, affinity)
        });
        let turn = self.turn();
        (turn.current, turn.charged) = (index, time::uptime());
        // SAFETY: se tiene el cerrojo, que las desactiva.
        unsafe { processor::current().set_thread_name(name) };
    }

    /// Apunta al hilo actual el tiempo pasado desde la última vez. Se reparte entre el
    /// núcleo y el programa según dónde estuviera al interrumpirlo.
    fn charge(&mut self, in_user_mode: bool) {
        let now = time::uptime();
        let elapsed = now - core::mem::replace(&mut self.turn().charged, now);
        let thread = self.current();
        let is_idle = thread.priority == IDLE;
        match &thread.user {
            Some(user) => {
                user.thread.usage.add(elapsed, in_user_mode);
                user.thread.process.usage.add(elapsed, in_user_mode);
            }
            None => thread.time += elapsed,
        }
        let total = &mut self.turn().total;
        if in_user_mode {
            total.user_time += elapsed;
        } else {
            total.kernel_time += elapsed;
        }
        if is_idle {
            total.idle_time += elapsed;
        }
        total.interrupts += 1;
    }

    /// Pone listos los hilos bloqueados que elija la función. Devuelve si este procesador
    /// debe volver a elegir hilo.
    fn wake_if(&mut self, mut choose: impl FnMut(&Thread) -> bool) -> bool {
        let mut preempt = false;
        for index in 0..self.threads.len() {
            if let Some(thread) = &mut self.threads[index]
                && matches!(thread.state, State::Blocked { .. })
                && choose(thread)
            {
                thread.set_ready();
                preempt |= self.place(index);
            }
        }
        preempt
    }

    fn wake(&mut self, event: WaitFor) -> bool {
        self.wake_if(|thread| thread.waits_for(event))
    }
}

impl Thread {
    /// Sin número, registros ni pila todavía.
    fn new(name: &'static str, priority: u8, state: State, affinity: u64) -> Self {
        Self {
            id: ThreadId(0),
            name,
            priority,
            state,
            affinity,
            running: false,
            processor: 0,
            frame: ptr::null_mut(),
            stack: None,
            user: None,
            time: 0,
            switches: 0,
            position: 0,
            ready_since: ticks(),
        }
    }

    fn set_ready(&mut self) {
        self.state = State::Ready;
        self.ready_since = ticks();
    }

    /// Si al continuar volvería al programa. No debe estar en marcha.
    fn is_outside_kernel(&self) -> bool {
        // SAFETY: es el marco guardado de un hilo parado, en su propia pila.
        self.user.is_some() && unsafe { (*self.frame).cs } & 3 == 3
    }

    /// Prioridad con la que se le busca sitio estando listo. No debe estar en marcha.
    fn level(&self) -> u8 {
        if self.user.is_none() {
            self.priority
        } else if ticks() - self.ready_since >= PATIENCE_TICKS {
            RESCUE.max(self.priority)
        } else if self.is_outside_kernel() {
            self.priority
        } else {
            NORMAL.max(self.priority)
        }
    }

    fn waits_for(&self, event: WaitFor) -> bool {
        matches!(self.state, State::Blocked { on: Some(on), .. } if on.matches(event))
    }

    /// Si es de ese proceso y además lo elige la función.
    fn belongs_to(&self, process: &Process, choose: impl Fn(&UserThread) -> bool) -> bool {
        self.user
            .as_ref()
            .is_some_and(|user| ptr::eq(&*user.thread.process, process) && choose(&user.thread))
    }
}

/// Convierte el código que se está ejecutando en el primer hilo.
pub fn init() -> Result<(), OutOfMemory> {
    SCHEDULER.lock().adopt("inicio", NORMAL, u64::MAX);
    spawn_with("inactivo", IDLE, Box::new(|| idle()), 1)?;
    Ok(())
}

/// Une el procesador que lo llama, cuyo código en marcha será su hilo inactivo. Después
/// debe pasar a `idle`.
pub fn add_processor() {
    let mut scheduler = SCHEDULER.lock();
    let index = processor::index();
    scheduler.adopt("inactivo", IDLE, 1 << index);
    scheduler.count = index + 1;
}

/// Lo que hace un procesador cuando no hay nada que hacer.
pub fn idle() -> ! {
    loop {
        reap();
        wait_for_disk();
        // SAFETY: este hilo no tiene ningún cerrojo.
        unsafe { cpu::wait_for_interrupt() };
    }
}

/// Una petición pequeña al disco dura menos de lo que tarda en despertar una CPU dormida,
/// sobre todo si es virtual. Cuando hay una en marcha, y nada más que hacer, se le da un
/// momento antes de dormir. La interrupción quita la CPU a este hilo.
fn wait_for_disk() {
    const PATIENCE: i64 = 1000; // 100 µs
    let start = time::uptime();
    while fs::is_busy() && time::uptime() - start < PATIENCE {
        core::hint::spin_loop();
    }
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
    spawn_with(name, priority, Box::new(entry), current_affinity())
}

fn spawn_with(
    name: &'static str,
    priority: u8,
    entry: Entry,
    affinity: u64,
) -> Result<ThreadId, OutOfMemory> {
    let stack = KernelStack::new()?;
    let argument = Box::into_raw(Box::new(entry));
    let mut registers = kernel_frame(thread_start as *const () as u64, &stack);
    registers.rdi = argument as u64;
    let thread = Thread::new(name, priority, State::Ready, affinity);
    Ok(start(thread, registers, stack))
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
    let user = Some(UserState {
        thread,
        fpu: Box::new(FpuState::new()),
    });
    let thread = Thread {
        user,
        ..Thread::new("programa", NORMAL, state, u64::MAX)
    };
    start(thread, registers, stack);
    Ok(())
}

fn start(mut thread: Thread, registers: TrapFrame, stack: KernelStack) -> ThreadId {
    reap();
    let frame = (stack.top() - 256) as *mut TrapFrame;
    // SAFETY: es la parte alta de una pila recién mapeada que nadie usa.
    unsafe { frame.write(registers) };
    (thread.frame, thread.stack) = (frame, Some(stack));
    let ready = matches!(thread.state, State::Ready);
    let (id, preempt) = {
        let mut scheduler = SCHEDULER.lock();
        if let Some(user) = &thread.user {
            // Con el cerrojo: quien las cambie después ya encontrará este hilo en la tabla.
            thread.affinity = user.thread.process.affinity();
            thread.priority = user.thread.priority();
        }
        let id = ThreadId(scheduler.next_id);
        let index = scheduler.add(thread);
        (id, ready && scheduler.place(index))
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
        // No hace falta mirar si hay que ceder la CPU: se cede ahora mismo.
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

/// Despierta solo a uno de los hilos bloqueados en `key`: el de mayor prioridad.
pub fn wake_one(key: usize) {
    if console::panicking() {
        return;
    }
    let preempt = {
        let mut scheduler = SCHEDULER.lock();
        let waiting = |thread: &&Thread| thread.waits_for(WaitFor::Key(key));
        let threads = scheduler.threads.iter().flatten().filter(waiting);
        // Entre iguales, `max_by_key` da el último, y se quiere el primero.
        let chosen = threads.rev().max_by_key(|thread| thread.priority);
        let chosen = chosen.map(|thread| thread.id);
        scheduler.wake_if(|thread| Some(thread.id) == chosen)
    };
    preempt_if(preempt);
}

/// Despierta a los hilos bloqueados de un proceso para que vean que deben
/// terminar. Dentro del núcleo se comprueba siempre de nuevo lo que se esperaba.
pub fn interrupt(process: &Process) {
    interrupt_if(process, |_| true);
}

/// Como `interrupt`, solo con los hilos que elija la función.
pub fn interrupt_if(process: &Process, choose: impl Fn(&UserThread) -> bool) {
    let mut guard = SCHEDULER.lock();
    let scheduler = &mut *guard;
    let this = processor::index();
    let mut elsewhere = 0u64;
    // Se pregunta por todos, bloqueados o no: la función puede cambiarlos.
    let mut chosen = Vec::new();
    for thread in scheduler.threads.iter().flatten() {
        if thread.belongs_to(process, &choose) {
            chosen.push(thread.id);
            if thread.running && thread.processor != this {
                elsewhere |= 1 << thread.processor;
            }
        }
    }
    let preempt = scheduler.wake_if(|thread| chosen.contains(&thread.id));
    // Los que corren en otro procesador puede que no vuelvan a entrar en el núcleo por su
    // cuenta: así se enteran ya de que deben terminar.
    let others = (0..scheduler.count).filter(|index| elsewhere >> index & 1 != 0);
    others.for_each(processor::notify);
    drop(guard);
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
    TICKS.load(Ordering::Acquire)
}

/// Lo llama la interrupción del temporizador. Cada procesador tiene el suyo, pero los tics
/// los cuenta solo el primero.
pub fn tick() {
    if processor::index() == 0 {
        let next = ticks() + 1;
        apic::note_tick(next);
        TICKS.store(next, Ordering::Release);
    }
}

/// Guarda el hilo interrumpido y devuelve el marco del que debe continuar.
/// Solo se llama desde una interrupción, y al acabar esta hay que llamar a `arrived`.
pub fn switch(frame: *mut TrapFrame) -> *mut TrapFrame {
    let now = ticks();
    let mut guard = SCHEDULER.lock();
    let scheduler = &mut *guard;
    // SAFETY: es el marco que acaba de guardar la interrupción.
    scheduler.charge(unsafe { (*frame).cs } & 3 == 3);
    let position = scheduler.next_position();
    let this = processor::index();
    let before = scheduler.turn().current;
    scheduler.turn().expected = None;
    let current = scheduler.current();
    current.frame = frame;
    current.running = false;
    current.position = position;
    if matches!(current.state, State::Running) {
        current.set_ready();
    }
    if let Some(user) = &mut current.user {
        user.fpu.save();
    }

    // Entre los de igual prioridad, el que lleva más sin correr. No vale con seguir la
    // tabla desde el actual: uno de más prioridad que despertara en cada tic haría
    // que después corriera siempre el mismo.
    let count = scheduler.threads.len();
    let mut best: Option<(usize, u8, u64)> = None;
    let mut expired = false;
    for (index, slot) in scheduler.threads.iter_mut().enumerate() {
        let Some(thread) = slot else {
            continue;
        };
        if matches!(thread.state, State::Blocked { until: Some(until), .. } if until <= now) {
            thread.set_ready();
            expired = true;
        }
        // Uno al que se ha mandado parar se queda donde está si iba a volver al programa. Si
        // está dentro del núcleo, se para él mismo al salir.
        if matches!(thread.state, State::Ready)
            && !thread.running
            && let Some(user) = &thread.user
            && user.thread.is_held()
            && thread.is_outside_kernel()
        {
            thread.state = State::Blocked {
                on: Some(WaitFor::Key(user.thread.suspend_key())),
                until: None,
            };
        }
        let eligible = matches!(thread.state, State::Ready)
            && !thread.running
            && thread.affinity >> this & 1 != 0;
        if !eligible {
            continue;
        }
        let (priority, position) = (thread.level(), thread.position);
        let wins = |(_, p, o)| priority > p || priority == p && position < o;
        if best.is_none_or(wins) {
            best = Some((index, priority, position));
        }
    }

    let (next, ..) = best.expect("el hilo inactivo siempre está listo");
    scheduler.turn().current = next;
    let thread = scheduler.current();
    thread.switches += (next != before) as u32;
    thread.state = State::Running;
    thread.running = true;
    thread.processor = this;
    if scheduler.count > 1 {
        // El que se deja puede tener sitio en otro procesador, y lo mismo los demás a los
        // que se les haya acabado el plazo.
        for index in 0..count {
            let ready = |thread: &Thread| matches!(thread.state, State::Ready);
            if (index == before || expired) && scheduler.threads[index].as_ref().is_some_and(ready)
            {
                scheduler.place(index);
            }
        }
    }
    let thread = scheduler.current();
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
            cpu::set_user_gs(user.thread.teb);
            user.thread.process.root
        }
        None => paging::kernel_root(),
    };
    // SAFETY: la raíz es válida, y la pila es la de un hilo que ahora está en modo
    // usuario o que nunca pasará por él.
    unsafe {
        let processor = processor::current();
        processor.set_root(root);
        processor.set_thread_name(thread.name);
        if let Some(stack) = &thread.stack {
            processor.set_kernel_stack(stack.top());
        }
    }
    let frame = thread.frame;
    // Lo suelta `arrived`: hasta entonces se sigue en la pila del hilo anterior.
    core::mem::forget(guard);
    frame
}

/// Este procesador ya está en la pila del hilo con el que sigue. Lo llama el final de cada
/// interrupción, haya cambiado de hilo o no, con las interrupciones desactivadas.
pub extern "C" fn arrived() {
    // SAFETY: si lo tiene este procesador es por `switch`, que ha olvidado el guard: los
    // demás guards no duran más que la función que los toma.
    unsafe { SCHEDULER.release_if_held() };
}

/// Procesadores en los que puede correr el hilo actual.
fn current_affinity() -> u64 {
    SCHEDULER.lock().current().affinity
}

/// Limita los procesadores en los que puede correr el hilo actual, y los hilos del núcleo
/// que cree después. Devuelve los de antes.
pub fn set_current_affinity(affinity: u64) -> u64 {
    let before = {
        let mut scheduler = SCHEDULER.lock();
        core::mem::replace(&mut scheduler.current().affinity, affinity)
    };
    yield_now();
    before
}

/// Hace algo en el primer procesador, igual que los hilos que cree: para las pruebas y las
/// medidas en las que se quieren disputar la CPU.
pub fn on_first_processor<T>(action: impl FnOnce() -> T) -> T {
    let before = set_current_affinity(1);
    let result = action();
    set_current_affinity(before);
    result
}

/// Como `set_current_affinity`, con los hilos de un proceso que elija la función.
pub fn set_affinity(process: &Process, choose: impl Fn(&UserThread) -> bool, affinity: u64) {
    let mut preempt = false;
    {
        let mut scheduler = SCHEDULER.lock();
        let this = processor::index();
        for index in 0..scheduler.threads.len() {
            let Some(thread) = &mut scheduler.threads[index] else {
                continue;
            };
            if !thread.belongs_to(process, &choose) {
                continue;
            }
            thread.affinity = affinity;
            if !thread.running {
                if matches!(thread.state, State::Ready) {
                    preempt |= scheduler.place(index);
                }
            } else if affinity >> thread.processor & 1 == 0 {
                // Está donde ya no puede.
                match thread.processor {
                    at if at == this => preempt = true,
                    at => processor::notify(at),
                }
            }
        }
    }
    preempt_if(preempt);
}

/// Vuelve a mirar la prioridad de los hilos de un proceso que elija la función.
pub fn update_priority(process: &Process, choose: impl Fn(&UserThread) -> bool) {
    let mut preempt = false;
    {
        let mut scheduler = SCHEDULER.lock();
        let this = processor::index();
        for index in 0..scheduler.threads.len() {
            let Some(thread) = &mut scheduler.threads[index] else {
                continue;
            };
            if !thread.belongs_to(process, &choose) {
                continue;
            }
            if let Some(user) = &thread.user {
                thread.priority = user.thread.priority();
            }
            if !thread.running {
                if matches!(thread.state, State::Ready) {
                    preempt |= scheduler.place(index);
                }
            } else {
                // Puede que ahora le toque a otro.
                match thread.processor {
                    at if at == this => preempt = true,
                    at => processor::notify(at),
                }
            }
        }
    }
    preempt_if(preempt);
}

/// El hilo de un programa con ese identificador, si no ha terminado.
pub fn find(id: u64) -> Option<Arc<UserThread>> {
    let scheduler = SCHEDULER.lock();
    let users = scheduler
        .threads
        .iter()
        .flatten()
        .filter_map(|t| t.user.as_ref());
    let mut threads = users.map(|user| &user.thread);
    let found = threads.find(|thread| thread.id == id && !thread.has_exited());
    found.cloned()
}

/// Los registros con los que volverá a su programa un hilo que no es el actual. `None` si
/// está en marcha.
pub fn context(target: &UserThread) -> Result<Option<Context>, Status> {
    let scheduler = SCHEDULER.lock();
    let is_target = |thread: &UserThread| ptr::eq(thread, target);
    let mut threads = scheduler.threads.iter().flatten();
    let thread = threads.find(|thread| thread.belongs_to(&target.process, is_target));
    let (Some(thread), false) = (thread, target.has_exited()) else {
        return Err(Status::THREAD_IS_TERMINATING);
    };
    let (Some(user), Some(stack), false) = (&thread.user, &thread.stack, thread.running) else {
        return Ok(None);
    };
    let frame = match thread.is_outside_kernel() {
        true => thread.frame,
        // Al entrar en el núcleo se guardan siempre al principio de su pila.
        false => (stack.top() - size_of::<TrapFrame>() as u64) as *mut TrapFrame,
    };
    // SAFETY: está parado, así que nadie cambia su pila.
    Ok(Some(exception::context(
        unsafe { &*frame },
        user.fpu.as_ref().clone(),
    )))
}

/// Si el hilo está bloqueado esperando algo con esa clave.
pub fn is_waiting(id: u64, key: usize) -> bool {
    let scheduler = SCHEDULER.lock();
    let mut threads = scheduler.threads.iter().flatten();
    threads.any(|thread| {
        thread.waits_for(WaitFor::Key(key))
            && thread
                .user
                .as_ref()
                .is_some_and(|user| user.thread.id == id)
    })
}

/// Procesadores en los que puede correr un hilo de un programa.
pub fn affinity(target: &UserThread) -> u64 {
    let scheduler = SCHEDULER.lock();
    let is_target = |thread: &UserThread| ptr::eq(thread, target);
    let mut threads = scheduler.threads.iter().flatten();
    let found = threads.find(|thread| thread.belongs_to(&target.process, is_target));
    found.map_or(target.process.affinity(), |thread| thread.affinity)
}

/// Libera los hilos terminados.
fn reap() {
    loop {
        let dead = {
            let mut scheduler = SCHEDULER.lock();
            let is_dead = |t: &Thread| matches!(t.state, State::Dead) && !t.running;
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

/// En qué ha gastado su tiempo cada procesador desde el arranque.
pub fn processor_usage() -> Vec<ProcessorPerformanceInformation> {
    let scheduler = SCHEDULER.lock();
    let turns = &scheduler.processors[..scheduler.count];
    turns.iter().map(|turn| turn.total).collect()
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
///
/// # Safety
/// Con las interrupciones desactivadas.
pub unsafe fn current_name() -> &'static str {
    // SAFETY: lo garantiza quien llama.
    unsafe { processor::current().thread_name() }
}
