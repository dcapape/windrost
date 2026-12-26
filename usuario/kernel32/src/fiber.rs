//! Fibras: varias pilas que se turnan en un mismo hilo, solo cuando el programa lo pide.

use crate::native::*;
use crate::thread::{ExitThread, teb};
use crate::{Bool, FALSE, TRUE, check, error, fail};
use alloc::boxed::Box;
use comun::nt::{CURRENT_PROCESS, Teb, memory};
use core::arch::global_asm;
use core::ptr;

/// El identificador de una fibra es su dirección. `GetFiberData` lee directamente el
/// primer campo, y `switch` usa la posición de los demás.
#[repr(C)]
pub struct Fiber {
    data: u64,
    /// Cima de la pila mientras está parada, con sus registros encima.
    rsp: u64,
    exception_list: u64,
    stack_base: u64,
    stack_limit: u64,
    /// Tabla de FLS: cada fibra tiene la suya.
    fls: u64,
    /// Reserva que hay que liberar con ella. Cero si es la pila de un hilo.
    stack: u64,
    start: Option<extern "system" fn(u64)>,
}

/// Registros que guarda `switch`: de XMM6 a XMM15, los de control de coma flotante, los
/// ocho enteros y la dirección de vuelta.
const SAVED: u64 = 10 * 16 + 8 + 8 * 8 + 8;

unsafe extern "system" {
    /// Guarda la fibra actual en `from` y continúa en `to`.
    fn mi_os_switch(from: *mut Fiber, to: *const Fiber);
}

global_asm!(
    ".globl mi_os_switch",
    "mi_os_switch:",
    "push rbx",
    "push rbp",
    "push rdi",
    "push rsi",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "sub rsp, 168",
    "movups [rsp], xmm6",
    "movups [rsp + 16], xmm7",
    "movups [rsp + 32], xmm8",
    "movups [rsp + 48], xmm9",
    "movups [rsp + 64], xmm10",
    "movups [rsp + 80], xmm11",
    "movups [rsp + 96], xmm12",
    "movups [rsp + 112], xmm13",
    "movups [rsp + 128], xmm14",
    "movups [rsp + 144], xmm15",
    "stmxcsr [rsp + 160]",
    "fnstcw [rsp + 164]",
    // Lo que el bloque de entorno dice de la pila cambia con ella.
    "mov rax, gs:[0x30]",
    "mov [rcx + 8], rsp",
    "mov r8, [rax]",
    "mov [rcx + 16], r8",
    "mov r8, [rax + 8]",
    "mov [rcx + 24], r8",
    "mov r8, [rax + 16]",
    "mov [rcx + 32], r8",
    "mov r8, [rax + {fls}]",
    "mov [rcx + 40], r8",
    "mov r8, [rdx + 16]",
    "mov [rax], r8",
    "mov r8, [rdx + 24]",
    "mov [rax + 8], r8",
    "mov r8, [rdx + 32]",
    "mov [rax + 16], r8",
    "mov r8, [rdx + 40]",
    "mov [rax + {fls}], r8",
    "mov [rax + {fiber}], rdx",
    "mov rsp, [rdx + 8]",
    "movups xmm6, [rsp]",
    "movups xmm7, [rsp + 16]",
    "movups xmm8, [rsp + 32]",
    "movups xmm9, [rsp + 48]",
    "movups xmm10, [rsp + 64]",
    "movups xmm11, [rsp + 80]",
    "movups xmm12, [rsp + 96]",
    "movups xmm13, [rsp + 112]",
    "movups xmm14, [rsp + 128]",
    "movups xmm15, [rsp + 144]",
    "ldmxcsr [rsp + 160]",
    "fldcw [rsp + 164]",
    "add rsp, 168",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rsi",
    "pop rdi",
    "pop rbp",
    "pop rbx",
    "ret",
    fls = const Teb::FLS_SLOTS,
    fiber = const Teb::FIBER,
);

fn field(offset: usize) -> *mut u64 {
    teb().cast::<u8>().wrapping_add(offset).cast()
}

/// La fibra en marcha, o nulo si el hilo no es una.
fn current() -> *mut Fiber {
    // SAFETY: es el bloque de entorno de este hilo.
    match unsafe { *field(Teb::FIBER) } {
        0 | Teb::NO_FIBER => ptr::null_mut(),
        fiber => fiber as *mut Fiber,
    }
}

