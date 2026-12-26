//! Entrada de las llamadas al sistema (`syscall`) y preparación de la CPU para
//! ejecutar código de usuario.

use super::interrupts::{self, TrapFrame};
use super::{cpu, gdt};
use crate::syscall;
use core::arch::naked_asm;

const MSR_EFER: u32 = 0xC000_0080;
const MSR_STAR: u32 = 0xC000_0081;
const MSR_LSTAR: u32 = 0xC000_0082;
const MSR_SFMASK: u32 = 0xC000_0084;

const EFER_SYSCALL: u64 = 1;
/// Bits de RFLAGS que se borran al entrar: TF, IF, DF, NT y AC.
const ENTRY_FLAGS_CLEARED: u64 = 1 << 8 | 1 << 9 | 1 << 10 | 1 << 14 | 1 << 18;

/// Pila del núcleo del hilo actual. Basta una variable porque hay una sola CPU y
/// aquí se entra con las interrupciones desactivadas.
static mut KERNEL_STACK: u64 = 0;
static mut USER_STACK: u64 = 0;

/// # Safety
/// Una sola vez, después de cargar la GDT.
pub unsafe fn init() {
    // SAFETY: todas las CPU de 64 bits tienen estos registros.
    unsafe {
        cpu::enable_user_features();
        cpu::write_msr(MSR_EFER, cpu::read_msr(MSR_EFER) | EFER_SYSCALL);
        // Solo se usa la parte de entrada: se vuelve con `iretq`.
        cpu::write_msr(MSR_STAR, (gdt::KERNEL_CODE as u64) << 32);
        cpu::write_msr(MSR_LSTAR, entry as *const () as u64);
        cpu::write_msr(MSR_SFMASK, ENTRY_FLAGS_CLEARED);
    }
}

/// Pila en la que el núcleo atenderá al hilo que va a continuar.
///
/// # Safety
/// Con las interrupciones desactivadas; `top` es la cima de su pila.
pub unsafe fn set_kernel_stack(top: u64) {
    unsafe {
        KERNEL_STACK = top;
        gdt::set_kernel_stack(top);
    }
}

/// Construye el mismo `TrapFrame` que una interrupción y sale por el mismo sitio.
/// `syscall` deja la dirección de vuelta en RCX y RFLAGS en R11.
#[unsafe(naked)]
extern "C" fn entry() {
    naked_asm!(
        "mov [rip + {user_stack}], rsp",
        "mov rsp, [rip + {kernel_stack}]",
        "push {user_data}",
        "push qword ptr [rip + {user_stack}]",
        "push r11",
        "push {user_code}",
        "push rcx",
        "push 0",
        "push 0",
        "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi",
        "push rbp", "push r8", "push r9", "push r10", "push r11", "push r12",
        "push r13", "push r14", "push r15",
        "mov rdi, rsp",
        "call {handler}",
        "jmp {resume}",
        user_stack = sym USER_STACK,
        kernel_stack = sym KERNEL_STACK,
        user_data = const gdt::USER_DATA,
        user_code = const gdt::USER_CODE,
        handler = sym handle,
        resume = sym interrupts::resume,
    )
}

extern "C" fn handle(frame: *mut TrapFrame) -> *mut TrapFrame {
    // SAFETY: se viene del modo usuario, así que no hay ningún cerrojo tomado, y
    // `entry` pasa el marco que acaba de construir.
    unsafe {
        cpu::enable_interrupts();
        syscall::dispatch(&mut *frame);
    }
    frame
}
