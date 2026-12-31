//! `ntdll.dll` of windrost: the boundary between the programs and the kernel. It contains the system
//! calls, the DLL loader, the process heap, the synchronization between threads and the exception
//! dispatch.

#![no_std]
#![allow(non_snake_case)]
// The exported functions follow Microsoft's documentation: the caller is responsible for the
// pointers, as in any Windows function.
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

comun::crt!();

// `alloc` comes compiled to be able to unwind the stack and mentions these symbols, although here a
// panic terminates the process and they are never used. In assembly they do not appear among the
// exported functions.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    ".globl _Unwind_Resume",
    // If an exception of a program crosses one of those functions, it keeps searching.
    "rust_eh_personality:",
    "mov eax, 1",
    "ret",
    "_Unwind_Resume:",
    "ud2"
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it is the Windows way of terminating on the spot (`__fastfail`).
    unsafe { asm!("int 0x29", in("ecx") 7, options(noreturn)) }
}

fn teb() -> *mut Teb {
    let teb;
    // SAFETY: GS always points to the environment block, which starts with its address.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly)) };
    teb
}

fn peb() -> *mut Peb {
    // SAFETY: the kernel fills the block before starting the thread.
    unsafe { (*teb()).peb as *mut Peb }
}

// Windows repeats part of the C library here. They are the same as in `msvcrt`, which is only
// loaded if a program asks for it.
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
