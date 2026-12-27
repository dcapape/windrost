//! Los procesadores: lo que cada uno tiene de suyo, cómo se ponen en marcha los que no
//! arrancan el sistema y cómo se avisan entre ellos.
//!
//! Dentro del núcleo, GS señala los datos del procesador en el que se está. En modo
//! usuario señala el bloque de entorno del hilo, y `swapgs` los intercambia en cada
//! entrada y salida (ver `interrupts.rs`).

use super::gdt::{self, Segments};
use super::{apic, cpu, interrupts, syscall};
use crate::limine::{self, ProcessorInfo};
use crate::memory::{PAGE_SIZE, paging};
use crate::stack::KernelStack;
use crate::{console, scheduler};
use alloc::boxed::Box;
use core::arch::asm;
use core::cell::UnsafeCell;
use core::hint::spin_loop;
use core::ops::Range;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

/// Los que caben en una máscara de afinidad.
pub const MAX: usize = 64;

/// Lo propio de un procesador.
#[repr(C)]
pub struct Processor {
    // El ensamblador usa los tres primeros campos.
    /// Su propia dirección: así se llega a él con una lectura.
    this: AtomicPtr<Processor>,
    /// Pila del núcleo del hilo que está en marcha.
    kernel_stack: AtomicU64,
    /// Donde `syscall` deja la pila del programa mientras cambia a la del núcleo.
    user_stack: AtomicU64,
    index: usize,
    apic_id: AtomicU32,
    /// Tabla de páginas que tiene activa.
    root: AtomicU64,
    /// Cuántas veces le han pedido que olvide las traducciones guardadas, y hasta cuál ha
    /// cumplido.
    flushes_wanted: AtomicU64,
    flushes_done: AtomicU64,
    segments: UnsafeCell<Segments>,
    /// El de su hilo, para los mensajes de error.
    thread_name: UnsafeCell<&'static str>,
}

/// Distancias desde GS.
pub const KERNEL_STACK: usize = 8;
pub const USER_STACK: usize = 16;

// SAFETY: lo que ven los demás son atómicos; lo otro solo lo toca el suyo.
unsafe impl Sync for Processor {}

static FIRST: Processor = Processor::new(0);
static OTHERS: [AtomicPtr<Processor>; MAX] = [const { AtomicPtr::new(ptr::null_mut()) }; MAX];
/// Los que están en marcha son los primeros `COUNT`.
static COUNT: AtomicUsize = AtomicUsize::new(1);
/// El que se está poniendo en marcha, o cero.
static STARTING: AtomicUsize = AtomicUsize::new(0);
/// Los que se han detenido por un error del núcleo.
static HALTED: AtomicUsize = AtomicUsize::new(0);

impl Processor {
    const fn new(index: usize) -> Self {
        Self {
            this: AtomicPtr::new(ptr::null_mut()),
            kernel_stack: AtomicU64::new(0),
            user_stack: AtomicU64::new(0),
            index,
            apic_id: AtomicU32::new(0),
            root: AtomicU64::new(0),
            flushes_wanted: AtomicU64::new(0),
            flushes_done: AtomicU64::new(0),
            segments: UnsafeCell::new(Segments::new()),
            thread_name: UnsafeCell::new("desconocido"),
        }
    }

    /// Lo asocia al procesador que ejecuta esto, y le pone sus segmentos. `stacks` son las
    /// de las excepciones que pueden llegar con la pila rota.
    ///
    /// # Safety
    /// Una sola vez para cada uno, y con las interrupciones desactivadas.
    unsafe fn adopt(&'static self, stacks: [u64; 3]) {
        let address = &raw const *self;
        self.this.store(address.cast_mut(), Ordering::Relaxed);
        self.root.store(cpu::cr3(), Ordering::Relaxed);
        // SAFETY: lo garantiza quien llama. Cargar los segmentos borra la base de GS.
        unsafe {
            gdt::init(&mut *self.segments.get(), stacks, self.index);
            cpu::set_kernel_gs(address as u64);
        }
    }

    /// Pila en la que el núcleo atenderá al hilo que va a continuar.
    ///
    /// # Safety
    /// Debe ser el procesador actual, con las interrupciones desactivadas; `top` es la
    /// cima de la pila del hilo.
    pub unsafe fn set_kernel_stack(&self, top: u64) {
        self.kernel_stack.store(top, Ordering::Relaxed);
        // SAFETY: nadie más toca los segmentos de este procesador.
        unsafe { (*self.segments.get()).set_kernel_stack(top) };
    }

