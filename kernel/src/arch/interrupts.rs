//! IDT, exceptions and interrupt dispatch.
//!
//! Every interrupt saves the registers on the thread's stack as a `TrapFrame`. `dispatch` returns
//! the frame to continue with: if it is another thread's, that is the context switch.
//!
//! On coming from user mode `swapgs` is done, so that GS points to the processor's data, and on
//! returning to it, it is undone. The kernel always runs with its own.

use super::{apic, cpu, gdt, lines, messages, pic, processor};
use crate::memory::user::{AddressSpace, Touch};
use crate::trace::system;
use crate::{
    console, driver, exception, fs, input, println, process, radeon, scheduler, stack, syscall,
};
use comun::nt::{ExceptionRecord, Status};
use core::arch::{asm, naked_asm};
use core::mem::size_of;
use core::sync::atomic::{AtomicU64, Ordering};

pub const TIMER: u8 = 0x20;
pub const YIELD: u8 = 0x21;
/// Another processor asks for a thread to be chosen again.
pub const WAKE: u8 = 0x22;
/// Another processor has changed the page tables, and waits. That is why it is above the priority
/// that the drivers work with.
pub const FORGET: u8 = 0x43;
/// Limine leaves this vector configured for spurious interrupts.
const SPURIOUS: u8 = 0xFF;
/// Shared by all the vectors nobody uses.
const UNEXPECTED: u8 = 0xFE;

const DEBUG: u8 = 1;
const NMI: u8 = 2;
const BREAKPOINT: u8 = 3;
const DOUBLE_FAULT: u8 = 8;
const PROTECTION_FAULT: u8 = 13;
const PAGE_FAULT: u8 = 14;
/// `__fastfail`: a Windows program asks to terminate on the spot.
const FAST_FAIL: u8 = 0x29;

pub static BREAKPOINTS: AtomicU64 = AtomicU64::new(0);

/// State of an interrupted thread, in the order it is left on the stack.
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
    // The CPU aligns the stack to 16 bytes and the frame measures 176: `call` is aligned.
    //
    // On arrival, the stack has the vector, the error code, RIP and CS. An exception in the kernel
    // itself can fall between the entry and the `swapgs`, or between the exit one and `iretq`.
    // Then, and only then, the GS base is a user address, which does not have the highest bit set.
    // There is no need to remember it for the return: there is none.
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
        // Until it is on the stack of the next thread, nobody else can take the one being left.
        "cli",
        "mov rsp, rax",
        "mov rdi, rax",
        "call {arrived}",
        "mov rax, rsp",
        "jmp {resume}",
        gs_base = const cpu::MSR_GS_BASE,
        dispatch = sym dispatch,
        arrived = sym arrived,
        resume = sym resume,
    )
}

/// Continues the thread whose frame is in RAX. With interrupts disabled.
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
        "add rsp, 16", // vector and error code
        "test byte ptr [rsp + 8], 3",
        "jz 2f",
        "swapgs",
        "2:",
        "iretq",
    )
}

/// Already on the stack of the thread that continues. If it returns to its program and something
/// special has been queued for it, that goes first.
extern "C" fn arrived(frame: *mut TrapFrame) {
    scheduler::arrived();
    // SAFETY: it is the frame with which this same thread is going to continue.
    let frame = unsafe { &mut *frame };
    if frame.cs & 3 != 3 || !process::has_special_apcs() {
        return;
    }
    let is_for_it = scheduler::current_thread().is_some_and(|thread| thread.has_special_apc());
    if is_for_it {
        // SAFETY: it was going to its program: no lock is held.
        unsafe { cpu::enable_interrupts() };
        syscall::before_leaving(frame);
        cpu::disable_interrupts();
    }
}

/// Entry of the vectors without an error code: it pushes a zero in its place.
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
        kind: 0x8E, // present; it enters with interrupts disabled
        offset_mid: (address >> 16) as u16,
        offset_high: (address >> 32) as u32,
        reserved: 0,
    }
}

