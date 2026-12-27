//! IDT, excepciones y reparto de interrupciones.
//!
//! Toda interrupción guarda los registros en la pila del hilo como un
//! `TrapFrame`. `dispatch` devuelve el marco con el que hay que continuar: si es
//! el de otro hilo, eso es el cambio de contexto.
//!
//! Al venir del modo usuario se hace `swapgs`, para que GS señale los datos del
//! procesador, y al volver a él se deshace. El núcleo siempre corre con los suyos.

use super::{apic, cpu, gdt, pic, processor};
use crate::memory::user::{AddressSpace, Touch};
use crate::{console, exception, fs, input, println, scheduler, stack};
use comun::nt::{ExceptionRecord, Status};
use core::arch::{asm, naked_asm};
use core::mem::size_of;
use core::sync::atomic::{AtomicU64, Ordering};

pub const TIMER: u8 = 0x20;
pub const YIELD: u8 = 0x21;
/// Otro procesador pide que se vuelva a elegir hilo.
pub const WAKE: u8 = 0x22;
/// Otro procesador ha cambiado las tablas de páginas.
pub const FORGET: u8 = 0x23;
/// Limine deja configurado este vector para las interrupciones espurias.
const SPURIOUS: u8 = 0xFF;
/// Lo comparten todos los vectores que nadie usa.
const UNEXPECTED: u8 = 0xFE;

const DEBUG: u8 = 1;
const NMI: u8 = 2;
const BREAKPOINT: u8 = 3;
const DOUBLE_FAULT: u8 = 8;
const PROTECTION_FAULT: u8 = 13;
const PAGE_FAULT: u8 = 14;
/// `__fastfail`: un programa de Windows pide terminar en el acto.
const FAST_FAIL: u8 = 0x29;

pub static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);

/// Estado de un hilo interrumpido, en el orden en que queda en la pila.
#[repr(C)]
#[derive(Debug, Default)]
pub struct TrapFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[unsafe(naked)]
extern "C" fn common() {
    // La CPU alinea la pila a 16 bytes y el marco mide 176: `call` queda alineado.
    //
    // Al llegar, la pila tiene el vector, el código de error, RIP y CS. Una excepción en
    // el propio núcleo puede caer entre la entrada y el `swapgs`, o entre el de salida y
    // `iretq`. Entonces, y solo entonces, la base de GS es una dirección de usuario, que no
    // tiene el bit más alto. No hace falta recordarlo para la vuelta: no la hay.
    naked_asm!(
        "test byte ptr [rsp + 24], 3",
        "jnz 2f",
        "cmp qword ptr [rsp], 32",
        "jae 3f",
        "push rax", "push rcx", "push rdx",
        "mov ecx, {gs_base}",
        "rdmsr",
        "test edx, edx",
        "pop rdx", "pop rcx", "pop rax",
        "js 3f",
        "2:",
        "swapgs",
        "3:",
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi",
        "push rbp", "push r8", "push r9", "push r10", "push r11", "push r12",
        "push r13", "push r14", "push r15",
        "cld",
        "mov rdi, rsp",
        "call {dispatch}",
        // Hasta estar en la pila del hilo que sigue, nadie más puede tomar el que se deja.
        "cli",
        "mov rsp, rax",
        "call {arrived}",
        "mov rax, rsp",
        "jmp {resume}",
        gs_base = const cpu::MSR_GS_BASE,
        dispatch = sym dispatch,
        arrived = sym scheduler::arrived,
        resume = sym resume,
    )
}

/// Continúa el hilo cuyo marco está en RAX. Con las interrupciones desactivadas.
#[unsafe(naked)]
pub(super) extern "C" fn resume() {
    naked_asm!(
        "mov rsp, rax",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        "add rsp, 16", // vector y código de error
        "test byte ptr [rsp + 8], 3",
        "jz 2f",
        "swapgs",
        "2:",
        "iretq",
    )
}

/// Entrada de los vectores sin código de error: apila un cero en su lugar.
#[unsafe(naked)]
extern "C" fn entry<const VECTOR: u8>() {
    naked_asm!("push 0", "push {v}", "jmp {common}", v = const VECTOR, common = sym common)
}