    /// Apunta cómo se llama el hilo que va a continuar.
    ///
    /// # Safety
    /// Debe ser el procesador actual, con las interrupciones desactivadas.
    pub unsafe fn set_thread_name(&self, name: &'static str) {
        // SAFETY: nadie más lo toca, y nada puede interrumpirlo.
        unsafe { *self.thread_name.get() = name };
    }

    /// Nombre de su hilo. Se sabe sin ningún cerrojo: tras un error, el del planificador
    /// puede haberse quedado tomado por un procesador ya detenido.
    ///
    /// # Safety
    /// La misma que la de `set_thread_name`.
    pub unsafe fn thread_name(&self) -> &'static str {
        // SAFETY: nadie más lo toca, y nada puede interrumpirlo.
        unsafe { *self.thread_name.get() }
    }

    /// Cambia la tabla de páginas activa, si es otra.
    ///
    /// # Safety
    /// Debe ser el procesador actual, con las interrupciones desactivadas, y `root` una
    /// raíz con la mitad alta del núcleo.
    pub unsafe fn set_root(&self, root: u64) {
        if self.root.load(Ordering::Relaxed) == root {
            return;
        }
        // Primero se anuncia. Quien cambie después una entrada de esa tabla lo verá, y
        // avisará; lo que cambiara antes ya se lee bien al cargarla.
        self.root.store(root, Ordering::SeqCst);
        // SAFETY: lo garantiza quien llama.
        unsafe { cpu::set_cr3(root) };
    }

    /// Olvida las traducciones guardadas, si alguien lo ha pedido.
    fn serve(&self) {
        let wanted = self.flushes_wanted.load(Ordering::SeqCst);
        if self.flushes_done.load(Ordering::Relaxed) != wanted {
            cpu::flush_all();
            self.flushes_done.store(wanted, Ordering::Release);
        }
    }
}

/// Datos del procesador actual. Con las interrupciones activadas, el hilo puede estar ya
/// en otro cuando los use.
pub fn current() -> &'static Processor {
    let pointer: *const Processor;
    // SAFETY: GS señala un `Processor` desde lo primero que hace cada procesador, y
    // ninguno se libera.
    unsafe {
        asm!("mov {}, gs:[0]", out(reg) pointer, options(nostack, readonly, preserves_flags));
        &*pointer
    }
}

/// Número del procesador actual, con la misma advertencia que `current`.
pub fn index() -> usize {
    current().index
}

/// Cuántos hay en marcha.
pub fn count() -> usize {
    COUNT.load(Ordering::Acquire)
}

/// Un bit por cada procesador en marcha.
pub fn all() -> u64 {
    u64::MAX >> (MAX - count())
}

fn get(index: usize) -> &'static Processor {
    match index {
        0 => &FIRST,
        // SAFETY: los que se han puesto en marcha tienen datos, que no se liberan.
        _ => unsafe { &*OTHERS[index].load(Ordering::Acquire) },
    }
}

/// Lo primero de todo: los cerrojos necesitan saber en qué procesador están.
///
/// # Safety
/// Una sola vez, al arrancar y con las interrupciones desactivadas.
pub unsafe fn init() {
    // SAFETY: lo garantiza quien llama.
    unsafe { FIRST.adopt(gdt::first_stacks()) };
}

/// Pone en marcha los demás. Devuelve cuántos hay en total.
pub fn start_others() -> usize {
    const PATIENCE_MS: u64 = 1000;
    FIRST.apic_id.store(apic::id(), Ordering::Relaxed);
    for info in limine::processors() {
        let index = count();
        if info.apic_id == FIRST.apic_id.load(Ordering::Relaxed) || index == MAX {
            continue;
        }
        let processor = Processor::new(index);
        processor.apic_id.store(info.apic_id, Ordering::Relaxed);
        OTHERS[index].store(Box::into_raw(Box::new(processor)), Ordering::Release);
        STARTING.store(index, Ordering::Release);
        info.start(enter);
        // De uno en uno, para que los números salgan seguidos.
        let limit = scheduler::deadline(PATIENCE_MS);
        while count() == index {
            let late = scheduler::ticks() >= limit;
            // Quien cambia `STARTING` decide: después ya no puede unirse.
            if late
                && STARTING
                    .compare_exchange(index, 0, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                return index;
            }
            spin_loop();
        }
    }
    count()
}

