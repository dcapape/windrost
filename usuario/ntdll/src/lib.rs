//! `ntdll.dll` de mi-os: la frontera entre los programas y el núcleo. Contiene
//! las llamadas al sistema, el cargador de DLL, el montón del proceso, la
//! sincronización entre hilos y el reparto de excepciones.

#![no_std]
#![allow(non_snake_case)]
// Las funciones exportadas siguen la documentación de Microsoft: quien llama
// responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod bridge;
mod exception;
mod file;
mod heap;
mod loader;
mod misc;
mod names;
mod parse;
mod path;
mod rtl;
mod strings;
mod sync;
mod syscalls;
mod tables;
mod thread;
mod unwind;

use comun::nt::{Peb, Teb};
use core::arch::asm;

// `alloc` viene compilada para poder desenrollar la pila y menciona estos símbolos,
// aunque aquí un pánico termina el proceso y nunca se llegan a usar. En ensamblador
// no aparecen entre las funciones exportadas.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    ".globl _Unwind_Resume",
    // Si una excepción de un programa cruza una de esas funciones, sigue buscando.
    "rust_eh_personality:",
    "mov eax, 1",
    "ret",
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

// Windows repite aquí parte de la biblioteca de C. Son las mismas que en `msvcrt`, que
// solo se carga si un programa las pide.
macro_rules! from_msvcrt {
    ($($name:literal)*) => {
        core::arch::global_asm!(
            ".section .drectve,\"yn\"",
            $(concat!(".ascii \" -export:", $name, "=msvcrt.", $name, "\""),)*
            ".text",
        );
    };
}

from_msvcrt! {
    "_stricmp" "_strnicmp" "_wcsicmp" "_wcsnicmp" "atoi" "isalnum"
    "isalpha" "iscntrl" "isdigit" "isgraph" "islower" "isprint"
    "ispunct" "isspace" "isupper" "isxdigit" "memchr" "strcat"
    "strchr" "strcmp" "strcpy" "strcspn" "strncat" "strncmp"
    "strncpy" "strnlen" "strpbrk" "strrchr" "strspn" "strstr"
    "strtol" "strtoul" "tolower" "toupper" "towlower" "towupper"
    "wcscat" "wcschr" "wcscmp" "wcscpy" "wcslen" "wcsncat"
    "wcsncmp" "wcsncpy" "wcsnlen" "wcspbrk" "wcsrchr" "wcsstr"
    "wcstoul" "iswspace" "strcpy_s" "_vsnwprintf_s" "bsearch" "qsort" "ceil" "floor" "cos"
    "sin" "sqrt" "pow" "log" "fabs" "atan"
    "strlen"
}