#[unsafe(naked)]
extern "C" fn entry_with_error<const VECTOR: u8>() {
    naked_asm!("push {v}", "jmp {common}", v = const VECTOR, common = sym common)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Gate {
    offset_low: u16,
    selector: u16,
    ist: u8,
    kind: u8,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

static mut IDT: [Gate; 256] = [Gate {
    offset_low: 0,
    selector: 0,
    ist: 0,
    kind: 0,
    offset_mid: 0,
    offset_high: 0,
    reserved: 0,
}; 256];

fn gate(handler: extern "C" fn(), ist: u8) -> Gate {
    let address = handler as usize as u64;
    Gate {
        offset_low: address as u16,
        selector: gdt::KERNEL_CODE,
        ist,
        kind: 0x8E, // presente; entra con las interrupciones desactivadas
        offset_mid: (address >> 16) as u16,
        offset_high: (address >> 32) as u32,
        reserved: 0,
    }
}

/// # Safety
/// Una sola vez, al arrancar y después de cargar la GDT.
pub unsafe fn init() {
    let set = |vector: u8, handler, ist| {
        // SAFETY: nadie más usa la IDT todavía.
        unsafe { IDT[vector as usize] = gate(handler, ist) };
    };
    for vector in 0..=255 {
        set(vector, entry::<UNEXPECTED>, 0);
    }

    macro_rules! exceptions {
        ($entry:ident: $($vector:literal)*) => { $( set($vector, $entry::<$vector>, 0); )* };
    }
    exceptions!(entry: 0 1 3 4 5 6 7 9 15 16 18 19 20 22 23 24 25 26 27 28 31);
    exceptions!(entry_with_error: 10 11 12 13 14 17 21 29 30);
    set(2, entry::<2>, gdt::IST_NMI);
    set(
        DOUBLE_FAULT,
        entry_with_error::<DOUBLE_FAULT>,
        gdt::IST_DOUBLE_FAULT,
    );
    set(18, entry::<18>, gdt::IST_MACHINE_CHECK);

    set(TIMER, entry::<TIMER>, 0);
    set(YIELD, entry::<YIELD>, 0);
    set(WAKE, entry::<WAKE>, 0);
    set(FORGET, entry::<FORGET>, 0);
    set(SPURIOUS, entry::<SPURIOUS>, 0);
    macro_rules! devices {
        ($($line:literal)*) => { $( set(pic::FIRST + $line, entry::<{ pic::FIRST + $line }>, 0); )* };
    }
    devices!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    set(FAST_FAIL, entry::<FAST_FAIL>, 0);
    for vector in [BREAKPOINT, FAST_FAIL] {
        // Las únicas que puede provocar un programa con la instrucción `int`.
        // SAFETY: igual que arriba.
        unsafe { IDT[vector as usize].kind |= 3 << 5 };
    }

    // SAFETY: ya está completa.
    unsafe { load() };
}

/// Pone la IDT en este procesador. Es la misma para todos.
///
/// # Safety
/// Después de `init`.
pub unsafe fn load() {
    #[repr(C, packed)]
    struct Pointer {
        limit: u16,
        base: u64,
    }
    let pointer = Pointer {
        limit: size_of::<[Gate; 256]>() as u16 - 1,
        base: &raw const IDT as u64,
    };
    // SAFETY: la IDT es estática y está completa.
    unsafe { asm!("lidt [{}]", in(reg) &pointer, options(readonly, nostack, preserves_flags)) };
}

/// Entra en el planificador como si hubiera llegado una interrupción.
pub fn raise_yield() {
    // SAFETY: el vector está definido y conserva todos los registros.
    unsafe { asm!("int {}", const YIELD) };
}

extern "C" fn dispatch(frame: *mut TrapFrame) -> *mut TrapFrame {
    // SAFETY: `common` pasa el marco que acaba de construir.
    let trap = unsafe { &*frame };
    match trap.vector as u8 {
        TIMER => {
            scheduler::tick();
            // Los dispositivos son cosa del primero.
            if processor::index() == 0 {
                input::poll();
            }
            apic::end_of_interrupt();
            scheduler::switch(frame)
        }
        YIELD => scheduler::switch(frame),
        WAKE => {
            apic::end_of_interrupt();
            scheduler::switch(frame)
        }
        FORGET => {
            processor::serve();
            apic::end_of_interrupt();
            frame
        }
        // Es como se detiene a los demás cuando falla el núcleo.
        NMI if console::panicking() => processor::halt(),
        vector @ pic::FIRST..=pic::LAST => {
            match vector {
                pic::DISK => fs::interrupt(),
                _ => input::poll(),
            }
            pic::end_of_interrupt(vector);
            scheduler::switch(frame)
        }
        SPURIOUS => frame,
        vector if trap.cs & 3 == 3 => {
            // SAFETY: el marco es de este hilo y `trap` ya no se usa.
            user_exception(vector, unsafe { &mut *frame });
            frame
        }
        BREAKPOINT => {
            BREAKPOINTS.fetch_add(1, Ordering::Relaxed);
            println!("Punto de interrupción en {:#x}", trap.rip);
            frame
        }
        UNEXPECTED => panic!("interrupción inesperada en {:#x}", trap.rip),
        vector => fatal(vector, trap),
    }
}

/// Un error en código de usuario es asunto suyo: el sistema sigue.
fn user_exception(vector: u8, frame: &mut TrapFrame) {
    let address = cpu::cr2();
    // SAFETY: la CPU estaba en modo usuario: no hay ningún cerrojo tomado.
    unsafe { cpu::enable_interrupts() };
    let status = match vector {
        PAGE_FAULT => {
            // Con la página presente (bit 0) el fallo es de permisos.
            if frame.error & 1 == 0 {
                match with_space(|space| space.touch(address)) {
                    Touch::Done => return,
                    Touch::Overflow => return exception::raise(frame, Status::STACK_OVERFLOW, &[]),
                    Touch::NotMine => {}
                }
            }
            // Otro hilo del proceso puede haberlo arreglado entre el fallo y ahora.
            if with_space(|space| space.allows(address, frame.error)) {
                return;
            }
            let action = match frame.error {
                e if e & 16 != 0 => 8, // ejecutar
                e if e & 2 != 0 => 1,  // escribir
                _ => 0,
            };
            return exception::raise(frame, Status::ACCESS_VIOLATION, &[action, address]);
        }
        PROTECTION_FAULT if !is_privileged(frame.rip) => {
            return exception::raise(frame, Status::ACCESS_VIOLATION, &[0, u64::MAX]);
        }
        PROTECTION_FAULT => Status::PRIVILEGED_INSTRUCTION,
        0 => Status::INTEGER_DIVIDE_BY_ZERO,
        DEBUG => Status::SINGLE_STEP,
        BREAKPOINT => {
            frame.rip -= 1; // Windows señala la propia instrucción
            return exception::raise(frame, Status::BREAKPOINT, &[0]);
        }
        4 => Status::INTEGER_OVERFLOW,
        5 => Status::ARRAY_BOUNDS_EXCEEDED,
        16 | 19 => Status::FLOAT_INVALID_OPERATION,
        17 => Status::DATATYPE_MISALIGNMENT,
        // No se puede atender: es justo lo que pide.
        FAST_FAIL => exception::crash(&ExceptionRecord {
            code: Status::STACK_BUFFER_OVERRUN.0,
            address: frame.rip - 2,
            ..ExceptionRecord::default()
        }),
        _ => Status::ILLEGAL_INSTRUCTION,
    };
    exception::raise(frame, status, &[]);
}

fn with_space<T>(action: impl FnOnce(&mut AddressSpace) -> T) -> T {
    let thread = scheduler::current_thread().expect("un hilo de usuario");
    let mut space = thread.process.space.lock();
    action(&mut space)
}

/// La CPU da el mismo fallo para una instrucción reservada al núcleo que para una
/// dirección no canónica; Windows las distingue mirando la instrucción.
fn is_privileged(rip: u64) -> bool {
    let mut code = [0; 2];
    if with_space(|space| space.read(rip, &mut code)).is_err() {
        return false;
    }
    matches!(
        code,
        // hlt, cli, sti, in, out y las que cargan registros de control.
        [0xF4 | 0xFA | 0xFB | 0xE4..=0xE7 | 0xEC..=0xEF | 0x6C..=0x6F, _]
            | [0x0F, 0x00 | 0x01 | 0x06 | 0x08 | 0x09 | 0x20..=0x23 | 0x30 | 0x32]
    )
}

fn exception_name(vector: u8) -> &'static str {
    match vector {
        0 => "#DE división por cero",
        1 => "#DB depuración",
        2 => "NMI",
        4 => "#OF desbordamiento aritmético",
        5 => "#BR fuera de rango",
        6 => "#UD instrucción no válida",
        7 => "#NM coprocesador no disponible",
        8 => "#DF doble fallo",
        10 => "#TS TSS no válida",
        11 => "#NP segmento no presente",
        12 => "#SS fallo de pila",
        13 => "#GP protección general",
        14 => "#PF fallo de página",
        16 => "#MF coma flotante x87",
        17 => "#AC alineación",
        18 => "#MC error de hardware",
        19 => "#XM coma flotante SIMD",
        21 => "#CP protección de flujo",
        _ => "reservada",
    }
}

fn fatal(vector: u8, f: &TrapFrame) -> ! {
    // SAFETY: de aquí no se vuelve.
    unsafe { console::enter_panic() };
    println!("\n*** EXCEPCIÓN {} ***", exception_name(vector));
    // SAFETY: `enter_panic` ha desactivado las interrupciones.
    let name = unsafe { scheduler::current_name() };
    println!("Hilo: {name}   código de error: {:#x}", f.error);

    if vector == PAGE_FAULT || vector == DOUBLE_FAULT {
        let address = cpu::cr2();
        if stack::is_guard(address) {
            println!("Desbordamiento de pila en {address:#x}");
        } else if vector == PAGE_FAULT {
            let action = match f.error {
                e if e & 16 != 0 => "ejecutar",
                e if e & 2 != 0 => "escribir",
                _ => "leer",
            };
            let cause = if f.error & 1 != 0 {
                "sin permiso"
            } else {
                "página no presente"
            };
            println!("Al {action} en {address:#x}: {cause}");
        }
    }

    println!(
        "rip={:016x} rsp={:016x} rflags={:08x}",
        f.rip, f.rsp, f.rflags
    );
    println!("rax={:016x} rbx={:016x} rcx={:016x}", f.rax, f.rbx, f.rcx);
    println!("rdx={:016x} rsi={:016x} rdi={:016x}", f.rdx, f.rsi, f.rdi);
    println!("rbp={:016x} r8 ={:016x} r9 ={:016x}", f.rbp, f.r8, f.r9);
    println!("r10={:016x} r11={:016x} r12={:016x}", f.r10, f.r11, f.r12);
    println!("r13={:016x} r14={:016x} r15={:016x}", f.r13, f.r14, f.r15);
    println!("Sistema detenido.");
    cpu::halt()
}