/// Donde empieza cada uno de los demás, en una pila que le da Limine y con las
/// interrupciones desactivadas.
unsafe extern "C" fn enter(_info: *const ProcessorInfo) -> ! {
    let index = STARTING.load(Ordering::Acquire);
    if index == 0
        || STARTING
            .compare_exchange(index, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
    {
        cpu::halt(); // ha llegado tarde
    }
    let processor = get(index);
    // SAFETY: es el orden del arranque, y cada procesador pasa por aquí una vez.
    unsafe {
        // La tabla de Limine no lleva las pilas: primero la del núcleo.
        cpu::set_cr3(paging::kernel_root());
        processor.adopt([0; 3]);
        interrupts::load();
        syscall::init();
    }
    let stacks = [(); 3].map(|_| KernelStack::new().expect("sin memoria para las pilas"));
    // SAFETY: nadie más toca estos segmentos. Las pilas no se liberan nunca.
    unsafe {
        (*processor.segments.get()).set_stacks(stacks.each_ref().map(KernelStack::top));
    }
    core::mem::forget(stacks);
    apic::start_timer();
    scheduler::add_processor();
    COUNT.store(index + 1, Ordering::Release);
    // Hasta ahora nadie le avisaba de los cambios en las tablas.
    fence(Ordering::SeqCst);
    cpu::flush_all();
    scheduler::idle()
}

/// Hace que otro procesador vuelva a elegir hilo.
pub fn notify(index: usize) {
    apic::send(get(index).apic_id.load(Ordering::Relaxed), interrupts::WAKE);
}

/// Hace que ningún procesador recuerde cómo estaban unas páginas de esa tabla. Hay que
/// llamarlo después de cambiarlas y antes de dar otro uso a la memoria que tenían.
pub fn forget(root: u64, pages: Range<u64>) {
    /// Con más, sale a cuenta olvidarlo todo.
    const FEW: u64 = 32;
    let interrupts = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    let this = current();
    // Las direcciones del núcleo son las mismas en todas las tablas.
    let of_kernel = pages.start >> 63 != 0;
    let concerns = |other: &Processor| of_kernel || other.root.load(Ordering::SeqCst) == root;
    if concerns(this) {
        if (pages.end - pages.start) / PAGE_SIZE <= FEW {
            pages.step_by(PAGE_SIZE as usize).for_each(cpu::flush_page);
        } else {
            cpu::flush_all();
        }
    }
    // El cambio debe verse antes de mirar qué tabla usa cada uno (ver `set_root`).
    fence(Ordering::SeqCst);
    let mut tickets = [0; MAX];
    let others = (0..count()).filter(|&index| index != this.index);
    for index in others.clone() {
        let other = get(index);
        if concerns(other) {
            tickets[index] = other.flushes_wanted.fetch_add(1, Ordering::SeqCst) + 1;
            apic::send(other.apic_id.load(Ordering::Relaxed), interrupts::FORGET);
        }
    }
    for index in others {
        while get(index).flushes_done.load(Ordering::Acquire) < tickets[index] {
            if console::panicking() {
                break; // puede estar ya detenido
            }
            // El otro puede estar esperando lo mismo de este.
            this.serve();
            spin_loop();
        }
    }
    if interrupts {
        // SAFETY: estaban activadas.
        unsafe { cpu::enable_interrupts() };
    }
}

/// Atiende lo que hayan pedido los demás. Lo llaman la interrupción y quien espere algo
/// con las interrupciones desactivadas.
pub fn serve() {
    current().serve();
}

/// Detiene a los demás para siempre, estén como estén, y espera a que lo hagan.
pub fn halt_others() {
    let this = index();
    let others = (0..count()).filter(|&index| index != this);
    for index in others.clone() {
        apic::send_nmi(get(index).apic_id.load(Ordering::Relaxed));
    }
    // Aquí ya no hay reloj. Con esto sobra, y si alguno no contesta se sigue igual.
    for _ in 0..100_000_000 {
        if HALTED.load(Ordering::Acquire) >= others.clone().count() {
            break;
        }
        spin_loop();
    }
}

/// Lo que hace cada uno cuando se le detiene.
pub fn halt() -> ! {
    HALTED.fetch_add(1, Ordering::Release);
    cpu::halt()
}
