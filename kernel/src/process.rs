//! Procesos de usuario y sus hilos.

use crate::arch::processor;
use crate::console::{self, Shared};
use crate::fs::{self, OpenOptions};
use crate::job::{self, Job};
use crate::memory::user::AddressSpace;
use crate::object::HandleTable;
use crate::pe::Image;
use crate::scheduler::{self, UserEntry};
use crate::sync::{Mutex, SpinLock};
use crate::time;
use crate::wait::Mutant;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{
    IoCounters, NewProcess, Peb, ProcessParameters, ProcessTimes, STILL_ACTIVE, Status, Teb,
    UnicodeString, memory, priority, thread,
};
use core::mem::size_of;
use core::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};

pub struct Process {
    pub id: u64,
    pub name: String,
    /// Ruta completa del programa.
    pub path: String,
    pub usage: CpuUsage,
    pub io: IoUsage,
    /// Tabla de páginas, para el planificador, que no puede tomar un `Mutex`.
    pub root: u64,
    pub space: Mutex<AddressSpace>,
    pub handles: Mutex<HandleTable>,
    pub peb: u64,
    /// Funciones de `ntdll` a las que entra el núcleo. Cero si no está cargada.
    pub entry_points: EntryPoints,
    /// Procesos a los que se avisa a la vez de un Ctrl+Interrumpir.
    group: u64,
    /// Función que atiende los avisos de la consola, o cero.
    control_handler: AtomicU64,
    ignores_control_c: AtomicBool,
    console: Mutex<Option<Shared>>,
    parent: u64,
    /// Procesadores en los que pueden correr sus hilos.
    affinity: AtomicU64,
    /// Clase de prioridad, una de `comun::nt::priority`.
    priority_class: AtomicU8,
    ending: Ending,
    /// Uno de sus hilos espera a que acaben los demás: no debe quedar ninguno nuevo.
    closing: AtomicBool,
    /// Hilos que aún no han terminado.
    live: AtomicU32,
    ended: AtomicBool,
    /// Los trabajos en los que está, desde el que contiene a los demás.
    pub jobs: Mutex<Vec<Arc<Job>>>,
    /// Es uno de ellos el que ha acabado con él.
    pub ended_by_job: AtomicBool,
    /// Parado un momento por gastar más CPU de la que le toca.
    frozen: AtomicBool,
}

/// Si algo debe terminar, y con qué código. Van juntos: así nadie ve lo primero sin lo
/// segundo, y vale el primer código que llegue.
struct Ending(AtomicU64);