/// # Safety
/// Only once, at boot and after loading the GDT.
pub unsafe fn init() {
    let set = |vector: u8, handler, ist| {
        // SAFETY: nobody else uses the IDT yet.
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
        ($($first:expr),*) => { $( devices!(
            $first; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
        ); )* };
        ($first:expr; $($which:literal)*) => { $( set($first + $which, entry::<{ $first + $which }>, 0); )* };
    }
    devices!(pic::FIRST);
    const _: () = assert!(messages::FIRST == 0x60 && messages::LAST == 0xDF);
    devices!(0x60, 0x70, 0x80, 0x90, 0xA0, 0xB0, 0xC0, 0xD0);
    set(FAST_FAIL, entry::<FAST_FAIL>, 0);
    for vector in [BREAKPOINT, FAST_FAIL] {
        // The only ones a program can trigger with the `int` instruction. SAFETY: same as above.
        unsafe { IDT[vector as usize].kind |= 3 << 5 };
    }

    // SAFETY: it is already complete.
    unsafe { load() };
}

/// Sets the IDT on this processor. It is the same for all.
///
/// # Safety
/// After `init`.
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
    // SAFETY: the IDT is static and complete.
    unsafe { asm!("lidt [{}]", in(reg) &pointer, options(readonly, nostack, preserves_flags)) };
}

/// Enters the scheduler as if an interrupt had arrived.
pub fn raise_yield() {
    // SAFETY: the vector is defined and preserves all the registers.
    unsafe { asm!("int {}", const YIELD) };
}

