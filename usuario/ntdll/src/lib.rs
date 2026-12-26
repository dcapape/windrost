//! `ntdll.dll` de mi-os: la frontera entre los programas y el núcleo. Contiene
//! las llamadas al sistema, el cargador de DLL y el montón del proceso.
//!
//! Por ahora los procesos tienen un solo hilo, así que nada lleva cerrojos.

#![no_std]
#![allow(non_snake_case)]
// Las funciones exportadas siguen la documentación de Microsoft: quien llama
// responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod heap;
mod loader;
mod path;
mod rtl;
mod syscalls;

use comun::nt::{Peb, Teb};
use core::arch::asm;

// `alloc` viene compilada para poder desenrollar la pila y menciona estos símbolos,
// aunque aquí un pánico termina el proceso y nunca se llegan a usar. En ensamblador
// no aparecen entre las funciones exportadas.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    ".globl _Unwind_Resume",
    "rust_eh_personality:",
    "_Unwind_Resume:",
    "ud2"
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: es la forma de Windows de terminar en el acto (`__fastfail`).
    unsafe { asm!("int 0x29", in("ecx") 7, options(noreturn)) }
}

fn teb() -> *mut Teb {
    let teb;
    // SAFETY: GS apunta siempre al bloque de entorno, que empieza con su dirección.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly)) };
    teb
}

fn peb() -> *mut Peb {
    // SAFETY: el núcleo rellena el bloque antes de arrancar el hilo.
    unsafe { (*teb()).peb as *mut Peb }
}
