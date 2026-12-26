//! Funciones de memoria de la biblioteca de C que el compilador usa por su cuenta.
//! Van en ensamblador para que no las convierta en llamadas a sí mismas.
//! `ntdll` las exporta también en Windows.

use core::arch::asm;
use core::ffi::{c_char, c_void};

type Pointer = *mut c_void;
type Source = *const c_void;

#[unsafe(no_mangle)]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn memcpy(target: Pointer, source: Source, count: usize) -> Pointer {
    unsafe {
        asm!("rep movsb", inout("rcx") count => _, inout("rdi") target => _,
            inout("rsi") source => _, options(nostack, preserves_flags))
    };
    target
}

#[unsafe(no_mangle)]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn memmove(target: Pointer, source: Source, count: usize) -> Pointer {
    // Si el destino cae dentro del origen, hay que copiar desde el final.
    if (target as usize).wrapping_sub(source as usize) >= count {
        return unsafe { memcpy(target, source, count) };
    }
    let last = count - 1;
    unsafe {
        asm!("std", "rep movsb", "cld", inout("rcx") count => _,
            inout("rdi") target.byte_add(last) => _,
            inout("rsi") source.byte_add(last) => _, options(nostack))
    };
    target
}

#[unsafe(no_mangle)]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn memset(target: Pointer, value: i32, count: usize) -> Pointer {
    unsafe {
        asm!("rep stosb", inout("rcx") count => _, inout("rdi") target => _,
            in("al") value as u8, options(nostack, preserves_flags))
    };
    target
}

#[unsafe(no_mangle)]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn memcmp(a: Source, b: Source, count: usize) -> i32 {
    let (a, b) = (a.cast::<u8>(), b.cast::<u8>());
    for i in 0..count {
        // SAFETY: lo garantiza quien llama; volátil para que siga siendo un bucle.
        let (x, y) = unsafe { (a.add(i).read_volatile(), b.add(i).read_volatile()) };
        if x != y {
            return x as i32 - y as i32;
        }
    }
    0
}

#[unsafe(no_mangle)]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn strlen(text: *const c_char) -> usize {
    let left: usize;
    unsafe {
        asm!("repne scasb", inout("rcx") usize::MAX => left, inout("rdi") text => _,
            in("al") 0u8, options(nostack, readonly))
    };
    // Cuenta también el nulo.
    usize::MAX - left - 1
}

#[unsafe(no_mangle)]
#[allow(clippy::missing_safety_doc)]
pub unsafe extern "C" fn wcslen(text: *const u16) -> usize {
    let left: usize;
    unsafe {
        asm!("repne scasw", inout("rcx") usize::MAX => left, inout("rdi") text => _,
            in("ax") 0u16, options(nostack, readonly))
    };
    usize::MAX - left - 1
}