impl Ending {
    const DECIDED: u64 = 1 << 32;

    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Devuelve si lo ha decidido esta llamada.
    fn decide(&self, status: Status) -> bool {
        let value = Self::DECIDED | status.0 as u64;
        self.0
            .compare_exchange(0, value, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    fn is_decided(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    /// Código de salida, o `STILL_ACTIVE` si no se ha decidido.
    fn status(&self) -> Status {
        match self.0.load(Ordering::Acquire) {
            0 => STILL_ACTIVE,
            value => Status(value as u32),
        }
    }
}

/// Tiempo de CPU gastado, que apunta el planificador al cambiar de hilo.
pub struct CpuUsage {
    created: i64,
    /// Cero mientras siga en marcha.
    exited: AtomicI64,
    kernel: AtomicI64,
    user: AtomicI64,
}

impl CpuUsage {
    fn new() -> Self {
        Self {
            created: time::now(),
            exited: AtomicI64::new(0),
            kernel: AtomicI64::new(0),
            user: AtomicI64::new(0),
        }
    }

    pub fn add(&self, elapsed: i64, in_user_mode: bool) {
        let target = if in_user_mode {
            &self.user
        } else {
            &self.kernel
        };
        target.fetch_add(elapsed, Ordering::Relaxed);
    }

    fn finish(&self) {
        self.exited.store(time::now(), Ordering::Relaxed);
    }

    pub fn times(&self) -> ProcessTimes {
        ProcessTimes {
            created: self.created,
            exited: self.exited.load(Ordering::Relaxed),
            kernel: self.kernel.load(Ordering::Relaxed),
            user: self.user.load(Ordering::Relaxed),
        }
    }
}

/// Lo que ha leído y escrito con `NtReadFile` y `NtWriteFile`.
#[derive(Default)]
pub struct IoUsage {
    reads: AtomicU64,
    writes: AtomicU64,
    read_bytes: AtomicU64,
    write_bytes: AtomicU64,
}

impl IoUsage {
    pub fn add_read(&self, bytes: u64) {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn add_write(&self, bytes: u64) {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.write_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn counters(&self) -> IoCounters {
        IoCounters {
            reads: self.reads.load(Ordering::Relaxed),
            writes: self.writes.load(Ordering::Relaxed),
            read_bytes: self.read_bytes.load(Ordering::Relaxed),
            write_bytes: self.write_bytes.load(Ordering::Relaxed),
            ..IoCounters::default()
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct EntryPoints {
    /// Donde empieza cualquier hilo que no sea el primero.
    pub thread: u64,
    /// Quien reparte las excepciones.
    pub exception: u64,
}

/// Una llamada que un hilo atiende cuando espera y lo permite (`APC`).
#[derive(Clone, Copy)]
pub struct Apc {
    pub routine: u64,
    pub arguments: [u64; 3],
}

pub struct UserThread {
    pub id: u64,
    pub process: Arc<Process>,
    pub teb: u64,
    /// Función con la que empezó.
    pub start: u64,
    pub usage: CpuUsage,
    /// Memoria que se devuelve al terminar el hilo: su pila y su TEB.
    regions: [Option<u64>; 2],
    /// Exclusiones mutuas que tiene tomadas.
    pub mutants: SpinLock<Vec<Arc<Mutant>>>,
    apcs: SpinLock<VecDeque<Apc>>,
    apc_count: AtomicU32,
    /// Veces que se le ha mandado parar. Solo se para fuera del núcleo, donde no puede
    /// tener cerrojos.
    suspended: AtomicU32,
    /// Cuánto se aparta su prioridad de la de su proceso.
    relative_priority: AtomicI32,
    ending: Ending,
    exited: AtomicBool,
    /// Dónde espera una lectura o una escritura, o cero.
    io_key: AtomicUsize,
    /// Le han pedido que la deje.
    io_cancelled: AtomicBool,
}

/// Los identificadores de procesos y de hilos salen de la misma serie. El primero
/// que se da es el siguiente a `SYSTEM_PROCESS`.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(2);
    NEXT.fetch_add(1, Ordering::Relaxed) * 4
}

impl Process {
    pub fn new(name: &str, space: AddressSpace) -> Self {
        let id = next_id();
        Self {
            id,
            name: name.into(),
            path: String::new(),
            usage: CpuUsage::new(),
            io: IoUsage::default(),
            root: space.root(),
            space: Mutex::new(space),
            handles: Mutex::new(HandleTable::with_console(true)),
            peb: 0,
            entry_points: EntryPoints::default(),
            group: id,
            control_handler: AtomicU64::new(0),
            ignores_control_c: AtomicBool::new(false),
            console: Mutex::new(Some(Shared::MAIN)),
            parent: 0,
            affinity: AtomicU64::new(u64::MAX),
            priority_class: AtomicU8::new(priority::NORMAL),
            ending: Ending::new(),
            closing: AtomicBool::new(false),
            live: AtomicU32::new(0),
            ended: AtomicBool::new(false),
            jobs: Mutex::new(Vec::new()),
            ended_by_job: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
        }
    }

    /// Para todos sus hilos, también los que cree, hasta que se le deje seguir.
    pub fn freeze(&self, frozen: bool) {
        self.frozen.store(frozen, Ordering::Release);
        scheduler::interrupt(self);
    }

    /// Pone en marcha los hilos parados, si no se han parado más veces.
    pub fn resume(&self) {
        scheduler::interrupt_if(self, |thread| thread.release().is_some());
    }

    /// Para todos sus hilos. Hay que ponerlos en marcha tantas veces como se paren.
    pub fn suspend(&self) {
        scheduler::interrupt_if(self, |thread| thread.hold().is_ok());
    }

    pub fn priority_class(&self) -> u8 {
        self.priority_class.load(Ordering::Relaxed)
    }

    /// Prioridad de sus hilos que no pidan otra.
    pub fn base_priority(&self) -> u8 {
        match self.priority_class() {
            priority::IDLE => 4,
            priority::BELOW_NORMAL => 6,
            priority::ABOVE_NORMAL => 10,
            priority::HIGH => 13,
            _ => scheduler::NORMAL,
        }
    }

    /// Cambia la clase de prioridad. Ningún programa puede estar por encima del teclado, así
    /// que la de tiempo real se queda en alta, como en Windows sin permiso para ella.
    pub fn set_priority_class(&self, class: u8) -> Result<(), Status> {
        if !(priority::IDLE..=priority::ABOVE_NORMAL).contains(&class) {
            return Err(Status::INVALID_PARAMETER);
        }
        // Si la decide un trabajo no se cambia, y no se dice, como en Windows.
        if !job::has_fixed_priority(self) {
            self.force_priority_class(class);
        }
        Ok(())
    }

    /// La que manda el trabajo en el que está.
    pub fn force_priority_class(&self, class: u8) {
        let class = match class {
            priority::REAL_TIME => priority::HIGH,
            class => class,
        };
        self.priority_class.store(class, Ordering::Relaxed);
        scheduler::update_priority(self, |_| true);
    }

    /// Añade un hilo, que podrá correr desde ese momento salvo que se pida parado.
    pub fn start(
        self: &Arc<Self>,
        entry: UserEntry,
        id: u64,
        teb: u64,
        regions: [Option<u64>; 2],
        suspended: bool,
    ) -> Result<Arc<UserThread>, Status> {
        let thread = Arc::new(UserThread {
            id,
            process: self.clone(),
            teb,
            start: entry.rcx,
            usage: CpuUsage::new(),
            regions,
            mutants: SpinLock::new(Vec::new()),
            apcs: SpinLock::new(VecDeque::new()),
            apc_count: AtomicU32::new(0),
            suspended: AtomicU32::new(suspended as u32),
            relative_priority: AtomicI32::new(0),
            ending: Ending::new(),
            exited: AtomicBool::new(false),
            io_key: AtomicUsize::new(0),
            io_cancelled: AtomicBool::new(false),
        });
        self.live.fetch_add(1, Ordering::Relaxed);
        scheduler::spawn_user(thread.clone(), entry, suspended).map_err(|_| {
            self.live.fetch_sub(1, Ordering::Relaxed);
            Status::NO_MEMORY
        })?;
        // Quien termina el proceso, o sus otros hilos, primero lo apunta y después avisa a
        // los que hay en la tabla. Este ya está en ella: o lo ha visto, o se ve aquí.
        if self.closing.load(Ordering::Acquire) {
            thread.doom(Status::SUCCESS);
        }
        if thread.is_doomed() {
            scheduler::interrupt_if(self, |other| other.id == id);
        }
        Ok(thread)
    }

    /// Crea otro hilo con su pila y su TEB.
    pub fn create_thread(
        self: &Arc<Self>,
        start: u64,
        argument: u64,
        stack_size: u64,
        suspended: bool,
    ) -> Result<Arc<UserThread>, Status> {
        let id = next_id();
        let (stack, top, teb) = {
            let mut space = self.space.lock();
            let (stack, top) = space.reserve_stack(stack_size)?;
            let teb = create_teb(&mut space, None, self.id, id, self.peb, (stack, top))
                .inspect_err(|_| {
                    let _ = space.release(stack);
                })?;
            (stack, top, teb)
        };
        let entry = UserEntry {
            rip: self.entry_points.thread,
            rsp: top - ENTRY_FRAME,
            rcx: start,
            rdx: argument,
        };
        self.start(entry, id, teb, [Some(stack), Some(teb)], suspended)
            .inspect_err(|_| {
                let mut space = self.space.lock();
                let _ = space.release(stack);
                let _ = space.release(teb);
            })
    }

    /// Marca el proceso como terminado, cierra lo que tuviera abierto y avisa a
    /// sus hilos, que acaban en cuanto salen del núcleo.
    pub fn finish(&self, status: Status) {
        if !self.ending.decide(status) {
            return;
        }
        let open = self.handles.lock().close_all();
        scheduler::interrupt(self);
        drop(open);
    }

    /// Termina todos los hilos menos uno, y espera a que lo hagan.
    pub fn finish_others(&self, survivor: &UserThread, status: Status) {
        self.closing.store(true, Ordering::Release);
        scheduler::interrupt_if(self, |thread| {
            let other = thread.id != survivor.id;
            if other {
                thread.doom(status);
            }
            other
        });
        let waiting = || self.live.load(Ordering::Acquire) > 1 && !survivor.is_doomed();
        while waiting() {
            scheduler::block_while(self.live_key(), waiting);
        }
        // Si otro hilo ha hecho lo mismo a la vez, sigue esperando él.
        if !survivor.is_doomed() {
            self.closing.store(false, Ordering::Release);
        }
    }

    fn live_key(&self) -> usize {
        &raw const self.live as usize
    }

    pub fn is_finished(&self) -> bool {
        self.ending.is_decided()
    }

    /// Procesadores en los que pueden correr sus hilos: un bit por cada uno.
    pub fn affinity(&self) -> u64 {
        self.affinity.load(Ordering::Relaxed)
    }

    /// Cambia los de todos sus hilos y los que tendrán los nuevos.
    pub fn set_affinity(&self, affinity: u64) {
        self.affinity.store(affinity, Ordering::Relaxed);
        scheduler::set_affinity(self, |_| true, affinity);
    }

    pub fn parent(&self) -> u64 {
        self.parent
    }

    pub fn set_control_handler(&self, address: u64) {
        self.control_handler.store(address, Ordering::Relaxed);
    }

    pub fn ignore_control_c(&self, ignore: bool) {
        self.ignores_control_c.store(ignore, Ordering::Relaxed);
    }

    /// La consola a la que está unido.
    pub fn console(&self) -> Option<Shared> {
        self.console.lock().clone()
    }

    /// Lo une a una consola si no tiene ninguna.
    pub fn attach_console(&self, new: Shared) -> bool {
        let mut console = self.console.lock();
        let free = console.is_none();
        if free {
            *console = Some(new);
        }
        free
    }

    /// Lo separa de la suya, y la devuelve.
    pub fn detach_console(&self) -> Option<Shared> {
        let old = self.console.lock().take();
        if let Some(old) = &old {
            console::process_ended(old);
        }
        old
    }

    /// ¿Han terminado ya todos sus hilos?
    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    pub fn exit_key(&self) -> usize {
        &raw const self.ended as usize
    }

    /// Código de salida, o `STILL_ACTIVE` si sigue en marcha.
    pub fn exit_status(&self) -> Status {
        self.ending.status()
    }
}

/// Un hilo que espera al final de una lectura o de una escritura.
pub struct IoWait<'a>(&'a UserThread);

impl IoWait<'_> {
    /// ¿Le han pedido que la deje?
    pub fn is_cancelled(&self) -> bool {
        self.0.io_cancelled.load(Ordering::Acquire)
    }
}

impl Drop for IoWait<'_> {
    fn drop(&mut self) {
        self.0.io_key.store(0, Ordering::Release);
    }
}

impl UserThread {
    /// Empieza a esperar en una clave por algo que otro hilo puede cancelar.
    pub fn wait_io(&self, key: usize) -> IoWait<'_> {
        self.io_cancelled.store(false, Ordering::Release);
        self.io_key.store(key, Ordering::Release);
        IoWait(self)
    }

    /// Hace que deje la lectura o la escritura en la que esté esperando, si hay alguna.
    pub fn cancel_io(&self) -> bool {
        let key = self.io_key.load(Ordering::Acquire);
        if key == 0 {
            return false;
        }
        self.io_cancelled.store(true, Ordering::Release);
        scheduler::wake(key);
        true
    }

    /// ¿Debe terminar en cuanto salga del núcleo?
    pub fn is_doomed(&self) -> bool {
        self.ending.is_decided() || self.process.is_finished()
    }

    /// Le ordena terminar. Quien llama debe despertarlo si no es el actual.
    pub fn doom(&self, status: Status) {
        self.ending.decide(status);
    }

    /// Deja una llamada para cuando el hilo pueda atenderla.
    pub fn queue_apc(&self, apc: Apc) {
        {
            let mut apcs = self.apcs.lock();
            apcs.push_back(apc);
            self.apc_count.store(apcs.len() as u32, Ordering::Relaxed);
        }
        scheduler::wake(self.apc_key());
    }

    pub fn take_apc(&self) -> Option<Apc> {
        let mut apcs = self.apcs.lock();
        let apc = apcs.pop_front();
        self.apc_count.store(apcs.len() as u32, Ordering::Relaxed);
        apc
    }

    pub fn has_apc(&self) -> bool {
        self.apc_count.load(Ordering::Relaxed) > 0
    }

    pub fn apc_key(&self) -> usize {
        &raw const self.apc_count as usize
    }

    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn exit_key(&self) -> usize {
        &raw const self.exited as usize
    }

    pub fn suspend_key(&self) -> usize {
        &raw const self.suspended as usize
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended.load(Ordering::Relaxed) > 0
    }

    /// Si no debe volver al programa hasta que lo pongan en marcha.
    pub fn is_held(&self) -> bool {
        let is_frozen = self.process.frozen.load(Ordering::Acquire);
        (self.is_suspended() || is_frozen) && !self.is_doomed()
    }

    /// Apunta que debe parar. Devuelve cuántas veces estaba ya parado.
    fn hold(&self) -> Result<u32, Status> {
        const MAXIMUM: u32 = 127;
        let add = |count: u32| (count < MAXIMUM).then_some(count + 1);
        self.suspended
            .try_update(Ordering::Relaxed, Ordering::Relaxed, add)
            .map_err(|_| Status::SUSPEND_COUNT_EXCEEDED)
    }

    /// Lo contrario. Si no estaba parado, `None`.
    fn release(&self) -> Option<u32> {
        let subtract = |count: u32| count.checked_sub(1);
        self.suspended
            .try_update(Ordering::Relaxed, Ordering::Relaxed, subtract)
            .ok()
    }

    /// Lo para en cuanto salga del núcleo. Devuelve cuántas veces lo estaba.
    pub fn suspend(&self) -> Result<u32, Status> {
        if self.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        let before = self.hold()?;
        scheduler::interrupt_if(&self.process, |other| other.id == self.id);
        Ok(before)
    }

    /// Lo pone en marcha si no se ha parado más veces. Devuelve cuántas lo estaba.
    pub fn resume(&self) -> u32 {
        let before = self.release().unwrap_or(0);
        scheduler::wake(self.suspend_key());
        before
    }

    /// Espera, el propio hilo y a punto de volver al programa, a que lo pongan en marcha.
    pub fn park(&self) {
        while self.is_held() {
            scheduler::block_while(self.suspend_key(), || self.is_held());
        }
    }

    pub fn relative_priority(&self) -> i32 {
        self.relative_priority.load(Ordering::Relaxed)
    }

    pub fn priority(&self) -> u8 {
        /// La mayor de un programa que no es de tiempo real.
        const HIGHEST: i32 = 15;
        match self.relative_priority() {
            thread::LOWEST_PRIORITY => 1,
            thread::HIGHEST_PRIORITY => HIGHEST as u8,
            relative => (self.process.base_priority() as i32 + relative).clamp(1, HIGHEST) as u8,
        }
    }

    pub fn set_relative_priority(&self, relative: i32) -> Result<(), Status> {
        let extremes = [thread::LOWEST_PRIORITY, thread::HIGHEST_PRIORITY];
        if !(-2..=2).contains(&relative) && !extremes.contains(&relative) {
            return Err(Status::INVALID_PARAMETER);
        }
        self.relative_priority.store(relative, Ordering::Relaxed);
        scheduler::update_priority(&self.process, |other| other.id == self.id);
        Ok(())
    }

    pub fn exit_status(&self) -> Status {
        self.ending.status()
    }
}

/// Todos los procesos, del más antiguo al más nuevo.
static ALL: Mutex<Vec<Weak<Process>>> = Mutex::new(Vec::new());

/// Procesos en marcha.
pub fn all() -> Vec<Arc<Process>> {
    let mut all = ALL.lock();
    all.retain(|process| process.strong_count() > 0);
    let running = all.iter().filter_map(Weak::upgrade);
    running.filter(|process| !process.is_finished()).collect()
}

/// El proceso con ese identificador, aunque ya haya terminado si alguien lo conserva.
pub fn find(id: u64) -> Option<Arc<Process>> {
    let all: Vec<_> = ALL.lock().iter().filter_map(Weak::upgrade).collect();
    all.into_iter().find(|process| process.id == id)
}

/// Procesos unidos a una consola.
pub fn on_console(console: &Shared) -> Vec<Arc<Process>> {
    let mut found = all();
    found.retain(|process| process.console().as_ref() == Some(console));
    found
}

/// Avisa a los procesos de una consola, o solo a un grupo, de un Ctrl+C. Quien no
/// lo atiende, termina.
pub fn send_control(console: &Shared, event: u32, group: u64) -> bool {
    const STACK: u64 = 64 << 10;
    let mut processes = on_console(console);
    processes.retain(|process| group == 0 || process.group == group);
    for process in processes.iter().rev() {
        let ignores = process.ignores_control_c.load(Ordering::Relaxed);
        if ignores && event == comun::nt::console::CONTROL_C {
            continue;
        }
        let handled = match process.control_handler.load(Ordering::Relaxed) {
            0 => false,
            handler => process
                .create_thread(handler, event as u64, STACK, false)
                .is_ok(),
        };
        if !handled {
            process.finish(Status::CONTROL_C_EXIT);
        }
    }
    !processes.is_empty()
}

/// Termina el hilo de usuario actual.
pub fn exit_thread() -> ! {
    {
        let thread = scheduler::current_thread().expect("solo para hilos de usuario");
        let process = &thread.process;
        let mutants = core::mem::take(&mut *thread.mutants.lock());
        mutants.iter().for_each(|mutant| mutant.abandon());
        crate::window::thread_ended(&thread);
        if process.is_finished() {
            thread.doom(process.exit_status());
        } else {
            let mut space = process.space.lock();
            for region in thread.regions.into_iter().flatten() {
                let _ = space.release(region);
            }
        }
        let last = process.live.fetch_sub(1, Ordering::AcqRel) == 1;
        if last {
            // Un proceso sin hilos termina con el código del último.
            process.finish(thread.exit_status());
            process.usage.finish();
            job::process_ended(process);
            // Suelta ya su memoria, y con ella los archivos de su programa y sus DLL.
            process.space.lock().clear();
            process.ended.store(true, Ordering::Release);
            process.detach_console();
        }
        scheduler::wake(process.live_key());
        thread.usage.finish();
        thread.exited.store(true, Ordering::Release);
        scheduler::wake(thread.exit_key());
        if last {
            scheduler::wake(process.exit_key());
        }
    }
    scheduler::exit()
}

/// Espera desde el núcleo a que acabe un proceso y devuelve su código de salida.
pub fn wait(process: &Process) -> Status {
    while !process.has_ended() {
        scheduler::block_while(process.exit_key(), || !process.has_ended());
    }
    process.exit_status()
}

const SYSTEM_DLL: &str = r"C:\Windows\System32\ntdll.dll";
/// El de Windows y `HOME`, que `ssh` y otros programas nacidos en Unix buscan sin mirar
/// `USERPROFILE`. Sin `DXVK_LOG_LEVEL`, cada programa con Direct3D dejaría un archivo con sus
/// avisos en la carpeta actual. Con `GALLIVM_PERF=nopt`, lavapipe y llvmpipe compilan los
/// sombreadores en la mitad de tiempo, que es lo que más tarda al abrir un programa con ventana,
/// y a cambio dibujan algo más despacio. A los programas hechos con GPUI hay que decirles que
/// pongan la imagen en la ventana directamente, porque no hay `dcomp.dll`. `PINGET_SOURCE_MODE`
/// evita que Pinget, que aquí es `winget`, le pregunte sus fuentes al `winget` del sistema: se
/// llamaría a sí mismo sin fin. En las dos últimas carpetas del `PATH` están las órdenes de lo
/// que instalan él y Rustyard.
pub const DEFAULT_ENVIRONMENT: &str = "ALLUSERSPROFILE=C:\\ProgramData\0\
    APPDATA=C:\\Users\\usuario\\AppData\\Roaming\0COMPUTERNAME=MI-OS\0\
    ComSpec=C:\\Windows\\System32\\cmd.exe\0\
    DXVK_LOG_LEVEL=none\0\
    GALLIVM_PERF=nopt\0GPUI_DISABLE_DIRECT_COMPOSITION=1\0\
    HOME=C:\\Users\\usuario\0HOMEDRIVE=C:\0HOMEPATH=\\Users\\usuario\0\
    LOCALAPPDATA=C:\\Users\\usuario\\AppData\\Local\0OS=Windows_NT\0\
    PATH=C:\\Windows\\System32;C:\\Windows;C:\\Apps\\bin;C:\\Pruebas;C:\\Windows\\Unix;\
    C:\\Users\\usuario\\AppData\\Local\\Microsoft\\WinGet\\Links;\
    C:\\Users\\usuario\\AppData\\Local\\rustyard\\bin\0\
    PATHEXT=.COM;.EXE;.BAT;.CMD\0PINGET_SOURCE_MODE=private\0\
    PROCESSOR_ARCHITECTURE=AMD64\0ProgramData=C:\\ProgramData\0\
    ProgramFiles=C:\\Program Files\0ProgramW6432=C:\\Program Files\0\
    PUBLIC=C:\\Users\\Public\0SystemDrive=C:\0\
    SystemRoot=C:\\Windows\0TEMP=C:\\Temp\0TMP=C:\\Temp\0\
    USERNAME=usuario\0USERPROFILE=C:\\Users\\usuario\0\
    windir=C:\\Windows\0\0";
const TEB_OFFSET: u64 = 0x1000;
const TEB_SIZE: u64 = 0x2000;
const PARAMETERS_OFFSET: u64 = 0x3000;
const TEXTS_OFFSET: u64 = 0x4000;
const MAX_PATH_BYTES: u16 = 520;
/// Como tras un `call`: sitio para la vuelta y los 32 bytes del convenio.
const ENTRY_FRAME: u64 = 0x28;

fn create_teb(
    space: &mut AddressSpace,
    at: Option<u64>,
    process_id: u64,
    thread_id: u64,
    peb: u64,
    (stack_limit, stack_base): (u64, u64),
) -> Result<u64, Status> {
    let teb = match at {
        Some(address) => address,
        None => {
            let (base, _) = space.reserve(None, TEB_SIZE)?;
            space
                .commit(base, TEB_SIZE, memory::READ_WRITE)
                .inspect_err(|_| {
                    let _ = space.release(base);
                })?;
            base
        }
    };
    space.write_value(
        teb,
        &Teb {
            exception_list: 0,
            stack_base,
            stack_limit: stack_limit + crate::memory::PAGE_SIZE,
            reserved0: [0, Teb::NO_FIBER, 0],
            self_pointer: teb,
            environment: 0,
            process_id,
            thread_id,
            rpc_handle: 0,
            tls_pointer: 0,
            peb,
            last_error: 0,
        },
    )?;
    Ok(teb)
}

/// Lo que recibe un proceso nuevo de quien lo crea.
pub struct Creation<'a> {
    pub path: &'a str,
    pub command_line: &'a [u16],
    pub directory: &'a str,
    /// Cadenas acabadas en nulo, y otro más al final.
    pub environment: &'a [u16],
    pub handles: HandleTable,
    pub standard: [u64; 3],
    pub suspended: bool,
    pub parent: Option<&'a Process>,
    /// Los de `NewProcess::flags`.
    pub flags: u64,
    /// La consola en la que se abre, si se ha elegido una.
    pub console: Option<Shared>,
    /// Los trabajos en los que nace.
    pub jobs: Vec<Arc<Job>>,
}

/// Ejecuta un `.exe` en la consola y espera a que termine.
pub fn run(path: &str, arguments: &str, interactive: bool) -> Result<Status, Status> {
    let command_line = if arguments.is_empty() {
        alloc::format!("\"{path}\"")
    } else {
        alloc::format!("\"{path}\" {arguments}")
    };
    let command_line: Vec<u16> = command_line.encode_utf16().collect();
    let environment: Vec<u16> = DEFAULT_ENVIRONMENT.encode_utf16().collect();
    let (process, _) = create(Creation {
        path,
        command_line: &command_line,
        directory: r"C:\",
        environment: &environment,
        handles: HandleTable::with_console(interactive),
        standard: crate::object::STANDARD,
        suspended: false,
        parent: None,
        flags: 0,
        console: None,
        jobs: Vec::new(),
    })?;
    Ok(wait(&process))
}

/// La consola de un programa de los que la usan: la de quien lo abre, si tiene, o una nueva
/// en su propia ventana.
fn choose_console(new: &mut Creation) -> Option<Shared> {
    if let Some(console) = new.console.take() {
        new.handles.use_console(&mut new.standard, &console);
        return Some(console);
    }
    let wants_new = new.flags & NewProcess::NEW_CONSOLE != 0;
    let inherited = match new.parent {
        Some(parent) => parent.console(),
        None => Some(Shared::MAIN),
    };
    if let Some(console) = inherited.filter(|_| !wants_new) {
        return Some(console);
    }
    if !crate::desktop::is_ready() {
        return (!wants_new).then_some(Shared::MAIN);
    }
    // Uno que solo habla con el programa que lo abre no necesita ninguna ventana.
    if !wants_new && !new.handles.needs_console(&new.standard) {
        return Some(Shared::MAIN);
    }
    let console = console::create();
    console.set_title(new.path.encode_utf16().collect());
    new.handles.use_console(&mut new.standard, &console);
    Some(console)
}

/// Como en NT, el núcleo solo mapea el programa y `ntdll`; esta carga lo demás.
pub fn create(mut new: Creation) -> Result<(Arc<Process>, Arc<UserThread>), Status> {
    let load = |path: &str| {
        let (file, _) = fs::open(&alloc::format!(r"\??\{path}"), &OpenOptions::read_only())?;
        Image::open(&file)
    };
    let program = load(new.path)?;
    let library = load(SYSTEM_DLL)?;
    let start = library.find_export("LdrInitializeThunk")?;
    let thread_start = library.find_export("RtlUserThreadStart")?;
    let exception = library.find_export("KiUserExceptionDispatcher")?;
    let stack_size = program.stack_size;
    let subsystem = program.subsystem as u32;

    const GRAPHICAL: u32 = 2;
    let console = if subsystem == GRAPHICAL || new.flags & NewProcess::NO_CONSOLE != 0 {
        None
    } else {
        choose_console(&mut new)
    };

    let mut space = AddressSpace::new()?;
    let program = program.map(&mut space)?;
    let library = library.map(&mut space)?;
    let (stack, stack_top) = space.reserve_stack(stack_size)?;

    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let (path, directory) = (units(new.path), units(new.directory));
    let dll_path = units(r"C:\Windows\System32");
    let texts = 2 * (path.len() + new.command_line.len() + new.environment.len() + dll_path.len());
    let size = TEXTS_OFFSET + texts as u64 + MAX_PATH_BYTES as u64 + 64;
    let (peb, size) = space.reserve(None, size)?;
    space.commit(peb, size, memory::READ_WRITE)?;
    let parameters_at = peb + PARAMETERS_OFFSET;

    let mut next_text = peb + TEXTS_OFFSET;
    let mut add_text = |text: &[u16], reserved: u16| -> Result<UnicodeString, Status> {
        let bytes: Vec<u8> = text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        // El nulo final ya está: la memoria nueva viene a cero.
        let maximum = (bytes.len() + 2).max(reserved as usize);
        if next_text + maximum as u64 > peb + size {
            return Err(Status::INVALID_PARAMETER);
        }
        space.write(next_text, &bytes)?;
        let string = UnicodeString {
            length: bytes.len() as u16,
            maximum_length: maximum as u16,
            buffer: next_text as *mut u16,
        };
        next_text = (next_text + maximum as u64).next_multiple_of(8);
        Ok(string)
    };
    if new.command_line.len() > 32767 {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut parameters = ProcessParameters {
        maximum_length: size_of::<ProcessParameters>() as u32,
        length: size_of::<ProcessParameters>() as u32,
        flags: 1, // las direcciones ya son absolutas
        debug_flags: 0,
        console: 0,
        console_flags: 0,
        standard_input: new.standard[0],
        standard_output: new.standard[1],
        standard_error: new.standard[2],
        current_directory: add_text(&directory, MAX_PATH_BYTES)?,
        current_directory_handle: 0,
        dll_path: add_text(&dll_path, 0)?,
        image_path: add_text(&path, 0)?,
        command_line: add_text(new.command_line, 0)?,
        environment: core::ptr::null_mut(),
    };
    parameters.environment = add_text(new.environment, 0)?.buffer;
    space.write_value(parameters_at, &parameters)?;
    space.write_value(
        peb,
        &Peb {
            flags: 0,
            mutant: u64::MAX,
            image_base: program.base,
            loader_data: 0,
            parameters: parameters_at as *mut ProcessParameters,
            sub_system_data: 0,
            process_heap: 0,
        },
    )?;
    space.write_value(peb + Peb::SUBSYSTEM, &subsystem)?;
    space.write_value(peb + Peb::PROCESSORS, &(processor::count() as u32))?;

    let name = new.path.rsplit('\\').next().unwrap_or(new.path);
    let mut process = Process::new(name, space);
    process.path = new.path.into();
    process.handles = Mutex::new(new.handles);
    process.peb = peb;
    process.entry_points = EntryPoints {
        thread: library.base + thread_start,
        exception: library.base + exception,
    };
    process.console = Mutex::new(console);
    let new_group = new.flags & NewProcess::NEW_GROUP != 0;
    if let Some(parent) = new.parent {
        process.parent = parent.id;
        process.affinity = AtomicU64::new(parent.affinity());
        if !new_group {
            process.group = parent.group;
        }
        // Lo que abre un programa de poca prioridad tampoco debe estorbar.
        let class = parent.priority_class();
        if matches!(class, priority::IDLE | priority::BELOW_NORMAL) {
            process.priority_class = AtomicU8::new(class);
        }
        let ignores = new_group || parent.ignores_control_c.load(Ordering::Relaxed);
        process.ignores_control_c = AtomicBool::new(ignores);
    }
    let process = Arc::new(process);
    match (new.flags >> NewProcess::PRIORITY) as u8 {
        0 => {}
        class => process.set_priority_class(class)?,
    }
    {
        // Una referencia débil conserva la memoria de un proceso ya terminado.
        let mut all = ALL.lock();
        all.retain(|process| process.strong_count() > 0);
        all.push(Arc::downgrade(&process));
    }
    let start_first = || {
        new.jobs
            .iter()
            .try_for_each(|one| job::assign(one, &process))?;
        let id = next_id();
        let teb = create_teb(
            &mut process.space.lock(),
            Some(peb + TEB_OFFSET),
            process.id,
            id,
            peb,
            (stack, stack_top),
        )?;
        let entry = UserEntry {
            rip: library.base + start,
            rsp: stack_top - ENTRY_FRAME,
            rcx: program.entry,
            rdx: peb,
        };
        process.start(entry, id, teb, [Some(stack), None], new.suspended)
    };
    // Si no llega a empezar, tampoco sigue en ningún trabajo.
    let thread = start_first().inspect_err(|_| job::process_ended(&process))?;
    Ok((process, thread))
}