extern "C" fn dispatch(frame: *mut TrapFrame) -> *mut TrapFrame {
    // SAFETY: `common` passes the frame it has just built.
    let trap = unsafe { &*frame };
    match trap.vector as u8 {
        TIMER => {
            scheduler::tick();
            crate::profile::tick(trap);
            system::sample(trap);
            // Devices are the first one's business.
            if processor::index() == 0 {
                input::poll();
                radeon::tick();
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
        // This is how the others are stopped when the kernel fails.
        NMI if console::panicking() => processor::halt(),
        vector @ pic::FIRST..=pic::LAST => {
            match vector {
                pic::DISK => fs::interrupt(),
                pic::KEYBOARD_VECTOR | pic::MOUSE_VECTOR => input::poll(),
                _ => lines::serve(vector - pic::FIRST),
            }
            pic::end_of_interrupt(vector);
            scheduler::switch(frame)
        }
        vector @ messages::FIRST..=messages::LAST => {
            messages::serve(vector);
            apic::end_of_interrupt();
            scheduler::switch(frame)
        }
        SPURIOUS => frame,
        vector if trap.cs & 3 == 3 => {
            // SAFETY: the frame belongs to this thread and `trap` is no longer used.
            user_exception(vector, unsafe { &mut *frame });
            frame
        }
        // The kernel has touched memory that a program watches.
        DEBUG if cpu::take_debug_status() & 0xF != 0 => frame,
        vector
            if trap.rflags & cpu::RFLAGS_USER_ACCESS != 0
            // SAFETY: as above.
            && driver::fault(vector, cpu::cr2(), unsafe { &mut *frame }) =>
        {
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

/// An error in user code is its own business: the system goes on.
fn user_exception(vector: u8, frame: &mut TrapFrame) {
    let address = cpu::cr2();
    // Before another thread can come in: it would load its own.
    let debug_status = match vector {
        DEBUG => cpu::take_debug_status(),
        _ => 0,
    };
    // SAFETY: the CPU was in user mode: no lock is held.
    unsafe { cpu::enable_interrupts() };
    let status = match vector {
        PAGE_FAULT => {
            let action = match frame.error {
                e if e & 16 != 0 => 8, // ejecutar
                e if e & 2 != 0 => 1,  // escribir
                _ => 0,
            };
            let is_traced = system::is_on(comun::trace::source::PAGE_FAULTS);
            let (touched, kind) = with_space(|space| {
                let kind = is_traced.then(|| space.fault_kind(address, frame.error));
                (space.touch(address, frame.error), kind)
            });
            if let Some(kind) = kind {
                const GUARD: u8 = 13;
                const VIOLATION: u8 = 15;
                let kind = match touched {
                    Touch::Overflow => GUARD,
                    Touch::NotMine => VIOLATION,
                    _ => kind,
                };
                system::fault(kind, address, frame.rip);
            }
            match touched {
                Touch::Done => return,
                Touch::Overflow => return exception::raise(frame, Status::STACK_OVERFLOW, &[]),
                Touch::Failed(error) => {
                    let details = [action, address, error.0 as u64];
                    return exception::raise(frame, Status::IN_PAGE_ERROR, &details);
                }
                Touch::Device(device) => match device.touch(address, action == 1) {
                    Ok(true) => return,
                    Ok(false) => {}
                    Err(error) => {
                        let details = [action, address, error.0 as u64];
                        return exception::raise(frame, Status::IN_PAGE_ERROR, &details);
                    }
                },
                Touch::NotMine => {}
            }
            return exception::raise(frame, Status::ACCESS_VIOLATION, &[action, address]);
        }
        PROTECTION_FAULT if !is_privileged(frame.rip) => {
            return exception::raise(frame, Status::ACCESS_VIOLATION, &[0, u64::MAX]);
        }
        PROTECTION_FAULT => Status::PRIVILEGED_INSTRUCTION,
        0 => Status::INTEGER_DIVIDE_BY_ZERO,
        DEBUG => {
            const STEPS: u64 = 1 << 8;
            frame.rflags &= !STEPS;
            let thread = scheduler::current_thread().expect("un hilo de usuario");
            thread.debug_registers.lock()[4] = debug_status;
            Status::SINGLE_STEP
        }
        BREAKPOINT => {
            return exception::raise(frame, Status::BREAKPOINT, &[0]);
        }
        4 => Status::INTEGER_OVERFLOW,
        5 => Status::ARRAY_BOUNDS_EXCEEDED,
        16 | 19 => Status::FLOAT_INVALID_OPERATION,
        17 => Status::DATATYPE_MISALIGNMENT,
        // It cannot be handled: that is exactly what it asks for.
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

/// The CPU gives the same fault for an instruction reserved to the kernel as for a non-canonical
/// address; Windows tells them apart by looking at the instruction.
fn is_privileged(rip: u64) -> bool {
    let mut code = [0; 2];
    if with_space(|space| space.read(rip, &mut code)).is_err() {
        return false;
    }
    matches!(
        code,
        // hlt, cli, sti, in, out and those that load control registers.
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
    // SAFETY: there is no return from here.
    unsafe { console::enter_panic() };
    radeon::show_text();
    println!("\n*** EXCEPCIÓN {} ***", exception_name(vector));
    // SAFETY: `enter_panic` has disabled interrupts.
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

    driver::blame(f.rip);
    println!(
        "rip={:016x} rsp={:016x} rflags={:08x}",
        f.rip, f.rsp, f.rflags
    );
    println!("rax={:016x} rbx={:016x} rcx={:016x}", f.rax, f.rbx, f.rcx);
    println!("rdx={:016x} rsi={:016x} rdi={:016x}", f.rdx, f.rsi, f.rdi);
    println!("rbp={:016x} r8 ={:016x} r9 ={:016x}", f.rbp, f.r8, f.r9);
    println!("r10={:016x} r11={:016x} r12={:016x}", f.r10, f.r11, f.r12);
    println!("r13={:016x} r14={:016x} r15={:016x}", f.r13, f.r14, f.r15);
    if vector == NMI {
        scheduler::describe();
    }
    println!("Sistema detenido.");
    cpu::halt()
}
