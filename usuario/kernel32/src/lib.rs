//! `kernel32.dll` de mi-os: la parte de la API de Win32 que usan los programas de
//! consola sencillos. Todo se apoya en `ntdll.dll`.
//!
//! Las funciones terminadas en `A` interpretan el texto como UTF-8, que es también
//! la página de códigos que declara `GetACP`.

#![no_std]
#![allow(non_snake_case)]
// Las funciones exportadas siguen la documentación de Microsoft: quien llama
// responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod console;
mod file;
mod memory;
mod module;
mod native;
mod process;
mod search;
mod text;
mod time;

use comun::nt::Status;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;

/// `BOOL` de Win32.
type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;
const INVALID_HANDLE: u64 = u64::MAX;

mod error {
    pub const INVALID_HANDLE: u32 = 6;
    pub const PATH_NOT_FOUND: u32 = 3;
    pub const FILE_EXISTS: u32 = 80;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const INVALID_NAME: u32 = 123;
    pub const NEGATIVE_SEEK: u32 = 131;
    pub const ALREADY_EXISTS: u32 = 183;
    pub const ENVVAR_NOT_FOUND: u32 = 203;
    pub const NO_UNICODE_TRANSLATION: u32 = 1113;
}

// Como en `ntdll`: `alloc` menciona estos símbolos, pero no se llegan a usar.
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

struct ProcessHeap;

#[global_allocator]
static ALLOCATOR: ProcessHeap = ProcessHeap;

// SAFETY: `ntdll` devuelve bloques disjuntos, alineados a 16 bytes.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > 16 {
            return core::ptr::null_mut();
        }
        unsafe { native::RtlAllocateHeap(memory::GetProcessHeap(), 0, layout.size()) }
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        unsafe { native::RtlFreeHeap(memory::GetProcessHeap(), 0, block) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: u64, _reason: u32, _reserved: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLastError() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { native::RtlGetLastWin32Error() }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLastError(error: u32) {
    // SAFETY: no tiene requisitos.
    unsafe { native::RtlSetLastWin32Error(error) }
}

/// Anota un error de Win32 y devuelve `FALSE`.
fn fail(error: u32) -> Bool {
    SetLastError(error);
    FALSE
}

/// Convierte el resultado de una llamada en `BOOL`, anotando el error.
fn finish(result: Result<(), Status>) -> Bool {
    match result {
        Ok(()) => TRUE,
        // SAFETY: no tiene requisitos.
        Err(status) => fail(unsafe { native::RtlNtStatusToDosError(status) }),
    }
}

fn check(status: Status) -> Bool {
    finish(status.ok().map(drop))
}