/// Aquí empieza cada fibra. Cuando vuelve su función, termina el hilo.
extern "system" fn begin() -> ! {
    // SAFETY: `mi_os_switch` acaba de poner la fibra en el bloque de entorno.
    let fiber = unsafe { &*current() };
    if let Some(start) = fiber.start {
        start(fiber.data);
    }
    ExitThread(0)
}

/// La memoria de la pila se da según se usa, así que `commit` no hace falta. Los registros
/// de coma flotante se guardan siempre, lo pidan o no las opciones.
#[unsafe(no_mangle)]
pub extern "system" fn CreateFiberEx(
    commit: usize,
    reserve: usize,
    _flags: u32,
    start: Option<extern "system" fn(u64)>,
    data: u64,
) -> u64 {
    const DEFAULT_STACK: usize = 1024 * 1024;
    let size = match reserve.max(commit) {
        0 => DEFAULT_STACK,
        size => size,
    };
    let (mut stack, mut size) = (0, size as u64);
    let kind = memory::RESERVE | memory::STACK;
    // SAFETY: los punteros son válidos durante la llamada.
    let status = unsafe {
        NtAllocateVirtualMemory(
            CURRENT_PROCESS,
            &mut stack,
            0,
            &mut size,
            kind,
            memory::READ_WRITE,
        )
    };
    if check(status) == FALSE {
        return 0;
    }
    let top = stack + size;
    // `begin` espera la pila como tras un `call`: 32 bytes para sus argumentos y una
    // dirección de vuelta, que es cero para que nadie busque más allá.
    let rsp = top - 64 - 8 - SAVED;
    // SAFETY: la pila es nueva y nadie más la usa. El resto está a cero.
    unsafe {
        const DEFAULT_MXCSR: u32 = 0x1F80;
        const DEFAULT_CONTROL: u32 = 0x27F;
        *((rsp + 160) as *mut [u32; 2]) = [DEFAULT_MXCSR, DEFAULT_CONTROL];
        *((rsp + SAVED - 8) as *mut u64) = begin as *const () as u64;
    }
    Box::into_raw(Box::new(Fiber {
        data,
        rsp,
        exception_list: 0,
        stack_base: top,
        stack_limit: stack + 0x1000,
        fls: 0,
        stack,
        start,
    })) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateFiber(
    size: usize,
    start: Option<extern "system" fn(u64)>,
    data: u64,
) -> u64 {
    CreateFiberEx(size, 0, 0, start, data)
}

/// Borrar la fibra en marcha termina el hilo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFiber(fiber: *mut Fiber) {
    if fiber == current() {
        ExitThread(1);
    }
    const NOTIFY_AND_FREE: u32 = 3;
    // SAFETY: lo garantiza quien llama: la fibra está parada y no se volverá a usar.
    unsafe {
        let fiber = Box::from_raw(fiber);
        RtlProcessFlsData(fiber.fls, NOTIFY_AND_FREE);
        if fiber.stack != 0 {
            let (mut base, mut size) = (fiber.stack, 0);
            NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, memory::RELEASE);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SwitchToFiber(fiber: *mut Fiber) {
    let from = current();
    if from != fiber {
        unsafe { mi_os_switch(from, fiber) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertThreadToFiberEx(data: u64, _flags: u32) -> u64 {
    if !current().is_null() {
        return fail(error::ALREADY_FIBER) as u64;
    }
    // Lo demás se anota al pasar a otra.
    let fiber = Box::into_raw(Box::new(Fiber {
        data,
        rsp: 0,
        exception_list: 0,
        stack_base: 0,
        stack_limit: 0,
        fls: 0,
        stack: 0,
        start: None,
    })) as u64;
    // SAFETY: es el bloque de entorno de este hilo.
    unsafe { *field(Teb::FIBER) = fiber };
    fiber
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertThreadToFiber(data: u64) -> u64 {
    ConvertThreadToFiberEx(data, 0)
}

/// El hilo sigue en la pila en la que esté y con su memoria local.
#[unsafe(no_mangle)]
pub extern "system" fn ConvertFiberToThread() -> Bool {
    let fiber = current();
    if fiber.is_null() {
        return fail(error::ALREADY_THREAD);
    }
    // SAFETY: es la fibra en marcha, a la que ya no se puede volver.
    unsafe {
        *field(Teb::FIBER) = Teb::NO_FIBER;
        drop(Box::from_raw(fiber));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThreadAFiber() -> Bool {
    !current().is_null() as Bool
}
